//! What to do next about a recording the server is asked to transcribe
//! ([`Transcription`]).

use std::time::Duration;

use skywave_proto::TranscribeResult;

use crate::engine::backoff::Backoff;
use crate::engine::upload::{UploadRefusal, Uploaded};
use crate::transport::TransportError;

/// How long to wait before asking again for a recording the server is
/// still transcribing (a 503 after its 20 s wait). Not a failure, but a pause
/// all the same: a proxy that answers 503 at once must not make this spin.
pub(crate) const STILL_TRANSCRIBING_PAUSE: Duration = Duration::from_secs(1);

/// What to do next.
#[must_use]
#[derive(Debug, Clone, PartialEq)]
pub enum TranscribeStep {
    /// Ask for the words.
    Ask,
    /// Upload the recording, unless the server holds it by now.
    Stage,
    /// Wait this long, then start over: read the recording, and ask.
    StartOver(Duration),
    /// The transcription is over.
    Done(Result<TranscribeResult, TransportError>),
}

/// One transcription, from the first ask until the server settles it. It
/// asks before it uploads, so a retry after a lost reply collects the
/// transcript the server kept without sending the recording again (the server
/// drops it once transcribed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transcription {
    /// Failures in a row, for their backoff.
    failures: u32,
    /// The recording was staged since the last start.
    staged: bool,
}

impl Transcription {
    /// What the `answer` to an ask means. `NotStaged` stages the recording,
    /// once per start. A 503 is a server still transcribing. `unit` is the
    /// random value of a backoff ([`Backoff::delay`]).
    pub fn answered(
        &mut self,
        answer: Result<TranscribeResult, TransportError>,
        backoff: &Backoff,
        unit: f64,
    ) -> TranscribeStep {
        match answer {
            Ok(TranscribeResult::NotStaged) if !self.staged => TranscribeStep::Stage,
            Ok(result) => TranscribeStep::Done(Ok(result)),
            Err(TransportError::BadStatus(503)) => {
                *self = Transcription::default();
                TranscribeStep::StartOver(STILL_TRANSCRIBING_PAUSE)
            }
            Err(error) => self.failed(error, backoff, unit),
        }
    }

    /// What to do now that staging the recording ended as `staged`. An
    /// upload that gave up starts over after a backoff, as a failure the
    /// link can fix does.
    pub fn staged(
        &mut self,
        staged: Result<Uploaded, TransportError>,
        backoff: &Backoff,
        unit: f64,
    ) -> TranscribeStep {
        match staged {
            Ok(Uploaded::Stored) => {
                self.staged = true;
                TranscribeStep::Ask
            }
            Ok(Uploaded::Refused(refusal)) => TranscribeStep::Done(Ok(match refusal {
                UploadRefusal::TooLarge => TranscribeResult::TooLarge,
                UploadRefusal::DiskLow => TranscribeResult::Failed {
                    reason: "the server's disk is low".into(),
                },
                UploadRefusal::HashMismatch => TranscribeResult::Failed {
                    reason: "the recording changed while it was sent".into(),
                },
            })),
            Ok(Uploaded::GaveUp) => self.start_over(backoff, unit),
            Err(error) => self.failed(error, backoff, unit),
        }
    }

    /// An error the link cannot fix (a 4xx, a revoked device) ends it; any
    /// other starts over after a backoff.
    fn failed(&mut self, error: TransportError, backoff: &Backoff, unit: f64) -> TranscribeStep {
        if !error.is_retryable() {
            return TranscribeStep::Done(Err(error));
        }
        self.start_over(backoff, unit)
    }

    /// Starts over after a backoff for one more failure in a row.
    fn start_over(&mut self, backoff: &Backoff, unit: f64) -> TranscribeStep {
        self.staged = false;
        self.failures = self.failures.saturating_add(1);
        TranscribeStep::StartOver(backoff.delay(self.failures, unit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answered(
        asking: &mut Transcription,
        answer: Result<TranscribeResult, TransportError>,
    ) -> TranscribeStep {
        asking.answered(answer, &Backoff::default(), 1.0)
    }

    fn staged(
        asking: &mut Transcription,
        staged: Result<Uploaded, TransportError>,
    ) -> TranscribeStep {
        asking.staged(staged, &Backoff::default(), 1.0)
    }

    fn backoff(failures: u32) -> TranscribeStep {
        TranscribeStep::StartOver(Backoff::default().delay(failures, 1.0))
    }

    #[test]
    fn a_recording_the_server_lacks_is_staged_once_then_asked_for_again() {
        let mut asking = Transcription::default();
        let lacks = || Ok(TranscribeResult::NotStaged);
        assert_eq!(answered(&mut asking, lacks()), TranscribeStep::Stage);
        assert_eq!(
            staged(&mut asking, Ok(Uploaded::Stored)),
            TranscribeStep::Ask
        );
        assert_eq!(
            answered(&mut asking, lacks()),
            TranscribeStep::Done(lacks())
        );
    }

    #[test]
    fn a_failure_waits_longer_each_time_and_may_stage_again() {
        let mut asking = Transcription::default();
        assert_eq!(
            staged(&mut asking, Ok(Uploaded::Stored)),
            TranscribeStep::Ask
        );
        let timeout = || Err(TransportError::Timeout);
        assert_eq!(answered(&mut asking, timeout()), backoff(1));
        assert_eq!(
            answered(&mut asking, Ok(TranscribeResult::NotStaged)),
            TranscribeStep::Stage
        );
        assert_eq!(
            staged(&mut asking, Err(TransportError::Timeout)),
            backoff(2)
        );
    }

    #[test]
    fn a_server_still_transcribing_is_no_failure() {
        let mut asking = Transcription::default();
        let timeout = || Err(TransportError::Timeout);
        assert_eq!(answered(&mut asking, timeout()), backoff(1));
        assert_eq!(
            answered(&mut asking, Err(TransportError::BadStatus(503))),
            TranscribeStep::StartOver(STILL_TRANSCRIBING_PAUSE)
        );
        assert_eq!(answered(&mut asking, timeout()), backoff(1));
        assert_eq!(
            staged(&mut asking, Err(TransportError::BadStatus(503))),
            backoff(2),
            "a 503 to the upload says nothing of the transcription"
        );
    }

    #[test]
    fn an_answer_or_an_error_the_link_cannot_fix_ends_it() {
        let words = || {
            Ok(TranscribeResult::Text {
                text: "the words".into(),
            })
        };
        assert_eq!(
            answered(&mut Transcription::default(), words()),
            TranscribeStep::Done(words())
        );
        let refused = || TransportError::BadStatus(400);
        assert_eq!(
            answered(&mut Transcription::default(), Err(refused())),
            TranscribeStep::Done(Err(refused()))
        );
        assert_eq!(
            staged(&mut Transcription::default(), Err(refused())),
            TranscribeStep::Done(Err(refused()))
        );
    }

    #[test]
    fn an_upload_that_gave_up_starts_over_after_a_backoff() {
        let mut asking = Transcription::default();
        assert_eq!(staged(&mut asking, Ok(Uploaded::GaveUp)), backoff(1));
        assert_eq!(
            answered(&mut asking, Ok(TranscribeResult::NotStaged)),
            TranscribeStep::Stage,
            "staged again"
        );
        assert_eq!(staged(&mut asking, Ok(Uploaded::GaveUp)), backoff(2));
    }

    #[test]
    fn a_refused_upload_ends_it() {
        let refused = |refusal| {
            staged(
                &mut Transcription::default(),
                Ok(Uploaded::Refused(refusal)),
            )
        };
        assert_eq!(
            refused(UploadRefusal::TooLarge),
            TranscribeStep::Done(Ok(TranscribeResult::TooLarge))
        );
        for refusal in [UploadRefusal::DiskLow, UploadRefusal::HashMismatch] {
            assert!(matches!(
                refused(refusal),
                TranscribeStep::Done(Ok(TranscribeResult::Failed { .. }))
            ));
        }
    }
}

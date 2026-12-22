//! Speech to text from the device's microphone (D69).
//!
//! A head records into a file under [`recording_dir`] and hands it to the
//! core with [`Action::Transcribe`](crate::Action::Transcribe); from then
//! the core owns the file. The engine stages it on the server as an upload
//! (`PUT /v1/attachments/{sha256}`, resumed over a bad link) and asks for
//! its words (`POST /v1/transcribe`), trying again on every failure of the
//! link until the server settles it or the person gives up
//! ([`transcribe_recording`]). The server keeps a job per recording, so
//! asking again after a lost reply collects the same transcript.
//!
//! Each session has at most one transcription ([`Transcriptions`]): being
//! transcribed, failed (with why, to try again), or ready. A ready
//! transcript waits in the session's view until the head puts it into its
//! composer and ends it ([`Action::EndTranscription`](crate::Action::EndTranscription)),
//! so no keystroke typed meanwhile is lost to a draft rewritten under it.
//! The recording's file goes when its transcription ends. Nothing is
//! stored: a restart forgets transcriptions, and opening the store sweeps
//! the recordings they leave ([`sweep`]).

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skywave_proto::{SessionId, TranscribeRequest, TranscribeResult, UploadResult};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::seam::Request;
use crate::transport::{StagedUpload, Transport, TransportError, UploadFile};

/// Longest one `POST /v1/transcribe` may take: above the server's own 20 s
/// wait, so its 503 arrives before this gives up.
pub const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the engine waits before asking again for a recording the
/// server is still transcribing (a 503 after its 20 s wait).
const STILL_TRANSCRIBING_PAUSE: Duration = Duration::from_secs(1);

/// Where a transcription stands, as a session's view shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptionState {
    /// The recording is being sent or transcribed, or waits for the link.
    Transcribing,
    /// The recording's words, for the head to put into its composer.
    Ready(String),
    /// The server could not transcribe it, in words for the person; the
    /// recording is kept to try again.
    Failed(String),
}

/// Where the recordings waiting for their transcript are kept under
/// `data_dir`.
pub fn recording_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("recordings")
}

/// A new file for a head to record into, under [`recording_dir`] (created
/// if need be), named with `extension` (`m4a`, say).
pub fn new_recording(data_dir: &Path, extension: &str) -> io::Result<PathBuf> {
    let dir = recording_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{}.{extension}", Uuid::new_v4())))
}

/// Removes every recording under `data_dir`: at open no transcription is
/// under way, so every file there is left from an earlier run. A
/// directory not there yet is no error; a failure is logged.
pub(crate) fn sweep(data_dir: &Path) {
    let entries = match std::fs::read_dir(recording_dir(data_dir)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::warn!(%error, "cannot list the recordings");
            return;
        }
    };
    for entry in entries.flatten() {
        discard(&entry.path());
    }
}

/// Removes the recording at `path`; one already gone is no error.
pub(crate) fn discard(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, "cannot remove a recording"),
    }
}

/// Every session's transcription, the model's part.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Transcriptions {
    /// Id of the latest [`Request::Transcribe`]; never reused.
    req: u64,
    by_session: HashMap<SessionId, Transcription>,
}

#[derive(Debug, Clone, PartialEq)]
struct Transcription {
    /// The request whose answer this waits for, or last got.
    req: u64,
    recording: PathBuf,
    state: TranscriptionState,
}

impl Transcriptions {
    /// Transcribes `recording` for `session`, replacing the session's
    /// transcription if it is over (failed or ready); while one is under
    /// way the new recording is dropped. Either way the core owns the file
    /// from here.
    pub(crate) fn start(&mut self, session: SessionId, recording: PathBuf) -> Vec<Request> {
        if self
            .by_session
            .get(&session)
            .is_some_and(|t| t.state == TranscriptionState::Transcribing)
        {
            return vec![Request::DiscardRecording(recording)];
        }
        let mut requests = self.end(session);
        self.req += 1;
        requests.push(Request::Transcribe {
            req: self.req,
            recording: recording.clone(),
        });
        self.by_session.insert(
            session,
            Transcription {
                req: self.req,
                recording,
                state: TranscriptionState::Transcribing,
            },
        );
        requests
    }

    /// Tries a failed transcription of `session` again; nothing otherwise.
    pub(crate) fn retry(&mut self, session: SessionId) -> Option<Request> {
        let transcription = self
            .by_session
            .get_mut(&session)
            .filter(|t| matches!(t.state, TranscriptionState::Failed(_)))?;
        self.req += 1;
        transcription.req = self.req;
        transcription.state = TranscriptionState::Transcribing;
        Some(Request::Transcribe {
            req: self.req,
            recording: transcription.recording.clone(),
        })
    }

    /// Ends `session`'s transcription, whatever its state: one under way
    /// stops, and the recording goes.
    pub(crate) fn end(&mut self, session: SessionId) -> Vec<Request> {
        let Some(transcription) = self.by_session.remove(&session) else {
            return Vec::new();
        };
        let mut requests = Vec::new();
        if transcription.state == TranscriptionState::Transcribing {
            requests.push(Request::CancelTranscription {
                req: transcription.req,
            });
        }
        requests.push(Request::DiscardRecording(transcription.recording));
        requests
    }

    /// Ends every transcription: the replica is being reset or paired with
    /// another server.
    pub(crate) fn end_all(&mut self) -> Vec<Request> {
        let sessions: Vec<SessionId> = self.by_session.keys().copied().collect();
        sessions
            .into_iter()
            .flat_map(|session| self.end(session))
            .collect()
    }

    /// The outcome of request `req`, kept only if it is still the one its
    /// session's transcription waits for.
    pub(crate) fn answered(&mut self, req: u64, result: Result<TranscribeResult, TransportError>) {
        let Some(transcription) = self
            .by_session
            .values_mut()
            .find(|t| t.req == req && t.state == TranscriptionState::Transcribing)
        else {
            return;
        };
        transcription.state = match result {
            Ok(TranscribeResult::Text { text }) => TranscriptionState::Ready(text),
            Ok(refused) => TranscriptionState::Failed(refusal(&refused).into()),
            Err(error) => TranscriptionState::Failed(error.to_string()),
        };
    }

    /// `session`'s transcription, if it has one.
    pub(crate) fn state(&self, session: SessionId) -> Option<TranscriptionState> {
        self.by_session.get(&session).map(|t| t.state.clone())
    }
}

/// Why the server gave no transcript, in words for the person.
fn refusal(result: &TranscribeResult) -> &str {
    match result {
        TranscribeResult::Text { .. } => "",
        TranscribeResult::Unavailable => "the server does not transcribe recordings",
        TranscribeResult::NotStaged => "the server lost the recording",
        TranscribeResult::NotAudio => "the server cannot read this recording",
        TranscribeResult::TooLarge => "the recording is too long",
        TranscribeResult::Failed { reason } => reason,
    }
}

/// Asks for the words of the recording at `path`, staging it when the
/// server lacks it, until the server settles it: an answer, or an error the
/// link cannot fix (a 4xx, a revoked device). Every other failure waits
/// `backoff` of the failures in a row and tries again from the start
/// ([`attempt`]), so a dropped link costs a resumed upload at most; a 503 from `POST /v1/transcribe` (still
/// transcribing) asks again after a short pause. A cancel
/// sent on `cancelled` ends it with `None`; a dropped sender is no cancel.
pub(crate) async fn transcribe_recording(
    transport: &dyn Transport,
    path: &Path,
    backoff: impl Fn(u32) -> Duration,
    cancelled: oneshot::Receiver<()>,
) -> Option<Result<TranscribeResult, TransportError>> {
    let cancel = async {
        if cancelled.await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    let settle = async {
        let mut failures = 0;
        loop {
            match attempt(transport, path).await {
                Ok(result) => return Ok(result),
                // Not a failure, but a pause all the same: a proxy that
                // answers 503 at once must not make this spin.
                Err(Retry::Now) => {
                    failures = 0;
                    tokio::time::sleep(STILL_TRANSCRIBING_PAUSE).await;
                }
                Err(Retry::Later(error)) if error.is_retryable() => {
                    failures += 1;
                    tracing::debug!(%error, "transcription will be tried again");
                    tokio::time::sleep(backoff(failures)).await;
                }
                Err(Retry::Later(error)) => return Err(error),
            }
        }
    };
    tokio::select! {
        biased;
        () = cancel => None,
        settled = settle => Some(settled),
    }
}

/// What a failed [`attempt`] asks of the next.
enum Retry {
    /// The server is still transcribing: ask again at once.
    Now,
    /// The request failed: try again after a backoff if it is retryable.
    Later(TransportError),
}

impl From<TransportError> for Retry {
    fn from(error: TransportError) -> Retry {
        Retry::Later(error)
    }
}

/// One try: the words asked for, and the recording staged first only when
/// the server says it lacks it (`NotStaged`), then asked for again. Asking
/// first lets a retry after a lost reply collect the transcript the server
/// kept without sending the recording again (the server drops it once
/// transcribed).
async fn attempt(transport: &dyn Transport, path: &Path) -> Result<TranscribeResult, Retry> {
    let (audio, len) = match crate::sync::hash_file(path).await {
        Ok(hashed) => hashed,
        Err(error) => {
            return Ok(TranscribeResult::Failed {
                reason: format!("the recording cannot be read: {error}"),
            });
        }
    };
    let request = TranscribeRequest { audio };
    let mut staged = false;
    loop {
        match transport.transcribe(&request).await {
            Ok(TranscribeResult::NotStaged) if !staged => {}
            Ok(result) => return Ok(result),
            Err(TransportError::BadStatus(503)) => return Err(Retry::Now),
            Err(error) => return Err(error.into()),
        }
        let file = UploadFile {
            path: path.to_path_buf(),
            len,
        };
        if let StagedUpload::Missing { held } = transport.attachment_staged(audio).await? {
            match crate::sync::upload_resuming(transport, audio, file, held).await? {
                UploadResult::Stored { .. } => {}
                UploadResult::TooLarge => return Ok(TranscribeResult::TooLarge),
                UploadResult::DiskLow => {
                    return Ok(TranscribeResult::Failed {
                        reason: "the server's disk is low".into(),
                    });
                }
                // A file changed while it was sent; an offset that kept
                // moving is an error `upload_resuming` returns itself.
                UploadResult::HashMismatch | UploadResult::OffsetMismatch { .. } => {
                    return Ok(TranscribeResult::Failed {
                        reason: "the recording changed while it was sent".into(),
                    });
                }
            }
        }
        staged = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> SessionId {
        SessionId::new()
    }

    #[test]
    fn a_transcript_waits_until_it_is_ended_and_its_recording_goes_then() {
        let mut t = Transcriptions::default();
        let s = session();
        let file = PathBuf::from("/r/a.m4a");
        assert_eq!(
            t.start(s, file.clone()),
            [Request::Transcribe {
                req: 1,
                recording: file.clone()
            }]
        );
        assert_eq!(t.state(s), Some(TranscriptionState::Transcribing));
        t.answered(
            1,
            Ok(TranscribeResult::Text {
                text: "hello".into(),
            }),
        );
        assert_eq!(t.state(s), Some(TranscriptionState::Ready("hello".into())));
        assert_eq!(t.end(s), [Request::DiscardRecording(file)]);
        assert_eq!(t.state(s), None);
    }

    #[test]
    fn a_failure_keeps_the_recording_to_try_again() {
        let mut t = Transcriptions::default();
        let s = session();
        let file = PathBuf::from("/r/a.m4a");
        t.start(s, file.clone());
        t.answered(1, Ok(TranscribeResult::NotAudio));
        assert_eq!(
            t.state(s),
            Some(TranscriptionState::Failed(
                "the server cannot read this recording".into()
            ))
        );
        assert_eq!(
            t.retry(s),
            Some(Request::Transcribe {
                req: 2,
                recording: file
            })
        );
        // The first request's late answer is not the retry's.
        t.answered(1, Ok(TranscribeResult::TooLarge));
        assert_eq!(t.state(s), Some(TranscriptionState::Transcribing));
        assert_eq!(t.retry(s), None, "only a failure is tried again");
        t.answered(2, Err(TransportError::BadStatus(400)));
        assert_eq!(
            t.state(s),
            Some(TranscriptionState::Failed(
                TransportError::BadStatus(400).to_string()
            ))
        );
    }

    #[test]
    fn ending_one_under_way_cancels_it_and_a_second_recording_meanwhile_is_dropped() {
        let mut t = Transcriptions::default();
        let s = session();
        let first = PathBuf::from("/r/a.m4a");
        let second = PathBuf::from("/r/b.m4a");
        t.start(s, first.clone());
        assert_eq!(
            t.start(s, second.clone()),
            [Request::DiscardRecording(second.clone())]
        );
        assert_eq!(
            t.end(s),
            [
                Request::CancelTranscription { req: 1 },
                Request::DiscardRecording(first.clone())
            ]
        );
        t.answered(
            1,
            Ok(TranscribeResult::Text {
                text: "late".into(),
            }),
        );
        assert_eq!(
            t.state(s),
            None,
            "an ended transcription's answer is dropped"
        );

        // Over (failed), a new recording replaces it and its file.
        t.start(s, first.clone());
        t.answered(2, Ok(TranscribeResult::Unavailable));
        assert_eq!(
            t.start(s, second.clone()),
            [
                Request::DiscardRecording(first),
                Request::Transcribe {
                    req: 3,
                    recording: second
                }
            ]
        );
    }

    #[test]
    fn sessions_transcribe_apart_and_end_all_ends_each() {
        let mut t = Transcriptions::default();
        let (a, b) = (session(), session());
        t.start(a, "/r/a.m4a".into());
        t.start(b, "/r/b.m4a".into());
        t.answered(2, Ok(TranscribeResult::Text { text: "b".into() }));
        assert_eq!(t.state(a), Some(TranscriptionState::Transcribing));
        assert_eq!(t.state(b), Some(TranscriptionState::Ready("b".into())));
        let mut ended = t.end_all();
        ended.sort_by_key(|r| format!("{r:?}"));
        assert_eq!(
            ended,
            [
                Request::CancelTranscription { req: 1 },
                Request::DiscardRecording("/r/a.m4a".into()),
                Request::DiscardRecording("/r/b.m4a".into()),
            ]
        );
        assert_eq!((t.state(a), t.state(b)), (None, None));
    }

    #[test]
    fn a_new_recording_is_named_under_the_dir_and_the_sweep_empties_it() {
        let tmp = tempfile::tempdir().unwrap();
        let path = new_recording(tmp.path(), "m4a").unwrap();
        assert_eq!(path.parent(), Some(recording_dir(tmp.path()).as_path()));
        assert_eq!(path.extension().unwrap(), "m4a");
        std::fs::write(&path, b"audio").unwrap();
        sweep(tmp.path());
        assert!(!path.exists());
        sweep(&tmp.path().join("nothing here"));
    }
}

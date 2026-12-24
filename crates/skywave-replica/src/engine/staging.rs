//! What staging a message's images and files comes to, and what the outbox
//! makes of it ([`MessageStaged`]); and which draft images the background stager
//! uploads, and how long it waits after a failure ([`DraftStaging`]).

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::time::Duration;

use skywave_proto::ContentHash;

use crate::engine::backoff::Backoff;
use crate::engine::upload::{FileWrite, ImageStaging};
use crate::model::AttachmentRefusal;
use crate::sync_messages::SendOutcome;
use crate::transport::TransportError;

/// What staging a message's images, then its files, came to.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStaged {
    /// Go on: every image is staged, or a low disk stopped the uploads; every
    /// file is in the workdir; or the message has none.
    Post,
    /// The message cannot be posted, and why.
    Refused(AttachmentRefusal),
    /// The user took the message back meanwhile: it is not posted.
    Withdrawn,
    /// The workdir holds other content at file `position`'s name, with the
    /// hash `existing`: the message cannot be posted.
    Exists {
        position: usize,
        existing: ContentHash,
    },
    /// An upload gave up ([`Uploaded::GaveUp`](crate::engine::upload::Uploaded::GaveUp)):
    /// send the message again later, staging from the start.
    StartOver,
}

/// What the outbox does with a message once its images and files are staged.
#[must_use]
#[derive(Debug, Clone, PartialEq)]
pub enum MessagePosting {
    /// Send its request.
    Post,
    /// It is over without a request: report this.
    Settle(SendOutcome),
    /// Wait out a resend's backoff
    /// ([`Resends::upload_gave_up`](crate::engine::outbox::Resends::upload_gave_up)),
    /// then send it again.
    StartOver,
}

impl MessageStaged {
    /// Whether staging goes on to the message's next image (`Continue`), or
    /// is over (`Break`), now that one image's staging came to `staging`. A
    /// low disk stops the uploads and lets the message go on: the server then
    /// refuses it with a stored `DiskLow` rejection like any message on a low
    /// disk, where waiting here would hold up the one outbox, interrupts and
    /// approvals included.
    pub fn after_image(staging: ImageStaging) -> ControlFlow<MessageStaged> {
        match staging {
            ImageStaging::Staged => ControlFlow::Continue(()),
            ImageStaging::DiskLow => ControlFlow::Break(MessageStaged::Post),
            ImageStaging::Refused(reason) => ControlFlow::Break(MessageStaged::Refused(reason)),
            ImageStaging::GaveUp => ControlFlow::Break(MessageStaged::StartOver),
        }
    }

    /// Whether writing goes on to the message's next file (`Continue`), or
    /// is over (`Break`), now that writing the file at `position` came to
    /// `write`.
    pub fn after_file(position: usize, write: FileWrite) -> ControlFlow<MessageStaged> {
        match write {
            FileWrite::Written => ControlFlow::Continue(()),
            FileWrite::Exists(existing) => {
                ControlFlow::Break(MessageStaged::Exists { position, existing })
            }
            FileWrite::Refused(reason) => ControlFlow::Break(MessageStaged::Refused(reason)),
            FileWrite::GaveUp => ControlFlow::Break(MessageStaged::StartOver),
        }
    }

    /// What the outbox does with a message whose staging came to `self`.
    /// `taken_back` is whether the user took it back, read just before its
    /// request would leave. An image or file that cannot be staged or
    /// written settles it, final and never posted; one taken back is
    /// [`SendOutcome::Unsent`], and the outbox tells it was taken back.
    pub fn posting(self, taken_back: bool) -> MessagePosting {
        match self {
            MessageStaged::Withdrawn => MessagePosting::Settle(SendOutcome::Unsent),
            MessageStaged::Post | MessageStaged::StartOver if taken_back => {
                MessagePosting::Settle(SendOutcome::Unsent)
            }
            MessageStaged::Post => MessagePosting::Post,
            MessageStaged::StartOver => MessagePosting::StartOver,
            MessageStaged::Refused(reason) => {
                MessagePosting::Settle(SendOutcome::AttachmentRefused(reason))
            }
            MessageStaged::Exists { position, existing } => {
                MessagePosting::Settle(SendOutcome::FileExists { position, existing })
            }
        }
    }
}

/// What the draft stager does after one image.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftStep {
    /// Go on to the next image.
    Next,
    /// Stop this round, and wait this long (or until a draft gains images)
    /// before the next.
    Wait(Duration),
}

/// The background stager's bookkeeping for one connection: which draft images
/// it is done with, and its failures in a row.
///
/// Each image is staged once per connection. Being done only stops the stager
/// from repeating itself; nothing else trusts it: the outbox still checks
/// every image before it posts a message, since the server unlinks the staged
/// files a message uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftStaging {
    done: HashSet<ContentHash>,
    failures: u32,
}

impl DraftStaging {
    /// The images of `drafts` the stager is not done with, in order.
    pub fn wanted(&self, drafts: Vec<ContentHash>) -> Vec<ContentHash> {
        drafts
            .into_iter()
            .filter(|sha| !self.done.contains(sha))
            .collect()
    }

    /// What to do now that staging image `sha` came to `staging`. A staged,
    /// refused or low-disk image is done, and a refused one left for the
    /// outbox to report when its message is sent. An upload that gave up, or
    /// a transport error, waits a backoff (`unit` is its random value,
    /// [`Backoff::delay`]) and tries the image again: it never ends the
    /// connection, as the pull is what notices a dead link. An image done
    /// starts the failures over.
    pub fn staged(
        &mut self,
        sha: ContentHash,
        staging: &Result<ImageStaging, TransportError>,
        backoff: &Backoff,
        unit: f64,
    ) -> DraftStep {
        match staging {
            Ok(ImageStaging::Staged | ImageStaging::DiskLow | ImageStaging::Refused(_)) => {
                self.done.insert(sha);
                self.failures = 0;
                DraftStep::Next
            }
            Ok(ImageStaging::GaveUp) | Err(_) => {
                self.failures = self.failures.saturating_add(1);
                DraftStep::Wait(backoff.delay(self.failures, unit))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(name: &str) -> ContentHash {
        ContentHash::of(name.as_bytes())
    }

    #[test]
    fn a_low_disk_stops_the_images_but_lets_the_message_go_on() {
        assert_eq!(
            MessageStaged::after_image(ImageStaging::Staged),
            ControlFlow::Continue(())
        );
        assert_eq!(
            MessageStaged::after_image(ImageStaging::DiskLow),
            ControlFlow::Break(MessageStaged::Post)
        );
        let missing = AttachmentRefusal::Missing;
        assert_eq!(
            MessageStaged::after_image(ImageStaging::Refused(missing)),
            ControlFlow::Break(MessageStaged::Refused(missing))
        );
        assert_eq!(
            MessageStaged::after_image(ImageStaging::GaveUp),
            ControlFlow::Break(MessageStaged::StartOver)
        );
    }

    #[test]
    fn a_file_that_cannot_be_written_stops_the_files() {
        assert_eq!(
            MessageStaged::after_file(0, FileWrite::Written),
            ControlFlow::Continue(())
        );
        let existing = sha("other");
        assert_eq!(
            MessageStaged::after_file(2, FileWrite::Exists(existing)),
            ControlFlow::Break(MessageStaged::Exists {
                position: 2,
                existing
            })
        );
        let unwritten = AttachmentRefusal::FileNotWritten;
        assert_eq!(
            MessageStaged::after_file(0, FileWrite::Refused(unwritten)),
            ControlFlow::Break(MessageStaged::Refused(unwritten))
        );
        assert_eq!(
            MessageStaged::after_file(0, FileWrite::GaveUp),
            ControlFlow::Break(MessageStaged::StartOver)
        );
    }

    #[test]
    fn a_message_that_cannot_be_staged_is_settled_without_a_request() {
        assert_eq!(MessageStaged::Post.posting(false), MessagePosting::Post);
        let missing = AttachmentRefusal::Missing;
        assert_eq!(
            MessageStaged::Refused(missing).posting(false),
            MessagePosting::Settle(SendOutcome::AttachmentRefused(missing))
        );
        let existing = sha("other");
        assert_eq!(
            MessageStaged::Exists {
                position: 1,
                existing
            }
            .posting(false),
            MessagePosting::Settle(SendOutcome::FileExists {
                position: 1,
                existing
            })
        );
        assert_eq!(
            MessageStaged::StartOver.posting(false),
            MessagePosting::StartOver
        );
    }

    #[test]
    fn a_message_taken_back_is_not_posted() {
        for staged in [
            MessageStaged::Post,
            MessageStaged::StartOver,
            MessageStaged::Withdrawn,
        ] {
            assert_eq!(
                staged.posting(true),
                MessagePosting::Settle(SendOutcome::Unsent),
                "{staged:?}"
            );
        }
        assert_eq!(
            MessageStaged::Withdrawn.posting(false),
            MessagePosting::Settle(SendOutcome::Unsent)
        );
    }

    #[test]
    fn a_draft_image_is_staged_once_per_connection() {
        let mut drafts = DraftStaging::default();
        let backoff = Backoff::default();
        for staging in [
            Ok(ImageStaging::Staged),
            Ok(ImageStaging::DiskLow),
            Ok(ImageStaging::Refused(AttachmentRefusal::Missing)),
        ] {
            assert_eq!(
                drafts.staged(sha("a"), &staging, &backoff, 1.0),
                DraftStep::Next
            );
        }
        assert_eq!(drafts.wanted(vec![sha("a"), sha("b")]), [sha("b")]);
        assert_eq!(DraftStaging::default().wanted(vec![sha("a")]), [sha("a")]);
    }

    #[test]
    fn a_failed_draft_image_waits_longer_each_time_and_is_tried_again() {
        let mut drafts = DraftStaging::default();
        let backoff = Backoff::default();
        let wait = |failures| DraftStep::Wait(backoff.delay(failures, 1.0));
        let timeout = Err(TransportError::Timeout);
        assert_eq!(drafts.staged(sha("a"), &timeout, &backoff, 1.0), wait(1));
        assert_eq!(
            drafts.staged(sha("a"), &Ok(ImageStaging::GaveUp), &backoff, 1.0),
            wait(2)
        );
        assert_eq!(drafts.wanted(vec![sha("a")]), [sha("a")], "not done");

        assert_eq!(
            drafts.staged(sha("a"), &Ok(ImageStaging::Staged), &backoff, 1.0),
            DraftStep::Next
        );
        assert_eq!(
            drafts.staged(sha("b"), &timeout, &backoff, 1.0),
            wait(1),
            "an image done starts the failures over"
        );
    }
}

//! The [`BlobTargetView`] a timeline item, shell run or storage row carries:
//! what may be done to its blob. That and its words are
//! [`skywave_present::blob_actions`]'; this puts them in Dart's shape.

use skywave_present::blob_actions::{
    BlobAction, BlobTarget, delete_confirmation, pending_note, run_target,
};
use skywave_present::text::clean_line;
use skywave_replica::{SessionId, ShellRun};

use crate::signals::BlobTargetView;

/// `target` as Dart offers it.
pub fn target_view(target: &BlobTarget) -> BlobTargetView {
    let offered = |action| target.offers.contains(&action);
    BlobTargetView {
        blob_id: target.blob.0.to_string(),
        can_crop: offered(BlobAction::Crop),
        delete_question: offered(BlobAction::Delete).then(|| delete_confirmation(target.holds)),
        pending_note: target.pending.as_ref().map(pending_note),
        discard_id: target
            .pending
            .filter(|p| p.discardable)
            .map(|p| p.command.0.to_string()),
        title: clean_line(&target.title),
    }
}

/// A shell run's output target, as its row carries it.
pub fn run_target_view(run: &ShellRun, session: SessionId) -> Option<BlobTargetView> {
    run_target(run, session).as_ref().map(target_view)
}

//! Screen pieces several pages show, each built here with its words, so no
//! page and no head works them out again: a blob and where its download
//! stands ([`BlobFacts`]), what may be done to a blob ([`BlobTargetView`]),
//! how a command of this device's stands ([`OutgoingView`]), an approval
//! prompt with the answers it offers ([`ApprovalAsk`]), and why a message's
//! link did not open ([`LinkNotOpened`]).

mod approval;

pub(crate) use approval::seq;
pub use approval::{AlwaysAllow, ApprovalAsk, GivenAnswer, Preview, PreviewLine};

use skywave_present::blob_actions::{BlobAction, BlobTarget, delete_confirmation, pending_note};
use skywave_present::format::{download_state, outgoing_label};
use skywave_present::sections::change_note;
use skywave_present::text::clean_line;
use skywave_replica::{BlobId, BlobState, BlobView, CommandId, Outgoing};

/// A blob behind a section, a file or an output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobFacts {
    /// For `DownloadBlob`.
    pub blob_id: BlobId,
    pub state: BlobStateKind,
    /// Where its download stands: `not downloaded · 4.0 KiB`,
    /// `downloading · 1.0 KiB of 4.0 KiB (25%)`, `downloaded`.
    pub label: String,
    /// `DownloadBlob` would fetch it: not downloaded, or failed.
    pub can_download: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobStateKind {
    NotDownloaded,
    Requested,
    Downloading,
    Paused,
    Failed,
    Available,
}

impl BlobFacts {
    /// `blob` with where its download stands ([`download_state`]), and what
    /// the server did to it said beside that.
    pub fn of(blob: &BlobView) -> BlobFacts {
        let state = match &blob.state {
            BlobState::NotDownloaded { .. } => BlobStateKind::NotDownloaded,
            BlobState::Requested { .. } => BlobStateKind::Requested,
            BlobState::Downloading {
                paused: Some(_), ..
            } => BlobStateKind::Paused,
            BlobState::Downloading { paused: None, .. } => BlobStateKind::Downloading,
            BlobState::Failed { .. } => BlobStateKind::Failed,
            BlobState::Available { .. } => BlobStateKind::Available,
        };
        let label = download_state(&blob.state);
        let label = match change_note(blob) {
            Some(note) => format!("{label} · {note}"),
            None => label,
        };
        BlobFacts {
            blob_id: blob.id,
            state,
            label,
            can_download: can_download(&blob.state),
        }
    }
}

/// A download would fetch a blob in `state`: not downloaded, or failed.
pub(crate) fn can_download(state: &BlobState) -> bool {
    matches!(
        state,
        BlobState::NotDownloaded { .. } | BlobState::Failed { .. }
    )
}

/// The blob a timeline item's output, a shell run's output or a storage
/// row stands for, and what may be done to it: every field is final, so
/// Dart decides nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobTargetView {
    /// For a delete and the crop page: the blob a view shows now, a crop's
    /// after a crop.
    pub blob_id: BlobId,
    /// The crop page is offered.
    pub can_crop: bool,
    /// What to ask before a delete; `None` when it is not offered. Only the
    /// confirmed dialog sends it.
    pub delete_question: Option<String>,
    /// This device's own delete or crop of it on its way, or refused:
    /// `Delete queued`, `Crop failed: …`. Shown instead of the offers.
    pub pending_note: Option<String>,
    /// The command `Discard` takes back, while it still can.
    pub discard_id: Option<CommandId>,
    /// What the crop page calls it.
    pub title: String,
}

impl BlobTargetView {
    /// `target` as a row offers it, in words.
    pub fn of(target: &BlobTarget) -> BlobTargetView {
        let offered = |action| target.offers.contains(&action);
        BlobTargetView {
            blob_id: target.blob,
            can_crop: offered(BlobAction::Crop),
            delete_question: offered(BlobAction::Delete).then(|| delete_confirmation(target.holds)),
            pending_note: target.pending.as_ref().map(pending_note),
            discard_id: target.pending.filter(|p| p.discardable).map(|p| p.command),
            title: clean_line(&target.title),
        }
    }
}

/// A command's delivery state with its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingView {
    pub state: OutgoingState,
    /// `queued`, `sending`, `accepted`, `failed: <why>`.
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutgoingState {
    Queued,
    Sending,
    Accepted,
    Failed,
}

impl OutgoingView {
    /// Where `outgoing` stands, and its label.
    pub fn of(outgoing: &Outgoing) -> OutgoingView {
        OutgoingView {
            state: match outgoing {
                Outgoing::Queued => OutgoingState::Queued,
                Outgoing::Sending => OutgoingState::Sending,
                Outgoing::Accepted(_) => OutgoingState::Accepted,
                Outgoing::Failed(_) => OutgoingState::Failed,
            },
            label: outgoing_label(outgoing),
        }
    }
}

/// Why the head could not open a link in what the agent wrote, as every
/// page that shows one says it. The head reports only a failure; its dialog
/// keeps the link to copy.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkNotOpened {
    #[error("The link did not open: no app on this device opens it. Copy it instead.")]
    NoApp,
    /// `reason` is the system's, as the head gave it.
    #[error("The link did not open on this device: {reason}. Copy it instead.")]
    Refused { reason: String },
}

impl LinkNotOpened {
    /// The failure for the system's `reason`; `None` when the system only
    /// said no app opens the link.
    pub fn of(reason: Option<String>) -> LinkNotOpened {
        match reason {
            Some(reason) => LinkNotOpened::Refused { reason },
            None => LinkNotOpened::NoApp,
        }
    }
}

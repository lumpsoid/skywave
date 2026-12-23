use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::crop::BlobTargetView;

/// A storage-page intent from Dart, answered with a [`StorageShown`] while
/// the page is open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum StorageIntent {
    /// The page is on screen: asks the server and this device for their
    /// reports. `epoch` is the last `HubFailed::epoch` Dart saw (0 before
    /// any). `visit` tells this opening from every other of this run of the
    /// app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing. The list picked is kept, and a reclaim goes on.
    Close { visit: u32 },
    /// Ask for both reports again.
    Refresh,
    /// Give the server's free space back to its disk, where offered.
    ReclaimServer,
    /// Give this device's free space back to its disk, where offered.
    ReclaimDevice,
    /// List what is stored by `grouping`.
    PickGrouping { grouping: StorageGroupingView },
    /// Tick the session's row, or take its tick away.
    Tick { session_id: String, ticked: bool },
    /// Take every tick away.
    ClearTicks,
    /// Archive a selection's `archive`.
    Archive { session_ids: Vec<String> },
    /// Remove from this device the sessions of a selection's `remove`, once
    /// its question was answered yes.
    Remove { session_ids: Vec<String> },
    /// Delete on the server and every device the sessions of a selection's
    /// `delete_everywhere`, once its question was answered yes.
    DeleteEverywhere { session_ids: Vec<String> },
    /// Delete a row's blob, once its `delete_question` was answered yes.
    DeleteBlob { blob_id: String },
    /// Take back the deletion or crop a row's `discard_id` names.
    Discard { command_id: String },
}

/// What the storage page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
#[expect(
    clippy::large_enum_variant,
    reason = "one screen at a time, sent whole; boxing gains nothing"
)]
pub enum StorageShown {
    /// What the server and this device keep, and one list of it.
    Storage {
        /// Asking, offline or failed; `None` once the server's report is
        /// fresh.
        status_label: Option<String>,
        /// The server's disk; `None` until its first report.
        server: Option<StorageStoreView>,
        /// Reading or failed; `None` once this device's report is fresh.
        device_status_label: Option<String>,
        /// This device's disk; `None` until its first report.
        device: Option<StorageStoreView>,
        /// Which list the rows are; `PickGrouping` picks it.
        grouping: StorageGroupingView,
        /// Largest first.
        rows: Vec<StorageRowView>,
        /// What an empty list says; `None` when it has rows or there is no
        /// report.
        empty_label: Option<String>,
        /// The ticked sessions; `None` with none ticked, and on the other
        /// lists.
        selection: Option<StorageSelectionView>,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum StorageGroupingView {
    Sessions,
    Blobs,
    ShellRuns,
}

/// What one disk holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StorageStoreView {
    /// What takes the disk, for a stacked bar.
    pub kinds: Vec<StorageKindView>,
    /// The one that matters most first.
    pub totals: Vec<StorageTotalView>,
    pub reclaim: StorageReclaimView,
}

/// Whether a database's free space can be given back to its disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum StorageReclaimView {
    /// There is none.
    Nothing,
    /// `size` of it, as `2.0 MiB`.
    Offered {
        size: String,
    },
    Running,
}

/// One part of a stacked bar: `Database`, `Blobs`, ….
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StorageKindView {
    pub label: String,
    /// The bytes, for the bar's fractions. `i64` because Dart reads big
    /// integers as one; Rust clamps to `i64::MAX`.
    pub bytes: i64,
    /// `18.6 GiB`.
    pub size: String,
}

/// One total: `Free`, `Database`, ….
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StorageTotalView {
    pub label: String,
    /// `18.6 GiB`, `none (logs to stderr)`.
    pub value: String,
}

/// One row: a session, a blob or a shell run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StorageRowView {
    /// A session's title, or `$ command`.
    pub label: String,
    /// What makes up the size.
    pub detail: String,
    /// `2.0 MiB`.
    pub size: String,
    /// The blob a blob or shell run row stands for, and what may be done
    /// to it; `None` for a session row and a run kept as no blob.
    pub target: Option<BlobTargetView>,
    /// The session of a session's row; `None` for other rows.
    pub session: Option<StorageSessionView>,
}

/// The session a row stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StorageSessionView {
    pub session_id: String,
    /// A tap opens it: it is in this device's replica.
    pub opens: bool,
    pub ticked: bool,
}

/// The ticked sessions and what may be done to them at once. Each action
/// names its sessions back to Rust.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StorageSelectionView {
    pub count: u32,
    /// Those to archive; empty when all are archived.
    pub archive: Vec<String>,
    /// Removing from this device; `None` when none may be.
    pub remove: Option<StorageQuestionView>,
    /// Deleting on the server and every device; `None` when none may be.
    pub delete_everywhere: Option<StorageQuestionView>,
}

/// What to ask before `session_ids` are lost for good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StorageQuestionView {
    pub session_ids: Vec<String>,
    /// What is lost and where, the sessions one per line.
    pub text: String,
}

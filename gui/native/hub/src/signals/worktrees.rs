use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

/// A worktrees-page intent from Dart, answered with a [`WorktreesShown`]
/// while the page is open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum WorktreesIntent {
    /// The page is on screen: asks the server for the list. `epoch` is the
    /// last `HubFailed::epoch` Dart saw (0 before any). `visit` tells this
    /// opening from every other of this run of the app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Ask the server for the list again.
    Refresh,
    /// Remove the session's worktree and delete its branch: a `remove` the
    /// screen offers.
    RemoveWorktree { session_id: String },
}

/// What the worktrees page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum WorktreesShown {
    /// Every git worktree of the repositories sessions' worktrees came from.
    List {
        /// Asking, offline or failed; `None` once the list is fresh.
        status_label: Option<String>,
        /// In the order to show.
        repos: Vec<WorktreeRepoView>,
        /// What an empty list says; `None` when it has repos or there is no
        /// list.
        empty_label: Option<String>,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

/// One repository of the worktrees page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorktreeRepoView {
    /// The repository's main working tree's path.
    pub repo: String,
    /// Why the list is short or missing (more, gone, git failed).
    pub note: Option<String>,
    /// In the order to show.
    pub worktrees: Vec<WorktreeView>,
}

/// One git worktree of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorktreeView {
    pub path: String,
    /// The branch, `detached at <sha>` when none is checked out.
    pub branch: String,
    pub tags: Vec<WorktreeTagView>,
    /// Its sessions that are not archived, latest message first.
    pub sessions: Vec<WorktreeSessionView>,
    /// Its archived sessions, latest message first.
    pub archived: Vec<WorktreeSessionView>,
    /// The session to send `RemoveWorktree` for; `None` when it can't be
    /// removed from here.
    pub remove: Option<WorktreeSessionView>,
    /// A removal on its way or failed; `None` when none or settled.
    pub removal_label: Option<String>,
}

/// Something true of a worktree; Dart words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum WorktreeTagView {
    /// The repository's main working tree.
    Main,
    /// Its directory is gone.
    Missing,
    UncommittedChanges,
    /// Its status could not be read.
    StatusUnknown,
    /// Its branch is merged into the main one.
    Merged,
    NotMerged,
}

/// A session named on the worktrees page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorktreeSessionView {
    pub session_id: String,
    pub title: String,
}

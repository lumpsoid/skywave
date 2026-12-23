use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::screen::AgentState;

/// A session-list intent from Dart, answered with a [`SessionsShown`] while
/// the page is open. The list is open for as long as the app shows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum SessionsIntent {
    /// The page is on screen, on `list`. `epoch` is the last
    /// `HubFailed::epoch` Dart saw (0 before any). `visit` tells this opening
    /// from every other of this run of the app.
    Open {
        epoch: u32,
        visit: u32,
        list: ListKindView,
    },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Show `list` instead.
    Show { list: ListKindView },
    /// Archive the session, or bring it back.
    SetArchived { session_id: String, archived: bool },
    /// Rename the session; a blank `name` restores the default title.
    Rename { session_id: String, name: String },
    /// Ignored where the row does not offer it (`deletable`,
    /// `deletable_everywhere`). Ask the user first.
    Delete {
        session_id: String,
        from: DeleteFromView,
    },
    /// Remove the session's git worktree and delete its branch; ignored
    /// unless `removable`. Ask the user first.
    RemoveWorktree { session_id: String },
    /// Start a session in this one's workdir; Rust then opens it.
    CreateLike { session_id: String },
    /// Take the refused creation off the list; ignored unless `dismissable`.
    Dismiss { command_id: String },
}

/// What the session list shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Serialize, RustSignal)]
pub enum SessionsShown {
    /// A list, sent whole whenever it changes.
    List {
        /// The one these rows are of.
        list: ListKindView,
        /// Most recently active first.
        rows: Vec<SessionRowView>,
        /// The same rows by project, for a list laid out by project.
        groups: Vec<SessionGroupView>,
        /// Sessions this device asked for that are not in the replica yet,
        /// or that the server refused; oldest first.
        creating: Vec<CreatingView>,
        /// What an empty list says; `None` when it has rows.
        empty_label: Option<String>,
        /// A new session can be started from here.
        can_create: bool,
        /// Mark the archived rows: this list mixes them with active ones.
        marks_archived: bool,
    },
    /// The page keeps the list it showed and says `message` until the user's
    /// next intent there.
    Failed { message: String },
}

/// Which sessions a list has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum ListKindView {
    Active,
    Archived,
    /// Active and archived together.
    All,
}

/// Where a session is deleted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum DeleteFromView {
    ThisDevice,
    /// The server and every device.
    Everywhere,
}

/// One session on a list.
#[derive(Debug, Clone, PartialEq, Serialize, SignalPiece)]
pub struct SessionRowView {
    pub session_id: String,
    pub title: String,
    /// What the rename field starts with: the name, or empty for a default
    /// title.
    pub rename_initial: String,
    /// This device's rename on its way, or why it failed; `None` once
    /// settled.
    pub rename: Option<NoteView>,
    pub workdir: Option<String>,
    /// The workdir's last component, `skywave`, for a narrow list.
    pub workdir_name: Option<String>,
    /// The branch of the git worktree the session runs in.
    pub branch: Option<String>,
    pub state: AgentState,
    /// The agent's error, when it errored.
    pub error: Option<String>,
    /// Agent output this device has not seen.
    pub unread: u32,
    /// `1 approval pending`; `None` for none.
    pub approvals_label: Option<String>,
    /// This device keeps an unsent message for it.
    pub has_draft: bool,
    /// What it has cost: `$1.27`.
    pub cost_label: Option<String>,
    /// `5 min ago` for the last day, then local `2026-10-31 16:02`.
    pub last_activity_label: String,
    /// `importing history…` while an adopted conversation's history is
    /// still arriving; `None` otherwise.
    pub importing_label: Option<String>,
    pub archived: bool,
    /// It can be deleted from this device.
    pub deletable: bool,
    /// It can be deleted from the server too.
    pub deletable_everywhere: bool,
    /// Why an archived one can't be deleted yet.
    pub delete_blocked_label: Option<String>,
    /// Its worktree can be removed.
    pub removable: bool,
    /// The session's worktree was removed; its work is refused.
    pub worktree_removed: bool,
}

/// How something this device asked for stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct NoteView {
    pub label: String,
    /// It was refused, or can't be sent.
    pub failed: bool,
}

/// The rows of one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SessionGroupView {
    /// Tells this project from the others.
    pub key: String,
    /// The repository's or directory's last component, `skywave`; `no
    /// directory` for the rows with none.
    pub name: String,
    /// Positions in the list's rows, in their order.
    pub rows: Vec<u32>,
}

/// A session this device asked for, not in the replica yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct CreatingView {
    /// The session it creates: a tap opens its page.
    pub session_id: String,
    pub command_id: String,
    pub workdir: String,
    /// `waits for the server`, `created, syncing…`, why it was refused.
    pub note: NoteView,
    /// It was refused, and `Dismiss` takes it off the list.
    pub dismissable: bool,
}

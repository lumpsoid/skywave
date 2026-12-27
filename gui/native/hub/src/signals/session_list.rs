use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::AgentState;

/// A session-list intent from Dart, answered with a [`SessionsShown`] while
/// the page is open. The page stays for as long as the app shows, covered
/// while another is over it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum SessionsIntent {
    /// The page is on screen, on the list it showed last. `epoch` is the
    /// last `HubFailed::epoch` Dart saw (0 before any). `visit` tells this
    /// page from every other of this run of the app: one that was covered
    /// opens with the same one, and has its new-session prompt back.
    Open { epoch: u32, visit: u32 },
    /// Another page covers the page of `visit`: it is sent nothing until its
    /// next `Open`, and its new-session prompt stays. One that comes after
    /// another page's `Open` changes nothing.
    Cover { visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Show `list` instead.
    Show { list: ListKindView },
    /// Back on the page while `can_go_back`: shows the active list.
    Back,
    /// Lay every list out as one plain list (`on`), or by project.
    SetPlain { on: bool },
    /// Archive the session, or bring it back.
    SetArchived { session_id: String, archived: bool },
    /// Rename the session; a blank `name` restores the default title.
    Rename { session_id: String, name: String },
    /// Ignored where the row's `delete` does not offer it. Ask the user
    /// first.
    Delete {
        session_id: String,
        from: DeleteFromView,
    },
    /// Remove the session's git worktree and delete its branch; ignored
    /// unless `removable`. Ask the user first.
    RemoveWorktree { session_id: String },
    /// Start a session in this one's workdir; Rust then opens it.
    /// `new_session_id` is the list's `next_session_id`, so a second tap
    /// starts none.
    CreateLike {
        session_id: String,
        new_session_id: String,
    },
    /// Take the refused creation off the list; ignored unless `dismissable`.
    Dismiss { command_id: String },
    /// Open the new-session prompt. Only over the active list; an open one
    /// stays as it is.
    CreateOpen,
    /// What the user did in the new-session prompt.
    Create { intent: CreatePromptIntent },
    /// Close the new-session prompt, and the picker over it.
    CreateClose,
    /// Open the picker of the server agent's conversations over the prompt,
    /// or list them again while it is open.
    ConversationsOpen,
    /// Continue the listed conversation in a new session in its workdir,
    /// which Rust then opens. One no longer listed is ignored.
    ConversationPick { conversation_id: String },
    /// Close the conversation picker; the new-session prompt stays.
    ConversationsClose,
}

/// What the user did in a [`CreatePrompt`], the session list's or the one that
/// recreates a refused session. An edit names the `input_rev` its field was
/// filled at: one made on an older fill changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum CreatePromptIntent {
    WorkdirTyped {
        rev: u32,
        workdir: String,
    },
    ConversationTyped {
        rev: u32,
        conversation: String,
    },
    WorktreeTyped {
        rev: u32,
        worktree: String,
    },
    /// Tab: go into the highlighted row, else fill or list again.
    Complete,
    /// Move the highlight: down from none highlights the first row, up from
    /// the first returns to none.
    Move {
        up: bool,
    },
    /// A tap on a row: go into the candidate `path`. One that can't be chosen
    /// (stale, or no longer listed) is ignored.
    Enter {
        path: String,
    },
    /// Enter: go into the highlighted row, else create the session.
    Accept,
    /// Esc: take the highlight away, else close the prompt.
    Cancel,
}

/// What the session list shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Serialize, RustSignal)]
#[expect(
    clippy::large_enum_variant,
    reason = "one at a time, sent whole; boxing gains nothing"
)]
pub enum SessionsShown {
    /// A list, sent whole whenever it changes.
    List {
        /// The one these rows are of: the page's tab, kept while away.
        list: ListKindView,
        /// Back shows the active list first (`Back`).
        can_go_back: bool,
        /// Lay the rows out as one plain list, not by `groups`.
        plain: bool,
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
        /// The new-session prompt, while it is open.
        new_session: Option<NewSessionView>,
        /// The session the page's last create made: open it, once, as each
        /// create names another. `None` again after the page's next `Open`.
        opened_id: Option<String>,
        /// The id a row's New session here starts its session with:
        /// `CreateLike` sends it back. Another once one is started.
        next_session_id: String,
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
    /// What a screen reader says of `rename`: `rename queued`.
    pub rename_spoken: Option<String>,
    pub workdir: Option<String>,
    /// The workdir's last component, `skywave`, for a narrow list.
    pub workdir_name: Option<String>,
    /// The branch of the git worktree the session runs in.
    pub branch: Option<String>,
    pub state: AgentState,
    /// A marker says `state` already (`approvals_label`, `error`): a screen
    /// reader leaves the state out.
    pub marks_state: bool,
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
    /// What its Delete… offers.
    pub delete: DeleteOfferView,
    /// Its worktree can be removed.
    pub removable: bool,
    /// The session's worktree was removed; its work is refused.
    pub worktree_removed: bool,
}

/// What a row's Delete… offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum DeleteOfferView {
    /// No Delete…: only an archived session can be deleted.
    None,
    /// Delete… is dimmed, with `reason` beside it.
    Blocked { reason: String },
    /// Delete… asks where from: this device, or `everywhere` too.
    Offered { everywhere: bool },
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

/// The new-session prompt over the list, and what is open over it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct NewSessionView {
    pub prompt: CreatePrompt,
    /// The picker of the server agent's conversations, while it is open.
    pub conversations: Option<ConversationsView>,
}

/// The new-session prompt: a server workdir with completion, and the
/// optional outside conversation id and worktree branch. The session page
/// shows the same one to recreate its refused session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct CreatePrompt {
    /// The input as the hub last set it; Dart overwrites its field only
    /// when `input_rev` changes (a completion filled it in).
    pub input: String,
    /// Changes when a user action (Tab, Enter, a tap) rewrote the input;
    /// never on a reply. An edit names it ([`CreatePromptIntent`]).
    pub input_rev: u32,
    /// Why the workdir was refused, until it is edited; shown under it.
    pub workdir_problem: Option<String>,
    /// The candidate list; `None` while nothing completes the workdir.
    pub popup: Option<CompletionPopup>,
    /// The line under the workdir: the completion's status, else the keys
    /// that apply to the highlight.
    pub status_line: String,
    /// The conversation id as the hub last set it: empty, or the refused
    /// create's when recreating. Dart overwrites its field only when
    /// `input_rev` changes, like `input`.
    pub conversation: String,
    /// The worktree branch as the hub last set it; written into its field
    /// the same way as `conversation`.
    pub worktree: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct CompletionPopup {
    pub candidates: Vec<CandidateView>,
    /// The highlighted candidate; none until ↓ (Enter then creates).
    pub selected: Option<u32>,
    /// The candidates are for an earlier input while a new directory loads:
    /// shown dimmed, and they cannot be highlighted or chosen.
    pub stale: bool,
    /// A listing is pending: Dart shows a progress bar.
    pub loading: bool,
    /// `no matching directories`, when there are no candidates.
    pub empty_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct CandidateView {
    /// Names the row for `Enter`; not cleaned for showing.
    pub path: String,
    /// The text a row shows: for a server listing under the input's
    /// directory, the name past it; otherwise the full path.
    pub label: String,
    /// From recent workdirs, not the server's listing.
    pub recent: bool,
}

/// The conversations the server's agent keeps, to continue one in a new
/// session: newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ConversationsView {
    pub rows: Vec<ConversationRowView>,
    /// `listing…`, `only the newest are listed`; `None` otherwise.
    pub status_label: Option<String>,
    /// What an empty picker says: asking, none under the roots, or why
    /// the server cannot list (`offline · …`, `can't list conversations:
    /// …`); `None` when it has rows.
    pub empty_label: Option<String>,
    /// `empty_label` says why the server could not list: a warning.
    pub unavailable: bool,
}

/// One conversation of the picker. `ConversationPick` continues it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ConversationRowView {
    /// The agent's id for it, for `ConversationPick`.
    pub conversation_id: String,
    /// The agent's title, else its first prompt, else its id.
    pub title: String,
    /// `…/personal/skywave · 3 h ago · 42 messages`.
    pub detail: String,
    /// `already in Skywave: “fix the flaky test”`, `continued in …`;
    /// `None` when Skywave has it nowhere.
    pub link_label: Option<String>,
    /// The session running it now, to open instead (`OpenSession`).
    pub session_id: Option<String>,
}

//! The page's rows: what each session says and offers, and the project it
//! is grouped under.

use chrono::{DateTime, TimeZone, Utc};
use skywave_present::format::{IMPORTING_HISTORY, activity_label, dir_name, dollars};
use skywave_present::policy::dismissable;
use skywave_present::session_list::by_repo;
use skywave_present::text::clean_line;
use skywave_replica::{
    CommandId, Outgoing, PendingSession, SessionId, SessionListView, SessionRow, SessionState,
};

use super::wording;

/// One session.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: SessionId,
    pub title: String,
    /// What a rename starts from: its name, or empty for a default title.
    pub rename_initial: String,
    /// This device's rename on its way, or why it failed.
    pub rename: Option<Note>,
    pub workdir: Option<String>,
    /// The workdir's last component, for a narrow list.
    pub workdir_name: Option<String>,
    /// The branch of the git worktree it runs in.
    pub branch: Option<String>,
    pub state: RowState,
    /// The agent's error, when it errored.
    pub error: Option<String>,
    /// Agent output this device has not seen.
    pub unread: u64,
    /// `1 approval pending`; `None` for none.
    pub approvals: Option<String>,
    /// This device keeps an unsent message for it.
    pub has_draft: bool,
    /// What it has cost: `$1.27`.
    pub cost: Option<String>,
    /// `5 min ago` for the last day, then the local date and time.
    pub last_activity: String,
    /// `importing history…` while an adopted conversation's still arrives.
    pub importing: Option<String>,
    pub archived: bool,
    /// It can be deleted from this device.
    pub deletable: bool,
    /// It can be deleted from the server too.
    pub deletable_everywhere: bool,
    /// Why an archived one can't be deleted yet.
    pub delete_blocked: Option<String>,
    /// Its worktree can be removed now: not while a removal is on its way.
    pub removable: bool,
    /// Its worktree is gone: work for it is refused.
    pub worktree_removed: bool,
}

/// What a session's agent does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Idle,
    /// In a turn, or running background work.
    Working,
    AwaitingApproval,
    Errored,
    Stopped,
}

/// How something this device asked for stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub label: String,
    /// It was refused, or can't be sent.
    pub failed: bool,
}

/// The rows of one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The repository, else the directory; empty for rows with none.
    pub key: String,
    pub name: String,
    /// Positions in [`SessionsScreen::rows`](super::SessionsScreen::rows),
    /// in that order.
    pub rows: Vec<usize>,
}

/// A session this device asked for that is not in the replica yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Creating {
    /// The session it creates.
    pub id: SessionId,
    pub command: CommandId,
    pub workdir: String,
    pub note: Note,
    /// It was refused, and can be taken off the list.
    pub dismissable: bool,
}

/// The row of `row` as of `now`, dates in `tz`; `removable` when its
/// worktree can be removed now ([`WorktreeSession::removable`]).
///
/// [`WorktreeSession::removable`]: skywave_replica::WorktreeSession::removable
pub(super) fn row<Tz: TimeZone>(
    row: &SessionRow,
    removable: bool,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Row
where
    Tz::Offset: std::fmt::Display,
{
    let title = clean_line(&row.title);
    Row {
        id: row.id,
        rename_initial: if row.named {
            row.title.clone()
        } else {
            String::new()
        },
        rename: row.rename.as_ref().and_then(wording::rename_note),
        workdir: row.workdir.as_deref().map(clean_line),
        workdir_name: row.workdir.as_deref().map(|w| clean_line(dir_name(w))),
        branch: row.worktree.as_ref().map(|w| clean_line(&w.branch)),
        state: state(&row.state),
        error: match &row.state {
            SessionState::Errored(info) => Some(clean_line(&info.message)),
            SessionState::Idle
            | SessionState::AgentWorking
            | SessionState::BackgroundWork
            | SessionState::AwaitingApproval(_)
            | SessionState::Stopped => None,
        },
        unread: row.unread,
        approvals: wording::approvals(row.pending_approvals),
        has_draft: row.has_draft,
        cost: row.cost_usd.map(dollars),
        last_activity: activity_label(row.last_activity, now, tz),
        importing: row.importing.then(|| IMPORTING_HISTORY.to_owned()),
        archived: row.archived,
        deletable: row.deletable,
        deletable_everywhere: row.deletable_everywhere,
        delete_blocked: (row.archived && !row.deletable).then(|| wording::delete_blocked(&title)),
        removable,
        worktree_removed: row.worktree_removed,
        title,
    }
}

/// The projects of `sessions`, in the order of each one's first session.
pub(super) fn groups(sessions: &[SessionRow]) -> Vec<Group> {
    by_repo(sessions)
        .into_iter()
        .map(|group| Group {
            key: group.key.to_owned(),
            name: wording::group_name(group.key),
            rows: group
                .rows
                .iter()
                .filter_map(|row| sessions.iter().position(|s| s.id == row.id))
                .collect(),
        })
        .collect()
}

/// The sessions of `list` still being created, oldest first. Only the oldest
/// refused one can be dismissed.
pub(super) fn creating(list: &SessionListView) -> Vec<Creating> {
    let dismissable = dismissable(list).map(|pending| pending.command_id);
    list.creating
        .iter()
        .map(|pending: &PendingSession| Creating {
            id: pending.session_id,
            command: pending.command_id,
            workdir: clean_line(&pending.workdir),
            note: Note {
                label: wording::creating(pending),
                failed: matches!(pending.outgoing, Outgoing::Failed(_)),
            },
            dismissable: dismissable == Some(pending.command_id),
        })
        .collect()
}

fn state(state: &SessionState) -> RowState {
    match state {
        SessionState::Idle => RowState::Idle,
        SessionState::AgentWorking | SessionState::BackgroundWork => RowState::Working,
        SessionState::AwaitingApproval(_) => RowState::AwaitingApproval,
        SessionState::Errored(_) => RowState::Errored,
        SessionState::Stopped => RowState::Stopped,
    }
}

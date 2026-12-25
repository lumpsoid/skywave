use skywave_proto::SessionId;

use crate::view::Outgoing;

/// A session as the worktrees page needs it: where it runs, and whether its
/// worktree can go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeSession {
    pub id: SessionId,
    /// The title the session list shows.
    pub title: String,
    /// The directory it runs in; `None` until the log says.
    pub workdir: Option<String>,
    pub archived: bool,
    /// Created in a skywave worktree, so `RemoveWorktree` applies.
    pub worktree: bool,
    pub worktree_removed: bool,
    /// The latest `RemoveWorktree` for this session, until its effect is in
    /// the replica. `None` once the worktree is removed.
    pub removal: Option<Outgoing>,
}

impl WorktreeSession {
    /// Whether its worktree can be removed now: it was created in one, that
    /// one is still there, and no removal of it is on its way. A refused
    /// removal can be asked for again.
    pub fn removable(&self) -> bool {
        self.worktree && !self.worktree_removed && !self.removal_on_its_way()
    }

    /// Whether a removal of its worktree was asked for and not refused.
    pub fn removal_on_its_way(&self) -> bool {
        match self.removal {
            Some(Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_)) => true,
            Some(Outgoing::Failed(_)) | None => false,
        }
    }
}

//! What the page says, in words.

use skywave_present::format::{fail_reason, outgoing_label};
use skywave_proto::{RepoListing, WorktreeEntry, WorktreeList};
use skywave_replica::Outgoing;

use super::Status;

/// What the page says above the list while it has no fresh one; `None` once
/// the list is the server's latest answer. `have` is whether there is a list.
pub(super) fn status_line(status: &Status, have: bool) -> Option<String> {
    match status {
        Status::Fresh => None,
        Status::Asked { .. } if have => Some("Refreshing…".to_owned()),
        Status::Asked { .. } => Some("Asking the server…".to_owned()),
        Status::Offline if have => Some("Offline: this list may be out of date.".to_owned()),
        Status::Offline => Some("Offline: the worktrees are read only when connected.".to_owned()),
        Status::Failed(reason) if have => Some(format!(
            "Refresh failed ({reason}); this list may be out of date."
        )),
        Status::Failed(reason) => Some(format!("Could not read the worktrees: {reason}")),
    }
}

/// What an empty list says; `None` once it has repositories.
pub(super) fn empty_label(list: &WorktreeList) -> Option<String> {
    list.repos
        .is_empty()
        .then(|| "No session runs in a worktree yet.".to_owned())
}

/// Why a repository's list is short or missing; `None` when it is whole.
pub(super) fn listing_note(listing: &RepoListing) -> Option<String> {
    match listing {
        RepoListing::Worktrees { more: true, .. } => Some("More worktrees than shown.".to_owned()),
        RepoListing::Worktrees { more: false, .. } => None,
        RepoListing::Gone => Some("Not a repository any more.".to_owned()),
        RepoListing::Failed { reason } => Some(format!("git failed: {reason}")),
    }
}

/// The checked-out branch; `detached at` the first seven characters of
/// `HEAD` when no branch is checked out, else `detached`.
pub(super) fn branch_label(entry: &WorktreeEntry) -> String {
    match (&entry.branch, &entry.head) {
        (Some(branch), _) => branch.clone(),
        (None, Some(head)) => format!("detached at {}", head.chars().take(7).collect::<String>()),
        (None, None) => "detached".to_owned(),
    }
}

/// A removal of a session's worktree on its way, or why it failed; `None`
/// when there is none or it is settled.
pub(super) fn removal_label(removal: Option<&Outgoing>) -> Option<String> {
    match removal? {
        Outgoing::Accepted(_) => None,
        Outgoing::Failed(reason) => Some(format!("remove failed: {}", fail_reason(*reason))),
        pending => Some(outgoing_label(pending)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::{FailReason, Seq};

    use super::*;

    const HEAD: &str = "1a2b3c4d5e6f708192a3b4c5d6e7f80910111213";

    fn entry() -> WorktreeEntry {
        WorktreeEntry {
            path: "/srv/app.worktrees/feat-x".into(),
            branch: Some("feat-x".into()),
            head: Some(HEAD.into()),
            main: false,
            missing: false,
            dirty: Some(false),
            merged: false,
        }
    }

    #[test]
    fn the_branch_label_names_the_branch_or_the_detached_head() {
        assert_eq!(branch_label(&entry()), "feat-x");
        let detached = WorktreeEntry {
            branch: None,
            ..entry()
        };
        assert_eq!(branch_label(&detached), "detached at 1a2b3c4");
        let unborn = WorktreeEntry {
            branch: None,
            head: None,
            ..entry()
        };
        assert_eq!(branch_label(&unborn), "detached");
    }

    #[test]
    fn the_status_line_says_whether_the_list_is_fresh_in_every_state() {
        let failed = Status::Failed("timed out".into());
        let said = |status: &Status, have| status_line(status, have).unwrap();
        assert_eq!(status_line(&Status::Fresh, true), None);
        assert_eq!(said(&Status::Asked { req: 1 }, false), "Asking the server…");
        assert_eq!(said(&Status::Asked { req: 1 }, true), "Refreshing…");
        assert_eq!(
            said(&Status::Offline, false),
            "Offline: the worktrees are read only when connected."
        );
        assert_eq!(
            said(&Status::Offline, true),
            "Offline: this list may be out of date."
        );
        assert_eq!(
            said(&failed, false),
            "Could not read the worktrees: timed out"
        );
        assert_eq!(
            said(&failed, true),
            "Refresh failed (timed out); this list may be out of date."
        );
    }

    #[test]
    fn a_repository_note_says_why_its_list_is_short_or_missing() {
        assert_eq!(
            listing_note(&RepoListing::Worktrees {
                worktrees: Vec::new(),
                more: true,
            })
            .unwrap(),
            "More worktrees than shown."
        );
        assert_eq!(
            listing_note(&RepoListing::Worktrees {
                worktrees: Vec::new(),
                more: false,
            }),
            None
        );
        assert_eq!(
            listing_note(&RepoListing::Gone).unwrap(),
            "Not a repository any more."
        );
        assert_eq!(
            listing_note(&RepoListing::Failed {
                reason: "exit 128".into(),
            })
            .unwrap(),
            "git failed: exit 128"
        );
    }

    #[test]
    fn a_removal_says_what_is_on_its_way_or_why_it_failed() {
        assert_eq!(removal_label(None), None);
        assert_eq!(removal_label(Some(&Outgoing::Accepted(Seq(4)))), None);
        assert_eq!(removal_label(Some(&Outgoing::Queued)).unwrap(), "queued");
        assert_eq!(removal_label(Some(&Outgoing::Sending)).unwrap(), "sending");
        assert_eq!(
            removal_label(Some(&Outgoing::Failed(FailReason::Undeliverable))).unwrap(),
            "remove failed: the server could not take it"
        );
    }
}

//! The page's rows: which repositories and worktrees, in what order, and what
//! each offers.

use skywave_present::text::clean_line;
use skywave_proto::{RepoListing, RepoWorktrees, WorktreeEntry, WorktreeList};
use skywave_replica::{SessionId, WorktreeSession};

use super::wording;

/// One repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRow {
    /// Its path on the server.
    pub repo: String,
    /// Why its list is short or missing; `None` when it is whole.
    pub note: Option<String>,
    /// Linked worktrees in use first, the main working tree last.
    pub worktrees: Vec<WorktreeRow>,
}

/// One git worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeRow {
    pub path: String,
    /// The checked-out branch, or where `HEAD` is detached.
    pub branch: String,
    /// What is true of it, in the order to show.
    pub tags: Vec<WorktreeTag>,
    /// The active sessions running in it.
    pub sessions: Vec<SessionLink>,
    /// The archived sessions that ran in it.
    pub archived: Vec<SessionLink>,
    /// The session to remove this worktree by; `None` when Skywave did not
    /// make it, it is removed, or a removal of it is on its way.
    pub remove: Option<SessionLink>,
    /// A removal on its way, or why one failed.
    pub removal: Option<String>,
}

/// A session named on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLink {
    pub id: SessionId,
    pub title: String,
}

/// Something true of a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeTag {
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

/// The rows of `list`, with the `sessions` running in each worktree.
/// Repositories with a linked worktree come first, those gone or failed last.
pub(super) fn repo_rows(list: &WorktreeList, sessions: &[WorktreeSession]) -> Vec<RepoRow> {
    let mut repos: Vec<&RepoWorktrees> = list.repos.iter().collect();
    repos.sort_by_key(|repo| repo_rank(repo));
    repos
        .into_iter()
        .map(|repo| repo_row(repo, sessions))
        .collect()
}

/// 0 for a repository with a linked worktree, 1 with only its main one, 2
/// when gone or failed.
fn repo_rank(repo: &RepoWorktrees) -> u8 {
    match &repo.listing {
        RepoListing::Worktrees { worktrees, .. } if worktrees.iter().any(|entry| !entry.main) => 0,
        RepoListing::Worktrees { .. } => 1,
        RepoListing::Gone | RepoListing::Failed { .. } => 2,
    }
}

fn repo_row(repo: &RepoWorktrees, sessions: &[WorktreeSession]) -> RepoRow {
    let mut worktrees: Vec<(bool, WorktreeRow)> = match &repo.listing {
        RepoListing::Worktrees { worktrees, .. } => worktrees
            .iter()
            .map(|entry| (entry.main, worktree_row(entry, sessions)))
            .collect(),
        RepoListing::Gone | RepoListing::Failed { .. } => Vec::new(),
    };
    // `false` sorts first.
    worktrees.sort_by_key(|(main, row)| (*main, row.sessions.is_empty()));
    RepoRow {
        repo: clean_line(&repo.repo),
        note: wording::listing_note(&repo.listing).map(|note| clean_line(&note)),
        worktrees: worktrees.into_iter().map(|(_, row)| row).collect(),
    }
}

fn worktree_row(entry: &WorktreeEntry, sessions: &[WorktreeSession]) -> WorktreeRow {
    let (active, archived): (Vec<&WorktreeSession>, Vec<&WorktreeSession>) = sessions
        .iter()
        .filter(|session| session.workdir.as_deref() == Some(entry.path.as_str()))
        .partition(|session| !session.archived);
    // Active sessions before archived ones.
    let all = || active.iter().chain(&archived).copied();
    WorktreeRow {
        path: clean_line(&entry.path),
        branch: clean_line(&wording::branch_label(entry)),
        tags: tags(entry),
        // Not while a removal is on its way, whichever session asked for it.
        remove: (!all().any(WorktreeSession::removal_on_its_way))
            .then(|| all().find(|session| session.removable()))
            .flatten()
            .map(session_link),
        removal: all().find_map(|session| wording::removal_label(session.removal.as_ref())),
        sessions: active.iter().copied().map(session_link).collect(),
        archived: archived.iter().copied().map(session_link).collect(),
    }
}

fn session_link(session: &WorktreeSession) -> SessionLink {
    SessionLink {
        id: session.id,
        title: clean_line(&session.title),
    }
}

/// Whether it is the main one, whether its directory is missing, its status
/// (unknown when it was not read for a directory that is there), then, but
/// for the main one, whether its branch is merged.
fn tags(entry: &WorktreeEntry) -> Vec<WorktreeTag> {
    let mut tags = Vec::new();
    if entry.main {
        tags.push(WorktreeTag::Main);
    }
    if entry.missing {
        tags.push(WorktreeTag::Missing);
    }
    match entry.dirty {
        Some(true) => tags.push(WorktreeTag::UncommittedChanges),
        None if !entry.missing => tags.push(WorktreeTag::StatusUnknown),
        Some(false) | None => {}
    }
    if !entry.main {
        tags.push(if entry.merged {
            WorktreeTag::Merged
        } else {
            WorktreeTag::NotMerged
        });
    }
    tags
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::DateTime;
    use skywave_replica::Outgoing;

    use super::*;

    fn entry(path: &str) -> WorktreeEntry {
        WorktreeEntry {
            path: path.into(),
            branch: Some("feat-x".into()),
            head: None,
            main: false,
            missing: false,
            dirty: Some(false),
            merged: false,
        }
    }

    fn main_tree(path: &str) -> WorktreeEntry {
        WorktreeEntry {
            main: true,
            merged: true,
            ..entry(path)
        }
    }

    fn repo(path: &str, worktrees: Vec<WorktreeEntry>) -> RepoWorktrees {
        RepoWorktrees {
            repo: path.into(),
            listing: RepoListing::Worktrees {
                worktrees,
                more: false,
            },
        }
    }

    fn rows(repos: Vec<RepoWorktrees>, sessions: &[WorktreeSession]) -> Vec<RepoRow> {
        let list = WorktreeList {
            at: DateTime::UNIX_EPOCH,
            repos,
        };
        repo_rows(&list, sessions)
    }

    /// An active session created in the worktree at `workdir`.
    fn session(title: &str, workdir: &str) -> WorktreeSession {
        WorktreeSession {
            id: SessionId::new(),
            title: title.into(),
            workdir: Some(workdir.into()),
            archived: false,
            worktree: true,
            worktree_removed: false,
            removal: None,
        }
    }

    fn titles(sessions: &[SessionLink]) -> Vec<&str> {
        sessions.iter().map(|s| s.title.as_str()).collect()
    }

    #[test]
    fn worktrees_in_use_lead_and_the_rest_keep_the_server_s_order() {
        let gone = RepoWorktrees {
            repo: "/srv/a-gone".into(),
            listing: RepoListing::Gone,
        };
        let repos = vec![
            gone,
            repo("/srv/b-plain", vec![main_tree("/srv/b-plain")]),
            repo(
                "/srv/c",
                vec![
                    main_tree("/srv/c"),
                    entry("/srv/c.worktrees/old"),
                    entry("/srv/c.worktrees/new"),
                ],
            ),
        ];
        let rows = rows(
            repos,
            &[
                session("main", "/srv/c"),
                session("new", "/srv/c.worktrees/new"),
            ],
        );
        let names: Vec<&str> = rows.iter().map(|r| r.repo.as_str()).collect();
        assert_eq!(names, ["/srv/c", "/srv/b-plain", "/srv/a-gone"]);
        let paths: Vec<&str> = rows[0].worktrees.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(
            paths,
            ["/srv/c.worktrees/new", "/srv/c.worktrees/old", "/srv/c"]
        );
        assert_eq!(rows[2].note.as_deref(), Some("Not a repository any more."));
        assert!(rows[2].worktrees.is_empty());
    }

    #[test]
    fn a_worktree_names_its_sessions_the_archived_ones_apart() {
        let archived = WorktreeSession {
            archived: true,
            ..session("done", "/srv/x")
        };
        let sessions = [
            archived.clone(),
            session("busy", "/srv/x"),
            session("elsewhere", "/srv/y"),
        ];
        let rows = rows(vec![repo("/srv/app", vec![entry("/srv/x")])], &sessions);
        let row = &rows[0].worktrees[0];
        assert_eq!(titles(&row.sessions), ["busy"]);
        assert_eq!(titles(&row.archived), ["done"]);
        // The active one stands for the worktree, whatever the order.
        assert_eq!(row.remove, Some(row.sessions[0].clone()));

        let rows = self::rows(vec![repo("/srv/app", vec![entry("/srv/x")])], &[archived]);
        let row = &rows[0].worktrees[0];
        assert_eq!(row.remove, Some(row.archived[0].clone()));
    }

    #[test]
    fn only_a_worktree_skywave_made_and_did_not_remove_can_go() {
        let plain = WorktreeSession {
            worktree: false,
            ..session("plain", "/srv/x")
        };
        let removed = WorktreeSession {
            worktree_removed: true,
            ..session("removed", "/srv/x")
        };
        let rows = rows(
            vec![repo("/srv/app", vec![entry("/srv/x")])],
            &[plain, removed],
        );
        assert_eq!(rows[0].worktrees[0].remove, None);
    }

    #[test]
    fn a_removal_shows_whichever_session_it_was_asked_by() {
        let asked = WorktreeSession {
            removal: Some(Outgoing::Queued),
            ..session("b", "/srv/x")
        };
        let rows = rows(
            vec![repo("/srv/app", vec![entry("/srv/x")])],
            &[session("a", "/srv/x"), asked],
        );
        assert_eq!(rows[0].worktrees[0].removal.as_deref(), Some("queued"));
        // Nor is the worktree offered again through the other session.
        assert_eq!(rows[0].worktrees[0].remove, None);
    }

    #[test]
    fn text_from_the_server_is_made_safe_to_show() {
        let bent = WorktreeEntry {
            branch: Some("x\u{202E}y".into()),
            ..entry("/srv/\u{1b}x")
        };
        let rows = rows(
            vec![repo("/srv/app", vec![bent])],
            &[session("two\nlines", "/srv/\u{1b}x")],
        );
        let row = &rows[0].worktrees[0];
        assert_eq!(row.path, "/srv/x");
        assert_eq!(row.branch, "x<U+202E>y");
        assert_eq!(titles(&row.sessions), ["two"]);
    }

    #[test]
    fn tags_say_what_a_worktree_is_and_how_its_branch_stands() {
        use WorktreeTag::*;

        assert_eq!(tags(&main_tree("/srv/app")), [Main]);
        assert_eq!(tags(&entry("/srv/x")), [NotMerged]);
        let merged = WorktreeEntry {
            merged: true,
            ..entry("/srv/x")
        };
        assert_eq!(tags(&merged), [Merged]);
        let dirty = WorktreeEntry {
            dirty: Some(true),
            ..entry("/srv/x")
        };
        assert_eq!(tags(&dirty), [UncommittedChanges, NotMerged]);
        let unknown = WorktreeEntry {
            dirty: None,
            ..entry("/srv/x")
        };
        assert_eq!(tags(&unknown), [StatusUnknown, NotMerged]);
        // A missing directory was never read, so its status is not unknown.
        let missing = WorktreeEntry {
            missing: true,
            dirty: None,
            merged: true,
            ..entry("/srv/x")
        };
        assert_eq!(tags(&missing), [Missing, Merged]);
    }
}

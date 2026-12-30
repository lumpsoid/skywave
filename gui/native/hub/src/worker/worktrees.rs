//! The worktrees page's mapping: intents to calls of its controller, and its
//! screen to [`WorktreesShown`].

use skywave_pages::pages::worktrees::{
    RepoRow, SessionLink, WorktreeRow, WorktreeTag, WorktreesModules, WorktreesPage,
    WorktreesScreen,
};
use skywave_proto::WorktreeList;
use skywave_replica::TransportError;

use super::forward::PageIntent;
use super::{Out, Shared};
use crate::intents;
use crate::signals::{
    WorktreeRepoView, WorktreeSessionView, WorktreeTagView, WorktreeView, WorktreesIntent,
    WorktreesShown,
};

impl PageIntent for WorktreesIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            WorktreesIntent::Open { epoch, .. } => Some(*epoch),
            WorktreesIntent::Close { .. }
            | WorktreesIntent::Refresh
            | WorktreesIntent::RemoveWorktree { .. } => None,
        }
    }
}

/// Answers one worktrees intent with the page's screen, or its failure.
/// Nothing while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut WorktreesPage,
    intent: WorktreesIntent,
) -> Vec<Out> {
    let screen = match intent {
        WorktreesIntent::Open { epoch: _, visit } => Ok(Some(page.open(visit, &shared.core))),
        WorktreesIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        WorktreesIntent::Refresh => Ok(page.refresh(&shared.core)),
        WorktreesIntent::RemoveWorktree { session_id } => intents::id("session", &session_id)
            .and_then(|session| {
                let modules = WorktreesModules {
                    core: &mut shared.core,
                };
                page.remove(session, modules)
                    .map_err(|error| error.to_string())
            }),
    };
    let shown = match screen {
        Ok(screen) => screen.map(shown),
        Err(message) => Some(WorktreesShown::Failed { message }),
    };
    shown.map(Out::Worktrees).into_iter().collect()
}

/// Hands the page the server's answer to its request `req`.
pub(crate) fn listed(
    shared: &Shared,
    page: &mut WorktreesPage,
    req: u64,
    result: Result<WorktreeList, TransportError>,
) -> Vec<Out> {
    let screen = page.listed(req, result, &shared.core);
    screen.map(shown).map(Out::Worktrees).into_iter().collect()
}

/// Has the page follow the replica's change: a worktree removed since its
/// last look asks for the list again. Before the follows.
pub(crate) fn follow(shared: &Shared, page: &mut WorktreesPage) {
    page.follow(&shared.core);
}

/// The worktrees screen after the replica changed, for a follow; `None` while
/// closed and when it is the one already shown. Asks for nothing.
pub(crate) fn refresh(shared: &Shared, page: &mut WorktreesPage) -> Option<Out> {
    page.synced(&shared.core).map(shown).map(Out::Worktrees)
}

fn shown(screen: WorktreesScreen) -> WorktreesShown {
    WorktreesShown::List {
        status_label: screen.status,
        repos: screen.repos.into_iter().map(repo_view).collect(),
        empty_label: screen.empty,
    }
}

fn repo_view(row: RepoRow) -> WorktreeRepoView {
    WorktreeRepoView {
        repo: row.repo,
        note: row.note,
        worktrees: row.worktrees.into_iter().map(worktree_view).collect(),
    }
}

fn worktree_view(row: WorktreeRow) -> WorktreeView {
    WorktreeView {
        path: row.path,
        branch: row.branch,
        tags: row.tags.into_iter().map(WorktreeTagView::from).collect(),
        sessions: row.sessions.into_iter().map(session_view).collect(),
        archived: row.archived.into_iter().map(session_view).collect(),
        remove: row.remove.map(session_view),
        removal_label: row.removal,
    }
}

fn session_view(session: SessionLink) -> WorktreeSessionView {
    WorktreeSessionView {
        session_id: session.id.0.to_string(),
        title: session.title,
    }
}

impl From<WorktreeTag> for WorktreeTagView {
    fn from(tag: WorktreeTag) -> WorktreeTagView {
        match tag {
            WorktreeTag::Main => WorktreeTagView::Main,
            WorktreeTag::Missing => WorktreeTagView::Missing,
            WorktreeTag::UncommittedChanges => WorktreeTagView::UncommittedChanges,
            WorktreeTag::StatusUnknown => WorktreeTagView::StatusUnknown,
            WorktreeTag::Merged => WorktreeTagView::Merged,
            WorktreeTag::NotMerged => WorktreeTagView::NotMerged,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{
        ContextId, Event, EventBatch, EventKind, RepoListing, RepoWorktrees, Worktree,
        WorktreeEntry,
    };
    use skywave_replica::{
        DeviceId, LinkReport, OwnerRequest, PageAnswer, PairedLink, Request as CoreRequest, Seq,
        SessionId, SyncReport,
    };

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked};
    use super::*;

    const PATH: &str = "/srv/app.worktrees/feat-x";

    const OPEN: WorktreesIntent = WorktreesIntent::Open { epoch: 0, visit: 1 };

    /// The session's event `kind`, logged at `seq`, as the link brings it.
    fn logged(session_id: SessionId, kind: EventKind, seq: u64) -> Request {
        let event = Event {
            session_id,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session_id),
            kind,
        };
        linked(LinkReport::Batch(EventBatch {
            from: Seq(seq),
            events: vec![event],
        }))
    }

    /// An online worker over a replica with one session, in the worktree at
    /// [`PATH`].
    fn synced() -> (Synced, SessionId) {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let session = SessionId::new();
        let created = EventKind::SessionCreated {
            workdir: PATH.into(),
            context_name: "start".into(),
            from: None,
            worktree: Some(Worktree {
                repo: "/srv/app".into(),
                branch: "feat-x".into(),
            }),
        };
        assert_eq!(synced.worker.answer(logged(session, created, 1)), []);
        synced.requests.try_iter().for_each(drop);
        (synced, session)
    }

    /// The id of the one worktree list asked for since the last call.
    fn asked(synced: &Synced) -> u64 {
        let asked: Vec<u64> = synced
            .requests
            .try_iter()
            .filter_map(|request| match request {
                CoreRequest::Worktrees { req } => Some(req),
                _ => None,
            })
            .collect();
        assert_eq!(asked.len(), 1, "{asked:?}");
        asked[0]
    }

    /// `/srv/app` with its main working tree and the one at [`PATH`].
    fn listed(req: u64) -> Request {
        let entry = |path: &str, main: bool| WorktreeEntry {
            path: path.into(),
            branch: Some(if main { "main" } else { "feat-x" }.into()),
            head: None,
            main,
            missing: false,
            dirty: Some(!main),
            merged: main,
        };
        let list = WorktreeList {
            at: chrono::Utc::now(),
            repos: vec![RepoWorktrees {
                repo: "/srv/app".into(),
                listing: RepoListing::Worktrees {
                    worktrees: vec![entry("/srv/app", true), entry(PATH, false)],
                    more: true,
                },
            }],
        };
        Request::Sync(SyncReport::Answer {
            req,
            answer: PageAnswer::Worktrees(Ok(list)),
        })
    }

    fn status(outs: &[Out]) -> Option<&str> {
        match outs {
            [Out::Worktrees(WorktreesShown::List { status_label, .. })] => status_label.as_deref(),
            other => panic!("expected the list, got {other:?}"),
        }
    }

    /// The worktree at [`PATH`], which sorts before the main one.
    fn feature(outs: &[Out]) -> &WorktreeView {
        match outs {
            [Out::Worktrees(WorktreesShown::List { repos, .. })] => &repos[0].worktrees[0],
            other => panic!("expected the list, got {other:?}"),
        }
    }

    #[test]
    fn opening_asks_and_the_answer_goes_out_whole() {
        let (mut synced, session) = synced();
        let outs = synced.worker.answer(Request::Worktrees(OPEN));
        assert_eq!(status(&outs), Some("Asking the server…"));

        let req = asked(&synced);
        let outs = synced.worker.answer(listed(req));
        let link = feature(&outs).sessions[0].clone();
        assert_eq!(link.session_id, session.0.to_string());
        let shown = WorktreesShown::List {
            status_label: None,
            repos: vec![WorktreeRepoView {
                repo: "/srv/app".into(),
                note: Some("More worktrees than shown.".into()),
                worktrees: vec![
                    WorktreeView {
                        path: PATH.into(),
                        branch: "feat-x".into(),
                        tags: vec![
                            WorktreeTagView::UncommittedChanges,
                            WorktreeTagView::NotMerged,
                        ],
                        sessions: vec![link.clone()],
                        archived: Vec::new(),
                        remove: Some(link),
                        removal_label: None,
                    },
                    WorktreeView {
                        path: "/srv/app".into(),
                        branch: "main".into(),
                        tags: vec![WorktreeTagView::Main],
                        sessions: Vec::new(),
                        archived: Vec::new(),
                        remove: None,
                        removal_label: None,
                    },
                ],
            }],
            empty_label: None,
        };
        assert_eq!(outs, [Out::Worktrees(shown)]);

        let refresh = Request::Worktrees(WorktreesIntent::Refresh);
        let outs = synced.worker.answer(refresh);
        assert_eq!(status(&outs), Some("Refreshing…"));
        asked(&synced);
    }

    #[test]
    fn a_removal_is_queued_and_a_failed_one_goes_out_as_failed() {
        let (mut synced, session) = synced();
        synced.worker.answer(Request::Worktrees(OPEN));
        let req = asked(&synced);
        synced.worker.answer(listed(req));
        let remove =
            |session_id: String| Request::Worktrees(WorktreesIntent::RemoveWorktree { session_id });

        let outs = synced.worker.answer(remove("nope".into()));
        let message = "not a session id: \"nope\"".to_owned();
        assert_eq!(outs, [Out::Worktrees(WorktreesShown::Failed { message })]);

        let db = synced.replica.core.db();
        db.refuse_writes().unwrap();
        let outs = synced.worker.answer(remove(session.0.to_string()));
        assert!(
            matches!(&outs[..], [Out::Worktrees(WorktreesShown::Failed { .. })]),
            "{outs:?}"
        );
        db.allow_writes().unwrap();

        let outs = synced.worker.answer(remove(session.0.to_string()));
        assert_eq!(feature(&outs).removal_label.as_deref(), Some("queued"));
    }

    #[test]
    fn an_open_page_follows_what_sync_changes() {
        let (mut synced, session) = synced();
        synced.worker.answer(Request::Worktrees(OPEN));
        let req = asked(&synced);
        synced.worker.answer(listed(req));

        // Another device removed it.
        let by = DeviceId::new();
        let removed = logged(session, EventKind::WorktreeRemoved { by }, 2);
        let outs = synced.worker.answer(removed);
        assert_eq!(status(&outs), Some("Refreshing…"));
        assert_eq!(feature(&outs).remove, None);
        asked(&synced);

        let outbox_changed = Request::Owner(OwnerRequest::OutboxChanged);
        assert_eq!(synced.worker.answer(outbox_changed), [], "shown already");
        let stopped = Request::Sync(SyncReport::LinkStopped { number: 9 });
        assert_eq!(synced.worker.answer(stopped), []);
    }

    #[test]
    fn a_closed_page_answers_nothing() {
        let (mut synced, session) = synced();
        synced.worker.answer(Request::Worktrees(OPEN));
        let req = asked(&synced);
        let close = Request::Worktrees(WorktreesIntent::Close { visit: 1 });
        assert_eq!(synced.worker.answer(close), []);

        assert_eq!(synced.worker.answer(listed(req)), []);
        let refresh = Request::Worktrees(WorktreesIntent::Refresh);
        assert_eq!(synced.worker.answer(refresh), []);
        let by = DeviceId::new();
        let removed = logged(session, EventKind::WorktreeRemoved { by }, 2);
        assert_eq!(synced.worker.answer(removed), []);
    }
}

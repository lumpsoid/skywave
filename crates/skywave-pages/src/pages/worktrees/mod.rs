//! The worktrees page: every git worktree of the repositories sessions'
//! worktrees came from, with the sessions in each, and the removal of one.
//!
//! The list is the server's answer and is kept in memory only: opening the
//! page asks for it. The sessions are read from the replica for every screen.

mod rows;
mod wording;

use std::collections::HashSet;

use skywave_proto::WorktreeList;
use skywave_replica::{
    Action, Core, Outgoing, Request, SessionId, TransportError, WorktreeSession,
};

pub use rows::{RepoRow, SessionLink, WorktreeRow, WorktreeTag};

/// What the worktrees page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreesScreen {
    /// Why the list is not fresh, or that one is asked for; `None` once it is
    /// the server's latest answer.
    pub status: Option<String>,
    /// Repositories with a linked worktree first.
    pub repos: Vec<RepoRow>,
    /// What an empty list says; `None` when it is not empty or not there.
    pub empty: Option<String>,
}

/// Why an intent on the worktrees page failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorktreesPageError {
    /// The device could not store the removal, so nothing was sent.
    #[error(
        "The worktree of “{title}” stays: this device could not save its removal. Try removing it \
         again."
    )]
    RemovalNotSaved { title: String },
}

/// The shared modules a worktrees operation writes, lent for one call.
pub struct WorktreesModules<'a> {
    pub core: &'a mut Core,
}

/// The worktrees page.
#[derive(Debug, Default)]
pub struct WorktreesPage {
    /// Id of the latest request for the list. Kept over a close and never
    /// reused, so a late answer is told from the one waited for.
    last_req: u64,
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open(Opened),
}

#[derive(Debug)]
struct Opened {
    /// The `Open` that showed the page; only its own `Close` ends it.
    visit: u32,
    status: Status,
    /// The latest answer, kept while another is asked for or failed.
    list: Option<WorktreeList>,
    /// The sessions whose worktree was removed at the last look.
    gone: HashSet<SessionId>,
    /// The screen last answered with; `None` until the open's.
    shown: Option<WorktreesScreen>,
}

/// Where the list stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    /// Asked; request `req` is waited for.
    Asked { req: u64 },
    /// The list is the server's latest answer.
    Fresh,
    /// Not connected: nothing was asked, or the ask did not get through.
    Offline,
    /// The ask failed, worded by the transport.
    Failed(String),
}

impl WorktreesPage {
    /// Opens the page for `visit` with no list, and asks for one.
    pub fn open(&mut self, visit: u32, core: &Core) -> WorktreesScreen {
        let sessions = core.worktree_sessions();
        let mut opened = Opened {
            visit,
            status: ask(&mut self.last_req, core),
            list: None,
            gone: removed(&sessions),
            shown: None,
        };
        let screen = opened.answer(&sessions);
        self.state = State::Open(opened);
        screen
    }

    /// Closes the page if `visit` is the one it was opened for. A `Close` can
    /// come after the next `Open`, as a page outlives its exit animation; it
    /// then changes nothing.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open(opened) if opened.visit == visit) {
            self.state = State::Closed;
        }
    }

    /// Asks for the list again, keeping the one shown until the answer.
    /// While one is asked for already, nothing changes. `None` while closed.
    pub fn refresh(&mut self, core: &Core) -> Option<WorktreesScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        match opened.status {
            Status::Asked { .. } => {}
            Status::Fresh | Status::Offline | Status::Failed(_) => {
                opened.status = ask(&mut self.last_req, core);
            }
        }
        Some(opened.answer(&core.worktree_sessions()))
    }

    /// Queues the removal of `session`'s worktree, stored before this returns.
    /// A tap on one the screen does not offer (none, gone, or a removal on its
    /// way) changes nothing. `None` while closed.
    pub fn remove(
        &mut self,
        session: SessionId,
        modules: WorktreesModules<'_>,
    ) -> Result<Option<WorktreesScreen>, WorktreesPageError> {
        let State::Open(opened) = &mut self.state else {
            return Ok(None);
        };
        let sessions = modules.core.worktree_sessions();
        let screen = opened.screen(&sessions);
        let Some(offered) = screen.offered(session) else {
            return Ok(Some(opened.answer(&sessions)));
        };
        let removal = Action::RemoveWorktree {
            session_id: session,
        };
        if let Err(error) = modules.core.dispatch(removal) {
            tracing::warn!(%error, "cannot save a worktree's removal");
            return Err(WorktreesPageError::RemovalNotSaved {
                title: offered.title.clone(),
            });
        }
        Ok(Some(opened.answer(&modules.core.worktree_sessions())))
    }

    /// Takes the server's answer to request `req`. A failure keeps the list
    /// before it. An answer to an older request changes nothing. `None` while
    /// closed.
    pub fn listed(
        &mut self,
        req: u64,
        result: Result<WorktreeList, TransportError>,
        core: &Core,
    ) -> Option<WorktreesScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        if opened.status == (Status::Asked { req }) {
            opened.status = match result {
                Ok(list) => {
                    opened.list = Some(list);
                    Status::Fresh
                }
                Err(TransportError::Unreachable(_)) => Status::Offline,
                Err(error) => {
                    tracing::debug!(%error, "worktree list failed");
                    Status::Failed(error.to_string())
                }
            };
        }
        Some(opened.answer(&core.worktree_sessions()))
    }

    /// Follows the replica's change: a worktree removed since the last look,
    /// by any device, asks for the list again, even while one is asked for:
    /// that answer may be from before the removal. Nothing while closed.
    pub fn follow(&mut self, core: &Core) {
        let State::Open(opened) = &mut self.state else {
            return;
        };
        let gone = removed(&core.worktree_sessions());
        if !gone.is_subset(&opened.gone) {
            opened.status = ask(&mut self.last_req, core);
        }
        opened.gone = gone;
    }

    /// The screen after the replica changed, as [`WorktreesPage::follow`]
    /// left the page. `None` while closed, and when it is the one already
    /// shown. Asks for nothing.
    pub fn synced(&mut self, core: &Core) -> Option<WorktreesScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        let sessions = core.worktree_sessions();
        if opened.shown.as_ref() == Some(&opened.screen(&sessions)) {
            return None;
        }
        Some(opened.answer(&sessions))
    }
}

impl Opened {
    /// The screen as it stands, taken as shown.
    fn answer(&mut self, sessions: &[WorktreeSession]) -> WorktreesScreen {
        let screen = self.screen(sessions);
        self.shown = Some(screen.clone());
        screen
    }

    fn screen(&self, sessions: &[WorktreeSession]) -> WorktreesScreen {
        WorktreesScreen {
            status: wording::status_line(&self.status, self.list.is_some()),
            repos: self
                .list
                .as_ref()
                .map(|list| rows::repo_rows(list, sessions))
                .unwrap_or_default(),
            empty: self.list.as_ref().and_then(wording::empty_label),
        }
    }
}

impl WorktreesScreen {
    /// The row's offer to remove the worktree of `session`, if there is one.
    fn offered(&self, session: SessionId) -> Option<&SessionLink> {
        self.repos
            .iter()
            .flat_map(|repo| &repo.worktrees)
            .filter_map(|worktree| worktree.remove.as_ref())
            .find(|offer| offer.id == session)
    }
}

/// Asks the server for the list under a new id; offline nothing is asked.
fn ask(last_req: &mut u64, core: &Core) -> Status {
    if !core.online() {
        return Status::Offline;
    }
    *last_req += 1;
    let req = *last_req;
    core.request(Request::Worktrees { req });
    Status::Asked { req }
}

/// The sessions whose worktree the server removed, by the log or by its
/// answer to this device's removal.
fn removed(sessions: &[WorktreeSession]) -> HashSet<SessionId> {
    sessions
        .iter()
        .filter(|s| s.worktree_removed || matches!(s.removal, Some(Outgoing::Accepted(_))))
        .map(|s| s.id)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::{DateTime, TimeDelta, Utc};
    use skywave_proto::{
        CommandResult, ContextId, Event, EventBatch, EventKind, RejectReason, RepoListing,
        RepoWorktrees, Worktree, WorktreeEntry,
    };
    use skywave_replica::{DeviceId, LinkFailure, PairedCredentials, PairedLink, Seam, Seq};

    use super::*;

    const FEAT_X: &str = "/srv/app.worktrees/feat-x";

    /// A paired, online core with no engine, and the page over it.
    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        me: DeviceId,
        page: WorktreesPage,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            let seam = core.seam();
            let me = DeviceId::new();
            let credentials = PairedCredentials {
                device_id: me,
                device_key_pem: "KEY".into(),
                device_cert_pem: "CERT".into(),
                ca_cert_pem: "CA".into(),
            };
            seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
                .unwrap();
            seam.set_link(PairedLink::Online { latency_ms: 5 });
            let fixture = Fixture {
                _dir: dir,
                core,
                seam,
                me,
                page: WorktreesPage::default(),
            };
            fixture.asked();
            fixture
        }

        fn log(&self, session_id: SessionId, kind: EventKind) {
            let event = Event {
                session_id,
                at: Utc::now(),
                command_id: None,
                context: ContextId::first_of(session_id),
                kind,
            };
            self.seam
                .apply_events(&EventBatch {
                    from: Seq(self.seam.cursor().unwrap().0 + 1),
                    events: vec![event],
                })
                .unwrap();
        }

        /// A session in a worktree of `/srv/app` on `branch`.
        fn session_in(&self, branch: &str) -> SessionId {
            let id = SessionId::new();
            let created = EventKind::SessionCreated {
                workdir: format!("/srv/app.worktrees/{branch}"),
                context_name: "start".into(),
                from: None,
                worktree: Some(Worktree {
                    repo: "/srv/app".into(),
                    branch: branch.into(),
                }),
            };
            self.log(id, created);
            id
        }

        /// The ids of the worktree lists asked for since the last call.
        fn asked(&self) -> Vec<u64> {
            std::iter::from_fn(|| self.seam.next_request())
                .filter_map(|request| match request {
                    Request::Worktrees { req } => Some(req),
                    _ => None,
                })
                .collect()
        }

        fn open(&mut self) -> WorktreesScreen {
            self.page.open(1, &self.core)
        }

        fn refresh(&mut self) -> Option<WorktreesScreen> {
            self.page.refresh(&self.core)
        }

        fn remove(
            &mut self,
            session: SessionId,
        ) -> Result<Option<WorktreesScreen>, WorktreesPageError> {
            self.page.remove(
                session,
                WorktreesModules {
                    core: &mut self.core,
                },
            )
        }

        fn listed(
            &mut self,
            req: u64,
            result: Result<WorktreeList, TransportError>,
        ) -> Option<WorktreesScreen> {
            self.page.listed(req, result, &self.core)
        }

        /// What the worker does after the replica changed: the page follows
        /// the change, then answers with its screen.
        fn synced(&mut self) -> Option<WorktreesScreen> {
            self.page.follow(&self.core);
            self.page.synced(&self.core)
        }

        /// Opens the page and answers it with the worktrees at `paths`.
        fn open_listing(&mut self, paths: &[&str]) -> WorktreesScreen {
            self.open();
            let req = self.asked()[0];
            self.listed(req, Ok(list(paths))).unwrap()
        }

        fn removals(&self) -> usize {
            self.seam.pending_outbox().unwrap().len()
        }

        /// The server's answer to the oldest command on its way.
        fn answer_command(&self, result: &CommandResult) {
            let id = self.seam.pending_outbox().unwrap()[0].command.id;
            self.seam.command_sending(id).unwrap();
            self.seam.command_result(id, result).unwrap();
        }

        fn go_offline(&self) {
            self.seam.set_link(PairedLink::Reconnecting {
                attempt: 1,
                retry_at: Utc::now() + TimeDelta::seconds(1),
                offline_since: Utc::now(),
                reason: LinkFailure::Unreachable,
            });
        }
    }

    /// One repository, `/srv/app`, with linked worktrees at `paths`.
    fn list(paths: &[&str]) -> WorktreeList {
        let entry = |path: &&str| WorktreeEntry {
            path: (*path).to_owned(),
            branch: Some("feat-x".into()),
            head: None,
            main: false,
            missing: false,
            dirty: Some(false),
            merged: true,
        };
        WorktreeList {
            at: DateTime::UNIX_EPOCH,
            repos: vec![RepoWorktrees {
                repo: "/srv/app".into(),
                listing: RepoListing::Worktrees {
                    worktrees: paths.iter().map(entry).collect(),
                    more: false,
                },
            }],
        }
    }

    fn paths(screen: &WorktreesScreen) -> Vec<&str> {
        let worktrees = screen.repos.iter().flat_map(|repo| &repo.worktrees);
        worktrees.map(|worktree| worktree.path.as_str()).collect()
    }

    #[test]
    fn opening_asks_and_shows_the_answer() {
        let mut f = Fixture::new();
        let screen = f.open();
        assert_eq!(screen.status.as_deref(), Some("Asking the server…"));
        assert_eq!((screen.repos.len(), screen.empty), (0, None));

        let asked = f.asked();
        assert_eq!(asked.len(), 1);
        let screen = f.listed(asked[0], Ok(list(&[FEAT_X]))).unwrap();
        assert_eq!(screen.status, None);
        assert_eq!(paths(&screen), [FEAT_X]);
    }

    #[test]
    fn an_empty_list_says_so() {
        let mut f = Fixture::new();
        f.open();
        let req = f.asked()[0];
        let nothing = WorktreeList {
            repos: Vec::new(),
            ..list(&[])
        };
        let screen = f.listed(req, Ok(nothing)).unwrap();
        assert!(screen.empty.is_some());
    }

    #[test]
    fn a_refresh_keeps_the_list_until_its_answer_and_past_a_failure() {
        let mut f = Fixture::new();
        f.open_listing(&[FEAT_X]);
        let screen = f.refresh().unwrap();
        assert_eq!(screen.status.as_deref(), Some("Refreshing…"));
        assert_eq!(paths(&screen), [FEAT_X]);

        let req = f.asked()[0];
        let screen = f.listed(req, Err(TransportError::BadStatus(503))).unwrap();
        assert!(screen.status.unwrap().starts_with("Refresh failed ("));
        assert_eq!(screen.repos.len(), 1);

        // A failure can be tried again.
        f.refresh();
        assert_eq!(f.asked().len(), 1);
    }

    #[test]
    fn a_refresh_while_one_is_asked_for_changes_nothing() {
        let mut f = Fixture::new();
        let screen = f.open();
        assert_eq!(f.asked().len(), 1);
        assert_eq!(f.refresh(), Some(screen));
        assert!(f.asked().is_empty());
    }

    #[test]
    fn offline_nothing_is_asked() {
        let mut f = Fixture::new();
        f.go_offline();
        let screen = f.open();
        assert_eq!(
            screen.status.as_deref(),
            Some("Offline: the worktrees are read only when connected.")
        );
        assert!(f.asked().is_empty());

        f.seam.set_link(PairedLink::Online { latency_ms: 5 });
        f.refresh();
        let req = f.asked()[0];
        let lost = TransportError::Unreachable("no route".into());
        let screen = f.listed(req, Err(lost)).unwrap();
        assert!(screen.status.unwrap().starts_with("Offline:"));
    }

    #[test]
    fn an_answer_to_an_older_request_changes_nothing() {
        let mut f = Fixture::new();
        f.open();
        let first = f.asked()[0];
        f.page.close(1);
        let reopened = f.open();
        let second = f.asked()[0];
        assert_ne!(first, second);
        assert_eq!(f.listed(first, Ok(list(&[FEAT_X]))), Some(reopened));

        let shown = f.listed(second, Ok(list(&[FEAT_X])));
        assert_eq!(f.listed(second, Ok(list(&[]))), shown, "answered already");
    }

    #[test]
    fn closed_it_answers_nothing_and_asks_nothing() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        f.open_listing(&[FEAT_X]);
        f.page.close(1);
        assert_eq!(f.refresh(), None);
        assert_eq!(f.synced(), None);
        assert_eq!(f.listed(1, Ok(list(&[]))), None);
        assert_eq!(f.remove(session), Ok(None));
        assert_eq!((f.asked(), f.removals()), (Vec::new(), 0));
        // Reopened, the list before is not shown.
        assert_eq!(f.open().repos, []);
    }

    #[test]
    fn a_close_of_an_earlier_visit_leaves_the_page_open() {
        let mut f = Fixture::new();
        f.open();
        f.page.open(2, &f.core);
        f.page.close(1);
        assert!(f.refresh().is_some());
        f.page.close(2);
        assert_eq!(f.refresh(), None);
    }

    #[test]
    fn a_removal_is_queued_once_and_shows_on_its_row() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        let screen = f.open_listing(&[FEAT_X]);
        assert_eq!(screen.repos[0].worktrees[0].removal, None);

        let screen = f.remove(session).unwrap().unwrap();
        let row = &screen.repos[0].worktrees[0];
        assert_eq!(row.removal.as_deref(), Some("queued"));
        assert_eq!(row.remove, None, "no Remove while one is on its way");
        assert_eq!(f.removals(), 1);

        assert_eq!(f.remove(session), Ok(Some(screen)), "a second tap");
        assert_eq!(f.removals(), 1);
    }

    #[test]
    fn a_refused_removal_says_why_and_can_be_tried_again() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        f.open_listing(&[FEAT_X]);
        f.remove(session).unwrap();
        f.answer_command(&CommandResult::Rejected {
            reason: RejectReason::ShellRunning,
        });
        let screen = f.synced().unwrap();
        let said = screen.repos[0].worktrees[0].removal.clone().unwrap();
        assert!(said.starts_with("remove failed: "), "{said}");
        assert!(f.asked().is_empty(), "nothing changed on the server");

        f.remove(session).unwrap();
        assert_eq!(f.removals(), 1);
    }

    #[test]
    fn a_session_the_screen_does_not_offer_is_not_removed() {
        let mut f = Fixture::new();
        let elsewhere = f.session_in("feat-y");
        let screen = f.open_listing(&[FEAT_X]);
        assert_eq!(f.remove(elsewhere), Ok(Some(screen)));
        assert_eq!(f.removals(), 0);
    }

    #[test]
    fn a_removal_the_device_cannot_save_fails_and_queues_nothing() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        let before = f.open_listing(&[FEAT_X]);
        f.core.db().refuse_writes().unwrap();
        let title = before.repos[0].worktrees[0].sessions[0].title.clone();
        assert_eq!(
            f.remove(session),
            Err(WorktreesPageError::RemovalNotSaved { title })
        );
        assert_eq!(f.removals(), 0);
        assert_eq!(f.synced(), None, "the list stays as shown");
    }

    #[test]
    fn an_accepted_removal_asks_for_the_list_again_once() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        f.open_listing(&[FEAT_X]);
        f.remove(session).unwrap();
        // Asked for before the removal, so its answer may still list it.
        f.refresh();
        let stale = f.asked()[0];

        f.answer_command(&CommandResult::Accepted { seq: Seq(2) });
        let screen = f.synced().unwrap();
        assert_eq!(screen.status.as_deref(), Some("Refreshing…"));
        let asked = f.asked();
        assert_eq!(asked.len(), 1);
        assert_eq!(f.listed(stale, Ok(list(&[FEAT_X]))), Some(screen));

        // The log then says the same.
        f.log(session, EventKind::WorktreeRemoved { by: f.me });
        f.synced();
        assert!(f.asked().is_empty());
        let screen = f.listed(asked[0], Ok(list(&[]))).unwrap();
        assert_eq!((screen.status.as_deref(), paths(&screen).len()), (None, 0));
    }

    #[test]
    fn a_removal_by_another_device_asks_for_the_list_again() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        f.open_listing(&[FEAT_X]);
        let by = DeviceId::new();
        f.log(session, EventKind::WorktreeRemoved { by });
        let screen = f.synced().unwrap();
        assert_eq!(f.asked().len(), 1);
        assert_eq!(screen.repos[0].worktrees[0].remove, None);
    }

    #[test]
    fn a_synced_screen_asks_for_nothing_and_the_follow_asks() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        f.open_listing(&[FEAT_X]);
        f.log(
            session,
            EventKind::WorktreeRemoved {
                by: DeviceId::new(),
            },
        );
        assert!(f.page.synced(&f.core).is_some());
        assert!(f.asked().is_empty());
        f.page.follow(&f.core);
        assert_eq!(f.asked().len(), 1);
    }

    #[test]
    fn a_change_that_shows_on_no_worktree_sends_nothing() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        f.open_listing(&[FEAT_X]);
        let said = EventKind::AgentMessage {
            parent: None,
            text: "Done.".into(),
            full: None,
        };
        f.log(session, said);
        assert_eq!(f.synced(), None);
        // Positive control: one that shows on a row.
        let renamed = EventKind::SessionRenamed {
            name: Some("Offline sync".into()),
            by: f.me,
        };
        f.log(session, renamed);
        let screen = f.synced().unwrap();
        let title = &screen.repos[0].worktrees[0].sessions[0].title;
        assert_eq!(title, "Offline sync");
        assert_eq!(f.synced(), None, "it was sent already");
    }

    #[test]
    fn what_an_intent_answered_is_not_sent_again() {
        let mut f = Fixture::new();
        let session = f.session_in("feat-x");
        f.open();
        assert_eq!(f.synced(), None, "after the open");
        let req = f.asked()[0];
        f.listed(req, Ok(list(&[FEAT_X]))).unwrap();
        assert_eq!(f.synced(), None, "after the list");
        f.refresh().unwrap();
        assert_eq!(f.synced(), None, "after a refresh");
        f.remove(session).unwrap().unwrap();
        assert_eq!(f.synced(), None, "after a removal");
    }

    #[test]
    fn a_change_that_removes_nothing_asks_for_nothing() {
        let mut f = Fixture::new();
        f.open_listing(&[FEAT_X]);
        f.session_in("feat-x");
        let screen = f.synced().unwrap();
        assert_eq!(screen.repos[0].worktrees[0].sessions.len(), 1);
        assert!(f.asked().is_empty());
    }
}

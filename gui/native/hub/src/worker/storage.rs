//! The storage page's mapping: intents to calls of its controller, and its
//! screen to [`StorageShown`].

use skywave_pages::pages::storage::{
    Grouping, Kind, Question, Reclaim, Selection, StorageModules, StoragePage, StoragePageError,
    StorageRow, StorageScreen, Store, StoredSession, Total,
};
use skywave_replica::{SessionId, StorageReport, TransportError};

use super::forward::PageIntent;
use super::{Out, Shared};
use crate::intents;
use crate::signals::{
    StorageGroupingView, StorageIntent, StorageKindView, StorageQuestionView, StorageReclaimView,
    StorageRowView, StorageSelectionView, StorageSessionView, StorageShown, StorageStoreView,
    StorageTotalView, count,
};

impl PageIntent for StorageIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            StorageIntent::Open { epoch, .. } => Some(*epoch),
            StorageIntent::Close { .. }
            | StorageIntent::Refresh
            | StorageIntent::ReclaimServer
            | StorageIntent::ReclaimDevice
            | StorageIntent::PickGrouping { .. }
            | StorageIntent::Tick { .. }
            | StorageIntent::ClearTicks
            | StorageIntent::Archive { .. }
            | StorageIntent::Remove { .. }
            | StorageIntent::DeleteEverywhere { .. }
            | StorageIntent::DeleteBlob { .. }
            | StorageIntent::Discard { .. } => None,
        }
    }
}

/// Answers one storage intent with the page's screen, or its failure. Nothing
/// while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut StoragePage,
    intent: StorageIntent,
) -> Vec<Out> {
    match screen(shared, page, intent) {
        Ok(screen) => outs(screen),
        Err(message) => vec![Out::Storage(StorageShown::Failed { message })],
    }
}

fn screen(
    shared: &mut Shared,
    page: &mut StoragePage,
    intent: StorageIntent,
) -> Result<Option<StorageScreen>, String> {
    let core = &shared.core;
    let answer = match intent {
        StorageIntent::Open { epoch: _, visit } => Ok(Some(page.open(visit, core))),
        StorageIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        StorageIntent::Refresh => Ok(page.refresh(core)),
        StorageIntent::ReclaimServer => Ok(page.reclaim_server(core)),
        StorageIntent::ReclaimDevice => Ok(page.reclaim_device(core)),
        StorageIntent::PickGrouping { grouping } => Ok(page.pick_grouping(grouping.into(), core)),
        StorageIntent::Tick { session_id, ticked } => {
            Ok(page.tick(intents::id("session", &session_id)?, ticked, core))
        }
        StorageIntent::ClearTicks => Ok(page.clear_ticks(core)),
        StorageIntent::Archive { session_ids } => {
            page.archive(&sessions(&session_ids)?, modules(shared))
        }
        StorageIntent::Remove { session_ids } => {
            page.remove(&sessions(&session_ids)?, modules(shared))
        }
        StorageIntent::DeleteEverywhere { session_ids } => {
            page.delete_everywhere(&sessions(&session_ids)?, modules(shared))
        }
        StorageIntent::DeleteBlob { blob_id } => {
            page.delete_blob(intents::id("blob", &blob_id)?, modules(shared))
        }
        StorageIntent::Discard { command_id } => {
            page.discard(intents::id("command", &command_id)?, modules(shared))
        }
    };
    answer.map_err(|error: StoragePageError| error.to_string())
}

/// Hands the page the server's report, the answer to its request `req`.
pub(crate) fn reported(
    shared: &Shared,
    page: &mut StoragePage,
    req: u64,
    result: Result<StorageReport, TransportError>,
) -> Vec<Out> {
    outs(page.reported(req, result, &shared.core))
}

/// Hands the page the server's report after its reclaim `req`.
pub(crate) fn reclaimed(
    shared: &Shared,
    page: &mut StoragePage,
    req: u64,
    result: Result<StorageReport, TransportError>,
) -> Vec<Out> {
    outs(page.reclaimed(req, result, &shared.core))
}

/// Takes the next step of reading this device's report for the page's
/// request `req`.
pub(crate) fn device_step(shared: &Shared, page: &mut StoragePage, req: u64) -> Vec<Out> {
    outs(page.device_step(req, &shared.core))
}

/// Takes one step of this device's reclaim `req`, the page open or not: once
/// asked for, a reclaim goes on. The page is told if the step fails.
pub(crate) fn reclaim_step(shared: &Shared, page: &mut StoragePage, req: u64) -> Vec<Out> {
    outs(page.reclaim_step(req, &shared.core))
}

/// Takes one step of deleting what removed sessions left, the page open or
/// not. At its end an open page reads this device's report again.
pub(crate) fn purge_step(shared: &Shared, page: &mut StoragePage) -> Vec<Out> {
    outs(page.purge_step(&shared.core))
}

/// Has the page follow the replica's change: a blob of its report gone since
/// its last look asks for the reports again. Before the follows.
pub(crate) fn follow(shared: &Shared, page: &mut StoragePage) {
    page.follow(&shared.core);
}

/// The storage screen after the replica changed, for a follow; `None` while
/// closed. Asks for nothing.
pub(crate) fn refresh(shared: &Shared, page: &mut StoragePage) -> Option<Out> {
    page.synced(&shared.core).map(shown).map(Out::Storage)
}

fn modules(shared: &mut Shared) -> StorageModules<'_> {
    StorageModules {
        core: &mut shared.core,
    }
}

fn outs(screen: Option<StorageScreen>) -> Vec<Out> {
    screen.map(shown).map(Out::Storage).into_iter().collect()
}

fn sessions(ids: &[String]) -> Result<Vec<SessionId>, String> {
    ids.iter().map(|id| intents::id("session", id)).collect()
}

fn shown(screen: StorageScreen) -> StorageShown {
    StorageShown::Storage {
        status_label: screen.status,
        server: screen.server.map(store_view),
        device_status_label: screen.device_status,
        device: screen.device.map(store_view),
        grouping: screen.grouping.into(),
        rows: screen.rows.into_iter().map(row_view).collect(),
        empty_label: screen.empty.map(str::to_owned),
        selection: screen.selection.map(selection_view),
    }
}

fn store_view(store: Store) -> StorageStoreView {
    StorageStoreView {
        kinds: store.kinds.into_iter().map(kind_view).collect(),
        totals: store.totals.into_iter().map(total_view).collect(),
        reclaim: match store.reclaim {
            Reclaim::Nothing => StorageReclaimView::Nothing,
            Reclaim::Offered(size) => StorageReclaimView::Offered { size },
            Reclaim::Running => StorageReclaimView::Running,
        },
    }
}

/// A bar's part; the bytes cross as `i64`, clamped.
fn kind_view(kind: Kind) -> StorageKindView {
    StorageKindView {
        label: kind.label.to_owned(),
        bytes: i64::try_from(kind.bytes).unwrap_or(i64::MAX),
        size: kind.size,
    }
}

fn total_view(total: Total) -> StorageTotalView {
    StorageTotalView {
        label: total.label.to_owned(),
        value: total.value,
    }
}

fn row_view(row: StorageRow) -> StorageRowView {
    StorageRowView {
        label: row.label,
        detail: row.detail,
        size: row.size,
        target: row.target.map(Into::into),
        session: row.session.map(session_view),
    }
}

fn session_view(session: StoredSession) -> StorageSessionView {
    StorageSessionView {
        session_id: session.id.0.to_string(),
        opens: session.opens,
        ticked: session.ticked,
    }
}

fn selection_view(selection: Selection) -> StorageSelectionView {
    StorageSelectionView {
        count: count(selection.count),
        archive: id_strings(&selection.archive),
        remove: selection.remove.map(question_view),
        delete_everywhere: selection.delete_everywhere.map(question_view),
    }
}

fn question_view(question: Question) -> StorageQuestionView {
    StorageQuestionView {
        session_ids: id_strings(&question.sessions),
        text: question.text,
    }
}

fn id_strings(sessions: &[SessionId]) -> Vec<String> {
    sessions.iter().map(|id| id.0.to_string()).collect()
}

impl From<StorageGroupingView> for Grouping {
    fn from(grouping: StorageGroupingView) -> Grouping {
        match grouping {
            StorageGroupingView::Sessions => Grouping::Sessions,
            StorageGroupingView::Blobs => Grouping::Blobs,
            StorageGroupingView::ShellRuns => Grouping::ShellRuns,
        }
    }
}

impl From<Grouping> for StorageGroupingView {
    fn from(grouping: Grouping) -> StorageGroupingView {
        match grouping {
            Grouping::Sessions => StorageGroupingView::Sessions,
            Grouping::Blobs => StorageGroupingView::Blobs,
            Grouping::ShellRuns => StorageGroupingView::ShellRuns,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{
        BlobId, BlobStorage, BlobUse, Event, EventBatch, EventKind, SessionStorage,
    };
    use skywave_replica::{
        ContextId, DeviceId, LinkReport, OwnerRequest, PageAnswer, PairedLink,
        Request as CoreRequest, Seq, SyncReport,
    };

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked};
    use super::*;
    use crate::signals::{ListKindView, SessionsIntent};

    /// An online worker over one archived session, the page open on the
    /// server's and this device's reports.
    struct Fixture {
        synced: Synced,
        session: SessionId,
        blob: BlobId,
        /// The screen after both reports.
        shown: StorageShown,
    }

    impl Fixture {
        fn new() -> Fixture {
            let mut synced = Synced::new();
            synced.report(LinkReport::Hello(hello()));
            synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
            let (session, blob) = (SessionId::new(), BlobId::new());
            let event = |kind| Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(session),
                kind,
            };
            let created = event(EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            });
            let archived = event(EventKind::SessionArchived {
                archived: true,
                by: DeviceId::new(),
            });
            synced.report(LinkReport::Batch(EventBatch {
                from: Seq(1),
                events: vec![created, archived],
            }));
            synced.requests.try_iter().for_each(drop);

            // Free pages, so that this device's report offers a reclaim.
            let ballast = "CREATE TABLE ballast (x);
                INSERT INTO ballast VALUES (zeroblob(65536));
                DROP TABLE ballast;";
            synced.replica.core.db().run_sql(ballast).unwrap();

            let mut f = Fixture {
                synced,
                session,
                blob,
                shown: StorageShown::Failed {
                    message: String::new(),
                },
            };
            f.ask(StorageIntent::Open { epoch: 0, visit: 1 });
            let asked: Vec<_> = f.synced.requests.try_iter().collect();
            let [CoreRequest::Storage { req }] = asked[..] else {
                panic!("expected the server's report asked for, got {asked:?}");
            };
            let asked: Vec<_> = f.synced.owner.try_iter().collect();
            let [OwnerRequest::DeviceStorage { req: device }] = asked[..] else {
                panic!("expected this device's report asked for, got {asked:?}");
            };
            f.read_device(device);
            let report = f.report();
            f.shown = f.answered(req, PageAnswer::Storage(Ok(report)));
            f
        }

        fn report(&self) -> StorageReport {
            StorageReport {
                database: 8192,
                reclaimable: 4096,
                event_blobs: 0,
                workdir_blobs: 0,
                shell_running: 0,
                log_file: None,
                free: None,
                min_free: 0,
                sessions: vec![SessionStorage {
                    session: self.session,
                    events: 2,
                    event_bytes: 2048,
                    blobs: 0,
                    blob_bytes: 0,
                }],
                blobs: vec![BlobStorage {
                    id: self.blob,
                    session: self.session,
                    seq: Seq(1),
                    holds: BlobUse::ToolInput,
                    size: 1024,
                }],
                shell_runs: Vec::new(),
            }
        }

        fn ask(&mut self, intent: StorageIntent) -> Vec<Out> {
            self.synced.worker.answer(Request::Storage(intent))
        }

        /// Takes each step of reading this device's report `req`, as the
        /// step before asks for it.
        fn read_device(&mut self, req: u64) {
            loop {
                let step = OwnerRequest::DeviceStorage { req };
                self.synced.worker.answer(Request::Owner(step));
                let asked: Vec<_> = self.synced.owner.try_iter().collect();
                match &asked[..] {
                    [OwnerRequest::DeviceStorage { req: next }] if *next == req => {}
                    [] => break,
                    other => panic!("expected the next step, got {other:?}"),
                }
            }
        }

        fn answered(&mut self, req: u64, answer: PageAnswer) -> StorageShown {
            let report = SyncReport::Answer { req, answer };
            storage(self.synced.worker.answer(Request::Sync(report)))
        }

        fn session_ids(&self) -> Vec<String> {
            vec![self.session.0.to_string()]
        }
    }

    /// What `outs` show on the storage page.
    fn storage(outs: Vec<Out>) -> StorageShown {
        outs.into_iter()
            .find_map(|out| match out {
                Out::Storage(shown) => Some(shown),
                _ => None,
            })
            .expect("the storage page")
    }

    fn row(shown: &StorageShown) -> &StorageRowView {
        match shown {
            StorageShown::Storage { rows, .. } => &rows[0],
            other => panic!("expected the storage, got {other:?}"),
        }
    }

    fn reclaims(shown: &StorageShown) -> [StorageReclaimView; 2] {
        match shown {
            StorageShown::Storage {
                server: Some(server),
                device: Some(device),
                ..
            } => [server.reclaim.clone(), device.reclaim.clone()],
            other => panic!("expected both reports, got {other:?}"),
        }
    }

    #[test]
    fn the_answers_show_what_each_disk_holds() {
        let f = Fixture::new();
        let [server, device] = reclaims(&f.shown);
        let four = StorageReclaimView::Offered {
            size: "4.0 KiB".into(),
        };
        assert_eq!(server, four);
        assert!(
            matches!(device, StorageReclaimView::Offered { .. }),
            "{device:?}"
        );
        let expected = StorageSessionView {
            session_id: f.session.0.to_string(),
            opens: true,
            ticked: false,
        };
        assert_eq!(row(&f.shown).session, Some(expected));
        assert_eq!(row(&f.shown).target, None);
    }

    #[test]
    fn a_blob_is_deleted_and_its_deletion_discarded() {
        let mut f = Fixture::new();
        let grouping = StorageGroupingView::Blobs;
        let shown = storage(f.ask(StorageIntent::PickGrouping { grouping }));
        let target = |shown: &StorageShown| row(shown).target.clone().unwrap();
        let blob_id = target(&shown).blob_id;
        assert_eq!(blob_id, f.blob.0.to_string());

        let shown = storage(f.ask(StorageIntent::DeleteBlob { blob_id }));
        assert_eq!(target(&shown).delete_question, None);
        let command_id = target(&shown).discard_id.unwrap();
        let shown = storage(f.ask(StorageIntent::Discard { command_id }));
        assert!(target(&shown).delete_question.is_some());
    }

    #[test]
    fn a_tick_offers_what_may_be_done_and_a_removal_moves_the_session_list() {
        let mut f = Fixture::new();
        f.synced
            .worker
            .answer(Request::Sessions(SessionsIntent::Open {
                epoch: 0,
                visit: 1,
            }));
        f.synced
            .worker
            .answer(Request::Sessions(SessionsIntent::Show {
                list: ListKindView::Archived,
            }));
        let session_ids = f.session_ids();
        let tick = StorageIntent::Tick {
            session_id: session_ids[0].clone(),
            ticked: true,
        };
        let StorageShown::Storage {
            selection: Some(selection),
            ..
        } = storage(f.ask(tick))
        else {
            panic!("expected a selection");
        };
        assert_eq!((selection.count, &selection.archive[..]), (1, &[][..]));
        assert_eq!(selection.remove.unwrap().session_ids, session_ids);

        let outs = f.ask(StorageIntent::Remove { session_ids });
        assert!(
            outs.iter().any(|out| matches!(out, Out::Sessions(_))),
            "{outs:?}"
        );
        assert!(!row(&storage(outs)).session.as_ref().unwrap().opens);
    }

    #[test]
    fn the_end_of_a_purge_has_the_open_page_read_this_device_again() {
        let mut f = Fixture::new();
        let session_ids = f.session_ids();
        f.ask(StorageIntent::Remove { session_ids });
        let asked: Vec<_> = f.synced.owner.try_iter().collect();
        assert_eq!(asked, [OwnerRequest::PurgeDeleted]);

        let step = Request::Owner(OwnerRequest::PurgeDeleted);
        // The numbers before stay until the new ones are read.
        assert_eq!(f.synced.worker.answer(step), []);
        let asked: Vec<_> = f.synced.owner.try_iter().collect();
        let [OwnerRequest::DeviceStorage { req }] = asked[..] else {
            panic!("expected this device's report asked for, got {asked:?}");
        };
        f.read_device(req);
    }

    #[test]
    fn the_reclaims_reach_the_engine_and_a_failed_step_is_said() {
        let mut f = Fixture::new();
        f.ask(StorageIntent::ReclaimServer);
        let shown = storage(f.ask(StorageIntent::ReclaimDevice));
        let running = StorageReclaimView::Running;
        assert_eq!(reclaims(&shown), [running.clone(), running.clone()]);
        let asked: Vec<_> = f.synced.requests.try_iter().collect();
        let [CoreRequest::ReclaimStorage { req }] = asked[..] else {
            panic!("expected the server's reclaim asked for, got {asked:?}");
        };
        let asked: Vec<_> = f.synced.owner.try_iter().collect();
        let [OwnerRequest::ReclaimDeviceStorage { req: device }] = asked[..] else {
            panic!("expected this device's reclaim asked for, got {asked:?}");
        };
        let fresh = StorageReport {
            reclaimable: 0,
            ..f.report()
        };
        let shown = f.answered(req, PageAnswer::StorageReclaimed(Ok(fresh)));
        assert_eq!(reclaims(&shown), [StorageReclaimView::Nothing, running]);

        f.synced.replica.core.db().refuse_writes().unwrap();
        let step = OwnerRequest::ReclaimDeviceStorage { req: device };
        let shown = storage(f.synced.worker.answer(Request::Owner(step)));
        let StorageShown::Storage {
            device_status_label: Some(said),
            ..
        } = shown
        else {
            panic!("expected why it failed, got {shown:?}");
        };
        assert!(
            said.starts_with("Could not reclaim this device's"),
            "{said}"
        );
    }

    #[test]
    fn what_cannot_be_saved_goes_out_as_failed() {
        let mut f = Fixture::new();
        f.synced.replica.core.db().refuse_writes().unwrap();
        let session_ids = f.session_ids();
        let outs = f.ask(StorageIntent::DeleteEverywhere { session_ids });
        let [Out::Storage(StorageShown::Failed { message })] = &outs[..] else {
            panic!("expected a failure, got {outs:?}");
        };
        assert!(message.contains("was not deleted"), "{message}");
    }

    #[test]
    fn closed_it_answers_nothing_and_follows_nothing() {
        let mut f = Fixture::new();
        assert_eq!(f.ask(StorageIntent::Close { visit: 1 }), []);
        assert_eq!(f.ask(StorageIntent::Refresh), []);
        let connecting = LinkReport::Shown(PairedLink::Connecting);
        assert_eq!(f.synced.worker.answer(linked(connecting)), []);
    }
}

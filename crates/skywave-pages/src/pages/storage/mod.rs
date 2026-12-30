//! The storage page: what the server and this device keep, each by kind with
//! what a reclaim would give back, and one list at a time (the sessions, the
//! largest blobs, the shell runs), the biggest first.
//!
//! The reports are the server's and this device's answers and are kept in
//! memory only: opening the page asks for them. What the replica knows of the
//! sessions and blobs they name is read for every screen.
//!
//! - [`selection`]: the ticked sessions and what may be done to them at once.

mod selection;
mod wording;

use std::collections::HashSet;

use skywave_present::blob_actions::{BlobAction, BlobTarget};
use skywave_present::format::bytes;
use skywave_present::storage::{self, SessionFacts, row_target, rows};
use skywave_present::text::clean_line;
use skywave_replica::{
    Action, Ask, BlobCommand, BlobId, CommandId, Core, DeviceScanStep, DeviceStatus, DeviceStorage,
    OwnerRequest, Purge, SessionId, Storage, StorageReport, StorageStatus, StorageView,
    TransportError,
};

use crate::pieces::BlobTargetView;
use selection::{Bulk, sessions_of};

pub use selection::{Question, Selection};
pub use skywave_present::storage::{Grouping, Kind, Total};

/// What the storage page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageScreen {
    /// Why the server's report is not fresh, or that one is asked for; `None`
    /// once it is the server's latest answer.
    pub status: Option<String>,
    /// The server's disk; `None` until its first report.
    pub server: Option<Store>,
    /// Why this device's numbers are not there or not fresh; `None` once they
    /// are.
    pub device_status: Option<String>,
    /// This device's disk; `None` until its first report.
    pub device: Option<Store>,
    /// Which list the rows are.
    pub grouping: Grouping,
    /// Largest first.
    pub rows: Vec<StorageRow>,
    /// What an empty list says; `None` when it has rows or there is no report.
    pub empty: Option<&'static str>,
    /// The ticked sessions; `None` with none ticked, and on the other lists.
    pub selection: Option<Selection>,
}

/// What one disk holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    /// The parts of what takes the disk, for a bar.
    pub kinds: Vec<Kind>,
    pub totals: Vec<Total>,
    pub reclaim: Reclaim,
}

/// Whether a database's free space can be given back to its disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reclaim {
    /// There is none.
    Nothing,
    /// This much, as `2.0 MiB`.
    Offered(String),
    Running,
}

/// A session, a blob or a shell run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageRow {
    /// A session's title, or `$ command`.
    pub label: String,
    /// What makes up the size.
    pub detail: String,
    pub size: String,
    /// The blob the row stands for; `None` for a session, and for a run kept
    /// as no blob.
    pub target: Option<BlobTargetView>,
    /// The session of a session's row.
    pub session: Option<StoredSession>,
}

/// The session a row stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredSession {
    pub id: SessionId,
    /// It is in the replica, so it can be opened.
    pub opens: bool,
    pub ticked: bool,
}

/// Why an intent on the storage page failed: the device could not store the
/// change.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoragePageError {
    #[error(
        "“{title}” was not archived: this device could not save the change. What is left to \
         archive stays ticked; try again."
    )]
    NotArchived { title: String },
    #[error(
        "No session was removed: this device could not save the change. What was ticked stays \
         ticked; try again."
    )]
    NoneRemoved,
    #[error(
        "“{title}” was not deleted: this device could not save the change. What is left to delete \
         stays ticked; try again."
    )]
    NotDeleted { title: String },
    #[error("“{title}” was not deleted: this device could not save the change. Try again.")]
    BlobNotDeleted { title: String },
    #[error("The deletion of “{title}” stays: this device could not discard it. Try again.")]
    DeletionNotDiscarded { title: String },
    #[error("The crop of “{title}” stays: this device could not discard it. Try again.")]
    CropNotDiscarded { title: String },
}

/// The shared modules a storage operation writes, lent for one call.
pub struct StorageModules<'a> {
    pub core: &'a mut Core,
}

/// The storage page. The list picked is kept over a close, for this run of the
/// app.
#[derive(Debug, Default)]
pub struct StoragePage {
    grouping: Grouping,
    /// What was asked and answered. While closed it keeps only the ids it
    /// handed out, so a late answer fits no later request.
    storage: Storage,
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
    /// The sessions ticked, all of them listed. Kept while another list shows.
    ticked: HashSet<SessionId>,
    /// The blobs of the report that were deleted or cropped at the last look.
    gone: HashSet<BlobId>,
    /// The screen last answered with.
    shown: Box<StorageScreen>,
}

type Answer = Result<Option<StorageScreen>, StoragePageError>;

impl StoragePage {
    /// Opens the page for `visit` with no report, on the list last picked, and
    /// asks the server and this device for theirs.
    pub fn open(&mut self, visit: u32, core: &Core) -> StorageScreen {
        request(core, self.storage.open(core.online()));
        let view = core.storage_view(&self.storage);
        let ticked = HashSet::new();
        let screen = screen(&view, self.grouping, &ticked);
        self.state = State::Open(Opened {
            visit,
            ticked,
            gone: view.gone,
            shown: Box::new(screen.clone()),
        });
        screen
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing. A reclaim goes on.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open(opened) if opened.visit == visit) {
            self.state = State::Closed;
            self.storage.forget();
        }
    }

    fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// Asks for both reports again, keeping those shown until the answers.
    /// What is being reclaimed is not asked for: its report comes after.
    /// `None` while closed.
    pub fn refresh(&mut self, core: &Core) -> Option<StorageScreen> {
        if !self.is_open() {
            return None;
        }
        request(core, self.storage.refresh(core.online()));
        self.answer(core)
    }

    /// Asks the server to give its free space back to its disk. Changes
    /// nothing unless the screen offers it. `None` while closed.
    pub fn reclaim_server(&mut self, core: &Core) -> Option<StorageScreen> {
        let view = self.view(core)?;
        if matches!(server_reclaim(&view), Some(Reclaim::Offered(_))) {
            request(core, self.storage.reclaim(core.online()));
        }
        self.answer(core)
    }

    /// Starts giving this device's free space back to its disk, which goes on
    /// if the page is closed. Changes nothing unless the screen offers it.
    /// `None` while closed.
    pub fn reclaim_device(&mut self, core: &Core) -> Option<StorageScreen> {
        let view = self.view(core)?;
        if matches!(device_reclaim(&view), Some(Reclaim::Offered(_))) {
            request(core, self.storage.reclaim_device());
        }
        self.answer(core)
    }

    /// Lists what is stored by `grouping`; what is ticked stays ticked. `None`
    /// while closed.
    pub fn pick_grouping(&mut self, grouping: Grouping, core: &Core) -> Option<StorageScreen> {
        if !self.is_open() {
            return None;
        }
        self.grouping = grouping;
        self.answer(core)
    }

    /// Ticks `session`, or takes its tick away. One not listed any more
    /// changes nothing. `None` while closed.
    pub fn tick(&mut self, session: SessionId, ticked: bool, core: &Core) -> Option<StorageScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        if ticked {
            opened.ticked.insert(session);
        } else {
            opened.ticked.remove(&session);
        }
        self.answer(core)
    }

    /// Takes every tick away. `None` while closed.
    pub fn clear_ticks(&mut self, core: &Core) -> Option<StorageScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        opened.ticked.clear();
        self.answer(core)
    }

    /// Queues archiving those of `sessions` that are not archived yet, then
    /// takes every tick away. `None` while closed.
    pub fn archive(&mut self, sessions: &[SessionId], modules: StorageModules<'_>) -> Answer {
        self.bulk(Bulk::Archive, sessions, modules)
    }

    /// Removes from this device those of `sessions` that may still be removed,
    /// all or none, then takes every tick away. `None` while closed.
    pub fn remove(&mut self, sessions: &[SessionId], modules: StorageModules<'_>) -> Answer {
        self.bulk(Bulk::Remove, sessions, modules)
    }

    /// Queues deleting on the server and every device those of `sessions` that
    /// may still be deleted there, then takes every tick away. `None` while
    /// closed.
    pub fn delete_everywhere(
        &mut self,
        sessions: &[SessionId],
        modules: StorageModules<'_>,
    ) -> Answer {
        self.bulk(Bulk::DeleteEverywhere, sessions, modules)
    }

    /// Queues deleting `blob` on the server and every device. One whose
    /// deletion no row offers changes nothing. `None` while closed.
    pub fn delete_blob(&mut self, blob: BlobId, modules: StorageModules<'_>) -> Answer {
        let target = self.target(modules.core, |target| {
            target.blob == blob && target.offers.contains(&BlobAction::Delete)
        });
        if let Some(target) = target {
            save(modules.core, Action::DeleteBlob(blob), || {
                StoragePageError::BlobNotDeleted {
                    title: clean_line(&target.title),
                }
            })?;
        }
        Ok(self.answer(modules.core))
    }

    /// Takes back this device's own deletion or crop of a blob, `command`. One
    /// no row offers to discard changes nothing. `None` while closed.
    pub fn discard(&mut self, command: CommandId, modules: StorageModules<'_>) -> Answer {
        let target = self.target(modules.core, |target| {
            target
                .pending
                .is_some_and(|pending| pending.command == command && pending.discardable)
        });
        if let Some(target) = target
            && let Some(pending) = target.pending
        {
            save(modules.core, Action::Discard(command), || {
                let title = clean_line(&target.title);
                match pending.kind {
                    BlobCommand::Delete => StoragePageError::DeletionNotDiscarded { title },
                    BlobCommand::Crop => StoragePageError::CropNotDiscarded { title },
                }
            })?;
        }
        Ok(self.answer(modules.core))
    }

    /// Takes the server's report, the answer to request `req`. A failure keeps
    /// the one before it; an answer to an older request changes nothing.
    /// `None` while closed, and when the screen is the one already shown.
    pub fn reported(
        &mut self,
        req: u64,
        result: Result<StorageReport, TransportError>,
        core: &Core,
    ) -> Option<StorageScreen> {
        self.take(core, |storage| storage.reported(req, result))
    }

    /// Takes the server's report after its reclaim, request `req`, as
    /// [`reported`](StoragePage::reported) does.
    pub fn reclaimed(
        &mut self,
        req: u64,
        result: Result<StorageReport, TransportError>,
        core: &Core,
    ) -> Option<StorageScreen> {
        self.take(core, |storage| storage.reclaimed(req, result))
    }

    /// Takes the next step of reading this device's report for device
    /// request `req`, then asks for the step after, or takes the report once
    /// it is read, as [`reported`](StoragePage::reported) does. A step for an
    /// older request reads nothing. `None` while closed, halfway, and when
    /// the screen is the one already shown.
    pub fn device_step(&mut self, req: u64, core: &Core) -> Option<StorageScreen> {
        let scan = self.storage.device_scan(req)?;
        let result = match core.device_scan_step(scan) {
            Ok(DeviceScanStep::More) => {
                core.request(OwnerRequest::DeviceStorage { req });
                return None;
            }
            Ok(DeviceScanStep::Done(report)) => Ok(report),
            Err(error) => Err(error.to_string()),
        };
        self.device_read(req, result, core)
    }

    /// Takes one step of this device's reclaim `req`, the page open or not:
    /// once asked for, a reclaim goes on, and its last step asks for the
    /// report. A step that fails stops it, and the screen says why. `None`
    /// while closed, and while it goes on.
    pub fn reclaim_step(&mut self, req: u64, core: &Core) -> Option<StorageScreen> {
        match core.reclaim_step(req) {
            Ok(()) => None,
            Err(error) => {
                tracing::warn!(%error, "cannot reclaim this device's storage");
                self.device_reclaim_failed(req, error.to_string(), core)
            }
        }
    }

    /// Takes one step of deleting what removed sessions left, the page open or
    /// not ([`Core::purge_step`]). The last one has an open page read this
    /// device's report again: the one shown, or being read, is from before
    /// that. A step that fails ends the purge until the next removal or start,
    /// and is only logged: the sessions are gone for the user already. `None`
    /// while closed, and when the screen is the one already shown.
    pub fn purge_step(&mut self, core: &Core) -> Option<StorageScreen> {
        match core.purge_step() {
            Ok(Purge::More) => return None,
            Ok(Purge::Done) => {}
            Err(error) => {
                tracing::warn!(%error, "cannot delete what removed sessions left");
                return None;
            }
        }
        if self.is_open() {
            request(core, self.storage.device_changed());
        }
        self.changed(core)
    }

    /// This device's reclaim `req` stopped halfway: the screen says why. An
    /// older one changes nothing. `None` while closed.
    fn device_reclaim_failed(
        &mut self,
        req: u64,
        error: String,
        core: &Core,
    ) -> Option<StorageScreen> {
        self.take(core, |storage| storage.device_reclaim_failed(req, error))
    }

    /// Follows the replica's change: a blob of the report deleted or cropped
    /// since the last look, by any device, asks for the reports again: they
    /// are from before that. Nothing while closed.
    pub fn follow(&mut self, core: &Core) {
        let State::Open(opened) = &mut self.state else {
            return;
        };
        let gone = core.storage_view(&self.storage).gone;
        if !gone.is_subset(&opened.gone) {
            request(core, self.storage.refresh(core.online()));
        }
        opened.gone = gone;
    }

    /// The screen after the replica changed, as [`StoragePage::follow`] left
    /// the page. `None` while closed, and when the screen is the one already
    /// shown. Asks for nothing.
    pub fn synced(&mut self, core: &Core) -> Option<StorageScreen> {
        self.changed(core)
    }

    /// Takes this device's report, the answer to device request `req`.
    fn device_read(
        &mut self,
        req: u64,
        result: Result<DeviceStorage, String>,
        core: &Core,
    ) -> Option<StorageScreen> {
        self.take(core, |storage| storage.device_read(req, result))
    }

    /// Lets `storage` take an answer. A new report can still list a blob that
    /// is gone; it counts as seen, or `follow` would ask again for ever.
    fn take(&mut self, core: &Core, answer: impl FnOnce(&mut Storage)) -> Option<StorageScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        answer(&mut self.storage);
        opened.gone = core.storage_view(&self.storage).gone;
        self.changed(core)
    }

    /// Does `bulk` to those of `named` it is still allowed on. A change that
    /// can't be stored ends it there, with the rest still ticked.
    fn bulk(&mut self, bulk: Bulk, named: &[SessionId], modules: StorageModules<'_>) -> Answer {
        let State::Open(opened) = &mut self.state else {
            return Ok(None);
        };
        let listed = sessions_of(&modules.core.storage_view(&self.storage));
        let allowed: Vec<_> = listed
            .iter()
            .filter(|(_, facts)| named.contains(&facts.session) && bulk.allows(facts))
            .collect();
        for change in bulk.changes(&allowed) {
            save(modules.core, change.action, || change.failure)?;
            for session in &change.sessions {
                opened.ticked.remove(session);
            }
        }
        opened.ticked.clear();
        Ok(self.answer(modules.core))
    }

    /// The reports as they stand; `None` while closed.
    fn view(&self, core: &Core) -> Option<StorageView> {
        self.is_open().then(|| core.storage_view(&self.storage))
    }

    /// The first blob `wanted` picks from the list shown; `None` while closed.
    fn target(&self, core: &Core, wanted: impl Fn(&BlobTarget) -> bool) -> Option<BlobTarget> {
        let view = self.view(core)?;
        listed(&view, self.grouping)
            .into_iter()
            .filter_map(|(_, target)| target)
            .find(wanted)
    }

    /// The screen as it stands, taken as shown; `None` while closed.
    fn answer(&mut self, core: &Core) -> Option<StorageScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        let view = core.storage_view(&self.storage);
        let sessions: HashSet<SessionId> = sessions_of(&view)
            .iter()
            .map(|(_, facts)| facts.session)
            .collect();
        opened.ticked.retain(|session| sessions.contains(session));
        let screen = screen(&view, self.grouping, &opened.ticked);
        *opened.shown = screen.clone();
        Some(screen)
    }

    /// As [`answer`](StoragePage::answer), but `None` when the screen is the
    /// one already shown.
    fn changed(&mut self, core: &Core) -> Option<StorageScreen> {
        let State::Open(opened) = &self.state else {
            return None;
        };
        let before = opened.shown.clone();
        self.answer(core).filter(|screen| *screen != *before)
    }
}

/// Asks the engine or the replica's owner for each of `asked`, in order.
fn request<A: Into<Ask>>(core: &Core, asked: impl IntoIterator<Item = A>) {
    for ask in asked {
        core.request(ask);
    }
}

/// Applies `action`, which stores what it changes; `failure` names what a
/// refused write left undone.
fn save(
    core: &mut Core,
    action: Action,
    failure: impl FnOnce() -> StoragePageError,
) -> Result<(), StoragePageError> {
    core.dispatch(action).map_err(|error| {
        tracing::warn!(%error, "cannot save a change made on the storage page");
        failure()
    })
}

fn screen(view: &StorageView, grouping: Grouping, ticked: &HashSet<SessionId>) -> StorageScreen {
    let rows: Vec<StorageRow> = listed(view, grouping)
        .into_iter()
        .map(|(row, target)| StorageRow {
            label: clean_line(&row.label),
            detail: clean_line(&row.detail),
            size: row.size,
            target: target.as_ref().map(BlobTargetView::of),
            session: row.session.map(|facts| stored(&facts, ticked)),
        })
        .collect();
    StorageScreen {
        status: storage::status_line(view),
        server: server(view),
        device_status: storage::device_status_line(view),
        device: device(view),
        grouping,
        empty: (rows.is_empty() && view.report.is_some()).then(|| grouping.empty_label()),
        rows,
        selection: match grouping {
            Grouping::Sessions => Selection::of(view, ticked),
            Grouping::Blobs | Grouping::ShellRuns => None,
        },
    }
}

/// The rows of `grouping`, each with the blob it stands for.
fn listed(view: &StorageView, grouping: Grouping) -> Vec<(storage::Row, Option<BlobTarget>)> {
    rows(view, grouping)
        .into_iter()
        .enumerate()
        .map(|(at, row)| {
            // `row_target` builds every row again: only for one with a blob.
            let target = match row.actions {
                Some(_) => row_target(view, grouping, at),
                None => None,
            };
            (row, target)
        })
        .collect()
}

fn stored(facts: &SessionFacts, ticked: &HashSet<SessionId>) -> StoredSession {
    StoredSession {
        id: facts.session,
        opens: facts.here,
        ticked: ticked.contains(&facts.session),
    }
}

fn server(view: &StorageView) -> Option<Store> {
    let report = view.report.as_ref()?;
    Some(Store {
        kinds: storage::server_kinds(report),
        totals: storage::totals(report),
        reclaim: server_reclaim(view)?,
    })
}

fn device(view: &StorageView) -> Option<Store> {
    let device = view.device.as_ref()?;
    Some(Store {
        kinds: storage::device_kinds(device),
        totals: storage::device_totals(device),
        reclaim: device_reclaim(view)?,
    })
}

/// Of the server's space; `None` without a report.
fn server_reclaim(view: &StorageView) -> Option<Reclaim> {
    let report = view.report.as_ref()?;
    let running = view.status == StorageStatus::Reclaiming;
    Some(Reclaim::of(report.reclaimable, running))
}

/// Of this device's space; `None` without a report.
fn device_reclaim(view: &StorageView) -> Option<Reclaim> {
    let device = view.device.as_ref()?;
    let running = view.device_status == DeviceStatus::Reclaiming;
    Some(Reclaim::of(device.reclaimable, running))
}

impl Reclaim {
    fn of(reclaimable: u64, running: bool) -> Reclaim {
        if running {
            Reclaim::Running
        } else if reclaimable == 0 {
            Reclaim::Nothing
        } else {
            Reclaim::Offered(bytes(reclaimable))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::Utc;
    use skywave_proto::{
        BlobStorage, BlobUse, ContextId, Event, EventBatch, EventKind, SessionStorage,
    };
    use skywave_replica::{
        DeviceId, DeviceScan, PairedCredentials, PairedLink, Request, Seam, Seq,
    };

    use super::*;

    const KIB: u64 = 1024;

    /// A paired, online core with no engine, and the page over it.
    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        page: StoragePage,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            let seam = core.seam();
            let credentials = PairedCredentials {
                device_id: DeviceId::new(),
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
                page: StoragePage::default(),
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

        fn session(&self, archived: bool) -> SessionId {
            let id = SessionId::new();
            let created = EventKind::SessionCreated {
                workdir: "/srv/app".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            };
            self.log(id, created);
            if archived {
                let by = DeviceId::new();
                self.log(id, EventKind::SessionArchived { archived, by });
            }
            id
        }

        /// The reports and reclaims asked for since the last call: of the
        /// engine, then of the replica's owner.
        fn asked(&self) -> Vec<Ask> {
            let engine = std::iter::from_fn(|| self.seam.next_request())
                .filter(|request| {
                    matches!(
                        request,
                        Request::Storage { .. } | Request::ReclaimStorage { .. }
                    )
                })
                .map(Ask::from);
            let owner = std::iter::from_fn(|| self.seam.next_owner_request())
                .filter(|request| {
                    matches!(
                        request,
                        OwnerRequest::DeviceStorage { .. }
                            | OwnerRequest::ReclaimDeviceStorage { .. }
                    )
                })
                .map(Ask::from);
            engine.chain(owner).collect()
        }

        fn call<T>(&mut self, op: impl FnOnce(&mut StoragePage, StorageModules<'_>) -> T) -> T {
            op(
                &mut self.page,
                StorageModules {
                    core: &mut self.core,
                },
            )
        }

        /// What the worker does after the replica changed: the page follows
        /// the change, then answers with its screen if that changed.
        fn synced(&mut self) -> Option<StorageScreen> {
            self.page.follow(&self.core);
            self.page.synced(&self.core)
        }

        /// The ids of the two reports asked for: the server's, this device's.
        fn both_asked(&self) -> (u64, u64) {
            match self.asked()[..] {
                [
                    Ask::Engine(Request::Storage { req }),
                    Ask::Owner(OwnerRequest::DeviceStorage { req: device }),
                ] => (req, device),
                ref other => panic!("expected both reports asked for, got {other:?}"),
            }
        }

        /// Opens the page, answered by the server with `report` and by this
        /// device with [`device_report`].
        fn opened(&mut self, report: StorageReport) -> StorageScreen {
            self.call(|page, modules| page.open(1, modules.core));
            let (req, device) = self.both_asked();
            self.call(|page, modules| page.device_read(device, Ok(device_report()), modules.core));
            self.call(|page, modules| page.reported(req, Ok(report), modules.core))
                .unwrap()
        }

        fn queued(&self) -> usize {
            self.seam.pending_outbox().unwrap().len()
        }
    }

    fn device_report() -> DeviceStorage {
        DeviceStorage {
            database: 8 * KIB,
            reclaimable: 2 * KIB,
            blobs: 0,
            attachments: 0,
            sessions: Vec::new(),
        }
    }

    /// `sessions`, and `blobs` of the first of them.
    fn report(sessions: &[SessionId], blobs: &[BlobId]) -> StorageReport {
        StorageReport {
            database: 8 * KIB,
            reclaimable: 4 * KIB,
            event_blobs: 0,
            workdir_blobs: 0,
            shell_running: 0,
            log_file: None,
            free: None,
            min_free: 0,
            sessions: sessions
                .iter()
                .map(|&session| SessionStorage {
                    session,
                    events: 1,
                    event_bytes: KIB,
                    blobs: 0,
                    blob_bytes: 0,
                })
                .collect(),
            blobs: blobs
                .iter()
                .map(|&id| BlobStorage {
                    id,
                    session: sessions[0],
                    seq: Seq(1),
                    holds: BlobUse::ToolOutput,
                    size: KIB,
                })
                .collect(),
            shell_runs: Vec::new(),
        }
    }

    fn reclaims(screen: &StorageScreen) -> [Option<&Reclaim>; 2] {
        [&screen.server, &screen.device].map(|store| store.as_ref().map(|s| &s.reclaim))
    }

    #[test]
    fn opening_asks_both_and_shows_the_answers() {
        let mut f = Fixture::new();
        let screen = f.call(|page, modules| page.open(1, modules.core));
        assert_eq!(screen.status.as_deref(), Some("Asking the server…"));
        assert!(screen.device_status.unwrap().starts_with("Reading"));
        assert_eq!((screen.server, screen.device), (None, None));
        f.both_asked();

        f.page.close(1);
        let session = f.session(false);
        let screen = f.opened(report(&[session], &[]));
        assert_eq!((&screen.status, &screen.device_status), (&None, &None));
        assert_eq!(
            reclaims(&screen),
            [
                Some(&Reclaim::Offered("4.0 KiB".into())),
                Some(&Reclaim::Offered("2.0 KiB".into()))
            ]
        );
        assert!(screen.rows[0].session.unwrap().opens);
        assert_eq!(f.synced(), None);
    }

    #[test]
    fn this_devices_report_is_read_a_step_at_a_time_for_the_latest_ask() {
        let mut f = Fixture::new();
        f.session(false);
        f.call(|page, modules| page.open(1, modules.core));
        let (_, stale) = f.both_asked();
        f.call(|page, modules| page.refresh(modules.core));
        let (_, device) = f.both_asked();

        assert_eq!(
            f.call(|page, modules| page.device_step(stale, modules.core)),
            None
        );
        assert_eq!(f.asked(), [], "a stale step reads nothing");
        let mut steps = 0;
        let screen = loop {
            if let Some(screen) = f.call(|page, modules| page.device_step(device, modules.core)) {
                break screen;
            }
            assert_eq!(
                f.asked(),
                [OwnerRequest::DeviceStorage { req: device }.into()]
            );
            steps += 1;
        };
        assert_eq!(steps, 2, "the totals, then the one page of events");
        assert_eq!(f.asked(), []);
        assert_eq!(screen.device_status, None);
        assert!(screen.device.is_some());
    }

    #[test]
    fn a_failed_device_read_or_reclaim_says_so() {
        let mut f = Fixture::new();
        f.call(|page, modules| page.open(1, modules.core));
        let (_, device) = f.both_asked();
        let failed = Err("disk I/O error".to_owned());
        let screen = f
            .call(|page, modules| page.device_read(device, failed, modules.core))
            .unwrap();
        let said = screen.device_status.unwrap();
        assert!(said.starts_with("Could not read this device's"), "{said}");

        f.opened(report(&[], &[]));
        f.call(|page, modules| page.reclaim_device(modules.core));
        let asked = f.asked();
        let [Ask::Owner(OwnerRequest::ReclaimDeviceStorage { req })] = asked[..] else {
            panic!("expected one reclaim, got {asked:?}");
        };
        let screen = f
            .call(|page, modules| page.device_reclaim_failed(req, "full".into(), modules.core))
            .unwrap();
        let said = screen.device_status.as_deref().unwrap();
        assert!(
            said.starts_with("Could not reclaim this device's"),
            "{said}"
        );
        assert!(matches!(reclaims(&screen)[1], Some(Reclaim::Offered(_))));
    }

    #[test]
    fn a_reclaim_is_asked_once_and_only_when_offered() {
        let mut f = Fixture::new();
        f.call(|page, modules| page.open(1, modules.core));
        f.both_asked();
        f.call(|page, modules| page.reclaim_server(modules.core));
        f.call(|page, modules| page.reclaim_device(modules.core));
        assert_eq!(f.asked(), [], "no report offers one yet");

        f.opened(report(&[], &[]));
        for _ in 0..2 {
            f.call(|page, modules| page.reclaim_server(modules.core));
        }
        let asked = f.asked();
        let [Ask::Engine(Request::ReclaimStorage { req })] = asked[..] else {
            panic!("expected one reclaim, got {asked:?}");
        };
        let fresh = StorageReport {
            reclaimable: 0,
            ..report(&[], &[])
        };
        let screen = f
            .call(|page, modules| page.reclaimed(req, Ok(fresh), modules.core))
            .unwrap();
        assert_eq!(reclaims(&screen)[0], Some(&Reclaim::Nothing));
    }

    #[test]
    fn a_deleted_blob_asks_for_the_reports_again_once() {
        let mut f = Fixture::new();
        let session = f.session(false);
        let blob = BlobId::new();
        f.opened(report(&[session], &[blob]));
        f.log(
            session,
            EventKind::BlobDeleted {
                blob,
                holds: BlobUse::ToolOutput,
                by: DeviceId::new(),
            },
        );
        let _ = f.call(|page, modules| page.synced(modules.core));
        assert_eq!(f.asked(), [], "the screen asks for nothing");
        f.call(|page, modules| page.follow(modules.core));
        let (req, _) = f.both_asked();
        // The new report still lists it, and that asks for nothing.
        let stale = report(&[session], &[blob]);
        f.call(|page, modules| page.reported(req, Ok(stale), modules.core));
        f.synced();
        assert_eq!(f.asked(), []);
    }

    #[test]
    fn a_blob_is_deleted_once_and_its_deletion_discarded() {
        let mut f = Fixture::new();
        let session = f.session(false);
        let blob = BlobId::new();
        f.opened(report(&[session], &[blob]));
        f.call(|page, modules| page.pick_grouping(Grouping::Blobs, modules.core));
        f.call(|page, modules| page.delete_blob(BlobId::new(), modules))
            .unwrap();
        assert_eq!(f.queued(), 0, "not listed");
        f.call(|page, modules| page.delete_blob(blob, modules))
            .unwrap();
        let screen = f
            .call(|page, modules| page.delete_blob(blob, modules))
            .unwrap()
            .unwrap();
        assert_eq!(f.queued(), 1, "a second tap");

        let discard = screen.rows[0].target.as_ref().unwrap().discard_id.unwrap();
        let screen = f
            .call(|page, modules| page.discard(discard, modules))
            .unwrap()
            .unwrap();
        assert_eq!(f.queued(), 0);
        let target = screen.rows[0].target.as_ref().unwrap();
        assert!(target.delete_question.is_some());
    }

    #[test]
    fn a_selection_names_what_each_action_may_be_done_to() {
        let mut f = Fixture::new();
        let (active, archived) = (f.session(false), f.session(true));
        f.opened(report(&[active, archived], &[]));
        f.call(|page, modules| page.tick(SessionId::new(), true, modules.core));
        f.call(|page, modules| page.tick(active, true, modules.core));
        let screen = f
            .call(|page, modules| page.tick(archived, true, modules.core))
            .unwrap();
        let selection = screen.selection.clone().unwrap();
        assert_eq!((selection.count, selection.archive), (2, vec![active]));
        let remove = selection.remove.unwrap();
        assert_eq!(remove.sessions, [archived]);
        assert!(remove.text.starts_with("Remove 1 session from this"));
        assert!(remove.text.contains("\n1 selected can't be removed yet"));
        assert_eq!(selection.delete_everywhere.unwrap().sessions, [archived]);

        // The ticks wait behind another list.
        let blobs = f.call(|page, modules| page.pick_grouping(Grouping::Blobs, modules.core));
        assert_eq!(blobs.unwrap().selection, None);
        let back = f.call(|page, modules| page.pick_grouping(Grouping::Sessions, modules.core));
        assert_eq!(back, Some(screen));
        let cleared = f.call(|page, modules| page.clear_ticks(modules.core));
        assert_eq!(cleared.unwrap().selection, None);
    }

    #[test]
    fn a_bulk_action_skips_what_it_may_not_be_done_to() {
        let mut f = Fixture::new();
        let (active, archived) = (f.session(false), f.session(true));
        f.opened(report(&[active, archived], &[]));
        f.call(|page, modules| page.tick(active, true, modules.core));
        let both = [active, archived];
        let screen = f
            .call(|page, modules| page.archive(&both, modules))
            .unwrap();
        assert_eq!(f.queued(), 1);
        assert_eq!(screen.unwrap().selection, None);

        // The first is still being archived, so only the other may go.
        let screen = f.call(|page, modules| page.remove(&both, modules)).unwrap();
        let opens = screen
            .unwrap()
            .rows
            .iter()
            .filter_map(|row| row.session)
            .filter(|s| s.opens)
            .count();
        assert_eq!(opens, 1);
    }

    #[test]
    fn what_the_device_cannot_save_fails_and_stays_ticked() {
        let mut f = Fixture::new();
        let session = f.session(true);
        f.opened(report(&[session], &[]));
        let before = f.call(|page, modules| page.tick(session, true, modules.core));
        f.core.db().refuse_writes().unwrap();
        let failed = f.call(|page, modules| page.delete_everywhere(&[session], modules));
        assert!(matches!(failed, Err(StoragePageError::NotDeleted { .. })));
        assert_eq!(f.queued(), 0);
        let screen = f.call(|page, modules| page.tick(session, true, modules.core));
        assert_eq!(screen, before);
    }

    #[test]
    fn the_end_of_a_purge_has_an_open_page_read_this_device_again() {
        let mut f = Fixture::new();
        let sessions = [f.session(true), f.session(true)];
        f.opened(report(&sessions, &[]));
        f.call(|page, modules| page.remove(&sessions[..1], modules))
            .unwrap();
        assert_eq!(f.asked(), [], "not before the purge ends");
        let screen = f.call(|page, modules| page.purge_step(modules.core));
        let asked = f.asked();
        let [Ask::Owner(OwnerRequest::DeviceStorage { req })] = asked[..] else {
            panic!("expected this device's report asked for, got {asked:?}");
        };
        assert_eq!(screen, None, "the one before stays until it is read");

        // One that ends while the report is read starts that over: its steps
        // are asked for already.
        f.call(|page, modules| page.device_step(req, modules.core));
        f.asked();
        f.call(|page, modules| page.remove(&sessions[1..], modules))
            .unwrap();
        f.call(|page, modules| page.purge_step(modules.core));
        assert_eq!(f.asked(), []);
        assert_eq!(
            f.page.storage.device_scan(req),
            Some(&mut DeviceScan::default())
        );
    }

    #[test]
    fn a_purge_goes_on_with_the_page_closed_and_reads_nothing() {
        let mut f = Fixture::new();
        let session = f.session(true);
        f.opened(report(&[session], &[]));
        f.call(|page, modules| page.remove(&[session], modules))
            .unwrap();
        f.page.close(1);
        assert_eq!(f.call(|page, modules| page.purge_step(modules.core)), None);
        assert_eq!(f.asked(), []);
        // A scan sizes every event there is, a removed session's too.
        let mut scan = DeviceScan::default();
        let left = loop {
            if let DeviceScanStep::Done(left) = f.core.device_scan_step(&mut scan).unwrap() {
                break left;
            }
        };
        assert_eq!(left.sessions, []);
    }

    #[test]
    fn a_removal_the_device_cannot_save_removes_none() {
        let mut f = Fixture::new();
        let sessions = [f.session(true), f.session(true)];
        f.opened(report(&sessions, &[]));
        f.call(|page, modules| page.tick(sessions[0], true, modules.core));
        let before = f.call(|page, modules| page.tick(sessions[1], true, modules.core));
        // The second one's tombstone is refused, the first one's is not.
        let refused = format!(
            "CREATE TRIGGER refused BEFORE INSERT ON deleted_sessions
             WHEN NEW.session_id = '{}'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            sessions[1].0
        );
        f.core.db().run_sql(&refused).unwrap();
        let failed = f.call(|page, modules| page.remove(&sessions, modules));
        assert_eq!(failed, Err(StoragePageError::NoneRemoved));
        let screen = f.call(|page, modules| page.tick(sessions[0], true, modules.core));
        assert_eq!(screen, before, "both are there, and ticked");

        f.core.db().run_sql("DROP TRIGGER refused").unwrap();
        let screen = f.call(|page, modules| page.remove(&sessions, modules));
        let screen = screen.unwrap().unwrap();
        assert_eq!(screen.selection, None);
        let stored = screen.rows.iter().filter_map(|row| row.session);
        assert_eq!(stored.filter(|session| session.opens).count(), 0);
    }

    #[test]
    fn closed_it_answers_nothing_and_a_late_close_changes_nothing() {
        let mut f = Fixture::new();
        f.call(|page, modules| page.open(1, modules.core));
        let (first, _) = f.both_asked();
        f.call(|page, modules| page.open(2, modules.core));
        f.page.close(1);
        assert!(f.page.is_open());
        let late = f.call(|page, modules| page.reported(first, Ok(report(&[], &[])), modules.core));
        assert_eq!(late, None, "an answer to the visit before");

        f.asked();
        f.page.close(2);
        assert_eq!(f.call(|page, modules| page.refresh(modules.core)), None);
        assert_eq!(f.synced(), None);
        assert_eq!(f.asked(), []);
    }
}

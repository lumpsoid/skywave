//! The worker: one thread that owns every page, and answers one
//! [`Request`] at a time (`ARCH-CORE-HEAD.md` C6-C8).
//!
//! It is also the replica's one writer of what the link, the outbox and page
//! answers bring: the engine's reports arrive as [`Request::Sync`] and go to
//! the [`SyncInbox`] it owns. What the core asks of its owner arrives as
//! [`Request::Owner`], without passing through the engine.
//!
//! - [`Worker::answer`]: a request in, the signals it sends out.
//! - `worker/<page>.rs`: one page's mapping.
//! - [`stay_connected`]: when Dart is asked for the background service.
//! - [`alerts`]: the system notifications each change to the replica asks for.
//! - [`follow`]: which other pages a request changes.
//! - [`progress`]: how often a download's count shows.
//! - [`forward`]: a page's Dart channel into the worker's queue.
//! - [`thread`]: the thread and its queue.

pub(crate) mod alerts;
mod approvals;
#[cfg(test)]
mod blob_progress_cost;
#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "android"))]
mod boot_cost;
#[cfg(test)]
mod catch_up_cost;
#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "android"))]
mod commit_cost;
#[cfg(test)]
mod composer_cost;
pub(crate) mod crop;
mod follow;
pub(crate) mod forward;
mod link;
mod notifications;
#[cfg(test)]
mod open_page_cost;
mod pairing;
#[cfg(test)]
pub(crate) mod probe;
mod progress;
#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "android"))]
mod pull_cost;
mod search;
mod server_addresses;
mod session;
mod session_info;
#[cfg(test)]
mod session_list_cost;
mod sessions;
mod settings;
mod start;
mod stay_connected;
mod storage;
#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "android"))]
mod storage_steps_cost;
mod thread;
mod usage;
mod usage_limits;
mod workdir;
#[cfg(test)]
mod workdir_cost;
mod worktrees;

#[doc(hidden)]
pub use session::shown_bytes;

use std::fmt;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::Local;
use rinf::RustSignal;
use skywave_pages::alerts::Alerts;
use skywave_pages::pages::approvals::ApprovalsPage;
use skywave_pages::pages::crop::CropPage;
use skywave_pages::pages::link::LinkPage;
use skywave_pages::pages::notifications::NotificationsPage;
use skywave_pages::pages::pairing::PairingPage;
use skywave_pages::pages::search::SearchPage;
use skywave_pages::pages::server_addresses::ServerAddressesPage;
use skywave_pages::pages::session::SessionPage;
use skywave_pages::pages::session_info::SessionInfoPage;
use skywave_pages::pages::sessions::SessionsPage;
use skywave_pages::pages::settings::SettingsPage;
use skywave_pages::pages::storage::StoragePage;
use skywave_pages::pages::usage::UsagePage;
use skywave_pages::pages::usage_limits::UsageLimitsPage;
use skywave_pages::pages::workdir::WorkdirPage;
use skywave_pages::pages::worktrees::WorktreesPage;
use skywave_pages::preferences::Preferences;
use skywave_replica::{
    Action, ChangeCount, ChangedSince, Core, OwnerRequest, PageAnswer, SessionId, SyncInbox,
    SyncReport,
};

use self::follow::SessionPagesMoved;
use self::progress::ProgressFloor;
use crate::signals::{
    AlertShown, ApprovalsIntent, ApprovalsShown, BackgroundServiceShown, BootFailed, Booted,
    CropIntent, CropShown, HubFailed, LinkIntent, LinkShown, NotificationsIntent,
    NotificationsShown, PairingIntent, PairingShown, SearchIntent, SearchShown,
    ServerAddressesIntent, ServerAddressesShown, SessionInfoIntent, SessionInfoShown,
    SessionIntent, SessionShown, SessionsIntent, SessionsShown, SettingsIntent, SettingsShown,
    StorageIntent, StorageShown, TimelineShown, UsageIntent, UsageLimitsIntent, UsageLimitsShown,
    UsageShown, WorkdirIntent, WorkdirShown, WorkdirTextShown, WorktreesIntent, WorktreesShown,
};

pub(crate) use thread::{WorkerThread, owner_requests, sync_reports};

/// One thing the worker is asked to do. Each page that moves adds its
/// intents.
#[derive(Debug)]
pub(crate) enum Request {
    /// The core is open: tell Dart `Booted`, with the page to start on.
    Booted,
    /// The app came on screen, or left it.
    OnScreen(bool),
    /// Cut the link's backoff wait short: the app came back on screen while
    /// the background service held the link, or something took it again.
    RetryNow,
    /// The sync engine brings something, or asks what to do next.
    Sync(SyncReport),
    /// The core asks its owner for work of its own: the outbox's next
    /// command, or a step of reading or reclaiming this device's storage, or of
    /// deleting what removed sessions left. The thread takes such a step only
    /// while nothing else waits, a due wake or a search step included.
    Owner(OwnerRequest),
    /// A minute passed: what says how long ago something was may be out of
    /// date.
    Tick,
    /// The time [`Worker::next_wake`] asked for came, at the instant given:
    /// what waited on a pause is due, a draft or a read mark.
    Wake(Instant),
    /// Take the next step of the search page's search. Queued by no
    /// one: the thread asks for it while nothing else waits
    /// ([`Worker::due_step`]).
    SearchStep,
    /// The hub is closing: save what must be saved, drop the search under
    /// way. The last request, but for what sync may still report.
    Stop,
    Approvals(ApprovalsIntent),
    Crop(CropIntent),
    Link(LinkIntent),
    Notifications(NotificationsIntent),
    Pairing(PairingIntent),
    Search(SearchIntent),
    ServerAddresses(ServerAddressesIntent),
    Session(SessionIntent),
    SessionInfo(SessionInfoIntent),
    Sessions(SessionsIntent),
    Settings(SettingsIntent),
    Storage(StorageIntent),
    Usage(UsageIntent),
    UsageLimits(UsageLimitsIntent),
    Workdir(WorkdirIntent),
    Worktrees(WorktreesIntent),
    #[cfg(test)]
    Probe(probe::ProbeIntent),
    #[cfg(test)]
    Echo(probe::EchoIntent),
}

/// One signal to Dart. Each page that moves adds its `Shown`.
#[derive(Debug, PartialEq)]
pub(crate) enum Out {
    Alert(AlertShown),
    /// Of no page: the core is open.
    Booted(Booted),
    /// Of no page, and the hub task's: the core could not be opened.
    BootFailed(BootFailed),
    /// Of no page, and the hub task's: the hub failed and closed the core.
    HubFailed(HubFailed),
    Approvals(ApprovalsShown),
    Crop(CropShown),
    Link(LinkShown),
    Notifications(NotificationsShown),
    Pairing(PairingShown),
    Search(SearchShown),
    ServerAddresses(ServerAddressesShown),
    Session(SessionShown),
    /// The session page's rows, apart from the rest of it (D72).
    Timeline(TimelineShown),
    SessionInfo(SessionInfoShown),
    Sessions(SessionsShown),
    Settings(SettingsShown),
    Storage(StorageShown),
    Usage(UsageShown),
    UsageLimits(UsageLimitsShown),
    Workdir(WorkdirShown),
    /// The text the workdir page shows, apart from the rest of it (D72).
    WorkdirText(WorkdirTextShown),
    Worktrees(WorktreesShown),
    /// Of no page: what the preferences ask of the background service.
    BackgroundService(BackgroundServiceShown),
    #[cfg(test)]
    Probe(probe::ProbeShown),
    #[cfg(test)]
    Echo(probe::EchoShown),
}

impl Out {
    /// Sends the signal to Dart.
    pub(crate) fn send(self) {
        match self {
            Out::Alert(shown) => shown.send_signal_to_dart(),
            Out::Booted(booted) => booted.send_signal_to_dart(),
            Out::BootFailed(failed) => failed.send_signal_to_dart(),
            Out::HubFailed(failed) => failed.send_signal_to_dart(),
            Out::Approvals(shown) => shown.send_signal_to_dart(),
            Out::Crop(shown) => shown.send_signal_to_dart(),
            Out::Link(shown) => shown.send_signal_to_dart(),
            Out::Notifications(shown) => shown.send_signal_to_dart(),
            Out::Pairing(shown) => shown.send_signal_to_dart(),
            Out::Search(shown) => shown.send_signal_to_dart(),
            Out::ServerAddresses(shown) => shown.send_signal_to_dart(),
            Out::Session(shown) => shown.send_signal_to_dart(),
            Out::Timeline(shown) => shown.send_signal_to_dart(),
            Out::SessionInfo(shown) => shown.send_signal_to_dart(),
            Out::Sessions(shown) => shown.send_signal_to_dart(),
            Out::Settings(shown) => shown.send_signal_to_dart(),
            Out::Storage(shown) => shown.send_signal_to_dart(),
            Out::Usage(shown) => shown.send_signal_to_dart(),
            Out::UsageLimits(shown) => shown.send_signal_to_dart(),
            Out::Workdir(shown) => shown.send_signal_to_dart(),
            Out::WorkdirText(shown) => shown.send_signal_to_dart(),
            Out::Worktrees(shown) => shown.send_signal_to_dart(),
            Out::BackgroundService(shown) => shown.send_signal_to_dart(),
            // No Dart side.
            #[cfg(test)]
            Out::Probe(_) | Out::Echo(_) => {}
        }
    }
}

/// What more than one page uses, lent to a page for one call.
#[derive(Debug)]
pub(crate) struct Shared {
    /// The replica: every page reads it, and a page that writes is lent it
    /// `&mut` for that call. Gone with the worker, before the core closes.
    core: Core,
    /// What the user chose on this device.
    preferences: Preferences,
}

/// Every page's controller.
#[derive(Debug)]
pub(crate) struct Pages {
    approvals: ApprovalsPage,
    crop: CropPage,
    link: LinkPage,
    notifications: NotificationsPage,
    pairing: PairingPage,
    search: SearchPage,
    server_addresses: ServerAddressesPage,
    session: SessionPage,
    session_info: SessionInfoPage,
    sessions: SessionsPage,
    settings: SettingsPage,
    storage: StoragePage,
    usage: UsagePage,
    usage_limits: UsageLimitsPage,
    workdir: WorkdirPage,
    worktrees: WorktreesPage,
    #[cfg(test)]
    probe: probe::ProbePage,
    #[cfg(test)]
    echo: probe::EchoPage,
}

impl Pages {
    /// Every page, closed. The session pages are given the ids their first
    /// New session here starts.
    fn new() -> Pages {
        Pages {
            approvals: ApprovalsPage::default(),
            crop: CropPage::default(),
            link: LinkPage::default(),
            notifications: NotificationsPage::default(),
            pairing: PairingPage::default(),
            search: SearchPage::new(Local),
            server_addresses: ServerAddressesPage::default(),
            session: SessionPage::new(SessionId::new()),
            session_info: SessionInfoPage::default(),
            sessions: SessionsPage::new(SessionId::new(), Local),
            settings: SettingsPage::new(skywave_version::VERSION),
            storage: StoragePage::default(),
            usage: UsagePage::new(Local),
            usage_limits: UsageLimitsPage::default(),
            workdir: WorkdirPage::default(),
            worktrees: WorktreesPage::default(),
            #[cfg(test)]
            probe: probe::ProbePage::default(),
            #[cfg(test)]
            echo: probe::EchoPage::default(),
        }
    }
}

/// Owns every shared concept, every page and the replica's side of sync.
#[derive(Debug)]
pub(crate) struct Worker {
    shared: Shared,
    pages: Pages,
    /// Writes what sync brings. No page is lent it.
    inbox: SyncInbox,
    /// The system notifications each change to the replica asks for. No
    /// page is lent it.
    alerts: Alerts,
    /// The core's count of changes when the alerts and the pages that follow
    /// a change last looked; `None` before the first request, so that the
    /// first looks at the replica as it opened.
    seen_changes: Option<ChangeCount>,
    /// When the pages that show a download's count look again for that
    /// alone.
    progress: ProgressFloor,
    clock: WallClock,
    /// Whether the app is on screen. Off it the system may kill the app at
    /// any time, so nothing may wait to be saved.
    on_screen: bool,
}

impl Worker {
    /// A worker with every page closed, over `core` and the `preferences`
    /// stored in it, the app on screen.
    pub(crate) fn new(core: Core, preferences: Preferences, clock: WallClock) -> Worker {
        Worker {
            inbox: SyncInbox::new(&core),
            alerts: Alerts::default(),
            seen_changes: None,
            progress: ProgressFloor::default(),
            shared: Shared { core, preferences },
            pages: Pages::new(),
            clock,
            on_screen: true,
        }
    }

    /// Answers `request`: its page's answer, then the screens of the other
    /// pages it changed, then what the system notifications must do. A
    /// request that changed the replica (sync's, a page's own write, a read
    /// mark), or that finds it changed beside the worker, moves every page
    /// that shows it and has the alerts look again, with no page open too.
    pub(crate) fn answer(&mut self, request: Request) -> Vec<Out> {
        // Read before the request moves.
        let mut followers = follow::followers(&request);
        // The monotonic time, once per request, for what waits on a pause.
        let now = if let Request::Wake(at) = request {
            at
        } else {
            Instant::now()
        };
        // The wall clock, once per request: the request's page and every
        // page it moves see one time.
        let clock = self.clock.read();
        let (shared, pages) = (&mut self.shared, &mut self.pages);
        let mut outs = match request {
            Request::OnScreen(on_screen) => {
                self.on_screen = on_screen;
                if on_screen {
                    stay_connected::ask(shared)
                } else {
                    // The system may end the app at any time while it is away.
                    session::away(shared, &mut pages.session, now);
                    Vec::new()
                }
            }
            Request::Wake(_) => {
                session::wake(shared, &mut pages.session, now);
                Vec::new()
            }
            Request::SearchStep => search::step(shared, &mut pages.search, clock)
                .into_iter()
                .collect(),
            Request::Stop => {
                session::away(shared, &mut pages.session, now);
                pages.search.stop();
                Vec::new()
            }
            Request::Booted => {
                let mut outs = vec![start::booted(&shared.core)];
                outs.extend(stay_connected::ask(shared));
                outs
            }
            Request::RetryNow => {
                if let Err(error) = shared.core.dispatch(Action::RetryNow) {
                    tracing::warn!(%error, "cannot retry the link");
                }
                Vec::new()
            }
            // Kept nowhere, so each goes to its page and not to the inbox.
            Request::Sync(SyncReport::Answer {
                req,
                answer: PageAnswer::Dirs(result),
            }) => sessions::directories_listed(shared, &mut pages.sessions, req, result, clock),
            Request::Sync(SyncReport::Answer {
                req,
                answer: PageAnswer::Conversations(result),
            }) => sessions::conversations_listed(shared, &mut pages.sessions, req, result, clock),
            Request::Sync(SyncReport::Answer {
                req,
                answer: PageAnswer::Worktrees(result),
            }) => worktrees::listed(shared, &mut pages.worktrees, req, result),
            Request::Sync(SyncReport::Answer {
                req,
                answer: PageAnswer::Storage(result),
            }) => storage::reported(shared, &mut pages.storage, req, result),
            Request::Sync(SyncReport::Answer {
                req,
                answer: PageAnswer::StorageReclaimed(result),
            }) => storage::reclaimed(shared, &mut pages.storage, req, result),
            Request::Sync(SyncReport::Answer {
                req,
                answer: PageAnswer::LinesIndexed(result),
            }) => crop::indexed(shared, &mut pages.crop, req, result)
                .into_iter()
                .collect(),
            Request::Sync(SyncReport::Answer {
                req,
                answer: PageAnswer::LinesRead(result),
            }) => crop::lines_read(shared, &mut pages.crop, req, result)
                .into_iter()
                .collect(),
            Request::Sync(SyncReport::Answer {
                req,
                answer: PageAnswer::AttachmentPrepared(result),
            }) => session::attachment_prepared(shared, &mut pages.session, req, result, now),
            // Kept in the replica, which the pages that show it follow.
            Request::Sync(
                report @ (SyncReport::Link { .. }
                | SyncReport::LinkStopped { .. }
                | SyncReport::Pairing(_)
                | SyncReport::Blob { .. }
                | SyncReport::BlobQueue(_)
                | SyncReport::Answer {
                    answer:
                        PageAnswer::UsageLimits(_)
                        | PageAnswer::LoginStarted(_)
                        | PageAnswer::LoginFinished(_)
                        | PageAnswer::Workdir { .. }
                        | PageAnswer::Pushed { .. }
                        | PageAnswer::Transcribed(_),
                    ..
                }),
            ) => {
                self.inbox.take(report);
                Vec::new()
            }
            Request::Owner(OwnerRequest::ReclaimDeviceStorage { req }) => {
                storage::reclaim_step(shared, &mut pages.storage, req)
            }
            Request::Owner(OwnerRequest::DeviceStorage { req }) => {
                storage::device_step(shared, &mut pages.storage, req)
            }
            Request::Owner(OwnerRequest::PurgeDeleted) => {
                storage::purge_step(shared, &mut pages.storage)
            }
            Request::Owner(request @ OwnerRequest::OutboxChanged) => {
                self.inbox.serve(request);
                Vec::new()
            }
            Request::Tick => Vec::new(),
            Request::Approvals(intent) => approvals::handle(shared, &mut pages.approvals, intent),
            Request::Crop(intent) => crop::handle(shared, &mut pages.crop, intent)
                .into_iter()
                .collect(),
            Request::Link(intent) => link::handle(shared, &mut pages.link, intent, clock),
            Request::Notifications(intent) => {
                notifications::handle(shared, &mut pages.notifications, intent)
            }
            Request::Pairing(intent) => pairing::handle(shared, &mut pages.pairing, intent),
            Request::Search(intent) => search::handle(shared, &mut pages.search, intent, clock)
                .into_iter()
                .collect(),
            Request::ServerAddresses(intent) => {
                server_addresses::handle(shared, &mut pages.server_addresses, intent)
            }
            Request::Session(intent) => {
                session::handle(shared, &mut pages.session, intent, now, !self.on_screen)
            }
            Request::SessionInfo(intent) => {
                session_info::handle(shared, &mut pages.session_info, intent, clock)
            }
            Request::Sessions(intent) => {
                sessions::handle(shared, &mut pages.sessions, intent, clock)
            }
            Request::Settings(intent) => {
                settings::handle(shared, &mut pages.settings, intent, clock)
            }
            Request::Storage(intent) => storage::handle(shared, &mut pages.storage, intent),
            Request::Usage(intent) => usage::handle(shared, &mut pages.usage, intent, clock),
            Request::UsageLimits(intent) => {
                usage_limits::handle(shared, &mut pages.usage_limits, intent, clock)
            }
            Request::Workdir(intent) => workdir::handle(shared, &mut pages.workdir, intent, clock),
            Request::Worktrees(intent) => worktrees::handle(shared, &mut pages.worktrees, intent),
            #[cfg(test)]
            Request::Probe(intent) => probe::handle(shared, &mut pages.probe, intent, clock),
            #[cfg(test)]
            Request::Echo(intent) => probe::handle_echo(shared, &mut pages.echo, intent),
        };
        // What the request brought on screen, or the time that passed, may
        // be due to be read: the session list then shows it read.
        if session::mark_due(shared, &mut pages.session, now) {
            followers.read_marked();
        }
        // Read before the follows: a page that follows the change by asking
        // for more, as the workdir's for a file's content or the session's
        // for a download, is found at the next request.
        let count = shared.core.change_count();
        let seen = self.seen_changes.replace(count);
        let since = seen.map_or(ChangedSince::More, |seen| count.since(seen));
        let changed = since == ChangedSince::More;
        // A closed page has no session to be left alone for, and the session
        // page may still have a draft or a move to settle.
        let moved_on = |open: Option<SessionId>| match (seen, open) {
            (Some(seen), Some(open)) => shared.core.session_touched_since(open, seen),
            (None, _) | (_, None) => true,
        };
        let moved = SessionPagesMoved {
            session: moved_on(pages.session.open_on()),
            session_info: moved_on(pages.session_info.open_on()),
        };
        if changed {
            followers.replica_changed(moved);
            follow::changed(shared, pages, now, moved.session);
        }
        // Only downloads' counts moved: the pages that show them look, at
        // most once a second, and nothing else follows. A change that left
        // the session page alone moved no count and showed none, so one
        // that waits goes on waiting.
        let counts = if moved.session {
            since
        } else {
            ChangedSince::Nothing
        };
        if self.progress.after(counts, now) {
            followers.download_progress();
        }
        outs.extend(follow::refresh(followers, shared, pages, clock));
        if changed {
            outs.extend(alerts::synced(shared, &mut self.alerts));
        }
        outs
    }

    /// When something is due without input at or after `now`, for
    /// [`Request::Wake`]: a draft whose typing paused, a read mark, or a
    /// download's count the pages have not shown. `None` while nothing waits.
    pub(crate) fn next_wake(&self, now: Instant) -> Option<Instant> {
        #[cfg(test)]
        self.pages.probe.next_wake();
        let session = session::next_wake(&self.shared, &self.pages.session, now);
        session.into_iter().chain(self.progress.next_wake()).min()
    }

    /// Work to do while nothing is queued: [`Request::SearchStep`] while the
    /// search page has a search under way. `None` while there is none.
    pub(crate) fn due_step(&self) -> Option<Request> {
        self.pages.search.searching().then_some(Request::SearchStep)
    }
}

/// The wall clock in Unix seconds, which the worker reads once per request
/// (C5).
#[derive(Debug, Clone, Copy)]
pub(crate) struct WallClock(pub(crate) fn() -> Result<i64, ClockError>);

/// The wall clock as one request read it: its page and every page it moves
/// see this one time. A clock that can't be read fails only the operations
/// that need the time.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clock(Result<i64, ClockError>);

/// The system's clock can't be read as a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClockError;

impl fmt::Display for ClockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("This device's clock is set before 1970. Set it to the right time.")
    }
}

impl WallClock {
    /// The system's clock.
    pub(crate) const WALL: WallClock = WallClock(|| {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ClockError)?;
        i64::try_from(since.as_secs()).map_err(|_| ClockError)
    });

    /// The time now, for one request.
    pub(crate) fn read(self) -> Clock {
        Clock((self.0)())
    }
}

impl Clock {
    /// Runs `op` at the time the request read. A clock that couldn't be
    /// read, or `op` failing, gives the message the page shows.
    pub(crate) fn run<T, E: fmt::Display>(
        self,
        op: impl FnOnce(i64) -> Result<T, E>,
    ) -> Result<T, String> {
        let now = self.0.map_err(|error| error.to_string())?;
        op(now).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod tests {
    use std::cell::Cell;
    use std::sync::mpsc::Receiver;

    use skywave_proto::{
        BlobId, BlobRef, CommandResult, ContentHash, Event, EventBatch, EventKind, Full,
        HelloResponse, LogId, LogRun, RunId, RunsSince, ServerId, ToolResult, TranscribeResult,
    };
    use skywave_replica::{
        Action, BlobAnswer, BlobAsk, BlobQueueChange, BlobStatus, ConnectionId, ContextId, Core,
        DeviceId, LinkOrder, LinkReport, OutboxStatus, PROTOCOL_VERSION, PageAnswer, PairError,
        Paired, PairedCredentials, PairedLink, PushOutcome, PushState, Request as CoreRequest,
        SendOutcome, Seq, SessionId, TranscriptionState, TransportError, WorkdirPane,
    };

    use super::probe::{EchoIntent, EchoShown, ProbeIntent, ProbeShown};
    use super::*;

    thread_local! {
        static READS: Cell<i64> = const { Cell::new(0) };
    }

    /// Reads 1, then 2, and so on, from each [`worker`] on.
    const COUNTING: WallClock = WallClock(|| {
        READS.with(|reads| {
            reads.set(reads.get() + 1);
            Ok(reads.get())
        })
    });

    const BROKEN: WallClock = WallClock(|| Err(ClockError));

    /// The core a worker is tested over: no engine serves it.
    pub(crate) struct Replica {
        _dir: tempfile::TempDir,
        pub(crate) core: Core,
    }

    impl Replica {
        pub(crate) fn new() -> Replica {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            Replica { _dir: dir, core }
        }

        pub(crate) fn worker(&self, clock: WallClock) -> Worker {
            self.worker_with(clock, false)
        }

        /// A worker on a device that has the background service or not.
        pub(crate) fn worker_with(&self, clock: WallClock, background_service: bool) -> Worker {
            let preferences =
                Preferences::open(self.core.db(), self._dir.path(), background_service);
            Worker::new(self.core.clone(), preferences, clock)
        }

        /// The core's data dir, gone with this.
        pub(crate) fn dir(&self) -> &std::path::Path {
            self._dir.path()
        }

        /// From here on the pairing's record can't be written.
        pub(crate) fn refuse_pairing_writes(&self) {
            std::fs::create_dir(self._dir.path().join("pairing.json.new")).unwrap();
        }
    }

    /// A worker for tests of its pages, whose tables are the connection's
    /// own: the replica's directory may go.
    fn worker(clock: WallClock) -> Worker {
        READS.set(0);
        Replica::new().worker(clock)
    }

    fn open_probe(worker: &mut Worker) -> Vec<Out> {
        worker.answer(Request::Probe(ProbeIntent::Open { epoch: 0 }))
    }

    #[test]
    fn a_request_is_answered_then_the_page_it_moves_follows() {
        let mut worker = worker(COUNTING);
        open_probe(&mut worker);
        assert_eq!(
            worker.answer(Request::Echo(EchoIntent::Open)),
            [Out::Echo(EchoShown { count: 0 })],
            "opening the follower moves no other page"
        );
        assert_eq!(
            worker.answer(Request::Probe(ProbeIntent::Add)),
            [
                Out::Probe(ProbeShown::Count { count: 1, at: 3 }),
                Out::Echo(EchoShown { count: 1 }),
            ]
        );
    }

    #[test]
    fn a_closed_page_follows_nothing() {
        let mut worker = worker(COUNTING);
        open_probe(&mut worker);
        worker.answer(Request::Echo(EchoIntent::Open));
        assert_eq!(worker.answer(Request::Echo(EchoIntent::Close)), []);
        assert_eq!(
            worker.answer(Request::Probe(ProbeIntent::Add)),
            [Out::Probe(ProbeShown::Count { count: 1, at: 4 })]
        );
    }

    #[test]
    fn the_pages_one_request_moves_see_the_time_it_read() {
        let mut worker = worker(COUNTING);
        worker.answer(Request::Settings(SettingsIntent::Open {
            epoch: 0,
            visit: 1,
        }));
        worker.answer(Request::Usage(UsageIntent::Open { epoch: 0, visit: 1 }));
        assert_eq!(READS.get(), 2);
        // A minute passing moves both pages, which read the clock once.
        worker.answer(Request::Tick);
        assert_eq!(READS.get(), 3);
    }

    #[test]
    fn a_broken_clock_fails_only_the_request_that_reads_it() {
        let mut worker = worker(BROKEN);
        assert_eq!(
            open_probe(&mut worker),
            [Out::Probe(ProbeShown::Failed {
                message: ClockError.to_string()
            })]
        );
        assert_eq!(
            worker.answer(Request::Echo(EchoIntent::Open)),
            [Out::Echo(EchoShown { count: 0 })]
        );
    }

    #[test]
    fn it_knows_whether_the_app_is_on_screen() {
        let mut worker = worker(COUNTING);
        assert!(worker.on_screen);
        worker.answer(Request::OnScreen(false));
        assert!(!worker.on_screen);
        worker.answer(Request::OnScreen(true));
        assert!(worker.on_screen);
    }

    /// A worker over a paired core, and what it asks of the engine.
    pub(crate) struct Synced {
        pub(crate) replica: Replica,
        pub(crate) requests: Receiver<CoreRequest>,
        pub(crate) owner: Receiver<OwnerRequest>,
        pub(crate) worker: Worker,
    }

    /// What the engine's one connection reports.
    pub(crate) fn linked(report: LinkReport) -> Request {
        // The core paired once, which began replica 1.
        let connection = ConnectionId {
            replica: 1,
            number: 1,
        };
        Request::Sync(SyncReport::Link { connection, report })
    }

    impl Synced {
        pub(crate) fn new() -> Synced {
            let replica = Replica::new();
            let seam = replica.core.seam();
            let credentials = PairedCredentials {
                device_id: DeviceId::new(),
                device_key_pem: "KEY".into(),
                device_cert_pem: "CERT".into(),
                ca_cert_pem: "CA".into(),
            };
            seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
                .unwrap();
            Synced {
                requests: seam.take_requests().unwrap(),
                owner: seam.take_owner_requests().unwrap(),
                worker: replica.worker(COUNTING),
                replica,
            }
        }

        /// The engine's one connection reports, with no page open: what the
        /// system notifications must do, alone.
        pub(crate) fn report(&mut self, report: LinkReport) -> Vec<AlertShown> {
            let outs = self.worker.answer(linked(report));
            outs.into_iter()
                .map(|out| match out {
                    Out::Alert(alert) => alert,
                    other => panic!("no page is open: {other:?}"),
                })
                .collect()
        }

        /// The engine's blob downloader asks: the one answer it gets.
        fn blob(&mut self, ask: BlobAsk) -> BlobAnswer {
            self.requests.try_iter().for_each(drop);
            let report = SyncReport::Blob {
                replica: 1,
                number: 7,
                ask,
            };
            assert_eq!(self.worker.answer(Request::Sync(report)), []);
            let mut asked: Vec<_> = self.requests.try_iter().collect();
            match (asked.pop(), &asked[..]) {
                (Some(CoreRequest::Blob { number: 7, answer }), []) => answer,
                other => panic!("expected one answer, got {other:?}"),
            }
        }

        fn orders(&self) -> Vec<LinkOrder> {
            self.requests
                .try_iter()
                .filter_map(|request| match request {
                    CoreRequest::Link { order, .. } => Some(order),
                    _ => None,
                })
                .collect()
        }
    }

    /// A request that writes nothing itself, as a minute passing: after a
    /// write beside the worker (a test's own, made as the engine's would be),
    /// the worker finds the replica changed on it.
    pub(crate) fn next_request() -> Request {
        Request::Tick
    }

    /// `outs` without what the system notifications must do: a page's test
    /// looks at the pages.
    pub(crate) fn without_alerts(outs: Vec<Out>) -> Vec<Out> {
        outs.into_iter()
            .filter(|out| !matches!(out, Out::Alert(_)))
            .collect()
    }

    pub(crate) fn hello() -> HelloResponse {
        HelloResponse {
            protocol_version: PROTOCOL_VERSION,
            server_id: ServerId::new(),
            device_id: DeviceId::new(),
            head: Seq::ZERO,
            log: LogRun {
                log: LogId(uuid::Uuid::from_u128(1)),
                run: RunId(uuid::Uuid::from_u128(2)),
                since: Some(RunsSince::Known { next_start: None }),
            },
            devices: Vec::new(),
            shell: false,
            screen: false,
            bypass: false,
            login_expires: None,
            agent_login_offered: false,
            agent_logged_out: false,
            transcribe: false,
        }
    }

    #[test]
    fn what_the_link_and_the_outbox_bring_is_written_by_the_worker() {
        let mut synced = Synced::new();
        let seam = synced.replica.core.seam();
        synced.report(LinkReport::Hello(hello()));
        assert_eq!(synced.orders(), [LinkOrder::Start { after: Seq::ZERO }]);

        let create = Action::CreateSession {
            session_id: SessionId::new(),
            workdir: "/srv/a".into(),
            conversation: None,
            worktree: None,
        };
        synced.replica.core.dispatch(create).unwrap();
        let outbox_changed = Request::Owner(OwnerRequest::OutboxChanged);
        assert_eq!(synced.worker.answer(outbox_changed), []);
        let claimed = seam.pending_outbox().unwrap().remove(0);
        assert_eq!((claimed.status, claimed.tries), (OutboxStatus::Sending, 1));
        let id = claimed.command.id;
        let send = LinkOrder::Send {
            command: Box::new(claimed.command),
            files: Vec::new(),
        };
        assert_eq!(synced.orders(), [send]);

        let outcome = SendOutcome::Answered(CommandResult::Accepted { seq: Seq(1) });
        synced.report(LinkReport::Sent { id, outcome });
        assert!(seam.pending_outbox().unwrap().is_empty());

        let session_id = SessionId::new();
        let created = Event {
            session_id,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session_id),
            kind: EventKind::SessionCreated {
                workdir: "/srv/b".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        };
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(1),
            events: vec![created],
        }));
        assert_eq!(synced.orders(), [LinkOrder::Stored { ask_devices: false }]);
        assert_eq!(seam.cursor().unwrap(), Seq(1));
    }

    #[test]
    fn a_page_answer_is_written_by_the_worker() {
        let mut synced = Synced::new();
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let mut core = synced.replica.core.clone();
        core.open_usage_limits();
        let asked = synced
            .requests
            .try_iter()
            .find_map(|request| match request {
                CoreRequest::UsageLimits { req } => Some(req),
                _ => None,
            });
        let waiting = core.usage_limits();
        let report = SyncReport::Answer {
            req: asked.unwrap(),
            answer: PageAnswer::UsageLimits(Err(TransportError::BadStatus(503))),
        };
        assert_eq!(synced.worker.answer(Request::Sync(report)), []);
        assert!(core.usage_limits() != waiting, "the page shows the answer");
    }

    fn answer(req: u64, answer: PageAnswer) -> Request {
        Request::Sync(SyncReport::Answer { req, answer })
    }

    #[test]
    fn a_pairing_is_stored_by_the_worker() {
        let replica = Replica::new();
        let seam = replica.core.seam();
        let requests = seam.take_requests().unwrap();
        let mut worker = replica.worker(COUNTING);

        let refused = SyncReport::Pairing(Err(PairError::CodeRejected));
        assert_eq!(worker.answer(Request::Sync(refused)), []);
        assert!(seam.pairing().is_none());
        assert_eq!(requests.try_iter().count(), 0);

        let paired = SyncReport::Pairing(Ok(Paired {
            address: "srv:7443".parse().unwrap(),
            credentials: PairedCredentials {
                device_id: DeviceId::new(),
                device_key_pem: "KEY".into(),
                device_cert_pem: "CERT".into(),
                ca_cert_pem: "CA".into(),
            },
        }));
        assert_eq!(worker.answer(Request::Sync(paired)), []);
        let asked: Vec<_> = requests.try_iter().collect();
        let [CoreRequest::Connect(server)] = &asked[..] else {
            panic!("expected one Connect, got {asked:?}");
        };
        assert_eq!(Some(&server.pairing), seam.pairing().as_ref());
    }

    #[test]
    fn a_reclaim_runs_on_the_worker_then_the_storage_is_read() {
        let mut synced = Synced::new();
        synced.owner.try_iter().for_each(drop);
        let reclaim = OwnerRequest::ReclaimDeviceStorage { req: 7 };
        assert_eq!(synced.worker.answer(Request::Owner(reclaim)), []);
        let asked: Vec<_> = synced.owner.try_iter().collect();
        assert_eq!(asked, [OwnerRequest::DeviceStorage { req: 7 }]);
    }

    /// A push and a transcription, each asked for by the open session's page
    /// and answered through the worker.
    #[test]
    fn what_a_transfer_ends_as_is_written_by_the_worker() {
        let mut synced = Synced::new();
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let session_id = SessionId::new();
        let created = Event {
            session_id,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session_id),
            kind: EventKind::SessionCreated {
                workdir: "/srv/b".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        };
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(1),
            events: vec![created],
        }));
        let mut core = synced.replica.core.clone();
        core.dispatch(Action::OpenSession(session_id)).unwrap();
        synced.requests.try_iter().for_each(drop);

        core.dispatch(Action::Transcribe {
            session_id,
            recording: "words.ogg".into(),
        })
        .unwrap();
        core.dispatch(Action::PushWorkdirFile {
            session_id,
            source: "notes.md".into(),
            path: "notes.md".into(),
            replace: None,
        })
        .unwrap();
        let (mut transcribe, mut push) = (None, None);
        for request in synced.requests.try_iter() {
            match request {
                CoreRequest::Transcribe { req, .. } => transcribe = Some(req),
                CoreRequest::PushWorkdirFile { req, .. } => push = Some(req),
                _ => {}
            }
        }

        let words = TranscribeResult::Text {
            text: "the words".into(),
        };
        let transcribed = PageAnswer::Transcribed(Ok(words));
        synced
            .worker
            .answer(answer(transcribe.unwrap(), transcribed));
        let composer = core.session_composer(session_id).unwrap();
        assert_eq!(
            composer.transcription,
            Some(TranscriptionState::Ready("the words".into()))
        );

        // A push shows on the workdir page.
        let push_state = || {
            let view = core.workdir(session_id, &WorkdirPane::Changes, "");
            view.unwrap().pushes[0].state.clone()
        };
        let pushed = PageAnswer::Pushed {
            session: session_id,
            path: "notes.md".into(),
            result: Ok(PushOutcome::Cancelled),
        };
        let req = push.unwrap();
        synced.worker.answer(answer(req + 1, pushed.clone()));
        assert_eq!(push_state(), PushState::Pushing, "an answer to another");
        synced.worker.answer(answer(req, pushed));
        assert_eq!(push_state(), PushState::Done(PushOutcome::Cancelled));
    }

    #[test]
    fn what_a_blob_download_brings_is_written_by_the_worker() {
        let mut synced = Synced::new();
        let seam = synced.replica.core.seam();
        let session_id = SessionId::new();
        let id = BlobId::new();
        let event = |kind| Event {
            session_id,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session_id),
            kind,
        };
        let created = event(EventKind::SessionCreated {
            workdir: "/srv/b".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        });
        let output = event(EventKind::ToolResult(ToolResult {
            call: None,
            is_error: false,
            status: None,
            preview: "log".into(),
            lines: 1,
            output: Some(Full::Blob(BlobRef {
                id,
                size: 3,
                sha256: ContentHash::of(b"abc"),
            })),
        }));
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(1),
            events: vec![created, output],
        }));

        let opened = match synced.blob(BlobAsk::Open(id)) {
            BlobAnswer::Opened(Ok(Some(opened))) => opened,
            other => panic!("expected the blob, got {other:?}"),
        };
        assert_eq!(Some(opened.record), seam.blob(id).unwrap());
        let lease = opened.lease;
        let write = |status: &BlobStatus| BlobAsk::Write {
            id,
            lease,
            status: status.clone(),
        };
        let status = || seam.blob(id).unwrap().unwrap().status;
        let path = std::path::PathBuf::from("/blobs/it.part");

        let downloading = BlobStatus::Downloading {
            got: 2,
            path: path.clone(),
        };
        let written = synced.blob(write(&downloading));
        assert_eq!(written, BlobAnswer::Written(Ok(())));
        assert_eq!(status(), downloading);

        let stopped = SyncReport::BlobQueue(BlobQueueChange::Stopped(id));
        assert_eq!(synced.worker.answer(Request::Sync(stopped)), []);
        assert_eq!(status(), BlobStatus::Stopped { got: 2, path });
        assert_eq!(synced.requests.try_iter().count(), 0, "not answered");

        let available = BlobStatus::Available {
            path: "/blobs/it".into(),
        };
        let written = synced.blob(write(&available));
        assert_eq!(written, BlobAnswer::Written(Ok(())));
        assert_eq!(status(), available);
    }

    thread_local! {
        static AHEAD: Cell<i64> = const { Cell::new(0) };
    }

    /// The system's clock, `AHEAD` seconds ahead: the session list says how
    /// long ago each session was active by it, so a list that looks again
    /// after the clock moved shows something new.
    const MOVABLE: WallClock = WallClock(|| {
        let now = WallClock::WALL.read().run(Ok::<_, ClockError>);
        now.map(|now| now + AHEAD.get()).map_err(|_| ClockError)
    });

    /// An online worker whose one session's tool result is a blob being
    /// downloaded, its first count written, and the download's lease.
    struct Downloading {
        synced: Synced,
        session: SessionId,
        id: BlobId,
        lease: skywave_replica::BlobLease,
    }

    impl Downloading {
        fn new() -> Downloading {
            AHEAD.set(0);
            let mut synced = Synced::new();
            synced.worker = synced.replica.worker(MOVABLE);
            synced.report(LinkReport::Hello(hello()));
            synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
            let session = SessionId::new();
            let id = BlobId::new();
            let call = skywave_replica::CallId::new();
            let event = |kind| Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(session),
                kind,
            };
            let message = || EventKind::AgentMessage {
                parent: None,
                text: "I run the tests.".into(),
                full: None,
            };
            synced.report(LinkReport::Batch(EventBatch {
                from: Seq(1),
                events: vec![
                    event(EventKind::SessionCreated {
                        workdir: "/srv/b".into(),
                        context_name: "start".into(),
                        from: None,
                        worktree: None,
                    }),
                    event(message()),
                    event(EventKind::ToolCall(skywave_proto::ToolCall {
                        call: Some(call),
                        parent: None,
                        name: "Bash".into(),
                        display: skywave_proto::ToolDisplay {
                            kind: skywave_proto::ToolKind::Shell,
                            title: "cargo test".into(),
                            detail: None,
                            body: None,
                        },
                        input: None,
                    })),
                    event(EventKind::ToolResult(ToolResult {
                        call: Some(call),
                        is_error: false,
                        status: Some("exit 0".into()),
                        preview: "test result: ok".into(),
                        lines: 1,
                        output: Some(Full::Blob(BlobRef {
                            id,
                            size: 10_000,
                            sha256: ContentHash::of(b"log"),
                        })),
                    })),
                    event(message()),
                ],
            }));
            let lease = match synced.blob(BlobAsk::Open(id)) {
                BlobAnswer::Opened(Ok(Some(opened))) => opened.lease,
                other => panic!("expected the blob, got {other:?}"),
            };
            let mut downloading = Downloading {
                synced,
                session,
                id,
                lease,
            };
            downloading.write(BlobStatus::Downloading {
                got: 1_000,
                path: "/blobs/it.part".into(),
            });
            downloading
        }

        /// Opens the session page with the result's row expanded, so its
        /// label shows the download's count.
        fn open_session(&mut self) {
            let session_id = self.session.0.to_string();
            let worker = &mut self.synced.worker;
            worker.answer(Request::Session(SessionIntent::Open {
                epoch: 0,
                visit: 1,
                session_id: session_id.clone(),
                subagent: None,
                hit: None,
            }));
            // The call is event 3: it keys its turn's steps and its row.
            worker.answer(Request::Session(SessionIntent::UnfoldSteps {
                session_id: session_id.clone(),
                key: "g:3".into(),
                unfold: true,
            }));
            let outs = worker.answer(Request::Session(SessionIntent::ExpandItem {
                session_id,
                key: "s:3".into(),
            }));
            assert!(shows_session(&outs), "the row expands: {outs:?}");
        }

        fn open_list(&mut self) {
            let open = SessionsIntent::Open { epoch: 0, visit: 1 };
            self.synced.worker.answer(Request::Sessions(open));
        }

        /// The download writes `status`, through the worker: what it sends.
        fn write(&mut self, status: BlobStatus) -> Vec<Out> {
            self.synced.requests.try_iter().for_each(drop);
            let report = SyncReport::Blob {
                replica: 1,
                number: 7,
                ask: BlobAsk::Write {
                    id: self.id,
                    lease: self.lease,
                    status,
                },
            };
            let outs = self.synced.worker.answer(Request::Sync(report));
            let written = self.synced.requests.try_iter().any(|request| {
                matches!(
                    request,
                    CoreRequest::Blob {
                        number: 7,
                        answer: BlobAnswer::Written(Ok(())),
                    }
                )
            });
            assert!(written, "the write is answered");
            without_alerts(outs)
        }

        /// The download's next count, `got` bytes.
        fn progress(&mut self, got: u64) -> Vec<Out> {
            self.write(BlobStatus::Downloading {
                got,
                path: "/blobs/it.part".into(),
            })
        }
    }

    fn shows_session(outs: &[Out]) -> bool {
        outs.iter()
            .any(|out| matches!(out, Out::Session(_) | Out::Timeline(_)))
    }

    fn shows_list(outs: &[Out]) -> bool {
        outs.iter().any(|out| matches!(out, Out::Sessions(_)))
    }

    /// The rows' text Dart is sent, the download's label among it.
    fn timeline_text(outs: &[Out]) -> String {
        outs.iter()
            .filter(|out| matches!(out, Out::Timeline(_)))
            .map(|out| format!("{out:?}"))
            .collect()
    }

    /// The pages that don't show a download's count don't look again when
    /// only counts moved, though the session list would show something new.
    #[test]
    fn a_count_alone_moves_no_page_that_does_not_show_it() {
        let mut downloading = Downloading::new();
        downloading.open_list();
        let worker = &mut downloading.synced.worker;
        for open in [
            Request::Approvals(ApprovalsIntent::Open { epoch: 0, visit: 1 }),
            Request::Link(LinkIntent::Open { epoch: 0, visit: 1 }),
            Request::Settings(SettingsIntent::Open { epoch: 0, visit: 1 }),
            Request::Storage(StorageIntent::Open { epoch: 0, visit: 1 }),
            Request::Usage(UsageIntent::Open { epoch: 0, visit: 1 }),
        ] {
            worker.answer(open);
        }
        AHEAD.set(3 * 3_600);

        for got in [2_000, 3_000] {
            assert_eq!(downloading.progress(got), []);
        }
        let wake = downloading.synced.worker.next_wake(Instant::now());
        assert_eq!(
            downloading
                .synced
                .worker
                .answer(Request::Wake(wake.unwrap())),
            []
        );

        // A minute passing has the list look again: it shows the new age.
        let outs = downloading.synced.worker.answer(Request::Tick);
        assert!(shows_list(&outs), "{outs:?}");
    }

    /// The session page shows the count at most once a second: one that
    /// comes sooner waits for the wake the worker asks for.
    #[test]
    fn a_count_shows_on_the_session_page_at_most_once_a_second() {
        let mut downloading = Downloading::new();
        downloading.open_session();
        let early = downloading.progress(2_000);
        assert!(
            !shows_session(&early),
            "within a second of the start: {early:?}"
        );

        let worker = &mut downloading.synced.worker;
        let wake = worker.next_wake(Instant::now()).expect("the count waits");
        let outs = worker.answer(Request::Wake(wake));
        assert!(timeline_text(&outs).contains("(20%)"), "{outs:?}");
        assert_eq!(worker.next_wake(wake), None, "nothing waits");

        // The floor counts from the wake.
        let soon = downloading.progress(3_000);
        assert!(!shows_session(&soon), "{soon:?}");
        let worker = &mut downloading.synced.worker;
        let next = worker.next_wake(wake).expect("the count waits");
        assert_eq!(next, wake + progress::SHOWN_EVERY);
        let outs = worker.answer(Request::Wake(next));
        assert!(timeline_text(&outs).contains("(30%)"), "{outs:?}");
    }

    /// The next event of the log, after the five of [`Downloading::new`] and
    /// `more`: what the worker sends for it.
    fn next_event(
        downloading: &mut Downloading,
        more: u64,
        session_id: SessionId,
        kind: EventKind,
    ) -> Vec<Out> {
        let event = Event {
            session_id,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session_id),
            kind,
        };
        let batch = EventBatch {
            from: Seq(6 + more),
            events: vec![event],
        };
        without_alerts(
            downloading
                .synced
                .worker
                .answer(linked(LinkReport::Batch(batch))),
        )
    }

    /// Another session's event leaves the session page alone (D73): a count
    /// that waits, which any look would show, goes on waiting for its wake.
    /// The page's own session's event, and one every session shows, move it.
    #[test]
    fn another_sessions_event_leaves_the_session_page_alone() {
        let mut downloading = Downloading::new();
        let other = SessionId::new();
        let created = EventKind::SessionCreated {
            workdir: "/srv/c".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        next_event(&mut downloading, 0, other, created);
        downloading.open_session();
        downloading.progress(2_000);
        let due = downloading.synced.worker.next_wake(Instant::now());
        assert!(due.is_some(), "the count waits");
        let message = || EventKind::AgentMessage {
            parent: None,
            text: "I read the module.".into(),
            full: None,
        };

        let outs = next_event(&mut downloading, 1, other, message());
        assert!(!shows_session(&outs), "{outs:?}");
        let worker = &mut downloading.synced.worker;
        assert_eq!(worker.next_wake(Instant::now()), due, "it waits still");
        let outs = worker.answer(Request::Wake(due.unwrap()));
        assert!(timeline_text(&outs).contains("(20%)"), "{outs:?}");

        downloading.progress(3_000);
        let session = downloading.session;
        let outs = next_event(&mut downloading, 2, session, message());
        assert!(timeline_text(&outs).contains("(30%)"), "{outs:?}");
        assert!(
            timeline_text(&outs).contains("I read the module."),
            "{outs:?}"
        );

        let models = vec![skywave_proto::ModelChoice {
            id: "large".into(),
            label: "Large".into(),
            detail: None,
            resolved: None,
            efforts: Vec::new(),
        }];
        let offered = EventKind::ModelsOffered { models };
        let outs = next_event(&mut downloading, 3, other, offered);
        assert!(shows_session(&outs), "{outs:?}");
    }

    /// A download that pauses, fails or ends changes more than its count:
    /// every page looks at once, inside the second too.
    #[test]
    fn a_download_that_changes_kind_moves_every_page_at_once() {
        type Change = fn(&mut Downloading) -> Vec<Out>;
        let changes: [(&str, Change); 4] = [
            ("disk full", |d| {
                let full = SyncReport::BlobQueue(BlobQueueChange::DiskFull(true));
                without_alerts(d.synced.worker.answer(Request::Sync(full)))
            }),
            ("stopped", |d| {
                let stopped = SyncReport::BlobQueue(BlobQueueChange::Stopped(d.id));
                without_alerts(d.synced.worker.answer(Request::Sync(stopped)))
            }),
            ("failed", |d| {
                d.write(BlobStatus::Failed {
                    reason: "gone".into(),
                })
            }),
            ("done", |d| {
                d.write(BlobStatus::Available {
                    path: "/blobs/it".into(),
                })
            }),
        ];
        for (name, change) in changes {
            let mut downloading = Downloading::new();
            downloading.open_list();
            downloading.open_session();
            // Inside the second after a count showed.
            downloading.progress(2_000);
            let worker = &mut downloading.synced.worker;
            let wake = worker.next_wake(Instant::now()).unwrap();
            worker.answer(Request::Wake(wake));
            // The list shows a new age only if it looks again.
            AHEAD.set(3 * 3_600);

            let outs = change(&mut downloading);
            assert!(shows_session(&outs), "{name}: {outs:?}");
            assert!(shows_list(&outs), "{name}: {outs:?}");
        }
    }

    #[test]
    fn the_wall_clock_reads_a_time_after_this_was_written() {
        assert!(WallClock::WALL.read().run(Ok::<_, ClockError>).unwrap() > 1_760_000_000);
    }
}

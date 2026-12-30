//! What the storage page's long jobs cost the worker, a step at a time
//! (perf-14). Probes, not checks: they print and assert nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib storage_steps_cost:: -- --ignored --nocapture --test-threads=1
//! ```
//!
//! Each test builds the replica again, which takes a while on a phone: name
//! the ones needed, and run them one at a time (`--test-threads=1`).
//!
//! The replica is that of [`boot_cost`](super::boot_cost), but its longest
//! session is as long as the longest real one ([`LONGEST`]) and every session
//! is idle and archived, so that it may be removed. Each round gets a fresh
//! copy. The real [`Worker::answer`] takes every step, timed until its signals
//! are serialized as rinf does:
//!
//! - [`scans`]: this device's report being read ([`Store::device_scan_step`]):
//!   the totals, 500 events a step, then the report shown.
//! - [`hides`]: removing sessions from this device, which is one request
//!   however many are ticked ([`Store::hide_sessions`]).
//! - [`purges`]: what they left being deleted ([`Store::purge_step`]). The last
//!   step also has the open page read this device again.
//! - [`opens`]: a start of the app, whose first request is a purge step that
//!   finds nothing to delete, with and without sessions removed before.
//! - [`reclaims`]: giving the pages they leave back to the disk
//!   ([`Store::reclaim_step`]). The last step also folds the log in.
//!
//! [`Store::device_scan_step`]: skywave_replica::Store::device_scan_step
//! [`Store::hide_sessions`]: skywave_replica::Store::hide_sessions
//! [`Store::purge_step`]: skywave_replica::Store::purge_step
//! [`Store::reclaim_step`]: skywave_replica::Store::reclaim_step

use std::fs;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use skywave_pages::preferences::Preferences;
use skywave_proto::{Event, EventBatch, EventKind, SessionState};
use skywave_replica::{Core, DB_FILE, DeviceId, LinkReport, OwnerRequest, Seq, SessionId};
use skywave_sync::engine_requests;

use super::blob_progress_cost::{event, figures, serialized};
use super::boot_cost::{Cache, Killed, copy, settle};
use super::catch_up_cost::{Agent, caught_up};
use super::session_list_cost::fill;
use super::tests::{Synced, linked};
use super::{Request, WallClock, Worker};
use crate::signals::StorageIntent;

/// Answered commands in the outbox: a month's at most on the maintainer's
/// replicas.
const OUTBOX: usize = 5_000;
/// Events of the longest real session, and those the catch-up probe gives it.
const LONGEST: usize = 17_400;
const LONGEST_BUILT: usize = 7_700;
/// Events a pull brings.
const PULL: usize = 500;
/// Fresh copies timed per case.
const ROUNDS: usize = 3;
/// The same for a case of one short step.
const SHORT_ROUNDS: usize = 15;
/// The bound a step on the worker holds to.
const BOUND: Duration = Duration::from_millis(250);

const CACHES: [Cache; 2] = [Cache::Cold, Cache::Warm];

/// The sessions removed at once.
#[derive(Debug, Clone, Copy)]
enum Removed {
    /// The longest one alone.
    Longest,
    /// This many of the others, some 390 events each.
    Others(usize),
}

const REMOVED: [Removed; 4] = [
    Removed::Longest,
    Removed::Others(1),
    Removed::Others(10),
    Removed::Others(150),
];

impl Removed {
    fn of(self, ids: &[SessionId]) -> &[SessionId] {
        match self {
            Removed::Longest => &ids[..1],
            Removed::Others(count) => &ids[1..=count],
        }
    }
}

/// The replica as a killed app left it, and its sessions, the longest first.
fn replica() -> (Killed, Vec<SessionId>) {
    let (mut synced, _, ids) = caught_up();
    lengthen(&mut synced, ids[0]);
    let seam = synced.replica.core.seam();
    fill(&mut synced, &seam, &ids, OUTBOX);
    archive(&mut synced, &ids);
    (Killed::of(synced.replica.dir(), &ids), ids)
}

/// Reads this device's report, whole.
#[test]
#[ignore = "timing, not a check: run by hand"]
fn scans() {
    let (killed, _) = replica();
    for cache in CACHES {
        let mut totals = Vec::new();
        let mut events = Vec::new();
        let mut shown = Vec::new();
        for _ in 0..ROUNDS {
            let mut app = App::over(&killed, cache);
            app.answer(Request::Storage(StorageIntent::Open { epoch: 0, visit: 1 }));
            let mut steps = app.steps();
            totals.push(steps.remove(0));
            shown.extend(steps.pop());
            events.extend(steps);
        }
        println!(
            "report, {cache:?}:\n  totals     {}\n  500 events {}\n  shown      {}",
            Figures(totals),
            Figures(events),
            Figures(shown),
        );
    }
}

/// Removes sessions. The report read before it leaves the database warm; cold
/// is as if other apps took the memory since.
#[test]
#[ignore = "timing, not a check: run by hand"]
fn hides() {
    let (killed, ids) = replica();
    for removed in REMOVED {
        for cache in CACHES {
            let mut hiding = Vec::new();
            for _ in 0..SHORT_ROUNDS {
                let mut app = App::with_report(&killed);
                settle(app.dir.path(), cache);
                hiding.push(app.remove(removed.of(&ids)));
            }
            println!("{removed:?} hidden, {cache:?}: {}", Figures(hiding));
        }
    }
}

/// Deletes what removed sessions left. Cold is as after a restart: the first
/// step finds nothing in the page cache, and the later ones what those before
/// them read.
#[test]
#[ignore = "timing, not a check: run by hand"]
fn purges() {
    let (killed, ids) = replica();
    for removed in REMOVED {
        for cache in CACHES {
            let mut first = Vec::new();
            let mut steps = Vec::new();
            let mut last = Vec::new();
            for round in 0..ROUNDS {
                let mut app = App::with_report(&killed);
                app.remove(removed.of(&ids));
                settle(app.dir.path(), cache);
                let mut purge = app.purge_steps();
                if round == 0 {
                    println!(
                        "{removed:?} purged, {cache:?}: {} steps\n  ms each: {}",
                        purge.len(),
                        each_ms(&purge),
                    );
                }
                last.extend(purge.pop());
                if !purge.is_empty() {
                    first.push(purge.remove(0));
                }
                steps.extend(purge);
            }
            println!(
                "  first      {}\n  later      {}\n  last       {}",
                Figures(first),
                Figures(steps),
                Figures(last),
            );
        }
    }
}

/// Starts the app, whose first request is a purge step. It was closed before,
/// so its log is folded in: replaying one would leave what the purge last
/// wrote, which is where this step looks, in the page cache.
#[test]
#[ignore = "timing, not a check: run by hand"]
fn opens() {
    let (killed, ids) = replica();
    for removed in [0, 150] {
        let mut app = App::with_report(&killed);
        if removed > 0 {
            app.remove(&ids[1..=removed]);
            app.purge_steps();
        }
        let closed = app.close();
        for cache in CACHES {
            let mut opening = Vec::new();
            let mut purging = Vec::new();
            for _ in 0..SHORT_ROUNDS {
                let dir = copy(closed.path(), cache);
                let (requests, _waiting) = engine_requests();
                let started = Instant::now();
                let (core, _start) = Core::open(dir.path(), requests, |_| {}).unwrap();
                opening.push(started.elapsed());
                let mut worker = worker(core, dir.path());
                purging.push(answer(
                    &mut worker,
                    Request::Owner(OwnerRequest::PurgeDeleted),
                ));
            }
            println!(
                "{removed} removed before, {cache:?}:\n  Core::open {}\n  its purge  {}",
                Figures(opening),
                Figures(purging),
            );
        }
    }
}

/// Gives the pages of removed sessions back. `Cache` is where the reclaim
/// finds the database: the report read before it leaves it warm, unless other
/// apps took the memory since.
#[test]
#[ignore = "timing, not a check: run by hand"]
fn reclaims() {
    let (killed, ids) = replica();
    for removed in REMOVED {
        for cache in CACHES {
            let mut steps = Vec::new();
            let mut last = Vec::new();
            for round in 0..ROUNDS {
                let mut app = App::with_report(&killed);
                app.remove(removed.of(&ids));
                // The report the purge ends with offers the pages.
                app.purge_steps();
                let before = app.database_mb();
                settle(app.dir.path(), cache);
                app.answer(Request::Storage(StorageIntent::ReclaimDevice));
                let mut reclaim = app.reclaim_steps();
                if round == 0 {
                    println!(
                        "{removed:?} removed, {cache:?}: {} reclaim steps, database {before} to {} MB\n  ms each: {}",
                        reclaim.len(),
                        app.database_mb(),
                        each_ms(&reclaim),
                    );
                }
                last.extend(reclaim.pop());
                steps.extend(reclaim);
            }
            println!(
                "  reclaiming {}\n  last step  {}",
                Figures(steps),
                Figures(last),
            );
        }
    }
}

/// The app over its own copy of a replica, with no engine: this plays the
/// thread that hands the worker what its core asks of it.
struct App {
    worker: Worker,
    owner: Receiver<OwnerRequest>,
    dir: tempfile::TempDir,
}

impl App {
    fn over(killed: &Killed, cache: Cache) -> App {
        let dir = killed.copy(cache);
        let core = Core::open_detached(dir.path()).unwrap();
        let owner = core.seam().take_owner_requests().unwrap();
        App {
            worker: worker(core, dir.path()),
            owner,
            dir,
        }
    }

    /// With the storage page open and this device's report on it.
    fn with_report(killed: &Killed) -> App {
        let mut app = App::over(killed, Cache::Warm);
        app.answer(Request::Storage(StorageIntent::Open { epoch: 0, visit: 1 }));
        app.steps();
        app
    }

    /// Closes the app: SQLite folds its log into the database.
    fn close(self) -> tempfile::TempDir {
        let App { worker, owner, dir } = self;
        drop((worker, owner));
        assert!(!dir.path().join(format!("{DB_FILE}-wal")).exists());
        dir
    }

    fn answer(&mut self, request: Request) -> Duration {
        answer(&mut self.worker, request)
    }

    /// Removes `sessions` from this device: how long the request took.
    fn remove(&mut self, sessions: &[SessionId]) -> Duration {
        let session_ids = sessions.iter().map(|id| id.0.to_string()).collect();
        self.answer(Request::Storage(StorageIntent::Remove { session_ids }))
    }

    /// Takes the steps of the purge, then those of the report it ends with,
    /// which are not counted.
    fn purge_steps(&mut self) -> Vec<Duration> {
        let took = self.take(|request| matches!(request, OwnerRequest::PurgeDeleted));
        assert!(!took.is_empty(), "the sessions were removed");
        took
    }

    /// Takes the steps of this device's report until none is asked for.
    fn steps(&mut self) -> Vec<Duration> {
        self.take(|request| matches!(request, OwnerRequest::DeviceStorage { .. }))
    }

    /// Takes the steps of the reclaim, then those of the report it ends with,
    /// which are not counted.
    fn reclaim_steps(&mut self) -> Vec<Duration> {
        let took =
            self.take(|request| matches!(request, OwnerRequest::ReclaimDeviceStorage { .. }));
        assert!(!took.is_empty(), "the reclaim was offered");
        took
    }

    /// Answers what the core asks of its owner until it asks nothing; the
    /// time of those `counted` picks.
    fn take(&mut self, counted: impl Fn(&OwnerRequest) -> bool) -> Vec<Duration> {
        let mut took = Vec::new();
        while let Ok(request) = self.owner.try_recv() {
            let count = counted(&request);
            let step = self.answer(Request::Owner(request));
            if count {
                took.push(step);
            }
        }
        took
    }

    fn database_mb(&self) -> u64 {
        fs::metadata(self.dir.path().join(DB_FILE)).unwrap().len() / 1_000_000
    }
}

fn worker(core: Core, dir: &Path) -> Worker {
    let preferences = Preferences::open(core.db(), dir, false);
    Worker::new(core, preferences, WallClock::WALL)
}

/// Answers `request`: how long until its signals are serialized.
fn answer(worker: &mut Worker, request: Request) -> Duration {
    let started = Instant::now();
    let outs = worker.answer(request);
    for out in &outs {
        std::hint::black_box(serialized(out));
    }
    started.elapsed()
}

fn each_ms(steps: &[Duration]) -> String {
    let each = steps.iter().map(|took| took.as_millis().to_string());
    each.collect::<Vec<_>>().join(" ")
}

/// Times, with how many are over [`BOUND`].
struct Figures(Vec<Duration>);

impl std::fmt::Display for Figures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Figures(times) = self;
        if times.is_empty() {
            return write!(f, "none");
        }
        let over = times.iter().filter(|&&took| took > BOUND).count();
        let figures = figures(&mut times.clone());
        write!(f, "{figures}; {over} of {} over {BOUND:?}", times.len())
    }
}

/// Makes `session` as long as the longest real one.
fn lengthen(synced: &mut Synced, session: SessionId) {
    let mut agent = Agent::on(session);
    // It was created already.
    agent.event();
    let events: Vec<Event> = (LONGEST_BUILT..LONGEST).map(|_| agent.event()).collect();
    for pull in events.chunks(PULL) {
        append(synced, pull.to_vec());
    }
}

/// Every session is idle and archived.
fn archive(synced: &mut Synced, ids: &[SessionId]) {
    let kinds = [
        EventKind::SessionStateChanged(SessionState::Idle),
        EventKind::SessionArchived {
            archived: true,
            by: DeviceId::new(),
        },
    ];
    for kind in kinds {
        append(
            synced,
            ids.iter().map(|&id| event(id, kind.clone())).collect(),
        );
    }
}

/// The log's next batch.
fn append(synced: &mut Synced, events: Vec<Event>) {
    let cursor = synced.replica.core.seam().cursor().unwrap();
    let batch = EventBatch {
        from: Seq(cursor.0 + 1),
        events,
    };
    synced.worker.answer(linked(LinkReport::Batch(batch)));
    // No engine takes what the core asks.
    synced.requests.try_iter().for_each(drop);
    synced.owner.try_iter().for_each(drop);
}

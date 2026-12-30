//! What the storage page's long jobs cost the worker, a step at a time
//! (perf-14). Probes, not checks: they print and assert nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib storage_steps_cost:: -- --ignored --nocapture
//! ```
//!
//! One test, so that the replica is built once.
//!
//! The replica is that of [`boot_cost`](super::boot_cost), but its longest
//! session is as long as the longest real one ([`LONGEST`]) and every session
//! is idle and archived, so that it may be removed. Each round gets a fresh
//! copy. The real [`Worker::answer`] takes every step, timed until its signals
//! are serialized as rinf does:
//!
//! - [`scans`]: this device's report being read ([`Store::device_scan_step`]):
//!   the totals, 500 events a step, then the report shown.
//! - [`removals`]: removing sessions from this device, which is one request
//!   however many are ticked, then giving the pages they leave back to the
//!   disk ([`Store::reclaim_step`]). The last step also folds the log in.
//!
//! [`Store::device_scan_step`]: skywave_replica::Store::device_scan_step
//! [`Store::reclaim_step`]: skywave_replica::Store::reclaim_step

use std::fs;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use skywave_pages::preferences::Preferences;
use skywave_proto::{Event, EventBatch, EventKind, SessionState};
use skywave_replica::{Core, DB_FILE, DeviceId, LinkReport, OwnerRequest, Seq, SessionId};

use super::blob_progress_cost::{event, figures, serialized};
use super::boot_cost::{Cache, Killed, settle};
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

#[test]
#[ignore = "timing, not a check: run by hand"]
fn storage_steps_cost() {
    let (mut synced, _, ids) = caught_up();
    lengthen(&mut synced, ids[0]);
    let seam = synced.replica.core.seam();
    fill(&mut synced, &seam, &ids, OUTBOX);
    archive(&mut synced, &ids);
    let killed = Killed::of(synced.replica.dir(), &ids);
    scans(&killed);
    removals(&killed, &ids);
}

/// Reads this device's report, whole.
fn scans(killed: &Killed) {
    for cache in CACHES {
        let mut totals = Vec::new();
        let mut events = Vec::new();
        let mut shown = Vec::new();
        for _ in 0..ROUNDS {
            let mut app = App::over(killed, cache);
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

/// Removes sessions, then gives their pages back. `Cache` is where the
/// reclaim finds the database: the report read before it leaves it warm,
/// unless other apps took the memory since.
fn removals(killed: &Killed, ids: &[SessionId]) {
    for removed in REMOVED {
        let sessions = match removed {
            Removed::Longest => &ids[..1],
            Removed::Others(count) => &ids[1..=count],
        };
        for cache in CACHES {
            let mut removing = Vec::new();
            let mut steps = Vec::new();
            let mut last = Vec::new();
            for round in 0..ROUNDS {
                let mut app = App::over(killed, Cache::Warm);
                app.answer(Request::Storage(StorageIntent::Open { epoch: 0, visit: 1 }));
                app.steps();
                let session_ids = sessions.iter().map(|id| id.0.to_string()).collect();
                let remove = StorageIntent::Remove { session_ids };
                removing.push(app.answer(Request::Storage(remove)));
                // The report as it is now offers the pages.
                app.answer(Request::Storage(StorageIntent::Refresh));
                app.steps();
                let before = app.database_mb();
                settle(app.dir.path(), cache);
                app.answer(Request::Storage(StorageIntent::ReclaimDevice));
                let mut reclaim = app.reclaim_steps();
                if round == 0 {
                    println!(
                        "{removed:?} removed, {cache:?}: {} reclaim steps, database {before} to {} MB",
                        reclaim.len(),
                        app.database_mb(),
                    );
                    let each = reclaim.iter().map(|took| took.as_millis().to_string());
                    println!("  ms each: {}", each.collect::<Vec<_>>().join(" "));
                }
                last.extend(reclaim.pop());
                steps.extend(reclaim);
            }
            println!(
                "  removing   {}\n  reclaiming {}\n  last step  {}",
                Figures(removing),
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
        let preferences = Preferences::open(core.db(), dir.path(), false);
        App {
            worker: Worker::new(core, preferences, WallClock::WALL),
            owner,
            dir,
        }
    }

    /// Answers `request`: how long until its signals are serialized.
    fn answer(&mut self, request: Request) -> Duration {
        let started = Instant::now();
        let outs = self.worker.answer(request);
        for out in &outs {
            std::hint::black_box(serialized(out));
        }
        started.elapsed()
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

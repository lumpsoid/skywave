//! What a commit costs the worker (perf-15). A probe, not a check: it prints
//! and asserts nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib commit_cost:: -- --ignored --nocapture
//! ```
//!
//! Every action that changes the replica commits before
//! [`Core::dispatch`] returns, with `synchronous = FULL`: the worker waits for
//! the disk. This times the small ones a user makes most ([`Write`]) over the
//! replica of [`boot_cost`](super::boot_cost), in turn:
//!
//! - with `FULL`, and with `NORMAL`, which syncs only when it folds the log
//!   in: the difference is the wait for the disk;
//! - one after another, and [`PAUSE`] apart, as a user's come: a flash chip
//!   that idled may answer later;
//! - with the disk idle, and beside a download that writes and syncs as the
//!   sync engine's does.

use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use skywave_proto::RunWhen;
use skywave_replica::{Action, ComposerMode, Core, Seq, SessionId};

use super::boot_cost::{Cache, Killed};
use super::catch_up_cost::caught_up;

/// Writes of each kind timed, one after another and [`PAUSE`] apart.
const CLOSE: usize = 300;
const APART: usize = 60;
const PAUSE: Duration = Duration::from_millis(250);

/// The download: this many bytes a second in chunks, synced this often.
const RATE: usize = 10_000_000;
const CHUNK: usize = 64 * 1024;
const SYNC_EVERY: Duration = Duration::from_millis(250);

/// The bound a step on the worker holds to.
const BOUND: Duration = Duration::from_millis(250);

/// A write the user causes.
#[derive(Debug, Clone, Copy)]
enum Write {
    /// The composer's text, when typing pauses.
    Draft,
    /// How far the open session was read.
    ReadMark,
    /// A message queued: the outbox's row, and the draft it empties.
    Message,
    /// A preference: one row, and no work beside it.
    Setting,
}

const WRITES: [Write; 4] = [
    Write::Draft,
    Write::ReadMark,
    Write::Message,
    Write::Setting,
];

#[test]
#[ignore = "timing, not a check: run by hand"]
fn commit_cost() {
    let (synced, _, ids) = caught_up();
    let killed = Killed::of(synced.replica.dir(), &ids);
    for sync in ["FULL", "NORMAL"] {
        for downloading in [false, true] {
            for (count, pause) in [(CLOSE, Duration::ZERO), (APART, PAUSE)] {
                let dir = killed.copy(Cache::Warm);
                let beside = if downloading {
                    ", a download beside"
                } else {
                    ""
                };
                println!("{sync}, {pause:?} apart{beside}");
                let done = AtomicBool::new(false);
                std::thread::scope(|scope| {
                    if downloading {
                        scope.spawn(|| download(dir.path(), &done));
                    }
                    // Set however the writes end, or the scope waits for ever.
                    let _done = SetOnDrop(&done);
                    writes(dir.path(), ids[0], sync, count, pause);
                });
            }
        }
    }
}

/// Makes `count` writes of each kind, in turn, and prints what each took.
fn writes(dir: &Path, session_id: SessionId, sync: &str, count: usize, pause: Duration) {
    let mut core = Core::open_detached(dir).unwrap();
    core.db()
        .run_sql(&format!("PRAGMA synchronous = {sync};"))
        .unwrap();
    // Read marks are the open session's.
    core.dispatch(Action::OpenSession(session_id)).unwrap();
    let mut times = WRITES.map(|_| Vec::with_capacity(count));
    for n in 1..=count {
        for (write, times) in WRITES.iter().zip(&mut times) {
            std::thread::sleep(pause);
            times.push(write.time(&mut core, session_id, n));
        }
    }
    for (write, times) in WRITES.iter().zip(&mut times) {
        println!("  {:<10} {}", format!("{write:?}"), spread(times));
    }
}

impl Write {
    /// Makes the `n`th write of this kind: how long it held the caller.
    fn time(self, core: &mut Core, session_id: SessionId, n: usize) -> Duration {
        let text = format!("Run the tests again and fix test {n}.");
        let action = match self {
            Write::Draft => Action::SaveDraft {
                session_id,
                mode: ComposerMode::Agent,
                cursor: text.len(),
                text,
                when: RunWhen::Always,
            },
            Write::ReadMark => Action::MarkRead {
                session_id,
                through: Seq(n as u64 * 10),
            },
            Write::Message => Action::SendMessage { session_id, text },
            Write::Setting => {
                let db = core.db();
                let started = Instant::now();
                db.put_settings("probe", &[("key", &text)]).unwrap();
                return started.elapsed();
            }
        };
        let started = Instant::now();
        core.dispatch(action).unwrap();
        started.elapsed()
    }
}

/// Writes a file in `dir` as the downloader does, until `done`.
fn download(dir: &Path, done: &AtomicBool) {
    let mut file = File::create(dir.join("probe.part")).unwrap();
    let chunk = vec![0x5a; CHUNK];
    let per_chunk = Duration::from_secs_f64(CHUNK as f64 / RATE as f64);
    let mut next = Instant::now();
    let mut synced = Instant::now();
    while !done.load(Ordering::Relaxed) {
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        // Time lost to a sync is not made up.
        next = Instant::now() + per_chunk;
        file.write_all(&chunk).unwrap();
        if synced.elapsed() >= SYNC_EVERY {
            file.sync_data().unwrap();
            synced = Instant::now();
        }
    }
}

/// Sets the flag when it goes, a panic's unwinding included.
struct SetOnDrop<'a>(&'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The middle and the tail of `times`, and how many are over [`BOUND`].
fn spread(times: &mut [Duration]) -> String {
    times.sort();
    let at = |percent: usize| times[(times.len() * percent / 100).min(times.len() - 1)];
    let over = times.iter().filter(|&&took| took > BOUND).count();
    format!(
        "p50 {:>8.2?}  p90 {:>8.2?}  p99 {:>8.2?}  max {:>8.2?}; {over} of {} over {BOUND:?}",
        at(50),
        at(90),
        at(99),
        at(100),
        times.len(),
    )
}

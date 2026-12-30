//! What booting costs, from `Boot` to the session list's first screen
//! (perf-10). Probes, not checks: they print and assert nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib boot_cost:: -- --ignored --nocapture
//! ```
//!
//! One test, so that the replica is built once.
//!
//! The replica is the size of the real one ([`caught_up`]: 135k events, 332
//! sessions, 2,300 turns, 31,000 blobs), with [`HELD`] blobs downloaded,
//! [`LISTINGS`] and [`LOGS`] read of workdirs, and an outbox of [`OUTBOX`]
//! answered commands. Each boot gets a fresh copy of
//! it as a killed app leaves it: the write-ahead log not yet folded into the
//! database. A `cold` boot finds none of it in the page cache, as after a
//! restart of the phone or once other apps took the memory; a `warm` one
//! finds all of it, as when Android killed the app a moment ago.
//!
//! - [`boots`]: the steps of [`boot::open`](crate::boot::open), in its
//!   order, then the worker's answers to `Booted` and to the list's `Open`.
//! - [`core_opens`]: what [`Core::open`] spends its time on.
//! - [`upgrades`]: opening a database that an older build wrote.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::Utc;
use rustix::fs::{Advice, fadvise};
use skywave_pages::preferences::Preferences;
use skywave_proto::{Commit, CommitLog, DirEntry, EntryKind, ListResult, LogResult};
use skywave_replica::{
    BlobStatus, Core, DB_FILE, Db, OwnerRequest, SessionId, Store, WorkdirAnswer, WorkdirAsk,
    blob_dir,
};
use skywave_replica_https::HttpsConnector;
use skywave_sync::{EngineConfig, SyncEngine, engine_requests};

use super::blob_progress_cost::{figures, serialized};
use super::catch_up_cost::caught_up;
use super::session_list_cost::fill;
use super::{Out, Request, WallClock, Worker};
use crate::boot::SHUTDOWN_TIMEOUT;
use crate::signals::SessionsIntent;

/// Answered commands in the outbox: none, and a month's at most on the
/// maintainer's replicas.
const OUTBOX: [usize; 2] = [0, 5_000];
/// Blobs this device downloaded, and the directories and commit logs it read
/// of workdirs: as many as on the maintainer's machine, and as large.
const HELD: usize = 119;
const LISTINGS: usize = 65;
const LOGS: usize = 18;
/// Boots timed per case.
const ROUNDS: usize = 5;

/// Whether the page cache holds the replica when it is opened.
#[derive(Debug, Clone, Copy)]
pub(super) enum Cache {
    Cold,
    Warm,
}

const CACHES: [Cache; 2] = [Cache::Cold, Cache::Warm];

#[test]
#[ignore = "timing, not a check: run by hand"]
fn boot_cost() {
    let replicas = replicas();
    boots(&replicas);
    let (outbox, month) = &replicas[1];
    core_opens(*outbox, month);
    upgrades(month);
}

/// Boots, step by step.
fn boots(replicas: &[(usize, Killed)]) {
    for (outbox, killed) in replicas {
        for cache in CACHES {
            let mut steps = Steps::default();
            let mut list = 0;
            for _ in 0..ROUNDS {
                let dir = killed.copy(cache);
                let read = bytes_read();
                list = boot(dir.path(), &mut steps);
                steps.read.push(bytes_read() - read);
            }
            println!("boot, {outbox} answered, {cache:?}: SessionsShown {list} B\n{steps}");
        }
    }
}

/// Boots over `dir` as [`boot::open`](crate::boot::open) does, but for the
/// threads: here one does it all. Returns the size of the list's screen.
fn boot(dir: &Path, steps: &mut Steps) -> usize {
    let whole = Instant::now();
    let (requests, waiting) = engine_requests();
    let (core, start) = steps.time("Core::open", || Core::open(dir, requests, |_| {}).unwrap());
    let engine = steps.time("SyncEngine::start", || {
        SyncEngine::start(
            start,
            HttpsConnector::default(),
            EngineConfig::default(),
            waiting,
            |_| {},
            |_| {},
        )
        .unwrap()
    });
    let mut worker = steps.time("preferences and worker", || {
        let preferences = Preferences::open(core.db(), dir, true);
        Worker::new(core.clone(), preferences, WallClock::WALL)
    });
    // Every open asks for one, ahead of the pages ([`Core::purge_step`]).
    let purge = Request::Owner(OwnerRequest::PurgeDeleted);
    steps.time("worker: PurgeDeleted", || sent(&worker.answer(purge)));
    steps.time("worker: Booted", || sent(&worker.answer(Request::Booted)));
    let open = SessionsIntent::Open { epoch: 0, visit: 1 };
    let list = steps.time("worker: list's Open", || {
        sent(&worker.answer(Request::Sessions(open)))
    });
    steps.push("Boot to the list, whole", whole.elapsed());
    drop(worker);
    engine.shutdown(SHUTDOWN_TIMEOUT).unwrap();
    core.close().unwrap();
    list
}

/// Serializes `outs` as rinf does: the largest one's bytes.
fn sent(outs: &[Out]) -> usize {
    outs.iter().map(|out| serialized(out).1).max().unwrap_or(0)
}

/// The parts of [`Core::open`], each read apart. A part that opens the
/// database again finds it warm, so that reopening is timed too, to be taken
/// off.
fn core_opens(outbox: usize, killed: &Killed) {
    for cache in CACHES {
        let mut steps = Steps::default();
        for _ in 0..ROUNDS {
            let dir = killed.copy(cache);
            let dir = dir.path();
            // Held open throughout: the last one closed folds the log in.
            let _first = steps.time("Db::open (log replayed)", || Db::open(dir).unwrap());
            steps.time("  Db::open again", || Db::open(dir).unwrap());
            let store = steps.time("Store::open (+ files swept)", || Store::open(dir).unwrap());
            steps.time("load: sessions", || store.sessions().unwrap());
            steps.time("load: outbox", || store.outbox().unwrap());
            steps.time("load: blobs", || store.local_blobs().unwrap());
            steps.time("load: shell history", || {
                store.shell_history(1_000).unwrap()
            });
            steps.time("load: turns", || store.turns().unwrap());
            steps.time("load: workdirs", || store.workdirs().unwrap());
            steps.time("load: all, now warm", || store.load().unwrap());
            drop(store);
            let core = steps.time("Core::open, now warm", || Core::open_detached(dir).unwrap());
            steps.time("engine_start (blob files swept)", || {
                core.seam().engine_start()
            });
        }
        println!("Core::open, {outbox} answered, {cache:?}:\n{steps}");
    }
}

/// A database whose free pages can't be given back is rewritten on its next
/// open, once; one with an older protocol's stamp runs the steps since. Only
/// v44 to v45 reads anything of them all.
fn upgrades(killed: &Killed) {
    for (name, sql) in [
        ("rewritten (VACUUM)", "PRAGMA auto_vacuum = 0; VACUUM;"),
        (
            "protocol 44 to this one",
            "UPDATE protocol_stamp SET version = 44;",
        ),
    ] {
        for cache in CACHES {
            let mut steps = Steps::default();
            for _ in 0..3 {
                let dir = killed.copy(cache);
                Db::open(dir.path()).unwrap().run_sql(sql).unwrap();
                settle(dir.path(), cache);
                steps.time("Db::open", || Db::open(dir.path()).unwrap());
                steps.time("Db::open after", || Db::open(dir.path()).unwrap());
            }
            println!("{name}, {cache:?}:\n{steps}");
        }
    }
}

/// A replica's data dir as a killed app left it. Its store stays open, so
/// that nothing folds the log in.
pub(super) struct Killed {
    dir: tempfile::TempDir,
    _store: Store,
}

/// The replica at each size of the outbox.
fn replicas() -> Vec<(usize, Killed)> {
    let (mut synced, _, ids) = caught_up();
    let seam = synced.replica.core.seam();
    let mut filled = 0;
    let mut replicas = Vec::new();
    for outbox in OUTBOX {
        fill(&mut synced, &seam, &ids, outbox - filled);
        filled = outbox;
        replicas.push((outbox, Killed::of(synced.replica.dir(), &ids)));
    }
    replicas
}

/// A directory's listing, 2 KB as stored.
fn listing() -> WorkdirAnswer {
    let entries = (0..40).map(|n| DirEntry {
        name: format!("module_{n}.rs"),
        kind: EntryKind::File,
        size: Some(4_000),
    });
    WorkdirAnswer::List(ListResult::Listed {
        at: Utc::now(),
        path: String::new(),
        entries: entries.collect(),
        truncated: false,
    })
}

/// A repository's newest commits, 9 KB as stored.
fn commits() -> WorkdirAnswer {
    let commits = (0..50).map(|n| Commit {
        sha: format!("{n:040x}"),
        short: format!("{n:08x}"),
        author: "maintainer".into(),
        time: Some(Utc::now()),
        subject: format!("fix(module_{n}): keep the last page"),
    });
    WorkdirAnswer::Log(LogResult::Log(CommitLog {
        at: Utc::now(),
        branch: Some("main".into()),
        commits: commits.collect(),
        more: true,
    }))
}

impl Killed {
    /// A copy of the data dir `from`, with what this device read of `sessions`.
    pub(super) fn of(from: &Path, sessions: &[SessionId]) -> Killed {
        let dir = tempfile::tempdir().unwrap();
        copy_files(from, dir.path());
        let mut store = Store::open(dir.path()).unwrap();
        let blobs = blob_dir(dir.path());
        fs::create_dir_all(&blobs).unwrap();
        // Spread over the log, so that no two share a page.
        let known = store.blobs().unwrap();
        for blob in known.iter().step_by(known.len() / HELD).take(HELD) {
            let id = blob.id;
            let path = blobs.join(id.0.to_string());
            fs::write(&path, [b'x'; 20_000]).unwrap();
            store
                .set_blob_status(id, &BlobStatus::Available { path })
                .unwrap();
        }
        for &session in &sessions[..LISTINGS] {
            let path = String::new();
            let ask = WorkdirAsk::List { session, path };
            store.put_workdir(&ask, &listing()).unwrap();
        }
        for &session in &sessions[..LOGS] {
            let ask = WorkdirAsk::Log { session };
            store.put_workdir(&ask, &commits()).unwrap();
        }
        let killed = Killed { dir, _store: store };
        println!(
            "replica: database {} KB, log not folded in {} KB",
            killed.size(DB_FILE),
            killed.size(&format!("{DB_FILE}-wal")),
        );
        killed
    }

    fn size(&self, file: &str) -> u64 {
        fs::metadata(self.dir.path().join(file)).unwrap().len() / 1_000
    }

    /// A data dir of its own to boot from, in the page cache or not.
    pub(super) fn copy(&self, cache: Cache) -> tempfile::TempDir {
        copy(self.dir.path(), cache)
    }
}

/// A copy of the data dir `from` as a killed app would leave it, in the page
/// cache or not.
pub(super) fn copy(from: &Path, cache: Cache) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_files(from, dir.path());
    settle(dir.path(), cache);
    dir
}

/// Copies `from`'s files, but for SQLite's index of its log, which it builds
/// again after a crash.
fn copy_files(from: &Path, to: &Path) {
    for path in files(from) {
        if path.extension().is_some_and(|end| end == "db-shm") {
            continue;
        }
        let copy = to.join(path.strip_prefix(from).unwrap());
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::copy(&path, copy).unwrap();
    }
}

/// Every file under `dir`.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            found.extend(files(&entry.path()));
        } else {
            found.push(entry.path());
        }
    }
    found
}

/// Writes `dir`'s files out, then drops them from the page cache for a cold
/// boot (only what is written out can go), or reads them into it.
pub(super) fn settle(dir: &Path, cache: Cache) {
    for path in files(dir) {
        let file = File::open(&path).unwrap();
        file.sync_all().unwrap();
        match cache {
            Cache::Cold => fadvise(&file, 0, None, Advice::DontNeed).unwrap(),
            Cache::Warm => drop(fs::read(&path).unwrap()),
        }
    }
}

/// What this process has read from the disk so far, past the page cache; 0
/// where the kernel doesn't say.
fn bytes_read() -> u64 {
    fs::read_to_string("/proc/self/io")
        .ok()
        .and_then(|io| {
            let line = io
                .lines()
                .find_map(|line| line.strip_prefix("read_bytes: "));
            line?.parse().ok()
        })
        .unwrap_or(0)
}

/// The steps' times, one per round, in the order they first ran.
#[derive(Default)]
struct Steps {
    times: Vec<(&'static str, Vec<Duration>)>,
    /// Bytes each round read from the disk.
    read: Vec<u64>,
}

impl Steps {
    fn time<T>(&mut self, name: &'static str, step: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let value = step();
        self.push(name, started.elapsed());
        value
    }

    fn push(&mut self, name: &'static str, took: Duration) {
        match self.times.iter_mut().find(|(step, _)| *step == name) {
            Some((_, times)) => times.push(took),
            None => self.times.push((name, vec![took])),
        }
    }
}

impl std::fmt::Display for Steps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (name, times) in &self.times {
            writeln!(f, "  {name:<32} {}", figures(&mut times.clone()))?;
        }
        if let Some(most) = self.read.iter().max() {
            writeln!(f, "  read from the disk, at most {} KB", most / 1_000)?;
        }
        Ok(())
    }
}

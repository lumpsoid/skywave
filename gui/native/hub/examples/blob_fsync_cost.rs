//! What fsyncing a blob download's `.part` file at every progress report
//! costs (perf-06). A probe, not a test:
//!
//! ```sh
//! cargo run --release -p hub --example blob_fsync_cost
//! ```
//!
//! `skywave-sync`'s downloader (`fetch` in `downloader.rs`) appends each body
//! chunk to the `.part` file with tokio's `write_all`, and every
//! `PROGRESS_EVERY` (250 ms) flushes and `sync_data`s it before recording
//! the count, so a recorded count never runs past synced data. The download
//! loop waits for the sync, and reads no body meanwhile. This probe replays
//! that loop on the same tokio calls and runtime shape (two worker threads),
//! once as it is (`every report`) and once syncing only the finished file
//! (`at end`), which every download does anyway. It leaves out the replica
//! write each report also waits for (the worker's turn, perf-07).
//!
//! - **disk-bound:** chunks arrive as fast as the loop takes them.
//! - **paced:** a sender offers chunks at a link rate into a buffer the size
//!   of Android's largest TCP receive window; while the buffer is full the
//!   sender waits and loses that time, as a sender does on a closed window.
//!   The link rate is reached only if the syncs fit in the buffer.
//!
//! It lives in the hub because `skywave-sync`'s dev-dependencies pull in
//! `skywaved`, which doesn't cross-compile for Android; the hub runs the sync
//! engine on the phone. Run it where the app keeps its data (on the phone,
//! `TMPDIR=/data/local/tmp`, the same `/data` partition; not `/tmp` where
//! that is a tmpfs, on which a sync costs nothing).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio::time::Instant;

/// One body chunk: a TLS record's worth, what hyper hands over per frame.
const CHUNK: usize = 16 * 1024;
/// `skywave-sync`'s `PROGRESS_EVERY`, which is crate-private.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// Android's largest TCP receive buffer (`tcp_rmem` max, 6 MiB).
const SOCKET_BUFFER: usize = 6 * 1024 * 1024;
/// What a disk-bound download writes.
const DISK_BOUND_BYTES: u64 = 1024 * 1024 * 1024;
/// How long a paced download runs at its link rate.
const PACED_FOR: Duration = Duration::from_secs(6);
/// The link rates, in MB/s.
const RATES: [f64; 4] = [1.0, 10.0, 40.0, 100.0];
/// Runs per case.
const RUNS: usize = 3;

#[derive(Debug, Clone, Copy)]
enum Syncs {
    EveryReport,
    AtEnd,
}

impl Syncs {
    fn label(self) -> &'static str {
        match self {
            Syncs::EveryReport => "every report",
            Syncs::AtEnd => "at end",
        }
    }
}

/// What one download took.
struct Run {
    bytes: u64,
    took: Duration,
    /// The finished file's `sync_all`, part of `took`.
    last_sync: Duration,
    /// Each report's flush and sync, with the bytes it made durable.
    syncs: Vec<(Duration, u64)>,
}

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    println!("in {}", dir.path().display());
    runtime.block_on(async {
        println!("\ndisk-bound, {} MiB:", DISK_BOUND_BYTES >> 20);
        for syncs in [Syncs::EveryReport, Syncs::AtEnd] {
            for _ in 0..RUNS {
                let run = download(dir.path(), syncs, None).await;
                print_run(syncs, &run);
            }
        }
        for rate in RATES {
            println!("\npaced at {rate} MB/s for {PACED_FOR:?}:");
            for syncs in [Syncs::EveryReport, Syncs::AtEnd] {
                for _ in 0..RUNS {
                    let run = download(dir.path(), syncs, Some(rate)).await;
                    print_run(syncs, &run);
                }
            }
        }
    });
}

/// One download into a fresh `.part` file in `dir`, disk-bound or paced at
/// `rate` MB/s.
async fn download(dir: &Path, syncs: Syncs, rate: Option<f64>) -> Run {
    let total = match rate {
        None => DISK_BOUND_BYTES,
        Some(rate) => (rate * 1e6 * PACED_FOR.as_secs_f64()) as u64,
    };
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(SOCKET_BUFFER / CHUNK);
    let sender = tokio::spawn(send(tx, total, rate));

    let part = dir.join("blob.part");
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&part)
        .await
        .unwrap();
    let start = Instant::now();
    let mut reported = start;
    let (mut got, mut recorded) = (0u64, 0u64);
    let mut syncs_taken = Vec::new();
    while let Some(chunk) = rx.recv().await {
        file.write_all(&chunk).await.unwrap();
        got += chunk.len() as u64;
        if reported.elapsed() >= PROGRESS_EVERY {
            let at = Instant::now();
            file.flush().await.unwrap();
            if let Syncs::EveryReport = syncs {
                file.sync_data().await.unwrap();
            }
            syncs_taken.push((at.elapsed(), got - recorded));
            (reported, recorded) = (Instant::now(), got);
        }
    }
    let at = Instant::now();
    file.sync_all().await.unwrap();
    let last_sync = at.elapsed();
    let took = start.elapsed();
    drop(file);
    sender.await.unwrap();
    tokio::fs::remove_file(&part).await.unwrap();
    Run {
        bytes: got,
        took,
        last_sync,
        syncs: syncs_taken,
    }
}

/// Offers `total` bytes, a chunk at a time, at `rate` MB/s or as fast as
/// they are taken. Time spent waiting on a full buffer is lost, not made up.
async fn send(tx: mpsc::Sender<Vec<u8>>, total: u64, rate: Option<f64>) {
    let per_chunk = rate.map(|rate| Duration::from_secs_f64(CHUNK as f64 / (rate * 1e6)));
    let mut next = Instant::now();
    let mut sent = 0u64;
    while sent < total {
        let len = CHUNK.min((total - sent) as usize);
        let chunk = vec![0x5a; len];
        let Some(per_chunk) = per_chunk else {
            tx.send(chunk).await.unwrap();
            sent += len as u64;
            continue;
        };
        tokio::time::sleep_until(next).await;
        match tx.try_send(chunk) {
            Ok(()) => next += per_chunk,
            Err(mpsc::error::TrySendError::Full(chunk)) => {
                tx.send(chunk).await.unwrap();
                next = Instant::now() + per_chunk;
            }
            Err(mpsc::error::TrySendError::Closed(_)) => panic!("the download ended early"),
        }
        sent += len as u64;
    }
}

fn print_run(syncs: Syncs, run: &Run) {
    let rate = run.bytes as f64 / run.took.as_secs_f64() / 1e6;
    let mut times: Vec<Duration> = run.syncs.iter().map(|(took, _)| *took).collect();
    times.sort();
    let held: u64 = run.syncs.iter().map(|(_, bytes)| bytes).sum();
    let per = held.checked_div(run.syncs.len() as u64).unwrap_or(0);
    let waited: Duration = times.iter().sum();
    let reports = match (times.first(), times.last()) {
        (Some(_), Some(slowest)) => format!(
            "{} reports, {:.1} MB each, flush+sync p50 {:>8.2?} p90 {:>8.2?} max {:>8.2?}, {:>4.1}% of the time",
            times.len(),
            per as f64 / 1e6,
            times[times.len() / 2],
            times[times.len() * 9 / 10],
            slowest,
            waited.as_secs_f64() / run.took.as_secs_f64() * 100.0,
        ),
        _ => "no reports".to_owned(),
    };
    println!(
        "  {:<12} {:>7.1} MB/s in {:>7.2?} (last sync {:>8.2?}); {reports}",
        syncs.label(),
        rate,
        run.took,
        run.last_sync,
    );
}

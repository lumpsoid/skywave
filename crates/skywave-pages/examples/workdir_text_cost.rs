//! How long the workdir page holds the hub's worker reading the diff or file
//! it shows (D72): `WorkdirPage::follow` reads the shown blob's text once it is
//! downloaded, up to 1 MiB and 20,000 lines, and splits it into lines. A probe,
//! not a test:
//!
//! ```sh
//! cargo run --release -p skywave-pages --example workdir_text_cost
//! ```
//!
//! Each case opens the page on a diff or a file whose 1 MiB blob is on the
//! device, then times the `follow` that reads it and the `synced` that answers
//! with its screen. Lines of about 50 bytes fill both limits at once, the most a read
//! does; short lines stop at the line limit with the bytes read. The data goes
//! in the system's temp dir (`TMPDIR`; `/data/local/tmp` on Android).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use skywave_pages::pages::workdir::{PaneBody, WorkdirModules, WorkdirPage};
use skywave_proto::{
    BlobRef, ChangeSet, ChangedFile, ChangesResult, ContentHash, ContextId, DiffBody, Event,
    EventBatch, EventKind, FileBody, FileChange, FileResult,
};
use skywave_replica::{
    BlobId, BlobStatus, Core, DeviceId, PairedCredentials, PairedLink, Request, Seq, SessionId,
    WorkdirAnswer, WorkdirPane,
};

/// What a read shows at most, as the page's own limit.
const SHOW_BYTES: usize = 1024 * 1024;
/// The reads timed in each case, the first dropped as warm-up.
const TIMED: usize = 11;
const NOW: i64 = 1_793_448_000;

/// A case: what the pane shows, and its blob's bytes.
struct Case {
    name: &'static str,
    diff: bool,
    line: fn(usize) -> String,
}

fn main() {
    let cases = [
        Case {
            name: "diff, ~50 B lines",
            diff: true,
            line: diff_line,
        },
        Case {
            name: "file, ~50 B lines",
            diff: false,
            line: file_line,
        },
        Case {
            name: "file, 16 B lines",
            diff: false,
            line: short_line,
        },
    ];
    for case in &cases {
        measure(case);
    }
}

fn measure(case: &Case) {
    let content = blob_text(case.line);
    let (mut follow, mut synced) = (Vec::new(), Vec::new());
    let mut lines = 0;
    for _ in 0..TIMED {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open_detached(dir.path()).unwrap();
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
        let session = SessionId::new();
        seam.apply_events(&EventBatch {
            from: Seq(1),
            events: vec![Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(session),
                kind: EventKind::SessionCreated {
                    workdir: "/srv/work".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            }],
        })
        .unwrap();

        let mut page = WorkdirPage::default();
        let _ = page.open(1, session, WorkdirModules { core: &mut core }, NOW);
        let pane = if case.diff {
            WorkdirPane::Diff {
                path: "src/a.rs".into(),
                untracked: false,
            }
        } else {
            WorkdirPane::File {
                path: "src/a.rs".into(),
            }
        };
        let _ = page.show(pane, WorkdirModules { core: &mut core }, NOW);
        let blob = BlobRef {
            id: BlobId::new(),
            size: content.len() as u64,
            sha256: ContentHash::of(b"content"),
        };
        let answer = if case.diff {
            WorkdirAnswer::Changes(ChangesResult::Changes(ChangeSet {
                at: chrono::Utc::now(),
                branch: Some("main".into()),
                head: Some("1a2b3c4".into()),
                files: vec![ChangedFile {
                    path: "src/a.rs".into(),
                    from: None,
                    change: FileChange::Modified,
                    added: Some(10_000),
                    removed: Some(10_000),
                    diff: DiffBody::Blob(blob.clone()),
                }],
                total: 1,
            }))
        } else {
            WorkdirAnswer::File(FileResult::File {
                at: chrono::Utc::now(),
                path: "src/a.rs".into(),
                size: blob.size,
                content: FileBody::Blob(blob.clone()),
            })
        };
        // The pane's read is the last asked: the changes for a diff, the file
        // for a file.
        let mut last = None;
        while let Some(request) = seam.next_request() {
            if let Request::Workdir { req, ask } = request {
                last = Some((req, ask));
            }
        }
        let (req, ask) = last.expect("the pane asked for its read");
        seam.workdir_answered(req, ask, Ok(answer)).unwrap();
        let path = dir.path().join("content");
        std::fs::write(&path, &content).unwrap();
        seam.blob_status(blob.id, BlobStatus::Available { path })
            .unwrap();

        let started = Instant::now();
        page.follow(WorkdirModules { core: &mut core });
        follow.push(started.elapsed());
        let started = Instant::now();
        let screen = page.synced(&core, NOW).unwrap().unwrap();
        synced.push(started.elapsed());
        let PaneBody::Content(shown) = screen.body else {
            panic!("the pane shows its content: {:?}", screen.body);
        };
        lines = shown.text.unwrap().unwrap().lines.len();
    }
    follow.remove(0);
    synced.remove(0);
    println!(
        "{:<18} {} KiB, {lines:>6} lines shown: follow {}; synced {}",
        case.name,
        content.len() / 1024,
        figures(&mut follow),
        figures(&mut synced),
    );
}

/// `SHOW_BYTES` of lines made by `line`.
fn blob_text(line: fn(usize) -> String) -> Vec<u8> {
    let mut text = Vec::with_capacity(SHOW_BYTES);
    let mut n = 0;
    while text.len() < SHOW_BYTES {
        text.extend_from_slice(line(n).as_bytes());
        n += 1;
    }
    text.truncate(SHOW_BYTES);
    text
}

/// A unified diff's line, about 50 bytes: a hunk header every 40.
fn diff_line(n: usize) -> String {
    match n % 40 {
        0 => format!(
            "@@ -{n},20 +{n},20 @@ fn step(state: &mut State) {{{:>8}\n",
            ""
        ),
        k if k % 2 == 1 => format!("-    let value{n:07} = state.read(KEY).unwrap();\n"),
        _ => format!("+    let value{n:07} = state.read(KEY)?.clone();\n"),
    }
}

/// A source line, about 50 bytes.
fn file_line(n: usize) -> String {
    format!("    let value{n:07} = state.read(KEY).unwrap(); //\n")
}

/// A short line, 16 bytes with its newline.
fn short_line(n: usize) -> String {
    format!("item {n:010}\n")
}

/// The median and the slowest of `times`.
fn figures(times: &mut [Duration]) -> String {
    times.sort();
    let median = times[times.len() / 2];
    let slowest = times[times.len() - 1];
    format!("median {median:>9.2?}, max {slowest:>9.2?}")
}

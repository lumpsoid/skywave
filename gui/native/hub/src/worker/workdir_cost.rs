//! What the workdir page costs the worker on the longest diff or file it shows
//! (perf-13). A probe, not a check: it prints and asserts nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib workdir_cost -- --ignored --nocapture
//! ```
//!
//! The page's text is at most 20,000 lines or 1 MiB, and goes out once, ahead
//! of the first screen that shows it. Per case, through the real
//! [`Worker::answer`](super::Worker::answer) until its signals are serialized
//! as rinf does:
//!
//! - `first shown`: the content is here: its file is read, split and sent.
//! - `sent again`: an intent answered with the page as it is.
//! - `an event`: an agent's message, which has the page look and send nothing.
//!
//! Then the parts of `sent again` alone: the page's `controller`, the `mapping`
//! to the signals, and their `serializing`.

use std::fmt::Write;
use std::time::{Duration, Instant};

use skywave_pages::pages::workdir::WorkdirModules;
use skywave_proto::{BlobId, BlobRef, ContentHash, EventBatch, EventKind, FileBody, FileResult};
use skywave_replica::{
    BlobStatus, LinkReport, PageAnswer, PairedLink, Request as CoreRequest, Seq, SessionId,
    SyncReport, WorkdirAnswer, WorkdirPane,
};

use super::blob_progress_cost::{created, event, figures, serialized, timed};
use super::tests::{Synced, hello, linked, next_request};
use super::{Request, workdir};
use crate::signals::{WorkdirIntent, WorkdirPaneKind};

/// Lines of the file, 52 bytes each: 20,000 of them fill the page's 1 MiB.
const LINES: [usize; 2] = [1_000, 20_000];
/// Steps timed per kind, after [`WARM_UP`] that are not.
const STEPS: usize = 20;
const WARM_UP: usize = 3;

#[test]
#[ignore = "timing, not a check: run by hand"]
fn workdir_cost() {
    for lines in LINES {
        measure(lines);
    }
}

fn measure(lines: usize) {
    println!("a file of {lines} lines");
    let dir = tempfile::tempdir().unwrap();
    let mut text = String::new();
    for n in 0..lines {
        let line = format!("    let value_{n} = rows.at({n})?;");
        writeln!(text, "{line:<51}").unwrap();
    }

    // A page of its own each time: it reads a blob's text once.
    let mut first = Vec::new();
    let mut sent = String::new();
    for n in 0..WARM_UP + STEPS {
        let (mut synced, _) = opened();
        available(&mut synced, &dir, &text);
        let (took, signals) = timed(&mut synced, next_request());
        if n >= WARM_UP {
            first.push(took);
            sent = signals;
        }
    }
    println!("  first shown  {}, sends [{sent}]", figures(&mut first));

    let (mut synced, session) = opened();
    available(&mut synced, &dir, &text);
    synced.worker.answer(next_request());
    steps("sent again", || {
        timed(&mut synced, Request::Workdir(show_file()))
    });
    steps("an event", || {
        let batch = EventBatch {
            from: Seq(synced.replica.core.seam().cursor().unwrap().0 + 1),
            events: vec![event(session, message())],
        };
        timed(&mut synced, linked(LinkReport::Batch(batch)))
    });

    let (mut controller, mut mapping, mut serializing) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..WARM_UP + STEPS {
        let worker = &mut synced.worker;
        let pane = WorkdirPane::File { path: PATH.into() };
        let modules = WorkdirModules {
            core: &mut worker.shared.core,
        };
        let started = Instant::now();
        let screen = worker.pages.workdir.show(pane, modules, 0);
        let shown = started.elapsed();
        let screen = screen.unwrap().unwrap();
        assert_eq!(screen.session, session);
        let started = Instant::now();
        let outs = workdir::answer(&mut worker.pages.workdir, Ok(Some(screen)));
        let mapped = started.elapsed();
        let started = Instant::now();
        for out in &outs {
            serialized(out);
        }
        if n >= WARM_UP {
            controller.push(shown);
            mapping.push(mapped);
            serializing.push(started.elapsed());
        }
    }
    println!("  controller   {}", figures(&mut controller));
    println!("  mapping      {}", figures(&mut mapping));
    println!("  serializing  {}", figures(&mut serializing));
}

fn steps(what: &str, mut step: impl FnMut() -> (Duration, String)) {
    let (mut times, mut sent) = (Vec::new(), String::new());
    for n in 0..WARM_UP + STEPS {
        let (took, signals) = step();
        if n >= WARM_UP {
            times.push(took);
            sent = signals;
        }
    }
    println!("  {what:<12} {}, sends [{sent}]", figures(&mut times));
}

fn message() -> EventKind {
    EventKind::AgentMessage {
        parent: None,
        text: "Next I run the tests and fix what fails.".into(),
        full: None,
    }
}

const PATH: &str = "src/rows.rs";

fn show_file() -> WorkdirIntent {
    WorkdirIntent::Show {
        pane: WorkdirPaneKind::File,
        path: PATH.into(),
        untracked: false,
    }
}

/// An online worker with the workdir page open on its one session.
fn opened() -> (Synced, SessionId) {
    let mut synced = Synced::new();
    synced.report(LinkReport::Hello(hello()));
    synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
    let session = SessionId::new();
    synced.report(LinkReport::Batch(EventBatch {
        from: Seq(1),
        events: vec![event(session, created("/srv/work"))],
    }));
    let open = WorkdirIntent::Open {
        epoch: 0,
        visit: 1,
        session_id: session.0.to_string(),
    };
    synced.worker.answer(Request::Workdir(open));
    (synced, session)
}

/// Shows the file, answers its read with a blob, and downloads that as `text`:
/// the page looks at it at the next request.
fn available(synced: &mut Synced, dir: &tempfile::TempDir, text: &str) {
    synced.requests.try_iter().for_each(drop);
    synced.worker.answer(Request::Workdir(show_file()));
    let (req, ask) = synced
        .requests
        .try_iter()
        .find_map(|request| match request {
            CoreRequest::Workdir { req, ask } => Some((req, ask)),
            _ => None,
        })
        .expect("the page asked for the file");
    let blob = BlobRef {
        id: BlobId::new(),
        size: text.len() as u64,
        sha256: ContentHash::of(text.as_bytes()),
    };
    let result = Ok(WorkdirAnswer::File(FileResult::File {
        at: chrono::Utc::now(),
        path: PATH.into(),
        size: blob.size,
        content: FileBody::Blob(blob.clone()),
    }));
    synced.worker.answer(Request::Sync(SyncReport::Answer {
        req,
        answer: PageAnswer::Workdir { ask, result },
    }));
    let path = dir.path().join(blob.id.0.to_string());
    std::fs::write(&path, text).unwrap();
    let seam = synced.replica.core.seam();
    seam.blob_status(blob.id, BlobStatus::Available { path })
        .unwrap();
}

//! How long a step of the search page's search holds the hub's worker
//! (`Core::search_step`, D66, D72): the first reads the largest session's
//! events and builds its timeline under the core's lock, then each step reads
//! the heads of its downloaded outputs, up to `SEARCH_HEAD_BYTES` each, until
//! it has read `SEARCH_STEP_HEAD_BYTES`. A probe, not a test:
//!
//! ```sh
//! cargo run --release -p skywave-pages --example search_step_cost
//! ```
//!
//! The session is shaped like the largest of the real replica measured for
//! 833a81b0 (4.5 MB of event JSON, about 880 B an event across the replica): a
//! turn every eight events, two agent messages and three tool calls, each
//! followed by its result with a full preview. It is searched with and without
//! downloaded outputs, for a lower-case word that matches nothing, so case is
//! folded and every item and output head is read: an ASCII word, folded byte
//! by byte, and a Cyrillic one, folded char by char (the slowest match). The data goes in the
//! system's temp dir (`TMPDIR`; `/data/local/tmp` on Android).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use skywave_proto::{
    BlobRef, ContentHash, ContextId, Event, EventBatch, EventKind, Full, ToolCall, ToolDisplay,
    ToolKind, ToolResult,
};
use skywave_replica::{
    BlobId, BlobStatus, CallId, Core, DeviceId, PairedCredentials, PairedLink, SEARCH_HEAD_BYTES,
    SEARCH_STEP_HEAD_BYTES, SearchStep, Seq, SessionId,
};

/// The session's event JSON, as the largest real session held.
const SESSION_JSON_BYTES: usize = 4_500_000;
/// Downloaded outputs in the session, one run each.
const OUTPUTS: [usize; 3] = [0, 20, 100];
/// The searches timed on each, the first dropped as warm-up.
const TIMED: usize = 11;
/// Match nothing in the session: one folded byte by byte, one char by char.
const QUERIES: [&str; 2] = ["quokka", "квокка"];

const MESSAGE: &str = "I read the module and the tests. The store keeps the \
    queries and the rules decide; the page only asks for a verdict and shows it.\n\n\
    - `store.rs` holds the queries\n- `rules.rs` decides\n- `page.rs` renders\n\n\
    ```rust\nfn due(now: i64, last: i64, every: i64) -> bool {\n    now - last >= every\n}\n```\n\n\
    Next I run the tests and fix what fails, then I check the lints and the \
    formatting before I commit.";

fn main() {
    for outputs in OUTPUTS {
        measure(outputs);
    }
}

fn measure(outputs: usize) {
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
    let session = SessionId::new();

    let event = |kind| Event {
        session_id: session,
        at: chrono::Utc::now(),
        command_id: None,
        context: ContextId::first_of(session),
        kind,
    };
    let mut events = vec![event(EventKind::SessionCreated {
        workdir: "/srv/work".into(),
        context_name: "start".into(),
        from: None,
        worktree: None,
    })];
    let mut json = 0;
    let mut turns = Turns::default();
    for n in 1.. {
        if json >= SESSION_JSON_BYTES {
            break;
        }
        let next = event(turns.event(n));
        json += serde_json::to_vec(&next).unwrap().len();
        events.push(next);
    }

    // Outputs spread evenly over the session's results, each a file of one
    // head's length: what a search reads of any longer one.
    let results: Vec<usize> = (0..events.len())
        .filter(|&i| matches!(events[i].kind, EventKind::ToolResult(_)))
        .collect();
    let mut blobs = Vec::new();
    for k in 0..outputs {
        let EventKind::ToolResult(result) = &mut events[results[k * results.len() / outputs]].kind
        else {
            unreachable!("the index is a result's");
        };
        let id = BlobId::new();
        result.output = Some(Full::Blob(BlobRef {
            id,
            size: SEARCH_HEAD_BYTES,
            sha256: ContentHash::of(b"output"),
        }));
        blobs.push(id);
    }
    let count = events.len();
    let mut next = 1;
    for chunk in events.chunks(500) {
        seam.apply_events(&EventBatch {
            from: Seq(next),
            events: chunk.to_vec(),
        })
        .unwrap();
        next += chunk.len() as u64;
    }
    let head = output_head();
    for id in &blobs {
        let path = dir.path().join(format!("output-{}", id.0));
        std::fs::write(&path, &head).unwrap();
        seam.blob_status(*id, BlobStatus::Available { path })
            .unwrap();
    }

    println!(
        "{count:>6} events, {:>4.1} MB JSON, {outputs:>3} outputs of {} KiB, {} KiB a step:",
        json as f64 / 1e6,
        SEARCH_HEAD_BYTES / 1024,
        SEARCH_STEP_HEAD_BYTES / 1024,
    );
    for query in QUERIES {
        let (mut worst, mut totals, mut steps) = (Vec::new(), Vec::new(), 0);
        for _ in 0..TIMED {
            let mut search = core.search(skywave_replica::Query::new(query), Some(session));
            let (mut slowest, mut total) = (Duration::ZERO, Duration::ZERO);
            steps = 0;
            let found = loop {
                let started = Instant::now();
                let step = core.search_step(&mut search);
                let took = started.elapsed();
                slowest = slowest.max(took);
                total += took;
                steps += 1;
                if let SearchStep::Done(found) = step {
                    break found;
                }
            };
            assert!(found.hits.is_empty(), "the query matches nothing");
            worst.push(slowest);
            totals.push(total);
        }
        worst.remove(0);
        totals.remove(0);
        totals.sort();
        println!(
            "  {query:<8} {steps:>3} steps, slowest step {}; whole search median {:>9.2?}",
            figures(&mut worst),
            totals[totals.len() / 2],
        );
    }
}

/// A head of build output: short lines, none matching the query.
fn output_head() -> Vec<u8> {
    let mut head = Vec::with_capacity(SEARCH_HEAD_BYTES as usize);
    let mut n = 0;
    while head.len() < SEARCH_HEAD_BYTES as usize {
        head.extend_from_slice(
            format!("   Compiling crate{n} v0.1.0 (/srv/work/crates/crate{n})\n").as_bytes(),
        );
        n += 1;
    }
    head.truncate(SEARCH_HEAD_BYTES as usize);
    head
}

/// The agent's events, a turn every eight: a message, three calls each
/// followed by its result, a message.
#[derive(Default)]
struct Turns {
    /// The call the next result answers.
    call: Option<CallId>,
}

impl Turns {
    /// Event `n` of the session, the first after its creation being 1.
    fn event(&mut self, n: usize) -> EventKind {
        match n % 8 {
            0 | 7 => EventKind::AgentMessage {
                parent: None,
                text: MESSAGE.into(),
                full: None,
            },
            1 | 3 | 5 => {
                let call = CallId::new();
                self.call = Some(call);
                EventKind::ToolCall(ToolCall {
                    call: Some(call),
                    parent: None,
                    name: "Bash".into(),
                    display: ToolDisplay {
                        kind: ToolKind::Shell,
                        title: format!("cargo test -p crate{n} -- --nocapture"),
                        detail: Some("Runs the crate's tests".into()),
                        body: None,
                    },
                    input: None,
                })
            }
            _ => EventKind::ToolResult(ToolResult {
                call: self.call.take(),
                is_error: false,
                status: Some("exit 0".into()),
                preview: (0..8)
                    .map(|i| format!("test rules::tests::case_{n}_{i} ... ok, 0.01s elapsed"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                lines: 240,
                output: None,
            }),
        }
    }
}

/// The median and the slowest of `times`.
fn figures(times: &mut [Duration]) -> String {
    times.sort();
    let median = times[times.len() / 2];
    let slowest = times[times.len() - 1];
    format!("median {median:>9.2?}, max {slowest:>9.2?}")
}

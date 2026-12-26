//! What the session page's signal costs per event the agent streams on a long
//! session: the whole screen, rows included, goes to Dart on each
//! (corehead-52, D72: diffs only once measured). A probe, not a test:
//!
//! ```sh
//! cargo run --release -p hub --example session_cost
//! ```
//!
//! The session is `skywave-pages`' own probe's (`examples/session_cost.rs`
//! there, which times the page alone). For each session length it logs that
//! many events and opens the page, then logs one event at a time and times
//! `SessionPage::synced`, then mapping its screen to `SessionShown` and
//! serializing that as rinf does.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use skywave_pages::pages::session::{SessionModules, SessionPage, SessionShow};
use skywave_proto::{
    ContextId, Event, EventBatch, EventKind, ToolCall, ToolDisplay, ToolKind, ToolResult,
};
use skywave_replica::{
    Action, CallId, Core, DeviceId, PairedCredentials, PairedLink, Seam, Seq, SessionId,
};

/// The session lengths measured, in events.
const LENGTHS: [usize; 4] = [500, 2_000, 5_000, 10_000];
/// The events timed on each, one at a time.
const TIMED: usize = 40;

const MESSAGE: &str = "I read the module and the tests.\n\n\
    - `store.rs` holds the queries\n- `rules.rs` decides\n\n\
    ```rust\nfn due(now: i64) -> bool {\n    now > 0\n}\n```\n\n\
    Next I run the tests and fix what fails.";

fn main() {
    for length in LENGTHS {
        measure(length);
    }
}

fn measure(length: usize) {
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
    let created = EventKind::SessionCreated {
        workdir: "/srv/work".into(),
        context_name: "start".into(),
        from: None,
        worktree: None,
    };
    let mut log = Log {
        seam,
        session,
        next: 0,
    };
    log.apply(vec![created]);
    let mut turns = Turns::default();
    let history: Vec<EventKind> = (1..length).map(|n| turns.event(n)).collect();
    for chunk in history.chunks(500) {
        log.apply(chunk.to_vec());
    }

    let mut page = SessionPage::new(SessionId::new());
    core.dispatch(Action::OpenSession(session)).unwrap();
    let modules = SessionModules { core: &mut core };
    let opened = page.open(1, session, Instant::now(), modules);
    let SessionShow::Screen(screen) = &opened else {
        panic!("the session is held");
    };
    let rows = screen.rows.len();
    let opened = hub::shown_bytes(&mut page, opened).unwrap();
    let bytes: usize = opened.iter().map(Vec::len).sum();

    let (mut synced, mut sent, mut sizes) = (Vec::new(), Vec::new(), Vec::new());
    for n in length..length + TIMED {
        log.apply(vec![turns.event(n)]);
        let started = Instant::now();
        // What the worker does after each change: the follow, then the screen.
        page.follow(Instant::now(), SessionModules { core: &mut core });
        let screen = page.synced(&core).unwrap();
        synced.push(started.elapsed());
        let started = Instant::now();
        let shown = hub::shown_bytes(&mut page, screen).unwrap();
        sent.push(started.elapsed());
        // The rows' update first, if any, then the rest of the page.
        sizes.push(shown.iter().map(Vec::len).sum::<usize>());
    }
    sizes.sort_unstable();
    println!(
        "{length:>6} events, {rows:>5} rows, {:>6} KiB opened: per event: synced {}, mapped and \
         serialized {}, {} B sent (p50)",
        bytes / 1024,
        figures(&mut synced),
        figures(&mut sent),
        sizes[sizes.len() / 2],
    );
}

/// The events' log: each applied batch follows the last.
struct Log {
    seam: Seam,
    session: SessionId,
    next: u64,
}

impl Log {
    fn apply(&mut self, kinds: Vec<EventKind>) {
        let from = Seq(self.next + 1);
        self.next += kinds.len() as u64;
        let events = kinds
            .into_iter()
            .map(|kind| Event {
                session_id: self.session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(self.session),
                kind,
            })
            .collect();
        self.seam
            .apply_events(&EventBatch { from, events })
            .unwrap();
    }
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
                        title: format!("cargo test -p crate{n}"),
                        detail: None,
                        body: None,
                    },
                    input: None,
                })
            }
            _ => EventKind::ToolResult(ToolResult {
                call: self.call.take(),
                is_error: false,
                status: Some("exit 0".into()),
                preview: "running 12 tests\ntest result: ok. 12 passed".into(),
                lines: 2,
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

//! What one blob download's progress report costs the worker (perf-07), and
//! what an event does with a session open, its own or another's (perf-24,
//! [`other_session_cost`]). Probes, not checks: they print and assert nothing
//! about time.
//!
//! ```sh
//! cargo test --release -p hub --lib blob_progress_cost:: -- --ignored --nocapture
//! ```
//!
//! Every `PROGRESS_EVERY` (250 ms) a running download writes
//! `Downloading { got }` through [`BlobAsk::Write`]. The worker writes it;
//! the pages that show the download's count look again at most once a second
//! (perf-19), at the wake the worker asks for. This drives the real
//! [`Worker::answer`](super::Worker::answer) with those reports and wakes,
//! a second at a time, over a replica like the real one's (300 other
//! sessions, one long one open), and times each until its signals are
//! serialized as rinf does, which the worker thread also pays before Dart
//! decodes them.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use skywave_proto::{
    BlobId, BlobRef, ContentHash, Event, EventBatch, EventKind, Full, ToolCall, ToolDisplay,
    ToolKind, ToolResult,
};
use skywave_replica::{
    BlobAnswer, BlobAsk, BlobLease, BlobStatus, CallId, ContextId, LinkReport,
    Request as CoreRequest, Seq, SessionId, SyncReport,
};

use super::tests::{Synced, hello, linked};
use super::{Out, Request};
use crate::signals::{SessionIntent, SessionsIntent};

/// The open session's lengths, in events.
const LENGTHS: [usize; 2] = [2_000, 10_000];
/// The sessions besides the open one (the real replica measured for
/// 833a81b0 holds 332).
const OTHER_SESSIONS: usize = 300;
/// The downloads running at once.
const DOWNLOADS: [usize; 3] = [1, 4, 8];
/// The reports timed per download.
const ROUNDS: usize = 10;
/// A download's reports a second, at `PROGRESS_EVERY` (250 ms).
const REPORTS_A_SECOND: usize = 4;

const MESSAGE: &str = "I read the module and the tests.\n\n\
    - `store.rs` holds the queries\n- `rules.rs` decides\n\n\
    ```rust\nfn due(now: i64) -> bool {\n    now > 0\n}\n```\n\n\
    Next I run the tests and fix what fails.";

/// The pages open while the downloads report.
#[derive(Debug, Clone, Copy)]
enum Open {
    Nothing,
    List,
    Session,
    Both,
}

impl Open {
    fn list(self) -> bool {
        matches!(self, Open::List | Open::Both)
    }

    fn session(self) -> bool {
        matches!(self, Open::Session | Open::Both)
    }
}

#[test]
#[ignore = "timing, not a check: run by hand"]
fn blob_progress_cost() {
    for length in LENGTHS {
        for open in [Open::Nothing, Open::List, Open::Session, Open::Both] {
            measure(length, open);
        }
    }
}

fn measure(length: usize, open: Open) {
    let mut synced = Synced::new();
    synced.worker.answer(linked(LinkReport::Hello(hello())));
    let blobs: Vec<BlobId> = (0..DOWNLOADS[DOWNLOADS.len() - 1])
        .map(|_| BlobId::new())
        .collect();
    let session = SessionId::new();
    let mut log = Log { next: 0 };
    let (events, outputs) = replica(session, length, &blobs);
    for batch in events.chunks(500) {
        synced.worker.answer(log.batch(batch.to_vec()));
    }
    if open.list() {
        synced
            .worker
            .answer(Request::Sessions(SessionsIntent::Open {
                epoch: 0,
                visit: 1,
            }));
    }
    if open.session() {
        let session_id = session.0.to_string();
        synced.worker.answer(Request::Session(SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session_id.clone(),
            subagent: None,
            hit: None,
        }));
        // What the user taps to see an output, which asks for its download:
        // unfold the turn's steps, then expand the call. Only then does the
        // row show the download's label.
        for output in &outputs {
            synced
                .worker
                .answer(Request::Session(SessionIntent::UnfoldSteps {
                    session_id: session_id.clone(),
                    key: format!("g:{}", output.steps),
                    unfold: true,
                }));
            synced
                .worker
                .answer(Request::Session(SessionIntent::ExpandItem {
                    session_id: session_id.clone(),
                    key: format!("s:{}", output.call),
                }));
        }
    }
    // Each download opens its blob and writes its first count, which turns
    // it from not downloaded to downloading: a change of kind, not timed.
    let mut downloads: Vec<Download> = blobs
        .iter()
        .enumerate()
        .map(|(number, &id)| {
            let lease = match ask(&mut synced, number, BlobAsk::Open(id)) {
                BlobAnswer::Opened(Ok(Some(opened))) => opened.lease,
                other => panic!("expected the blob, got {other:?}"),
            };
            let mut download = Download {
                number,
                id,
                lease,
                got: 0,
            };
            ask(&mut synced, number, download.next());
            download
        })
        .collect();

    for running in DOWNLOADS {
        let (mut reports, mut wakes, mut seconds) = (Vec::new(), Vec::new(), Vec::new());
        let mut signals = String::new();
        // A second at a time: each download's reports, back to back as the
        // worker takes them from its queue, then the wake the worker asks
        // for, at the instant it names (perf-19: a count alone shows at most
        // once a second).
        for _ in 0..ROUNDS {
            let mut second = Duration::ZERO;
            for _ in 0..REPORTS_A_SECOND {
                for download in &mut downloads[..running] {
                    let report = Request::Sync(SyncReport::Blob {
                        replica: 1,
                        number: download.number as u64,
                        ask: download.next(),
                    });
                    let (took, sent) = timed(&mut synced, report);
                    reports.push(took);
                    second += took;
                    if !sent.is_empty() {
                        signals = sent;
                    }
                    answered(&synced, download.number);
                }
            }
            if let Some(due) = synced.worker.next_wake(Instant::now()) {
                let (took, sent) = timed(&mut synced, Request::Wake(due));
                wakes.push(took);
                second += took;
                if !sent.is_empty() {
                    signals = sent;
                }
            }
            seconds.push(second);
        }
        assert!(
            !open.session() || signals.contains("Timeline"),
            "the session page shows the download's label"
        );
        let mean = seconds.iter().sum::<Duration>() / seconds.len() as u32;
        let busy = mean.as_secs_f64() * 100.0;
        println!(
            "{length:>6} events, {open:<7?} open, {running} downloads: per report {}, \
             per wake {}; sends {}; worker busy {busy:.1}% of each second",
            figures(&mut reports),
            if wakes.is_empty() {
                "none".to_owned()
            } else {
                figures(&mut wakes)
            },
            if signals.is_empty() {
                "nothing"
            } else {
                &signals
            },
        );
    }
}

/// Events of another session, then of the open session, each as its own
/// batch, at three lengths of the open session.
#[test]
#[ignore = "timing, not a check: run by hand"]
fn other_session_cost() {
    for length in [500, 2_000, 10_000] {
        let mut synced = Synced::new();
        synced.worker.answer(linked(LinkReport::Hello(hello())));
        let session = SessionId::new();
        let mut log = Log { next: 0 };
        let (events, _) = replica(session, length, &[]);
        let other = events[0].session_id;
        for batch in events.chunks(500) {
            synced.worker.answer(log.batch(batch.to_vec()));
        }
        synced.worker.answer(Request::Session(SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
            subagent: None,
            hit: None,
        }));
        let message = |id| {
            let kind = EventKind::AgentMessage {
                parent: None,
                text: MESSAGE.into(),
                full: None,
            };
            event(id, kind)
        };
        // Each kind in a run of its own: a phone clocks its cores up under
        // load, so what comes between two events would change what they take.
        let mut run = |id| {
            let (mut times, mut signals) = (Vec::new(), String::new());
            for n in 0..42 {
                let (took, sent) = timed(&mut synced, log.batch(vec![message(id)]));
                signals = sent;
                // The first two warm up.
                if n > 1 {
                    times.push(took);
                }
            }
            (times, signals)
        };
        let (mut others, sent_other) = run(other);
        let (mut own, sent_own) = run(session);
        println!(
            "{length:>6} events open: another session's event {}, sends [{sent_other}]; \
             its own {}, sends [{sent_own}]",
            figures(&mut others),
            figures(&mut own),
        );
    }
}

/// Answers `request`, timed until its signals are serialized as rinf does:
/// the time, and the signals it sent with their sizes.
pub(super) fn timed(synced: &mut Synced, request: Request) -> (Duration, String) {
    let (took, _, sent) = timed_outs(synced, request);
    (took, sent)
}

/// As [`timed`], with the signals themselves.
pub(super) fn timed_outs(synced: &mut Synced, request: Request) -> (Duration, Vec<Out>, String) {
    let started = Instant::now();
    let outs = synced.worker.answer(request);
    let sent: Vec<(&str, usize)> = outs.iter().map(serialized).collect();
    let took = started.elapsed();
    let names = sent
        .iter()
        .map(|(name, size)| format!("{name} {size} B"))
        .collect::<Vec<_>>()
        .join(" + ");
    (took, outs, names)
}

/// One running download and the count it reports next.
struct Download {
    number: usize,
    id: BlobId,
    lease: BlobLease,
    got: u64,
}

impl Download {
    /// The next progress report: 64 KiB more than the last.
    fn next(&mut self) -> BlobAsk {
        self.got += 64 * 1024;
        BlobAsk::Write {
            id: self.id,
            lease: self.lease,
            status: BlobStatus::Downloading {
                got: self.got,
                path: PathBuf::from(format!("/blobs/{}.part", self.number)),
            },
        }
    }
}

/// Asks what download `number` asks, through the worker: the one answer it
/// gets.
fn ask(synced: &mut Synced, number: usize, ask: BlobAsk) -> BlobAnswer {
    let report = SyncReport::Blob {
        replica: 1,
        number: number as u64,
        ask,
    };
    synced.worker.answer(Request::Sync(report));
    answered(synced, number)
}

/// Download `number`'s answer, the rest of what the core asked dropped.
fn answered(synced: &Synced, number: usize) -> BlobAnswer {
    synced.owner.try_iter().for_each(drop);
    synced
        .requests
        .try_iter()
        .find_map(|request| match request {
            CoreRequest::Blob {
                number: answering,
                answer,
            } if answering == number as u64 => Some(answer),
            _ => None,
        })
        .expect("the download is answered")
}

/// The signal's name and the bytes rinf serializes it to.
pub(super) fn serialized(out: &Out) -> (&'static str, usize) {
    let (name, bytes) = match out {
        Out::Alert(shown) => ("Alert", rinf::serialize(shown)),
        Out::Booted(shown) => ("Booted", rinf::serialize(shown)),
        Out::BootFailed(shown) => ("BootFailed", rinf::serialize(shown)),
        Out::HubFailed(shown) => ("HubFailed", rinf::serialize(shown)),
        Out::Approvals(shown) => ("Approvals", rinf::serialize(shown)),
        Out::Crop(shown) => ("Crop", rinf::serialize(shown)),
        Out::Link(shown) => ("Link", rinf::serialize(shown)),
        Out::Notifications(shown) => ("Notifications", rinf::serialize(shown)),
        Out::Pairing(shown) => ("Pairing", rinf::serialize(shown)),
        Out::Search(shown) => ("Search", rinf::serialize(shown)),
        Out::ServerAddresses(shown) => ("ServerAddresses", rinf::serialize(shown)),
        Out::Session(shown) => ("Session", rinf::serialize(shown)),
        Out::Timeline(shown) => ("Timeline", rinf::serialize(shown)),
        Out::SessionInfo(shown) => ("SessionInfo", rinf::serialize(shown)),
        Out::Sessions(shown) => ("Sessions", rinf::serialize(shown)),
        Out::Settings(shown) => ("Settings", rinf::serialize(shown)),
        Out::Storage(shown) => ("Storage", rinf::serialize(shown)),
        Out::Usage(shown) => ("Usage", rinf::serialize(shown)),
        Out::UsageLimits(shown) => ("UsageLimits", rinf::serialize(shown)),
        Out::Workdir(shown) => ("Workdir", rinf::serialize(shown)),
        Out::WorkdirText(shown) => ("WorkdirText", rinf::serialize(shown)),
        Out::Worktrees(shown) => ("Worktrees", rinf::serialize(shown)),
        Out::BackgroundService(shown) => ("BackgroundService", rinf::serialize(shown)),
        Out::Probe(_) | Out::Echo(_) => return ("Probe", 0),
    };
    (name, bytes.unwrap().len())
}

/// Where a blob's tool result sits in the log, by the rows' keys.
struct Output {
    /// The first call of its turn, which keys the turn's folded steps.
    steps: u64,
    /// The call it answers, which keys its row.
    call: u64,
}

/// The replica's events: `OTHER_SESSIONS` short sessions in 20 workdirs,
/// then `session`, `length` events long, whose last tool results carry
/// `blobs` as their outputs, and where those results sit. The log numbers
/// the events from 1, in this order.
fn replica(session: SessionId, length: usize, blobs: &[BlobId]) -> (Vec<Event>, Vec<Output>) {
    // The session's creation; its event `n` follows at `created + n`.
    let created_at = 2 * OTHER_SESSIONS as u64 + 1;
    let mut events = Vec::new();
    for n in 0..OTHER_SESSIONS {
        let other = SessionId::new();
        events.push(event(other, created(&format!("/srv/project{}", n % 20))));
        events.push(event(
            other,
            EventKind::AgentMessage {
                parent: None,
                text: MESSAGE.into(),
                full: None,
            },
        ));
    }
    events.push(event(session, created("/srv/work")));
    let mut turns = Turns::default();
    let mut history: Vec<EventKind> = (1..length).map(|n| turns.event(n)).collect();
    // History index `i` is event `i + 1`.
    let results = history
        .iter_mut()
        .enumerate()
        .rev()
        .filter_map(|(i, kind)| match kind {
            EventKind::ToolResult(result) => Some((result, i as u64 + 1)),
            _ => None,
        });
    let mut outputs = Vec::new();
    for ((result, n), &id) in results.zip(blobs) {
        result.output = Some(Full::Blob(BlobRef {
            id,
            size: 10_000_000,
            sha256: ContentHash::of(id.0.as_bytes()),
        }));
        // A turn is eight events, its calls at 1, 3 and 5 (`Turns`).
        outputs.push(Output {
            steps: created_at + n - n % 8 + 1,
            call: created_at + n - 1,
        });
    }
    events.extend(history.into_iter().map(|kind| event(session, kind)));
    (events, outputs)
}

pub(super) fn created(workdir: &str) -> EventKind {
    EventKind::SessionCreated {
        workdir: workdir.into(),
        context_name: "start".into(),
        from: None,
        worktree: None,
    }
}

pub(super) fn event(session_id: SessionId, kind: EventKind) -> Event {
    Event {
        session_id,
        at: chrono::Utc::now(),
        command_id: None,
        context: ContextId::first_of(session_id),
        kind,
    }
}

/// The server's log: each batch follows the last.
struct Log {
    next: u64,
}

impl Log {
    fn batch(&mut self, events: Vec<Event>) -> Request {
        let from = Seq(self.next + 1);
        self.next += events.len() as u64;
        linked(LinkReport::Batch(EventBatch { from, events }))
    }
}

/// The agent's events, a turn every eight: a message, three calls each
/// followed by its result, a message (`skywave-pages`' session_cost probe's).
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
pub(super) fn figures(times: &mut [Duration]) -> String {
    times.sort();
    let median = times[times.len() / 2];
    let slowest = times[times.len() - 1];
    format!("median {median:>9.2?}, max {slowest:>9.2?}")
}

//! What catching up with the server's log costs the worker (perf-09).
//! Probes, not checks: they print and assert nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib catch_up_cost:: -- --ignored --nocapture --test-threads=1
//! ```
//!
//! One thread: two cases at once would time each other.
//!
//! While behind, the link reports twice per pull: the link's state
//! (`CatchingUp`, how far it is), then the batch of up to 500 events, and
//! pulls again only once the batch is stored. Each report is a change of its
//! own, so every open page that follows the replica looks twice. This drives
//! the real [`Worker::answer`](super::Worker::answer) with both, timed until
//! their signals are serialized as rinf does.
//!
//! - `first_sync_cost_*`: the whole log of a replica like the real one
//!   (135k events, 119 MB of JSON, 332 sessions, the longest 4.5 MB) into an
//!   empty replica, with the longest session's page, the session list, both
//!   or nothing open. Beside it, the same batches into a bare [`Store`], for
//!   the database's part.
//! - [`catch_up_cost`]: batches that come to that full replica, by how many
//!   sessions a batch names and how many answered commands the outbox keeps.
//!   One event of each is the longest session's, whose page may be open.

use std::collections::VecDeque;
use std::time::Duration;

use skywave_proto::{
    BlobId, BlobRef, CommandId, ContentHash, Event, EventBatch, EventKind, Full, RunWhen,
    SessionState, ToolCall, ToolDisplay, ToolKind, ToolResult, TurnUsage,
};
use skywave_replica::{
    CallId, DB_FILE, DeviceId, LinkReport, PairedLink, Seq, SessionId, Store, synced_link,
};

use super::Request;
use super::blob_progress_cost::{created, event, figures, timed};
use super::session_list_cost::fill;
use super::tests::{Synced, hello, linked};
use crate::signals::{SessionIntent, SessionsIntent};

/// The real replica measured for 833a81b0.
const EVENTS: usize = 135_000;
const SESSIONS: usize = 332;
/// The longest session's events, which come evenly through the whole log.
const LONGEST: usize = 7_700;
/// The other sessions that run at a time.
const AT_ONCE: usize = 4;
/// Shell commands run, spread evenly over the log, and how many differ: as
/// many as on the maintainer's machine.
const SHELL_RUNS: usize = 356;
const SHELL_COMMANDS: usize = 198;
/// Calls a turn makes, and so its events: on the maintainer's machine a turn
/// ends every 59th event, 2,600 in all.
const CALLS: usize = 27;
const TURN: usize = 2 * CALLS + 5;
/// Events a pull brings, the server's default.
const PULL: usize = 500;

/// Sessions a batch names besides the open one (none: a batch of one event,
/// what a working agent sends once the device is up to date), and answered commands in the
/// outbox (a month on the maintainer's replicas leaves 2,000 to 5,000).
const NAMED: [usize; 5] = [0, 1, 10, 100, SESSIONS - 1];
const OUTBOX: [usize; 2] = [0, 5_000];
/// Batches timed per case, after one that warms up; more of the short ones.
const BATCHES: usize = 8;
const SHORT_BATCHES: usize = 40;

/// The bound a step on the worker holds to.
const BOUND: Duration = Duration::from_millis(250);

const MESSAGE: &str = "I read the module and the tests. The store keeps the \
    queries and the rules decide; the page only asks for a verdict and shows it.\n\n\
    - `store.rs` holds the queries\n- `rules.rs` decides\n- `page.rs` renders\n\n\
    ```rust\nfn due(now: i64, last: i64, every: i64) -> bool {\n    now - last >= every\n}\n```\n\n\
    Next I run the tests and fix what fails, then I check the lints and the \
    formatting before I commit.";

/// The pages open during the catch-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    Nothing,
    List,
    Session,
    Both,
}

#[test]
#[ignore = "timing, not a check: run by hand"]
fn first_sync_cost_nothing_open() {
    first_sync(Open::Nothing);
}

#[test]
#[ignore = "timing, not a check: run by hand"]
fn first_sync_cost_list_open() {
    first_sync(Open::List);
}

#[test]
#[ignore = "timing, not a check: run by hand"]
fn first_sync_cost_session_open() {
    first_sync(Open::Session);
}

#[test]
#[ignore = "timing, not a check: run by hand"]
fn first_sync_cost_both_open() {
    first_sync(Open::Both);
}

#[test]
#[ignore = "timing, not a check: run by hand"]
fn catch_up_cost() {
    let (mut synced, mut link, ids) = caught_up();
    // The open session has one event in every batch, so that its page looks
    // and the session stays as long in every case.
    let (longest, others) = ids.split_first().expect("the replica has sessions");
    let mut open_agent = Agent::on(*longest);
    open_agent.n = 1;
    for outbox in OUTBOX {
        let seam = synced.replica.core.seam();
        fill(&mut synced, &seam, &ids, outbox);
        for open in [Open::Nothing, Open::List, Open::Session] {
            show(&mut synced, open, *longest);
            for named in NAMED {
                let mut agents: Vec<Agent> =
                    others[..named].iter().map(|&id| Agent::on(id)).collect();
                let mut pulls = Vec::new();
                let batches = if named == 0 { SHORT_BATCHES } else { BATCHES };
                for n in 0..=batches {
                    let mut events = vec![open_agent.event()];
                    if named > 0 {
                        events.extend((1..PULL).map(|i| agents[i % named].event()));
                    }
                    let pull = link.pull(&mut synced, events);
                    if n > 0 {
                        pulls.push(pull);
                    }
                }
                println!(
                    "{outbox:>6} answered, {open:<7?} open, {named:>3} other sessions named: {}",
                    Summary::of(&pulls)
                );
            }
            close(&mut synced, open);
        }
    }
}

/// A replica that holds the whole log, the link that brought it, and the
/// log's sessions, the longest first.
pub(super) fn caught_up() -> (Synced, Link, Vec<SessionId>) {
    let mut synced = Synced::new();
    synced.worker.answer(linked(LinkReport::Hello(hello())));
    let mut server = Server::new();
    let mut link = Link { next: 0 };
    while let Some(events) = server.pull() {
        link.pull(&mut synced, events);
    }
    let mut ids = server.ids;
    ids.swap(0, server.longest_at);
    (synced, link, ids)
}

/// The whole log into an empty replica with `open`'s pages open.
fn first_sync(open: Open) {
    let mut synced = Synced::new();
    synced.worker.answer(linked(LinkReport::Hello(hello())));
    let mut server = Server::new();
    let mut link = Link { next: 0 };
    // The session's page can open only once the replica holds the session.
    let first = server.pull().expect("the log is not empty");
    link.pull(&mut synced, first);
    show(&mut synced, open, server.ids[server.longest_at]);
    let mut pulls = Vec::new();
    while let Some(events) = server.pull() {
        pulls.push(link.pull(&mut synced, events));
    }
    let total: Duration = pulls.iter().map(Pull::took).sum();
    let tenth = pulls.len() / 10;
    println!(
        "first sync, {open:<7?} open: {} events, {} pulls, worker busy {total:.1?}\n  \
         first tenth {}\n  last tenth  {}\n  all         {}",
        server.sent,
        pulls.len(),
        Summary::of(&pulls[..tenth]),
        Summary::of(&pulls[pulls.len() - tenth..]),
        Summary::of(&pulls),
    );
}

/// The same log into a [`Store`] alone: JSON, rows and the commit.
#[test]
#[ignore = "timing, not a check: run by hand"]
fn first_sync_cost_store_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut server = Server::new();
    let mut from = 1;
    let mut times = Vec::new();
    while let Some(events) = server.pull() {
        let batch = EventBatch {
            from: Seq(from),
            events,
        };
        from += batch.events.len() as u64;
        let now = chrono::Utc::now();
        let started = std::time::Instant::now();
        store.apply_batch(&batch, now).unwrap();
        times.push(started.elapsed());
    }
    let total: Duration = times.iter().sum();
    let tenth = times.len() / 10;
    let last = times.len() - tenth;
    drop(store);
    let bytes = std::fs::metadata(dir.path().join(DB_FILE)).unwrap().len();
    println!(
        "first sync, the store alone, {} MB: {total:.1?}; first tenth {}; last tenth {}; all {}",
        bytes / 1_000_000,
        figures(&mut times[..tenth].to_vec()),
        figures(&mut times[last..].to_vec()),
        figures(&mut times),
    );
}

fn show(synced: &mut Synced, open: Open, session: SessionId) {
    if matches!(open, Open::List | Open::Both) {
        synced
            .worker
            .answer(Request::Sessions(SessionsIntent::Open {
                epoch: 0,
                visit: 1,
            }));
    }
    // Over the list, as on a phone; both look at every change.
    if matches!(open, Open::Session | Open::Both) {
        synced.worker.answer(Request::Session(SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
            subagent: None,
            hit: None,
        }));
    }
}

fn close(synced: &mut Synced, open: Open) {
    if matches!(open, Open::Session | Open::Both) {
        synced
            .worker
            .answer(Request::Session(SessionIntent::Close { visit: 1 }));
    }
    if matches!(open, Open::List | Open::Both) {
        synced
            .worker
            .answer(Request::Sessions(SessionsIntent::Close { visit: 1 }));
    }
}

/// What one pull cost the worker: the link's state, then the batch.
struct Pull {
    shown: Duration,
    batch: Duration,
}

impl Pull {
    fn took(&self) -> Duration {
        self.shown + self.batch
    }
}

/// The engine's side: reports each pull as the link does.
pub(super) struct Link {
    next: u64,
}

impl Link {
    fn pull(&mut self, synced: &mut Synced, events: Vec<Event>) -> Pull {
        let cursor = Seq(self.next);
        let from = Seq(self.next + 1);
        self.next += events.len() as u64;
        // Always behind: the server's head is past this batch.
        let state: PairedLink = synced_link(cursor, Seq(self.next + 1), 5);
        let (shown, _) = timed(synced, linked(LinkReport::Shown(state)));
        let batch = LinkReport::Batch(EventBatch { from, events });
        let (batch, _) = timed(synced, linked(batch));
        // No engine takes what the core asks.
        synced.requests.try_iter().for_each(drop);
        synced.owner.try_iter().for_each(drop);
        Pull { shown, batch }
    }
}

/// How long pulls took: each report's median and slowest, and how many of
/// the reports held the worker over [`BOUND`].
struct Summary {
    link: String,
    batch: String,
    over: usize,
    pulls: usize,
}

impl Summary {
    fn of(pulls: &[Pull]) -> Summary {
        let mut shown: Vec<Duration> = pulls.iter().map(|pull| pull.shown).collect();
        let mut batch: Vec<Duration> = pulls.iter().map(|pull| pull.batch).collect();
        let over = shown.iter().chain(&batch).filter(|&&t| t > BOUND).count();
        Summary {
            link: figures(&mut shown),
            batch: figures(&mut batch),
            over,
            pulls: pulls.len(),
        }
    }
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Summary {
            link,
            batch,
            over,
            pulls,
        } = self;
        write!(
            f,
            "link {link}; batch {batch}; {over} of {} reports over {BOUND:?}",
            pulls * 2
        )
    }
}

/// The server's log: `SESSIONS` sessions, [`AT_ONCE`] of them running at a
/// time, their events interleaved, and the longest one through all of it.
pub(super) struct Server {
    ids: Vec<SessionId>,
    /// Where the longest session is in `ids`.
    longest_at: usize,
    longest: Agent,
    running: VecDeque<(Agent, usize)>,
    /// The next session to start, by its place in `ids`.
    starts: usize,
    sent: usize,
}

impl Server {
    pub(super) fn new() -> Server {
        let ids: Vec<SessionId> = (0..SESSIONS).map(|_| SessionId::new()).collect();
        let mut server = Server {
            longest: Agent::on(ids[0]),
            longest_at: 0,
            ids,
            running: VecDeque::new(),
            starts: 1,
            sent: 0,
        };
        for _ in 0..AT_ONCE {
            server.start();
        }
        server
    }

    fn start(&mut self) {
        // Rounding leaves a few events after the last session's: it goes on.
        let place = self.starts.min(SESSIONS - 1);
        self.starts += 1;
        let length = (EVENTS - LONGEST) / (SESSIONS - 1);
        self.running.push_back((Agent::on(self.ids[place]), length));
    }

    /// The next [`PULL`] events, or `None` at the log's end.
    pub(super) fn pull(&mut self) -> Option<Vec<Event>> {
        let count = PULL.min(EVENTS - self.sent);
        let events: Vec<Event> = (0..count).map(|_| self.next()).collect();
        (!events.is_empty()).then_some(events)
    }

    fn next(&mut self) -> Event {
        let event = if self.sent % (EVENTS / SHELL_RUNS) == 1 {
            let run = self.sent / (EVENTS / SHELL_RUNS);
            let (agent, _) = self.running.front().expect("sessions run");
            event(agent.session, shell(run % SHELL_COMMANDS))
        } else if self.sent.is_multiple_of(EVENTS / LONGEST) {
            self.longest.event()
        } else {
            let (mut agent, left) = self.running.pop_front().expect("sessions run");
            let event = agent.event();
            if left > 1 {
                self.running.push_back((agent, left - 1));
            } else {
                self.start();
            }
            event
        };
        self.sent += 1;
        event
    }
}

/// Where a turn's last three events are in it.
const MESSAGE_STEP: usize = TURN - 3;
const USAGE_STEP: usize = TURN - 2;
const IDLE_STEP: usize = TURN - 1;

/// One session's events: its creation, then turns of [`TURN`]: the prompt, the
/// turn's start, [`CALLS`] calls each followed by its result, a message, what
/// the turn took and its end. Every other result is too large for the log and
/// names a blob: 31,000 of them, as many as on the maintainer's machine.
pub(super) struct Agent {
    session: SessionId,
    n: usize,
    /// The call the next result answers.
    call: Option<CallId>,
}

impl Agent {
    pub(super) fn on(session: SessionId) -> Agent {
        Agent {
            session,
            n: 0,
            call: None,
        }
    }

    /// The session's next event.
    pub(super) fn event(&mut self) -> Event {
        let n = self.n;
        self.n += 1;
        let Some(step) = n.checked_sub(1).map(|n| n % TURN) else {
            let workdir = format!("/srv/project{}", self.session.0.as_u128() % 20);
            return event(self.session, created(&workdir));
        };
        let kind = match step {
            0 => EventKind::UserMessage {
                device_id: DeviceId::new(),
                text: "Look at the failing sync test and fix the cause, not the test.".into(),
                attachments: Vec::new(),
            },
            1 => EventKind::SessionStateChanged(SessionState::AgentWorking),
            MESSAGE_STEP => EventKind::AgentMessage {
                parent: None,
                text: MESSAGE.into(),
                full: None,
            },
            USAGE_STEP => EventKind::TurnUsage(TurnUsage {
                duration_ms: Some(48_000),
                tokens_in: Some(180_000),
                tokens_out: Some(2_100),
                cost_usd: Some(0.31),
                model: Some("claude-opus".into()),
                context_tokens: Some(61_000),
                context_window: Some(200_000),
                context_compacted: false,
            }),
            IDLE_STEP => EventKind::SessionStateChanged(SessionState::Idle),
            _ if step % 2 == 0 => {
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
                preview: output(n, 8),
                lines: 24,
                output: Some(if step % 4 == 3 {
                    Full::Blob(blob())
                } else {
                    Full::Inline(output(n, 24))
                }),
            }),
        };
        Event {
            // A message is a command's: the replica looks for it among its own.
            command_id: (step == 0).then(CommandId::new),
            ..event(self.session, kind)
        }
    }
}

/// The `n`th command run in a session's shell.
fn shell(n: usize) -> EventKind {
    EventKind::ShellRequested {
        command: format!("cargo test -p crate{n} -- --nocapture 2>&1 | tail -40"),
        when: RunWhen::Always,
        by: DeviceId::new(),
    }
}

/// An output too large for the log.
fn blob() -> BlobRef {
    let id = BlobId::new();
    BlobRef {
        id,
        size: 20_000,
        sha256: ContentHash::of(id.0.as_bytes()),
    }
}

/// `lines` lines of a test run's output.
fn output(n: usize, lines: usize) -> String {
    (0..lines)
        .map(|i| format!("test rules::tests::case_{n}_{i} ... ok, 0.01s elapsed"))
        .collect::<Vec<_>>()
        .join("\n")
}

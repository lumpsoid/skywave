//! What a keystroke and a recall in the composer cost the worker (perf-12). A
//! probe, not a check: it prints and asserts nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib composer_cost -- --ignored --nocapture
//! ```
//!
//! Dart sends the field's text on every keystroke, and the page makes the
//! composer anew for each. In shell mode that takes the prompt's cwd, which
//! folds all the session's events for its shell runs; a recall looks up what
//! was sent and makes the whole page anew.
//!
//! The replica is the size of the real one ([`caught_up`]) with an outbox of
//! [`OUTBOX`] answered commands, and beside its log one session per
//! [`CASES`]. Per case, in message and in shell mode, through the real
//! [`Worker::answer`](super::Worker::answer) until its signals are serialized
//! as rinf does:
//!
//! - `a key`: one more letter; it sends nothing.
//! - `a key that turns Send`: the first letter, or the last one deleted.
//! - `first recall`: looks up the earlier messages or commands; `next recall`
//!   steps through them, and `back` returns to what was being written.
//! - `a key in the picker`: the text searches the shell history.
//!
//! Beside them [`Core::session_composer`](skywave_replica::Core::session_composer)
//! alone, which a key asks for more than once.

use std::time::{Duration, Instant};

use skywave_proto::{CommandId, Event, EventBatch, EventKind, HelloResponse, RunWhen, ShellEnd};
use skywave_replica::{DeviceId, LinkReport, PairedLink, Seq, SessionId};

use super::blob_progress_cost::{event, figures, timed_outs};
use super::catch_up_cost::{Agent, caught_up};
use super::session_list_cost::fill;
use super::tests::{Synced, hello, linked};
use super::{Out, Request, WallClock};
use crate::signals::{SessionIntent, SessionShown, SessionViewKind};

/// Answered commands in the outbox: none, and a month's at most on the
/// maintainer's replicas.
const OUTBOX: [usize; 2] = [0, 5_000];
/// Sessions by their events and the shell commands run in them. On the
/// maintainer's machine no session ran more than 14, most sessions are under
/// 1,000 events and the longest has 17,400. All 356 commands run there, in one
/// session, are the worst it could hold.
const CASES: [(usize, usize); 4] = [(1_000, 14), (7_700, 14), (17_400, 14), (17_400, 356)];
/// The events of a shell run: asked for, started, its output, finished.
const RUN_EVENTS: usize = 4;
/// Events a batch brings.
const PULL: usize = 500;
/// Steps timed per kind, after [`WARM_UP`] that are not.
const STEPS: usize = 20;
const WARM_UP: usize = 3;
/// Rounds of recalls timed, after one that is not: each takes up to 2 s on the
/// phone, and they differ little.
const ROUNDS: usize = 6;

#[test]
#[ignore = "timing, not a check: run by hand"]
fn composer_cost() {
    let (mut synced, _, ids) = caught_up();
    synced.worker.clock = WallClock::WALL;
    // The server runs shells.
    let cursor = synced.replica.core.seam().cursor().unwrap();
    let hello = HelloResponse {
        head: cursor,
        shell: true,
        ..hello()
    };
    synced.worker.answer(linked(LinkReport::Hello(hello)));
    let online = PairedLink::Online { latency_ms: 5 };
    synced.worker.answer(linked(LinkReport::Shown(online)));
    let sessions = CASES.map(|(events, runs)| {
        let session = SessionId::new();
        for batch in session_events(session, events, runs).chunks(PULL) {
            append(&mut synced, batch.to_vec());
        }
        session
    });
    for outbox in OUTBOX {
        let seam = synced.replica.core.seam();
        fill(&mut synced, &seam, &ids, outbox);
        for ((events, runs), session) in CASES.into_iter().zip(sessions) {
            println!("{outbox:>5} answered, {events:>6} events, {runs:>3} shell runs");
            let mut composer = Composer::open(&mut synced, session);
            for view in [SessionViewKind::Chat, SessionViewKind::Shell] {
                measure(&mut composer, view);
            }
            composer.close();
        }
    }
}

fn measure(composer: &mut Composer<'_>, view: SessionViewKind) {
    println!("  {view:?}");
    let session_id = composer.session_id();
    composer.answer(SessionIntent::ShowView { session_id, view });

    let mut alone = Vec::new();
    for n in 0..WARM_UP + STEPS {
        let core = &composer.synced.replica.core;
        let started = Instant::now();
        let view = core.session_composer(composer.session);
        let took = started.elapsed();
        assert!(view.is_some(), "the replica holds the session");
        if n >= WARM_UP {
            alone.push(took);
        }
    }
    println!("    {:<22} {}", "the core's part", figures(&mut alone));

    composer.type_text("c");
    composer.steps("a key", |composer, n| {
        composer.type_text(&format!("c{}", "x".repeat(n + 1)))
    });
    composer.steps("a key that turns Send", |composer, n| {
        composer.type_text(if n % 2 == 0 { "" } else { "c" })
    });

    // Each round browses anew: typing ends the one before.
    let (mut first, mut next, mut back) = (Vec::new(), Vec::new(), Vec::new());
    let mut sent = String::new();
    for n in 0..=ROUNDS {
        composer.type_text(&format!("round {n}"));
        let looked_up = composer.recall(true);
        assert!(composer.browsing, "there is something to recall");
        let stepped = composer.recall(true);
        while composer.browsing {
            let (took, signals) = composer.recall(false);
            if !composer.browsing && n > 0 {
                back.push(took);
                sent = signals;
            }
        }
        if n > 0 {
            first.push(looked_up.0);
            next.push(stepped.0);
        }
    }
    println!("    {:<22} {}", "first recall", figures(&mut first));
    println!("    {:<22} {}", "next recall", figures(&mut next));
    println!("    {:<22} {}, sends [{sent}]", "back", figures(&mut back));

    if view == SessionViewKind::Shell {
        let session_id = composer.session_id();
        composer.answer(SessionIntent::OpenHistorySearch { session_id });
        composer.steps("a key in the picker", |composer, n| {
            composer.type_text(if n % 2 == 0 { "cargo t" } else { "cargo te" })
        });
        let session_id = composer.session_id();
        composer.answer(SessionIntent::CloseHistorySearch { session_id });
    }
}

/// The session page open on `session`, and its composer as Dart holds it.
struct Composer<'a> {
    synced: &'a mut Synced,
    session: SessionId,
    /// What an edit names: the field as last filled.
    rev: u32,
    /// An earlier message or command shows.
    browsing: bool,
}

impl Composer<'_> {
    fn open(synced: &mut Synced, session: SessionId) -> Composer<'_> {
        let mut composer = Composer {
            synced,
            session,
            rev: 0,
            browsing: false,
        };
        composer.answer(SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
            subagent: None,
            hit: None,
        });
        composer
    }

    fn close(mut self) {
        self.answer(SessionIntent::Close { visit: 1 });
    }

    fn session_id(&self) -> String {
        self.session.0.to_string()
    }

    /// Answers `intent`, timed, and takes the composer it sends, if any.
    fn answer(&mut self, intent: SessionIntent) -> (Duration, String) {
        let (took, outs, sent) = timed_outs(self.synced, Request::Session(intent));
        for out in &outs {
            match out {
                Out::Session(SessionShown::Page { composer, .. }) => {
                    self.rev = composer.rev;
                    self.browsing = composer.history_label.is_some();
                }
                Out::Session(SessionShown::Failed { message }) => panic!("{message}"),
                _ => {}
            }
        }
        // No engine takes what the core asks.
        self.synced.requests.try_iter().for_each(drop);
        self.synced.owner.try_iter().for_each(drop);
        (took, sent)
    }

    fn type_text(&mut self, text: &str) -> (Duration, String) {
        self.answer(SessionIntent::DraftEdited {
            session_id: self.session_id(),
            rev: self.rev,
            text: text.into(),
            cursor_utf16: u32::try_from(text.len()).unwrap(),
        })
    }

    fn recall(&mut self, older: bool) -> (Duration, String) {
        let session_id = self.session_id();
        self.answer(SessionIntent::Recall { session_id, older })
    }

    /// Prints what [`STEPS`] of `step` took, and what the last one sent.
    fn steps(&mut self, what: &str, step: impl Fn(&mut Self, usize) -> (Duration, String)) {
        let (mut times, mut sent) = (Vec::new(), String::new());
        for n in 0..WARM_UP + STEPS {
            let (took, signals) = step(self, n);
            if n >= WARM_UP {
                times.push(took);
                sent = signals;
            }
        }
        println!("    {what:<22} {}, sends [{sent}]", figures(&mut times));
    }
}

fn append(synced: &mut Synced, events: Vec<Event>) {
    let cursor = synced.replica.core.seam().cursor().unwrap();
    let from = Seq(cursor.0 + 1);
    let batch = LinkReport::Batch(EventBatch { from, events });
    synced.worker.answer(linked(batch));
    synced.requests.try_iter().for_each(drop);
    synced.owner.try_iter().for_each(drop);
}

/// `session`'s `events`, `runs` shell runs spread evenly among an agent's.
fn session_events(session: SessionId, events: usize, runs: usize) -> Vec<Event> {
    let mut agent = Agent::on(session);
    let agents = events - runs * RUN_EVENTS;
    let mut log = Vec::with_capacity(events);
    for n in 0..agents {
        log.push(agent.event());
        // The runs due by the event after this one, less those due by it.
        let run = n * runs / agents;
        if (n + 1) * runs / agents > run {
            log.extend(shell_run(session, run));
        }
    }
    log
}

/// The `n`th command run in the session's shell, from asked for to finished.
fn shell_run(session: SessionId, n: usize) -> [Event; RUN_EVENTS] {
    let run = CommandId::new();
    let by = DeviceId::new();
    let cwd = "/srv/project1/crates".to_owned();
    let command = format!("cargo test -p crate{n} -- --nocapture 2>&1 | tail -40");
    let tail = format!("test rules::tests::case_{n} ... ok, 0.01s elapsed\n").repeat(5);
    let requested = EventKind::ShellRequested {
        command: command.clone(),
        when: RunWhen::Always,
        by,
    };
    [
        // The run's id is its command's.
        Event {
            command_id: Some(run),
            ..event(session, requested)
        },
        event(
            session,
            EventKind::ShellStarted {
                run,
                cwd: cwd.clone(),
            },
        ),
        event(
            session,
            EventKind::ShellOutput {
                run,
                tail: tail.clone(),
                lines: 5,
                bytes: 280,
            },
        ),
        event(
            session,
            EventKind::ShellFinished {
                run,
                by,
                started_at: Some(chrono::Utc::now()),
                command_line: command,
                end: ShellEnd::Exited { code: 0 },
                cwd: Some(cwd),
                preview: tail,
                lines: 5,
                output: None,
                truncated: false,
            },
        ),
    ]
}

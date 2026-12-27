//! What one change to the replica costs the session list (perf-08). A probe,
//! not a check: it prints and asserts nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib session_list_cost -- --ignored --nocapture
//! ```
//!
//! While the session list is open, every change to the replica builds its
//! screen again ([`SessionsPage::synced`]), most often a working agent's
//! event in a session the list shows. Per row the replica looks up what this
//! device's commands say of the session (the title's rename, `archived`,
//! `deletable`, and again for the worktrees' `removable`), and the outbox
//! keeps every answered command until its session goes. Read whole per row
//! it cost sessions × outbox (perf-08); each list now reads it once
//! (perf-20, D73).
//!
//! This builds a replica of `sessions` sessions in 20 workdirs, each with a
//! first prompt and an answer, and an outbox of `outbox` commands this device
//! sent and the server answered, in the real replica's mix (`MIX`), spread
//! over the sessions. Then, with the list open, it appends one agent message
//! at a time to one session, which adds to its unread count, and times each
//! step the list pays for it apart: the replica's list
//! ([`Core::sessions`]), the worktrees' list ([`Core::worktree_sessions`]),
//! the page's whole `synced` (both of those, the rows, the groups and the
//! comparison with the screen shown), the hub's mapping to
//! `SessionsShown`, and rinf's serializing. Then the same change through
//! the real [`Worker::answer`](super::Worker::answer), with the list open
//! and with nothing open, for what the whole request costs the worker.
//!
//! [`SessionsPage::synced`]: skywave_pages::pages::sessions::SessionsPage::synced
//! [`Core::sessions`]: skywave_replica::Core::sessions
//! [`Core::worktree_sessions`]: skywave_replica::Core::worktree_sessions

use std::time::{Duration, Instant};

use skywave_proto::{CommandResult, Event, EventBatch, EventKind};
use skywave_replica::{
    Action, ContextId, DeviceId, LinkReport, ListKind, RunWhen, Seam, Seq, SessionId,
};

use super::sessions::shown;
use super::tests::{Synced, hello, linked};
use super::{Out, Request};
use crate::signals::SessionsIntent;

/// The replica's sessions (the real one measured for 833a81b0 holds 332).
const SESSIONS: [usize; 3] = [50, 330, 1_000];
/// Answered commands in the outbox. A month on the maintainer's replicas
/// leaves about 2,000 to 5,000.
const OUTBOX: [usize; 3] = [0, 1_000, 10_000];
/// The changes timed per size.
const CHANGES: usize = 10;
/// Workdirs the sessions run in.
const WORKDIRS: usize = 20;

const MESSAGE: &str = "I read the module and the tests.\n\n\
    - `store.rs` holds the queries\n- `rules.rs` decides\n\n\
    Next I run the tests and fix what fails.";

/// The commands the list's scans look for, in the proportions the
/// maintainer's December replica holds them (721 messages, 158 archivings,
/// 134 shell runs of 1,339): out of every 20, 14 messages, 3 archivings and
/// 3 shell runs, round robin over the sessions.
const MIX: [Kind; 20] = {
    use Kind::{Archive, Message, Shell};
    [
        Message, Message, Shell, Message, Archive, Message, Message, Shell, Message, Message,
        Archive, Message, Message, Shell, Message, Message, Archive, Message, Message, Message,
    ]
};

#[derive(Debug, Clone, Copy)]
enum Kind {
    Message,
    Archive,
    Shell,
}

#[test]
#[ignore = "timing, not a check: run by hand"]
fn session_list_cost() {
    for sessions in SESSIONS {
        for outbox in OUTBOX {
            measure(sessions, outbox);
        }
    }
}

fn measure(sessions: usize, outbox: usize) {
    let mut synced = Synced::new();
    synced.worker.answer(linked(LinkReport::Hello(hello())));
    let seam = synced.replica.core.seam();
    let ids: Vec<SessionId> = (0..sessions).map(|_| SessionId::new()).collect();
    let mut log = Log { next: 0 };
    let events: Vec<Event> = ids.iter().flat_map(|&id| session(id)).collect();
    for batch in events.chunks(500) {
        synced.worker.answer(log.batch(batch.to_vec()));
    }
    fill(&mut synced, &seam, &ids, outbox);
    assert_eq!(
        seam.pending_outbox().unwrap().len(),
        0,
        "every command answered"
    );
    synced
        .worker
        .answer(Request::Sessions(SessionsIntent::Open {
            epoch: 0,
            visit: 1,
        }));

    // The agent works in the session at the top of the list.
    let working = ids[ids.len() - 1];
    let mut steps = Steps::default();
    let mut bytes = 0;
    for _ in 0..CHANGES {
        // Written beside the worker, as the engine's own write would be, so
        // the list's steps can be timed one by one.
        seam.apply_events(&log.events(vec![message(working)]))
            .unwrap();
        let now = chrono::Utc::now().timestamp();
        let shared = &synced.worker.shared;
        let core = &shared.core;
        steps.list.push(timed(|| core.sessions(ListKind::Active)).0);
        steps.worktrees.push(timed(|| core.worktree_sessions()).0);
        let (took, screen) = timed(|| {
            synced
                .worker
                .pages
                .sessions
                .synced(core, &shared.preferences, now)
        });
        steps.synced.push(took);
        let screen = screen.expect("the message changes a row");
        let (took, signal) = timed(|| shown(screen));
        steps.mapping.push(took);
        let (took, serialized) = timed(|| rinf::serialize(&signal).unwrap());
        steps.serialize.push(took);
        bytes = serialized.len();
        // The worker sees the change too, and looks with every page; the
        // list's screen is the one shown already, so it sends nothing.
        synced.worker.answer(super::tests::next_request());

        let (took, outs) = timed(|| synced.worker.answer(log.batch(vec![message(working)])));
        assert!(
            outs.iter().any(|out| matches!(out, Out::Sessions(_))),
            "the list follows the change"
        );
        steps.open.push(took);
    }
    synced
        .worker
        .answer(Request::Sessions(SessionsIntent::Close { visit: 1 }));
    for _ in 0..CHANGES {
        let (took, _) = timed(|| synced.worker.answer(log.batch(vec![message(working)])));
        steps.closed.push(took);
    }

    println!(
        "{sessions:>5} sessions, {outbox:>6} answered: SessionsShown {bytes} B\n  \
         list {}\n  worktrees {}\n  synced {}\n  mapping {}\n  serialize {}\n  \
         worker, list open {}\n  worker, nothing open {}",
        figures(&mut steps.list),
        figures(&mut steps.worktrees),
        figures(&mut steps.synced),
        figures(&mut steps.mapping),
        figures(&mut steps.serialize),
        figures(&mut steps.open),
        figures(&mut steps.closed),
    );
}

/// Each step's time, per change.
#[derive(Default)]
struct Steps {
    list: Vec<Duration>,
    worktrees: Vec<Duration>,
    synced: Vec<Duration>,
    mapping: Vec<Duration>,
    serialize: Vec<Duration>,
    open: Vec<Duration>,
    closed: Vec<Duration>,
}

/// Queues `count` commands in [`MIX`] over `sessions` and has the server
/// answer each, as the engine reports it: claimed, then accepted at a seq
/// the replica holds, so each is settled and in the replica. A round queues
/// one command per session before it reads the outbox: the read goes through
/// every row, so one per command would take minutes at 10,000.
pub(super) fn fill(synced: &mut Synced, seam: &Seam, sessions: &[SessionId], count: usize) {
    let numbers: Vec<usize> = (0..count).collect();
    for round in numbers.chunks(sessions.len()) {
        for &n in round {
            let session_id = sessions[n % sessions.len()];
            let action = match MIX[n % MIX.len()] {
                Kind::Message => Action::SendMessage {
                    session_id,
                    text: format!("Run the tests again and fix test {n}."),
                },
                Kind::Archive => Action::SetSessionArchived {
                    session_id,
                    archived: true,
                },
                Kind::Shell => Action::RunShell {
                    session_id,
                    command: format!("cargo test -p crate{n}"),
                    when: RunWhen::Always,
                },
            };
            synced.replica.core.dispatch(action).unwrap();
        }
        let queued = seam.pending_outbox().unwrap();
        assert_eq!(queued.len(), round.len(), "every command of the round");
        for entry in queued {
            let id = entry.command.id;
            assert!(seam.command_sending(id).unwrap());
            seam.command_result(id, &CommandResult::Accepted { seq: Seq(1) })
                .unwrap();
        }
    }
}

/// Runs `step`: how long it took, and what it gave.
fn timed<T>(step: impl FnOnce() -> T) -> (Duration, T) {
    let started = Instant::now();
    let value = step();
    (started.elapsed(), value)
}

/// A session's events: its creation in one of `WORKDIRS`, a first prompt from
/// another device (its default title), and the agent's answer.
fn session(id: SessionId) -> [Event; 3] {
    let workdir = format!("/srv/project{}", id.0.as_u128() % WORKDIRS as u128);
    [
        event(
            id,
            EventKind::SessionCreated {
                workdir,
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        ),
        event(
            id,
            EventKind::UserMessage {
                device_id: DeviceId::new(),
                text: "Look at the failing sync test and fix the cause, not the test.".into(),
                attachments: Vec::new(),
            },
        ),
        message(id),
    ]
}

fn message(id: SessionId) -> Event {
    event(
        id,
        EventKind::AgentMessage {
            parent: None,
            text: MESSAGE.into(),
            full: None,
        },
    )
}

fn event(session_id: SessionId, kind: EventKind) -> Event {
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
    fn events(&mut self, events: Vec<Event>) -> EventBatch {
        let from = Seq(self.next + 1);
        self.next += events.len() as u64;
        EventBatch { from, events }
    }

    fn batch(&mut self, events: Vec<Event>) -> Request {
        linked(LinkReport::Batch(self.events(events)))
    }
}

/// The median and the slowest of `times`.
fn figures(times: &mut [Duration]) -> String {
    times.sort();
    let median = times[times.len() / 2];
    let slowest = times[times.len() - 1];
    format!("median {median:>9.2?}, max {slowest:>9.2?}")
}

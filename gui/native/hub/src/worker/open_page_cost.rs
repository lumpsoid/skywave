//! What each open page costs the worker per change to the replica and per
//! minute passed (perf-11). A probe, not a check: it prints and asserts
//! nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib open_page_cost -- --ignored --nocapture
//! ```
//!
//! While one of these pages is open, a change to the replica, most often a
//! working agent's event, has it build its screen again, whether the change
//! shows on it or not: the usage, worktrees and storage pages at every change,
//! the session info page at those that may be of its session (perf-35).
//! The alerts look at every change too, with no page open.
//!
//! The replica is the size of the real one ([`caught_up`]: 135k events, 332
//! sessions, 2,300 turns) with an outbox of [`OUTBOX`] answered commands, and
//! the info page is on its longest session, with [`SUBAGENTS`] added. Per
//! page, open alone:
//!
//! - `follow`, `synced`: the page's own part of one change, the second until
//!   its signal is serialized as rinf does.
//! - `another's event`, `its own event`, `a minute`: the whole request through
//!   the real [`Worker::answer`](super::Worker::answer), and what it sends.
//!
//! Then the alerts alone, by how many sessions went idle since the app
//! started and still are.

use std::time::{Duration, Instant};

use skywave_proto::{
    BlobId, BlobStorage, BlobUse, CommandId, EventBatch, EventKind, RepoListing, RepoWorktrees,
    SessionState, SessionStorage, ShellRunStorage, StorageReport, ToolCall, ToolDisplay, ToolKind,
    ToolResult, WorktreeEntry, WorktreeList,
};
use skywave_replica::{
    CallId, LinkReport, OwnerRequest, PageAnswer, PairedLink, Request as CoreRequest, Seq,
    SessionId, SyncReport,
};

use super::blob_progress_cost::{event, figures, serialized, timed};
use super::catch_up_cost::caught_up;
use super::session_list_cost::fill;
use super::tests::{Synced, linked, next_request};
use super::{Out, Request, WallClock, alerts, session_info, storage, usage, worktrees};
use crate::signals::{
    SessionInfoIntent, SessionIntent, StorageGroupingView, StorageIntent, UsageGroupingView,
    UsageIntent, UsageSpanView, WorktreesIntent,
};

/// Answered commands in the outbox: none, and a month's at most on the
/// maintainer's replicas.
const OUTBOX: [usize; 2] = [0, 5_000];
/// Subagents the longest session ran, and the calls each made. Guesses.
const SUBAGENTS: usize = 40;
const SUBAGENT_CALLS: usize = 5;
/// Repositories, and the worktrees of each, the main one with them. Guesses:
/// the protocol allows 200 to a repository.
const REPOS: usize = 20;
const WORKTREES: usize = 10;
/// The blobs and shell runs of the server's report: as many as it may list.
const LARGEST: usize = skywave_proto::limits::STORAGE_TOP_MAX;
/// Sessions gone idle since the app started.
const IDLE: [usize; 3] = [0, 10, 331];
/// Changes timed per case, after [`WARM_UP`] that are not.
const CHANGES: usize = 20;
const WARM_UP: usize = 3;

const MESSAGE: &str = "I read the module and the tests. Next I run them and fix what fails.";

/// The page that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Nothing,
    /// Over its session's page, as the app opens it: the core holds the
    /// session's events.
    Info,
    /// With the core elsewhere: each look reads the events from the store.
    InfoAlone,
    /// Every turn, by session.
    Usage,
    Worktrees,
    StorageSessions,
    StorageBlobs,
}

const PAGES: [Page; 7] = [
    Page::Nothing,
    Page::Info,
    Page::InfoAlone,
    Page::Usage,
    Page::Worktrees,
    Page::StorageSessions,
    Page::StorageBlobs,
];

#[test]
#[ignore = "timing, not a check: run by hand"]
fn open_page_cost() {
    let (mut synced, _, ids) = caught_up();
    // The time as the app reads it: the usage page places turns by it.
    synced.worker.clock = WallClock::WALL;
    let online = PairedLink::Online { latency_ms: 5 };
    synced.worker.answer(linked(LinkReport::Shown(online)));
    let longest = ids[0];
    append(&mut synced, longest, subagents());
    all_working(&mut synced, &ids);
    for outbox in OUTBOX {
        let seam = synced.replica.core.seam();
        fill(&mut synced, &seam, &ids, outbox);
        for page in PAGES {
            println!("{outbox:>5} answered, {page:?} open");
            open(&mut synced, page, &ids);
            measure(&mut synced, page, &ids);
            close(&mut synced, page);
        }
        for idle in IDLE {
            alerts_alone(&mut synced, &ids, outbox, idle);
        }
    }
}

fn measure(synced: &mut Synced, page: Page, ids: &[SessionId]) {
    // Each kind in a run of its own: a phone clocks its cores up under load,
    // so what comes between two events would change what they take.
    let (mut follows, mut looks) = (Vec::new(), Vec::new());
    for n in 0..WARM_UP + CHANGES {
        // Written beside the worker, as the engine's own write would be, so
        // that the page's part can be timed by itself.
        let batch = next_batch(synced, ids[1], vec![message()]);
        synced.replica.core.seam().apply_events(&batch).unwrap();
        let (follow, look) = page_alone(synced, page);
        synced.worker.answer(next_request());
        if n >= WARM_UP {
            follows.push(follow);
            looks.push(look);
        }
    }
    if page != Page::Nothing {
        println!(
            "  follow          {}\n  synced          {}",
            figures(&mut follows),
            figures(&mut looks)
        );
    }
    requests(synced, "another's event", |synced| {
        let batch = next_batch(synced, ids[1], vec![message()]);
        linked(LinkReport::Batch(batch))
    });
    if matches!(page, Page::Info | Page::InfoAlone) {
        requests(synced, "its own event", |synced| {
            let batch = next_batch(synced, ids[0], vec![message()]);
            linked(LinkReport::Batch(batch))
        });
    }
    requests(synced, "a minute", |_| Request::Tick);
}

/// Times the worker's answers to [`CHANGES`] of what `next` gives.
fn requests(synced: &mut Synced, what: &str, next: impl Fn(&Synced) -> Request) {
    let (mut times, mut signals) = (Vec::new(), String::new());
    for n in 0..WARM_UP + CHANGES {
        let request = next(synced);
        let (took, sent) = timed(synced, request);
        drain(synced);
        if n >= WARM_UP {
            times.push(took);
            signals = sent;
        }
    }
    println!("  {what:<15} {}, sends [{signals}]", figures(&mut times));
}

/// The page's own part of following a change: its `follow`, then its screen
/// until it is serialized.
fn page_alone(synced: &mut Synced, page: Page) -> (Duration, Duration) {
    let clock = synced.worker.clock.read();
    let (shared, pages) = (&synced.worker.shared, &mut synced.worker.pages);
    let started = Instant::now();
    match page {
        Page::Worktrees => worktrees::follow(shared, &mut pages.worktrees),
        Page::StorageSessions | Page::StorageBlobs => storage::follow(shared, &mut pages.storage),
        // These have none.
        Page::Nothing | Page::Info | Page::InfoAlone | Page::Usage => {}
    }
    let follow = started.elapsed();
    let started = Instant::now();
    let out = match page {
        Page::Nothing => None,
        Page::Info | Page::InfoAlone => {
            session_info::refresh(shared, &mut pages.session_info, clock)
        }
        Page::Usage => usage::refresh(shared, &mut pages.usage, clock),
        Page::Worktrees => worktrees::refresh(shared, &mut pages.worktrees),
        Page::StorageSessions | Page::StorageBlobs => storage::refresh(shared, &mut pages.storage),
    };
    out.as_ref().map(serialized);
    (follow, started.elapsed())
}

/// The alerts' part of a change, with `idle` sessions gone idle.
fn alerts_alone(synced: &mut Synced, ids: &[SessionId], outbox: usize, idle: usize) {
    all_working(synced, ids);
    let done = ids[1..=idle].iter();
    let events = done
        .map(|&id| event(id, EventKind::SessionStateChanged(SessionState::Idle)))
        .collect();
    let batch = next_batch_of(synced, events);
    synced.worker.answer(linked(LinkReport::Batch(batch)));
    drain(synced);
    let mut times = Vec::new();
    for n in 0..WARM_UP + CHANGES {
        let worker = &mut synced.worker;
        let started = Instant::now();
        let outs = alerts::synced(&worker.shared, &mut worker.alerts);
        let took = started.elapsed();
        assert_eq!(outs, [], "posted when they went idle");
        if n >= WARM_UP {
            times.push(took);
        }
    }
    println!(
        "{outbox:>5} answered, the alerts, {idle:>3} idle: {}",
        figures(&mut times)
    );
    all_working(synced, ids);
}

fn open(synced: &mut Synced, page: Page, ids: &[SessionId]) {
    let info = SessionInfoIntent::Open {
        epoch: 0,
        visit: 1,
        session_id: ids[0].0.to_string(),
    };
    drain(synced);
    match page {
        Page::Nothing => {}
        Page::Info => {
            synced.worker.answer(Request::Session(SessionIntent::Open {
                epoch: 0,
                visit: 1,
                session_id: ids[0].0.to_string(),
                subagent: None,
                hit: None,
            }));
            let cover = SessionIntent::Cover { visit: 1 };
            synced.worker.answer(Request::Session(cover));
            synced.worker.answer(Request::SessionInfo(info));
        }
        Page::InfoAlone => {
            synced.worker.answer(Request::SessionInfo(info));
        }
        Page::Usage => {
            for intent in [
                UsageIntent::Open { epoch: 0, visit: 1 },
                UsageIntent::PickSpan {
                    span: UsageSpanView::All,
                },
                UsageIntent::PickGrouping {
                    grouping: UsageGroupingView::Session,
                },
            ] {
                synced.worker.answer(Request::Usage(intent));
            }
        }
        Page::Worktrees => {
            let open = WorktreesIntent::Open { epoch: 0, visit: 1 };
            synced.worker.answer(Request::Worktrees(open));
            let req = asked(synced, |request| match request {
                CoreRequest::Worktrees { req } => Some(req),
                _ => None,
            });
            answered(synced, req, PageAnswer::Worktrees(Ok(worktree_list())));
        }
        Page::StorageSessions => open_storage(synced, StorageGroupingView::Sessions, ids),
        Page::StorageBlobs => open_storage(synced, StorageGroupingView::Blobs, ids),
    }
    drain(synced);
}

fn close(synced: &mut Synced, page: Page) {
    let visit = 1;
    match page {
        Page::Nothing => {}
        Page::Info | Page::InfoAlone => {
            let close = SessionInfoIntent::Close { visit };
            synced.worker.answer(Request::SessionInfo(close));
        }
        Page::Usage => {
            synced
                .worker
                .answer(Request::Usage(UsageIntent::Close { visit }));
        }
        Page::Worktrees => {
            let close = WorktreesIntent::Close { visit };
            synced.worker.answer(Request::Worktrees(close));
        }
        Page::StorageSessions | Page::StorageBlobs => {
            let close = StorageIntent::Close { visit };
            synced.worker.answer(Request::Storage(close));
        }
    }
    // Under the info page. The core goes back to the list.
    if page == Page::Info {
        synced
            .worker
            .answer(Request::Session(SessionIntent::Close { visit }));
    }
}

/// Opens the storage page on `grouping` with both reports: this device's read
/// step by step, and the server's.
fn open_storage(synced: &mut Synced, grouping: StorageGroupingView, ids: &[SessionId]) {
    let open = StorageIntent::Open { epoch: 0, visit: 1 };
    synced.worker.answer(Request::Storage(open));
    while let Some(step) = synced
        .owner
        .try_iter()
        .find(|request| matches!(request, OwnerRequest::DeviceStorage { .. }))
    {
        synced.worker.answer(Request::Owner(step));
    }
    let req = asked(synced, |request| match request {
        CoreRequest::Storage { req } => Some(req),
        _ => None,
    });
    answered(synced, req, PageAnswer::Storage(Ok(storage_report(ids))));
    let pick = StorageIntent::PickGrouping { grouping };
    synced.worker.answer(Request::Storage(pick));
}

/// The request `wanted` picks from what the core asked of the engine.
fn asked(synced: &Synced, wanted: impl Fn(CoreRequest) -> Option<u64>) -> u64 {
    let mut requests = synced.requests.try_iter();
    requests.find_map(wanted).expect("the page asked")
}

fn answered(synced: &mut Synced, req: u64, answer: PageAnswer) {
    let outs = synced
        .worker
        .answer(Request::Sync(SyncReport::Answer { req, answer }));
    let shown = |out: &Out| matches!(out, Out::Worktrees(_) | Out::Storage(_));
    assert!(outs.iter().any(shown), "the page takes its answer");
}

/// No engine takes what the core asks.
fn drain(synced: &Synced) {
    synced.requests.try_iter().for_each(drop);
    synced.owner.try_iter().for_each(drop);
}

/// The log's next batch: `kinds` in `session`.
fn next_batch(synced: &Synced, session: SessionId, kinds: Vec<EventKind>) -> EventBatch {
    let events = kinds.into_iter().map(|kind| event(session, kind)).collect();
    next_batch_of(synced, events)
}

fn next_batch_of(synced: &Synced, events: Vec<skywave_proto::Event>) -> EventBatch {
    let cursor = synced.replica.core.seam().cursor().unwrap();
    EventBatch {
        from: Seq(cursor.0 + 1),
        events,
    }
}

fn append(synced: &mut Synced, session: SessionId, kinds: Vec<EventKind>) {
    let batch = next_batch(synced, session, kinds);
    synced.worker.answer(linked(LinkReport::Batch(batch)));
}

/// Every session's agent works, so none is idle.
fn all_working(synced: &mut Synced, ids: &[SessionId]) {
    let working = EventKind::SessionStateChanged(SessionState::AgentWorking);
    let events = ids.iter().map(|&id| event(id, working.clone())).collect();
    let batch = next_batch_of(synced, events);
    synced.worker.answer(linked(LinkReport::Batch(batch)));
    drain(synced);
}

fn message() -> EventKind {
    EventKind::AgentMessage {
        parent: None,
        text: MESSAGE.into(),
        full: None,
    }
}

/// [`SUBAGENTS`] subagents, each done after its own calls.
fn subagents() -> Vec<EventKind> {
    let call = |id, parent, name: &str, kind, title: String| {
        EventKind::ToolCall(ToolCall {
            call: Some(id),
            parent,
            name: name.into(),
            display: ToolDisplay {
                kind,
                title,
                detail: Some("Explore".into()),
                body: None,
            },
            input: None,
        })
    };
    let result = |id| {
        EventKind::ToolResult(ToolResult {
            call: Some(id),
            is_error: false,
            status: None,
            preview: "Found it in the store.".into(),
            lines: 1,
            output: None,
        })
    };
    let mut kinds = Vec::new();
    for n in 0..SUBAGENTS {
        let id = CallId::new();
        let title = format!("Find who calls rule {n}");
        kinds.push(call(id, None, "Agent", ToolKind::Subagent, title));
        for own in 0..SUBAGENT_CALLS {
            let inner = CallId::new();
            let title = format!("grep -rn rule_{n}_{own} src");
            kinds.push(call(inner, Some(id), "Bash", ToolKind::Shell, title));
            kinds.push(result(inner));
        }
        kinds.push(result(id));
    }
    kinds
}

/// The main working trees are the directories the log's sessions run in.
fn worktree_list() -> WorktreeList {
    let entry = |repo: &str, n: usize| {
        let main = n == 0;
        WorktreeEntry {
            path: if main {
                repo.to_owned()
            } else {
                format!("{repo}.worktrees/feat-{n}")
            },
            branch: Some(if main {
                "main".into()
            } else {
                format!("feat-{n}")
            }),
            head: None,
            main,
            missing: false,
            dirty: Some(!main),
            merged: main,
        }
    };
    let repos = (0..REPOS).map(|n| {
        let repo = format!("/srv/project{n}");
        let worktrees = (0..WORKTREES).map(|n| entry(&repo, n)).collect();
        RepoWorktrees {
            repo,
            listing: RepoListing::Worktrees {
                worktrees,
                more: false,
            },
        }
    });
    WorktreeList {
        at: chrono::Utc::now(),
        repos: repos.collect(),
    }
}

/// Every session, and the largest blobs and shell runs, spread over them.
fn storage_report(ids: &[SessionId]) -> StorageReport {
    let sessions = ids.iter().map(|&session| SessionStorage {
        session,
        events: 400,
        event_bytes: 350_000,
        blobs: 90,
        blob_bytes: 1_800_000,
    });
    let largest = ids.iter().cycle().take(LARGEST).enumerate();
    StorageReport {
        database: 180_000_000,
        reclaimable: 4_096,
        event_blobs: 600_000_000,
        workdir_blobs: 5_000_000,
        shell_running: 0,
        log_file: Some(1_000_000),
        free: Some(50_000_000_000),
        min_free: 1_000_000_000,
        sessions: sessions.collect(),
        blobs: largest
            .clone()
            .map(|(n, &session)| BlobStorage {
                id: BlobId::new(),
                size: 9_000_000 - n as u64,
                session,
                seq: Seq(n as u64 + 1),
                holds: BlobUse::ToolOutput,
            })
            .collect(),
        shell_runs: largest
            .map(|(n, &session)| ShellRunStorage {
                run: CommandId::new(),
                session,
                command_line: format!("cargo test -p crate{n}"),
                event_bytes: 60_000,
                output: 2_000_000,
                output_blob: Some(BlobId::new()),
            })
            .collect(),
    }
}

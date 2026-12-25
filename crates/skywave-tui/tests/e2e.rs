//! The TUI end to end: a real `skywaved` (HTTPS API plus supervisor with the
//! scripted fake agent) in-process on 127.0.0.1 over real TLS, real cores
//! with their sync engines, and the TUI's `App` driven by key events, with
//! every check made on rendered frames (ratatui's `TestBackend`). Covers
//! conversing, approving, interrupting, composing offline, a drop while the
//! agent works, and a blob opened on demand. The link runs through
//! `skywave_testkit::LinkProxy` where a test takes it down.
//!
//! Waits are bounded and driven by the core's snapshots; nothing relies on a
//! fixed sleep.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "an integration test: a failed step fails the test"
)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::json;
use skywave_proto::{
    Event, EventKind, Question, QuestionAnswer, QuestionOption, Seq, SessionState,
};
use skywave_replica::{Backoff, Link, Screen, Store};
use skywave_replica_https::{HttpsConnector, TransportConfig};
use skywave_sync::{EngineConfig, Jitter};
use skywave_testkit::{LinkProfile, LinkProxy, seed};
use skywave_tui::{App, Client, ClientEvent, Snapshot, ui};
use skywaved::agent::fake::{FakeAgent, FakeScript, Gate, Step};
use skywaved::identity::ServerIdentity;
use skywaved::pairing;
use skywaved::server::Server;
use skywaved::{EventLog, Storage, Supervisor, SupervisorConfig, SupervisorHandle};
use tempfile::TempDir;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

/// Upper bound for any wait; a passing test never gets near it.
const SOON: Duration = Duration::from_secs(20);

// ---- server -----------------------------------------------------------------

/// `skywaved` in-process: API server plus supervisor with the fake agent.
struct Daemon {
    tmp: TempDir,
    storage: Storage,
    identity: Arc<ServerIdentity>,
    log: EventLog,
    addr: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<skywaved::Result<()>>,
    _supervisor: SupervisorHandle,
}

impl Daemon {
    async fn start(script: FakeScript) -> Daemon {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("root/project")).unwrap();
        let data = tmp.path().join("server");
        let storage = Storage::open(&data).unwrap();
        let identity = Arc::new(
            ServerIdentity::bootstrap(&storage.dir, &["localhost".into(), "127.0.0.1".into()])
                .unwrap(),
        );
        let log = EventLog::open(&storage.db, vec![tmp.path().join("root")]).unwrap();
        let server = Server::bind(
            "127.0.0.1:0".parse().unwrap(),
            &storage.dir,
            identity.clone(),
            log.clone(),
        )
        .await
        .unwrap();
        let addr = server.local_addr();
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(server.serve(async {
            let _ = stopped.await;
        }));
        let supervisor = Supervisor::start(
            FakeAgent::new(script),
            &data,
            log.clone(),
            SupervisorConfig::default(),
        )
        .await
        .unwrap();
        Daemon {
            tmp,
            storage,
            identity,
            log,
            addr,
            stop: Some(stop),
            task,
            _supervisor: supervisor,
        }
    }

    fn workdir(&self) -> String {
        self.tmp.path().join("root/project").display().to_string()
    }

    /// The whole log, seq 1 first.
    fn events(&self) -> Vec<Event> {
        self.log
            .read(&self.storage.db, Seq::ZERO, 5000)
            .unwrap()
            .events
    }

    /// What `skywaved pair` prints: a fresh code and the CA fingerprint.
    fn pairing(&self) -> (String, String) {
        let code = pairing::issue_code(self.storage.db.conn(), Utc::now(), pairing::DEFAULT_TTL)
            .unwrap()
            .code;
        (code.to_string(), self.identity.ca_fingerprint().to_string())
    }

    /// Waits until the log satisfies `done`.
    async fn wait_log(&self, what: &str, done: impl Fn(&[Event]) -> bool) {
        let mut head = self.log.subscribe();
        tokio::time::timeout(SOON, async {
            loop {
                head.borrow_and_update();
                if done(&self.events()) {
                    return;
                }
                head.changed().await.unwrap();
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for the log: {what}"));
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.task.abort();
    }
}

// ---- the TUI ----------------------------------------------------------------

/// A core with its engine and the TUI's `App` over it, as `run` wires them,
/// minus the terminal.
struct Tui {
    dir: TempDir,
    client: Client,
    /// What the threads beside the core said, as `run` hears it.
    events: mpsc::UnboundedReceiver<ClientEvent>,
    /// What [`Core::changes`](skywave_replica::Core::changes) said when the
    /// app last read the core.
    changes: u64,
    app: App,
}

impl Tui {
    fn open() -> Tui {
        Tui::open_as("tui test")
    }

    /// A head whose device pairs as `name`.
    fn open_as(name: &str) -> Tui {
        let dir = tempfile::tempdir().unwrap();
        let config = EngineConfig {
            device_name: Some(name.into()),
            ..config()
        };
        let (sent, beside) = std::sync::mpsc::channel();
        let client = Client::open(dir.path(), https(), config, sent).unwrap();
        // On a thread of its own, as in `run`; it ends with the client.
        let (tx, events) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for event in beside {
                if tx.send(event).is_err() {
                    return;
                }
            }
        });
        let core = client.core();
        let changes = core.changes();
        let app = App::new(Snapshot::read(core));
        let mut tui = Tui {
            dir,
            client,
            events,
            changes,
            app,
        };
        tui.refresh();
        tui
    }

    /// Hears what the threads beside the core said so far, then reads the
    /// core if it changed, as the event loop does after each message.
    fn refresh(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.heard(event);
        }
        skywave_tui::refresh(&mut self.app, self.client.core(), &mut self.changes);
    }

    fn heard(&self, event: ClientEvent) {
        match event {
            ClientEvent::Synced => {}
            ClientEvent::Failed(message) => panic!("the client failed: {message}"),
        }
    }

    /// A key press; its action goes to the core, as the event loop does.
    fn key_event(&mut self, key: KeyEvent) {
        self.refresh();
        skywave_tui::handle_key(&mut self.app, self.client.core_mut(), key);
        self.refresh();
    }

    fn key(&mut self, code: KeyCode) {
        self.key_event(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c));
        }
    }

    /// Types `text` into the composer and sends it.
    fn send(&mut self, text: &str) {
        self.type_text(text);
        self.key(KeyCode::Enter);
    }

    fn screen(&self) -> String {
        let mut terminal = Terminal::new(TestBackend::new(110, 32)).unwrap();
        terminal.draw(|frame| ui::render(frame, &self.app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                out.push_str(buffer[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    /// Waits until the rendered frame satisfies `done`, re-rendering on
    /// every snapshot.
    async fn wait(&mut self, what: &str, done: impl Fn(&App, &str) -> bool) -> String {
        let deadline = tokio::time::Instant::now() + SOON;
        loop {
            self.refresh();
            let screen = self.screen();
            if done(&self.app, &screen) {
                return screen;
            }
            match tokio::time::timeout_at(deadline, self.events.recv()).await {
                Ok(Some(event)) => self.heard(event),
                Ok(None) => panic!("core gone"),
                Err(_) => panic!("timed out waiting for {what}; screen:\n{screen}"),
            }
        }
    }

    async fn wait_for(&mut self, needle: &str) -> String {
        self.wait(needle, |_, screen| screen.contains(needle)).await
    }

    /// F2 through the pairing form, connecting through `address`.
    async fn pair(&mut self, daemon: &Daemon, address: &str) {
        let (code, fingerprint) = daemon.pairing();
        self.type_text(address);
        self.key(KeyCode::Tab);
        self.type_text(&code);
        self.key(KeyCode::Tab);
        self.type_text(&fingerprint);
        self.key(KeyCode::Enter);
        self.wait("paired and online", |app, _| {
            matches!(app.view().screen, Screen::SessionList(_))
                && matches!(app.view().link, Link::Online { .. })
        })
        .await;
    }

    /// F4 through the new-session prompt; the session opens once it is created.
    async fn create_session(&mut self, daemon: &Daemon) {
        self.key(KeyCode::Char('n'));
        self.type_text(&daemon.workdir());
        self.key(KeyCode::Enter);
        self.wait_for("agent idle").await;
    }

    /// Opens the first session once it is in the list.
    async fn open_session(&mut self) {
        self.wait_for("[idle]").await;
        self.key(KeyCode::Enter);
        self.wait_for("agent idle").await;
    }
}

/// Fast retries, short long-polls, small batches.
fn config() -> EngineConfig {
    EngineConfig {
        wait_secs: 1,
        limit: Some(7),
        backoff: Backoff {
            base: Duration::from_millis(20),
            cap: Duration::from_millis(200),
        },
        jitter: Jitter::random(),
        device_name: Some("tui test".into()),
        ..EngineConfig::default()
    }
}

/// The real way to a server, with short timeouts.
fn https() -> HttpsConnector {
    HttpsConnector::new(TransportConfig {
        connect_timeout: SOON,
        request_timeout: SOON,
        ..TransportConfig::default()
    })
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

/// A tool output well over the 4 KiB blob threshold: 400 numbered lines.
fn listing() -> String {
    (0..400).map(|i| format!("file-{i:03}.txt\n")).collect()
}

fn lines_with(screen: &str, needle: &str) -> usize {
    screen.lines().filter(|l| l.contains(needle)).count()
}

fn line_with<'a>(screen: &'a str, needle: &str) -> &'a str {
    screen
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} not on screen:\n{screen}"))
}

/// The approval prompt's row for the fake agent's `write` of `a.txt`.
const PROMPT: &str = "││? write a.txt";

/// The timeline has a standalone `write` approval of `a.txt` in `state`.
fn write_approval(screen: &str, state: &str) -> bool {
    screen
        .lines()
        .any(|l| l.contains("? write a.txt") && l.contains(state))
}

/// The agent said `text` and the turn is over.
fn turn_done(events: &[Event], text: &str) -> bool {
    let said = events
        .iter()
        .any(|e| matches!(&e.kind, EventKind::AgentMessage { text: t, .. } if t == text));
    let idle = events
        .last()
        .is_some_and(|e| matches!(e.kind, EventKind::SessionStateChanged(SessionState::Idle)));
    said && idle
}

// ---- flows ------------------------------------------------------------------

/// F5: a message goes out; agent text and a tool call arrive; the call and
/// its result are one block whose large output shows as a preview with its
/// blob not downloaded (OnDemand).
#[tokio::test(flavor = "multi_thread")]
async fn f5_converse() {
    let daemon = Daemon::start(FakeScript::new().turn([
        Step::text("Listing files"),
        Step::tool_call("shell", json!({ "command": "ls" })).call("c1"),
        Step::tool_result(listing()).call("c1"),
    ]))
    .await;
    let mut tui = Tui::open();
    tui.pair(&daemon, &daemon.addr.to_string()).await;
    tui.create_session(&daemon).await;

    tui.send("hello agent");
    let screen = tui
        .wait("the turn", |_, s| {
            s.contains("│ file-000.txt") && s.contains("agent idle")
        })
        .await;
    assert!(screen.contains("you [accepted]: hello agent"), "{screen}");
    assert!(screen.contains("agent: Listing files"), "{screen}");
    // Done: the state shows its duration, no "no result".
    let head = line_with(&screen, "• shell ls");
    assert!(
        head.trim_end_matches('│').trim_end().ends_with('s'),
        "{head}"
    );
    assert!(
        !screen.contains("↳ result"),
        "folded into the call: {screen}"
    );
    let more = line_with(&screen, "│ … +392 lines");
    assert!(more.contains("full 5.1 KiB · not downloaded"), "{more}");
    assert!(screen.contains("│ file-007.txt"), "{screen}");
    assert!(
        !screen.contains("file-008.txt"),
        "only the preview: {screen}"
    );
}

/// A question the agent asks with options: `a` opens the picker; one
/// option picked with Enter, two with Space and the user's own text
/// beside them, and a decline with `x`. Each answer reaches the agent as
/// picked.
#[tokio::test(flavor = "multi_thread")]
async fn f6_questions() {
    let option = |label: &str, description: &str| QuestionOption {
        label: label.into(),
        description: description.into(),
        preview: None,
    };
    let bread = Question {
        header: "Bread".into(),
        text: "Which bread for tomorrow?".into(),
        options: vec![option("Rye", "dense"), option("Spelt", "nutty")],
        multi_select: false,
    };
    let toppings = Question {
        header: "Toppings".into(),
        text: "Which toppings?".into(),
        options: vec![option("Seeds", ""), option("Oats", ""), option("Salt", "")],
        multi_select: true,
    };
    let ask = |request: &str, question: &Question| {
        Step::question(request, vec![question.clone()])
            .on_approve([Step::text("noted")])
            .on_deny([Step::text("no answer then")])
    };
    let daemon = Daemon::start(
        FakeScript::new()
            .turn([ask("q-1", &bread)])
            .turn([ask("q-2", &toppings)])
            .turn([ask("q-3", &bread)]),
    )
    .await;
    let mut tui = Tui::open();
    tui.pair(&daemon, &daemon.addr.to_string()).await;
    tui.create_session(&daemon).await;
    let answered = |events: &[Event]| -> Vec<Vec<QuestionAnswer>> {
        events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::QuestionAnswered { answers, .. } => Some(answers.clone()),
                _ => None,
            })
            .collect()
    };

    // One of two: the second, with Enter.
    tui.send("bake");
    let screen = tui.wait_for("Bread · Which bread for tomorrow?").await;
    assert!(
        screen.contains("one of: Rye / Spelt · or your own"),
        "{screen}"
    );
    assert!(
        screen.contains("Esc, then a answer · x decline"),
        "{screen}"
    );
    tui.key(KeyCode::Esc);
    tui.key(KeyCode::Char('a'));
    let screen = tui.wait_for("( ) Spelt  nutty").await;
    assert!(screen.contains("Question · Bread"), "{screen}");
    tui.key(KeyCode::Down);
    tui.key(KeyCode::Enter);
    tui.wait("answered", |_, s| s.contains("agent: noted"))
        .await;
    daemon
        .wait_log("the answer", |events| !answered(events).is_empty())
        .await;
    assert_eq!(
        answered(&daemon.events()),
        [vec![QuestionAnswer {
            picked: vec![1],
            other: None,
        }]]
    );

    // Any of three: two toggled, and text of the user's own beside them.
    tui.key(KeyCode::Char('i'));
    tui.send("top it");
    tui.wait_for("Toppings · Which toppings?").await;
    tui.key(KeyCode::Esc);
    tui.key(KeyCode::Char('a'));
    tui.wait_for("[ ] Seeds").await;
    tui.key(KeyCode::Char(' '));
    tui.key(KeyCode::Down);
    tui.key(KeyCode::Down);
    tui.key(KeyCode::Char(' '));
    tui.key(KeyCode::Down);
    tui.type_text("a little honey");
    let screen = tui.wait_for("[x] Other: a little honey").await;
    assert!(screen.contains("[x] Seeds"), "{screen}");
    assert!(screen.contains("[ ] Oats"), "{screen}");
    tui.key(KeyCode::Enter);
    tui.wait("answered", |_, s| s.matches("agent: noted").count() == 2)
        .await;
    daemon
        .wait_log("the second answer", |events| answered(events).len() == 2)
        .await;
    assert_eq!(
        answered(&daemon.events())[1],
        [QuestionAnswer {
            picked: vec![0, 2],
            other: Some("a little honey".into()),
        }]
    );

    // Declined.
    tui.key(KeyCode::Char('i'));
    tui.send("once more");
    tui.wait_for("Bread · Which bread for tomorrow?").await;
    tui.key(KeyCode::Esc);
    tui.key(KeyCode::Char('x'));
    tui.wait("declined", |_, s| s.contains("agent: no answer then"))
        .await;
    assert_eq!(answered(&daemon.events()).len(), 2);
}

/// F6: approve and deny from the TUI; an answer from a second device shows
/// there as "on device …" with the controls gone, on both devices.
#[tokio::test(flavor = "multi_thread")]
async fn f6_approvals() {
    let approval = |request: &str| {
        Step::approval(request, "write", json!({ "path": "a.txt", "text": "hi" }))
            .on_approve([Step::text("written")])
            .on_deny([Step::text("not writing")])
    };
    let daemon = Daemon::start(
        FakeScript::new()
            .turn([approval("req-1")])
            .turn([approval("req-2")])
            .turn([approval("req-3")]),
    )
    .await;
    let address = daemon.addr.to_string();
    let mut a = Tui::open_as("laptop");
    a.pair(&daemon, &address).await;
    let mut b = Tui::open_as("phone");
    b.pair(&daemon, &address).await;
    a.create_session(&daemon).await;
    b.open_session().await;

    // Approve here; the other device sees who answered.
    a.send("one");
    // The prompt names the call, as the timeline does.
    let screen = a.wait_for(PROMPT).await;
    b.wait_for(PROMPT).await;
    // The title leaves the text out: the prompt points at the whole input,
    // and `v` opens it in the timeline without downloading it.
    assert!(screen.contains("full input "), "{screen}");
    assert!(screen.contains(" · v to see it"), "{screen}");
    a.key(KeyCode::Esc);
    a.key(KeyCode::Char('v'));
    a.wait("revealed", |_, s| {
        s.lines()
            .any(|l| l.contains(">       ? write a.txt") && l.contains("needs approval"))
            && s.contains("│ not downloaded · 37 B · press d to download")
    })
    .await;
    a.key(KeyCode::Char('a'));
    let screen = a
        .wait("approved", |_, s| {
            write_approval(s, "approved here") && s.contains("agent: written")
        })
        .await;
    assert!(!screen.contains("Approval needed"), "{screen}");
    // By the name it paired with.
    let on_a = "approved on laptop";
    let screen = b.wait(on_a, |_, s| write_approval(s, on_a)).await;
    assert!(!screen.contains("a approve"), "{screen}");

    // Deny here.
    a.key(KeyCode::Char('i'));
    a.send("two");
    a.wait("the second prompt", |_, s| {
        s.contains("Approval needed") && s.contains("Esc, then a approve")
    })
    .await;
    a.key(KeyCode::Esc);
    a.key(KeyCode::Char('x'));
    a.wait("denied", |_, s| {
        write_approval(s, "denied here") && s.contains("agent: not writing")
    })
    .await;

    // Answered on the other device: controls go, "on device …" shows.
    a.key(KeyCode::Char('i'));
    a.send("three");
    b.wait_for("Approval needed").await;
    a.wait_for("Approval needed").await;
    b.key(KeyCode::Esc);
    b.key(KeyCode::Char('a'));
    let on_b = "approved on phone";
    let screen = a
        .wait("resolved elsewhere", |_, s| {
            write_approval(s, on_b)
                && !s.contains("Approval needed")
                && lines_with(s, "agent: written") == 2
        })
        .await;
    assert!(!screen.contains("a approve"), "{screen}");
    assert_eq!(lines_with(&screen, "agent: written"), 2, "{screen}");
}

/// F7: Ctrl-X stops a hanging turn; the timeline says so and the session is
/// idle again.
#[tokio::test(flavor = "multi_thread")]
async fn f7_interrupt() {
    let daemon =
        Daemon::start(FakeScript::new().turn([Step::text("working on it"), Step::Hang])).await;
    let mut tui = Tui::open();
    tui.pair(&daemon, &daemon.addr.to_string()).await;
    tui.create_session(&daemon).await;

    tui.send("go");
    tui.wait("the agent at work", |_, s| {
        s.contains("agent: working on it") && s.contains("agent working")
    })
    .await;
    tui.key_event(ctrl('x'));
    let screen = tui
        .wait("the interrupt", |_, s| {
            s.contains("interrupted · the agent stopped its turn") && s.contains("agent idle")
        })
        .await;
    assert!(!screen.contains("interrupt failed"), "{screen}");
}

/// F8: a message composed while the server is unreachable shows `queued`
/// right away and `accepted` after the reconnect; the log has one copy.
#[tokio::test(flavor = "multi_thread")]
async fn f8_offline_compose() {
    let daemon = Daemon::start(FakeScript::new()).await;
    let proxy = LinkProxy::start(daemon.addr, LinkProfile::clean(), seed()).await;
    let mut tui = Tui::open();
    tui.pair(&daemon, &proxy.address()).await;
    tui.create_session(&daemon).await;

    proxy.down();
    tui.wait("offline", |app, _| {
        matches!(app.view().link, Link::Reconnecting { .. })
    })
    .await;
    tui.send("sent while offline");
    let screen = tui.screen();
    assert!(
        screen.contains("you [queued]: sent while offline"),
        "{screen}"
    );
    // The banner counts it (and possibly the session's creation, whose
    // result the cut may have swallowed; it is resent).
    assert!(
        screen.lines().next().unwrap().contains(" queued"),
        "banner: {screen}"
    );
    assert!(
        screen.contains("offline, sends when back online"),
        "{screen}"
    );

    proxy.up();
    let screen = tui
        .wait("delivered and answered", |_, s| {
            s.contains("you [accepted]: sent while offline")
                && s.contains("agent: echo: sent while offline")
        })
        .await;
    assert_eq!(lines_with(&screen, "you ["), 1, "one copy: {screen}");
    let copies = daemon
        .events()
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::UserMessage { text, .. } if text == "sent while offline"))
        .count();
    assert_eq!(copies, 1, "exactly one copy in the log");
}

/// F9: the link dies while the agent works; after reconnecting the
/// timeline catches up from the cursor, complete, nothing doubled.
#[tokio::test(flavor = "multi_thread")]
async fn f9_drop_mid_stream() {
    let gate = Gate::new();
    let daemon = Daemon::start(FakeScript::new().turn([
        Step::text("part one"),
        Step::Wait(gate.clone()),
        Step::text("part two"),
        Step::tool_call("shell", json!({ "command": "ls" })),
        Step::tool_result(listing()),
        Step::text("part three"),
    ]))
    .await;
    let proxy = LinkProxy::start(daemon.addr, LinkProfile::clean(), seed()).await;
    let mut tui = Tui::open();
    tui.pair(&daemon, &proxy.address()).await;
    tui.create_session(&daemon).await;

    tui.send("go");
    tui.wait_for("agent: part one").await;
    proxy.down();
    tui.wait("offline", |app, _| {
        matches!(app.view().link, Link::Reconnecting { .. })
    })
    .await;
    gate.open();
    daemon
        .wait_log("the turn's end", |events| turn_done(events, "part three"))
        .await;
    assert!(
        !tui.screen().contains("part two"),
        "nothing arrives offline"
    );

    proxy.up();
    let screen = tui
        .wait("caught up", |app, s| {
            s.contains("agent: part three")
                && s.contains("agent idle")
                && matches!(app.view().link, Link::Online { .. })
        })
        .await;
    for needle in [
        "you [accepted]: go",
        "agent: part one",
        "agent: part two",
        "• shell ls",
        "↳ result",
        "│ file-000.txt",
        "agent: part three",
    ] {
        assert_eq!(lines_with(&screen, needle), 1, "{needle:?} once: {screen}");
    }

    // The replica holds the server's log: no gaps, no duplicates.
    let server = daemon.events();
    let store = Store::open(tui.dir.path()).unwrap();
    let mut local: Vec<(Seq, Event)> = store
        .sessions()
        .unwrap()
        .into_iter()
        .flat_map(|s| store.session_events(s.id).unwrap())
        .collect();
    local.sort_by_key(|(seq, _)| *seq);
    let seqs: Vec<u64> = local.iter().map(|(seq, _)| seq.0).collect();
    assert_eq!(seqs, (1..=server.len() as u64).collect::<Vec<_>>());
    for ((_, mine), theirs) in local.iter().zip(&server) {
        assert_eq!(mine, theirs);
    }
}

/// F11: with the default OnDemand policy a tool output's blob stays
/// remote until the user expands it; then it downloads and renders.
#[tokio::test(flavor = "multi_thread")]
async fn f11_blob_on_demand() {
    let daemon = Daemon::start(FakeScript::new().turn([Step::tool_result(listing())])).await;
    let mut tui = Tui::open();
    tui.pair(&daemon, &daemon.addr.to_string()).await;
    tui.key(KeyCode::Char('s'));
    tui.wait_for("(•) On demand").await;
    tui.key(KeyCode::Esc);
    tui.create_session(&daemon).await;

    tui.send("list");
    let screen = tui
        .wait("the result", |_, s| {
            s.contains("│ file-000.txt") && s.contains("agent idle")
        })
        .await;
    assert!(
        line_with(&screen, "│ … full").contains("· not downloaded"),
        "{screen}"
    );

    tui.key(KeyCode::Esc);
    tui.key(KeyCode::Up);
    tui.key(KeyCode::Enter);
    // Following the bottom: the end of the content.
    tui.wait("the content", |_, s| {
        s.contains("file-399.txt") && s.contains("file-398.txt")
    })
    .await;
    tui.key(KeyCode::Home);
    let screen = tui.screen();
    // The result's head, then the whole content in place of the preview.
    assert!(screen.contains("↳ result"), "{screen}");
    assert!(screen.contains("        │ file-001.txt"), "{screen}");
    assert!(!screen.contains("downloaded"), "{screen}");
    assert!(!screen.contains("cut short"), "{screen}");
}

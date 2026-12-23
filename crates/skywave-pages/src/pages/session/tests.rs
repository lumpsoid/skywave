use skywave_proto::{CommandKind, ContextId, Event, EventBatch, EventKind, ModelChoice};
use skywave_replica::{DeviceId, PairedCredentials, PairedLink, Seam, Seq};

use super::*;

/// A paired, online core with no engine and one session, which no screen of the
/// core shows; the page is closed.
struct Fixture {
    _dir: tempfile::TempDir,
    core: Core,
    seam: Seam,
    me: DeviceId,
    session: SessionId,
    page: SessionPage,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let seam = core.seam();
        let me = DeviceId::new();
        let credentials = PairedCredentials {
            device_id: me,
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: "CA".into(),
        };
        seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
            .unwrap();
        seam.set_link(PairedLink::Online { latency_ms: 5 });
        let session = SessionId::new();
        let fixture = Fixture {
            _dir: dir,
            core,
            seam,
            me,
            session,
            page: SessionPage::default(),
        };
        fixture.create(session);
        fixture
    }

    fn create(&self, session: SessionId) {
        let created = EventKind::SessionCreated {
            workdir: "/srv/work".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        self.log_in(session, created);
    }

    fn log(&self, kind: EventKind) {
        self.log_in(self.session, kind);
    }

    fn log_in(&self, session: SessionId, kind: EventKind) {
        let event = Event {
            session_id: session,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session),
            kind,
        };
        self.seam
            .apply_events(&EventBatch {
                from: Seq(self.seam.cursor().unwrap().0 + 1),
                events: vec![event],
            })
            .unwrap();
    }

    /// The server's `hello`, which says whether it allows bypass.
    fn hello(&self, bypass: bool) {
        self.seam
            .hello_received(&skywave_proto::HelloResponse {
                protocol_version: skywave_proto::PROTOCOL_VERSION,
                server_id: skywave_proto::ServerId::new(),
                device_id: self.me,
                head: Seq::ZERO,
                log: skywave_proto::LogRun {
                    log: skywave_proto::LogId::new(),
                    run: skywave_proto::RunId::new(),
                    since: None,
                },
                devices: Vec::new(),
                shell: false,
                screen: false,
                bypass,
                login_expires: None,
                agent_login_offered: false,
                agent_logged_out: false,
                transcribe: false,
            })
            .unwrap();
    }

    /// The agent runs `sonnet`, among the offered `sonnet` and `opus`; both
    /// take `efforts`.
    fn runs_sonnet(&self, efforts: &[Effort]) {
        let choice = |id: &str, label: &str, resolved: &str| ModelChoice {
            id: id.into(),
            label: label.into(),
            detail: None,
            resolved: Some(resolved.into()),
            efforts: efforts.to_vec(),
        };
        self.log(EventKind::ModelsOffered {
            models: vec![
                choice("sonnet", "Sonnet", "model-s"),
                choice("opus", "Opus", "model-o"),
            ],
        });
        self.log(EventKind::ModelChanged {
            model: "model-s".into(),
            answers: None,
        });
    }

    fn mode_is(&self, mode: PermissionMode) {
        self.log(EventKind::PermissionModeChanged {
            mode,
            answers: None,
        });
    }

    fn call<T>(&mut self, op: impl FnOnce(&mut SessionPage, SessionModules<'_>) -> T) -> T {
        op(&mut self.page, SessionModules { core: &self.core })
    }

    fn open(&mut self) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.open(1, session, modules))
            .unwrap()
    }

    fn synced(&mut self) -> Option<SessionScreen> {
        self.call(|page, modules| page.synced(modules))
    }

    fn set_mode(&mut self, mode: PermissionMode) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.set_mode(session, mode, modules))
            .unwrap()
            .unwrap()
    }

    fn set_model(&mut self, model: &str) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.set_model(session, model, modules))
            .unwrap()
            .unwrap()
    }

    fn set_effort(&mut self, effort: Effort) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.set_effort(session, effort, modules))
            .unwrap()
            .unwrap()
    }

    fn set_safety_check(&mut self, on: bool) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.set_safety_check(session, on, modules))
            .unwrap()
            .unwrap()
    }

    /// What this device queued, in order.
    fn queued(&self) -> Vec<CommandKind> {
        let pending = self.seam.pending_outbox().unwrap();
        pending
            .into_iter()
            .map(|entry| entry.command.kind)
            .collect()
    }

    /// The server never takes the newest command queued.
    fn undeliverable(&self) {
        let newest = self.seam.pending_outbox().unwrap().pop().unwrap();
        self.seam.command_undeliverable(newest.command.id).unwrap();
    }
}

/// The efforts offered, each with whether it is current and pending.
fn efforts(screen: &SessionScreen) -> Vec<(&'static str, bool, bool)> {
    let efforts = screen.agent.efforts.iter();
    efforts.map(|e| (e.label, e.current, e.pending)).collect()
}

#[test]
fn nothing_is_known_of_the_agent_until_it_says() {
    let mut f = Fixture::new();
    let agent = f.open().agent;
    assert_eq!(agent.mode_label, "mode unknown");
    assert_eq!(agent.model_label, "model unknown");
    assert_eq!(agent.effort_label, "effort unknown");

    let agent = f.set_model("opus").agent;
    assert_eq!(agent.model_label, "unknown → opus");
    assert_eq!(agent.mode_label, "mode unknown");
}

#[test]
fn it_follows_what_the_agent_says_and_says_it_once() {
    let mut f = Fixture::new();
    f.open();
    f.runs_sonnet(&[]);
    f.mode_is(PermissionMode::Ask);
    let shown = f.synced().unwrap();
    assert_eq!(shown.session, f.session);
    assert_eq!(shown.agent.mode_label, "ask");
    assert_eq!(shown.agent.model_label, "Sonnet");
    assert_eq!(
        shown.agent.pill_label, "ask · Sonnet",
        "an unknown effort is left out"
    );
    assert_eq!(shown.agent.model_name.as_deref(), Some("model-s"));
    assert!(shown.agent.models[0].current && !shown.agent.models[1].current);
    assert_eq!(f.synced(), None);
}

#[test]
fn bypass_is_offered_last_and_only_where_the_server_allows_it() {
    use PermissionMode::{AcceptEdits, Ask, Auto, Bypass, DontAsk, Plan};
    let mut f = Fixture::new();
    f.mode_is(Ask);
    let offered = |screen: &SessionScreen| -> Vec<PermissionMode> {
        screen.agent.modes.iter().map(|m| m.mode).collect()
    };
    let shown = f.open();
    let safe = [Ask, AcceptEdits, Plan, Auto, DontAsk];
    assert_eq!(offered(&shown), safe);
    assert!(shown.agent.modes.iter().all(|m| !m.needs_confirmation));
    assert_eq!(f.set_mode(Bypass), shown, "not offered");
    assert_eq!(f.queued(), []);

    f.hello(true);
    let shown = f.synced().unwrap();
    assert_eq!(offered(&shown)[..5], safe);
    assert_eq!(offered(&shown)[5], Bypass);
    assert!(shown.agent.modes[5].unasked && shown.agent.modes[5].needs_confirmation);
    assert!(shown.agent.modes[..5].iter().all(|m| !m.unasked));
    f.hello(false);
    assert_eq!(offered(&f.synced().unwrap()), safe, "taken back");
}

#[test]
fn bypass_asks_once_more_only_when_a_pick_would_start_it() {
    let mut f = Fixture::new();
    f.hello(true);
    f.mode_is(PermissionMode::Ask);
    f.open();
    let bypass = |screen: &SessionScreen| {
        let option = &screen.agent.modes[5];
        assert_eq!(option.mode, PermissionMode::Bypass);
        (option.unasked, option.needs_confirmation)
    };
    let shown = f.set_mode(PermissionMode::Bypass);
    assert_eq!(bypass(&shown), (true, false), "already waited for");

    f.mode_is(PermissionMode::Bypass);
    f.synced();
    let shown = f.set_mode(PermissionMode::Plan);
    assert_eq!(bypass(&shown), (true, false), "takes the switch back");
}

#[test]
fn a_mode_switch_waits_and_the_current_mode_takes_it_back() {
    let mut f = Fixture::new();
    f.mode_is(PermissionMode::Ask);
    let shown = f.open();
    assert_eq!(f.set_mode(PermissionMode::Ask), shown, "none waits");
    assert_eq!(f.queued(), []);

    let shown = f.set_mode(PermissionMode::Plan);
    assert_eq!(shown.agent.mode_label, "ask → plan");
    let flags = |s: &SessionScreen| (s.agent.modes[0].current, s.agent.modes[2].pending);
    assert_eq!(flags(&shown), (true, true));
    assert_eq!(f.set_mode(PermissionMode::Plan), shown, "a second tap");

    let shown = f.set_mode(PermissionMode::Ask);
    assert_eq!(shown.agent.mode_label, "ask");
    assert_eq!(flags(&shown), (true, false));
    assert_eq!(f.set_mode(PermissionMode::Ask), shown, "taken back once");
    let mode = |mode| CommandKind::SetPermissionMode {
        session_id: f.session,
        mode,
    };
    assert_eq!(
        f.queued(),
        [mode(PermissionMode::Plan), mode(PermissionMode::Ask)]
    );
}

#[test]
fn a_model_is_known_by_its_id_and_its_own_name() {
    let mut f = Fixture::new();
    f.runs_sonnet(&[]);
    let shown = f.open();
    for same in ["sonnet", " model-s ", "  "] {
        assert_eq!(f.set_model(same), shown, "{same:?}");
    }
    assert_eq!(f.queued(), []);

    let shown = f.set_model("opus");
    assert_eq!(shown.agent.model_label, "Sonnet → Opus");
    assert!(shown.agent.models[1].pending);
    assert_eq!(f.set_model("model-o"), shown, "the one waited for");
    assert_eq!(f.set_model("sonnet").agent.model_label, "Sonnet");
    let model = |model: &str| CommandKind::SetModel {
        session_id: f.session,
        model: model.into(),
    };
    assert_eq!(f.queued(), [model("opus"), model("sonnet")]);
}

#[test]
fn a_refusal_of_the_agent_shows_as_its_reason() {
    let mut f = Fixture::new();
    f.runs_sonnet(&[]);
    f.open();
    f.log(EventKind::ModelRefused {
        model: "big".into(),
        reason: "no model named".into(),
        answers: None,
    });
    let agent = f.synced().unwrap().agent;
    assert_eq!(agent.model_label, "Sonnet");
    assert_eq!(
        agent.model_refusal.as_deref(),
        Some("big refused: no model named")
    );
    assert_eq!(agent.mode_refusal, None);
}

#[test]
fn an_effort_switch_waits_and_one_never_delivered_says_why() {
    let mut f = Fixture::new();
    f.runs_sonnet(&[Effort::Low, Effort::High]);
    f.log(EventKind::EffortChanged {
        effort: Some(Effort::High),
        answers: None,
    });
    let shown = f.open();
    assert_eq!(shown.agent.effort_label, "effort high");
    assert_eq!(shown.agent.pill_label, "mode unknown · Sonnet · high");
    assert_eq!(shown.agent.pill_short, "Sonnet · high");
    let settled = [("low", false, false), ("high", true, false)];
    assert_eq!(efforts(&shown), settled);
    assert_eq!(f.set_effort(Effort::Max), shown, "not offered");
    assert_eq!(f.set_effort(Effort::High), shown, "none waits");
    assert_eq!(f.queued(), []);

    let shown = f.set_effort(Effort::Low);
    assert_eq!(shown.agent.effort_label, "high → low");
    assert_eq!(shown.agent.pill_short, "Sonnet · high → low");
    assert_eq!(
        efforts(&shown),
        [("low", false, true), ("high", true, false)]
    );

    f.undeliverable();
    let shown = f.synced().unwrap();
    assert_eq!(shown.agent.effort_label, "effort high");
    assert_eq!(
        shown.agent.effort_refusal.as_deref(),
        Some("low failed: the server could not take it")
    );
    assert_eq!(efforts(&shown), settled);
    assert_eq!(f.set_effort(Effort::High), shown, "nothing to take back");
    let again = f.set_effort(Effort::Low);
    assert_eq!(again.agent.effort_label, "high → low");
    assert_eq!(again.agent.effort_refusal, None);
}

#[test]
fn a_model_that_takes_no_effort_offers_none() {
    let mut f = Fixture::new();
    f.runs_sonnet(&[]);
    f.log(EventKind::EffortChanged {
        effort: None,
        answers: None,
    });
    let agent = f.open().agent;
    assert_eq!(agent.effort_label, "no effort");
    assert_eq!(agent.pill_short, "Sonnet");
    assert_eq!(agent.efforts, []);
}

#[test]
fn the_safety_check_reads_off_waiting_then_on() {
    let mut f = Fixture::new();
    let check = f.open().safety_check;
    assert_eq!(check.label, "safety check off");
    assert!(!check.on && check.turn_on && !check.pending);

    let shown = f.set_safety_check(true);
    let check = &shown.safety_check;
    assert_eq!(check.label, "safety check off → on");
    assert!(check.on && !check.turn_on && check.pending);
    assert_eq!(f.set_safety_check(true), shown, "a second tap");
    assert_eq!(
        f.queued(),
        [CommandKind::SetSafetyCheck {
            session_id: f.session,
            on: true,
        }]
    );

    f.log(EventKind::SafetyCheckSet { on: true, by: f.me });
    let check = f.synced().unwrap().safety_check;
    assert_eq!(check.label, "safety check on");
    assert!(check.on && !check.turn_on && !check.pending);
    assert_eq!(check.refusal, None);
}

#[test]
fn a_safety_check_switch_never_delivered_says_why() {
    let mut f = Fixture::new();
    f.open();
    f.set_safety_check(true);
    f.undeliverable();
    let check = f.synced().unwrap().safety_check;
    assert_eq!(check.label, "safety check off");
    assert!(check.turn_on && !check.pending);
    assert_eq!(
        check.refusal.as_deref(),
        Some("safety check on failed: the server could not take it")
    );
}

#[test]
fn a_switch_that_can_t_be_saved_fails_and_the_page_stays_as_it_was() {
    let mut f = Fixture::new();
    f.mode_is(PermissionMode::Ask);
    f.open();
    f.core.db().refuse_writes().unwrap();
    let session = f.session;
    let refused = f.call(|page, modules| page.set_mode(session, PermissionMode::Plan, modules));
    assert_eq!(refused, Err(SessionPageError::NotSaved));
    assert_eq!(f.synced(), None);
}

#[test]
fn a_switch_for_a_session_the_page_is_not_on_changes_nothing() {
    let mut f = Fixture::new();
    let other = SessionId::new();
    f.create(other);
    let shown = f.open();
    let answer = f.call(|page, modules| page.set_safety_check(other, true, modules));
    assert_eq!(answer, Ok(Some(shown)));
    assert_eq!(f.queued(), []);
}

#[test]
fn a_session_not_held_yet_shows_once_it_is() {
    let mut f = Fixture::new();
    let late = SessionId::new();
    assert_eq!(f.call(|page, modules| page.open(1, late, modules)), None);
    assert_eq!(f.synced(), None);
    f.create(late);
    assert_eq!(f.synced().unwrap().session, late);
}

#[test]
fn a_late_close_changes_nothing_and_a_closed_page_answers_nothing() {
    let mut f = Fixture::new();
    let session = f.session;
    f.open();
    f.call(|page, modules| page.open(2, session, modules));
    f.page.close(1);
    f.mode_is(PermissionMode::Ask);
    assert!(f.synced().is_some());

    f.page.close(2);
    f.mode_is(PermissionMode::Plan);
    assert_eq!(f.synced(), None);
    let answer = f.call(|page, modules| page.set_safety_check(session, true, modules));
    assert_eq!(answer, Ok(None));
    assert_eq!(f.queued(), []);
}

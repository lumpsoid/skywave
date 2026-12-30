use skywave_proto::{
    BlobId, CommandKind, ContextId, Event, EventBatch, EventKind, ModelChoice,
    SessionState as LogState, ToolCall, ToolDisplay, ToolKind,
};
use skywave_replica::{
    BackgroundTask, CallId, DeviceId, PairedCredentials, PairedLink, Schedule, ScheduleId, Seam,
    Seq, TaskKind,
};

use super::*;
use crate::pieces::{AlwaysAllow, BlobTargetView};

impl SessionShow {
    /// The screen, for a test whose session is held.
    fn screen(self) -> SessionScreen {
        match self {
            SessionShow::Screen(screen) => *screen,
            SessionShow::Gone(session) => panic!("session {} gone", session.0),
        }
    }
}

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
            page: SessionPage::new(SessionId::new()),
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
        self.hello_offering(bypass, false);
    }

    /// The server's `hello`; `views` says whether it runs shell commands and
    /// drives screens.
    fn hello_offering(&self, bypass: bool, views: bool) {
        self.hello_with(bypass, views, false);
    }

    /// The server's `hello`, as [`Fixture::hello_offering`]; `transcribe`
    /// says whether it transcribes recordings.
    fn hello_with(&self, bypass: bool, views: bool, transcribe: bool) {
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
                shell: views,
                screen: views,
                bypass,
                login_expires: None,
                agent_login_offered: false,
                agent_logged_out: false,
                transcribe,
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
        op(
            &mut self.page,
            SessionModules {
                core: &mut self.core,
            },
        )
    }

    fn open(&mut self) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.open(1, session, Instant::now(), modules))
            .screen()
    }

    /// The page follows the replica's change, as the hub has it do after one.
    fn follow(&mut self) {
        self.call(|page, modules| page.follow(Instant::now(), modules));
    }

    /// The screen after the replica changed: the follow, then the screen, as
    /// the hub sends it.
    fn synced(&mut self) -> Option<SessionScreen> {
        self.follow();
        self.page.synced(&self.core).map(SessionShow::screen)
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
fn a_session_not_held_is_gone_and_shows_once_it_is_again() {
    let mut f = Fixture::new();
    let late = SessionId::new();
    assert_eq!(
        f.call(|page, modules| page.open(1, late, Instant::now(), modules)),
        SessionShow::Gone(late)
    );
    assert_eq!(f.synced(), None);
    f.create(late);
    assert_eq!(f.synced().unwrap().session, late);
}

#[test]
fn a_session_deleted_from_this_device_is_gone_once() {
    let mut f = Fixture::new();
    let (session, me) = (f.session, f.me);
    f.log(EventKind::SessionArchived {
        archived: true,
        by: me,
    });
    f.open();
    f.core
        .dispatch(Action::DeleteSessionsLocally {
            session_ids: vec![session],
        })
        .unwrap();
    f.follow();
    let gone = f.page.synced(&f.core);
    assert_eq!(gone, Some(SessionShow::Gone(session)));
    assert_eq!(f.synced(), None, "said once");
}

#[test]
fn a_session_deleted_under_a_cover_is_gone_back_on_top() {
    let mut f = Fixture::new();
    let (session, me) = (f.session, f.me);
    f.log(EventKind::SessionArchived {
        archived: true,
        by: me,
    });
    f.open();
    f.call(|page, modules| page.cover(1, Instant::now(), modules));
    f.core
        .dispatch(Action::DeleteSessionsLocally {
            session_ids: vec![session],
        })
        .unwrap();
    assert_eq!(f.synced(), None, "closed under the cover");
    let back = f.call(|page, modules| page.open(2, session, Instant::now(), modules));
    assert_eq!(back, SessionShow::Gone(session));
}

#[test]
fn a_late_close_changes_nothing_and_a_closed_page_answers_nothing() {
    let mut f = Fixture::new();
    let session = f.session;
    f.open();
    f.call(|page, modules| page.open(2, session, Instant::now(), modules));
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    f.mode_is(PermissionMode::Ask);
    assert!(f.synced().is_some());

    f.call(|page, modules| page.close(2, Instant::now(), modules));
    f.mode_is(PermissionMode::Plan);
    assert_eq!(f.synced(), None);
    let answer = f.call(|page, modules| page.set_safety_check(session, true, modules));
    assert_eq!(answer, Ok(None));
    assert_eq!(f.queued(), []);
}

/// Whether the replica has the session in view: open, and no page of Dart's
/// over it. Its pending approval (logged by the test) then waits nowhere
/// else.
fn in_view(core: &Core) -> bool {
    core.link_facts().elsewhere.is_none()
}

#[test]
fn an_open_puts_the_replica_on_the_session_and_a_close_takes_it_off() {
    let mut f = Fixture::new();
    let session = f.session;
    f.asks_to_run(None, "ls");
    assert!(!in_view(&f.core));
    f.open();
    assert!(in_view(&f.core));

    f.call(|page, modules| page.close(1, Instant::now(), modules));
    assert!(!in_view(&f.core));
    f.call(|page, modules| page.open(2, session, Instant::now(), modules));
    assert!(in_view(&f.core));
}

#[test]
fn a_cover_puts_the_session_out_of_view_until_the_next_open_or_its_close() {
    let mut f = Fixture::new();
    let session = f.session;
    f.asks_to_run(None, "ls");
    f.on_screen();
    f.call(|page, modules| page.cover(1, Instant::now(), modules));
    assert!(!in_view(&f.core));

    f.call(|page, modules| page.open(2, session, Instant::now(), modules));
    assert!(in_view(&f.core));
    f.call(|page, modules| page.cover(1, Instant::now(), modules));
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    assert!(in_view(&f.core), "late");

    // Gone while covered: its visit's close takes the replica off, so
    // taking the cover away still leaves the session out of view.
    f.call(|page, modules| page.cover(2, Instant::now(), modules));
    f.call(|page, modules| page.close(2, Instant::now(), modules));
    f.core.dispatch(Action::CoverSession(None)).unwrap();
    assert!(!in_view(&f.core));
}

#[test]
fn back_from_a_cover_the_app_screen_shows_again() {
    let mut f = Fixture::new();
    let session = f.session;
    f.on_app_screen();
    f.call(|page, modules| page.cover(1, Instant::now(), modules));

    let back = f
        .call(|page, modules| page.open(2, session, Instant::now(), modules))
        .screen();
    assert!(back.app_screen.is_some(), "{back:?}");

    let other = SessionId::new();
    f.create(other);
    f.call(|page, modules| page.cover(2, Instant::now(), modules));
    f.call(|page, modules| page.open(3, other, Instant::now(), modules));
    let again = f
        .call(|page, modules| page.open(4, session, Instant::now(), modules))
        .screen();
    assert_eq!(again.app_screen, None);
}

#[test]
fn a_covered_visit_closed_reopens_on_the_timeline() {
    let mut f = Fixture::new();
    let session = f.session;
    f.on_app_screen();
    f.call(|page, modules| page.cover(1, Instant::now(), modules));
    f.call(|page, modules| page.close(1, Instant::now(), modules));

    let again = f
        .call(|page, modules| page.open(2, session, Instant::now(), modules))
        .screen();
    assert_eq!(again.app_screen, None);
    assert_eq!(tabs_of(&again.shown).0, ViewKind::Chat);
}

fn task(id: &str, parent: Option<&str>, ambient: bool) -> BackgroundTask {
    BackgroundTask {
        call: None,
        id: TaskId(id.into()),
        kind: TaskKind::Shell,
        title: format!("run {id}"),
        parent: parent.map(|p| TaskId(p.into())),
        ambient,
    }
}

fn schedule(id: &str, recurring: bool, outlives_agent: Option<bool>) -> Schedule {
    Schedule {
        id: ScheduleId(id.into()),
        when: "*/5 * * * *".into(),
        recurring,
        prompt: "check".into(),
        outlives_agent,
    }
}

#[test]
fn a_rename_waits_beside_the_new_title_and_a_blank_one_restores_the_default() {
    let mut f = Fixture::new();
    let session = f.session;
    let shown = f.open().frame;
    assert_eq!(shown.rename_initial, "");
    assert_eq!(shown.workdir.as_deref(), Some("/srv/work"));
    assert_eq!(shown.workdir_name.as_deref(), Some("work"));
    let default = shown.title;

    let rename = |f: &mut Fixture, name: &str| {
        f.call(|page, modules| page.rename(session, name, modules))
            .unwrap()
            .unwrap()
            .frame
    };
    let shown = rename(&mut f, "better");
    assert_eq!(shown.title, "better");
    assert_eq!(shown.rename_initial, "better");
    assert_eq!(shown.rename.unwrap().label, "queued");

    f.undeliverable();
    let shown = f.synced().unwrap().frame;
    assert_eq!(shown.title, default);
    let note = shown.rename.unwrap();
    assert!(note.failed && note.label.starts_with("rename failed: "));

    assert_eq!(rename(&mut f, " ").title, default);
}

#[test]
fn archiving_twice_queues_once() {
    let mut f = Fixture::new();
    let session = f.session;
    assert_eq!(f.open().frame.archived_label, None);
    for _ in 0..2 {
        let answer = f.call(|page, modules| page.set_archived(session, true, modules));
        assert!(answer.unwrap().unwrap().frame.archived_label.is_some());
    }
    assert_eq!(f.queued().len(), 1);
}

#[test]
fn a_new_session_starts_in_the_same_workdir_and_a_second_tap_starts_none() {
    let mut f = Fixture::new();
    let session = f.session;
    f.core.dispatch(Action::OpenSession(session)).unwrap();
    let screen = f.open();
    assert!(screen.frame.can_create_here);
    // Two taps of one screen send its id twice.
    let new = screen.frame.next_session;
    let mut offered = Vec::new();
    for _ in 0..2 {
        let fresh = SessionId::new();
        let shown = f
            .call(|page, modules| page.create_like(session, new, fresh, Instant::now(), modules))
            .unwrap()
            .unwrap();
        assert_eq!(shown.opened, Some(new), "named for the head to open");
        offered.push((fresh, shown.frame.next_session));
    }
    let [(first_fresh, first), (_, second)] = offered[..] else {
        panic!("two answers");
    };
    assert_eq!(first, first_fresh, "the next tap starts another");
    assert_eq!(second, first, "the late tap took none");
    assert!(matches!(
        &f.queued()[..],
        [CommandKind::CreateSession { session_id, workdir, .. }]
            if *session_id == new && workdir == "/srv/work"
    ));
    assert_eq!(f.open().opened, None, "until the next Open");
}

#[test]
fn a_new_session_that_could_not_be_queued_names_none() {
    let mut f = Fixture::new();
    let session = f.session;
    let screen = f.on_screen();
    assert_eq!(screen.opened, None);
    f.core.db().refuse_writes().unwrap();
    let new = screen.frame.next_session;
    let refused = f.call(|page, modules| {
        page.create_like(session, new, SessionId::new(), Instant::now(), modules)
    });
    assert_eq!(
        refused,
        Err(SessionPageError::NotCreated {
            workdir: "/srv/work".into()
        })
    );
    assert_eq!(f.synced().and_then(|shown| shown.opened), None);
    assert_eq!(
        f.open().frame.next_session,
        new,
        "a tap again sends the same id"
    );
}

#[test]
fn a_stop_on_its_way_is_not_asked_again_and_a_stopped_agent_has_none() {
    let mut f = Fixture::new();
    let session = f.session;
    f.log(EventKind::SessionStateChanged(
        skywave_proto::SessionState::Idle,
    ));
    assert!(f.open().frame.can_stop);
    for _ in 0..2 {
        let answer = f.call(|page, modules| page.stop_agent(session, modules));
        let shown = answer.unwrap().unwrap().frame;
        assert_eq!(shown.stop_label.as_deref(), Some("stop queued"));
        assert!(!shown.can_stop);
    }
    assert_eq!(f.queued().len(), 1);
    // One that was never taken can be asked again.
    f.undeliverable();
    assert!(f.synced().unwrap().frame.can_stop);

    f.log(EventKind::SessionStopped);
    let shown = f.synced().unwrap().frame;
    assert!(!shown.can_stop);
    assert!(shown.stop_label.unwrap().starts_with("Already stopped"));
}

#[test]
fn background_work_lists_tasks_under_their_parents_and_loops() {
    let mut f = Fixture::new();
    let work = f.open().work;
    assert_eq!((work.label, work.stop_warning), (None, None));
    assert_eq!(work.loops_note, None);

    // A watcher alone is listed, and needs no confirmation.
    f.log(EventKind::BackgroundTasksChanged {
        tasks: vec![task("watch", None, true)],
    });
    let work = f.synced().unwrap().work;
    assert_eq!((work.label, work.stop_warning), (None, None));
    assert_eq!(work.tasks[0].ambient_label, Some("watcher"));

    f.log(EventKind::BackgroundTasksChanged {
        tasks: vec![
            task("child", Some("top"), false),
            task("top", None, false),
            task("watch", None, true),
        ],
    });
    f.log(EventKind::SchedulesChanged {
        schedules: vec![
            schedule("s1", true, Some(true)),
            schedule("s2", false, None),
        ],
    });
    let work = f.synced().unwrap().work;
    assert_eq!(work.label.as_deref(), Some("2 background tasks · 2 loops"));
    let warning = work.stop_warning.unwrap();
    assert!(warning.starts_with("Stopping ends 2 background tasks and pauses 2 loops."));
    let shape: Vec<_> = work.tasks.iter().map(|t| (&*t.id.0, t.depth)).collect();
    assert_eq!(shape, [("top", 0), ("child", 1), ("watch", 0)]);
    let loops: Vec<_> = work
        .loops
        .iter()
        .map(|l| (l.repeat_label, l.saved_label))
        .collect();
    assert_eq!(
        loops,
        [("repeats", Some("saved in this folder")), ("once", None)]
    );
    assert!(work.loops_note.is_some());
}

#[test]
fn a_task_is_stopped_once_and_one_that_ended_not_at_all() {
    let mut f = Fixture::new();
    let session = f.session;
    f.log(EventKind::BackgroundTasksChanged {
        tasks: vec![task("t1", None, false)],
    });
    f.open();
    for id in ["gone", "t1", "t1"] {
        f.call(|page, modules| page.stop_task(session, &TaskId(id.into()), modules))
            .unwrap();
    }
    assert_eq!(f.queued().len(), 1);
    let shown = f.open().work;
    assert_eq!(shown.tasks[0].stop_label.as_deref(), Some("queued"));
    assert!(!shown.tasks[0].can_stop);
}

#[test]
fn a_change_that_can_t_be_saved_names_what_it_left() {
    let mut f = Fixture::new();
    let session = f.session;
    f.open();
    f.core.db().refuse_writes().unwrap();
    let refused = f.call(|page, modules| page.rename(session, "better", modules));
    assert!(matches!(
        refused,
        Err(SessionPageError::NotRenamed { name, .. }) if name == "better"
    ));
    assert_eq!(f.synced(), None);
}

impl Fixture {
    /// The core's screen is on the session, with its events loaded, and the
    /// page is open on it.
    fn on_screen(&mut self) -> SessionScreen {
        self.core
            .dispatch(Action::OpenSession(self.session))
            .unwrap();
        self.open()
    }

    fn now(&mut self) -> Now {
        self.open().now
    }

    /// The Now strip of the page of the subagent `call` started.
    fn open_subagent_now(&mut self, call: CallId) -> Now {
        let session = self.session;
        self.call(|page, modules| page.open_subagent(2, session, call, Instant::now(), modules))
            .screen()
            .now
    }

    fn state_is(&self, state: skywave_proto::SessionState) {
        self.log(EventKind::SessionStateChanged(state));
    }

    /// Logs a call of the agent's, or of the subagent of `parent`.
    fn calls(&self, parent: Option<CallId>, name: &str, kind: ToolKind, title: &str) -> CallId {
        let call = CallId::new();
        self.log(EventKind::ToolCall(ToolCall {
            call: Some(call),
            parent,
            name: name.into(),
            display: ToolDisplay {
                kind,
                title: title.into(),
                detail: None,
                body: None,
            },
            input: None,
        }));
        call
    }

    fn says(&self, text: &str) {
        self.log(EventKind::AgentMessage {
            parent: None,
            text: text.into(),
            full: None,
        });
    }

    fn interrupt(&mut self) -> Answer {
        let session = self.session;
        self.call(|page, modules| page.interrupt(session, modules))
    }

    fn goes_offline(&self) {
        self.seam.set_link(PairedLink::Reconnecting {
            attempt: 2,
            retry_at: chrono::Utc::now(),
            offline_since: chrono::Utc::now(),
            reason: skywave_replica::LinkFailure::Unreachable,
        });
    }
}

fn step(tool: Option<&str>, text: &str) -> Option<Step> {
    Some(Step {
        tool: tool.map(str::to_owned),
        text: text.into(),
    })
}

#[test]
fn the_strip_shows_the_newest_step_of_the_turn() {
    let mut f = Fixture::new();
    f.on_screen();
    f.state_is(LogState::AgentWorking);
    let now = f.now();
    assert_eq!((now.state, now.step), (NowState::Working, None));

    f.calls(None, "Read", ToolKind::FileRead, "a.rs");
    f.calls(None, "Bash", ToolKind::Shell, "cargo test");
    assert_eq!(f.now().step, step(Some("Bash"), "cargo test"));
    f.says("\nTests pass.\nNow the docs.");
    f.says("  \n");
    assert_eq!(f.now().step, step(None, "Tests pass."));

    f.log(EventKind::ContextCompactionStarted);
    let now = f.now();
    assert_eq!(now.state_label, "agent compacting the context");
    assert_eq!(now.step, None);
    assert!(now.can_interrupt);

    // The next turn has none of its own yet.
    f.log(EventKind::TurnInterrupted);
    f.state_is(LogState::Idle);
    f.state_is(LogState::AgentWorking);
    assert_eq!(f.now().step, None);
}

#[test]
fn at_rest_the_strip_shows_the_last_turns_figures_and_the_background_count() {
    let mut f = Fixture::new();
    f.on_screen();
    f.state_is(LogState::AgentWorking);
    f.calls(None, "Bash", ToolKind::Shell, "ls");
    f.log(EventKind::TurnUsage(skywave_proto::TurnUsage {
        duration_ms: Some(161_000),
        cost_usd: Some(0.82),
        context_tokens: Some(41_000),
        ..Default::default()
    }));
    assert_eq!(f.now().usage_label, None, "still working");
    f.state_is(LogState::Idle);
    let now = f.now();
    assert_eq!(now.state_label, "agent idle");
    assert_eq!((now.step, now.stop, now.background), (None, None, None));
    assert_eq!(now.usage_label.as_deref(), Some("2m 41s · 41k ctx · $0.82"));

    f.log(EventKind::BackgroundTasksChanged {
        tasks: vec![task("t0", None, false), task("t1", None, false)],
    });
    let now = f.now();
    assert_eq!(now.state, NowState::Working);
    assert_eq!(now.state_label, "background work running");
    assert!(now.usage_label.is_some());
    let background = now.background.unwrap();
    assert_eq!(
        (background.count, &*background.label),
        (2, "2 background tasks")
    );
    assert_eq!((now.stop, now.can_interrupt), (None, false));
}

#[test]
fn a_turn_is_interrupted_once_and_a_refusal_says_why() {
    let mut f = Fixture::new();
    f.on_screen();
    f.state_is(LogState::Idle);
    f.interrupt().unwrap();
    assert_eq!(f.queued(), [], "no turn");

    f.state_is(LogState::AgentWorking);
    let stop = f.now().stop.unwrap();
    assert_eq!(stop.target, StopTarget::Interrupt);
    assert_eq!(stop.label, "Stop");
    for _ in 0..2 {
        let now = f.interrupt().unwrap().unwrap().now;
        let stop = now.stop.unwrap();
        assert!(stop.busy && !stop.refused && !now.can_interrupt);
        assert_eq!(stop.label, "Stopping…");
    }
    let session_id = f.session;
    assert_eq!(f.queued(), [CommandKind::Interrupt { session_id }]);

    f.undeliverable();
    let now = f.now();
    let stop = now.stop.unwrap();
    assert!(stop.refused && !stop.busy && now.can_interrupt);
    assert_eq!(stop.label, "Stop failed: the server could not take it");
    assert_eq!(now.interrupt_refusal, Some(stop.label));

    f.core.db().refuse_writes().unwrap();
    assert_eq!(f.interrupt(), Err(SessionPageError::TurnNotStopped));
}

#[test]
fn in_a_subagents_view_the_strip_is_the_subagents() {
    let mut f = Fixture::new();
    f.on_screen();
    f.state_is(LogState::AgentWorking);
    let background = f.calls(None, "Agent", ToolKind::Subagent, "Review");
    f.log(EventKind::BackgroundTasksChanged {
        tasks: vec![BackgroundTask {
            call: Some(background),
            kind: TaskKind::Subagent,
            ..task("t1", None, false)
        }],
    });
    f.calls(Some(background), "Grep", ToolKind::Search, "Backoff::");
    let foreground = f.calls(None, "Agent", ToolKind::Subagent, "Explore");
    f.calls(Some(foreground), "Bash", ToolKind::Shell, "ls src");
    f.calls(None, "Read", ToolKind::FileRead, "a.rs");
    assert_eq!(f.now().step, step(Some("Read"), "a.rs"));

    let now = f.open_subagent_now(background);
    assert_eq!(now.state, NowState::Working);
    assert_eq!(now.state_label, "running · 1 step · Backoff::");
    assert_eq!(now.step, step(Some("Grep"), "Backoff::"));
    let stop = now.stop.unwrap();
    assert_eq!(stop.target, StopTarget::Task(TaskId("t1".into())));
    assert_eq!(stop.label, "Stop subagent");
    assert!(now.can_interrupt, "the turn goes on beside it");

    // It has no task: it ends with the turn.
    let now = f.open_subagent_now(foreground);
    assert_eq!(now.step, step(Some("Bash"), "ls src"));
    assert_eq!(now.stop.unwrap().target, StopTarget::Interrupt);
}

#[test]
fn offline_the_strip_counts_what_waits_and_retries() {
    let mut f = Fixture::new();
    f.on_screen();
    assert_eq!(f.now().offline, None);
    f.goes_offline();
    let offline = f.now().offline.unwrap();
    assert_eq!(offline.label, "Offline · server unreachable");
    assert_eq!((offline.queued_label, offline.can_retry), (None, true));

    let session = f.session;
    for text in ["one", "two"] {
        f.core
            .dispatch(Action::SendMessage {
                session_id: session,
                text: text.into(),
            })
            .unwrap();
    }
    let offline = f.now().offline.unwrap();
    assert_eq!(offline.queued_label.as_deref(), Some("2 queued"));

    while f.seam.next_request().is_some() {}
    f.call(|page, modules| page.retry_link(session, modules))
        .unwrap();
    assert!(matches!(
        f.seam.next_request(),
        Some(skywave_replica::Request::RetryNow)
    ));
}

impl Fixture {
    /// The agent waits on the shell command `command`, offering one rule.
    fn asks_to_run(&self, call: Option<CallId>, command: &str) -> ApprovalId {
        let id = ApprovalId::new();
        self.log(EventKind::ApprovalRequested {
            id,
            call,
            tool: "Bash".into(),
            summary: format!("$ {command}"),
            input: None,
            suggestions: vec![skywave_proto::RuleSuggestion {
                label: "Bash(git:*)".into(),
                scope: skywave_proto::RuleScope::Session,
            }],
            shell: Some(command.into()),
        });
        id
    }

    /// The agent asks one question per entry of `multi`, whether it takes
    /// several of its two options.
    fn asks_about(&self, multi: &[bool]) -> ApprovalId {
        let id = ApprovalId::new();
        let option = |label: &str| skywave_replica::QuestionOption {
            label: label.into(),
            description: String::new(),
            preview: None,
        };
        let question = |multi_select: &bool| skywave_replica::Question {
            header: "Bread".into(),
            text: "Which bread?".into(),
            options: vec![option("Rye"), option("Spelt")],
            multi_select: *multi_select,
        };
        self.log(EventKind::QuestionAsked {
            id,
            call: None,
            questions: multi.iter().map(question).collect(),
        });
        id
    }

    fn resolve(&mut self, id: ApprovalId, decision: Decision, rule: Option<u8>) -> Answer {
        let session = self.session;
        self.call(|page, modules| page.resolve(session, id, decision, rule, modules))
    }

    fn pick(&mut self, id: ApprovalId, part: usize, option: usize, on: bool) -> QuestionAsk {
        let session = self.session;
        let answer = self.call(|page, m| page.pick(session, id, part, option, on, m));
        question_of(&answer.unwrap().unwrap())
    }

    fn write(&mut self, id: ApprovalId, part: usize, rev: u32, text: &str) -> QuestionAsk {
        let session = self.session;
        let answer = self.call(|page, m| page.write_answer(session, id, part, rev, text, m));
        question_of(&answer.unwrap().unwrap())
    }

    fn send_answers(&mut self, id: ApprovalId) -> QuestionAsk {
        let session = self.session;
        let answer = self.call(|page, modules| page.send_answers(session, id, modules));
        question_of(&answer.unwrap().unwrap())
    }
}

fn approval_of(screen: &SessionScreen) -> ApprovalAsk {
    match &screen.ask {
        Some(Ask::Approval(ask)) => (**ask).clone(),
        other => panic!("not an approval: {other:?}"),
    }
}

fn question_of(screen: &SessionScreen) -> QuestionAsk {
    match &screen.ask {
        Some(Ask::Question(ask)) => (**ask).clone(),
        other => panic!("not a question: {other:?}"),
    }
}

fn picked(part: &QuestionPart) -> Vec<bool> {
    part.options.iter().map(|option| option.picked).collect()
}

#[test]
fn an_approval_shows_its_call_and_a_few_lines_of_it() {
    let mut f = Fixture::new();
    assert_eq!(f.on_screen().ask, None);
    let call = CallId::new();
    let lines: Vec<String> = (0..12).map(|n| format!("+line {n}")).collect();
    f.log(EventKind::ToolCall(ToolCall {
        call: Some(call),
        parent: None,
        name: "Edit".into(),
        display: ToolDisplay {
            kind: ToolKind::FileEdit,
            title: "src/lib.rs".into(),
            detail: Some("1 change".into()),
            body: Some(skywave_proto::Body {
                format: skywave_proto::BodyFormat::Diff,
                preview: lines.join("\n"),
                lines: 12,
                full: None,
            }),
        },
        input: None,
    }));
    f.asks_to_run(Some(call), "git status");
    let ask = approval_of(&f.open());
    assert_eq!((&*ask.tool, &*ask.title), ("Edit", "src/lib.rs"));
    assert_eq!(ask.detail.as_deref(), Some("1 change"));
    assert!(ask.call.is_some() && ask.can_answer);
    let preview = ask.preview.unwrap();
    assert_eq!(preview.lines.len(), 10);
    assert_eq!(
        preview.lines[0].style,
        skywave_present::sections::LineStyle::Added
    );
    assert_eq!(preview.note.as_deref(), Some("… +2 lines"));
    // The label the approvals page shows too.
    assert_eq!(
        ask.always.as_ref().map(AlwaysAllow::label),
        Some("Always allow Bash(git:*) (this session)")
    );
}

#[test]
fn an_approval_is_answered_once() {
    let mut f = Fixture::new();
    f.on_screen();
    let id = f.asks_to_run(None, "git status");
    let shown = f.open();
    let same = f.resolve(id, Decision::Approve, Some(1));
    assert_eq!(same, Ok(Some(shown.clone())), "no such rule");
    let same = f.resolve(ApprovalId::new(), Decision::Approve, None);
    assert_eq!(same, Ok(Some(shown)), "another approval");

    for _ in 0..2 {
        let screen = f.resolve(id, Decision::Approve, Some(0)).unwrap().unwrap();
        let ask = approval_of(&screen);
        assert!(!ask.can_answer);
        assert_eq!((ask.rules.len(), ask.commands.len()), (0, 0));
        assert_eq!(ask.always, None);
        assert!(ask.answer.unwrap().label.starts_with("you approved"));
    }
    let answer = CommandKind::ResolveApproval {
        id,
        decision: Decision::Approve,
        rule: Some(0),
    };
    assert_eq!(f.queued(), [answer]);
}

#[test]
fn trusting_a_command_approves_too() {
    let mut f = Fixture::new();
    f.on_screen();
    let id = f.asks_to_run(None, "git status");
    f.open();
    let session = f.session;
    let mut trust = |word: &str| {
        let rules = vec![vec![word.to_owned()]];
        f.call(|page, modules| page.trust_and_approve(session, id, rules, modules))
            .unwrap()
    };
    assert!(approval_of(&trust("rm").unwrap()).can_answer, "not offered");
    trust("git");
    trust("git");
    let rule = CommandKind::SetSafetyRule {
        session_id: session,
        words: vec!["git".into()],
        on: true,
    };
    let approve = CommandKind::ResolveApproval {
        id,
        decision: Decision::Approve,
        rule: None,
    };
    assert_eq!(f.queued(), [rule, approve]);
}

#[test]
fn one_question_of_one_option_is_answered_by_picking_it() {
    let mut f = Fixture::new();
    f.on_screen();
    let id = f.asks_about(&[false]);
    let ask = question_of(&f.open());
    assert!(ask.one_tap && ask.can_answer && !ask.can_send);
    assert!(f.pick(id, 0, 7, true).can_answer, "not offered");
    let approved = f.resolve(id, Decision::Approve, None).unwrap().unwrap();
    assert!(question_of(&approved).can_answer, "takes no approval");

    for _ in 0..2 {
        let ask = f.pick(id, 0, 1, true);
        assert!(!ask.can_answer);
        let label = ask.answer.unwrap().label;
        assert!(label.starts_with("you answered: Spelt · "), "{label}");
    }
    let answers = vec![skywave_replica::QuestionAnswer {
        picked: vec![1],
        other: None,
    }];
    assert_eq!(f.queued(), [CommandKind::AnswerQuestion { id, answers }]);
}

#[test]
fn picks_wait_until_every_question_has_an_answer() {
    let mut f = Fixture::new();
    f.on_screen();
    let id = f.asks_about(&[false, true]);
    f.open();
    let ask = f.write(id, 0, 0, "Barley");
    assert_eq!(ask.parts[0].own.text, "Barley");
    assert!(!ask.can_send && !ask.one_tap);
    f.send_answers(id);
    assert_eq!(f.queued(), [], "one has no answer");

    // An option takes the place of the words, and an edit of the field as it
    // was before comes too late.
    let own = f.pick(id, 0, 0, true).parts[0].own.clone();
    assert_eq!((&*own.text, own.rev), ("", 1));
    let ask = f.write(id, 0, 0, "Barley!");
    assert_eq!(picked(&ask.parts[0]), [true, false]);
    // A repeated tap is no second one.
    f.pick(id, 1, 1, true);
    let ask = f.pick(id, 1, 1, true);
    assert_eq!(picked(&ask.parts[1]), [false, true]);
    f.pick(id, 1, 0, true);
    f.pick(id, 1, 0, false);
    assert!(f.write(id, 1, 0, "seeds").can_send);

    // The page closed and opened again keeps them.
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    assert!(question_of(&f.open()).can_send);
    for _ in 0..2 {
        assert!(!f.send_answers(id).can_answer);
    }
    let answer = |at, other: Option<&str>| skywave_replica::QuestionAnswer {
        picked: vec![at],
        other: other.map(str::to_owned),
    };
    let answers = vec![answer(0, None), answer(1, Some("seeds"))];
    assert_eq!(f.queued(), [CommandKind::AnswerQuestion { id, answers }]);
}

#[test]
fn a_question_is_declined_and_an_answer_not_saved_says_so() {
    let mut f = Fixture::new();
    f.on_screen();
    let id = f.asks_about(&[false]);
    f.open();
    f.core.db().refuse_writes().unwrap();
    let failed = f.resolve(id, Decision::Deny, None);
    assert_eq!(failed, Err(SessionPageError::NotAnswered));
    assert!(question_of(&f.open()).can_answer);

    let mut f = Fixture::new();
    f.on_screen();
    let id = f.asks_about(&[true]);
    f.open();
    let screen = f.resolve(id, Decision::Deny, None).unwrap().unwrap();
    let label = question_of(&screen).answer.unwrap().label;
    assert!(label.starts_with("you declined · "), "{label}");
}
impl Fixture {
    fn asks(&self, text: &str) {
        self.log(EventKind::UserMessage {
            device_id: self.me,
            text: text.into(),
            attachments: Vec::new(),
        });
    }

    fn start(&self) -> ContextId {
        ContextId::first_of(self.session)
    }

    fn new_context(&mut self) -> Contexts {
        let session = self.session;
        let answer = self.call(|page, modules| page.new_context(session, modules));
        answer.unwrap().unwrap().contexts
    }

    fn switch_context(&mut self, context: ContextId) -> Contexts {
        let session = self.session;
        let answer = self.call(|page, modules| page.switch_context(session, context, modules));
        answer.unwrap().unwrap().contexts
    }

    fn move_context(&mut self, context: ContextId) -> Contexts {
        let session = self.session;
        let answer = self.call(|page, modules| page.move_context(session, context, modules));
        answer.unwrap().unwrap().contexts
    }

    fn view_context(&mut self, context: Option<ContextId>) -> Contexts {
        let session = self.session;
        let answer = self.call(|page, modules| page.view_context(session, context, modules));
        answer.unwrap().unwrap().contexts
    }
}

#[test]
fn a_new_context_starts_once_the_current_one_has_a_message() {
    let mut f = Fixture::new();
    let empty = f.on_screen().contexts;
    assert!(!empty.can_start);
    assert_eq!(empty.start_label, "This context is empty");
    assert_eq!(empty.current_label.as_deref(), Some("start"));
    f.new_context();
    assert_eq!(f.queued(), []);

    f.asks("fix the flaky test\nplease");
    let used = f.synced().unwrap().contexts;
    assert!(used.can_start);
    assert_eq!(used.start_label, "Clear the agent's context");
    assert_eq!(used.rows[0].label, "start · fix the flaky test");

    let started = f.new_context();
    assert_eq!(started.start_label, "new context queued");
    let current: Vec<_> = started.rows.iter().map(|row| row.current).collect();
    assert_eq!(current, [false, true]);
    assert_eq!(started.rows[1].outgoing_label.as_deref(), Some("queued"));

    // A second tap: the new one is empty.
    f.new_context();
    assert!(matches!(f.queued()[..], [CommandKind::ClearContext { .. }]));
}

#[test]
fn switching_back_is_queued_once_and_only_to_a_listed_context() {
    let mut f = Fixture::new();
    f.on_screen();
    f.asks("fix it");
    let start = f.start();
    let rows = f.new_context().rows;
    assert_eq!((rows[0].can_switch, rows[1].can_switch), (true, false));

    f.switch_context(rows[1].id);
    f.switch_context(ContextId::new());
    assert_eq!(f.queued().len(), 1, "the current one, and an unknown one");

    let back = f.switch_context(start);
    assert_eq!(back.switch_label.as_deref(), Some("switch queued"));
    assert!(back.rows[0].current);
    f.switch_context(start);
    let queued = f.queued();
    assert!(
        matches!(
            queued[..],
            [
                CommandKind::ClearContext { .. },
                CommandKind::SwitchContext { context, .. },
            ] if context == start
        ),
        "{queued:?}"
    );
}

#[test]
fn viewing_a_context_narrows_the_timeline_and_the_current_one_shows_it_all() {
    let mut f = Fixture::new();
    f.on_screen();
    f.asks("fix it");
    let start = f.start();
    let rows = f.new_context().rows;
    let current = rows[1].id;
    assert_eq!((rows[0].can_view, rows[1].can_view), (true, false));

    let unknown = f.view_context(Some(ContextId::new()));
    assert_eq!(unknown.viewing_hint, None, "not listed");

    let narrowed = f.view_context(Some(start));
    let hint = narrowed.viewing_hint.unwrap();
    assert!(
        hint.starts_with("Viewing start — messages go to "),
        "{hint}"
    );
    let rows = &narrowed.rows;
    assert_eq!((rows[0].can_view, rows[1].can_view), (false, true));

    assert_eq!(f.view_context(Some(current)).viewing_hint, None);
    f.view_context(Some(start));
    assert_eq!(f.view_context(None).viewing_hint, None);
}

#[test]
fn a_context_viewed_that_becomes_the_current_one_can_be_left() {
    let mut f = Fixture::new();
    f.on_screen();
    f.asks("fix it");
    let start = f.start();
    f.new_context();
    f.view_context(Some(start));
    let back = f.switch_context(start);
    assert_eq!(back.viewing_hint, None);
    assert!(back.rows[0].can_view, "the timeline is still narrowed");
    assert!(!f.view_context(Some(start)).rows[0].can_view);
}

#[test]
fn a_context_moves_once_its_agent_answered_and_a_queued_move_can_be_discarded() {
    let mut f = Fixture::new();
    f.on_screen();
    f.asks("fix it");
    f.log(EventKind::BackgroundTasksChanged {
        tasks: vec![task("t1", None, false)],
    });
    let start = f.start();
    let row = f.move_context(start).rows.remove(0);
    assert_eq!(f.queued(), [], "no turn answered yet");
    assert!(
        matches!(&row.movement, ContextMove::Refused { reason } if reason.starts_with("can't move yet")),
        "{row:?}"
    );

    f.state_is(skywave_proto::SessionState::AgentWorking);
    f.says("done");
    let row = f.synced().unwrap().contexts.rows.remove(0);
    assert!(
        matches!(row.movement, ContextMove::Offered { warning: Some(_) }),
        "it ends the task: {row:?}"
    );

    let moved = f.move_context(start);
    f.move_context(start);
    let queued = f.queued();
    assert!(
        matches!(
            queued[..],
            [
                CommandKind::ClearContext { .. },
                CommandKind::MoveContext { context, .. },
            ] if context == start
        ),
        "{queued:?}"
    );
    let row = &moved.rows[0];
    assert!(row.can_discard_move);
    assert!(
        matches!(&row.movement, ContextMove::Refused { reason } if reason.contains("on its way")),
        "{row:?}"
    );

    let session = f.session;
    let kept = f
        .call(|page, modules| page.discard_move(session, start, modules))
        .unwrap()
        .unwrap();
    assert!(!kept.contexts.rows[0].can_discard_move);
    assert!(matches!(f.queued()[..], [CommandKind::ClearContext { .. }]));
}

#[test]
fn a_moved_context_names_where_it_went_and_takes_no_messages() {
    let mut f = Fixture::new();
    f.on_screen();
    f.asks("fix it");
    let new = SessionId::new();
    f.create(new);
    f.log(EventKind::ContextMoved { to: new, by: f.me });
    let mut shown = f.synced().unwrap();
    assert_eq!(shown.opened, None, "another device moved it");
    let row = shown.contexts.rows.remove(0);
    assert_eq!(
        row.movement,
        ContextMove::Moved {
            to: new,
            label: "moved → “work”".into(),
        }
    );
    assert!(!row.can_switch);
}

impl Fixture {
    /// Has the agent answer a turn in the session, so its context can move.
    fn turn_answered(&self) {
        self.asks("fix it");
        self.state_is(skywave_proto::SessionState::AgentWorking);
        self.says("done");
    }
}

#[test]
fn a_context_this_page_moved_names_its_new_session_once_logged() {
    let mut f = Fixture::new();
    f.on_screen();
    f.turn_answered();
    let (session, start) = (f.session, f.start());
    assert!(matches!(
        f.synced().unwrap().contexts.rows[0].movement,
        ContextMove::Offered { .. }
    ));
    let moved = f.call(|page, modules| page.move_context(session, start, modules));
    assert_eq!(moved.unwrap().unwrap().opened, None, "not logged yet");

    let new = SessionId::new();
    f.create(new);
    assert_eq!(f.synced().and_then(|shown| shown.opened), None);
    f.log(EventKind::ContextMoved { to: new, by: f.me });
    assert_eq!(f.synced().unwrap().opened, Some(new));
    assert_eq!(f.open().opened, None, "until the next Open");
}

#[test]
fn a_move_that_lands_with_the_page_on_another_session_names_none() {
    let mut f = Fixture::new();
    f.on_screen();
    f.turn_answered();
    let (session, start) = (f.session, f.start());
    f.synced();
    f.call(|page, modules| page.move_context(session, start, modules))
        .unwrap();
    let other = SessionId::new();
    f.create(other);
    f.call(|page, modules| page.open(2, other, Instant::now(), modules));

    let new = SessionId::new();
    f.create(new);
    f.log(EventKind::ContextMoved { to: new, by: f.me });
    f.open();
    let back = f.synced().and_then(|shown| shown.opened);
    assert_eq!(back, None, "back on the source, nothing opens");
}

#[test]
fn a_change_of_the_contexts_that_can_t_be_saved_names_the_context() {
    let mut f = Fixture::new();
    f.on_screen();
    f.asks("fix it");
    let (session, start) = (f.session, f.start());
    f.new_context();
    f.core.db().refuse_writes().unwrap();
    let refused = f.call(|page, modules| page.switch_context(session, start, modules));
    assert_eq!(
        refused,
        Err(SessionPageError::ContextNotSwitched {
            context: "start · fix it".into()
        })
    );
    assert_eq!(f.synced(), None);
}

impl Fixture {
    fn show_view(&mut self, view: ViewKind) -> Answer {
        let session = self.session;
        self.call(|page, modules| page.show_view(session, view, Instant::now(), modules))
    }

    /// Opens the page of the subagent `call` started, over the session's.
    fn open_subagent(&mut self, call: CallId) -> Shown {
        let session = self.session;
        self.call(|page, modules| page.open_subagent(2, session, call, Instant::now(), modules))
            .screen()
            .shown
    }

    /// How often this device asked which devices there are.
    fn listings(&self) -> usize {
        self.queued()
            .iter()
            .filter(|kind| matches!(kind, CommandKind::Screen { .. }))
            .count()
    }
}

/// The view on and the tabs offered.
fn tabs_of(shown: &Shown) -> (ViewKind, Vec<ViewKind>) {
    match shown {
        Shown::Session { view, tabs } => (*view, tabs.iter().map(|tab| tab.kind).collect()),
        Shown::Subagent(_) => panic!("a subagent's view: {shown:?}"),
    }
}

fn subagent_of(shown: Shown) -> ShownSubagent {
    match shown {
        Shown::Subagent(subagent) => subagent,
        Shown::Session { .. } => panic!("the session's view: {shown:?}"),
    }
}

#[test]
fn the_tabs_are_what_the_server_offers() {
    use ViewKind::{Chat, Screen, Shell};
    let mut f = Fixture::new();
    // A lone Chat tab is not offered: there is nothing to switch to.
    assert_eq!(tabs_of(&f.on_screen().shown), (Chat, vec![]));
    for view in [Shell, Screen] {
        let shown = f.show_view(view).unwrap().unwrap().shown;
        assert_eq!(tabs_of(&shown), (Chat, vec![]), "not offered");
    }
    f.hello_offering(false, true);
    let all = vec![Chat, Shell, Screen];
    assert_eq!(tabs_of(&f.synced().unwrap().shown), (Chat, all.clone()));
    let shown = f.show_view(Shell).unwrap().unwrap().shown;
    assert_eq!(tabs_of(&shown), (Shell, all));

    // The server stopped running commands: shell mode can still be left.
    f.hello_offering(false, false);
    let shown = f.synced().unwrap().shown;
    assert_eq!(tabs_of(&shown), (Shell, vec![Chat, Shell]));
    let shown = f.show_view(Chat).unwrap().unwrap().shown;
    assert_eq!(tabs_of(&shown), (Chat, vec![]));
}

#[test]
fn the_app_screen_lies_over_the_mode_and_asks_for_the_devices_once() {
    use ViewKind::{Chat, Screen, Shell};
    let mut f = Fixture::new();
    f.on_screen();
    f.hello_offering(false, true);
    let on = |answer: Answer| tabs_of(&answer.unwrap().unwrap().shown).0;
    assert_eq!(on(f.show_view(Shell)), Shell);
    assert_eq!(on(f.show_view(Screen)), Screen);
    assert_eq!(on(f.show_view(Screen)), Screen);
    assert_eq!(f.listings(), 1);
    // Another page of the session was over this one, and went.
    assert_eq!(tabs_of(&f.open().shown).0, Screen);
    assert_eq!(on(f.show_view(Shell)), Shell);
    assert_eq!(on(f.show_view(Screen)), Screen);
    assert_eq!(f.listings(), 1, "the first one still waits");
    assert_eq!(on(f.show_view(Chat)), Chat);

    // Leaving the session closes it.
    assert_eq!(on(f.show_view(Screen)), Screen);
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    assert_eq!(tabs_of(&f.open().shown).0, Chat);
}

#[test]
fn an_app_screen_that_can_t_be_opened_leaves_the_view_shown() {
    let mut f = Fixture::new();
    f.on_screen();
    f.hello_offering(false, true);
    f.synced();
    f.core.db().refuse_writes().unwrap();
    assert_eq!(
        f.show_view(ViewKind::Screen),
        Err(SessionPageError::AppScreenNotOpened)
    );
    assert_eq!(tabs_of(&f.open().shown).0, ViewKind::Chat);
}

#[test]
fn a_subagents_view_says_whose_it_is_and_has_no_tabs() {
    let mut f = Fixture::new();
    f.hello_offering(false, true);
    f.on_screen();
    f.state_is(LogState::AgentWorking);
    let outer = f.calls(None, "Agent", ToolKind::Subagent, "Review");
    f.log(EventKind::BackgroundTasksChanged {
        tasks: vec![BackgroundTask {
            call: Some(outer),
            kind: TaskKind::Subagent,
            ..task("t1", None, false)
        }],
    });
    let inner = f.calls(Some(outer), "Agent", ToolKind::Subagent, "Explore");
    let shell = f.calls(None, "Bash", ToolKind::Shell, "ls");
    f.show_view(ViewKind::Shell).unwrap();

    let title = f.open().frame.title;
    let shown = subagent_of(f.open_subagent(outer));
    assert_eq!((shown.call, shown.title.as_str()), (outer, "Review"));
    assert_eq!(shown.trail, title);
    assert!(shown.live);
    assert_eq!(shown.task, Some(TaskId("t1".into())));

    let shown = subagent_of(f.open_subagent(inner));
    assert_eq!((shown.call, shown.title.as_str()), (inner, "Explore"));
    assert_eq!(shown.trail, format!("{title} › Review"));
    assert_eq!(shown.task, None, "it ends with the turn");

    // A call that started none, and a tab, change nothing here.
    assert_eq!(subagent_of(f.open_subagent(shell)).call, inner);
    let shown = f.show_view(ViewKind::Chat).unwrap().unwrap().shown;
    assert_eq!(subagent_of(shown).call, inner);

    // Back on the page under: the outer subagent's, then the session's own.
    assert_eq!(subagent_of(f.open_subagent(outer)).call, outer);
    assert_eq!(tabs_of(&f.open().shown).0, ViewKind::Shell);
}

impl Fixture {
    fn attach(&mut self, sources: Vec<AttachSource>) -> Attachments {
        let session = self.session;
        self.call(|page, modules| page.attach(session, sources, modules))
            .unwrap()
            .unwrap()
            .attachments
    }

    /// What the engine was asked to prepare, by number.
    fn asked(&self, requests: &std::sync::mpsc::Receiver<Request>) -> Vec<(u64, AttachSource)> {
        requests
            .try_iter()
            .filter_map(|request| match request {
                Request::PrepareAttachment { req, source } => Some((req, source)),
                _ => None,
            })
            .collect()
    }

    fn prepared(&mut self, req: u64, prepared: Result<Attached, String>) {
        self.call(|page, modules| page.attachment_prepared(req, prepared, Instant::now(), modules));
    }
}

fn from_disk(name: &str) -> AttachSource {
    AttachSource::File(format!("/pictures/{name}").into())
}

fn image(tag: u8, size: u64) -> Attached {
    Attached::Image(skywave_replica::AttachedImage {
        sha256: ContentHash::of(&[tag]),
        media_type: skywave_replica::ImageType::Png,
        size,
        width: 1,
        height: 1,
    })
}

fn file(name: &str) -> Attached {
    Attached::File(skywave_replica::AttachedFile {
        sha256: ContentHash::of(name.as_bytes()),
        name: name.into(),
        size: 2048,
        replace: None,
    })
}

#[test]
fn what_is_picked_is_prepared_then_attached_and_can_be_removed() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.open();
    let shown = f.attach(vec![from_disk("a.png"), from_disk("notes.pdf")]);
    assert_eq!((shown.preparing, shown.images.len()), (2, 0));
    let asked = f.asked(&requests);
    assert_eq!(asked[0].1, from_disk("a.png"));
    assert_eq!(asked[1].1, from_disk("notes.pdf"));

    f.prepared(asked[0].0, Ok(image(1, 1024)));
    f.prepared(asked[1].0, Ok(file("notes.pdf")));
    // The same answer again is to nothing asked.
    f.prepared(asked[0].0, Ok(image(2, 1024)));
    let shown = f.open().attachments;
    assert_eq!(shown.preparing, 0);
    assert_eq!(shown.images.len(), 1);
    let sha256 = ContentHash::of(&[1]);
    assert_eq!(shown.images[0].sha256, sha256);
    assert!(shown.images[0].path.ends_with(sha256.to_hex()));
    assert_eq!(shown.files[0].name, "notes.pdf");
    assert!(!shown.files[0].replaces);

    let session = f.session;
    for _ in 0..2 {
        let shown = f
            .call(|page, modules| page.detach_image(session, sha256, modules))
            .unwrap()
            .unwrap();
        assert!(shown.attachments.images.is_empty());
    }
    let shown = f
        .call(|page, modules| page.detach_file(session, "notes.pdf".into(), modules))
        .unwrap()
        .unwrap();
    assert_eq!(shown.attachments, Attachments::default());
}

#[test]
fn a_pasted_image_past_the_cap_is_refused_unprepared() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.open();
    let paste = |tag| AttachSource::Bytes(vec![tag]);
    f.attach((0..7).map(paste).collect());
    for (tag, (req, _)) in (0..).zip(f.asked(&requests)) {
        f.prepared(req, Ok(image(tag, 1)));
    }
    // Positive control: the eighth has room, and counts while it is prepared.
    let shown = f.attach(vec![paste(7), paste(8)]);
    assert_eq!((shown.images.len(), shown.preparing), (7, 1));
    assert_eq!(shown.refusals.len(), 1);
    assert!(shown.refusals[0].starts_with("The pasted image was not attached: a message takes"));
    let eighth = f.asked(&requests);
    assert_eq!(eighth.len(), 1);

    // A file turns out to be an image only once prepared.
    let shown = f.attach(vec![from_disk("ninth.png")]);
    assert!(shown.refusals.is_empty(), "the next try clears them");
    let ninth = f.asked(&requests);
    f.prepared(eighth[0].0, Ok(image(7, 1)));
    f.prepared(ninth[0].0, Ok(image(8, 1)));
    let shown = f.open().attachments;
    assert_eq!((shown.images.len(), shown.preparing), (8, 0));
    assert!(shown.refusals[0].starts_with("“ninth.png” was not attached"));
}

#[test]
fn a_file_of_a_name_already_attached_and_images_too_large_together_are_refused() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.open();
    let most = skywave_proto::limits::ATTACHMENTS_MAX_TOTAL_BYTES;
    let names = ["n.pdf", "n.pdf", "big.png", "more.png"];
    f.attach(names.map(from_disk).into());
    let made = [file("n.pdf"), file("n.pdf"), image(1, most), image(2, 1)];
    for ((req, _), made) in f.asked(&requests).into_iter().zip(made) {
        f.prepared(req, Ok(made));
    }
    let shown = f.open().attachments;
    assert_eq!((shown.files.len(), shown.images.len()), (1, 1));
    let [name, size] = shown.refusals.as_slice() else {
        panic!("{:?}", shown.refusals);
    };
    assert!(name.contains("has a file of that name"), "{name}");
    assert!(size.starts_with("“more.png”"), "{size}");
}

#[test]
fn a_refusal_that_comes_while_the_page_is_closed_shows_at_the_next_open() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.open();
    f.attach(vec![from_disk("gone.pdf"), from_disk("notes.pdf")]);
    let asked = f.asked(&requests);
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    f.prepared(asked[0].0, Err("the file could not be read: gone".into()));
    f.core.db().refuse_writes().unwrap();
    f.prepared(asked[1].0, Ok(file("notes.pdf")));
    let shown = f.open().attachments;
    assert_eq!(
        shown.refusals,
        [
            "“gone.pdf” was not attached: the file could not be read: gone.",
            "“notes.pdf” was not attached: this device could not save it. Attach it again.",
        ]
    );
    assert!(shown.files.is_empty());
    // Seen there, so it goes with the page.
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    assert!(f.open().attachments.refusals.is_empty());
}

#[test]
fn an_attachment_that_can_t_be_removed_stays() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.open();
    f.attach(vec![from_disk("notes.pdf")]);
    let asked = f.asked(&requests);
    f.prepared(asked[0].0, Ok(file("notes.pdf")));
    f.core.db().refuse_writes().unwrap();
    let session = f.session;
    let name = String::from("notes.pdf");
    assert_eq!(
        f.call(|page, modules| page.detach_file(session, name.clone(), modules)),
        Err(SessionPageError::FileNotDetached { name })
    );
    assert_eq!(f.open().attachments.files.len(), 1);
}

#[test]
fn a_command_carries_no_attachments() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.on_screen();
    f.hello_offering(false, true);
    f.attach(vec![from_disk("notes.pdf")]);
    let asked = f.asked(&requests);
    f.prepared(asked[0].0, Ok(file("notes.pdf")));
    let shown = f.show_view(ViewKind::Shell).unwrap().unwrap();
    assert_eq!(shown.attachments, Attachments::default());
    let shown = f.show_view(ViewKind::Chat).unwrap().unwrap();
    assert_eq!(shown.attachments.files.len(), 1);
}

impl Fixture {
    fn type_in(&mut self, rev: u32, text: &str, away: bool, now: Instant) -> Option<SessionScreen> {
        let session = self.session;
        let edit = DraftEdit {
            rev,
            text: text.into(),
            cursor: text.chars().count(),
        };
        self.call(|page, modules| page.edit_draft(session, edit, away, now, modules))
    }

    fn send(&mut self, rev: u32) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.send(session, rev, Instant::now(), modules))
            .unwrap()
            .unwrap()
    }

    /// The text of the core's draft of the composer's mode.
    fn saved_draft(&self) -> Option<String> {
        let view = self.core.session_composer(self.session).unwrap();
        view.draft.map(|draft| draft.text)
    }

    fn messages(&self) -> Vec<String> {
        let queued = self.queued().into_iter();
        queued
            .filter_map(|kind| match kind {
                CommandKind::SendMessage { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn a_message_is_sent_once_however_often_send_is_tapped() {
    let mut f = Fixture::new();
    let rev = f.open().composer.rev;
    let now = Instant::now();
    let lit = f.type_in(rev, "hi", false, now).unwrap();
    assert!(lit.composer.can_send, "the send button lights");
    assert_eq!(
        f.type_in(rev, "hi!", false, now),
        None,
        "only the field changed"
    );

    let shown = f.send(rev);
    assert_eq!(f.messages(), ["hi!"]);
    assert_eq!(shown.composer.text, "");
    assert_ne!(shown.composer.rev, rev, "the field is emptied");
    assert!(!shown.composer.can_send);

    // A second tap names the field as it was before the send.
    f.send(rev);
    f.send(shown.composer.rev);
    assert_eq!(f.messages(), ["hi!"]);
}

#[test]
fn an_edit_of_a_field_filled_since_changes_nothing() {
    let mut f = Fixture::new();
    let old = f.open().composer.rev;
    // Opened again, the field is filled anew.
    let rev = f.open().composer.rev;
    assert_ne!(rev, old);
    let now = Instant::now();
    assert_eq!(f.type_in(old, "late", false, now), None);
    f.type_in(rev, "typed", false, now);
    assert_eq!(f.type_in(old, "late", false, now), None);
    assert_eq!(f.open().composer.text, "typed");
}

#[test]
fn a_draft_is_saved_once_typing_pauses_or_at_once_while_away() {
    let mut f = Fixture::new();
    let rev = f.open().composer.rev;
    let now = Instant::now();
    f.type_in(rev, "draft", false, now);
    assert_eq!(f.saved_draft(), None, "not while typing");
    let due = f
        .call(|page, modules| page.next_wake(now, modules.core))
        .unwrap();
    assert_eq!(due, now + skywave_present::policy::DRAFT_SAVE_AFTER);
    f.call(|page, modules| page.save_due(due, modules));
    assert_eq!(f.saved_draft().as_deref(), Some("draft"));
    assert_eq!(
        f.call(|page, modules| page.next_wake(now, modules.core)),
        None
    );

    f.type_in(rev, "draft, away", true, now);
    assert_eq!(f.saved_draft().as_deref(), Some("draft, away"));
    assert_eq!(
        f.call(|page, modules| page.next_wake(now, modules.core)),
        None
    );
}

#[test]
fn closing_the_page_saves_its_draft() {
    let mut f = Fixture::new();
    let rev = f.open().composer.rev;
    f.type_in(rev, "left", false, Instant::now());
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    assert_eq!(f.saved_draft().as_deref(), Some("left"));
}

#[test]
fn a_message_waits_for_an_attachment_being_prepared() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    let rev = f.open().composer.rev;
    f.type_in(rev, "look", false, Instant::now());
    f.attach(vec![from_disk("a.png")]);

    let shown = f.send(rev);
    assert!(f.messages().is_empty());
    assert!(!shown.composer.can_send);
    assert!(shown.composer.send_note.is_some());
    assert_eq!(shown.composer.text, "look", "kept to send later");

    let asked = f.asked(&requests);
    f.prepared(asked[0].0, Ok(image(1, 1024)));
    let shown = f.send(rev);
    assert_eq!(f.messages(), ["look"]);
    assert_eq!(shown.attachments, Attachments::default());
}

#[test]
fn a_shell_command_runs_and_its_condition_goes_back_to_always() {
    let mut f = Fixture::new();
    f.hello_offering(false, true);
    f.on_screen();
    let rev = f.show_view(ViewKind::Shell).unwrap().unwrap().composer.rev;
    let session = f.session;
    let shown = f
        .call(|page, modules| page.cycle_condition(session, Instant::now(), modules))
        .unwrap()
        .unwrap();
    assert!(shown.composer.prompt.unwrap().when_label.is_some());
    f.type_in(rev, "make", false, Instant::now());
    let shown = f.send(rev);
    assert!(matches!(
        f.queued().as_slice(),
        [.., CommandKind::RunShell { command, .. }] if command == "make"
    ));
    assert_eq!(shown.composer.prompt.unwrap().when_label, None);
}

impl Fixture {
    /// The composer as `op`, an operation of the page on its session, answers.
    fn composer_after(
        &mut self,
        op: impl FnOnce(&mut SessionPage, SessionId, SessionModules<'_>) -> Answer,
    ) -> ComposerScreen {
        let session = self.session;
        self.call(|page, modules| op(page, session, modules))
            .unwrap()
            .unwrap()
            .composer
    }

    fn recall(&mut self, older: bool) -> ComposerScreen {
        self.composer_after(|page, session, modules| {
            page.recall(session, older, Instant::now(), modules)
        })
    }

    /// Types `text` with the cursor `cursor` chars in, in the field filled at
    /// `rev`; the composer as it then stands.
    fn type_at(&mut self, rev: u32, text: &str, cursor: usize) -> ComposerScreen {
        let session = self.session;
        let edit = DraftEdit {
            rev,
            text: text.into(),
            cursor,
        };
        self.call(|page, modules| page.edit_draft(session, edit, false, Instant::now(), modules));
        self.shown_composer()
    }

    /// The composer of the screen the page showed last, a keystroke's patch in.
    fn shown_composer(&self) -> ComposerScreen {
        let State::Open { shown, .. } = &self.page.state else {
            panic!("the page is closed");
        };
        (**shown).clone().expect("nothing shown").composer
    }

    /// Logs the shell command `command`, sent by this device, in `session`.
    fn ran_in(&self, session: SessionId, command: &str) {
        let event = Event {
            session_id: session,
            at: chrono::Utc::now(),
            command_id: Some(skywave_proto::CommandId::new()),
            context: ContextId::first_of(session),
            kind: EventKind::ShellRequested {
                command: command.into(),
                when: skywave_replica::RunWhen::Always,
                by: self.me,
            },
        };
        self.seam
            .apply_events(&EventBatch {
                from: Seq(self.seam.cursor().unwrap().0 + 1),
                events: vec![event],
            })
            .unwrap();
    }

    /// The composer in shell mode, on the session's screen.
    fn in_shell(&mut self) -> ComposerScreen {
        self.hello_offering(false, true);
        self.on_screen();
        let composer = self.show_view(ViewKind::Shell).unwrap().unwrap().composer;
        assert_eq!(composer.mode, ComposerMode::Shell);
        composer
    }
}

#[test]
fn a_new_session_here_keeps_the_draft_typed_just_before() {
    let mut f = Fixture::new();
    let screen = f.on_screen();
    f.type_in(screen.composer.rev, "unsent", false, Instant::now());
    assert_eq!(f.saved_draft(), None, "still within the debounce");
    let session = f.session;
    let new = screen.frame.next_session;
    f.call(|page, modules| {
        page.create_like(session, new, SessionId::new(), Instant::now(), modules)
    })
    .unwrap();
    let view = f.core.session_composer(session).unwrap();
    assert_eq!(
        view.draft.map(|draft| draft.text).as_deref(),
        Some("unsent")
    );
}

#[test]
fn earlier_messages_are_recalled_and_what_was_written_comes_back() {
    let mut f = Fixture::new();
    let mut rev = f.on_screen().composer.rev;
    for message in ["oldest", "123\n123", "newest"] {
        f.type_in(rev, message, false, Instant::now());
        rev = f.send(rev).composer.rev;
    }
    f.type_in(rev, "123\n123\n1", false, Instant::now());
    let shown = f.recall(true);
    assert_eq!(shown.text, "newest");
    assert_eq!(shown.history_label.as_deref(), Some("1 of 3"));
    let shown = f.recall(true);
    assert_eq!(shown.text, "123\n123");
    assert_eq!(shown.history_label.as_deref(), Some("2 of 3"));
    // Up inside a recalled message of several lines moves the caret only.
    let shown = f.type_at(shown.rev, "123\n123", 3);
    assert_eq!(shown.history_label.as_deref(), Some("2 of 3"));
    let shown = f.recall(true);
    assert_eq!(shown.text, "oldest");
    assert_eq!(shown.history_label.as_deref(), Some("3 of 3"));
    for _ in 0..3 {
        f.recall(false);
    }
    let shown = f.shown_composer();
    assert_eq!(shown.text, "123\n123\n1");
    assert_eq!(shown.history_label, None);

    // An edit of the text ends browsing.
    let shown = f.recall(true);
    let shown = f.type_at(shown.rev, "newest!", 7);
    assert_eq!(shown.history_label, None);
    assert_eq!(f.recall(false).text, "newest!");
}

#[test]
fn a_mode_switch_saves_what_was_typed_under_the_old_mode_and_shows_the_other() {
    let mut f = Fixture::new();
    f.hello_offering(false, true);
    let rev = f.on_screen().composer.rev;
    f.type_in(rev, "half a message", false, Instant::now());
    let shell = f.show_view(ViewKind::Shell).unwrap().unwrap().composer;
    assert_eq!((shell.mode, shell.text.as_str()), (ComposerMode::Shell, ""));
    // The replica's draft of the mode shown.
    let draft = |f: &Fixture| {
        let composer = f.core.session_composer(f.session).unwrap();
        composer.draft.map(|draft| draft.text)
    };
    f.type_in(shell.rev, "make", false, Instant::now());
    let chat = f.show_view(ViewKind::Chat).unwrap().unwrap().composer;
    assert_eq!(
        (chat.mode, chat.text.as_str()),
        (ComposerMode::Agent, "half a message")
    );
    assert_eq!(draft(&f).as_deref(), Some("half a message"));
    let shell = f.show_view(ViewKind::Shell).unwrap().unwrap().composer;
    assert_eq!(shell.text, "make");
    assert_eq!(draft(&f).as_deref(), Some("make"));
}

#[test]
fn the_history_picker_spans_sessions_and_puts_a_command_in_without_running_it() {
    let mut f = Fixture::new();
    let session = f.session;
    let opened = |f: &mut Fixture| {
        f.composer_after(|page, session, modules| {
            page.open_history_search(session, Instant::now(), modules)
        })
    };
    f.ran_in(session, "ls -la");
    f.hello_offering(false, true);
    f.on_screen();
    assert_eq!(opened(&mut f).history_search, None, "not in agent mode");

    let rev = f.in_shell().rev;
    let other = SessionId::new();
    f.create(other);
    f.ran_in(other, "git stash");
    let picker = opened(&mut f).history_search.unwrap();
    let commands: Vec<_> = picker.rows.iter().map(|row| row.command.as_str()).collect();
    assert_eq!(commands, ["git stash", "ls -la"]);
    assert_eq!(
        (picker.selected, picker.count_label.as_str()),
        (Some(0), "2/2")
    );

    let picker = f.type_at(rev, "gsh", 3).history_search.unwrap();
    assert_eq!(picker.rows.len(), 1);
    assert_eq!(picker.rows[0].matched, [0, 4, 8]);

    let picker = f.type_at(rev, "", 0).history_search.unwrap();
    assert_eq!(picker.selected, Some(0));
    let moved = |f: &mut Fixture| {
        f.composer_after(|page, session, modules| {
            page.move_history_search(session, true, Instant::now(), modules)
        })
    };
    moved(&mut f);
    let picker = moved(&mut f).history_search.unwrap();
    assert_eq!(picker.selected, Some(1), "clamped");
    let shown = f.composer_after(|page, session, modules| {
        page.accept_history_search(session, None, Instant::now(), modules)
    });
    assert_eq!(shown.text, "ls -la");
    assert_eq!(shown.history_search, None);
    assert!(f.queued().is_empty(), "nothing runs");

    opened(&mut f);
    let shown = f.show_view(ViewKind::Chat).unwrap().unwrap().composer;
    assert_eq!(shown.history_search, None, "it goes with shell mode");
}

#[test]
fn a_snippet_is_saved_from_the_composer_and_put_in_at_the_cursor() {
    let mut f = Fixture::new();
    let rev = f.on_screen().composer.rev;
    f.type_in(rev, "run the tests", false, Instant::now());
    f.composer_after(|page, session, modules| {
        page.save_as_snippet(session, "tests".into(), Instant::now(), modules)
    });
    f.type_in(rev, "commit this\nand push", false, Instant::now());
    let shown = f.composer_after(|page, session, modules| {
        page.save_as_snippet(session, " ".into(), Instant::now(), modules)
    });
    let labels: Vec<_> = shown.snippets.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["commit this", "tests"]);
    assert!(shown.can_save_snippet);
    f.type_in(rev, "  ", false, Instant::now());
    assert!(!f.shown_composer().can_save_snippet, "blank");

    let tests = shown.snippets[1].id;
    f.type_at(rev, "😀: now", 2);
    let shown = f.composer_after(|page, session, modules| {
        page.insert_snippet(session, tests, Instant::now(), modules)
    });
    assert_eq!(
        (shown.text.as_str(), shown.cursor),
        ("😀:run the tests now", 15)
    );
    assert_ne!(shown.rev, rev, "the field is set");
    assert_eq!(shown.snippets[0].label, "tests", "used, so first");
    assert_eq!(f.saved_draft().as_deref(), Some("😀:run the tests now"));
}

#[test]
fn a_snippet_is_edited_and_deleted_from_the_composer_and_a_gone_one_changes_nothing() {
    let mut f = Fixture::new();
    let rev = f.on_screen().composer.rev;
    f.type_in(rev, "run the tests", false, Instant::now());
    let shown = f.composer_after(|page, session, modules| {
        page.save_as_snippet(session, "tests".into(), Instant::now(), modules)
    });
    let tests = shown.snippets[0].id;

    let shown = f.composer_after(|page, session, modules| {
        page.edit_snippet(
            session,
            tests,
            "all".into(),
            "run every test".into(),
            Instant::now(),
            modules,
        )
    });
    let row = &shown.snippets[0];
    assert_eq!(
        (row.name.as_deref(), row.text.as_str()),
        (Some("all"), "run every test")
    );

    f.type_in(rev, "commit this", false, Instant::now());
    f.composer_after(|page, session, modules| {
        page.save_as_snippet(session, "commit".into(), Instant::now(), modules)
    });
    let shown = f.composer_after(|page, session, modules| {
        page.delete_snippet(session, tests, Instant::now(), modules)
    });
    let labels: Vec<_> = shown.snippets.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["commit"]);
    let commit = shown.snippets[0].id;
    let gone = f.composer_after(|page, session, modules| {
        page.edit_snippet(
            session,
            tests,
            String::new(),
            "back".into(),
            Instant::now(),
            modules,
        )
    });
    assert_eq!(gone.snippets.len(), 1, "a gone snippet is not made again");

    f.core.db().refuse_writes().unwrap();
    let session = f.session;
    let refused =
        f.call(|page, modules| page.delete_snippet(session, commit, Instant::now(), modules));
    assert_eq!(refused, Err(SessionPageError::SnippetNotDeleted));
}

#[test]
fn a_saved_shell_command_lists_in_shell_mode_and_runs_as_it_is() {
    let mut f = Fixture::new();
    let rev = f.in_shell().rev;
    f.type_in(rev, "make test", false, Instant::now());
    let shown = f.composer_after(|page, session, modules| {
        page.save_as_snippet(session, "tests".into(), Instant::now(), modules)
    });
    let command = shown.snippets[0].id;
    f.type_in(rev, "half", false, Instant::now());
    let shown = f.composer_after(|page, session, modules| {
        page.run_snippet(session, command, Instant::now(), modules)
    });
    assert!(matches!(
        f.queued().as_slice(),
        [CommandKind::RunShell { command, .. }] if command == "make test"
    ));
    assert_eq!(shown.text, "half", "what is written stays");
    let chat = f.show_view(ViewKind::Chat).unwrap().unwrap().composer;
    assert!(chat.snippets.is_empty(), "not among the messages");
}

#[test]
fn a_transcript_goes_in_at_the_cursor_once_and_ends_its_transcription() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    assert_eq!(f.on_screen().composer.microphone, Microphone::Off);
    f.hello_with(false, false, true);
    let offered = f.synced().unwrap().composer;
    assert_eq!(offered.microphone, Microphone::Offered);
    let rev = offered.rev;
    let recording = f._dir.path().join("recording.m4a");
    std::fs::write(&recording, b"audio").unwrap();
    let path = recording.clone();
    let shown = f.composer_after(|page, session, modules| {
        page.transcribe(session, path, Instant::now(), modules)
    });
    assert_eq!(shown.transcription, Some(Transcription { failure: None }));
    assert_eq!(shown.microphone, Microphone::Busy, "none starts");
    let req = requests
        .try_iter()
        .find_map(|request| match request {
            skywave_replica::Request::Transcribe { req, .. } => Some(req),
            _ => None,
        })
        .expect("no transcription asked for");
    // Typed while it was transcribing, not saved: kept.
    f.type_at(rev, "please run now", 11);

    f.seam.transcribed(
        req,
        Ok(skywave_proto::TranscribeResult::Text {
            text: "the tests".into(),
        }),
    );
    let shown = f.synced().unwrap().composer;
    assert_eq!(
        (shown.text.as_str(), shown.cursor),
        ("please run the tests now", 20)
    );
    assert_eq!(shown.transcription, None);
    assert_eq!(f.saved_draft().as_deref(), Some("please run the tests now"));
    assert_eq!(
        f.core.session_composer(f.session).unwrap().transcription,
        None
    );
    // Synced again, it is not put in twice.
    f.synced();
    assert_eq!(f.open().composer.text, "please run the tests now");
}

impl Fixture {
    /// Logs a finished call of the agent's titled `title`; with `blob`, the
    /// whole of its display body is that blob, which no download asked for.
    fn ran(&self, title: &str, blob: Option<BlobId>) {
        let body = blob.map(|id| skywave_proto::Body {
            format: skywave_proto::BodyFormat::Text,
            preview: "line 1\n".into(),
            lines: 400,
            full: Some(skywave_proto::Full::Blob(skywave_proto::BlobRef {
                id,
                size: 4096,
                sha256: ContentHash::of(title.as_bytes()),
            })),
        });
        let call = CallId::new();
        self.log(EventKind::ToolCall(ToolCall {
            call: Some(call),
            parent: None,
            name: "Bash".into(),
            display: ToolDisplay {
                kind: ToolKind::Shell,
                title: title.into(),
                detail: None,
                body,
            },
            input: None,
        }));
        self.log(EventKind::ToolResult(skywave_proto::ToolResult {
            call: Some(call),
            is_error: false,
            status: Some("exit 0".into()),
            preview: String::new(),
            lines: 0,
            output: None,
        }));
    }

    /// The rows the page shows now.
    fn rows(&mut self) -> Vec<TimelineRow> {
        self.open().rows
    }

    fn expand(&mut self, seq: Seq) -> Answer {
        let session = self.session;
        self.call(|page, modules| page.expand_item(session, seq, modules))
    }

    fn unfold(&mut self, run: Seq, unfold: bool) -> Vec<TimelineRow> {
        let session = self.session;
        self.call(|page, modules| page.unfold_steps(session, run, unfold, modules))
            .unwrap()
            .unwrap()
            .rows
    }
}

/// The row of the call titled `title`, if it shows.
fn row_of<'a>(rows: &'a [TimelineRow], title: &str) -> Option<&'a TimelineRow> {
    rows.iter()
        .find(|row| row.tool.as_ref().is_some_and(|tool| tool.title == title))
}

/// The seq of the logged item `row` stands for.
fn seq_of(row: &TimelineRow) -> Seq {
    match row.key {
        RowKey::Item(skywave_present::sections::ItemKey::Logged(seq)) => seq,
        RowKey::Item(_) | RowKey::Steps(_) | RowKey::Creating | RowKey::ShellRun(_) => {
            panic!("not a logged item: {row:?}")
        }
    }
}

/// The run of the only `Steps` row of `rows`.
fn run_of(rows: &[TimelineRow]) -> Seq {
    let runs: Vec<Seq> = rows
        .iter()
        .filter_map(|row| match row.key {
            RowKey::Steps(run) => Some(run),
            RowKey::Item(_) | RowKey::Creating | RowKey::ShellRun(_) => None,
        })
        .collect();
    assert_eq!(runs.len(), 1, "{rows:?}");
    runs[0]
}

/// The blobs the engine was asked to download, in order.
fn downloads(requests: &std::sync::mpsc::Receiver<Request>) -> Vec<BlobId> {
    requests
        .try_iter()
        .filter_map(|request| match request {
            Request::DownloadBlob(id) => Some(id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_of_steps_unfolds_and_folds_again() {
    let mut f = Fixture::new();
    f.on_screen();
    f.ran("cargo build", None);
    f.ran("cargo test", None);

    let rows = f.rows();
    let run = run_of(&rows);
    let steps = rows
        .iter()
        .find(|row| row.key == RowKey::Steps(run))
        .unwrap();
    assert_eq!(steps.steps_label.as_deref(), Some("2 steps"));
    assert!(row_of(&rows, "cargo build").is_none(), "folded");

    let rows = f.unfold(run, true);
    assert!(row_of(&rows, "cargo build").is_some());
    assert!(row_of(&rows, "cargo test").is_some());
    let rows = f.unfold(run, false);
    assert!(row_of(&rows, "cargo build").is_none());
    assert!(row_of(&f.rows(), "cargo test").is_none(), "it stays folded");
}

#[test]
fn an_expanded_item_downloads_what_it_needs_and_stays_so_over_a_subagents_view() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.on_screen();
    let blob = BlobId::new();
    f.ran("cargo test", Some(blob));
    f.ran("cargo doc", None);
    let run = run_of(&f.rows());
    f.says("Done.");
    let subagent = f.calls(None, "Agent", ToolKind::Subagent, "Review");
    let rows = f.unfold(run, true);
    let row = row_of(&rows, "cargo test").unwrap();
    assert!(row.expandable && !row.expanded);
    let seq = seq_of(row);
    assert_eq!(downloads(&requests), Vec::new());

    let rows = f.expand(seq).unwrap().unwrap().rows;
    assert!(row_of(&rows, "cargo test").unwrap().expanded);
    assert_eq!(downloads(&requests), vec![blob], "asked once");
    f.synced();
    assert_eq!(downloads(&requests), Vec::new(), "not again by itself");
    f.expand(seq).unwrap();
    assert_eq!(downloads(&requests), Vec::new(), "it waits for a slot");

    f.open_subagent(subagent);
    f.open();
    let rows = f.rows();
    assert!(
        row_of(&rows, "cargo test").unwrap().expanded,
        "still unfolded and expanded"
    );

    let session = f.session;
    let rows = f
        .call(|page, modules| page.collapse_item(session, seq, modules))
        .unwrap()
        .unwrap()
        .rows;
    assert!(!row_of(&rows, "cargo test").unwrap().expanded);
}

#[test]
fn a_synced_screen_asks_for_nothing_and_the_follow_asks() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.on_screen();
    let blob = |id, title: &str| {
        Some(skywave_proto::Full::Blob(skywave_proto::BlobRef {
            id,
            size: 4096,
            sha256: ContentHash::of(title.as_bytes()),
        }))
    };
    let (body, output, call) = (BlobId::new(), BlobId::new(), CallId::new());
    f.log(EventKind::ToolCall(ToolCall {
        call: Some(call),
        parent: None,
        name: "Bash".into(),
        display: ToolDisplay {
            kind: ToolKind::Shell,
            title: "cargo test".into(),
            detail: None,
            body: Some(skywave_proto::Body {
                format: skywave_proto::BodyFormat::Text,
                preview: "line 1\n".into(),
                lines: 400,
                full: blob(body, "body"),
            }),
        },
        input: None,
    }));
    let run = run_of(&f.rows());
    let seq = seq_of(row_of(&f.unfold(run, true), "cargo test").unwrap());
    f.expand(seq).unwrap();
    assert_eq!(downloads(&requests), vec![body]);

    // Its output comes while it is expanded.
    f.log(EventKind::ToolResult(skywave_proto::ToolResult {
        call: Some(call),
        is_error: false,
        status: Some("exit 0".into()),
        preview: "ok\n".into(),
        lines: 400,
        output: blob(output, "output"),
    }));
    assert!(f.page.synced(&f.core).is_some());
    assert_eq!(downloads(&requests), Vec::new(), "the screen only reads");
    f.follow();
    assert_eq!(downloads(&requests), vec![output], "the follow asks");
}

#[test]
fn opening_another_session_drops_what_was_expanded_and_unfolded() {
    let mut f = Fixture::new();
    f.on_screen();
    f.ran("cargo test", Some(BlobId::new()));
    f.ran("cargo doc", None);
    let run = run_of(&f.rows());
    let seq = seq_of(row_of(&f.unfold(run, true), "cargo test").unwrap());
    f.expand(seq).unwrap();

    let (first, other) = (f.session, SessionId::new());
    f.create(other);
    f.core.dispatch(Action::OpenSession(other)).unwrap();
    f.call(|page, modules| page.open(2, other, Instant::now(), modules))
        .screen();
    f.core.dispatch(Action::OpenSession(first)).unwrap();
    let rows = f
        .call(|page, modules| page.open(3, first, Instant::now(), modules))
        .screen()
        .rows;
    assert!(row_of(&rows, "cargo test").is_none(), "folded again");
    let rows = f.unfold(run, true);
    assert!(!row_of(&rows, "cargo test").unwrap().expanded);
}

impl Fixture {
    /// Logs a finished call of the agent's titled `title`, whose display body
    /// is `preview`, whole.
    fn ran_showing(&self, title: &str, preview: &str) {
        let call = CallId::new();
        self.log(EventKind::ToolCall(ToolCall {
            call: Some(call),
            parent: None,
            name: "Bash".into(),
            display: ToolDisplay {
                kind: ToolKind::Shell,
                title: title.into(),
                detail: None,
                body: Some(skywave_proto::Body {
                    format: skywave_proto::BodyFormat::Text,
                    preview: preview.into(),
                    lines: u32::try_from(preview.lines().count()).unwrap(),
                    full: None,
                }),
            },
            input: None,
        }));
        self.log(EventKind::ToolResult(skywave_proto::ToolResult {
            call: Some(call),
            is_error: false,
            status: Some("exit 0".into()),
            preview: String::new(),
            lines: 0,
            output: None,
        }));
    }

    fn open_hit(&mut self, query: &str, at: Seq) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.open_hit(session, query.into(), at, modules))
            .unwrap()
            .unwrap()
    }

    fn step_search(&mut self, older: bool) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.step_search(session, older, modules))
            .unwrap()
            .unwrap()
    }
}

/// The key of the row whose text is `text`.
fn key_of(rows: &[TimelineRow], text: &str) -> RowKey {
    rows.iter()
        .find(|row| row.text == text)
        .map(|row| row.key)
        .unwrap_or_else(|| panic!("no row {text:?} in {rows:?}"))
}

/// How the search stands: its count, whether it wrapped, and its current row.
fn standing(screen: &SessionScreen) -> (&str, bool, Option<RowKey>) {
    let search = screen.search.as_ref().expect("a search is open");
    (search.count_label.as_str(), search.wrapped, search.current)
}

#[test]
fn a_hit_marks_its_matches_and_steps_go_round_the_ends() {
    let mut f = Fixture::new();
    f.on_screen();
    f.says("needle one");
    f.says("hay");
    f.says("a needle two");
    let rows = f.rows();
    let (one, two) = (key_of(&rows, "needle one"), key_of(&rows, "a needle two"));
    assert_eq!(f.open().search, None, "no search until one opens");

    let screen = f.open_hit(
        "needle",
        seq_of(rows.iter().find(|r| r.key == two).unwrap()),
    );
    assert_eq!(standing(&screen), ("2 of 2", false, Some(two)));
    let search = screen.search.unwrap();
    assert_eq!(search.query, "needle");
    let marked: Vec<_> = search
        .hits
        .iter()
        .map(|hit| {
            let text: Vec<_> = hit.text.iter().map(|r| (r.start, r.end)).collect();
            (hit.key, text)
        })
        .collect();
    assert_eq!(marked, [(one, vec![(0, 6)]), (two, vec![(2, 8)])]);

    assert_eq!(standing(&f.step_search(true)), ("1 of 2", false, Some(one)));
    assert_eq!(
        standing(&f.step_search(true)),
        ("2 of 2", true, Some(two)),
        "older than the oldest: round to the newest, and it says so"
    );
    assert_eq!(standing(&f.step_search(false)), ("1 of 2", true, Some(one)));
    assert_eq!(
        standing(&f.step_search(false)),
        ("2 of 2", false, Some(two))
    );

    // A match that arrives is marked; the current one stays on its row.
    f.says("needle three");
    let screen = f.synced().unwrap();
    assert_eq!(standing(&screen), ("2 of 3", false, Some(two)));

    let session = f.session;
    let screen = f
        .call(|page, modules| page.close_search(session, modules))
        .unwrap()
        .unwrap();
    assert_eq!(screen.search, None);
    assert_eq!(f.step_search(true).search, None, "no search to step");
}

#[test]
fn an_open_at_a_hit_answers_with_the_search_open_on_it() {
    let mut f = Fixture::new();
    f.on_screen();
    f.says("needle one");
    f.says("a needle two");
    let rows = f.rows();
    let one = key_of(&rows, "needle one");
    let at = seq_of(rows.iter().find(|r| r.key == one).unwrap());

    let session = f.session;
    let screen = f
        .call(|page, modules| {
            page.open_at_hit(2, session, "needle".into(), at, Instant::now(), modules)
        })
        .screen();

    assert_eq!(standing(&screen), ("1 of 2", false, Some(one)));
}

#[test]
fn a_hit_waits_for_its_item_and_its_jump_unfolds_and_expands_what_hides_the_match() {
    let mut f = Fixture::new();
    f.on_screen();
    f.says("start");
    f.ran("cargo doc", None);
    let start = seq_of(f.rows().iter().find(|r| r.text == "start").unwrap());
    // The hit's call is logged after the doc's: its result, then it.
    let at = Seq(start.0 + 3);
    assert_eq!(
        f.open_hit("needle", at).search,
        None,
        "its item is not here yet"
    );

    let long: String = (1..=30).map(|n| format!("line {n}\n")).collect();
    f.ran_showing("cargo test", &format!("{long}the needle\n"));
    f.says("Done.");
    let screen = f.synced().unwrap();
    let row = row_of(&screen.rows, "cargo test").expect("its run unfolded");
    assert_eq!(seq_of(row), at);
    assert!(row.expanded, "the match shows only expanded");
    assert_eq!(standing(&screen), ("1 of 1", false, Some(row.key)));
    let hit = &screen.search.as_ref().unwrap().hits[0];
    assert_eq!((hit.key, hit.lines.len()), (row.key, 1));

    // A hit that shows collapsed expands nothing, and takes the search's place.
    let screen = f.open_hit("cargo doc", Seq(start.0 + 1));
    let doc = row_of(&screen.rows, "cargo doc").unwrap();
    assert!(!doc.expanded);
    assert_eq!(screen.search.unwrap().query, "cargo doc");
}

impl Fixture {
    /// Logs a finished call of the agent's titled `title`, whose whole output
    /// the server keeps as the blob `output`.
    fn ran_keeping(&self, title: &str, output: BlobId) {
        let call = self.calls(None, "Bash", ToolKind::Shell, title);
        self.log(EventKind::ToolResult(skywave_proto::ToolResult {
            call: Some(call),
            is_error: false,
            status: Some("exit 0".into()),
            preview: "line 1\n".into(),
            lines: 400,
            output: Some(skywave_proto::Full::Blob(skywave_proto::BlobRef {
                id: output,
                size: 4096,
                sha256: ContentHash::of(title.as_bytes()),
            })),
        }));
    }

    /// Logs a finished shell call running `command`, which the safety check
    /// approved.
    fn checked(&self, command: &str) -> CallId {
        let call = self.calls(None, "Bash", ToolKind::Shell, command);
        self.log(EventKind::SafetyCheckApproved {
            call: Some(call),
            tool: "Bash".into(),
            summary: command.into(),
            reason: "read-only".into(),
            shell: Some(command.into()),
        });
        self.log(EventKind::ToolResult(skywave_proto::ToolResult {
            call: Some(call),
            is_error: false,
            status: Some("exit 0".into()),
            preview: String::new(),
            lines: 0,
            output: None,
        }));
        call
    }

    fn download_item(&mut self, seq: Seq) -> Option<SessionScreen> {
        let session = self.session;
        self.call(|page, modules| page.download_item(session, seq, modules))
            .unwrap()
    }

    fn download_blob(&mut self, blob: BlobId) -> Option<SessionScreen> {
        let session = self.session;
        self.call(|page, modules| page.download_blob(session, blob, modules))
            .unwrap()
    }

    fn delete_blob(&mut self, blob: BlobId) -> Option<SessionScreen> {
        let session = self.session;
        self.call(|page, modules| page.delete_blob(session, blob, modules))
            .unwrap()
    }

    fn discard(&mut self, command: CommandId) -> Option<SessionScreen> {
        let session = self.session;
        self.call(|page, modules| page.discard(session, command, modules))
            .unwrap()
    }

    fn resend_replacing(&mut self, command: CommandId) -> Option<SessionScreen> {
        let session = self.session;
        self.call(|page, modules| page.resend_replacing(session, command, modules))
            .unwrap()
    }

    fn send_feedback(&mut self, call: CallId, note: Option<&str>) {
        let session = self.session;
        let note = note.map(str::to_owned);
        self.call(|page, modules| page.send_feedback(session, call, note, modules))
            .unwrap();
    }

    fn trust_command(&mut self, words: &[String]) {
        let session = self.session;
        let words = words.to_vec();
        self.call(|page, modules| page.trust_command(session, words, modules))
            .unwrap();
    }
}

/// The blob target of the call titled `title`.
fn target_of(rows: &[TimelineRow], title: &str) -> BlobTargetView {
    row_of(rows, title).unwrap().blob_target.clone().unwrap()
}

#[test]
fn a_row_downloads_what_it_offers_and_nothing_once_folded_away() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.on_screen();
    let (test, bench) = (BlobId::new(), BlobId::new());
    f.ran("cargo test", Some(test));
    f.ran("cargo bench", Some(bench));
    let run = run_of(&f.rows());
    let item = seq_of(row_of(&f.unfold(run, true), "cargo test").unwrap());
    f.unfold(run, false);

    f.download_item(item);
    f.download_blob(bench);
    assert_eq!(downloads(&requests), Vec::new(), "neither row shows");

    f.unfold(run, true);
    let rows = f.download_item(item).unwrap().rows;
    assert!(
        !row_of(&rows, "cargo test").unwrap().expanded,
        "it stays collapsed"
    );
    assert_eq!(downloads(&requests), vec![test]);
    let rows = f.download_blob(bench).unwrap().rows;
    assert_eq!(downloads(&requests), vec![bench]);
    let facts = row_of(&rows, "cargo bench").unwrap().sections[0]
        .blob
        .clone();
    assert!(!facts.unwrap().can_download, "asked for");

    f.download_blob(bench);
    f.download_blob(BlobId::new());
    assert_eq!(
        downloads(&requests),
        Vec::new(),
        "asked already, or shown nowhere"
    );
}

#[test]
fn an_output_is_deleted_once_and_its_delete_can_be_taken_back() {
    let mut f = Fixture::new();
    f.on_screen();
    let output = BlobId::new();
    f.ran_keeping("cargo test", output);
    let run = run_of(&f.rows());
    f.delete_blob(output);
    f.delete_blob(BlobId::new());
    assert_eq!(f.queued(), [], "folded away, or shown nowhere");

    let rows = f.unfold(run, true);
    assert!(target_of(&rows, "cargo test").delete_question.is_some());
    let rows = f.delete_blob(output).unwrap().rows;
    assert_eq!(f.queued(), [CommandKind::DeleteBlob { blob: output }]);
    let target = target_of(&rows, "cargo test");
    assert_eq!(target.delete_question, None, "on its way");
    f.delete_blob(output);
    assert_eq!(f.queued().len(), 1, "asked once");

    f.discard(CommandId::new());
    assert_eq!(f.queued().len(), 1, "no row takes that back");
    f.discard(target.discard_id.unwrap());
    assert_eq!(f.queued(), []);
}

#[test]
fn a_message_on_its_way_is_taken_back_only_by_its_own_id() {
    let mut f = Fixture::new();
    f.on_screen();
    let rev = f.open().composer.rev;
    f.type_in(rev, "hi", false, Instant::now());
    let rows = f.send(rev).rows;
    let pending = rows
        .iter()
        .find(|row| row.kind == RowKind::PendingMessage)
        .unwrap();
    let command = pending.command_id.unwrap();
    assert_eq!(pending.offers.take_back, Some(TakeBack::Message(command)));

    f.discard(CommandId::new());
    assert_eq!(f.messages(), ["hi"]);
    f.discard(command);
    assert_eq!(f.messages(), Vec::<String>::new());
}

#[test]
fn a_message_refused_for_a_found_file_is_resent_replacing_it_once() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.on_screen();
    f.attach(vec![from_disk("notes.pdf")]);
    let asked = f.asked(&requests);
    f.prepared(asked[0].0, Ok(file("notes.pdf")));
    let rev = f.open().composer.rev;
    f.type_in(rev, "here", false, Instant::now());
    let rows = f.send(rev).rows;
    let pending = |rows: &[TimelineRow]| {
        rows.iter()
            .find(|row| row.kind == RowKind::PendingMessage)
            .cloned()
            .unwrap()
    };
    let command = pending(&rows).command_id.unwrap();
    f.resend_replacing(command);
    assert!(
        !pending(&f.open().rows).can_resend_replacing,
        "not refused yet"
    );

    f.seam
        .command_file_exists(command, 0, ContentHash::of(b"old"))
        .unwrap();
    assert!(pending(&f.open().rows).can_resend_replacing);
    f.resend_replacing(CommandId::new());
    assert!(
        pending(&f.open().rows).can_resend_replacing,
        "no row offers that"
    );
    let rows = f.resend_replacing(command).unwrap().rows;
    assert!(!pending(&rows).can_resend_replacing, "sent again");
}

#[test]
fn a_message_on_its_way_is_taken_back_into_the_composer_after_what_was_typed() {
    let mut f = Fixture::new();
    f.on_screen();
    let rev = f.open().composer.rev;
    f.type_in(rev, "hi", false, Instant::now());
    let screen = f.send(rev);
    let command = screen
        .rows
        .iter()
        .find(|row| row.kind == RowKind::PendingMessage)
        .and_then(|row| row.command_id)
        .unwrap();
    let rev = screen.composer.rev;
    f.type_in(rev, "and more", false, Instant::now());
    assert_ne!(
        f.saved_draft().as_deref(),
        Some("and more"),
        "typing pauses"
    );

    f.edit_queued(CommandId::new());
    assert_eq!(f.messages(), ["hi"], "no row offers that");
    let composer = f.edit_queued(command).unwrap().composer;
    assert_eq!(f.messages(), Vec::<String>::new());
    assert_eq!(
        (composer.text.as_str(), composer.cursor),
        ("hi\n\nand more", 2)
    );
    assert_ne!(composer.rev, rev, "the field is set");
    assert_eq!(f.saved_draft().as_deref(), Some("hi\n\nand more"));

    f.edit_queued(command);
    assert_eq!(f.shown_composer().text, "hi\n\nand more", "taken back once");
}

#[test]
fn a_message_rows_text_is_kept_as_a_snippet_and_no_other_rows() {
    let mut f = Fixture::new();
    f.on_screen();
    // The server logs every message with its command id; one without shows no row.
    let message = Event {
        session_id: f.session,
        at: chrono::Utc::now(),
        command_id: Some(CommandId::new()),
        context: ContextId::first_of(f.session),
        kind: EventKind::UserMessage {
            device_id: f.me,
            text: "run the tests".into(),
            attachments: Vec::new(),
        },
    };
    f.seam
        .apply_events(&EventBatch {
            from: Seq(f.seam.cursor().unwrap().0 + 1),
            events: vec![message],
        })
        .unwrap();
    f.says("done");
    let rows = f.open().rows;
    let key = |kind: RowKind| match rows.iter().find(|row| row.kind == kind).unwrap().key {
        RowKey::Item(key) => key,
        RowKey::Steps(_) | RowKey::Creating | RowKey::ShellRun(_) => panic!("not an item"),
    };

    f.save_snippet(key(RowKind::AgentMessage), "agent");
    f.save_snippet(ItemKey::Logged(Seq(9_999)), "gone");
    assert!(f.open().composer.snippets.is_empty(), "no message row");

    let composer = f
        .save_snippet(key(RowKind::UserMessage), "tests")
        .unwrap()
        .composer;
    let snippets: Vec<_> = composer
        .snippets
        .iter()
        .map(|s| (s.label.as_str(), s.text.as_str()))
        .collect();
    assert_eq!(snippets, [("tests", "run the tests")]);
}

impl Fixture {
    fn edit_queued(&mut self, command: CommandId) -> Option<SessionScreen> {
        let session = self.session;
        self.call(|page, modules| page.edit_queued(session, command, Instant::now(), modules))
            .unwrap()
    }

    fn save_snippet(&mut self, key: ItemKey, name: &str) -> Option<SessionScreen> {
        let session = self.session;
        let name = name.to_owned();
        self.call(|page, modules| page.save_snippet(session, key, name, modules))
            .unwrap()
    }
}

#[test]
fn feedback_and_a_trusted_command_go_only_from_a_row_that_offers_them() {
    let mut f = Fixture::new();
    f.on_screen();
    let call = f.checked("cat a");
    let run = run_of(&f.rows());
    f.send_feedback(call, None);
    assert_eq!(f.queued(), [], "folded away");

    let rows = f.unfold(run, true);
    let tool = row_of(&rows, "cat a").unwrap().tool.clone().unwrap();
    assert_eq!(
        tool.feedback.map(|facts| facts.judgment),
        Some(SafetyJudgmentView::ShouldAsk)
    );
    let words = tool.rule_candidates[0].clone();
    f.send_feedback(CallId::new(), None);
    f.trust_command(&["rm".to_owned()]);
    assert_eq!(f.queued(), [], "no row offers those");

    f.send_feedback(call, Some("it writes"));
    f.trust_command(&words);
    assert!(
        matches!(
            &f.queued()[..],
            [
                CommandKind::SafetyCheckFeedback {
                    judgment: skywave_proto::SafetyJudgment::ShouldAsk,
                    note: Some(note),
                    ..
                },
                CommandKind::SetSafetyRule { words: trusted, on: true, .. },
            ] if note == "it writes" && *trusted == words
        ),
        "{:?}",
        f.queued()
    );
}

impl Fixture {
    fn copy(&mut self, key: ItemKey, target: CopyTarget) -> Option<RowEffect> {
        let session = self.session;
        self.call(|page, modules| page.copy(session, key, target, modules))
            .unwrap()
            .unwrap()
            .row_effect
    }

    fn open_full(&mut self, blob: BlobId) -> Option<RowEffect> {
        let session = self.session;
        self.call(|page, modules| page.open_full(session, blob, modules))
            .unwrap()
            .unwrap()
            .row_effect
    }

    fn show_call(&mut self, call: Seq) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| page.show_call(session, call, modules))
            .unwrap()
            .unwrap()
    }

    /// The blob `blob` is downloaded, holding `text`; returns its file.
    fn downloaded(&self, blob: BlobId, text: &str) -> std::path::PathBuf {
        let path = self._dir.path().join(format!("blob-{}", blob.0));
        std::fs::write(&path, text).unwrap();
        self.seam
            .blob_status(
                blob,
                skywave_replica::BlobStatus::Available { path: path.clone() },
            )
            .unwrap();
        path
    }
}

/// The item key of the row `row`.
fn item_of(row: &TimelineRow) -> ItemKey {
    match row.key {
        RowKey::Item(key) => key,
        RowKey::Steps(_) | RowKey::Creating | RowKey::ShellRun(_) => {
            panic!("not an item: {row:?}")
        }
    }
}

#[test]
fn a_copy_puts_the_rows_content_in_the_screen_until_the_next_intent() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.on_screen();
    f.says("Done.");
    let rows = f.rows();
    let said = item_of(
        rows.iter()
            .find(|row| row.kind == RowKind::AgentMessage)
            .unwrap(),
    );

    let copied = f.copy(said, CopyTarget::Main).unwrap();
    assert_eq!(
        copied,
        RowEffect {
            number: 1,
            key: RowKey::Item(said),
            kind: RowEffectKind::Copy {
                text: "Done.".into(),
                note: "copied 5 B".into(),
            },
        }
    );
    assert_eq!(f.synced(), None, "a screen sent again carries it unchanged");
    assert_eq!(
        f.copy(ItemKey::Logged(Seq(9_999)), CopyTarget::Main),
        None,
        "no such row, and the earlier copy went with this intent"
    );

    let output = BlobId::new();
    f.ran("cargo test", Some(output));
    f.ran("cargo doc", None);
    let run = run_of(&f.rows());
    let test = item_of(row_of(&f.unfold(run, true), "cargo test").unwrap());
    f.unfold(run, false);
    assert_eq!(f.copy(test, CopyTarget::Main), None, "folded away");
    assert_eq!(downloads(&requests), Vec::new());

    let doc = item_of(row_of(&f.unfold(run, true), "cargo doc").unwrap());
    let waits = f.copy(test, CopyTarget::Main).unwrap();
    assert_eq!(waits.number, 1, "counted anew since `rows` opened the page");
    assert!(
        matches!(&waits.kind, RowEffectKind::Note(note) if note.contains("copy again")),
        "{waits:?}"
    );
    assert_eq!(downloads(&requests), vec![output], "asked for first");

    f.downloaded(output, "line 1\nline 2\n");
    let copied = f.copy(test, CopyTarget::Main).unwrap();
    assert_eq!(
        copied.kind,
        RowEffectKind::Copy {
            text: "line 1\nline 2\n".into(),
            note: "copied 14 B".into(),
        }
    );
    let call = f.copy(doc, CopyTarget::Call).unwrap();
    assert_eq!(
        call.kind,
        RowEffectKind::Copy {
            text: "cargo doc".into(),
            note: "copied 9 B".into(),
        }
    );
    assert_eq!(f.open().row_effect, None, "an Open counts anew");
}

#[test]
fn open_full_opens_a_downloaded_blob_and_says_when_it_is_not_here() {
    let mut f = Fixture::new();
    f.on_screen();
    let output = BlobId::new();
    f.ran("cargo test", Some(output));
    f.ran("cargo doc", None);
    let run = run_of(&f.rows());
    assert_eq!(f.open_full(output), None, "folded away");

    let rows = f.unfold(run, true);
    let key = row_of(&rows, "cargo test").unwrap().key;
    assert_eq!(
        f.open_full(output),
        Some(RowEffect {
            number: 1,
            key,
            kind: RowEffectKind::Note("not downloaded yet".into()),
        })
    );

    let path = f.downloaded(output, "line 1\n");
    assert_eq!(
        f.open_full(output),
        Some(RowEffect {
            number: 2,
            key,
            kind: RowEffectKind::Open { path },
        })
    );
    assert_eq!(f.open_full(BlobId::new()), None, "shown nowhere");

    let failed = |session| f.page.open_failed(session, "no viewer".into());
    assert_eq!(
        failed(f.session).unwrap_err().to_string(),
        "The file did not open on this device: no viewer"
    );
    assert_eq!(failed(SessionId::new()), Ok(None), "another session");
}

#[test]
fn a_link_that_did_not_open_says_why_while_its_session_shows() {
    let mut f = Fixture::new();
    f.on_screen();
    let failed = |session, reason| f.page.link_not_opened(session, reason);
    assert_eq!(
        failed(f.session, Some("denied".into())),
        Err(LinkNotOpened::Refused {
            reason: "denied".into()
        }
        .into())
    );
    assert_eq!(
        failed(f.session, None).unwrap_err().to_string(),
        "The link did not open: no app on this device opens it. Copy it instead."
    );
    assert_eq!(failed(SessionId::new(), None), Ok(None), "another session");
}

#[test]
fn show_in_chat_unfolds_the_asked_calls_run_and_expands_it_once() {
    let mut f = Fixture::new();
    f.on_screen();
    f.ran("cargo build", None);
    let call = CallId::new();
    f.log(EventKind::ToolCall(ToolCall {
        call: Some(call),
        parent: None,
        name: "Edit".into(),
        display: ToolDisplay {
            kind: ToolKind::FileEdit,
            title: "src/lib.rs".into(),
            detail: None,
            body: Some(skywave_proto::Body {
                format: skywave_proto::BodyFormat::Diff,
                preview: "+line".into(),
                lines: 1,
                full: None,
            }),
        },
        input: None,
    }));
    f.asks_to_run(Some(call), "git status");
    let screen = f.open();
    assert!(row_of(&screen.rows, "src/lib.rs").is_none(), "folded");
    let asked = approval_of(&screen).call.unwrap();

    let screen = f.show_call(Seq(9_999));
    assert_eq!(screen.row_effect, None, "not the call asked about");
    assert!(row_of(&screen.rows, "src/lib.rs").is_none());

    let screen = f.show_call(asked);
    let row = row_of(&screen.rows, "src/lib.rs").unwrap();
    assert!(row.expanded);
    assert_eq!(
        screen.row_effect,
        Some(RowEffect {
            number: 1,
            key: row.key,
            kind: RowEffectKind::Reveal,
        })
    );
    assert!(
        row_of(&f.open().rows, "cargo build").is_some(),
        "the run stays unfolded"
    );
}

impl Fixture {
    /// Logs a shell run of `command` that another device asked for; returns its
    /// id.
    fn requested(&self, command: &str) -> CommandId {
        let run = CommandId::new();
        let event = Event {
            session_id: self.session,
            at: chrono::Utc::now(),
            command_id: Some(run),
            context: ContextId::first_of(self.session),
            kind: EventKind::ShellRequested {
                command: command.into(),
                when: skywave_replica::RunWhen::Always,
                by: DeviceId::new(),
            },
        };
        self.seam
            .apply_events(&EventBatch {
                from: Seq(self.seam.cursor().unwrap().0 + 1),
                events: vec![event],
            })
            .unwrap();
        run
    }

    fn started(&self, run: CommandId) {
        self.log(EventKind::ShellStarted {
            run,
            cwd: "/srv/work".into(),
        });
    }

    /// Run `run` ends with exit 0, its preview `preview`, its whole output the
    /// blob `output` if any.
    fn finished(&self, run: CommandId, preview: &str, lines: u32, output: Option<BlobId>) {
        self.log(EventKind::ShellFinished {
            run,
            by: DeviceId::new(),
            started_at: Some(chrono::Utc::now()),
            command_line: "make".into(),
            end: skywave_replica::ShellEnd::Exited { code: 0 },
            cwd: None,
            preview: preview.into(),
            lines,
            output: output.map(|id| skywave_proto::BlobRef {
                id,
                size: 4096,
                sha256: ContentHash::of(preview.as_bytes()),
            }),
            truncated: output.is_some(),
        });
    }

    /// The screen `op`, an operation of the page on its session, answers.
    fn shell_op(
        &mut self,
        op: impl FnOnce(&mut SessionPage, SessionId, SessionModules<'_>) -> Answer,
    ) -> SessionScreen {
        let session = self.session;
        self.call(|page, modules| op(page, session, modules))
            .unwrap()
            .unwrap()
    }
}

/// The shell run `run` of `screen`.
fn run_in(screen: &SessionScreen, run: CommandId) -> ShellRunRow {
    let found = screen.shell.iter().find(|shown| shown.key == run);
    found.cloned().unwrap()
}

#[test]
fn a_runs_tail_is_cut_and_a_running_run_says_since_when() {
    let mut f = Fixture::new();
    f.in_shell();
    let run = f.requested("make");
    f.started(run);
    let tail: String = (1..=12).map(|n| format!("{n}\n")).collect();
    f.log(EventKind::ShellOutput {
        run,
        tail,
        lines: 40,
        bytes: 100,
    });

    let running = run_in(&f.synced().unwrap(), run);
    assert_eq!(running.state, ShellRunKind::Running);
    assert!(
        running.state_label.starts_with("running since "),
        "{running:?}"
    );
    assert_eq!(running.tail, "5\n6\n7\n8\n9\n10\n11\n12");
    assert_eq!(running.tail_note.as_deref(), Some("… 32 earlier lines"));
    assert!(running.can_stop);
    assert_eq!(f.synced(), None, "no label ticks");

    f.finished(run, "done\n", 1, None);
    let done = run_in(&f.synced().unwrap(), run);
    assert_eq!(done.state, ShellRunKind::Succeeded);
    assert!(done.state_label.starts_with("exit 0"), "{done:?}");
    assert_eq!((done.tail.as_str(), done.tail_note), ("done", None));
    assert!(!done.can_stop);
}

#[test]
fn a_run_expands_with_its_whole_output_once_it_is_downloaded() {
    let mut f = Fixture::new();
    let requests = f.seam.take_requests().unwrap();
    f.in_shell();
    let (run, output) = (f.requested("make"), BlobId::new());
    f.started(run);
    f.finished(run, "tail\n", 300, Some(output));
    f.synced();

    f.shell_op(|page, session, modules| page.expand_shell_run(session, CommandId::new(), modules));
    assert_eq!(downloads(&requests), Vec::new(), "no such run");

    let shown = f.shell_op(|page, session, modules| page.expand_shell_run(session, run, modules));
    assert_eq!(downloads(&requests), vec![output]);
    let expanded = run_in(&shown, run);
    assert!(expanded.expanded);
    assert_eq!(expanded.whole, None, "not here yet");

    f.downloaded(output, "a\nb\n");
    let here = run_in(&f.synced().unwrap(), run);
    assert_eq!(here.whole.as_deref(), Some("a\nb\n"));
    assert!(here.whole_note.is_some(), "{here:?}");

    let shown = f.shell_op(|page, session, modules| page.collapse_shell_run(session, run, modules));
    let collapsed = run_in(&shown, run);
    assert!(!collapsed.expanded);
    assert_eq!(collapsed.whole, None);
}

#[test]
fn the_stop_key_and_a_runs_own_stop_queue_once() {
    let mut f = Fixture::new();
    f.in_shell();
    let running = f.requested("sleep 9");
    f.started(running);
    f.synced();
    let session_id = f.session;
    let stop = |run| CommandKind::StopShell { session_id, run };

    let shown = f.shell_op(|page, session, modules| page.stop_shell(session, modules));
    assert_eq!(f.queued(), [stop(running)]);
    let stopping = run_in(&shown, running);
    assert!(!stopping.can_stop);
    assert!(
        stopping.state_label.ends_with(" · stopping"),
        "{stopping:?}"
    );
    f.shell_op(|page, session, modules| page.stop_shell(session, modules));
    f.shell_op(|page, session, modules| page.stop_shell_run(session, running, modules));
    assert_eq!(f.queued().len(), 1, "nothing else to stop");

    let waiting = f.requested("make");
    f.synced();
    f.shell_op(|page, session, modules| page.stop_shell_run(session, waiting, modules));
    f.shell_op(|page, session, modules| page.stop_shell_run(session, waiting, modules));
    f.shell_op(|page, session, modules| page.stop_shell_run(session, CommandId::new(), modules));
    assert_eq!(f.queued(), [stop(running), stop(waiting)]);
}

#[test]
fn a_runs_output_is_copied_and_its_command_saved() {
    let mut f = Fixture::new();
    f.in_shell();
    let run = f.requested("echo ok");
    f.started(run);
    f.finished(run, "ok\n", 1, None);
    f.synced();

    let shown = f.shell_op(|page, session, modules| {
        page.copy_shell_output(session, CommandId::new(), modules)
    });
    assert_eq!(shown.row_effect, None, "no such run");
    let shown = f.shell_op(|page, session, modules| page.copy_shell_output(session, run, modules));
    assert_eq!(
        shown.row_effect,
        Some(RowEffect {
            number: 1,
            key: RowKey::ShellRun(run),
            kind: RowEffectKind::Copy {
                text: "ok\n".into(),
                note: "copied 3 B".into(),
            },
        })
    );

    let shown = f.shell_op(|page, session, modules| {
        page.save_shell_command(session, run, "greet".into(), modules)
    });
    assert_eq!(shown.row_effect, None, "it went with this intent");
    let saved: Vec<(&str, &str)> = shown
        .composer
        .snippets
        .iter()
        .map(|snippet| (snippet.label.as_str(), snippet.text.as_str()))
        .collect();
    assert_eq!(saved, [("greet", "echo ok")]);
    f.shell_op(|page, session, modules| {
        page.save_shell_command(session, CommandId::new(), "gone".into(), modules)
    });
    assert_eq!(f.open().composer.snippets.len(), 1, "no such run");
}

#[test]
fn a_run_on_its_way_is_taken_back_or_edited_from_its_own_row() {
    let mut f = Fixture::new();
    let rev = f.in_shell().rev;
    f.type_in(rev, "make", false, Instant::now());
    let shown = f.send(rev);
    let [pending] = shown.shell.as_slice() else {
        panic!("{:?}", shown.shell);
    };
    assert_eq!(pending.state, ShellRunKind::Pending);
    assert!(pending.discardable);
    let run = pending.key;

    f.discard(CommandId::new());
    assert_eq!(f.queued().len(), 1, "no run takes that back");
    let session = f.session;
    let shown = f
        .call(|page, modules| page.edit_queued(session, run, Instant::now(), modules))
        .unwrap()
        .unwrap();
    assert_eq!(f.queued(), [], "taken back");
    assert_eq!(shown.composer.text, "make");
    assert!(shown.shell.is_empty());

    let shown = f.send(shown.composer.rev);
    let run = shown.shell[0].key;
    f.discard(run);
    assert_eq!(f.queued(), []);
}

impl Fixture {
    /// Logs `kind`, a screen event, with the command id `request`.
    fn log_screen(&self, request: Option<CommandId>, kind: EventKind) {
        let event = Event {
            session_id: self.session,
            at: chrono::Utc::now(),
            command_id: request,
            context: ContextId::first_of(self.session),
            kind,
        };
        self.seam
            .apply_events(&EventBatch {
                from: Seq(self.seam.cursor().unwrap().0 + 1),
                events: vec![event],
            })
            .unwrap();
    }

    /// Logs `action`, asked for by this device, and returns its request's id.
    fn screen_asked(&self, action: ScreenAction) -> CommandId {
        let request = CommandId::new();
        let by = self.me;
        self.log_screen(Some(request), EventKind::ScreenRequested { action, by });
        request
    }

    /// Logs the server's answer to `request`.
    fn screen_done(&self, request: CommandId, outcome: skywave_proto::ScreenOutcome) {
        let done = EventKind::ScreenDone {
            request,
            by: self.me,
            outcome,
            pruned: Vec::new(),
        };
        self.log_screen(None, done);
    }

    /// The server lists `emulator-5554`, offline, then `pixel`, ready.
    fn devices_listed(&self) {
        let request = self.screen_asked(ScreenAction::Devices);
        let device = |serial: &str, state: &str, model: Option<&str>| skywave_proto::ScreenDevice {
            serial: serial.into(),
            state: state.into(),
            model: model.map(Into::into),
        };
        let devices = vec![
            device("emulator-5554", "offline", None),
            device("pixel", "device", Some("Pixel_7")),
        ];
        self.screen_done(request, skywave_proto::ScreenOutcome::Devices { devices });
    }

    /// Logs a 1080x2400 capture of `device`, asked for and done; returns its id.
    fn captured(&self, device: &str) -> CommandId {
        let capture = self.screen_asked(ScreenAction::Capture {
            device: device.into(),
            full: false,
        });
        let image = skywave_proto::ScreenImage {
            image: skywave_proto::BlobRef {
                id: BlobId::new(),
                size: 1,
                sha256: ContentHash::of(b""),
            },
            format: skywave_proto::CaptureFormat::Png,
            width: 1080,
            height: 2400,
            screen_width: 1080,
            screen_height: 2400,
            pixels: ContentHash::of(b""),
        };
        let shot = skywave_proto::ScreenShot::Image(image);
        self.screen_done(capture, skywave_proto::ScreenOutcome::Done { shot });
        capture
    }

    /// The app screen on its view, its devices listed and `pixel` captured;
    /// returns the capture's id.
    fn on_app_screen(&mut self) -> CommandId {
        self.hello_offering(false, true);
        self.on_screen();
        self.devices_listed();
        let capture = self.captured("pixel");
        self.show_view(ViewKind::Screen).unwrap();
        capture
    }

    /// The app screen as the page answers `op`, an operation on its session.
    fn app_after(
        &mut self,
        op: impl FnOnce(&mut SessionPage, SessionId, SessionModules<'_>) -> Answer,
    ) -> AppScreen {
        let session = self.session;
        self.call(|page, modules| op(page, session, modules))
            .unwrap()
            .unwrap()
            .app_screen
            .unwrap()
    }

    /// The screen actions this device queued, in order.
    fn screen_queued(&self) -> Vec<ScreenAction> {
        self.queued()
            .into_iter()
            .filter_map(|kind| match kind {
                CommandKind::Screen { action, .. } => Some(action),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn the_app_screen_shows_on_its_view_only_with_the_newest_requests() {
    let mut f = Fixture::new();
    f.hello_offering(false, true);
    assert_eq!(f.on_screen().app_screen, None);
    f.devices_listed();
    let capture = f.captured("pixel");
    let taps: Vec<CommandId> = (0..6)
        .map(|x| {
            f.screen_asked(ScreenAction::Tap {
                device: "pixel".into(),
                aim: capture,
                x,
                y: 0,
            })
        })
        .collect();
    f.captured("emulator-5554");

    let app = f.app_after(|page, session, modules| {
        page.show_view(session, ViewKind::Screen, Instant::now(), modules)
    });
    assert_eq!(f.queued(), [], "the devices are known");
    let devices: Vec<(&str, &str, bool)> = app
        .devices
        .iter()
        .map(|device| (device.serial.as_str(), device.label.as_str(), device.ready))
        .collect();
    assert_eq!(
        devices,
        [
            ("emulator-5554", "emulator-5554", false),
            ("pixel", "Pixel_7 · pixel", true)
        ]
    );
    assert_eq!(app.device.as_deref(), Some("pixel"), "the first ready one");
    let shown = app.capture.unwrap();
    assert_eq!(
        (shown.capture, shown.width, shown.height),
        (capture, 1080, 2400)
    );
    assert_eq!(shown.path, None);
    assert_eq!(shown.note.as_deref(), Some("loading"));
    let requests: Vec<CommandId> = app.requests.iter().map(|row| row.request).collect();
    assert_eq!(requests, taps[1..], "the pixel's newest, at most five");
    assert_eq!(app.requests[4].label, "tap 5,0");

    let shown = f.show_view(ViewKind::Chat).unwrap().unwrap();
    assert_eq!(shown.app_screen, None);
}

#[test]
fn a_pick_of_a_listed_device_captures_it_and_shows_it_once_stored() {
    let mut f = Fixture::new();
    f.on_app_screen();
    let app = f.app_after(|page, session, modules| {
        page.pick_screen_device(session, "nope".into(), modules)
    });
    assert_eq!(app.device.as_deref(), Some("pixel"));
    assert_eq!(f.queued(), [], "not listed");

    let capture = |device: &str| ScreenAction::Capture {
        device: device.into(),
        full: false,
    };
    f.app_after(|page, session, modules| page.capture_screen(session, modules));
    assert_eq!(f.screen_queued(), [capture("pixel")], "the device shown");

    let app = f.app_after(|page, session, modules| {
        page.pick_screen_device(session, "emulator-5554".into(), modules)
    });
    assert_eq!(app.device.as_deref(), Some("emulator-5554"));
    assert_eq!(app.capture, None, "none taken yet");
    assert_eq!(
        f.screen_queued(),
        [capture("pixel"), capture("emulator-5554")]
    );
    f.app_after(|page, session, modules| page.capture_screen(session, modules));
    assert_eq!(f.screen_queued().len(), 2, "the core keeps one waiting");
}

#[test]
fn a_pick_that_can_t_be_saved_names_the_device_and_shows_the_one_before() {
    let mut f = Fixture::new();
    f.on_app_screen();
    f.core.db().refuse_writes().unwrap();
    let session = f.session;
    assert_eq!(
        f.call(|page, modules| {
            page.pick_screen_device(session, "emulator-5554".into(), modules)
        }),
        Err(SessionPageError::CaptureNotAsked {
            device: "emulator-5554".into()
        })
    );
    assert_eq!(
        f.open().app_screen.unwrap().device.as_deref(),
        Some("pixel")
    );
}

#[test]
fn an_input_aims_at_the_latest_capture_and_one_at_an_older_changes_nothing() {
    let mut f = Fixture::new();
    let older = f.on_app_screen();
    let latest = f.captured("pixel");
    f.synced();
    f.app_after(|page, session, modules| page.tap_screen(session, older, (540, 1200), modules));
    assert_eq!(f.queued(), [], "the screen moved on");
    f.app_after(|page, session, modules| {
        page.swipe_screen(session, latest, (0, 0), (1080, 0), modules)
    });
    assert_eq!(f.queued(), [], "off the image");

    f.app_after(|page, session, modules| page.tap_screen(session, latest, (540, 1200), modules));
    f.app_after(|page, session, modules| {
        page.press_screen_key(session, latest, ScreenKey::Back, modules)
    });
    let device = || "pixel".to_owned();
    assert_eq!(
        f.screen_queued(),
        [
            ScreenAction::Tap {
                device: device(),
                aim: latest,
                x: 540,
                y: 1200
            },
            ScreenAction::Key {
                device: device(),
                aim: latest,
                key: ScreenKey::Back
            }
        ]
    );

    f.core.db().refuse_writes().unwrap();
    let session = f.session;
    assert_eq!(
        f.call(|page, modules| page.tap_screen(session, latest, (1, 1), modules)),
        Err(SessionPageError::InputNotSent)
    );
}

#[test]
fn typed_text_is_queued_once_and_empties_the_field() {
    let mut f = Fixture::new();
    let capture = f.on_app_screen();
    let rev = f.open().app_screen.unwrap().text_rev;
    let mut type_in = |rev: u32, text: &str| {
        let session = f.session;
        let text = text.to_owned();
        f.call(|page, modules| page.type_on_screen(session, capture, rev, text, modules))
            .unwrap()
            .unwrap()
            .app_screen
            .unwrap()
            .text_rev
    };

    assert_eq!(type_in(rev, "hi"), rev + 1, "the field empties");
    assert_eq!(type_in(rev, "hi"), rev + 1, "a second press");
    assert_eq!(type_in(rev + 1, " \t "), rev + 1, "blank");
    assert_eq!(
        f.screen_queued(),
        [ScreenAction::Text {
            device: "pixel".into(),
            aim: capture,
            text: "hi".into()
        }]
    );

    f.core.db().refuse_writes().unwrap();
    let session = f.session;
    assert_eq!(
        f.call(|page, modules| page.type_on_screen(session, capture, rev + 1, "x".into(), modules)),
        Err(SessionPageError::TextNotTyped)
    );
    assert_eq!(f.open().app_screen.unwrap().text_rev, rev + 1, "kept");
}

#[test]
fn a_request_on_its_way_is_dismissed_from_the_app_screen() {
    let mut f = Fixture::new();
    f.on_app_screen();
    let app = f.app_after(|page, session, modules| page.capture_screen(session, modules));
    let request = app.requests.last().unwrap();
    assert!(request.waiting && request.discardable, "{request:?}");
    let request = request.request;

    f.discard(CommandId::new());
    assert_eq!(f.queued().len(), 1, "no request is that");
    f.show_view(ViewKind::Chat).unwrap();
    f.discard(request);
    assert_eq!(f.queued().len(), 1, "the app screen does not show");
    f.show_view(ViewKind::Screen).unwrap();
    f.discard(request);
    assert_eq!(f.queued(), []);
}

impl Fixture {
    /// Queues a session in `/srv/app` continuing `abc-123`, which the server
    /// refuses, and opens the page on it.
    fn refused_create(&mut self) -> SessionId {
        self.core
            .dispatch(Action::CreateSession {
                session_id: SessionId::new(),
                workdir: "/srv/app".into(),
                conversation: Some("abc-123".into()),
                worktree: None,
            })
            .unwrap();
        let created = self
            .queued()
            .into_iter()
            .find_map(|kind| match kind {
                CommandKind::CreateSession { session_id, .. } => Some(session_id),
                _ => None,
            })
            .unwrap();
        self.undeliverable();
        self.session = created;
        self.open();
        created
    }

    fn recreate(
        &mut self,
        op: impl FnOnce(&mut SessionPage, SessionId, SessionModules<'_>) -> Answer,
    ) -> Answer {
        let session = self.session;
        self.call(|page, modules| op(page, session, modules))
    }

    fn start_recreate(&mut self) -> Option<Recreate> {
        let shown = self.recreate(|page, session, modules| page.start_recreate(session, modules));
        shown.unwrap().unwrap().recreate
    }

    fn edit_recreate(&mut self, field: PromptField, rev: u32, text: &str) -> Option<Recreate> {
        let shown = self.recreate(|page, session, modules| {
            page.edit_recreate(session, field, rev, text, modules)
        });
        shown.unwrap().unwrap().recreate
    }
}

#[test]
fn recreate_opens_filled_on_a_refused_create_and_queues_it_again() {
    let mut f = Fixture::new();
    let created = f.refused_create();
    let prompt = f
        .start_recreate()
        .expect("the prompt opens on the refused create");
    assert_eq!(
        (&*prompt.workdir, &*prompt.conversation, &*prompt.worktree),
        ("/srv/app", "abc-123", "")
    );
    let again = f.start_recreate().unwrap();
    assert_eq!(again, prompt, "an open prompt stays as it is");

    let edited = f.edit_recreate(PromptField::Worktree, prompt.rev, "  feat/x\u{7}");
    assert_eq!(edited.unwrap().worktree, "  feat/x");
    let accepted = f.recreate(|page, session, modules| page.accept_recreate(session, modules));
    assert_eq!(
        accepted.unwrap().unwrap().recreate,
        None,
        "the prompt closes once taken"
    );
    let queued: Vec<_> = f
        .queued()
        .into_iter()
        .filter_map(|kind| match kind {
            CommandKind::CreateSession {
                session_id,
                worktree,
                ..
            } => Some((session_id, worktree)),
            _ => None,
        })
        .collect();
    assert_eq!(
        queued,
        [(created, Some("feat/x".into()))],
        "the field keeps what was typed; the queue takes it trimmed"
    );
}

#[test]
fn recreate_opens_only_on_a_refused_create() {
    let mut f = Fixture::new();
    f.open();
    assert_eq!(f.start_recreate(), None, "a session created long ago");
    f.core
        .dispatch(Action::CreateSession {
            session_id: SessionId::new(),
            workdir: "/srv/app".into(),
            conversation: None,
            worktree: None,
        })
        .unwrap();
    let queued = f
        .queued()
        .into_iter()
        .find_map(|kind| match kind {
            CommandKind::CreateSession { session_id, .. } => Some(session_id),
            _ => None,
        })
        .unwrap();
    f.session = queued;
    f.open();
    assert_eq!(f.start_recreate(), None, "a create still on its way");
}

#[test]
fn a_refused_create_s_row_offers_dismiss_and_recreate_and_never_edit() {
    let mut f = Fixture::new();
    f.refused_create();
    let screen = f.open();
    let row = screen
        .rows
        .iter()
        .find(|row| row.kind == RowKind::Creating)
        .unwrap();
    let command = row.command_id.unwrap();
    let expected = RowOffers {
        take_back: Some(TakeBack::Dismiss(command)),
        recreate: true,
        ..RowOffers::default()
    };
    assert_eq!(row.offers, expected);
    // A create has no message for Edit queued to take back.
    assert!(!offers::edit_queued(&screen, command));
    assert!(offers::discard(&screen, command));
}

#[test]
fn an_edit_of_an_older_recreate_fill_changes_nothing() {
    let mut f = Fixture::new();
    f.refused_create();
    let first = f.start_recreate().unwrap();
    let cancelled = f.recreate(|page, session, modules| page.cancel_recreate(session, modules));
    assert_eq!(cancelled.unwrap().unwrap().recreate, None);
    let second = f.start_recreate().unwrap();
    assert!(second.rev > first.rev);
    let late = f.edit_recreate(PromptField::Workdir, first.rev, "/late");
    assert_eq!(late.unwrap().workdir, "/srv/app");
}

#[test]
fn a_blank_recreate_workdir_is_refused_under_its_field_until_it_is_edited() {
    let mut f = Fixture::new();
    f.refused_create();
    let rev = f.start_recreate().unwrap().rev;
    f.edit_recreate(PromptField::Workdir, rev, " ");
    let refused = f.recreate(|page, session, modules| page.accept_recreate(session, modules));
    let refused = refused.unwrap().unwrap().recreate.unwrap();
    assert_eq!(
        refused.workdir_problem.as_deref(),
        Some("Enter a directory on the server.")
    );
    let edited = f.edit_recreate(PromptField::Workdir, rev, "/srv").unwrap();
    assert_eq!(edited.workdir_problem, None);
}

#[test]
fn a_recreate_that_cannot_be_saved_fails_and_keeps_the_prompt() {
    let mut f = Fixture::new();
    f.refused_create();
    let prompt = f.start_recreate().unwrap();
    f.core.db().refuse_writes().unwrap();
    let refused = f.recreate(|page, session, modules| page.accept_recreate(session, modules));
    assert_eq!(
        refused,
        Err(SessionPageError::NotCreated {
            workdir: "/srv/app".into()
        })
    );
    assert_eq!(f.synced(), None, "nothing changed");
    assert_eq!(f.start_recreate(), Some(prompt), "the prompt stays");
}

#[test]
fn a_recreate_prompt_goes_with_its_page() {
    let mut f = Fixture::new();
    let created = f.refused_create();
    f.start_recreate().unwrap();
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    let reopened = f.call(|page, modules| page.open(2, created, Instant::now(), modules));
    assert_eq!(reopened.screen().recreate, None);
}

impl Fixture {
    /// What of the session's agent output this device has not read.
    fn unread(&self) -> u64 {
        self.core
            .sessions(skywave_replica::ListKind::All)
            .sessions
            .iter()
            .find(|row| row.id == self.session)
            .unwrap()
            .unread
    }

    /// The head says whether the newest row of the session's own timeline is
    /// on screen.
    fn following(&mut self, following: bool) {
        let session = self.session;
        self.page.set_following(session, None, following);
    }

    fn mark_due(&mut self, now: Instant) -> bool {
        self.call(|page, modules| page.mark_due(now, modules))
    }
}

#[test]
fn the_session_is_read_while_its_newest_row_is_on_screen() {
    let mut f = Fixture::new();
    f.open();
    f.says("one");
    let t0 = Instant::now();
    assert!(!f.mark_due(t0), "not said to be on screen");
    assert_eq!(f.unread(), 1);

    f.following(true);
    assert_eq!(
        f.call(|page, modules| page.next_wake(t0, modules.core)),
        Some(t0)
    );
    assert!(f.mark_due(t0), "the first mark at once");
    assert_eq!(f.unread(), 0);
    assert_eq!(
        f.call(|page, modules| page.next_wake(t0, modules.core)),
        None
    );

    // More comes in: the next mark waits out the throttle.
    f.says("two");
    let every = skywave_present::policy::READ_MARK_EVERY;
    let due = f.call(|page, modules| page.next_wake(t0, modules.core));
    assert_eq!(due, Some(t0 + every));
    assert!(!f.mark_due(t0 + every / 2));
    assert_eq!(f.unread(), 1);
    assert!(f.mark_due(t0 + every));
    assert_eq!(f.unread(), 0);

    // Scrolled away from the newest row, nothing more is read.
    f.following(false);
    f.says("three");
    assert!(!f.mark_due(t0 + every * 3));
    assert_eq!(
        f.call(|page, modules| page.next_wake(t0, modules.core)),
        None
    );
    assert_eq!(f.unread(), 1);
}

#[test]
fn nothing_is_read_from_a_subagents_view_another_tab_or_under_a_cover() {
    let mut f = Fixture::new();
    f.hello_offering(false, true);
    let session = f.session;
    let every = skywave_present::policy::READ_MARK_EVERY;
    // Each past the throttle of the one before, so it cannot be what holds a
    // mark back.
    let t1 = Instant::now() + every * 2;
    let t2 = t1 + every * 2;
    let t3 = t2 + every * 2;
    f.open();
    let call = f.calls(None, "Agent", ToolKind::Subagent, "Explore sync");
    f.call(|page, modules| page.open_subagent(2, session, call, Instant::now(), modules));
    // The subagent's timeline says nothing of the session's own.
    f.page.set_following(session, Some(call), true);
    f.says("in the main view");
    assert!(!f.mark_due(t1));
    f.following(true);
    assert!(!f.mark_due(t1), "the subagent's view shows");
    assert_eq!(f.unread(), 1);

    // Positive control: back on the session's own view, it is read.
    f.call(|page, modules| page.open(3, session, Instant::now(), modules));
    assert!(f.mark_due(t1));
    assert_eq!(f.unread(), 0);

    f.show_view(ViewKind::Shell).unwrap();
    f.says("behind the shell");
    assert!(!f.mark_due(t2), "the Shell tab shows");
    assert_eq!(f.unread(), 1);

    f.show_view(ViewKind::Chat).unwrap();
    f.call(|page, modules| page.cover(3, Instant::now(), modules));
    f.says("under a page of the head's");
    assert!(!f.mark_due(t3), "covered");
    assert_eq!(
        f.call(|page, modules| page.next_wake(t3, modules.core)),
        None
    );
    assert_eq!(f.unread(), 1);
}

#[test]
fn leaving_the_session_marks_it_read_at_once() {
    let mut f = Fixture::new();
    let session = f.session;
    let other = SessionId::new();
    f.create(other);
    // Every unforced mark at one instant: after the first, each is throttled.
    let t0 = Instant::now();
    let reads = |f: &mut Fixture, visit: u32| {
        f.call(|page, modules| page.open(visit, session, Instant::now(), modules));
        f.following(true);
        f.mark_due(t0);
        f.says("seen");
        assert!(!f.mark_due(t0), "visit {visit}: only leaving marks it now");
        assert_eq!(f.unread(), 1, "visit {visit}");
    };

    reads(&mut f, 1);
    f.call(|page, modules| page.close(1, Instant::now(), modules));
    assert_eq!(f.unread(), 0, "closed");

    reads(&mut f, 2);
    f.call(|page, modules| page.cover(2, Instant::now(), modules));
    assert_eq!(f.unread(), 0, "covered");

    reads(&mut f, 3);
    f.call(|page, modules| page.open(4, other, Instant::now(), modules));
    assert_eq!(f.unread(), 0, "another session opened");

    reads(&mut f, 5);
    f.call(|page, modules| page.away(Instant::now(), modules));
    assert_eq!(f.unread(), 0, "the app went away");
}

impl Fixture {
    /// The update the head is sent for `screen`'s rows and search.
    fn rows_update(&mut self, screen: SessionScreen) -> Option<RowsUpdate> {
        self.page.rows_update(screen.rows, screen.search)
    }
}

#[test]
fn rows_leave_the_page_as_a_reset_after_an_open_and_as_patches_after_it() {
    let mut f = Fixture::new();
    f.says("first");
    let screen = f.open();
    let Some(RowsUpdate::Reset { rows, .. }) = f.rows_update(screen) else {
        panic!("not a reset");
    };
    assert_eq!(rows.last().map(|row| row.text.as_str()), Some("first"));

    f.says("second");
    let screen = f.synced().expect("a new row");
    let Some(RowsUpdate::Patch { splices, .. }) = f.rows_update(screen.clone()) else {
        panic!("not a patch");
    };
    assert_eq!(splices.len(), 1);
    assert_eq!(
        splices[0].inserted.last().map(|row| row.text.as_str()),
        Some("second")
    );
    assert_eq!(f.rows_update(screen), None, "the head holds them");

    let screen = f.open();
    assert!(
        matches!(f.rows_update(screen), Some(RowsUpdate::Reset { .. })),
        "the page that opens holds no rows"
    );
}

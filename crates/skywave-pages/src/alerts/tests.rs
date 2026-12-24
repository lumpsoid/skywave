#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{DateTime, TimeZone, Utc};
use skywave_proto::{
    ApprovalId, CommandId, ContextId, Decision, Event, EventBatch, EventKind, SessionState,
    ShellEnd,
};
use skywave_replica::{
    Core, DeviceId, PairedCredentials, PairedLink, PendingApprovalRef, RunWhen, Seam, Seq,
};

use super::*;

/// A paired core with no engine and one session, not open, and the alerts
/// as a worker starts them, having seen the core once.
struct Fixture {
    _dir: tempfile::TempDir,
    core: Core,
    seam: Seam,
    alerts: Alerts,
    switches: NotificationSwitches,
    session: SessionId,
    /// This device.
    me: DeviceId,
}

impl Fixture {
    /// Offline: the core counts no approval and no turn it saw offline.
    fn offline() -> Fixture {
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
        let mut f = Fixture {
            _dir: dir,
            core,
            seam,
            alerts: Alerts::default(),
            switches: NotificationSwitches::ON,
            session: SessionId::new(),
            me,
        };
        f.create(f.session);
        assert_eq!(f.synced(), [], "the first change alerts on nothing");
        f
    }

    fn online() -> Fixture {
        let mut f = Fixture::offline();
        f.seam.set_link(PairedLink::Online { latency_ms: 5 });
        f.synced();
        f
    }

    /// What the alerts answer to the replica as it is now.
    fn synced(&mut self) -> Vec<Notification> {
        self.alerts.synced(&self.core.attention(), self.switches)
    }

    fn apply(
        &self,
        session: SessionId,
        at: DateTime<Utc>,
        kind: EventKind,
        run: Option<CommandId>,
    ) {
        let event = Event {
            session_id: session,
            at,
            command_id: run.filter(|_| kind.logged_by_command()),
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

    /// Logs `kind` in `session`, then answers what the replica asks now.
    fn log_in(&mut self, session: SessionId, kind: EventKind) -> Vec<Notification> {
        self.apply(session, Utc::now(), kind, None);
        self.synced()
    }

    /// Logs `kind` in the fixture's session.
    fn log(&mut self, kind: EventKind) -> Vec<Notification> {
        self.log_in(self.session, kind)
    }

    fn create(&mut self, session: SessionId) {
        let created = EventKind::SessionCreated {
            workdir: "/srv/work".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        self.apply(session, Utc::now(), created, Some(CommandId::new()));
    }

    fn title(&self, session: SessionId) -> String {
        self.core.session_title(session).unwrap()
    }

    fn id(&mut self, session: SessionId, kind: AlertKind) -> NotificationId {
        self.alerts.ids.id(session, kind)
    }
}

fn approval(id: ApprovalId) -> EventKind {
    EventKind::ApprovalRequested {
        id,
        call: None,
        tool: "Bash".into(),
        summary: "ls".into(),
        input: None,
        suggestions: Vec::new(),
        shell: None,
    }
}

fn working() -> EventKind {
    EventKind::SessionStateChanged(SessionState::AgentWorking)
}

fn idle() -> EventKind {
    EventKind::SessionStateChanged(SessionState::Idle)
}

/// The ids `out` posts, with their sessions, and the ids it takes down.
fn split(out: &[Notification]) -> (Vec<(NotificationId, SessionId)>, Vec<NotificationId>) {
    let mut posted = Vec::new();
    let mut dismissed = Vec::new();
    for notification in out {
        match notification {
            Notification::Post { id, session, .. } => posted.push((*id, *session)),
            Notification::Dismiss { id } => dismissed.push(*id),
            Notification::Stopped { .. } => panic!("only the hub stops"),
        }
    }
    (posted, dismissed)
}

#[test]
fn a_new_approval_posts_but_one_counted_at_the_first_change_does_not() {
    let f = Fixture::offline();
    let mut attention = f.core.attention();
    let mut alerts = Alerts::default();
    attention.alerts += 1;
    attention.approvals.push(PendingApprovalRef {
        id: ApprovalId::new(),
        session_id: f.session,
        title: "work\u{7}".into(),
        alerted_at: attention.alerts,
    });

    // Alerts that start at that count say nothing.
    assert_eq!(alerts.synced(&attention, NotificationSwitches::ON), []);

    let mut alerts = Alerts::default();
    let _ = alerts.synced(&f.core.attention(), NotificationSwitches::ON);
    let out = alerts.synced(&attention, NotificationSwitches::ON);
    let [
        Notification::Post {
            kind,
            title,
            body,
            session,
            ..
        },
    ] = out.as_slice()
    else {
        panic!("one post: {out:?}");
    };
    assert_eq!(*kind, AlertKind::Approval);
    assert_eq!(title, "work");
    assert_eq!(body, "approval needed · work");
    assert_eq!(*session, f.session);
}

#[test]
fn each_session_has_its_own_approval_notification_taken_down_when_answered_elsewhere() {
    let mut f = Fixture::online();
    let (a, b) = (f.session, SessionId::new());
    f.create(b);
    f.synced();
    // Each agent is working when its approval comes in, as a real one does
    // inside a turn: answered elsewhere, it is still working, not idle.
    for session in [a, b] {
        assert_eq!(f.log_in(session, working()), []);
    }
    let (in_a, in_b) = (ApprovalId::new(), ApprovalId::new());
    let posted_a = f.log_in(a, approval(in_a));
    let posted_b = f.log_in(b, approval(in_b));
    let id_a = f.id(a, AlertKind::Approval);
    let id_b = f.id(b, AlertKind::Approval);
    assert_eq!(split(&posted_a), (vec![(id_a, a)], vec![]));
    assert_eq!(split(&posted_b), (vec![(id_b, b)], vec![]));
    assert_ne!(id_a, id_b, "b's does not replace a's");

    // Another device answers a's: a's notification goes, b's stays.
    let resolved = EventKind::ApprovalResolved {
        id: in_a,
        decision: Decision::Approve,
        by: DeviceId::new(),
        rule: None,
    };
    assert_eq!(f.log_in(a, resolved), [Notification::Dismiss { id: id_a }]);
    // Once.
    assert_eq!(f.synced(), []);
    // Cancelled counts as answered too.
    let cancelled = EventKind::ApprovalCancelled {
        id: in_b,
        reason: "daemon restarted".into(),
    };
    assert_eq!(f.log_in(b, cancelled), [Notification::Dismiss { id: id_b }]);
}

#[test]
fn with_all_off_an_approval_posts_nothing() {
    let mut f = Fixture::online();
    f.switches.all = false;
    f.log(working());
    assert_eq!(f.log(approval(ApprovalId::new())), []);

    // Switched on again, the next approval posts once.
    f.switches.all = true;
    let session = f.session;
    let id = f.id(session, AlertKind::Approval);
    let out = f.log(approval(ApprovalId::new()));
    assert_eq!(split(&out), (vec![(id, session)], vec![]));
}

#[test]
fn a_long_shell_run_of_this_devices_posts_once() {
    let mut f = Fixture::offline();
    let (run, me, session) = (CommandId::new(), f.me, f.session);
    let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 1, 0).unwrap();
    let requested = EventKind::ShellRequested {
        command: "make test".into(),
        when: RunWhen::Always,
        by: me,
    };
    f.apply(session, at, requested, Some(run));
    let started = EventKind::ShellStarted {
        run,
        cwd: "/srv/work".into(),
    };
    f.apply(session, at, started, Some(run));
    let finished = EventKind::ShellFinished {
        run,
        by: me,
        started_at: Some(at),
        command_line: "make test".into(),
        end: ShellEnd::Exited { code: 1 },
        cwd: None,
        preview: String::new(),
        lines: 0,
        output: None,
        truncated: false,
    };
    f.apply(
        session,
        at + chrono::Duration::seconds(11),
        finished,
        Some(run),
    );

    let title = f.title(session);
    let id = f.id(session, AlertKind::Shell);
    let posted = Notification::Post {
        id,
        kind: AlertKind::Shell,
        title: title.clone(),
        body: format!("make test · exit 1 · {title}"),
        session,
    };
    assert_eq!(f.synced(), std::slice::from_ref(&posted));
    // Once only.
    assert_eq!(f.synced(), []);
    // Alerts whose first change already counts it still say so.
    let mut fresh = Alerts::default();
    assert_eq!(fresh.synced(&f.core.attention(), f.switches), [posted]);
}

#[test]
fn a_session_that_went_idle_posts_once() {
    let mut f = Fixture::online();
    let session = f.session;
    let title = f.title(session);
    assert_eq!(f.log(working()), []);
    let id = f.id(session, AlertKind::Idle);
    assert_ne!(id, f.id(session, AlertKind::Approval));
    let posted = Notification::Post {
        id,
        kind: AlertKind::Idle,
        title: title.clone(),
        body: format!("agent idle · {title}"),
        session,
    };
    assert_eq!(f.log(idle()), [posted]);
    // Once only.
    assert_eq!(f.synced(), []);
}

#[test]
fn an_idle_notification_is_taken_down_when_the_session_works_again() {
    let mut f = Fixture::online();
    let id = f.id(f.session, AlertKind::Idle);
    f.log(working());
    assert_eq!(split(&f.log(idle())), (vec![(id, f.session)], vec![]));
    assert_eq!(f.log(working()), [Notification::Dismiss { id }]);
    // Once.
    assert_eq!(f.synced(), []);
}

#[test]
fn a_turn_seen_only_offline_posts_nothing() {
    let mut f = Fixture::offline();
    f.log(working());
    assert_eq!(f.log(idle()), []);
    assert!(f.core.attention().idle.is_empty());
}

#[test]
fn with_idle_off_a_session_going_idle_posts_nothing_but_still_dismisses() {
    let mut f = Fixture::online();
    let (session, id) = (f.session, f.id(f.session, AlertKind::Idle));
    f.switches.idle = false;
    f.log(working());
    assert_eq!(f.log(idle()), []);
    // Never posted, yet the session working again still takes it down: the
    // watcher saw it go idle all the same.
    assert_eq!(f.log(working()), [Notification::Dismiss { id }]);

    // Switched back on, the next time the agent goes idle posts once.
    f.switches.idle = true;
    assert_eq!(split(&f.log(idle())), (vec![(id, session)], vec![]));
}

/// The app's own notification never takes a session's place, and opening
/// the app again takes down the one it posted.
#[test]
fn the_stopped_notification_is_apart_from_every_session_and_taken_down_on_restart() {
    let Notification::Stopped { id, .. } = stopped() else {
        panic!("not the stopped notification");
    };
    assert!(id.0 < -1, "not a session's, nor the background service's");
    assert_eq!(restarted(), Notification::Dismiss { id });
}

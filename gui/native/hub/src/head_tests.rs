#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{TimeZone, Utc};
use skywave_proto::{
    CommandId, CommandKind, CommandResult, Event, EventBatch, EventKind, RejectReason,
};
use skywave_replica::{
    CaptureFormat, ContentHash, Core, CoreError, DeviceId, PairedCredentials, RunWhen,
    ScreenAction, ScreenDevice, ScreenImage, ScreenOutcome, ScreenShot, Seam, Seq,
};

use super::*;
use crate::lifecycle::{Holder, Target};
use crate::signals::{ActionIntent, CreatePrompt, CreatePromptIntent, ScreenView};

/// The head over a detached, paired core, with one session open.
/// Dispatches go to the core one by one, in order, as the dispatcher
/// thread takes them; their results come back when asked for.
struct Rig {
    _dir: tempfile::TempDir,
    core: Core,
    seam: Seam,
    head: Head,
    clock: Clock,
    session: SessionId,
    /// This device.
    me: DeviceId,
    /// Every action dispatched, in order.
    actions: Vec<Action>,
    /// Results not handed to the head yet.
    done: Vec<Dispatched>,
}

impl Rig {
    /// Back to the session list, online.
    fn online_on_the_list(&mut self) {
        self.seam
            .set_link(skywave_replica::PairedLink::Online { latency_ms: 5 });
        self.intent(GuiIntent::Act {
            action: ActionIntent::Back,
        });
        self.results();
        self.view();
    }
}

impl Rig {
    fn new() -> Rig {
        Rig::on(Head::default())
    }

    /// A rig whose head acts as on a phone, whatever this was built for.
    fn mobile() -> Rig {
        Rig::on(Head::with_target(Target::Mobile))
    }

    fn on(head: Head) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let seam = core.seam();
        core.dispatch(Action::Pair {
            address: "srv:7443".into(),
            code: "ABCDE12345".into(),
            fingerprint: "ab:cd:ef".into(),
        })
        .unwrap();
        let me = DeviceId::new();
        seam.pairing_succeeded(
            &"srv:7443".parse().unwrap(),
            PairedCredentials {
                device_id: me,
                device_key_pem: "KEY".into(),
                device_cert_pem: "CERT".into(),
                ca_cert_pem: "CA".into(),
            },
        )
        .unwrap();
        let session = SessionId::new();
        let kind = EventKind::SessionCreated {
            workdir: "/srv/work".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        seam.apply_events(&EventBatch {
            from: Seq(seam.cursor().unwrap().0 + 1),
            events: vec![Event {
                session_id: session,
                at: Utc.with_ymd_and_hms(2026, 10, 31, 12, 0, 0).unwrap(),
                command_id: kind.logged_by_command().then(CommandId::new),
                context: skywave_proto::ContextId::first_of(session),
                kind,
            }],
        })
        .unwrap();
        let mut rig = Rig {
            _dir: dir,
            core,
            seam,
            head,
            clock: Clock::read(),
            session,
            me,
            actions: Vec::new(),
            done: Vec::new(),
        };
        rig.view();
        rig.intent(GuiIntent::Act {
            action: ActionIntent::OpenSession {
                session_id: session.0.to_string(),
            },
        });
        rig.results();
        rig.view();
        rig.actions.clear();
        rig
    }

    fn apply(&mut self, outs: Vec<Out>) -> Vec<Out> {
        let mut rest = Vec::new();
        for out in outs {
            match out {
                Out::Dispatch(tag, action) => {
                    self.actions.push(action.clone());
                    let result = self.core.dispatch(action);
                    self.done.push(Dispatched { tag, result });
                }
                other => rest.push(other),
            }
        }
        rest
    }

    fn view(&mut self) -> Vec<Out> {
        let outs = self.head.on_view(self.core.view(), self.clock);
        self.apply(outs)
    }

    fn intent(&mut self, intent: GuiIntent) -> Vec<Out> {
        let outs = self.head.on_intent(intent, self.clock);
        self.apply(outs)
    }

    fn results(&mut self) -> Vec<Out> {
        let mut all = Vec::new();
        for done in std::mem::take(&mut self.done) {
            let outs = self.head.on_dispatched(done, self.clock);
            all.extend(self.apply(outs));
        }
        all
    }

    fn wait(&mut self, d: Duration) -> Vec<Out> {
        self.clock = self.clock.after(d);
        let outs = self.head.on_wake(self.clock);
        self.apply(outs)
    }

    fn kinds(&self) -> Vec<&'static str> {
        self.actions
            .iter()
            .map(|a| match a {
                Action::SaveDraft { .. } => "save draft",
                Action::SendMessage { .. } => "send",
                Action::MarkRead { .. } => "mark read",
                Action::Back => "back",
                Action::RunShell { .. } => "run shell",
                Action::StopShell { .. } => "stop shell",
                Action::SetComposerMode { .. } => "set mode",
                Action::Discard(_) => "discard",
                Action::SaveSnippet { .. } => "save snippet",
                Action::UseSnippet(_) => "use snippet",
                Action::Attach { .. } => "attach",
                Action::Detach { .. } => "detach",
                Action::AttachFile { .. } => "attach file",
                Action::DetachFile { .. } => "detach file",
                _ => "other",
            })
            .collect()
    }
}

fn errors(outs: &[Out]) -> Vec<String> {
    outs.iter()
        .filter_map(|out| match out {
            Out::Effect(PlatformEffect::Error { text }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_malformed_id_is_an_error_not_an_action() {
    let mut rig = Rig::new();
    let outs = rig.intent(GuiIntent::Act {
        action: ActionIntent::OpenSession {
            session_id: "not-a-uuid".into(),
        },
    });
    assert_eq!(errors(&outs), ["not a session id: \"not-a-uuid\""]);
    let outs = rig.intent(GuiIntent::Act {
        action: ActionIntent::DeleteBlob {
            blob_id: "nope".into(),
        },
    });
    assert_eq!(errors(&outs), ["not a blob id: \"nope\""]);
    let outs = rig.intent(GuiIntent::StopShellRun {
        session_id: rig.session.0.to_string(),
        run_id: "?".into(),
    });
    assert_eq!(errors(&outs).len(), 1);
    assert!(rig.actions.is_empty());
}

#[test]
fn a_fresh_head_holds_the_link_on_screen_without_the_service() {
    for head in [Head::default(), Head::with_target(Target::Mobile)] {
        assert!(head.awake().holds(Holder::Visible));
        assert!(!head.awake().holds(Holder::Service));
    }
    assert_eq!(*Head::default().awake(), Awake::new(Target::BUILT));
}

/// The kinds of what `outs` does to the core, in order: the dispatched
/// actions and the suspends and resumes.
fn core_calls(outs: &[Out]) -> Vec<String> {
    outs.iter()
        .filter_map(|out| match out {
            Out::Dispatch(_, action) => Some(format!("{action:?}")),
            Out::Suspend => Some("Suspend".into()),
            Out::Resume => Some("Resume".into()),
            _ => None,
        })
        .map(|s| {
            s.split([' ', '(', '{'])
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

#[test]
fn a_phone_suspends_when_backgrounded_without_the_service() {
    let mut rig = Rig::mobile();
    let outs = rig.head.on_intent(GuiIntent::AppBackgrounded, rig.clock);
    assert_eq!(core_calls(&outs), ["Suspend"]);
    let outs = rig.head.on_intent(GuiIntent::AppForegrounded, rig.clock);
    assert_eq!(core_calls(&outs), ["Resume", "RetryNow"]);
}

#[test]
fn a_phone_with_the_service_running_does_not_suspend_when_backgrounded() {
    let mut rig = Rig::mobile();
    let outs = rig
        .head
        .on_intent(GuiIntent::BackgroundService { running: true }, rig.clock);
    assert_eq!(core_calls(&outs), Vec::<String>::new());
    let outs = rig.head.on_intent(GuiIntent::AppBackgrounded, rig.clock);
    assert_eq!(core_calls(&outs), Vec::<String>::new());
}

#[test]
fn the_service_stopping_while_backgrounded_suspends_and_starting_resumes() {
    let mut rig = Rig::mobile();
    rig.head
        .on_intent(GuiIntent::BackgroundService { running: true }, rig.clock);
    rig.head.on_intent(GuiIntent::AppBackgrounded, rig.clock);
    let outs = rig
        .head
        .on_intent(GuiIntent::BackgroundService { running: false }, rig.clock);
    assert_eq!(core_calls(&outs), ["Suspend"]);
    let outs = rig
        .head
        .on_intent(GuiIntent::BackgroundService { running: true }, rig.clock);
    assert_eq!(core_calls(&outs), ["Resume", "RetryNow"]);
}

/// The service kept the link up off screen, maybe in a long backoff wait;
/// the user looking is when that wait costs, so it is cut short.
#[test]
fn a_phone_foregrounded_while_the_service_holds_retries_without_resuming() {
    let mut rig = Rig::mobile();
    rig.head
        .on_intent(GuiIntent::BackgroundService { running: true }, rig.clock);
    rig.head.on_intent(GuiIntent::AppBackgrounded, rig.clock);
    let outs = rig.head.on_intent(GuiIntent::AppForegrounded, rig.clock);
    assert_eq!(core_calls(&outs), ["RetryNow"]);
}

/// After the Activity is recreated, `onResume` reports the app on screen
/// again after `onShow` already did.
#[test]
fn a_phone_foregrounded_twice_resumes_once() {
    let mut rig = Rig::mobile();
    rig.head.on_intent(GuiIntent::AppBackgrounded, rig.clock);
    let outs = rig.head.on_intent(GuiIntent::AppForegrounded, rig.clock);
    assert_eq!(core_calls(&outs), ["Resume", "RetryNow"]);
    let outs = rig.head.on_intent(GuiIntent::AppForegrounded, rig.clock);
    assert_eq!(core_calls(&outs), Vec::<String>::new());
}

#[test]
fn a_desktop_never_suspends_whatever_the_reports() {
    let mut rig = Rig::on(Head::with_target(Target::Desktop));
    let mut outs = Vec::new();
    for intent in [
        GuiIntent::AppBackgrounded,
        GuiIntent::BackgroundService { running: true },
        GuiIntent::BackgroundService { running: false },
        GuiIntent::AppForegrounded,
        GuiIntent::AppForegrounded,
        GuiIntent::AppBackgrounded,
    ] {
        outs.extend(rig.head.on_intent(intent, rig.clock));
    }
    assert_eq!(core_calls(&outs), Vec::<String>::new());
}

impl Rig {
    /// The worker tells the head that the notification switches changed.
    fn switches(&mut self, notifications: NotificationSwitches) {
        self.head.on_preferences(HeadPreferences { notifications });
    }
}

#[test]
fn a_service_holds_the_link_until_kotlin_reports_it_stopped() {
    let mut rig = Rig::mobile();
    rig.intent(GuiIntent::BackgroundService { running: true });
    let outs = rig.intent(GuiIntent::AppBackgrounded);
    assert_eq!(core_calls(&outs), Vec::<String>::new());
    assert!(rig.head.awake().holds(Holder::Service));
    let outs = rig.intent(GuiIntent::BackgroundService { running: false });
    assert_eq!(core_calls(&outs), ["Suspend"]);
}

#[test]
fn app_ready_resends_everything() {
    let mut rig = Rig::new();
    assert!(rig.wait(Duration::ZERO).is_empty(), "nothing changed");
    let outs = rig.intent(GuiIntent::AppReady);
    assert!(outs.iter().any(|o| matches!(o, Out::Screen(_))));
    assert!(
        outs.iter()
            .any(|o| matches!(o, Out::Shell(ShellUpdate::Snapshot { .. })))
    );
    assert!(outs.iter().any(|o| matches!(o, Out::AppScreen(_))));
}

#[test]
fn a_new_approval_notifies_but_the_first_snapshot_does_not() {
    let mut rig = Rig::new();
    let mut view = rig.core.view();
    view.attention.alerts += 1;
    view.attention
        .approvals
        .push(skywave_replica::PendingApprovalRef {
            id: skywave_replica::ApprovalId::new(),
            session_id: rig.session,
            title: "work\u{7}".into(),
            alerted_at: view.attention.alerts,
        });
    let outs = rig.head.on_view(view, rig.clock);
    let notified: Vec<_> = outs
        .iter()
        .filter_map(|o| match o {
            Out::Effect(PlatformEffect::Notify { title, body, .. }) => Some((title, body)),
            _ => None,
        })
        .collect();
    assert_eq!(
        notified,
        [(&"work".to_owned(), &"approval needed · work".to_owned())]
    );
    assert_eq!(shown_kinds(&outs), [NotifyKind::Approval]);
    // A head that starts at that count does not alert.
    let mut fresh = Head::default();
    let outs = fresh.on_view(rig.head.view.clone().unwrap(), rig.clock);
    assert!(
        !outs
            .iter()
            .any(|o| matches!(o, Out::Effect(PlatformEffect::Notify { .. })))
    );
}

impl Rig {
    /// Logs `kinds` in `session` and shows the head the view that follows.
    fn log_in(&mut self, session: SessionId, kinds: Vec<EventKind>) -> Vec<Out> {
        let from = Seq(self.seam.cursor().unwrap().0 + 1);
        let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 1, 0).unwrap();
        let events = kinds
            .into_iter()
            .map(|kind| Event {
                session_id: session,
                at,
                command_id: None,
                context: skywave_proto::ContextId::first_of(session),
                kind,
            })
            .collect();
        self.seam
            .apply_events(&EventBatch { from, events })
            .unwrap();
        self.view()
    }
}

/// The notifications `outs` shows, as `(id, session_id)`, and the ids it
/// takes down.
fn notifications(outs: &[Out]) -> (Vec<(i32, Option<String>)>, Vec<i32>) {
    let mut shown = Vec::new();
    let mut dismissed = Vec::new();
    for out in outs {
        match out {
            Out::Effect(PlatformEffect::Notify { id, session_id, .. }) => {
                shown.push((*id, session_id.clone()));
            }
            Out::Effect(PlatformEffect::Dismiss { id }) => dismissed.push(*id),
            _ => {}
        }
    }
    (shown, dismissed)
}

#[test]
fn each_session_has_its_own_notification_taken_down_when_answered_elsewhere() {
    use skywave_proto::{ApprovalId, Decision};
    let mut rig = Rig::new();
    rig.online_on_the_list();
    let (a, b) = (rig.session, SessionId::new());
    rig.log_in(
        b,
        vec![EventKind::SessionCreated {
            workdir: "/srv/other".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        }],
    );
    // Each agent is working when its approval comes in, as a real one does
    // inside a turn: answered elsewhere, it is still working, not idle.
    for session in [a, b] {
        rig.log_in(
            session,
            vec![EventKind::SessionStateChanged(
                skywave_proto::SessionState::AgentWorking,
            )],
        );
    }
    let approval = |id| EventKind::ApprovalRequested {
        id,
        call: None,
        tool: "Bash".into(),
        summary: "ls".into(),
        input: None,
        suggestions: Vec::new(),
        shell: None,
    };
    let (in_a, in_b) = (ApprovalId::new(), ApprovalId::new());
    let (shown_a, none) = notifications(&rig.log_in(a, vec![approval(in_a)]));
    assert!(none.is_empty());
    let (shown_b, none) = notifications(&rig.log_in(b, vec![approval(in_b)]));
    assert!(none.is_empty());
    let [(id_a, Some(session_a))] = shown_a.as_slice() else {
        panic!("one notification for a: {shown_a:?}");
    };
    let [(id_b, Some(session_b))] = shown_b.as_slice() else {
        panic!("one notification for b: {shown_b:?}");
    };
    assert_eq!((session_a, session_b), (&a.0.to_string(), &b.0.to_string()));
    assert_ne!(id_a, id_b, "b's does not replace a's");

    // Another device answers a's: a's notification goes, b's stays.
    let outs = rig.log_in(
        a,
        vec![EventKind::ApprovalResolved {
            id: in_a,
            decision: Decision::Approve,
            by: DeviceId::new(),
            rule: None,
        }],
    );
    assert_eq!(notifications(&outs), (vec![], vec![*id_a]));
    // Once.
    assert_eq!(notifications(&rig.view()), (vec![], vec![]));
    // Cancelled counts as answered too.
    let outs = rig.log_in(
        b,
        vec![EventKind::ApprovalCancelled {
            id: in_b,
            reason: "daemon restarted".into(),
        }],
    );
    assert_eq!(notifications(&outs), (vec![], vec![*id_b]));
}

impl Rig {
    /// Logs `kinds` as the agent's events in the open session, and shows
    /// the head the view that follows; what it sent Dart then.
    fn log(&mut self, kinds: Vec<EventKind>) -> Vec<Out> {
        let from = Seq(self.seam.cursor().unwrap().0 + 1);
        let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 1, 0).unwrap();
        let events = kinds
            .into_iter()
            .map(|kind| Event {
                session_id: self.session,
                at,
                command_id: None,
                context: skywave_proto::ContextId::first_of(self.session),
                kind,
            })
            .collect();
        self.seam
            .apply_events(&EventBatch { from, events })
            .unwrap();
        self.view()
    }
}

/// The screen the head last sent.
fn sent_screen(rig: &Rig) -> ScreenView {
    rig.head.sent.screen.as_ref().unwrap().screen.clone()
}

impl Rig {
    /// The worker's session list makes a session of `conversation` in
    /// `/srv/app`, whose page the replica opens.
    fn creates(&mut self, conversation: &str) {
        self.core
            .dispatch(Action::CreateSession {
                workdir: "/srv/app".into(),
                conversation: Some(conversation.into()),
                worktree: None,
            })
            .unwrap();
        self.view();
    }
}

/// A rig on the page of a session the server refused to create, with the
/// prompt to recreate it.
fn recreating() -> (Rig, SessionId, CreatePrompt) {
    let mut rig = Rig::new();
    rig.creates("abc-123");
    // The command never reached the server.
    let (command, created) = rig
        .seam
        .pending_outbox()
        .unwrap()
        .into_iter()
        .find_map(|entry| match entry.command.kind {
            CommandKind::CreateSession { session_id, .. } => Some((entry.command.id, session_id)),
            _ => None,
        })
        .expect("the create is queued");
    rig.seam.command_undeliverable(command).unwrap();
    rig.view();
    rig.intent(GuiIntent::RecreateOpen);
    let prompt = shown_recreate(&rig).expect("the prompt opens on the refused session's page");
    (rig, created, prompt)
}

fn shown_recreate(rig: &Rig) -> Option<CreatePrompt> {
    match sent_screen(rig) {
        ScreenView::Session { session } => session.create,
        other => panic!("not a session's page: {other:?}"),
    }
}

fn recreate(rig: &mut Rig, intent: CreatePromptIntent) {
    rig.intent(GuiIntent::Recreate { intent });
}

#[test]
fn a_creating_session_opens_at_once() {
    let mut rig = Rig::new();
    rig.creates("");
    assert!(
        matches!(sent_screen(&rig), ScreenView::Session { .. }),
        "the new session's page opens at once"
    );
}

#[test]
fn recreate_opens_the_prompt_filled_and_sends_recreate_session() {
    let (mut rig, created, prompt) = recreating();
    assert_eq!(prompt.input, "/srv/app");
    assert_eq!(prompt.conversation, "abc-123");

    let rev = prompt.input_rev;
    let worktree = "  feat/x\u{7}".into();
    recreate(
        &mut rig,
        CreatePromptIntent::WorktreeTyped { rev, worktree },
    );
    recreate(&mut rig, CreatePromptIntent::Accept);
    assert_eq!(
        rig.actions.last(),
        Some(&Action::RecreateSession {
            session_id: created,
            workdir: "/srv/app".into(),
            conversation: Some("abc-123".into()),
            worktree: Some("  feat/x".into()),
        })
    );
    rig.results();
    rig.view();
    assert_eq!(shown_recreate(&rig), None, "the prompt closes once taken");
    let queued: Vec<SessionId> = rig
        .seam
        .pending_outbox()
        .unwrap()
        .into_iter()
        .filter_map(|entry| match entry.command.kind {
            CommandKind::CreateSession { session_id, .. } => Some(session_id),
            _ => None,
        })
        .collect();
    assert_eq!(queued, [created]);
}

#[test]
fn an_edit_of_an_older_fill_leaves_the_recreate_prompt() {
    let (mut rig, _, first) = recreating();
    recreate(&mut rig, CreatePromptIntent::Cancel);
    assert_eq!(shown_recreate(&rig), None);
    rig.intent(GuiIntent::RecreateOpen);
    let late = CreatePromptIntent::WorkdirTyped {
        rev: first.input_rev,
        workdir: "/late".into(),
    };
    recreate(&mut rig, late);
    let prompt = shown_recreate(&rig).unwrap();
    assert_eq!(prompt.input, "/srv/app");
    assert!(prompt.input_rev > first.input_rev);
}

#[test]
fn a_recreate_prompt_goes_with_its_page() {
    let (mut rig, created, _) = recreating();
    rig.core
        .dispatch(Action::Navigate(skywave_replica::Route::SessionList))
        .unwrap();
    rig.view();
    rig.intent(GuiIntent::Act {
        action: ActionIntent::OpenSession {
            session_id: created.0.to_string(),
        },
    });
    rig.results();
    rig.view();
    assert_eq!(shown_recreate(&rig), None);
}

/// A call `call` of `kind` titled `title`, made by the subagent `parent`
/// starts (`None`: the main agent).
fn a_call(
    parent: Option<skywave_proto::CallId>,
    call: skywave_proto::CallId,
    name: &str,
    kind: skywave_proto::ToolKind,
    title: &str,
) -> EventKind {
    use skywave_proto::{ToolCall, ToolDisplay};
    EventKind::ToolCall(ToolCall {
        parent,
        call: Some(call),
        name: name.into(),
        display: ToolDisplay {
            kind,
            title: title.into(),
            detail: None,
            body: None,
        },
        input: None,
    })
}

impl Rig {
    fn view_subagent(&mut self, call: Option<skywave_proto::CallId>) -> Vec<Out> {
        self.core
            .dispatch(Action::ViewSubagent {
                session_id: self.session,
                call,
            })
            .unwrap();
        self.view()
    }
}

impl Rig {
    /// The link down, retrying at `retry_at`.
    fn go_offline(&mut self, retry_at: chrono::DateTime<Utc>) {
        self.seam
            .set_link(skywave_replica::PairedLink::Reconnecting {
                attempt: 2,
                retry_at,
                offline_since: Utc::now(),
                reason: skywave_replica::LinkFailure::Unreachable,
            });
        self.view();
    }
}

/// Offline for hours, the hub never wakes for the link: no countdown to
/// redraw, whether the retry is far off, due or long past.
#[test]
fn offline_the_link_asks_for_no_wake_up() {
    let mut rig = Rig::new();
    rig.seam
        .set_link(skywave_replica::PairedLink::Online { latency_ms: 5 });
    rig.view();
    let online = rig.head.next_wake(rig.clock);
    for retry_in in [20, 0, -3_600] {
        rig.go_offline(Utc::now() + chrono::TimeDelta::seconds(retry_in));
        assert_eq!(
            rig.head.next_wake(rig.clock),
            online,
            "the retry {retry_in}s off"
        );
    }
}

#[test]
fn nothing_is_marked_read_from_a_subagents_view() {
    use skywave_proto::{CallId, ToolKind};
    let mut rig = Rig::new();
    let agent = CallId::new();
    rig.log(vec![a_call(
        None,
        agent,
        "Agent",
        ToolKind::Subagent,
        "Explore sync",
    )]);
    rig.view_subagent(Some(agent));
    rig.actions.clear();
    rig.intent(GuiIntent::FollowingChanged { following: true });
    rig.log(vec![a_call(
        Some(agent),
        CallId::new(),
        "Bash",
        ToolKind::Shell,
        "ls",
    )]);
    // Past the throttle, so an earlier mark cannot be what holds it back.
    rig.wait(skywave_present::policy::READ_MARK_EVERY * 2);
    assert!(!rig.kinds().contains(&"mark read"), "{:?}", rig.actions);
    // Positive control: the main view, following, marks.
    rig.view_subagent(None);
    rig.intent(GuiIntent::FollowingChanged { following: true });
    assert!(rig.kinds().contains(&"mark read"), "{:?}", rig.actions);
}

#[test]
fn a_session_under_a_page_of_darts_is_not_marked_read() {
    let mut rig = Rig::new();
    let said = |text: &str| EventKind::AgentMessage {
        parent: None,
        text: text.into(),
        full: None,
    };
    let cover = |rig: &mut Rig, session_id: Option<String>| {
        rig.intent(GuiIntent::Act {
            action: ActionIntent::CoverSession { session_id },
        });
        rig.results();
        rig.view();
    };
    rig.intent(GuiIntent::FollowingChanged { following: true });
    // Within the throttle: only leaving marks it now.
    rig.log(vec![said("seen")]);
    rig.actions.clear();
    let session = rig.session.0.to_string();
    cover(&mut rig, Some(session));
    assert_eq!(rig.kinds(), ["mark read", "other"], "{:?}", rig.actions);

    rig.actions.clear();
    rig.log(vec![said("under the page")]);
    assert_eq!(rig.head.next_wake(rig.clock), None);
    rig.wait(skywave_present::policy::READ_MARK_EVERY * 2);
    assert!(rig.actions.is_empty(), "{:?}", rig.actions);

    cover(&mut rig, None);
    assert_eq!(rig.kinds(), ["other", "mark read"], "{:?}", rig.actions);
}

impl Rig {
    /// The server says whether it runs shell commands, as its `hello` does.
    fn shell_enabled(&mut self, shell: bool) {
        self.hello(shell, false, false);
    }

    /// The server's `hello`: whether it runs shell commands, whether
    /// it allows bypass mode and whether it drives screens.
    fn hello(&mut self, shell: bool, bypass: bool, screen: bool) {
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
                shell,
                screen,
                bypass,
                login_expires: None,
                agent_login_offered: false,
                agent_logged_out: false,
                transcribe: false,
            })
            .unwrap();
        self.view();
    }

    /// The session page puts the core in `mode`; what the head sent Dart then.
    fn set_mode(&mut self, mode: ComposerMode) -> Vec<Out> {
        self.core
            .dispatch(Action::SetComposerMode {
                session_id: self.session,
                mode,
            })
            .unwrap();
        self.view()
    }

    /// Switches the open session's composer into shell mode, as the core
    /// takes it.
    fn switch_to_shell(&mut self) {
        self.shell_enabled(true);
        self.set_mode(ComposerMode::Shell);
        self.actions.clear();
    }

    /// Logs a shell event of the run `run` in the open session at `at`,
    /// and shows the head the view that follows; what it sent Dart then.
    fn log_shell(
        &mut self,
        run: CommandId,
        at: chrono::DateTime<Utc>,
        kind: EventKind,
    ) -> Vec<Out> {
        let from = Seq(self.seam.cursor().unwrap().0 + 1);
        let event = Event {
            session_id: self.session,
            at,
            command_id: kind.logged_by_command().then_some(run),
            context: skywave_proto::ContextId::first_of(self.session),
            kind,
        };
        self.seam
            .apply_events(&EventBatch {
                from,
                events: vec![event],
            })
            .unwrap();
        self.view()
    }

    /// The shell runs the head last sent Dart.
    fn runs(&self) -> &[crate::signals::ShellRunRow] {
        &self.head.sent.shell.as_ref().unwrap().1
    }

    fn last_action(&self) -> &Action {
        self.actions.last().unwrap()
    }
}

fn shell_updates(outs: &[Out]) -> Vec<String> {
    outs.iter()
        .filter_map(|out| match out {
            Out::Shell(ShellUpdate::Snapshot { runs, .. }) => Some(format!(
                "snapshot {:?}",
                runs.iter().map(|r| r.command.as_str()).collect::<Vec<_>>()
            )),
            Out::Shell(ShellUpdate::Upserted { run, index, .. }) => Some(format!(
                "upsert {}@{index} {}",
                run.command, run.state_label
            )),
            Out::Shell(ShellUpdate::Removed { .. }) => Some("removed".to_owned()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_stops_take_back_a_pending_run_and_stop_a_running_one() {
    let mut rig = Rig::new();
    rig.switch_to_shell();
    let id = rig.session.0.to_string();
    rig.intent(GuiIntent::StopShell {
        session_id: id.clone(),
    });
    assert!(rig.actions.is_empty(), "{:?}", rig.actions);

    // This device's run, not sent yet: the stop takes it back.
    let action = Action::RunShell {
        session_id: rig.session,
        command: "sleep 60".into(),
        when: RunWhen::Always,
    };
    rig.core.dispatch(action).unwrap();
    rig.view();
    let row = rig.runs()[0].clone();
    assert_eq!(row.state, crate::signals::ShellRunKind::Pending);
    assert!(row.can_stop && row.discardable, "{row:?}");
    rig.actions.clear();
    rig.intent(GuiIntent::StopShell {
        session_id: id.clone(),
    });
    assert_eq!(rig.kinds(), ["discard"]);
    rig.actions.clear();
    rig.intent(GuiIntent::StopShellRun {
        session_id: id.clone(),
        run_id: row.key.clone(),
    });
    assert_eq!(rig.kinds(), ["discard"], "the row's own stop too");
    rig.results();
    rig.view();
    assert!(rig.runs().is_empty());

    // Another device's run, running: stopped, then stopping.
    let run = CommandId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 1, 0).unwrap();
    rig.log_shell(
        run,
        at,
        EventKind::ShellRequested {
            command: "make".into(),
            when: RunWhen::Always,
            by: DeviceId::new(),
        },
    );
    rig.log_shell(
        run,
        at,
        EventKind::ShellStarted {
            run,
            cwd: "/srv/work".into(),
        },
    );
    let row = rig.runs()[0].clone();
    assert_eq!(row.state, crate::signals::ShellRunKind::Running);
    assert!(row.by_label.is_some_and(|by| by.starts_with("by device")));
    rig.actions.clear();
    rig.intent(GuiIntent::StopShellRun {
        session_id: id.clone(),
        run_id: row.key.clone(),
    });
    assert!(matches!(
        rig.last_action(),
        Action::StopShell { run: r, .. } if *r == run
    ));
    rig.actions.clear();
    rig.intent(GuiIntent::StopShell {
        session_id: id.clone(),
    });
    assert_eq!(rig.kinds(), ["stop shell"]);
    rig.results();
    rig.view();
    let row = rig.runs()[0].clone();
    assert!(row.stopping && !row.can_stop, "{row:?}");
    assert!(
        row.state_label.ends_with(" · stopping"),
        "{}",
        row.state_label
    );
    rig.actions.clear();
    rig.intent(GuiIntent::StopShellRun {
        session_id: id,
        run_id: row.key,
    });
    assert!(rig.actions.is_empty(), "stopped once: {:?}", rig.actions);
}

#[test]
fn shell_runs_go_out_as_a_snapshot_then_keyed_diffs() {
    let mut rig = Rig::new();
    rig.switch_to_shell();
    let run = CommandId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 1, 0).unwrap();
    rig.log_shell(
        run,
        at,
        EventKind::ShellRequested {
            command: "make".into(),
            when: RunWhen::OnSuccess,
            by: DeviceId::new(),
        },
    );
    let row = rig.runs()[0].clone();
    assert_eq!(row.key, run.0.to_string(), "keyed by the run id");
    assert_eq!(row.when_label.as_deref(), Some("if ok ✓"));
    let outs = rig.log_shell(
        run,
        at + chrono::Duration::seconds(1),
        EventKind::ShellStarted {
            run,
            cwd: "/srv/work".into(),
        },
    );
    let outs = shell_updates(&outs);
    assert_eq!(outs.len(), 1, "{outs:?}");
    assert!(outs[0].starts_with("upsert make@0 running"), "{outs:?}");
    // Nothing changed: nothing goes out.
    let outs = rig.intent(GuiIntent::FollowingChanged { following: false });
    assert!(shell_updates(&outs).is_empty());

    // The app asks again: a snapshot.
    let outs = rig.intent(GuiIntent::AppReady);
    assert_eq!(shell_updates(&outs), [r#"snapshot ["make"]"#]);
    // Another session: a snapshot of its runs.
    rig.intent(GuiIntent::Act {
        action: ActionIntent::Back,
    });
    rig.results();
    let outs = rig.view();
    assert_eq!(shell_updates(&outs), ["snapshot []"]);
}

#[test]
fn a_long_shell_run_of_this_devices_notifies() {
    let mut rig = Rig::new();
    let run = CommandId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 1, 0).unwrap();
    let me = rig.me;
    rig.log_shell(
        run,
        at,
        EventKind::ShellRequested {
            command: "make test".into(),
            when: RunWhen::Always,
            by: me,
        },
    );
    rig.log_shell(
        run,
        at,
        EventKind::ShellStarted {
            run,
            cwd: "/srv/work".into(),
        },
    );
    let from = Seq(rig.seam.cursor().unwrap().0 + 1);
    rig.seam
        .apply_events(&EventBatch {
            from,
            events: vec![Event {
                session_id: rig.session,
                at: at + chrono::Duration::seconds(11),
                command_id: None,
                context: skywave_proto::ContextId::first_of(rig.session),
                kind: EventKind::ShellFinished {
                    run,
                    by: me,
                    started_at: Some(at),
                    command_line: "make test".into(),
                    end: skywave_proto::ShellEnd::Exited { code: 1 },
                    cwd: None,
                    preview: String::new(),
                    lines: 0,
                    output: None,
                    truncated: false,
                },
            }],
        })
        .unwrap();
    let view = rig.core.view();
    let outs = rig.head.on_view(view.clone(), rig.clock);
    let notified: Vec<_> = outs
        .iter()
        .filter_map(|o| match o {
            Out::Effect(PlatformEffect::Notify {
                title,
                body,
                session_id,
                ..
            }) => Some((title.clone(), body.clone(), session_id.clone())),
            _ => None,
        })
        .collect();
    let title = rig.core.session_title(rig.session).unwrap();
    assert_eq!(
        notified,
        [(
            title.clone(),
            format!("make test · exit 1 · {title}"),
            Some(rig.session.0.to_string())
        )]
    );
    assert_eq!(shown_kinds(&outs), [NotifyKind::Shell]);
    // Once only.
    let outs = rig.head.on_view(view.clone(), rig.clock);
    assert!(
        !outs
            .iter()
            .any(|o| matches!(o, Out::Effect(PlatformEffect::Notify { .. })))
    );
    // A head whose first snapshot already counts it still says so.
    let mut fresh = Head::default();
    let outs = fresh.on_view(view, rig.clock);
    assert!(
        outs.iter()
            .any(|o| matches!(o, Out::Effect(PlatformEffect::Notify { .. })))
    );
}

/// The notices `outs` shows, as `(id, title, body, session_id, kind)`.
fn shown_notices(outs: &[Out]) -> Vec<(i32, String, String, Option<String>, NotifyKind)> {
    outs.iter()
        .filter_map(|o| match o {
            Out::Effect(PlatformEffect::Notify {
                id,
                title,
                body,
                session_id,
                kind,
            }) => Some((*id, title.clone(), body.clone(), session_id.clone(), *kind)),
            _ => None,
        })
        .collect()
}

/// The kinds of the notices `outs` shows.
fn shown_kinds(outs: &[Out]) -> Vec<NotifyKind> {
    shown_notices(outs)
        .into_iter()
        .map(|notice| notice.4)
        .collect()
}

#[test]
fn a_session_that_went_idle_notifies_once() {
    use skywave_proto::SessionState;
    let mut rig = Rig::new();
    let title = rig.core.session_title(rig.session).unwrap();
    rig.online_on_the_list();
    let session = rig.session;
    let working = rig.log(vec![EventKind::SessionStateChanged(
        SessionState::AgentWorking,
    )]);
    assert_eq!(notifications(&working), (vec![], vec![]));
    let outs = rig.log(vec![EventKind::SessionStateChanged(SessionState::Idle)]);
    let shown = shown_notices(&outs);
    let [(id, shown_title, body, session_id, kind)] = shown.as_slice() else {
        panic!("one idle notice: {shown:?}");
    };
    assert_eq!(shown_title, &title);
    assert_eq!(body, &format!("agent idle · {title}"));
    assert_eq!(session_id, &Some(session.0.to_string()));
    assert_eq!(kind, &NotifyKind::Idle);
    assert_eq!(*id, rig.head.notifications.id(session, Kind::Idle));
    assert_ne!(*id, rig.head.notifications.id(session, Kind::Approval));
    // Once only.
    assert_eq!(shown_notices(&rig.view()), []);
}

#[test]
fn an_idle_notice_is_taken_down_when_the_session_works_again() {
    use skywave_proto::SessionState;
    let mut rig = Rig::new();
    rig.online_on_the_list();
    rig.log(vec![EventKind::SessionStateChanged(
        SessionState::AgentWorking,
    )]);
    let idle = rig.log(vec![EventKind::SessionStateChanged(SessionState::Idle)]);
    let shown = shown_notices(&idle);
    let [(id, ..)] = shown.as_slice() else {
        panic!("one idle notice: {shown:?}");
    };
    let outs = rig.log(vec![EventKind::SessionStateChanged(
        SessionState::AgentWorking,
    )]);
    assert_eq!(notifications(&outs), (vec![], vec![*id]));
    // Once.
    assert_eq!(notifications(&rig.view()), (vec![], vec![]));
}

#[test]
fn a_turn_seen_only_in_a_catch_up_does_not_notify() {
    use skywave_proto::SessionState;
    // Not online: the core counts no turn it did not see online.
    let mut rig = Rig::new();
    rig.log(vec![EventKind::SessionStateChanged(
        SessionState::AgentWorking,
    )]);
    let outs = rig.log(vec![EventKind::SessionStateChanged(SessionState::Idle)]);
    assert!(rig.core.view().attention.idle.is_empty());
    assert_eq!(notifications(&outs), (vec![], vec![]));
    assert_eq!(shown_notices(&outs), []);
}

#[test]
fn with_idle_off_a_session_going_idle_posts_nothing_but_still_dismisses() {
    use skywave_proto::SessionState;
    let mut rig = Rig::new();
    rig.online_on_the_list();
    let session = rig.session;
    rig.switches(NotificationSwitches {
        all: true,
        approvals: true,
        idle: false,
        shell: true,
    });
    rig.log(vec![EventKind::SessionStateChanged(
        SessionState::AgentWorking,
    )]);
    let idle = rig.log(vec![EventKind::SessionStateChanged(SessionState::Idle)]);
    assert_eq!(shown_notices(&idle), []);
    // The head never showed a notice, yet the session working again still
    // sends its dismissal: the watcher observed the idle all the same.
    let outs = rig.log(vec![EventKind::SessionStateChanged(
        SessionState::AgentWorking,
    )]);
    assert_eq!(
        notifications(&outs),
        (vec![], vec![rig.head.notifications.id(session, Kind::Idle)])
    );
    // Switched back on, the next time the agent goes idle rings once.
    rig.switches(NotificationSwitches {
        all: true,
        approvals: true,
        idle: true,
        shell: true,
    });
    let outs = rig.log(vec![EventKind::SessionStateChanged(SessionState::Idle)]);
    let shown = shown_notices(&outs);
    let [(id, _, _, session_id, _)] = shown.as_slice() else {
        panic!("one idle notice: {shown:?}");
    };
    assert_eq!(*id, rig.head.notifications.id(session, Kind::Idle));
    assert_eq!(session_id, &Some(session.0.to_string()));
}

#[test]
fn with_all_off_an_approval_posts_nothing() {
    use skywave_proto::{ApprovalId, SessionState};
    let mut rig = Rig::new();
    rig.online_on_the_list();
    let session = rig.session;
    rig.switches(NotificationSwitches {
        all: false,
        approvals: true,
        idle: true,
        shell: true,
    });
    rig.log(vec![EventKind::SessionStateChanged(
        SessionState::AgentWorking,
    )]);
    let approval = |id| EventKind::ApprovalRequested {
        id,
        call: None,
        tool: "Bash".into(),
        summary: "ls".into(),
        input: None,
        suggestions: Vec::new(),
        shell: None,
    };
    let outs = rig.log(vec![approval(ApprovalId::new())]);
    assert_eq!(notifications(&outs), (vec![], vec![]));

    // Switched on again, the next approval rings once.
    rig.switches(NotificationSwitches {
        all: true,
        approvals: true,
        idle: true,
        shell: true,
    });
    let (shown, dismissed) = notifications(&rig.log(vec![approval(ApprovalId::new())]));
    assert!(dismissed.is_empty());
    let [(id, Some(session_id))] = shown.as_slice() else {
        panic!("one approval notification: {shown:?}");
    };
    assert_eq!(*id, rig.head.notifications.id(session, Kind::Approval));
    assert_eq!(session_id, &session.0.to_string());
}

#[test]
fn a_shell_command_saves_as_a_shell_snippet_and_blank_is_ignored() {
    let mut rig = Rig::new();
    let outs = rig.intent(GuiIntent::SaveShellCommand {
        command: "   ".into(),
        name: String::new(),
    });
    assert!(
        !outs
            .iter()
            .any(|o| matches!(o, Out::Effect(PlatformEffect::Notice { .. })))
    );
    assert!(rig.actions.is_empty(), "{:?}", rig.kinds());

    // Saved from agent mode, the command's text is kept as a shell command.
    let outs = rig.intent(GuiIntent::SaveShellCommand {
        command: "make test".into(),
        name: "tests".into(),
    });
    assert!(matches!(
        rig.last_action(),
        Action::SaveSnippet { kind: ComposerMode::Shell, text, .. } if text == "make test"
    ));
    assert!(outs.iter().any(|o| matches!(
        o,
        Out::Effect(PlatformEffect::Notice { text }) if text == "saved as a command"
    )));
    rig.results();
    let kinds: Vec<_> = rig.core.view().snippets.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [ComposerMode::Shell]);
}

impl Rig {
    /// Logs run `run` of `command` by this device as started at `at`.
    fn started_run(&mut self, run: CommandId, command: &str, at: chrono::DateTime<Utc>) {
        let me = self.me;
        self.log_shell(
            run,
            at,
            EventKind::ShellRequested {
                command: command.into(),
                when: RunWhen::Always,
                by: me,
            },
        );
        self.log_shell(
            run,
            at,
            EventKind::ShellStarted {
                run,
                cwd: "/srv/work".into(),
            },
        );
    }

    /// A finished run of `command` by this device, with `preview` of its
    /// `lines` lines and, when the preview does not hold them, `output`.
    fn finished_run(
        &mut self,
        command: &str,
        preview: &str,
        lines: u32,
        output: Option<skywave_proto::BlobRef>,
    ) -> CommandId {
        let run = CommandId::new();
        let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 1, 0).unwrap();
        self.started_run(run, command, at);
        let me = self.me;
        self.log_shell(
            run,
            at + chrono::Duration::seconds(2),
            EventKind::ShellFinished {
                run,
                by: me,
                started_at: Some(at),
                command_line: command.into(),
                end: skywave_proto::ShellEnd::Exited { code: 0 },
                cwd: None,
                preview: preview.into(),
                lines,
                truncated: output.is_some(),
                output,
            },
        );
        run
    }

    fn expand_run(&mut self, run: CommandId) -> Vec<Out> {
        self.intent(GuiIntent::ExpandShellRun {
            session_id: self.session.0.to_string(),
            run_id: run.0.to_string(),
        })
    }

    fn copy_run(&mut self, run: CommandId) -> Vec<Out> {
        self.intent(GuiIntent::CopyShellOutput {
            session_id: self.session.0.to_string(),
            run_id: run.0.to_string(),
        })
    }
}

fn copied(outs: &[Out]) -> Vec<String> {
    outs.iter()
        .filter_map(|out| match out {
            Out::Effect(PlatformEffect::CopyToClipboard { text }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn an_expanded_run_carries_its_whole_downloaded_output_stripped() {
    let mut rig = Rig::new();
    rig.switch_to_shell();
    let blob = skywave_proto::BlobId::new();
    let output = skywave_proto::BlobRef {
        id: blob,
        size: 40,
        sha256: skywave_proto::ContentHash::of(b""),
    };
    let run = rig.finished_run("make test", "line 3\nline 4", 4, Some(output));
    let row = rig.runs()[0].clone();
    assert!(!row.expanded && row.whole.is_none(), "{row:?}");

    // Expanding downloads it; until it is here there is nothing whole.
    rig.expand_run(run);
    assert_eq!(rig.actions, [Action::DownloadBlob(blob)]);
    let row = rig.runs()[0].clone();
    assert!(row.expanded, "{row:?}");
    assert_eq!(row.whole, None);
    // Copying before it is here copies nothing, not the preview.
    assert!(copied(&rig.copy_run(run)).is_empty());

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blob");
    std::fs::write(&path, b"\x1b[1mline 1\x1b[0m\nline\t2\nline 3\nline 4\n").unwrap();
    rig.seam
        .blob_status(blob, skywave_replica::BlobStatus::Available { path })
        .unwrap();
    rig.view();
    let row = rig.runs()[0].clone();
    assert_eq!(
        row.whole.as_deref(),
        Some("line 1\nline    2\nline 3\nline 4\n")
    );
    assert_eq!(row.whole_note, None, "all of it shows");
    assert_eq!(
        copied(&rig.copy_run(run)),
        ["line 1\nline\t2\nline 3\nline 4\n"]
    );

    // Collapsed, the row sends only its tail again.
    rig.intent(GuiIntent::CollapseShellRun {
        session_id: rig.session.0.to_string(),
        run_id: run.0.to_string(),
    });
    let row = rig.runs()[0].clone();
    assert!(!row.expanded && row.whole.is_none(), "{row:?}");
    assert_eq!(row.tail, "line 3\nline 4");
}

fn notices(outs: &[Out]) -> Vec<String> {
    outs.iter()
        .filter_map(|out| match out {
            Out::Effect(PlatformEffect::Notice { text }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// A run whose output was deleted on the server copies the tail it kept,
/// and the notice says that is all it is, and why.
#[test]
fn copying_a_run_whose_output_was_deleted_says_so() {
    let mut rig = Rig::new();
    rig.switch_to_shell();
    let blob = skywave_proto::BlobId::new();
    let output = skywave_proto::BlobRef {
        id: blob,
        size: 4000,
        sha256: skywave_proto::ContentHash::of(b""),
    };
    let run = rig.finished_run("make test", "line 39\nline 40", 40, Some(output));
    let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 3, 0).unwrap();
    let me = rig.me;
    rig.log_shell(
        CommandId::new(),
        at,
        EventKind::BlobDeleted {
            blob,
            holds: skywave_replica::BlobUse::ShellOutput,
            by: me,
        },
    );
    let outs = rig.copy_run(run);
    assert_eq!(copied(&outs), ["line 39\nline 40"]);
    assert!(rig.actions.is_empty(), "nothing to download");
    assert_eq!(
        notices(&outs),
        ["copied 15 B · only the kept tail · Deleted by you"]
    );

    // Positive control: a run with all of its output says only how much.
    let whole = rig.finished_run("ls", "a\nb", 2, None);
    assert_eq!(notices(&rig.copy_run(whole)), ["copied 3 B"]);
}

#[test]
fn an_expanded_run_without_a_blob_shows_its_own_text_and_what_is_missing() {
    let mut rig = Rig::new();
    rig.switch_to_shell();
    let whole = rig.finished_run("ls", "a\nb", 2, None);
    rig.expand_run(whole);
    assert!(rig.actions.is_empty(), "nothing to download");
    let row = rig.runs()[0].clone();
    assert_eq!((row.whole.as_deref(), row.whole_note), (Some("a\nb"), None));
    assert_eq!(copied(&rig.copy_run(whole)), ["a\nb"]);

    // A run still going has only its newest lines so far.
    let run = CommandId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 5, 0).unwrap();
    rig.started_run(run, "make", at);
    rig.log_shell(
        run,
        at,
        EventKind::ShellOutput {
            run,
            tail: "y\nz".into(),
            lines: 30,
            bytes: 300,
        },
    );
    rig.expand_run(run);
    let row = rig.runs()[1].clone();
    assert_eq!(row.whole.as_deref(), Some("y\nz"));
    assert_eq!(
        row.whole_note.as_deref(),
        Some(
            "… 28 earlier lines not shown · the newest lines so far; the whole output once it finishes"
        )
    );
}

impl Rig {
    /// Logs a screen event as `log_shell` logs a shell one; `command_id` is
    /// the request's id where the event carries it.
    fn log_screen(
        &mut self,
        command_id: Option<CommandId>,
        at: chrono::DateTime<Utc>,
        kind: EventKind,
    ) -> Vec<Out> {
        let from = Seq(self.seam.cursor().unwrap().0 + 1);
        let event = Event {
            session_id: self.session,
            at,
            command_id,
            context: skywave_proto::ContextId::first_of(self.session),
            kind,
        };
        self.seam
            .apply_events(&EventBatch {
                from,
                events: vec![event],
            })
            .unwrap();
        self.view()
    }
}

/// The app screen updates among `outs`.
fn app_screens(outs: &[Out]) -> Vec<AppScreenUpdate> {
    outs.iter()
        .filter_map(|out| match out {
            Out::AppScreen(update) => Some(update.clone()),
            _ => None,
        })
        .collect()
}

/// The screen actions this head dispatched, in order.
fn screen_actions(rig: &Rig) -> Vec<ScreenAction> {
    rig.actions
        .iter()
        .filter_map(|action| match action {
            Action::Screen { action, .. } => Some(action.clone()),
            _ => None,
        })
        .collect()
}

/// Logs a 1080x2400 capture of `emulator-5554`, asked for and done, and
/// returns its request's id with the outs of its result.
fn log_capture(rig: &mut Rig) -> (CommandId, Vec<Out>) {
    let me = rig.me;
    let capture = CommandId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 2, 0).unwrap();
    rig.log_screen(
        Some(capture),
        at,
        EventKind::ScreenRequested {
            action: ScreenAction::Capture {
                device: "emulator-5554".into(),
                full: false,
            },
            by: me,
        },
    );
    let outs = rig.log_screen(
        None,
        at + chrono::Duration::seconds(1),
        EventKind::ScreenDone {
            request: capture,
            by: me,
            outcome: ScreenOutcome::Done {
                shot: ScreenShot::Image(ScreenImage {
                    image: skywave_proto::BlobRef {
                        id: skywave_proto::BlobId::new(),
                        size: 1,
                        sha256: ContentHash::of(b""),
                    },
                    format: CaptureFormat::Png,
                    width: 1080,
                    height: 2400,
                    screen_width: 1080,
                    screen_height: 2400,
                    pixels: ContentHash::of(b""),
                }),
            },
            pruned: Vec::new(),
        },
    );
    (capture, outs)
}

#[test]
fn a_tap_aims_at_the_latest_capture() {
    let mut rig = Rig::new();
    let session = rig.session.0.to_string();
    let (capture, outs) = log_capture(&mut rig);
    let update = app_screens(&outs).pop().unwrap();
    let shown = update.capture.as_ref().unwrap();
    assert_eq!(shown.capture_id, capture.0.to_string());
    assert_eq!(update.device.as_deref(), Some("emulator-5554"));

    let tap = GuiIntent::AppScreenTap {
        session_id: session.clone(),
        capture_id: capture.0.to_string(),
        x: 540,
        y: 1200,
    };
    let outs = rig.intent(tap);
    assert!(notices(&outs).is_empty(), "{outs:?}");
    assert_eq!(
        screen_actions(&rig),
        [ScreenAction::Tap {
            device: "emulator-5554".into(),
            aim: capture,
            x: 540,
            y: 1200,
        }]
    );

    // An aim at an older capture is refused here, and says so.
    let outs = rig.intent(GuiIntent::AppScreenTap {
        session_id: session,
        capture_id: CommandId::new().0.to_string(),
        x: 540,
        y: 1200,
    });
    assert_eq!(
        notices(&outs),
        ["the screen changed; aim again on the new capture".to_owned()]
    );
    assert_eq!(screen_actions(&rig).len(), 1);
}

#[test]
fn typed_text_is_answered_by_its_number() {
    let mut rig = Rig::new();
    let session = rig.session.0.to_string();
    let (capture, _) = log_capture(&mut rig);

    let outs = rig.intent(GuiIntent::AppScreenText {
        session_id: session.clone(),
        capture_id: capture.0.to_string(),
        text: "hi".into(),
        seq: 7,
    });
    assert!(notices(&outs).is_empty(), "{outs:?}");
    assert!(
        matches!(screen_actions(&rig).last(), Some(ScreenAction::Text { .. })),
        "{:?}",
        rig.actions
    );
    // The core has not taken it yet, so nothing answers it.
    assert!(
        app_screens(&outs).iter().all(|u| u.text_result
            != Some(AppScreenTextResult {
                seq: 7,
                queued: true
            })),
        "{outs:?}"
    );

    // The core took it: `results` carries the answer, by its number.
    let results = rig.results();
    assert_eq!(
        app_screens(&results).last().unwrap().text_result,
        Some(AppScreenTextResult {
            seq: 7,
            queued: true
        }),
        "{results:?}"
    );

    // A stale aim is refused: it is said, and its answer is not queued.
    let outs = rig.intent(GuiIntent::AppScreenText {
        session_id: session.clone(),
        capture_id: CommandId::new().0.to_string(),
        text: "hi".into(),
        seq: 8,
    });
    assert_eq!(
        notices(&outs),
        ["the screen changed; aim again on the new capture".to_owned()]
    );
    assert_eq!(
        app_screens(&outs).last().unwrap().text_result,
        Some(AppScreenTextResult {
            seq: 8,
            queued: false
        })
    );

    // Blank text types nothing, and its answer is not queued either.
    let outs = rig.intent(GuiIntent::AppScreenText {
        session_id: session,
        capture_id: capture.0.to_string(),
        text: "  ".into(),
        seq: 9,
    });
    assert_eq!(
        app_screens(&outs).last().unwrap().text_result,
        Some(AppScreenTextResult {
            seq: 9,
            queued: false
        })
    );
}

#[test]
fn a_failed_screen_text_is_answered_not_queued() {
    let mut rig = Rig::new();
    let session = rig.session.0.to_string();
    let (capture, _) = log_capture(&mut rig);
    rig.intent(GuiIntent::AppScreenText {
        session_id: session,
        capture_id: capture.0.to_string(),
        text: "hi".into(),
        seq: 3,
    });
    // The text's dispatch is the last action, so the last one handed out:
    // `done` may still hold earlier dispatches, which are not this one.
    assert!(
        matches!(
            rig.actions.last(),
            Some(Action::Screen {
                action: ScreenAction::Text { .. },
                ..
            })
        ),
        "{:?}",
        rig.actions
    );
    let tag = rig.done.pop().unwrap().tag;
    let outs = rig.head.on_dispatched(
        Dispatched {
            tag,
            result: Err(CoreError::Superseded),
        },
        rig.clock,
    );
    assert_eq!(errors(&outs).len(), 1, "{outs:?}");
    assert_eq!(
        app_screens(&outs).last().unwrap().text_result,
        Some(AppScreenTextResult {
            seq: 3,
            queued: false
        })
    );
}

#[test]
fn an_older_text_answer_does_not_replace_the_newest() {
    let mut rig = Rig::new();
    let session = rig.session.0.to_string();
    let (capture, _) = log_capture(&mut rig);
    // Send 1 is dispatched; its result stays in `rig.done` for now.
    rig.intent(GuiIntent::AppScreenText {
        session_id: session.clone(),
        capture_id: capture.0.to_string(),
        text: "a".into(),
        seq: 1,
    });
    // Send 2 is refused for its stale aim: its answer is not queued.
    let outs = rig.intent(GuiIntent::AppScreenText {
        session_id: session,
        capture_id: CommandId::new().0.to_string(),
        text: "b".into(),
        seq: 2,
    });
    assert_eq!(
        app_screens(&outs).last().unwrap().text_result,
        Some(AppScreenTextResult {
            seq: 2,
            queued: false
        }),
        "{outs:?}"
    );
    // Send 1's result arrives now: it is not the newest send's answer.
    let results = rig.results();
    assert!(
        app_screens(&results)
            .iter()
            .all(|u| u.text_result.map(|r| r.seq) != Some(1)),
        "{results:?}"
    );
}

#[test]
fn a_new_text_send_clears_the_last_answer() {
    let mut rig = Rig::new();
    let session = rig.session.0.to_string();
    let (capture, _) = log_capture(&mut rig);
    let send = |seq| GuiIntent::AppScreenText {
        session_id: session.clone(),
        capture_id: capture.0.to_string(),
        text: "hi".into(),
        seq,
    };
    rig.intent(send(4));
    rig.results();
    // The new send waits for its own answer: the last one is gone.
    let outs = rig.intent(send(5));
    assert_eq!(
        app_screens(&outs).last().unwrap().text_result,
        None,
        "{outs:?}"
    );
    let results = rig.results();
    assert_eq!(
        app_screens(&results).last().unwrap().text_result,
        Some(AppScreenTextResult {
            seq: 5,
            queued: true
        }),
        "{results:?}"
    );
}

#[test]
fn a_malformed_text_aim_is_answered_not_queued() {
    let mut rig = Rig::new();
    let session = rig.session.0.to_string();
    log_capture(&mut rig);
    let outs = rig.intent(GuiIntent::AppScreenText {
        session_id: session,
        capture_id: "nope".into(),
        text: "hi".into(),
        seq: 6,
    });
    assert_eq!(errors(&outs).len(), 1, "{outs:?}");
    assert_eq!(
        app_screens(&outs).last().unwrap().text_result,
        Some(AppScreenTextResult {
            seq: 6,
            queued: false
        }),
        "{outs:?}"
    );
}

#[test]
fn a_refused_screen_request_is_dismissed() {
    let mut rig = Rig::new();
    let session = rig.session.0.to_string();
    let (capture, _) = log_capture(&mut rig);
    rig.intent(GuiIntent::AppScreenTap {
        session_id: session.clone(),
        capture_id: capture.0.to_string(),
        x: 540,
        y: 1200,
    });
    rig.results();
    let tap = rig
        .seam
        .pending_outbox()
        .unwrap()
        .into_iter()
        .find(|entry| {
            matches!(
                entry.command.kind,
                CommandKind::Screen {
                    action: ScreenAction::Tap { .. },
                    ..
                }
            )
        })
        .unwrap()
        .command
        .id;

    // The screen moved on before the tap reached the server: refused.
    rig.seam.command_sending(tap).unwrap();
    rig.seam
        .command_result(
            tap,
            &CommandResult::Rejected {
                reason: RejectReason::ScreenStale,
            },
        )
        .unwrap();
    let outs = rig.view();
    let row = app_screens(&outs)
        .pop()
        .unwrap()
        .requests
        .into_iter()
        .find(|r| r.key == tap.0.to_string())
        .unwrap();
    assert!(row.refused && row.discardable, "{row:?}");

    rig.intent(GuiIntent::AppScreenDismiss {
        session_id: session,
        request_id: tap.0.to_string(),
    });
    rig.results();
    let outs = rig.view();
    let rows = app_screens(&outs).pop().unwrap().requests;
    assert!(rows.iter().all(|r| r.key != tap.0.to_string()), "{rows:?}");
}

#[test]
fn an_input_before_any_capture_asks_for_one() {
    let mut rig = Rig::new();
    let session = rig.session.0.to_string();
    let me = rig.me;
    let listing = CommandId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, 1, 0).unwrap();
    rig.log_screen(
        Some(listing),
        at,
        EventKind::ScreenRequested {
            action: ScreenAction::Devices,
            by: me,
        },
    );
    rig.log_screen(
        None,
        at + chrono::Duration::seconds(1),
        EventKind::ScreenDone {
            request: listing,
            by: me,
            outcome: ScreenOutcome::Devices {
                devices: vec![ScreenDevice {
                    serial: "emulator-5554".into(),
                    state: "device".into(),
                    model: None,
                }],
            },
            pruned: Vec::new(),
        },
    );

    // The device is shown, with nothing captured yet.
    let outs = rig.intent(GuiIntent::AppScreenTap {
        session_id: session,
        capture_id: CommandId::new().0.to_string(),
        x: 1,
        y: 1,
    });
    assert_eq!(
        notices(&outs),
        ["capture the screen first".to_owned()],
        "{outs:?}"
    );
    assert!(screen_actions(&rig).is_empty(), "{:?}", rig.actions);
}

#[test]
fn the_app_screen_goes_out_only_when_it_changes() {
    let mut rig = Rig::new();
    let (_, outs) = log_capture(&mut rig);
    assert_eq!(app_screens(&outs).len(), 1, "{outs:?}");
    let outs = rig.intent(GuiIntent::FollowingChanged { following: false });
    assert!(app_screens(&outs).is_empty(), "{outs:?}");
}

mod blob_actions {
    use skywave_replica::BlobId;

    use super::*;
    use crate::signals::BlobTargetView;

    /// A finished run of `make` by this device whose 60-line output is
    /// downloaded; the blob's id.
    fn downloaded_run(rig: &mut Rig) -> BlobId {
        rig.switch_to_shell();
        let blob = skywave_proto::BlobId::new();
        let output = skywave_proto::BlobRef {
            id: blob,
            size: 400,
            sha256: skywave_proto::ContentHash::of(b""),
        };
        rig.finished_run("make", "line 59\nline 60", 60, Some(output));
        let mut text = String::from("\x1b[1mline 1\x1b[0m\nline\t2\n");
        for n in 3..=60 {
            text.push_str(&format!("line {n}\n"));
        }
        let path = rig._dir.path().join("make-output");
        std::fs::write(&path, text).unwrap();
        rig.seam
            .blob_status(blob, skywave_replica::BlobStatus::Available { path })
            .unwrap();
        rig.view();
        blob
    }

    #[test]
    fn a_runs_output_offers_a_crop_and_a_delete_with_its_question() {
        let mut rig = Rig::new();
        let blob = downloaded_run(&mut rig);
        assert_eq!(
            rig.runs()[0].target,
            Some(BlobTargetView {
                blob_id: blob.0.to_string(),
                can_crop: true,
                delete_question: Some(
                    "Delete this shell output from the server and from every device? \
                     This can't be undone."
                        .into()
                ),
                pending_note: None,
                discard_id: None,
                title: "make".into(),
            })
        );
        assert_eq!(rig.runs()[0].output_note, None);
    }
}

/// A hit of the search page opens its session; the session page shows the
/// hit, which Dart hands it with its `Open`.
#[test]
fn a_search_page_hit_opens_its_session() {
    for at in [None, Some("s:1".to_owned())] {
        let mut rig = Rig::new();
        rig.online_on_the_list();
        rig.actions.clear();
        rig.intent(GuiIntent::OpenHit {
            session_id: rig.session.0.to_string(),
            at,
            query: "work".into(),
        });
        rig.results();
        rig.view();
        assert_eq!(rig.actions, [Action::OpenSession(rig.session)]);
        assert!(matches!(sent_screen(&rig), ScreenView::Session { .. }));
    }
}

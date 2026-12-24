#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{TimeZone, Utc};
use skywave_proto::{CommandId, CommandKind, Event, EventBatch, EventKind};
use skywave_replica::{Core, DeviceId, PairedCredentials, RunWhen, Seam, Seq};

use std::time::Duration;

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

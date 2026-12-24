#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{TimeZone, Utc};
use skywave_proto::{CommandId, Event, EventBatch, EventKind};
use skywave_replica::{Core, DeviceId, PairedCredentials, Seam, Seq};

use std::time::Duration;

use super::*;
use crate::lifecycle::{Holder, Target};
use crate::signals::{ActionIntent, ScreenView};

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
                session_id: SessionId::new(),
                workdir: "/srv/app".into(),
                conversation: Some(conversation.into()),
                worktree: None,
            })
            .unwrap();
        self.view();
    }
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
    // As the session page's close and open tell the core, past `Head`.
    let cover = |rig: &mut Rig, session: Option<SessionId>| {
        rig.core.dispatch(Action::CoverSession(session)).unwrap();
        rig.view();
    };
    rig.intent(GuiIntent::FollowingChanged { following: true });
    // Within the throttle: only leaving marks it now.
    rig.log(vec![said("seen")]);
    rig.actions.clear();
    let session = rig.session;
    cover(&mut rig, Some(session));
    assert_eq!(rig.kinds(), ["mark read"], "{:?}", rig.actions);

    rig.actions.clear();
    rig.log(vec![said("under the page")]);
    assert_eq!(rig.head.next_wake(rig.clock), None);
    rig.wait(skywave_present::policy::READ_MARK_EVERY * 2);
    assert!(rig.actions.is_empty(), "{:?}", rig.actions);

    cover(&mut rig, None);
    assert_eq!(rig.kinds(), ["mark read"], "{:?}", rig.actions);
}

#[test]
fn a_session_left_past_head_is_marked_read_first() {
    let mut rig = Rig::new();
    rig.intent(GuiIntent::FollowingChanged { following: true });
    rig.log(vec![EventKind::AgentMessage {
        parent: None,
        text: "seen".into(),
        full: None,
    }]);
    rig.actions.clear();
    // As the session page's close tells the core.
    rig.core
        .dispatch(Action::LeaveSession(rig.session))
        .unwrap();
    rig.view();
    assert_eq!(rig.kinds(), ["mark read"], "{:?}", rig.actions);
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

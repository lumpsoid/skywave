#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{TimeZone, Utc};
use skywave_proto::{CommandId, Event, EventBatch, EventKind};
use skywave_replica::{Core, DeviceId, PairedCredentials, Seq, SessionId};

use super::*;
use crate::lifecycle::{Holder, Target};
use crate::signals::ActionIntent;

/// The head over a detached, paired core, with one session open.
/// Dispatches go to the core one by one, in order, as the dispatcher
/// thread takes them; their results come back when asked for.
struct Rig {
    _dir: tempfile::TempDir,
    core: Core,
    head: Head,
    /// Every action dispatched, in order.
    actions: Vec<Action>,
    /// Results not handed to the head yet.
    done: Vec<Dispatched>,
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
            head,
            actions: Vec::new(),
            done: Vec::new(),
        };
        rig.view();
        // As the session page's `Open` tells the core.
        rig.core.dispatch(Action::OpenSession(session)).unwrap();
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
        let outs = self.head.on_view(self.core.view());
        self.apply(outs)
    }

    fn intent(&mut self, intent: GuiIntent) -> Vec<Out> {
        let outs = self.head.on_intent(intent);
        self.apply(outs)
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
        action: ActionIntent::Discard {
            command_id: "not-a-uuid".into(),
        },
    });
    assert_eq!(errors(&outs), ["not a command id: \"not-a-uuid\""]);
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
    let outs = rig.head.on_intent(GuiIntent::AppBackgrounded);
    assert_eq!(core_calls(&outs), ["Suspend"]);
    let outs = rig.head.on_intent(GuiIntent::AppForegrounded);
    assert_eq!(core_calls(&outs), ["Resume", "RetryNow"]);
}

#[test]
fn a_phone_with_the_service_running_does_not_suspend_when_backgrounded() {
    let mut rig = Rig::mobile();
    let outs = rig
        .head
        .on_intent(GuiIntent::BackgroundService { running: true });
    assert_eq!(core_calls(&outs), Vec::<String>::new());
    let outs = rig.head.on_intent(GuiIntent::AppBackgrounded);
    assert_eq!(core_calls(&outs), Vec::<String>::new());
}

#[test]
fn the_service_stopping_while_backgrounded_suspends_and_starting_resumes() {
    let mut rig = Rig::mobile();
    rig.head
        .on_intent(GuiIntent::BackgroundService { running: true });
    rig.head.on_intent(GuiIntent::AppBackgrounded);
    let outs = rig
        .head
        .on_intent(GuiIntent::BackgroundService { running: false });
    assert_eq!(core_calls(&outs), ["Suspend"]);
    let outs = rig
        .head
        .on_intent(GuiIntent::BackgroundService { running: true });
    assert_eq!(core_calls(&outs), ["Resume", "RetryNow"]);
}

/// The service kept the link up off screen, maybe in a long backoff wait;
/// the user looking is when that wait costs, so it is cut short.
#[test]
fn a_phone_foregrounded_while_the_service_holds_retries_without_resuming() {
    let mut rig = Rig::mobile();
    rig.head
        .on_intent(GuiIntent::BackgroundService { running: true });
    rig.head.on_intent(GuiIntent::AppBackgrounded);
    let outs = rig.head.on_intent(GuiIntent::AppForegrounded);
    assert_eq!(core_calls(&outs), ["RetryNow"]);
}

/// After the Activity is recreated, `onResume` reports the app on screen
/// again after `onShow` already did.
#[test]
fn a_phone_foregrounded_twice_resumes_once() {
    let mut rig = Rig::mobile();
    rig.head.on_intent(GuiIntent::AppBackgrounded);
    let outs = rig.head.on_intent(GuiIntent::AppForegrounded);
    assert_eq!(core_calls(&outs), ["Resume", "RetryNow"]);
    let outs = rig.head.on_intent(GuiIntent::AppForegrounded);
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
        outs.extend(rig.head.on_intent(intent));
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
    assert!(rig.view().is_empty(), "nothing changed");
    let outs = rig.intent(GuiIntent::AppReady);
    assert!(outs.iter().any(|o| matches!(o, Out::Screen(_))));
}

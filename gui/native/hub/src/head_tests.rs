#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{TimeZone, Utc};
use skywave_proto::{CommandId, Event, EventBatch, EventKind};
use skywave_replica::{Core, DeviceId, PairedCredentials, Seq, SessionId};

use super::*;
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
        let head = Head::default();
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

#[test]
fn a_malformed_id_is_refused_not_acted_on() {
    let mut rig = Rig::new();
    rig.intent(GuiIntent::Act {
        action: ActionIntent::Discard {
            command_id: "not-a-uuid".into(),
        },
    });
    rig.intent(GuiIntent::Act {
        action: ActionIntent::DeleteBlob {
            blob_id: "nope".into(),
        },
    });
    assert!(rig.actions.is_empty());
}

#[test]
fn app_ready_resends_everything() {
    let mut rig = Rig::new();
    assert!(rig.view().is_empty(), "nothing changed");
    let outs = rig.intent(GuiIntent::AppReady);
    assert!(outs.iter().any(|o| matches!(o, Out::Screen(_))));
}

//! The alerts' mapping: the replica's attention and the notification switches
//! in, each [`Notification`] out as an [`AlertShown`].

use skywave_pages::alerts::{AlertKind, Alerts, Notification};

use super::{Out, Shared};
use crate::signals::{AlertShown, NotifyKind};

/// What the replica, as it is now, asks of the system notifications. Runs
/// whatever page is open, or none.
pub(crate) fn synced(shared: &Shared, alerts: &mut Alerts) -> Vec<Out> {
    alerts
        .synced(&shared.core.attention(), shared.preferences.notifications())
        .into_iter()
        .map(|notification| Out::Alert(shown(notification)))
        .collect()
}

fn shown(notification: Notification) -> AlertShown {
    match notification {
        Notification::Post {
            id,
            kind,
            title,
            body,
            session,
        } => AlertShown::Post {
            id: id.0,
            title,
            body,
            session_id: Some(session.0.to_string()),
            kind: match kind {
                AlertKind::Approval => NotifyKind::Approval,
                AlertKind::Shell => NotifyKind::Shell,
                AlertKind::Idle => NotifyKind::Idle,
            },
        },
        Notification::Dismiss { id } => AlertShown::Dismiss { id: id.0 },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{ApprovalId, ContextId, Event, EventBatch, EventKind, SessionState};
    use skywave_replica::{LinkReport, PairedLink, Seq, SessionId};

    use super::*;
    use crate::worker::Request;
    use crate::worker::tests::{Synced, hello};

    /// The link brings `kind`, logged in `session`, as the event after `seq`.
    fn bring(synced: &mut Synced, seq: u64, session: SessionId, kind: EventKind) {
        let event = Event {
            session_id: session,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session),
            kind,
        };
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(seq + 1),
            events: vec![event],
        }));
    }

    #[test]
    fn an_approval_the_link_brings_posts_with_every_page_closed() {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let session = SessionId::new();
        let created = EventKind::SessionCreated {
            workdir: "/srv/work".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        bring(&mut synced, 0, session, created);
        let working = EventKind::SessionStateChanged(SessionState::AgentWorking);
        bring(&mut synced, 1, session, working);
        assert_eq!(synced.worker.answer(Request::ReplicaChanged), []);

        let asked = EventKind::ApprovalRequested {
            id: ApprovalId::new(),
            call: None,
            tool: "Bash".into(),
            summary: "ls".into(),
            input: None,
            suggestions: Vec::new(),
            shell: None,
        };
        bring(&mut synced, 2, session, asked);

        let outs = synced.worker.answer(Request::ReplicaChanged);
        let [
            Out::Alert(AlertShown::Post {
                session_id,
                kind,
                body,
                ..
            }),
        ] = outs.as_slice()
        else {
            panic!("one notification: {outs:?}");
        };
        assert_eq!(session_id, &Some(session.0.to_string()));
        assert_eq!(*kind, NotifyKind::Approval);
        assert!(body.starts_with("approval needed · "), "{body}");
        // Once.
        assert_eq!(synced.worker.answer(Request::ReplicaChanged), []);
    }
}

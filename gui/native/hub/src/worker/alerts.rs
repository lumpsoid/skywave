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

/// `notification` as Dart posts or takes it down.
pub(crate) fn shown(notification: Notification) -> AlertShown {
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
        Notification::Stopped { id, title, body } => AlertShown::Post {
            id: id.0,
            title,
            body,
            session_id: None,
            kind: NotifyKind::Stopped,
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{ApprovalId, ContextId, Event, EventBatch, EventKind, SessionState};
    use skywave_replica::{LinkReport, PairedLink, Seq, SessionId};

    use super::*;
    use crate::signals::{ApprovalsIntent, DecisionView};
    use crate::worker::Request;
    use crate::worker::tests::{Synced, hello};

    /// The link brings `kind`, logged in `session`, as the event after `seq`,
    /// with no page open: what the system notifications must do.
    fn bring(
        synced: &mut Synced,
        seq: u64,
        session: SessionId,
        kind: EventKind,
    ) -> Vec<AlertShown> {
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
        }))
    }

    /// An online worker with one working session, every page closed.
    fn working() -> (Synced, SessionId) {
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
        assert_eq!(bring(&mut synced, 0, session, created), []);
        let working = EventKind::SessionStateChanged(SessionState::AgentWorking);
        assert_eq!(bring(&mut synced, 1, session, working), []);
        (synced, session)
    }

    fn asks(id: ApprovalId) -> EventKind {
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

    #[test]
    fn an_approval_the_link_brings_posts_with_every_page_closed() {
        let (mut synced, session) = working();
        let alerts = bring(&mut synced, 2, session, asks(ApprovalId::new()));
        let [
            AlertShown::Post {
                session_id,
                kind,
                body,
                ..
            },
        ] = alerts.as_slice()
        else {
            panic!("one notification: {alerts:?}");
        };
        assert_eq!(session_id, &Some(session.0.to_string()));
        assert_eq!(*kind, NotifyKind::Approval);
        assert!(body.starts_with("approval needed · "), "{body}");
        // Once: the next change to the replica does not post it again.
        let said = EventKind::AgentMessage {
            parent: None,
            text: "looking".into(),
            full: None,
        };
        assert_eq!(bring(&mut synced, 3, session, said), []);
    }

    /// Answered on a page, the approval waits no more: the worker's own write
    /// takes its notification down in the same answer, sync's not needed.
    #[test]
    fn an_answer_the_worker_writes_takes_the_notification_down() {
        let (mut synced, session) = working();
        let id = ApprovalId::new();
        let alerts = bring(&mut synced, 2, session, asks(id));
        let [AlertShown::Post { id: posted, .. }] = alerts[..] else {
            panic!("one notification: {alerts:?}");
        };
        let open = ApprovalsIntent::Open { epoch: 0, visit: 1 };
        synced.worker.answer(Request::Approvals(open));
        let resolve = ApprovalsIntent::Resolve {
            approval_id: id.0.to_string(),
            decision: DecisionView::Approve,
            rule: None,
        };
        let outs = synced.worker.answer(Request::Approvals(resolve));
        assert_eq!(
            outs.last(),
            Some(&Out::Alert(AlertShown::Dismiss { id: posted })),
            "{outs:?}"
        );
    }
}

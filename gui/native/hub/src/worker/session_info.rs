//! A session's info page's mapping: intents to calls of its controller, and
//! its screen to [`SessionInfoShown`].

use skywave_pages::pages::session_info::{
    NO_CONVERSATION, NO_SUBAGENTS, SessionInfoModules, SessionInfoPage, SessionInfoPageError,
    SessionInfoScreen,
};
use skywave_present::session_info::Field;

use super::forward::PageIntent;
use super::usage_limits::limits_view;
use super::{Clock, Out, Shared};
use crate::intents;
use crate::signals::{
    ConversationIdView, InfoFieldView, InfoSectionView, SessionInfoIntent, SessionInfoShown,
    SubagentRowView,
};

impl PageIntent for SessionInfoIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            SessionInfoIntent::Open { epoch, .. } => Some(*epoch),
            SessionInfoIntent::Close { .. } | SessionInfoIntent::RefreshLimits => None,
        }
    }
}

/// Answers one session info intent with the page's screen, or why there is
/// none. Nothing while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut SessionInfoPage,
    intent: SessionInfoIntent,
    clock: Clock,
) -> Vec<Out> {
    let screen = match intent {
        SessionInfoIntent::Open {
            epoch: _,
            visit,
            session_id,
        } => intents::id("session", &session_id).and_then(|session| {
            clock.run(|now| page.open(visit, session, modules(shared), now).map(Some))
        }),
        SessionInfoIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        SessionInfoIntent::RefreshLimits => {
            clock.run(|now| page.refresh_limits(modules(shared), now).transpose())
        }
    };
    answer(screen).into_iter().collect()
}

/// The page if the replica's change, or the time passed, changed it. `None`
/// while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut SessionInfoPage, clock: Clock) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    answer(clock.run(|now| -> Result<_, SessionInfoPageError> {
        page.synced(&shared.core, now).transpose()
    }))
}

fn modules(shared: &mut Shared) -> SessionInfoModules<'_> {
    SessionInfoModules {
        core: &mut shared.core,
    }
}

fn answer(screen: Result<Option<SessionInfoScreen>, String>) -> Option<Out> {
    let shown = match screen {
        Ok(screen) => shown(screen?),
        Err(message) => SessionInfoShown::Failed { message },
    };
    Some(Out::SessionInfo(shown))
}

fn shown(screen: SessionInfoScreen) -> SessionInfoShown {
    SessionInfoShown::Info {
        session_id: screen.session.0.to_string(),
        conversations: screen
            .conversations
            .into_iter()
            .map(|row| ConversationIdView {
                label: row.label,
                conversation: row.conversation,
            })
            .collect(),
        no_conversation_label: NO_CONVERSATION.to_owned(),
        sections: screen
            .sections
            .into_iter()
            .map(|section| InfoSectionView {
                title: section.title.to_owned(),
                fields: section.fields.into_iter().map(info_field).collect(),
            })
            .collect(),
        limits: limits_view(screen.limits),
        subagents_empty_label: screen.subagents.is_empty().then(|| NO_SUBAGENTS.to_owned()),
        subagents: screen
            .subagents
            .into_iter()
            .map(|row| SubagentRowView {
                title: row.title,
                detail: row.detail,
                trail: row.trail,
                status_label: row.status,
                live: row.live,
            })
            .collect(),
    }
}

pub(super) fn info_field(field: Field) -> InfoFieldView {
    InfoFieldView {
        label: field.label,
        value: field.value,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::cell::Cell;

    use skywave_proto::{
        Event, EventBatch, EventKind, LimitWindow, ModelChoice, UsageLimit, UsageLimitsResult,
    };
    use skywave_replica::{
        ContextId, LinkReport, PageAnswer, PairedLink, Request as CoreRequest, Seq, SessionId,
        SyncReport, TransportError,
    };

    use super::super::tests::{Replica, Synced, hello, linked, next_request};
    use super::super::{ClockError, Request, WallClock, Worker};
    use super::*;
    use crate::signals::UsageLimitsIntent;

    fn open(session: SessionId) -> SessionInfoIntent {
        SessionInfoIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
        }
    }

    fn answer(worker: &mut Worker, intent: SessionInfoIntent) -> Vec<Out> {
        worker.answer(Request::SessionInfo(intent))
    }

    /// The batch that logs `kind` as event `seq` of `session`.
    fn logged(session: SessionId, seq: u64, kind: EventKind) -> LinkReport {
        LinkReport::Batch(EventBatch {
            from: Seq(seq),
            events: vec![Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(session),
                kind,
            }],
        })
    }

    /// An online worker with one session, and no page open.
    fn synced() -> (Synced, SessionId) {
        online(Synced::new())
    }

    /// `synced`, its worker online with one session.
    fn online(mut synced: Synced) -> (Synced, SessionId) {
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let session = SessionId::new();
        let created = EventKind::SessionCreated {
            workdir: "/srv/work".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        synced.report(logged(session, 1, created));
        (synced, session)
    }

    /// The ids of the reads of the limits asked for since the last call.
    fn reads(synced: &Synced) -> Vec<u64> {
        synced
            .requests
            .try_iter()
            .filter_map(|request| match request {
                CoreRequest::UsageLimits { req } => Some(req),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn it_shows_its_session_and_follows_what_sync_brings() {
        let (mut synced, session) = synced();
        let outs = answer(&mut synced.worker, open(session));
        let [
            Out::SessionInfo(SessionInfoShown::Info {
                session_id,
                conversations,
                no_conversation_label,
                sections,
                limits,
                subagents,
                subagents_empty_label,
            }),
        ] = &outs[..]
        else {
            panic!("expected the page, got {outs:?}");
        };
        assert_eq!(*session_id, session.0.to_string());
        assert_eq!(
            *conversations,
            [ConversationIdView {
                label: "start".into(),
                conversation: None,
            }]
        );
        assert_eq!(no_conversation_label, NO_CONVERSATION);
        let titles: Vec<_> = sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Session", "Usage", "Agent"]);
        assert_eq!(sections[0].fields[1].value, "/srv/work");
        assert_eq!(limits.status_label.as_deref(), Some("Asking the agent…"));
        assert_eq!(*subagents, []);
        assert_eq!(subagents_empty_label.as_deref(), Some(NO_SUBAGENTS));

        let conversation = EventKind::AgentConversation {
            conversation: "4db1-a".into(),
        };
        let outs = synced
            .worker
            .answer(linked(logged(session, 2, conversation)));
        let [Out::SessionInfo(SessionInfoShown::Info { conversations, .. })] = &outs[..] else {
            panic!("expected the page alone, got {outs:?}");
        };
        assert_eq!(conversations[0].conversation.as_deref(), Some("4db1-a"));
        assert_eq!(synced.worker.answer(next_request()), []);
    }

    #[test]
    fn a_read_of_the_limits_shows_on_both_pages_that_list_them() {
        let (mut synced, session) = synced();
        let limits = UsageLimitsIntent::Open { epoch: 0, visit: 1 };
        synced.worker.answer(Request::UsageLimits(limits));
        answer(&mut synced.worker, open(session));
        let asked = reads(&synced);
        let [req] = asked[..] else {
            panic!("expected one read for both, got {asked:?}");
        };

        let outs = answer(&mut synced.worker, SessionInfoIntent::RefreshLimits);
        assert!(
            matches!(&outs[..], [Out::SessionInfo(_)]),
            "asked for already: {outs:?}"
        );
        assert!(reads(&synced).is_empty());

        let report = SyncReport::Answer {
            req,
            answer: PageAnswer::UsageLimits(Err(TransportError::Timeout)),
        };
        for request in [
            Request::Sync(report),
            Request::SessionInfo(SessionInfoIntent::RefreshLimits),
        ] {
            let mut outs = synced.worker.answer(request);
            outs.retain(|out| !matches!(out, Out::Link(_)));
            assert!(
                matches!(&outs[..], [Out::SessionInfo(_), Out::UsageLimits(_)]),
                "{outs:?}"
            );
        }
        assert_eq!(reads(&synced).len(), 1);
    }

    thread_local! {
        static NOW: Cell<i64> = const { Cell::new(0) };
    }

    /// Another session's event leaves the page alone (D73): the limits' new
    /// age, which any look would show, waits for the minute to pass. The
    /// page's own session's event, one every session shows and the limits'
    /// answer move it.
    #[test]
    fn another_sessions_event_leaves_the_page_alone() {
        let read_at = chrono::Utc::now();
        NOW.set(read_at.timestamp());
        let mut synced = Synced::new();
        synced.worker = synced.replica.worker(WallClock(|| Ok(NOW.get())));
        let (mut synced, session) = online(synced);
        let created = EventKind::SessionCreated {
            workdir: "/srv/other".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        let other = SessionId::new();
        synced.report(logged(other, 2, created));
        answer(&mut synced.worker, open(session));
        let asked = reads(&synced);
        let [req] = asked[..] else {
            panic!("expected one read, got {asked:?}");
        };
        let message = || EventKind::AgentMessage {
            parent: None,
            text: "I read the module.".into(),
            full: None,
        };
        let core = synced.replica.core.clone();
        let mut an_hour_later = |request| {
            NOW.set(NOW.get() + 3_600);
            let outs = synced.worker.answer(request);
            outs.iter().any(|out| matches!(out, Out::SessionInfo(_)))
        };

        let report = SyncReport::Answer {
            req,
            answer: PageAnswer::UsageLimits(Ok(UsageLimitsResult::Read {
                at: read_at,
                limits: vec![UsageLimit {
                    window: LimitWindow::Weekly,
                    scope: None,
                    percent: Some(22),
                    severity: None,
                    resets_at: None,
                }],
            })),
        };
        assert!(an_hour_later(Request::Sync(report)), "the limits' answer");
        let changes = core.changes();
        let batch = logged(other, 3, message());
        assert!(!an_hour_later(linked(batch)), "another session's event");
        assert!(core.changes() > changes, "the replica took it");
        assert!(an_hour_later(Request::Tick), "a minute");
        let batch = logged(session, 4, message());
        assert!(an_hour_later(linked(batch)), "its own event");
        let models = vec![ModelChoice {
            id: "large".into(),
            label: "Large".into(),
            detail: None,
            resolved: None,
            efforts: Vec::new(),
        }];
        let batch = logged(other, 5, EventKind::ModelsOffered { models });
        assert!(an_hour_later(linked(batch)), "one every session shows");
        assert!(an_hour_later(Request::OnScreen(true)), "back on screen");
    }

    #[test]
    fn a_closed_page_answers_nothing() {
        let (mut synced, session) = synced();
        answer(&mut synced.worker, open(session));
        reads(&synced);
        let close = SessionInfoIntent::Close { visit: 1 };
        assert_eq!(answer(&mut synced.worker, close), []);
        assert_eq!(synced.worker.answer(Request::Tick), []);
        let refresh = SessionInfoIntent::RefreshLimits;
        assert_eq!(answer(&mut synced.worker, refresh), []);
        assert!(reads(&synced).is_empty());
    }

    #[test]
    fn why_it_shows_nothing_goes_out_as_failed() {
        let failed = |message: String| [Out::SessionInfo(SessionInfoShown::Failed { message })];
        let (mut synced, _) = synced();
        assert_eq!(
            answer(&mut synced.worker, open(SessionId::new())),
            failed(SessionInfoPageError::Gone.to_string())
        );

        let bad = SessionInfoIntent::Open {
            epoch: 0,
            visit: 2,
            session_id: "s1".into(),
        };
        assert_eq!(
            answer(&mut synced.worker, bad),
            failed("not a session id: \"s1\"".into())
        );

        let mut worker = Replica::new().worker(WallClock(|| Err(ClockError)));
        assert_eq!(
            answer(&mut worker, open(SessionId::new())),
            failed(ClockError.to_string())
        );
    }
}

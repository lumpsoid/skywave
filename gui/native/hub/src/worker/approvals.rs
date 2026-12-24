//! The approvals page's mapping: intents to calls of its controller, and its
//! screen to [`ApprovalsShown`].

use skywave_pages::pages::approvals::{
    ApprovalsModules, ApprovalsPage, ApprovalsScreen, Ask, Item,
};

use super::forward::PageIntent;
use super::{Out, Shared};
use crate::intents;
use crate::signals::{ApprovalAsk, ApprovalsIntent, ApprovalsShown, WaitingApprovalView};

impl PageIntent for ApprovalsIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            ApprovalsIntent::Open { epoch, .. } => Some(*epoch),
            ApprovalsIntent::Close { .. }
            | ApprovalsIntent::Resolve { .. }
            | ApprovalsIntent::TrustAndApprove { .. }
            | ApprovalsIntent::LinkNotOpened { .. } => None,
        }
    }
}

/// Answers one approvals intent with the page's screen, or its failure.
/// Nothing while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut ApprovalsPage,
    intent: ApprovalsIntent,
) -> Vec<Out> {
    let shown = match screen(shared, page, intent) {
        Ok(screen) => screen.map(shown),
        Err(message) => Some(ApprovalsShown::Failed { message }),
    };
    shown.map(Out::Approvals).into_iter().collect()
}

fn screen(
    shared: &mut Shared,
    page: &mut ApprovalsPage,
    intent: ApprovalsIntent,
) -> Result<Option<ApprovalsScreen>, String> {
    let modules = ApprovalsModules {
        core: &mut shared.core,
    };
    let answer = match intent {
        ApprovalsIntent::Open { epoch: _, visit } => {
            return Ok(Some(page.open(visit, modules.core)));
        }
        ApprovalsIntent::Close { visit } => {
            page.close(visit);
            return Ok(None);
        }
        ApprovalsIntent::Resolve {
            approval_id,
            decision,
            rule,
        } => page.resolve(
            intents::id("approval", &approval_id)?,
            intents::decision(decision),
            intents::rule(rule)?,
            modules,
        ),
        ApprovalsIntent::TrustAndApprove { approval_id, rules } => {
            page.trust_and_approve(intents::id("approval", &approval_id)?, rules, modules)
        }
        ApprovalsIntent::LinkNotOpened { reason } => page.link_not_opened(reason),
    };
    answer.map_err(|error| error.to_string())
}

/// The list if the replica's change changed it, for a follow; `None` while
/// closed.
pub(crate) fn refresh(shared: &Shared, page: &mut ApprovalsPage) -> Option<Out> {
    page.synced(&shared.core).map(shown).map(Out::Approvals)
}

fn shown(screen: ApprovalsScreen) -> ApprovalsShown {
    ApprovalsShown::List {
        items: screen.items.into_iter().map(item_view).collect(),
        empty_label: screen.empty_label.map(str::to_owned),
    }
}

fn item_view(item: Item) -> WaitingApprovalView {
    WaitingApprovalView {
        session_id: item.session.0.to_string(),
        session_title: item.session_title,
        approval_id: item.approval.0.to_string(),
        ask: match item.ask {
            Ask::Here(prompt) => ApprovalAsk::Here {
                prompt: Box::new((*prompt).into()),
            },
            Ask::InSession { note } => ApprovalAsk::InSession {
                note: note.to_owned(),
            },
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{CommandKind, Event, EventBatch, EventKind, RuleScope, RuleSuggestion};
    use skywave_replica::{
        ApprovalId, ContextId, Decision, LinkReport, PairedLink, Seq, SessionId,
    };

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked, next_request, without_alerts};
    use super::*;
    use crate::signals::{DecisionView, SettingsIntent};

    const OPEN: ApprovalsIntent = ApprovalsIntent::Open { epoch: 0, visit: 1 };

    fn answer(synced: &mut Synced, intent: ApprovalsIntent) -> Vec<Out> {
        synced.worker.answer(Request::Approvals(intent))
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

    /// An online worker with one session that waits on `git status`, and no
    /// page open.
    fn waiting() -> (Synced, SessionId, ApprovalId) {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let (session, id) = (SessionId::new(), ApprovalId::new());
        let created = EventKind::SessionCreated {
            workdir: "/srv/work".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        let asked = EventKind::ApprovalRequested {
            id,
            call: None,
            tool: "Bash".into(),
            summary: "$ git status".into(),
            input: None,
            suggestions: vec![RuleSuggestion {
                label: "Bash(git:*)".into(),
                scope: RuleScope::Project,
            }],
            shell: Some("git status".into()),
        };
        synced.report(logged(session, 1, created));
        synced.report(logged(session, 2, asked));
        (synced, session, id)
    }

    fn resolve(id: ApprovalId, decision: DecisionView, rule: Option<u32>) -> ApprovalsIntent {
        ApprovalsIntent::Resolve {
            approval_id: id.0.to_string(),
            decision,
            rule,
        }
    }

    fn queued(synced: &Synced) -> Vec<CommandKind> {
        let pending = synced.replica.core.seam().pending_outbox().unwrap();
        pending.into_iter().map(|e| e.command.kind).collect()
    }

    fn empty() -> Out {
        Out::Approvals(ApprovalsShown::List {
            items: Vec::new(),
            empty_label: Some("Nothing waits for you".into()),
        })
    }

    #[test]
    fn it_shows_what_waits_and_follows_what_sync_brings() {
        let (mut synced, session, id) = waiting();
        let outs = answer(&mut synced, OPEN);
        let [Out::Approvals(ApprovalsShown::List { items, .. })] = &outs[..] else {
            panic!("expected the list, got {outs:?}");
        };
        let [item] = &items[..] else {
            panic!("expected one approval, got {items:?}");
        };
        assert_eq!(item.session_id, session.0.to_string());
        assert_eq!(item.approval_id, id.0.to_string());
        let ApprovalAsk::Here { prompt } = &item.ask else {
            panic!("expected a prompt, got {item:?}");
        };
        assert_eq!(prompt.title, "$ git status");
        assert_eq!(prompt.commands, [["git", "status"]]);
        assert_eq!(prompt.rules.len(), 1);

        let cancelled = EventKind::ApprovalCancelled {
            id,
            reason: "daemon restarted".into(),
        };
        let outs = synced.worker.answer(linked(logged(session, 3, cancelled)));
        // The page, then its notification taken down (the agent, waiting no
        // more, may go idle and post one of its own).
        assert_eq!(outs.first(), Some(&empty()), "{outs:?}");
        assert!(
            outs.iter()
                .any(|out| matches!(out, Out::Alert(crate::signals::AlertShown::Dismiss { .. }))),
            "{outs:?}"
        );
        assert_eq!(synced.worker.answer(next_request()), [], "nothing new");
    }

    #[test]
    fn an_answer_is_queued_once_with_its_rule() {
        let (mut synced, _, id) = waiting();
        answer(&mut synced, OPEN);
        for (decision, rule) in [(DecisionView::Approve, Some(0)), (DecisionView::Deny, None)] {
            let outs = without_alerts(answer(&mut synced, resolve(id, decision, rule)));
            assert_eq!(outs, [empty()], "{decision:?}");
        }
        let queued = queued(&synced);
        assert!(
            matches!(
                &queued[..],
                [CommandKind::ResolveApproval {
                    decision: Decision::Approve,
                    rule: Some(0),
                    ..
                }]
            ),
            "{queued:?}"
        );
    }

    #[test]
    fn the_settings_page_under_it_follows_a_trust() {
        let (mut synced, _, id) = waiting();
        let settings = SettingsIntent::Open { epoch: 0, visit: 1 };
        synced.worker.answer(Request::Settings(settings));
        answer(&mut synced, OPEN);
        let trust = ApprovalsIntent::TrustAndApprove {
            approval_id: id.0.to_string(),
            rules: vec![vec!["git".into()]],
        };
        let outs = without_alerts(answer(&mut synced, trust));
        assert_eq!(outs[0], empty());
        assert!(matches!(&outs[1..], [Out::Settings(_)]), "{outs:?}");
        assert_eq!(queued(&synced).len(), 2, "the rule, then the approval");
    }

    #[test]
    fn a_malformed_answer_fails_and_a_closed_page_answers_nothing() {
        let (mut synced, _, id) = waiting();
        answer(&mut synced, OPEN);
        let unnamed = ApprovalsIntent::TrustAndApprove {
            approval_id: "a1".into(),
            rules: Vec::new(),
        };
        let unruly = resolve(id, DecisionView::Approve, Some(256));
        for (intent, message) in [
            (unnamed, "not a approval id: \"a1\""),
            (unruly, "no rule 256"),
        ] {
            let message = message.into();
            let failed = Out::Approvals(ApprovalsShown::Failed { message });
            assert_eq!(answer(&mut synced, intent), [failed]);
        }
        let close = ApprovalsIntent::Close { visit: 1 };
        assert_eq!(answer(&mut synced, close), []);
        let approve = resolve(id, DecisionView::Approve, None);
        assert_eq!(answer(&mut synced, approve), []);
        assert_eq!(queued(&synced), []);
    }

    #[test]
    fn a_link_that_did_not_open_goes_out_as_failed() {
        let (mut synced, _, _) = waiting();
        answer(&mut synced, OPEN);
        let reason = Some("denied".to_owned());
        let outs = answer(&mut synced, ApprovalsIntent::LinkNotOpened { reason });
        let message = "The link did not open on this device: denied. Copy it instead.".into();
        assert_eq!(outs, [Out::Approvals(ApprovalsShown::Failed { message })]);
    }
}

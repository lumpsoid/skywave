//! The usage page's mapping: intents to calls of its controller, and its
//! screen to [`UsageShown`].

use std::convert::Infallible;

use skywave_pages::pages::usage::{Grouping, Span, UsageModules, UsagePage, UsageRow, UsageScreen};

use super::forward::PageIntent;
use super::{Clock, Out, Shared};
use crate::signals::{UsageGroupingView, UsageIntent, UsageRowView, UsageShown, UsageSpanView};

impl PageIntent for UsageIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            UsageIntent::Open { epoch, .. } => Some(*epoch),
            UsageIntent::Close { .. }
            | UsageIntent::PickSpan { .. }
            | UsageIntent::PickGrouping { .. } => None,
        }
    }
}

/// Answers one usage intent with the page's screen; it fails only on a clock
/// that can't be read. Nothing while the page is closed.
pub(crate) fn handle(
    shared: &Shared,
    page: &mut UsagePage,
    intent: UsageIntent,
    clock: Clock,
) -> Vec<Out> {
    let modules = modules(shared);
    let screen = match intent {
        UsageIntent::Open { epoch: _, visit } => {
            clock.run(|now| Ok::<_, Infallible>(Some(page.open(visit, modules, now))))
        }
        UsageIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        UsageIntent::PickSpan { span } => {
            clock.run(|now| Ok::<_, Infallible>(page.pick_span(span.into(), modules, now)))
        }
        UsageIntent::PickGrouping { grouping } => {
            clock.run(|now| Ok::<_, Infallible>(page.pick_grouping(grouping.into(), modules, now)))
        }
    };
    answer(screen).into_iter().collect()
}

/// The totals if the replica's change, or the day passed, changed them. `None`
/// while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut UsagePage, clock: Clock) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    answer(clock.run(|now| Ok::<_, Infallible>(page.synced(modules(shared), now))))
}

fn modules(shared: &Shared) -> UsageModules<'_> {
    UsageModules { core: &shared.core }
}

fn answer(screen: Result<Option<UsageScreen>, String>) -> Option<Out> {
    let shown = match screen {
        Ok(screen) => shown(screen?),
        Err(message) => UsageShown::Failed { message },
    };
    Some(Out::Usage(shown))
}

fn shown(screen: UsageScreen) -> UsageShown {
    UsageShown::Usage {
        span: screen.span.into(),
        grouping: screen.grouping.into(),
        total: row_view(screen.total),
        rows: screen.rows.into_iter().map(row_view).collect(),
        empty_label: screen.empty.map(str::to_owned),
        note: screen.note,
    }
}

fn row_view(row: UsageRow) -> UsageRowView {
    UsageRowView {
        label: row.label,
        archived: row.archived,
        cost_label: row.cost,
        tokens_label: row.tokens,
        turns_label: row.turns,
    }
}

impl From<UsageSpanView> for Span {
    fn from(span: UsageSpanView) -> Span {
        match span {
            UsageSpanView::Today => Span::Today,
            UsageSpanView::Week => Span::Week,
            UsageSpanView::Month => Span::Month,
            UsageSpanView::All => Span::All,
        }
    }
}

impl From<Span> for UsageSpanView {
    fn from(span: Span) -> UsageSpanView {
        match span {
            Span::Today => UsageSpanView::Today,
            Span::Week => UsageSpanView::Week,
            Span::Month => UsageSpanView::Month,
            Span::All => UsageSpanView::All,
        }
    }
}

impl From<UsageGroupingView> for Grouping {
    fn from(grouping: UsageGroupingView) -> Grouping {
        match grouping {
            UsageGroupingView::Day => Grouping::Day,
            UsageGroupingView::Session => Grouping::Session,
            UsageGroupingView::Workdir => Grouping::Workdir,
            UsageGroupingView::Model => Grouping::Model,
        }
    }
}

impl From<Grouping> for UsageGroupingView {
    fn from(grouping: Grouping) -> UsageGroupingView {
        match grouping {
            Grouping::Day => UsageGroupingView::Day,
            Grouping::Session => UsageGroupingView::Session,
            Grouping::Workdir => UsageGroupingView::Workdir,
            Grouping::Model => UsageGroupingView::Model,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{Event, EventBatch, EventKind, TurnUsage};
    use skywave_replica::{ContextId, LinkReport, Seq, SessionId};

    use super::super::tests::{Replica, Synced, hello, linked, next_request};
    use super::super::{ClockError, Request, WallClock, Worker};
    use super::*;

    const OPEN: UsageIntent = UsageIntent::Open { epoch: 0, visit: 1 };

    fn answer(worker: &mut Worker, intent: UsageIntent) -> Vec<Out> {
        worker.answer(Request::Usage(intent))
    }

    /// The span, the grouping and the total's turns of the one answer.
    fn figures(outs: &[Out]) -> (UsageSpanView, UsageGroupingView, &str) {
        match outs {
            [
                Out::Usage(UsageShown::Usage {
                    span,
                    grouping,
                    total,
                    ..
                }),
            ] => (*span, *grouping, &total.turns_label),
            other => panic!("expected the usage, got {other:?}"),
        }
    }

    #[test]
    fn each_intent_reaches_its_operation() {
        let mut worker = Synced::new().worker;
        let outs = answer(&mut worker, OPEN);
        assert_eq!(figures(&outs).0, UsageSpanView::from(Span::default()));

        for span in [
            UsageSpanView::Today,
            UsageSpanView::Week,
            UsageSpanView::Month,
            UsageSpanView::All,
        ] {
            let outs = answer(&mut worker, UsageIntent::PickSpan { span });
            assert_eq!(figures(&outs).0, span);
        }
        for grouping in [
            UsageGroupingView::Day,
            UsageGroupingView::Session,
            UsageGroupingView::Workdir,
            UsageGroupingView::Model,
        ] {
            let outs = answer(&mut worker, UsageIntent::PickGrouping { grouping });
            let (span, picked, _) = figures(&outs);
            assert_eq!((span, picked), (UsageSpanView::All, grouping));
        }

        assert_eq!(answer(&mut worker, UsageIntent::Close { visit: 1 }), []);
        let span = UsageSpanView::Today;
        assert_eq!(answer(&mut worker, UsageIntent::PickSpan { span }), []);
    }

    #[test]
    fn an_open_page_counts_a_turn_that_sync_brings() {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        answer(&mut synced.worker, OPEN);
        let span = UsageSpanView::All;
        answer(&mut synced.worker, UsageIntent::PickSpan { span });

        let session_id = SessionId::new();
        let event = |kind| Event {
            session_id,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session_id),
            kind,
        };
        let batch = LinkReport::Batch(EventBatch {
            from: Seq(1),
            events: vec![
                event(EventKind::SessionCreated {
                    workdir: "/srv/a".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                }),
                event(EventKind::TurnUsage(TurnUsage::default())),
            ],
        });
        let outs = synced.worker.answer(linked(batch));
        assert_eq!(figures(&outs).2, "1 turn");
        let same = synced.worker.answer(next_request());
        assert_eq!(same, [], "nothing changed since");
    }

    #[test]
    fn a_clock_that_cannot_be_read_goes_out_as_failed() {
        let mut worker = Replica::new().worker(WallClock(|| Err(ClockError)));
        let message = ClockError.to_string();
        assert_eq!(
            answer(&mut worker, OPEN),
            [Out::Usage(UsageShown::Failed { message })]
        );
    }
}

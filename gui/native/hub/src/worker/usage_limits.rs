//! The usage limits page's mapping: intents to calls of its controller, and
//! its screen to [`UsageLimitsShown`].

use std::convert::Infallible;

use skywave_pages::pages::usage_limits::{UsageLimitsModules, UsageLimitsPage};
use skywave_pages::usage_limits::Limits;

use super::forward::PageIntent;
use super::{Clock, Out, Shared};
use crate::signals::{LimitRowView, LimitsView, UsageLimitsIntent, UsageLimitsShown};

impl PageIntent for UsageLimitsIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            UsageLimitsIntent::Open { epoch, .. } => Some(*epoch),
            UsageLimitsIntent::Close { .. } | UsageLimitsIntent::Refresh => None,
        }
    }
}

/// Answers one usage limits intent with the page's screen; it fails only on a
/// clock that can't be read. Nothing while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut UsageLimitsPage,
    intent: UsageLimitsIntent,
    clock: Clock,
) -> Vec<Out> {
    let screen = match intent {
        UsageLimitsIntent::Open { epoch: _, visit } => {
            clock.run(|now| Ok::<_, Infallible>(Some(page.open(visit, modules(shared), now))))
        }
        UsageLimitsIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        UsageLimitsIntent::Refresh => {
            clock.run(|now| Ok::<_, Infallible>(page.refresh(modules(shared), now)))
        }
    };
    answer(screen).into_iter().collect()
}

/// The limits if the replica's change, or the time passed, changed them.
/// `None` while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut UsageLimitsPage, clock: Clock) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    answer(clock.run(|now| Ok::<_, Infallible>(page.synced(&shared.core, now))))
}

fn modules(shared: &mut Shared) -> UsageLimitsModules<'_> {
    UsageLimitsModules {
        core: &mut shared.core,
    }
}

fn answer(screen: Result<Option<Limits>, String>) -> Option<Out> {
    let shown = match screen {
        Ok(screen) => shown(screen?),
        Err(message) => UsageLimitsShown::Failed { message },
    };
    Some(Out::UsageLimits(shown))
}

fn shown(screen: Limits) -> UsageLimitsShown {
    UsageLimitsShown::Limits {
        limits: limits_view(screen),
    }
}

/// The limits as this page and a session's info page list them.
pub(super) fn limits_view(limits: Limits) -> LimitsView {
    LimitsView {
        status_label: limits.status,
        read_label: limits.read,
        rows: limits
            .rows
            .into_iter()
            .map(|row| LimitRowView {
                label: row.label,
                percent_label: row.percent,
                fill_percent: row.fill.map(|fill| (fill * 100.0).round() as u32),
                warning: row.warning,
                resets_label: row.resets,
            })
            .collect(),
        empty_label: limits.empty,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{LimitSeverity, LimitWindow, UsageLimit, UsageLimitsResult};
    use skywave_replica::{LinkReport, PageAnswer, PairedLink, Request as CoreRequest, SyncReport};

    use super::super::tests::{Replica, Synced, next_request};
    use super::super::{ClockError, Request, WallClock, Worker};
    use super::*;

    const OPEN: UsageLimitsIntent = UsageLimitsIntent::Open { epoch: 0, visit: 1 };

    fn answer(worker: &mut Worker, intent: UsageLimitsIntent) -> Vec<Out> {
        worker.answer(Request::UsageLimits(intent))
    }

    fn limits(outs: Vec<Out>) -> LimitsView {
        match <[Out; 1]>::try_from(outs) {
            Ok([Out::UsageLimits(UsageLimitsShown::Limits { limits })]) => limits,
            other => panic!("expected the limits, got {other:?}"),
        }
    }

    /// The ids of the reads asked for since the last call.
    fn asked(synced: &Synced) -> Vec<u64> {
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
    fn the_answer_of_a_read_reaches_the_open_page_and_refresh_asks_again() {
        let mut synced = Synced::new();
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let shown = limits(answer(&mut synced.worker, OPEN));
        assert_eq!(shown.status_label.as_deref(), Some("Asking the agent…"));
        assert_eq!(shown.rows, []);

        let asks = asked(&synced);
        let [req] = asks[..] else {
            panic!("expected one read, got {asks:?}");
        };
        let read = UsageLimitsResult::Read {
            at: chrono::Utc::now(),
            limits: vec![UsageLimit {
                window: LimitWindow::Weekly,
                scope: Some("Fable".into()),
                percent: Some(22),
                severity: Some(LimitSeverity::Normal),
                resets_at: None,
            }],
        };
        let report = SyncReport::Answer {
            req,
            answer: PageAnswer::UsageLimits(Ok(read)),
        };
        let shown = limits(synced.worker.answer(Request::Sync(report)));
        assert_eq!((shown.status_label, shown.empty_label), (None, None));
        assert_eq!(
            shown.rows,
            [LimitRowView {
                label: "Weekly · Fable".into(),
                percent_label: Some("22%".into()),
                fill_percent: Some(22),
                warning: false,
                resets_label: None,
            }]
        );

        let shown = limits(answer(&mut synced.worker, UsageLimitsIntent::Refresh));
        assert_eq!(shown.status_label.as_deref(), Some("Refreshing…"));
        assert_eq!(asked(&synced).len(), 1);
    }

    #[test]
    fn a_closed_page_answers_nothing() {
        let mut synced = Synced::new();
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        answer(&mut synced.worker, OPEN);
        assert_eq!(asked(&synced).len(), 1, "opening asks");
        let close = UsageLimitsIntent::Close { visit: 1 };
        assert_eq!(answer(&mut synced.worker, close), []);
        assert_eq!(synced.worker.answer(next_request()), []);
        assert_eq!(answer(&mut synced.worker, UsageLimitsIntent::Refresh), []);
        assert!(asked(&synced).is_empty());
    }

    #[test]
    fn a_clock_that_cannot_be_read_goes_out_as_failed() {
        let mut worker = Replica::new().worker(WallClock(|| Err(ClockError)));
        let message = ClockError.to_string();
        assert_eq!(
            answer(&mut worker, OPEN),
            [Out::UsageLimits(UsageLimitsShown::Failed { message })]
        );
    }
}

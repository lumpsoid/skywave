//! The usage page: cost and tokens across sessions over a span of days, by
//! day, session, directory or model. They are totalled from the replica, so
//! the page works offline.

use chrono::{DateTime, Local, TimeZone, Utc};
use skywave_present::text::clean_line;
use skywave_present::usage::{NO_TURNS, Report, Totals};
use skywave_replica::{Core, UsageView};

pub use skywave_present::usage::{Grouping, Span};

/// What the usage page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageScreen {
    /// The days counted.
    pub span: Span,
    /// What the rows are.
    pub grouping: Grouping,
    /// Every turn in the span.
    pub total: UsageRow,
    /// Newest day first, else costliest first.
    pub rows: Vec<UsageRow>,
    /// What an empty span says; `None` when it has rows.
    pub empty: Option<&'static str>,
    /// What the totals leave out: sessions deleted from this device.
    pub note: String,
}

/// A day, session, directory or model, or the total.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageRow {
    pub label: String,
    /// A session row whose session is archived.
    pub archived: bool,
    pub cost: String,
    pub tokens: String,
    pub turns: String,
}

/// The shared modules a usage operation reads, lent for one call.
#[derive(Clone, Copy)]
pub struct UsageModules<'a> {
    pub core: &'a Core,
}

/// The usage page. The span and the grouping picked are kept over a close,
/// for this run of the app.
#[derive(Debug)]
pub struct UsagePage<Tz = Local> {
    /// Draws the day lines: the device's own zone, or a test's.
    zone: Tz,
    span: Span,
    grouping: Grouping,
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open {
        /// The `Open` that showed the page; only its own `Close` ends it.
        visit: u32,
        /// The last screen answered with.
        shown: Box<UsageScreen>,
    },
}

impl<Tz: TimeZone> UsagePage<Tz> {
    /// A closed page whose days begin and end in `zone`, on the default span
    /// and grouping.
    pub fn new(zone: Tz) -> Self {
        Self {
            zone,
            span: Span::default(),
            grouping: Grouping::default(),
            state: State::Closed,
        }
    }

    /// Opens the page for `visit`, on the span and grouping last picked.
    pub fn open(&mut self, visit: u32, modules: UsageModules<'_>, now: i64) -> UsageScreen {
        let screen = self.look(modules, now);
        self.state = State::Open {
            visit,
            shown: Box::new(screen.clone()),
        };
        screen
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open { visit: open, .. } if *open == visit) {
            self.state = State::Closed;
        }
    }

    /// Whether the page is open. A closed page answers nothing, so a caller
    /// that must read the time first asks this before it does: a clock that
    /// can't be read then fails no closed page.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open { .. })
    }

    /// Counts the days of `span`, by the grouping already picked. `None` while
    /// closed.
    pub fn pick_span(
        &mut self,
        span: Span,
        modules: UsageModules<'_>,
        now: i64,
    ) -> Option<UsageScreen> {
        if !self.is_open() {
            return None;
        }
        self.span = span;
        self.answer(modules, now)
    }

    /// Lists the span already picked by `grouping`. `None` while closed.
    pub fn pick_grouping(
        &mut self,
        grouping: Grouping,
        modules: UsageModules<'_>,
        now: i64,
    ) -> Option<UsageScreen> {
        if !self.is_open() {
            return None;
        }
        self.grouping = grouping;
        self.answer(modules, now)
    }

    /// The screen after the replica changed or time passed; `None` while
    /// closed, and when it is the one already shown.
    pub fn synced(&mut self, modules: UsageModules<'_>, now: i64) -> Option<UsageScreen> {
        let State::Open { shown, .. } = &self.state else {
            return None;
        };
        if **shown == self.look(modules, now) {
            return None;
        }
        self.answer(modules, now)
    }

    /// The screen as it stands, taken as shown; `None` while closed.
    fn answer(&mut self, modules: UsageModules<'_>, now: i64) -> Option<UsageScreen> {
        let screen = self.look(modules, now);
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        **shown = screen.clone();
        Some(screen)
    }

    fn look(&self, modules: UsageModules<'_>, now: i64) -> UsageScreen {
        let now = DateTime::<Utc>::from_timestamp(now, 0)
            .unwrap_or_default()
            .with_timezone(&self.zone);
        screen(&modules.core.usage(), self.span, self.grouping, &now)
    }
}

/// The turns of `usage` over `span`; `now`'s time zone draws the day lines.
fn screen<Tz: TimeZone>(
    usage: &UsageView,
    span: Span,
    grouping: Grouping,
    now: &DateTime<Tz>,
) -> UsageScreen {
    let report = Report::new(usage, span, now);
    let rows: Vec<UsageRow> = report
        .rows(grouping)
        .iter()
        .map(|r| row(&r.label, r.archived, &r.totals))
        .collect();
    UsageScreen {
        span,
        grouping,
        total: row("Total", false, &report.total),
        empty: rows.is_empty().then_some(NO_TURNS),
        rows,
        note: report.note,
    }
}

/// A title, a directory and a model are the server's text.
fn row(label: &str, archived: bool, totals: &Totals) -> UsageRow {
    UsageRow {
        label: clean_line(label),
        archived,
        cost: totals.cost_label(),
        tokens: totals.tokens_label(),
        turns: totals.turns_label(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{ContextId, Event, EventBatch, EventKind, TurnUsage};
    use skywave_replica::{Seam, Seq, SessionId};

    use super::*;

    /// The page as tests build it: day lines in UTC, whatever the machine's zone.
    type UsagePage = super::UsagePage<Utc>;

    /// 2026-10-31, noon UTC.
    const NOON: i64 = 1_793_448_000;
    /// Far enough that no time zone keeps [`NOON`]'s day in the last 30.
    const LATER: i64 = NOON + 40 * 86_400;

    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        session: SessionId,
        page: UsagePage,
    }

    impl Fixture {
        /// One session in `/srv/work`, without turns; the page is closed.
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            let fixture = Fixture {
                _dir: dir,
                seam: core.seam(),
                core,
                session: SessionId::new(),
                page: UsagePage::new(Utc),
            };
            fixture.log(EventKind::SessionCreated {
                workdir: "/srv/work".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            });
            fixture
        }

        fn log(&self, kind: EventKind) {
            let event = Event {
                session_id: self.session,
                at: DateTime::from_timestamp(NOON, 0).unwrap(),
                command_id: None,
                context: ContextId::first_of(self.session),
                kind,
            };
            self.seam
                .apply_events(&EventBatch {
                    from: Seq(self.seam.cursor().unwrap().0 + 1),
                    events: vec![event],
                })
                .unwrap();
        }

        /// A turn of `model-a` that cost `cost`, if it said.
        fn turn(&self, cost: Option<f64>) {
            self.log(EventKind::TurnUsage(TurnUsage {
                tokens_in: Some(3_100),
                tokens_out: Some(812),
                cost_usd: cost,
                model: Some("model-a".into()),
                ..TurnUsage::default()
            }));
        }

        fn call<T>(&mut self, op: impl FnOnce(&mut UsagePage, UsageModules<'_>) -> T) -> T {
            op(&mut self.page, UsageModules { core: &self.core })
        }
    }

    #[test]
    fn it_totals_the_span_by_the_grouping_picked() {
        let mut f = Fixture::new();
        f.turn(Some(1.27));
        f.turn(None);
        f.call(|page, modules| page.open(1, modules, NOON));
        f.call(|page, modules| page.pick_span(Span::All, modules, NOON));
        let shown = f
            .call(|page, modules| page.pick_grouping(Grouping::Workdir, modules, NOON))
            .unwrap();

        let row = |label: &str| UsageRow {
            label: label.into(),
            archived: false,
            cost: "$1.27 + 1 unpriced".into(),
            tokens: "6.2k in · 1.6k out".into(),
            turns: "2 turns".into(),
        };
        assert_eq!((shown.span, shown.grouping), (Span::All, Grouping::Workdir));
        assert_eq!(shown.total, row("Total"));
        assert_eq!(shown.rows, [row("/srv/work")]);
        assert_eq!(shown.empty, None);
        assert!(shown.note.contains("deleted from this device"));
    }

    #[test]
    fn a_span_without_turns_says_so() {
        let mut f = Fixture::new();
        f.turn(Some(1.0));
        f.call(|page, modules| page.open(1, modules, LATER));
        let shown = f
            .call(|page, modules| page.pick_span(Span::Month, modules, LATER))
            .unwrap();
        assert_eq!(shown.rows, []);
        assert_eq!(shown.empty, Some(NO_TURNS));
    }

    #[test]
    fn what_was_picked_is_kept_over_a_close() {
        let mut f = Fixture::new();
        f.call(|page, modules| page.open(1, modules, NOON));
        f.call(|page, modules| page.pick_span(Span::All, modules, NOON));
        f.call(|page, modules| page.pick_grouping(Grouping::Model, modules, NOON));
        f.page.close(1);
        let shown = f.call(|page, modules| page.open(2, modules, NOON));
        assert_eq!((shown.span, shown.grouping), (Span::All, Grouping::Model));
    }

    #[test]
    fn it_follows_the_log_and_the_day_and_says_nothing_twice() {
        let mut f = Fixture::new();
        f.turn(Some(1.0));
        f.call(|page, modules| page.open(1, modules, NOON));
        f.call(|page, modules| page.pick_span(Span::Today, modules, NOON));
        assert_eq!(f.call(|page, modules| page.synced(modules, NOON)), None);

        f.turn(Some(1.0));
        let shown = f.call(|page, modules| page.synced(modules, NOON)).unwrap();
        assert_eq!(shown.total.turns, "2 turns");

        let shown = f.call(|page, modules| page.synced(modules, LATER)).unwrap();
        assert_eq!(shown.empty, Some(NO_TURNS));
    }

    #[test]
    fn a_late_close_changes_nothing_and_a_closed_page_answers_nothing() {
        let mut f = Fixture::new();
        f.call(|page, modules| page.open(1, modules, NOON));
        f.call(|page, modules| page.open(2, modules, NOON));
        f.page.close(1);
        assert!(f.page.is_open());

        f.page.close(2);
        f.turn(Some(1.0));
        assert_eq!(f.call(|page, modules| page.synced(modules, NOON)), None);
        let picked = f.call(|page, modules| page.pick_span(Span::All, modules, NOON));
        assert_eq!(picked, None);
        let shown = f.call(|page, modules| page.open(3, modules, NOON));
        assert_eq!(shown.span, Span::default(), "a late tap picks nothing");
    }
}

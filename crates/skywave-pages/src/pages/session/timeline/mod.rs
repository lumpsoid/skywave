//! The Chat tab's rows, as the v2 mockup lays the timeline out: each run
//! of steps between two messages shows a `Steps` row first, then (only
//! when unfolded) its steps in order, then its live subagents' calls.
//! Folded, its steps send no row, running and waiting ones included: the
//! run keeps one row while its steps come and go.
//!
//! The list is built here, from the session's timeline, and placed as it
//! shows: the time label, the "new" rule and the turn separator are judged
//! against the row shown before, never against the item before. Each item's
//! own row is [`row`]'s; the grouping and its wording are present's
//! [`steps`].

mod model;
mod row;

use std::collections::HashSet;
use std::path::Path;

use skywave_present::policy::ExpandFetch;
use skywave_present::sections::{sections, starts_turn};
use skywave_present::steps;
use skywave_replica::{Action, Entry, Seq, SessionId, SessionTimelineView, TimelineItem};

pub use model::{
    BlobFacts, BlobStateKind, BlobTargetView, LineStyle, MarkdownAlign, MarkdownBlock,
    MarkdownCell, MarkdownKind, MarkdownRow, MarkdownSpan, OutgoingState, OutgoingView, RowFile,
    RowImage, RowKey, RowKind, SafetyFeedbackFacts, SafetyJudgmentView, SectionFormat, SectionLine,
    SectionView, TimelineRow, ToolFacts, ToolKindView, ToolState,
};
use row::{BlobHeads, RuleCandidates, creating_row, is_expanded, logged_at, row};

/// What the page holds of one session's timeline besides the replica's: which
/// items show whole and which runs show their steps, what the expanded items
/// have asked to download, and what was read and parsed for the rows already,
/// so a screen does not do it again.
#[derive(Debug)]
pub(super) struct Timeline {
    session: SessionId,
    /// Items whose content shows whole; only logged items expand.
    expanded: HashSet<Seq>,
    /// The runs of steps whose finished steps show, by their first step;
    /// every other run folds into one row.
    unfolded: HashSet<Seq>,
    fetch: ExpandFetch,
    heads: BlobHeads,
    candidates: RuleCandidates,
}

impl Timeline {
    /// Session `session`'s timeline, nothing expanded or unfolded.
    pub(super) fn new(session: SessionId) -> Self {
        Self {
            session,
            expanded: HashSet::new(),
            unfolded: HashSet::new(),
            fetch: ExpandFetch::new(),
            heads: BlobHeads::default(),
            candidates: RuleCandidates::default(),
        }
    }

    /// The session it is of.
    pub(super) fn session(&self) -> SessionId {
        self.session
    }

    /// The rows of `view`, this session's timeline: the creating row, if
    /// any, then the timeline as [`layout`] orders it, each row placed
    /// against the one shown before. `data_dir` is where a queued message's
    /// images are.
    pub(super) fn rows(&mut self, view: &SessionTimelineView, data_dir: &Path) -> Vec<TimelineRow> {
        let runs = steps::runs(&view.timeline);
        let mut out = Vec::with_capacity(view.timeline.len() + 1);
        if let Some(pending) = &view.creating {
            out.push(creating_row(pending));
        }
        let mut placing = Placing::new(view.unread_from);
        for shown in layout(view.timeline.len(), &runs, &self.unfolded) {
            let mut row = match shown {
                Shown::Item(index) => {
                    let item = &view.timeline[index];
                    let open = is_expanded(item, &self.expanded);
                    let (heads, candidates) = (&mut self.heads, &mut self.candidates);
                    row(item, self.session, open, heads, candidates, data_dir)
                }
                Shown::Steps { run, folded } => steps_row(run, folded),
            };
            placing.place(&mut row, &shown, &view.timeline);
            out.push(row);
        }
        out
    }

    /// The downloads the expanded items of `view` need and have not asked for
    /// yet, a blob that arrived while its item was open included.
    pub(super) fn due(&mut self, view: &SessionTimelineView) -> Vec<Action> {
        self.fetch.due(&view.timeline, &self.expanded)
    }

    /// Shows logged item `seq` of `view` whole, with the first download it
    /// needs, asked again even if asked before: tapping again is how a failed
    /// one is retried. An item that is not in `view`, or has nothing more to
    /// show, changes nothing.
    pub(super) fn expand(&mut self, seq: Seq, view: &SessionTimelineView) -> Option<Action> {
        let entry = logged(view, seq).filter(|entry| !sections(entry).is_empty())?;
        self.expanded.insert(seq);
        self.fetch.expand(entry)
    }

    /// Shows item `seq` as it shows collapsed again.
    pub(super) fn collapse(&mut self, seq: Seq) {
        self.expanded.remove(&seq);
    }

    /// Shows the finished steps of the run that starts at `run`, or folds them
    /// into its row again, as `unfold` says.
    pub(super) fn unfold(&mut self, run: Seq, unfold: bool) {
        if unfold {
            self.unfolded.insert(run);
        } else {
            self.unfolded.remove(&run);
        }
    }
}

/// The entry of logged item `seq` in `view`.
fn logged(view: &SessionTimelineView, seq: Seq) -> Option<&Entry> {
    view.timeline.iter().find_map(|item| match item {
        TimelineItem::Logged { seq: at, entry, .. } if *at == seq => Some(entry),
        TimelineItem::Logged { .. }
        | TimelineItem::Pending { .. }
        | TimelineItem::Change { .. } => None,
    })
}

/// A row of the Chat tab, before it is worded and placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown<'a> {
    /// The row of the timeline item at this index.
    Item(usize),
    /// The `Steps` row of `run`, `folded` or not.
    Steps { run: &'a steps::Run, folded: bool },
}

impl Shown<'_> {
    /// The timeline indices of the items this row stands for: its own
    /// item, or a folded run's steps. An unfolded run's `Steps` row stands
    /// for none: its steps follow it with their own rows.
    fn items(&self) -> &[usize] {
        match self {
            Shown::Item(index) => std::slice::from_ref(index),
            Shown::Steps { run, folded: true } => &run.folded,
            Shown::Steps { folded: false, .. } => &[],
        }
    }
}

/// The order the Chat tab shows the timeline's `len` items in, as the
/// mockup does: items in order, but each run of steps as its `Steps` row,
/// then all its steps in order when its key is in `unfolded`, else only its
/// live subagents' calls.
fn layout<'a>(len: usize, runs: &'a [steps::Run], unfolded: &HashSet<Seq>) -> Vec<Shown<'a>> {
    let mut out = Vec::with_capacity(len);
    let mut runs = runs.iter().peekable();
    let mut index = 0;
    while index < len {
        let Some(run) = runs.next_if(|run| run.start == index) else {
            out.push(Shown::Item(index));
            index += 1;
            continue;
        };
        let folded = !unfolded.contains(&run.key);
        out.push(Shown::Steps { run, folded });
        if folded {
            out.extend(run.apart.iter().map(|&apart| Shown::Item(apart)));
        } else {
            out.extend((run.start..run.end).map(Shown::Item));
        }
        index = run.end;
    }
    out
}

/// What placing a row depends on: the rows shown before it.
struct Placing {
    /// The minute of the last time label shown.
    minute: Option<String>,
    /// The first unread seq, until the "new" rule is placed.
    unread_from: Option<Seq>,
    /// No row of the timeline is placed yet.
    first: bool,
}

impl Placing {
    fn new(unread_from: Option<Seq>) -> Self {
        Self {
            minute: None,
            unread_from,
            first: true,
        }
    }

    /// Sets `row`'s time label, "new" rule and turn separator from the
    /// items it stands for (`shown`'s, in `timeline`) and the rows placed
    /// before it. Its time is its first item's, shown when the minute
    /// changes from the last one shown; the rule goes above the first row
    /// holding an unread item; a user message's row starts a turn, unless
    /// it is the first or the rule already stands above it.
    fn place(&mut self, row: &mut TimelineRow, shown: &Shown, timeline: &[TimelineItem]) {
        let mut items = shown.items().iter().map(|&index| &timeline[index]);
        row.time_label = items.clone().next().and_then(logged_at).and_then(|at| {
            let this = at.format("%Y-%m-%d %H:%M").to_string();
            (self.minute.as_ref() != Some(&this)).then(|| {
                self.minute = Some(this);
                at.format("%H:%M").to_string()
            })
        });
        row.unread_rule = self.unread_from.is_some_and(|from| {
            items.any(|item| matches!(item, TimelineItem::Logged { seq, .. } if *seq >= from))
        });
        if row.unread_rule {
            self.unread_from = None;
        }
        let starts = matches!(shown, Shown::Item(index) if starts_turn(&timeline[*index]));
        row.turn_start = !row.unread_rule && !self.first && starts;
        self.first = false;
    }
}

/// The `Steps` row of `run`, `folded` or not, before it is placed.
fn steps_row(run: &steps::Run, folded: bool) -> TimelineRow {
    let (text, steps_label) = if folded {
        (run.summary.clone(), Some(run.count_label()))
    } else {
        (run.hide_label(), None)
    };
    // Unfolded, the live step shows its own state in its row.
    let steps_state = run.live.filter(|_| folded).map(|live| match live {
        steps::Live::Waiting => ToolState::NeedsApproval,
        steps::Live::Running => ToolState::Running,
    });
    TimelineRow {
        key: RowKey::Steps(run.key),
        kind: RowKind::Steps,
        author: None,
        own: false,
        text,
        markdown: Vec::new(),
        readable: false,
        mark: None,
        time_label: None,
        at_ms: None,
        turn_start: false,
        unread_rule: false,
        selectable: false,
        expandable: true,
        expanded: !folded,
        outgoing: None,
        delivery_label: None,
        discardable: false,
        command_id: None,
        tool: None,
        sections: Vec::new(),
        blob_target: None,
        images: Vec::new(),
        files: Vec::new(),
        can_resend_replacing: false,
        steps_label,
        steps_state,
    }
}

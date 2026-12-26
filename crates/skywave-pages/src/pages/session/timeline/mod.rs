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
mod search;
mod sent;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use skywave_present::policy::ExpandFetch;
use skywave_present::sections::{
    Content, ItemKey, call_content, find, main_content, sections, starts_turn, wanted_blob,
};
use skywave_present::steps;
use skywave_replica::{
    Action, BlobId, BlobState, BlobView, Entry, Seq, SessionId, SessionTimelineView, TimelineItem,
};

use super::clip::CopyTarget;

pub use model::{
    CopyOffer, Fold, LineMarks, LineStyle, MarkdownAlign, MarkdownBlock, MarkdownCell,
    MarkdownKind, MarkdownRow, MarkdownSpan, RowFile, RowImage, RowKey, RowKind, RowMarks,
    RowOffers, SafetyFeedbackFacts, SafetyJudgmentView, SectionFormat, SectionLine, SectionView,
    TakeBack, TimelineRow, TimelineSearchScreen, ToolFacts, ToolKindView, ToolState,
};
use row::{BlobHeads, RuleCandidates, creating_row, is_expanded, logged_at, row};
use search::{Searching, Showing};
pub(super) use sent::RowsSent;
pub use sent::{RowsUpdate, SearchUpdate, Splice};

/// What the page holds of one session's timeline besides the replica's: which
/// items show whole and which runs show their steps, what the expanded items
/// have asked to download, and what was read and parsed for the rows already,
/// so a screen does not do it again, and the search through it.
#[derive(Debug)]
pub(super) struct Timeline {
    /// Items whose content shows whole; only logged items expand.
    expanded: HashSet<Seq>,
    /// The runs of steps whose finished steps show, by their first step;
    /// every other run folds into one row.
    unfolded: HashSet<Seq>,
    fetch: ExpandFetch,
    heads: BlobHeads,
    candidates: RuleCandidates,
    searching: Searching,
}

impl Timeline {
    /// A timeline with nothing expanded or unfolded.
    pub(super) fn new() -> Self {
        Self {
            expanded: HashSet::new(),
            unfolded: HashSet::new(),
            fetch: ExpandFetch::new(),
            heads: BlobHeads::default(),
            candidates: RuleCandidates::default(),
            searching: Searching::Closed,
        }
    }

    /// The rows of `view`, `session`'s timeline: the creating row, if any,
    /// then the timeline as [`layout`] orders it, each row placed against the
    /// one shown before. `data_dir` is where a queued message's images are.
    /// Reads no file: what [`Timeline::follow`] read for `view` shows.
    pub(super) fn rows(
        &self,
        session: SessionId,
        view: &SessionTimelineView,
        data_dir: &Path,
    ) -> Vec<TimelineRow> {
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
                    row(item, session, open, &self.heads, &self.candidates, data_dir)
                }
                Shown::Steps { run, folded } => steps_row(run, folded),
            };
            placing.place(&mut row, &shown, &view.timeline);
            out.push(row);
        }
        out
    }

    /// Follows `view` as it is now, before a screen of it: a search page hit
    /// waiting for its item opens once the item is there, an open search
    /// finds its matches again, and the rows that show get what they need
    /// read, the heads of the expanded items' downloaded blobs and each
    /// shell call's rule candidates. Returns the downloads the expanded items
    /// need and have not asked for yet, a blob that arrived while its item
    /// was open included.
    pub(super) fn follow(&mut self, view: &SessionTimelineView) -> Vec<Action> {
        let showing = Showing {
            expanded: &mut self.expanded,
            unfolded: &mut self.unfolded,
        };
        self.searching.follow(&view.timeline, showing);
        let runs = steps::runs(&view.timeline);
        for shown in layout(view.timeline.len(), &runs, &self.unfolded) {
            let Shown::Item(index) = shown else {
                continue;
            };
            let item = &view.timeline[index];
            self.candidates.load(item);
            if is_expanded(item, &self.expanded) {
                self.heads.load(item);
            }
        }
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

    /// Gives logged item `seq` of `view` a row of its own, shown whole: the run
    /// of steps it folds into unfolds and stays so, and it expands with the
    /// first download it needs, unless it shows whole already (expanding again
    /// would ask for its download again).
    pub(super) fn reveal(&mut self, seq: Seq, view: &SessionTimelineView) -> Option<Action> {
        if let Some(index) = find(&view.timeline, ItemKey::Logged(seq))
            && let Some(run) = steps::runs(&view.timeline)
                .into_iter()
                .find(|run| run.folds(index))
        {
            self.unfolded.insert(run.key);
        }
        if self.expanded.contains(&seq) {
            return None;
        }
        self.expand(seq, view)
    }

    /// Opens a search page hit: the matches of `query` in this timeline,
    /// jumped to at logged item `at` and shown, from the first
    /// [`Timeline::follow`] whose timeline holds `at`. It takes the place of
    /// the search open, if any.
    pub(super) fn open_hit(&mut self, query: String, at: Seq) {
        self.searching = Searching::Revealing { query, at };
    }

    /// Jumps to the next `older` (else newer) match of the open search, round
    /// the ends, and shows it. Nothing while no search is open.
    pub(super) fn step_search(&mut self, older: bool, view: &SessionTimelineView) {
        let showing = Showing {
            expanded: &mut self.expanded,
            unfolded: &mut self.unfolded,
        };
        self.searching.step(older, &view.timeline, showing);
    }

    /// Closes the search, and forgets a hit still waiting for its item.
    pub(super) fn close_search(&mut self) {
        self.searching = Searching::Closed;
    }

    /// The search as it shows over `rows`, the rows of `view`; `None` while
    /// none is open.
    pub(super) fn search_screen(
        &self,
        view: &SessionTimelineView,
        rows: &[TimelineRow],
    ) -> Option<TimelineSearchScreen> {
        self.searching.screen(&view.timeline, rows)
    }
}

/// The download one tap on logged item `seq` of `view` asks for, as an expand
/// asks for it: the first blob of its content nobody asked for yet, else the
/// first whose download failed. `None` when it has none of either.
pub(super) fn item_download(view: &SessionTimelineView, seq: Seq) -> Option<Action> {
    let blob = wanted_blob(logged(view, seq)?)?;
    Some(Action::DownloadBlob(blob.id))
}

/// The text the user wrote in the message `key` names in `view`, logged or
/// this device's on its way; `None` for an item of another kind.
pub(super) fn message_text(view: &SessionTimelineView, key: ItemKey) -> Option<String> {
    let item = view.timeline.iter().find(|item| ItemKey::of(item) == key)?;
    match item {
        TimelineItem::Pending { text, .. }
        | TimelineItem::Logged {
            entry: Entry::UserMessage { text, .. },
            ..
        } => Some(text.clone()),
        TimelineItem::Logged { .. } | TimelineItem::Change { .. } => None,
    }
}

/// What a Copy of the item `key` names in `view` takes, as `target` says; `None`
/// for an item with nothing to copy, or one not in `view`.
pub(super) fn copy_content(
    view: &SessionTimelineView,
    key: ItemKey,
    target: CopyTarget,
) -> Option<Content> {
    let item = view.timeline.get(find(&view.timeline, key)?)?;
    match target {
        CopyTarget::Main => main_content(item),
        CopyTarget::Call => call_content(item),
    }
}

/// The file of `blob`, a section's or a message image's in `view`, while it is
/// on this device.
pub(super) fn blob_path(view: &SessionTimelineView, blob: BlobId) -> Option<PathBuf> {
    let state = view.timeline.iter().find_map(|item| match item {
        TimelineItem::Logged { entry, .. } => sections(entry)
            .iter()
            .filter_map(|section| section.blob())
            .chain(image_blobs(entry))
            .find(|view| view.id == blob)
            .map(|view| view.state.clone()),
        TimelineItem::Pending { .. } | TimelineItem::Change { .. } => None,
    })?;
    match state {
        BlobState::Available { path } => Some(path),
        BlobState::NotDownloaded { .. }
        | BlobState::Requested { .. }
        | BlobState::Downloading { .. }
        | BlobState::Failed { .. } => None,
    }
}

/// The blobs of a logged message's images; none for any other entry.
fn image_blobs(entry: &Entry) -> Vec<&BlobView> {
    let Entry::UserMessage { images, .. } = entry else {
        return Vec::new();
    };
    images
        .iter()
        .filter_map(|image| image.content.blob())
        .collect()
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
        reader_section: None,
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
        offers: RowOffers {
            fold: Some(match folded {
                true => Fold::UnfoldSteps,
                false => Fold::FoldSteps,
            }),
            ..RowOffers::default()
        },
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::{TimeZone, Utc};
    use skywave_replica::{CallId, CommandId, ContextId, Entry, ToolKind, ToolOutcome, ToolView};

    use super::*;
    use skywave_present::sections::ItemKey;
    use skywave_replica::SessionTimelineView;

    use super::row::tests::{agent, logged_message, session};

    fn tool(seq: u64, minute: u32, title: &str, running: bool) -> TimelineItem {
        let at = Utc.with_ymd_and_hms(2026, 10, 31, 12, minute, 0).unwrap();
        TimelineItem::Logged {
            parent: None,
            seq: Seq(seq),
            at,
            context: ContextId::new(),
            entry: Entry::Tool(Box::new(ToolView {
                call: CallId::new(),
                name: "Read".into(),
                kind: ToolKind::FileRead,
                title: title.into(),
                detail: None,
                body: None,
                input: None,
                approval: None,
                safety_check: None,
                safety_feedback: None,
                shell: None,
                outcome: if running {
                    ToolOutcome::Running { since: at }
                } else {
                    ToolOutcome::NoResult
                },
                subagent: None,
            })),
        }
    }

    fn folded(view: &SessionTimelineView, unfolded: &HashSet<Seq>) -> Vec<TimelineRow> {
        let mut timeline = Timeline::new();
        timeline.unfolded.clone_from(unfolded);
        timeline.rows(SessionId::new(), view, Path::new("/data"))
    }

    /// The key of the row of logged item `seq`.
    fn s(seq: u64) -> RowKey {
        RowKey::Item(ItemKey::Logged(Seq(seq)))
    }

    /// The key of the `Steps` row of the run that starts at `seq`.
    fn g(seq: u64) -> RowKey {
        RowKey::Steps(Seq(seq))
    }

    fn facts(rows: &[TimelineRow]) -> Vec<(RowKey, Option<&str>, bool)> {
        rows.iter()
            .map(|r| (r.key, r.time_label.as_deref(), r.unread_rule))
            .collect()
    }

    #[test]
    fn a_folded_steps_time_and_unread_rule_go_to_its_steps_row() {
        let mut view = session(vec![
            agent(1, 0, "A"),
            tool(2, 1, "a.txt", false),
            tool(3, 2, "b.txt", false),
            agent(4, 2, "B"),
        ]);
        view.unread_from = Some(Seq(3));
        let rows = folded(&view, &HashSet::new());
        assert_eq!(
            facts(&rows),
            [
                (s(1), Some("12:00"), false),
                (g(2), Some("12:01"), true),
                // 12:02 was a folded step's: the last time shown is 12:01.
                (s(4), Some("12:02"), false),
            ]
        );
        assert_eq!(rows[1].text, "read a.txt, read b.txt");
        assert_eq!(rows[1].steps_label.as_deref(), Some("2 steps"));
        assert_eq!(rows[1].offers.fold, Some(Fold::UnfoldSteps));
        assert_eq!(rows[0].offers.copy, Some(CopyOffer::Text), "a message");

        let rows = folded(&view, &HashSet::from([Seq(2)]));
        assert_eq!(
            facts(&rows),
            [
                (s(1), Some("12:00"), false),
                (g(2), None, false),
                (s(2), Some("12:01"), false),
                (s(3), Some("12:02"), true),
                (s(4), None, false),
            ]
        );
        assert_eq!(rows[1].text, "Hide 2 steps");
        assert_eq!(rows[1].offers.fold, Some(Fold::FoldSteps));
        assert_eq!(rows[2].offers.copy, Some(CopyOffer::Output), "a step");
    }

    fn keys(rows: &[TimelineRow]) -> Vec<RowKey> {
        rows.iter().map(|r| r.key).collect()
    }

    #[test]
    fn a_live_step_folds_and_shows_in_place_once_unfolded() {
        let view = session(vec![
            agent(1, 0, "A"),
            tool(2, 1, "make.log", true),
            tool(3, 1, "a.txt", false),
        ]);
        let rows = folded(&view, &HashSet::new());
        assert_eq!(keys(&rows), [s(1), g(2)]);
        assert_eq!(rows[1].text, "read a.txt, read make.log");
        assert_eq!(rows[1].steps_label.as_deref(), Some("2 steps"));
        assert_eq!(rows[1].steps_state, Some(ToolState::Running));

        let rows = folded(&view, &HashSet::from([Seq(2)]));
        assert_eq!(keys(&rows), [s(1), g(2), s(2), s(3)]);
        assert_eq!(rows[1].steps_state, None, "the step's own row shows it");
        // Since when, never for how long: no label in a row ticks.
        let label = rows[2].tool.as_ref().map(|tool| tool.state_label.as_str());
        assert_eq!(label, Some("running since 12:01:00"));
    }

    #[test]
    fn a_run_keeps_one_row_while_its_steps_start_and_finish() {
        // Three steps start and finish one at a time; each snapshot is the
        // timeline as it stands then.
        let mut snapshots = Vec::new();
        for steps in 1..=3 {
            for running in [true, false] {
                let mut timeline = vec![agent(1, 0, "A")];
                for seq in 2..steps + 2 {
                    let live = running && seq == steps + 1;
                    timeline.push(tool(seq, 1, &format!("{seq}.txt"), live));
                }
                snapshots.push(session(timeline));
            }
        }
        for view in &snapshots {
            let rows = folded(view, &HashSet::new());
            assert_eq!(keys(&rows), [s(1), g(2)], "{:?}", view.timeline.len());
        }
        let last = folded(&snapshots[5], &HashSet::new());
        assert_eq!(last[1].text, "read 2.txt, read 3.txt, read 4.txt");
        assert_eq!(last[1].steps_state, None);
    }

    #[test]
    fn a_rows_time_is_judged_against_the_row_shown_before_it() {
        let view = session(vec![
            agent(1, 0, "A"),
            tool(2, 1, "make.log", true),
            tool(3, 1, "a.txt", false),
            agent(4, 2, "B"),
        ]);
        // The second step comes after the one that took 12:01.
        assert_eq!(
            facts(&folded(&view, &HashSet::from([Seq(2)]))),
            [
                (s(1), Some("12:00"), false),
                (g(2), None, false),
                (s(2), Some("12:01"), false),
                (s(3), None, false),
                (s(4), Some("12:02"), false),
            ]
        );
    }

    #[test]
    fn a_message_after_folded_steps_starts_its_turn_or_takes_the_rule() {
        let mut view = session(vec![
            agent(1, 0, "A"),
            tool(2, 1, "a.txt", false),
            logged_message(3, CommandId::new(), "go"),
            tool(4, 6, "b.txt", false),
            logged_message(5, CommandId::new(), "again"),
        ]);
        view.unread_from = Some(Seq(5));
        let rows = folded(&view, &HashSet::new());
        let placed: Vec<_> = rows
            .iter()
            .map(|r| (r.key, r.turn_start, r.unread_rule))
            .collect();
        assert_eq!(
            placed,
            [
                (s(1), false, false),
                (g(2), false, false),
                (s(3), true, false),
                (g(4), false, false),
                (s(5), false, true),
            ]
        );
    }
}

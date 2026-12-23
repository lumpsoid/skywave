//! The Chat tab's rows, as the v2 mockup lays the timeline out: each run
//! of steps between two messages shows a `Steps` row first, then (only
//! when unfolded) its steps in order, then its live subagents' calls.
//! Folded, its steps send no row, running and waiting ones included: the
//! run keeps one row while its steps come and go.
//!
//! This list is built here, from the session's timeline, and placed as it
//! shows: the time label, the "new" rule and the turn separator are judged
//! against the row shown before, never against the item before. Only each
//! item's own row is shared, with the legacy list
//! ([`timeline`](crate::timeline)): [`item_row`](crate::item_row). The
//! grouping and its wording are present's [`steps`].

use std::collections::HashSet;
use std::path::Path;

use skywave_present::sections::starts_turn;
use skywave_present::steps;
use skywave_replica::{Seq, SessionView, TimelineItem};

use crate::item_row::{
    BlobHeads, Rows, RuleCandidates, creating_row, is_expanded, logged_at, replaced, row,
};
use crate::signals::{RowKind, TimelineRow, ToolState};

/// The key of the `Steps` row of the run whose first step is `seq`:
/// `g:<seq>`.
pub fn steps_key(seq: Seq) -> String {
    format!("g:{}", seq.0)
}

/// The run a `Steps` row's key Dart sent back names, or why it is not one.
pub fn parse_steps_key(text: &str) -> Result<Seq, String> {
    text.strip_prefix("g:")
        .and_then(|seq| seq.parse().ok())
        .map(Seq)
        .ok_or_else(|| format!("not a steps key: {text:?}"))
}

/// The Chat tab's rows of `view` at `wall_ms`: the creating row, if any,
/// then the timeline as [`layout`] orders it, each row placed against the
/// one shown before. The items whose seq is in `expanded` are expanded,
/// and the runs whose key is in `unfolded` unfolded. `data_dir` is where a
/// queued message's images are.
pub fn rows(
    view: &SessionView,
    expanded: &HashSet<Seq>,
    unfolded: &HashSet<Seq>,
    heads: &mut BlobHeads,
    candidates: &mut RuleCandidates,
    data_dir: &Path,
    wall_ms: i64,
) -> Rows {
    let runs = steps::runs(&view.timeline);
    let mut out = Rows::default();
    if let Some(pending) = &view.creating {
        out.push(creating_row(pending), None);
    }
    let mut placing = Placing::new(view.unread_from);
    for shown in layout(view.timeline.len(), &runs, unfolded) {
        let (mut row, was) = match shown {
            Shown::Item(index) => {
                let item = &view.timeline[index];
                let open = is_expanded(item, expanded);
                let row = row(item, view.id, open, heads, candidates, data_dir, wall_ms);
                (row, replaced(item))
            }
            Shown::Steps { run, folded } => (steps_row(run, folded), None),
        };
        placing.place(&mut row, &shown, &view.timeline);
        out.push(row, was);
    }
    out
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
        key: steps_key(run.key),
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::{TimeZone, Utc};
    use skywave_replica::{CallId, CommandId, ContextId, Entry, ToolKind, ToolOutcome, ToolView};

    use super::*;
    use crate::item_row::tests::{agent, logged_message, session};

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

    fn folded(view: &SessionView, unfolded: &HashSet<Seq>) -> Vec<TimelineRow> {
        rows(
            view,
            &HashSet::new(),
            unfolded,
            &mut BlobHeads::default(),
            &mut RuleCandidates::default(),
            Path::new("/data"),
            0,
        )
        .rows
    }

    fn facts(rows: &[TimelineRow]) -> Vec<(&str, Option<&str>, bool)> {
        rows.iter()
            .map(|r| (r.key.as_str(), r.time_label.as_deref(), r.unread_rule))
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
                ("s:1", Some("12:00"), false),
                ("g:2", Some("12:01"), true),
                // 12:02 was a folded step's: the last time shown is 12:01.
                ("s:4", Some("12:02"), false),
            ]
        );
        assert_eq!(rows[1].text, "read a.txt, read b.txt");
        assert_eq!(rows[1].steps_label.as_deref(), Some("2 steps"));

        let rows = folded(&view, &HashSet::from([Seq(2)]));
        assert_eq!(
            facts(&rows),
            [
                ("s:1", Some("12:00"), false),
                ("g:2", None, false),
                ("s:2", Some("12:01"), false),
                ("s:3", Some("12:02"), true),
                ("s:4", None, false),
            ]
        );
        assert_eq!(rows[1].text, "Hide 2 steps");
    }

    fn keys(rows: &[TimelineRow]) -> Vec<&str> {
        rows.iter().map(|r| r.key.as_str()).collect()
    }

    #[test]
    fn a_live_step_folds_and_shows_in_place_once_unfolded() {
        let view = session(vec![
            agent(1, 0, "A"),
            tool(2, 1, "make.log", true),
            tool(3, 1, "a.txt", false),
        ]);
        let rows = folded(&view, &HashSet::new());
        assert_eq!(keys(&rows), ["s:1", "g:2"]);
        assert_eq!(rows[1].text, "read a.txt, read make.log");
        assert_eq!(rows[1].steps_label.as_deref(), Some("2 steps"));
        assert_eq!(rows[1].steps_state, Some(ToolState::Running));

        let rows = folded(&view, &HashSet::from([Seq(2)]));
        assert_eq!(keys(&rows), ["s:1", "g:2", "s:2", "s:3"]);
        assert_eq!(rows[1].steps_state, None, "the step's own row shows it");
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
            assert_eq!(keys(&rows), ["s:1", "g:2"], "{:?}", view.timeline.len());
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
                ("s:1", Some("12:00"), false),
                ("g:2", None, false),
                ("s:2", Some("12:01"), false),
                ("s:3", None, false),
                ("s:4", Some("12:02"), false),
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
            .map(|r| (r.key.as_str(), r.turn_start, r.unread_rule))
            .collect();
        assert_eq!(
            placed,
            [
                ("s:1", false, false),
                ("g:2", false, false),
                ("s:3", true, false),
                ("g:4", false, false),
                ("s:5", false, true),
            ]
        );
    }
}

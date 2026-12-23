//! The search through the timeline the page shows: present's
//! [`TimelineSearch`] over the page's timeline, its jumps shown through the
//! page's expanded items and unfolded runs, and its matches marked in the
//! rows' own strings.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use skywave_present::policy::{Jump, TimelineSearch};
use skywave_present::sections::{ItemKey, find};
use skywave_present::steps;
use skywave_replica::{Seq, TimelineItem, searched_text};

use super::model::{LineMarks, RowKey, RowMarks, TimelineRow, TimelineSearchScreen};

/// Where the page's search stands.
#[derive(Debug, Default)]
pub(super) enum Searching {
    /// No search is open.
    #[default]
    Closed,
    /// A search page hit opened in this session: the search opens with
    /// `query` at logged item `at` once the timeline the page shows holds it.
    Revealing { query: String, at: Seq },
    /// A search is open.
    Open(Open),
}

/// An open search, and where its current match was when last looked at.
#[derive(Debug)]
pub(super) struct Open {
    search: TimelineSearch,
    /// The current match's timeline index when the timeline was last read:
    /// once its item is gone, the match nearest it is current.
    at: Option<usize>,
}

/// What a jump changes in how the timeline shows: the items that show whole
/// and the runs that show their steps.
pub(super) struct Showing<'a> {
    pub(super) expanded: &'a mut HashSet<Seq>,
    pub(super) unfolded: &'a mut HashSet<Seq>,
}

impl Searching {
    /// Follows `timeline` as it is now: the hit waiting for its item opens
    /// once the item is there, and an open search finds its matches again,
    /// its current match staying on its item.
    pub(super) fn follow(&mut self, timeline: &[TimelineItem], showing: Showing<'_>) {
        match self {
            Searching::Closed => {}
            Searching::Revealing { query, at } => {
                let Some(index) = find(timeline, ItemKey::Logged(*at)) else {
                    return;
                };
                let mut search = TimelineSearch::new();
                search.edit(timeline, |text| text.clone_from(query), searched_text);
                if let Some(jump) = search.jump(timeline, None, index) {
                    show(&jump, timeline, showing);
                }
                let at = current_index(&search, timeline);
                *self = Searching::Open(Open { search, at });
            }
            Searching::Open(open) => {
                open.search.refresh(timeline, open.at, searched_text);
                open.at = current_index(&open.search, timeline);
            }
        }
    }

    /// Jumps to the next `older` (else newer) match, round the ends of
    /// `timeline`, and shows it; with no current match, to the newest
    /// (`older`) or the oldest. Nothing while no search is open.
    pub(super) fn step(&mut self, older: bool, timeline: &[TimelineItem], showing: Showing<'_>) {
        let Searching::Open(open) = self else {
            return;
        };
        let from = timeline.len().saturating_sub(1);
        open.search.wrapped = false;
        if let Some(jump) = open.search.jump(timeline, Some(older), from) {
            show(&jump, timeline, showing);
            open.at = Some(jump.index);
        }
    }

    /// The search as the page shows it over `rows`, the rows of `timeline`;
    /// `None` while none is open.
    pub(super) fn screen(
        &self,
        timeline: &[TimelineItem],
        rows: &[TimelineRow],
    ) -> Option<TimelineSearchScreen> {
        let Searching::Open(Open { search, .. }) = self else {
            return None;
        };
        // A match in a folded step has no row to mark.
        let by_key: HashMap<RowKey, &TimelineRow> = rows.iter().map(|row| (row.key, row)).collect();
        let hits = search
            .hits()
            .iter()
            .filter_map(|hit| {
                let key = RowKey::Item(ItemKey::of(timeline.get(hit.index)?));
                by_key.get(&key).map(|row| marks(search, row))
            })
            .collect();
        Some(TimelineSearchScreen {
            query: search.query.as_str().to_owned(),
            count_label: search.count(timeline),
            wrapped: search.wrapped,
            partial_label: search.partial(),
            current: search
                .current
                .and_then(|key| find(timeline, key))
                .and_then(|index| timeline.get(index))
                .map(|item| RowKey::Item(ItemKey::of(item))),
            current_line: search.current_line(timeline).map(|(_, line)| line.line),
            hits,
        })
    }
}

/// The current match's timeline index.
fn current_index(search: &TimelineSearch, timeline: &[TimelineItem]) -> Option<usize> {
    find(timeline, search.current?)
}

/// Shows the match `jump` landed on: its item expanded when the match shows
/// only expanded, and the run it folds into unfolded.
fn show(jump: &Jump, timeline: &[TimelineItem], showing: Showing<'_>) {
    if let Some(seq) = jump.expand {
        showing.expanded.insert(seq);
    }
    if let Some(run) = steps::runs(timeline)
        .into_iter()
        .find(|run| run.folds(jump.index))
    {
        showing.unfolded.insert(run.key);
    }
}

/// Where `search`'s query matches in `row`'s own strings.
fn marks(search: &TimelineSearch, row: &TimelineRow) -> RowMarks {
    let ranges = |text: &str| -> Vec<Range<u64>> { search.ranges_utf16(text) };
    RowMarks {
        key: row.key,
        text: ranges(&row.text),
        title: row
            .tool
            .as_ref()
            .map(|t| ranges(&t.title))
            .unwrap_or_default(),
        detail: row
            .tool
            .as_ref()
            .and_then(|t| t.detail.as_deref())
            .map(ranges)
            .unwrap_or_default(),
        lines: row
            .sections
            .iter()
            .enumerate()
            .flat_map(|(section, view)| {
                view.lines
                    .iter()
                    .enumerate()
                    .map(move |(line, text)| (section, line, text))
            })
            .filter_map(|(section, line, text)| {
                let found = ranges(&text.text);
                (!found.is_empty()).then_some(LineMarks {
                    section,
                    line,
                    ranges: found,
                })
            })
            .collect(),
    }
}

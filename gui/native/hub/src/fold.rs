//! The session page's step folding, as the v2 mockup lays it out: each run
//! of steps between two messages shows a `Steps` row first, then (only
//! when unfolded) its finished steps, then its running and waiting steps.
//! Folded, the finished steps send no row.
//!
//! A layer over the legacy [`timeline::rows`](crate::timeline::rows),
//! which still words each item's own row; that code is left as it was.
//! The grouping and its wording are present's [`steps`].

use std::collections::HashSet;

use skywave_core::{Seq, SessionView};
use skywave_present::steps;

use crate::signals::{RowKind, TimelineRow};
use crate::timeline::Rows;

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

/// `rows`, one per item of `view`'s timeline (after the creating row, if
/// any), laid out folded: every run of steps gets its `Steps` row, its
/// finished steps follow only when its key is in `unfolded`, and its live
/// steps come last. A folded step's time and "new" rule go to the `Steps`
/// row, so neither is lost.
pub fn fold(view: &SessionView, rows: Rows, unfolded: &HashSet<Seq>) -> Rows {
    let runs = steps::runs(&view.timeline);
    let offset = usize::from(view.creating.is_some());
    if runs.is_empty() || rows.rows.len() != offset + view.timeline.len() {
        return rows;
    }
    let mut items: Vec<Option<(TimelineRow, Option<String>)>> =
        rows.rows.into_iter().zip(rows.was).map(Some).collect();
    let mut out = Rows::default();
    let push = |out: &mut Rows, slot: Option<(TimelineRow, Option<String>)>| {
        if let Some((row, was)) = slot {
            out.rows.push(row);
            out.was.push(was);
        }
    };
    let mut runs = runs.iter().peekable();
    let mut index = 0;
    while index < items.len() {
        let Some(run) = index
            .checked_sub(offset)
            .and_then(|item| runs.next_if(|run| run.start == item))
        else {
            push(&mut out, items[index].take());
            index += 1;
            continue;
        };
        let folded = !unfolded.contains(&run.key);
        let mut row = steps_row(run, folded);
        let mut done = Vec::new();
        for &item in &run.done {
            let Some((step, was)) = items[offset + item].take() else {
                continue;
            };
            if folded {
                row.time_label = row.time_label.or(step.time_label);
                row.unread_rule |= step.unread_rule;
            } else {
                done.push((step, was));
            }
        }
        push(&mut out, Some((row, None)));
        for slot in done {
            push(&mut out, Some(slot));
        }
        for &item in &run.live {
            push(&mut out, items[offset + item].take());
        }
        index = offset + run.end;
    }
    out
}

/// The `Steps` row of `run`, `folded` or not; its time and "new" rule are
/// its folded steps', set as they are laid out.
fn steps_row(run: &steps::Run, folded: bool) -> TimelineRow {
    let (text, steps_label) = if folded {
        (run.summary.clone(), Some(run.count_label()))
    } else {
        (run.hide_label(), None)
    };
    TimelineRow {
        key: steps_key(run.key),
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
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::path::Path;

    use chrono::{TimeZone, Utc};
    use skywave_core::{CallId, ContextId, Entry, TimelineItem, ToolKind, ToolOutcome, ToolView};

    use super::*;
    use crate::timeline::tests::{agent, session};
    use crate::timeline::{BlobHeads, RuleCandidates, rows};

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
        let rows = rows(
            view,
            &HashSet::new(),
            &mut BlobHeads::default(),
            &mut RuleCandidates::default(),
            Path::new("/data"),
            0,
        );
        fold(view, rows, unfolded).rows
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
                ("s:4", None, false),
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

    #[test]
    fn a_live_step_follows_the_steps_row_and_its_finished_steps() {
        let view = session(vec![
            agent(1, 0, "A"),
            tool(2, 1, "make.log", true),
            tool(3, 1, "a.txt", false),
        ]);
        let keys = |rows: Vec<TimelineRow>| rows.into_iter().map(|r| r.key).collect::<Vec<_>>();
        assert_eq!(keys(folded(&view, &HashSet::new())), ["s:1", "g:2", "s:2"]);
        assert_eq!(
            keys(folded(&view, &HashSet::from([Seq(2)]))),
            ["s:1", "g:2", "s:3", "s:2"]
        );
    }
}

//! The legacy timeline: one row per item, in item order, each placed
//! against the item before it. The Chat tab no longer shows it (its list
//! is [`chat`](crate::chat), as the v2 mockup lays it out); it is kept, as
//! it was, until the new list has settled. Each item's own row is
//! [`item_row`](crate::item_row)'s, which both lists share.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the legacy list, kept as it was while the Chat tab's settles"
    )
)]

use std::collections::HashSet;
use std::path::Path;

use skywave_present::sections::starts_turn;
use skywave_replica::{Seq, SessionView, TimelineItem};

use crate::item_row::{
    BlobHeads, Rows, RuleCandidates, creating_row, is_expanded, logged_at, replaced, row,
};

/// Every row of `view`'s timeline at `wall_ms`, the items whose seq is in
/// `expanded` expanded. `data_dir` is where a queued message's images are.
pub fn rows(
    view: &SessionView,
    expanded: &HashSet<Seq>,
    heads: &mut BlobHeads,
    candidates: &mut RuleCandidates,
    data_dir: &Path,
    wall_ms: i64,
) -> Rows {
    let rule = rule_index(view);
    let mut minute: Option<String> = None;
    let mut out = Rows::default();
    if let Some(pending) = &view.creating {
        out.push(creating_row(pending), None);
    }
    for (index, item) in view.timeline.iter().enumerate() {
        let time_label = logged_at(item).and_then(|at| {
            let this = at.format("%Y-%m-%d %H:%M").to_string();
            (minute.as_ref() != Some(&this)).then(|| {
                minute = Some(this);
                at.format("%H:%M").to_string()
            })
        });
        let open = is_expanded(item, expanded);
        let mut row = row(item, view.id, open, heads, candidates, data_dir, wall_ms);
        row.time_label = time_label;
        row.unread_rule = rule == Some(index);
        row.turn_start = !row.unread_rule && index > 0 && starts_turn(item);
        out.push(row, replaced(item));
    }
    out
}

/// The timeline index the "new" rule goes above: the first logged item at
/// or after [`SessionView::unread_from`].
fn rule_index(view: &SessionView) -> Option<usize> {
    let from = view.unread_from?;
    view.timeline
        .iter()
        .position(|item| matches!(item, TimelineItem::Logged { seq, .. } if *seq >= from))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::CommandId;

    use super::*;
    use crate::item_row::tests::{agent, logged_message, session};

    fn rows_of(view: &SessionView) -> Rows {
        rows(
            view,
            &HashSet::new(),
            &mut BlobHeads::default(),
            &mut RuleCandidates::default(),
            Path::new("/data"),
            0,
        )
    }

    #[test]
    fn the_time_shows_when_the_minute_changes() {
        let view = session(vec![agent(1, 0, "A"), agent(2, 0, "B"), agent(3, 1, "C")]);
        let labels: Vec<_> = rows_of(&view)
            .rows
            .iter()
            .map(|r| r.time_label.clone())
            .collect();
        assert_eq!(
            labels,
            [Some("12:00".to_owned()), None, Some("12:01".to_owned())]
        );
    }

    #[test]
    fn the_unread_rule_stands_in_for_the_turn_separator() {
        let mut view = session(vec![
            agent(1, 0, "A"),
            logged_message(2, CommandId::new(), "go"),
            agent(3, 0, "B"),
            logged_message(4, CommandId::new(), "again"),
        ]);
        view.unread_from = Some(Seq(2));
        let facts: Vec<_> = rows_of(&view)
            .rows
            .iter()
            .map(|r| (r.unread_rule, r.turn_start))
            .collect();
        assert_eq!(
            facts,
            [(false, false), (true, false), (false, false), (false, true)]
        );
    }
}

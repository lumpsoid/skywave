//! What the head holds of the rows and their search, and the update that
//! takes it to the page's latest: the timeline's diffs (D72). Decoding and
//! comparing the whole list on every event grew with the session; an update
//! carries only the rows that changed.

use super::model::{TimelineRow, TimelineSearchScreen};

/// The rows the head holds from `at` on, `removed` of them, replaced by
/// `inserted`. Positions count in the list as the splices before it in the
/// same update left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Splice {
    pub at: usize,
    pub removed: usize,
    pub inserted: Vec<TimelineRow>,
}

/// The search as an update gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchUpdate {
    /// As the head holds it.
    Same,
    /// In place of what the head holds; `None` once no search is open.
    Shown(Option<TimelineSearchScreen>),
}

/// What the head is sent of the rows and their search, numbered: a patch
/// applies only to the rows of its `base`.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowsUpdate {
    /// Every row, in place of what the head holds.
    Reset {
        rev: u32,
        rows: Vec<TimelineRow>,
        search: Option<TimelineSearchScreen>,
    },
    /// The rows of `base`, changed by `splices` in order, are those of `rev`.
    Patch {
        base: u32,
        rev: u32,
        splices: Vec<Splice>,
        search: SearchUpdate,
    },
}

/// What the head holds of the rows, as the last update left it.
#[derive(Debug, Default)]
pub(crate) struct RowsSent {
    /// The last number given; every update takes the next.
    rev: u32,
    held: Option<Held>,
}

#[derive(Debug)]
struct Held {
    rev: u32,
    rows: Vec<TimelineRow>,
    search: Option<TimelineSearchScreen>,
}

impl RowsSent {
    /// Forgets what the head holds: its next update is a reset. For an
    /// `Open`, where the page that opens holds nothing yet.
    pub(crate) fn forget(&mut self) {
        self.held = None;
    }

    /// The update that takes the head from what it holds to `rows` and
    /// `search`, then holds those: a reset while it holds nothing, else a
    /// patch; `None` when they are what it holds.
    pub(crate) fn update(
        &mut self,
        rows: Vec<TimelineRow>,
        search: Option<TimelineSearchScreen>,
    ) -> Option<RowsUpdate> {
        let rev = self.rev.wrapping_add(1);
        let update = match &self.held {
            None => RowsUpdate::Reset {
                rev,
                rows: rows.clone(),
                search: search.clone(),
            },
            Some(held) => {
                let splices = splices(&held.rows, &rows);
                let search = if held.search == search {
                    SearchUpdate::Same
                } else {
                    SearchUpdate::Shown(search.clone())
                };
                if splices.is_empty() && search == SearchUpdate::Same {
                    return None;
                }
                RowsUpdate::Patch {
                    base: held.rev,
                    rev,
                    splices,
                    search,
                }
            }
        };
        self.rev = rev;
        self.held = Some(Held { rev, rows, search });
        Some(update)
    }
}

/// The splices that turn `old` into `new`: none when they are equal. The rows
/// both start and end with stay; between them, a stretch as long in both
/// changes row by row, one splice per run of changed rows (a row that moved
/// its "new" rule, a label that changed), and any other stretch is one splice.
pub(crate) fn splices(old: &[TimelineRow], new: &[TimelineRow]) -> Vec<Splice> {
    let start = old
        .iter()
        .zip(new)
        .take_while(|(old, new)| old == new)
        .count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let (old, new) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    if old.is_empty() && new.is_empty() {
        return Vec::new();
    }
    if old.len() != new.len() {
        return vec![Splice {
            at: start,
            removed: old.len(),
            inserted: new.to_vec(),
        }];
    }
    let mut out: Vec<Splice> = Vec::new();
    for (index, (old, new)) in old.iter().zip(new).enumerate() {
        if old == new {
            continue;
        }
        let at = start + index;
        match out.last_mut() {
            Some(last) if last.at + last.removed == at => {
                last.removed += 1;
                last.inserted.push(new.clone());
            }
            Some(_) | None => out.push(Splice {
                at,
                removed: 1,
                inserted: vec![new.clone()],
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use skywave_present::sections::ItemKey;
    use skywave_replica::Seq;

    use super::*;
    use crate::pages::session::timeline::model::{RowKey, RowKind, RowOffers};

    fn row(seq: u64, text: &str) -> TimelineRow {
        TimelineRow {
            key: RowKey::Item(ItemKey::Logged(Seq(seq))),
            kind: RowKind::AgentMessage,
            author: None,
            own: false,
            text: text.to_owned(),
            markdown: Vec::new(),
            readable: false,
            reader_section: None,
            mark: None,
            time_label: None,
            at_ms: None,
            turn_start: false,
            unread_rule: false,
            selectable: true,
            expandable: false,
            expanded: false,
            outgoing: None,
            delivery_label: None,
            offers: RowOffers::default(),
            command_id: None,
            tool: None,
            sections: Vec::new(),
            blob_target: None,
            images: Vec::new(),
            files: Vec::new(),
            can_resend_replacing: false,
            steps_label: None,
            steps_state: None,
        }
    }

    fn rows(texts: &[&str]) -> Vec<TimelineRow> {
        (0u64..)
            .zip(texts)
            .map(|(seq, text)| row(seq, text))
            .collect()
    }

    /// What the head holds once it applies `splices` to `old`.
    fn applied(old: &[TimelineRow], splices: &[Splice]) -> Vec<TimelineRow> {
        let mut rows = old.to_vec();
        for splice in splices {
            rows.splice(
                splice.at..splice.at + splice.removed,
                splice.inserted.iter().cloned(),
            );
        }
        rows
    }

    fn search(query: &str) -> TimelineSearchScreen {
        TimelineSearchScreen {
            query: query.to_owned(),
            count_label: "no matches".to_owned(),
            wrapped: false,
            partial_label: None,
            current: None,
            current_line: None,
            hits: Vec::new(),
        }
    }

    #[test]
    fn equal_rows_take_no_splice() {
        let old = rows(&["a", "b"]);
        assert_eq!(splices(&old, &old), []);
        assert_eq!(splices(&[], &[]), []);
    }

    #[test]
    fn a_new_row_at_the_end_is_one_splice_of_it() {
        let old = rows(&["a", "b"]);
        let new = rows(&["a", "b", "c"]);
        let splices = splices(&old, &new);
        assert_eq!(
            splices,
            [Splice {
                at: 2,
                removed: 0,
                inserted: vec![row(2, "c")],
            }]
        );
        assert_eq!(applied(&old, &splices), new);
    }

    #[test]
    fn the_newest_row_changed_is_one_splice_of_it() {
        let old = rows(&["a", "b", "c"]);
        let new = rows(&["a", "b", "c, more"]);
        let splices = splices(&old, &new);
        assert_eq!(
            splices,
            [Splice {
                at: 2,
                removed: 1,
                inserted: vec![row(2, "c, more")],
            }]
        );
        assert_eq!(applied(&old, &splices), new);
    }

    #[test]
    fn rows_changed_apart_in_place_are_a_splice_each() {
        let old = rows(&["a", "b", "c", "d", "e"]);
        let new = rows(&["a", "B", "C", "d", "E"]);
        let splices = splices(&old, &new);
        assert_eq!(
            splices,
            [
                Splice {
                    at: 1,
                    removed: 2,
                    inserted: vec![row(1, "B"), row(2, "C")],
                },
                Splice {
                    at: 4,
                    removed: 1,
                    inserted: vec![row(4, "E")],
                },
            ]
        );
        assert_eq!(applied(&old, &splices), new);
    }

    #[test]
    fn rows_inserted_in_the_middle_are_one_splice() {
        let old = rows(&["a", "d"]);
        let mut new = old.clone();
        new.splice(1..1, [row(7, "b"), row(8, "c")]);
        let splices = splices(&old, &new);
        assert_eq!(
            splices,
            [Splice {
                at: 1,
                removed: 0,
                inserted: vec![row(7, "b"), row(8, "c")],
            }]
        );
        assert_eq!(applied(&old, &splices), new);
    }

    #[test]
    fn rows_removed_and_changed_around_them_are_one_splice() {
        let old = rows(&["a", "b", "c", "d"]);
        let new = vec![row(0, "a"), row(2, "C"), row(3, "d")];
        let splices = splices(&old, &new);
        assert_eq!(
            splices,
            [Splice {
                at: 1,
                removed: 2,
                inserted: vec![row(2, "C")],
            }]
        );
        assert_eq!(applied(&old, &splices), new);
    }

    #[test]
    fn every_row_replaced_is_one_splice_of_them_all() {
        let old = rows(&["a", "b"]);
        let new = vec![row(5, "x"), row(6, "y"), row(7, "z")];
        let splices = splices(&old, &new);
        assert_eq!(applied(&old, &splices), new);
        assert_eq!(splices.len(), 1);
    }

    #[test]
    fn the_first_update_resets_and_the_next_patches_what_it_sent() {
        let mut sent = RowsSent::default();
        let first = sent.update(rows(&["a"]), None);
        assert_eq!(
            first,
            Some(RowsUpdate::Reset {
                rev: 1,
                rows: rows(&["a"]),
                search: None,
            })
        );
        let next = sent.update(rows(&["a", "b"]), None);
        assert_eq!(
            next,
            Some(RowsUpdate::Patch {
                base: 1,
                rev: 2,
                splices: vec![Splice {
                    at: 1,
                    removed: 0,
                    inserted: vec![row(1, "b")],
                }],
                search: SearchUpdate::Same,
            })
        );
    }

    #[test]
    fn rows_and_search_as_held_send_nothing() {
        let mut sent = RowsSent::default();
        let _ = sent.update(rows(&["a"]), Some(search("x")));
        assert_eq!(sent.update(rows(&["a"]), Some(search("x"))), None);
        // Nothing sent takes no number.
        let next = sent.update(rows(&["a"]), None);
        assert_eq!(
            next,
            Some(RowsUpdate::Patch {
                base: 1,
                rev: 2,
                splices: Vec::new(),
                search: SearchUpdate::Shown(None),
            })
        );
    }

    #[test]
    fn a_changed_search_alone_is_a_patch_with_no_splice() {
        let mut sent = RowsSent::default();
        let _ = sent.update(rows(&["a"]), None);
        assert_eq!(
            sent.update(rows(&["a"]), Some(search("x"))),
            Some(RowsUpdate::Patch {
                base: 1,
                rev: 2,
                splices: Vec::new(),
                search: SearchUpdate::Shown(Some(search("x"))),
            })
        );
    }

    #[test]
    fn after_forget_the_next_update_resets_with_a_new_number() {
        let mut sent = RowsSent::default();
        let _ = sent.update(rows(&["a"]), None);
        sent.forget();
        assert_eq!(
            sent.update(rows(&["a"]), None),
            Some(RowsUpdate::Reset {
                rev: 2,
                rows: rows(&["a"]),
                search: None,
            })
        );
    }
}

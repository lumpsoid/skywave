//! The ticked sessions: what may be done to them at once, and what is asked
//! before what can't be undone.

use std::collections::HashSet;

use skywave_present::storage::{Grouping, Row, SessionFacts, rows};
use skywave_present::text::clean_line;
use skywave_replica::{Action, SessionId, StorageView};

use super::{StoragePageError, wording};

/// The ticked sessions. Each action names the ones it may be done to: an
/// intent sends those back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub count: usize,
    /// Those not archived yet; empty when all are.
    pub archive: Vec<SessionId>,
    /// Removing from this device; `None` when none may be.
    pub remove: Option<Question>,
    /// Deleting on the server and every device; `None` when none may be.
    pub delete_everywhere: Option<Question>,
}

/// What is asked before `sessions` are lost for good.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub sessions: Vec<SessionId>,
    /// What is lost and where, the sessions one per line, and how many of
    /// those ticked stay.
    pub text: String,
}

/// One thing done to several sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Bulk {
    Archive,
    /// From this device.
    Remove,
    DeleteEverywhere,
}

impl Bulk {
    /// Whether it may be done to the session now.
    pub(super) fn allows(self, facts: &SessionFacts) -> bool {
        match self {
            Bulk::Archive => facts.here && !facts.archived,
            Bulk::Remove => facts.deletable,
            Bulk::DeleteEverywhere => facts.deletable_everywhere,
        }
    }

    /// The changes that do it to `sessions`, in order: one for each, but a
    /// single one that removes them all, or none.
    pub(super) fn changes(self, sessions: &[&Listed]) -> Vec<Change> {
        let each = |action: fn(SessionId) -> Action, failure: fn(String) -> StoragePageError| {
            sessions
                .iter()
                .map(|(row, facts)| Change {
                    sessions: vec![facts.session],
                    action: action(facts.session),
                    failure: failure(clean_line(&row.label)),
                })
                .collect()
        };
        match self {
            Bulk::Archive => each(
                |session_id| Action::SetSessionArchived {
                    session_id,
                    archived: true,
                },
                |title| StoragePageError::NotArchived { title },
            ),
            Bulk::Remove if sessions.is_empty() => Vec::new(),
            Bulk::Remove => vec![Change {
                sessions: ids(sessions),
                action: Action::DeleteSessionsLocally {
                    session_ids: ids(sessions),
                },
                failure: StoragePageError::NoneRemoved,
            }],
            Bulk::DeleteEverywhere => each(
                |session_id| Action::DeleteSessionEverywhere { session_id },
                |title| StoragePageError::NotDeleted { title },
            ),
        }
    }
}

/// One change of a [`Bulk`]: stored whole, or not at all.
pub(super) struct Change {
    pub(super) sessions: Vec<SessionId>,
    pub(super) action: Action,
    /// That it could not be stored.
    pub(super) failure: StoragePageError,
}

/// One session's row, with what it stands for.
pub(super) type Listed = (Row, SessionFacts);

impl Selection {
    /// What may be done to the `ticked` sessions; `None` with none ticked.
    pub(super) fn of(view: &StorageView, ticked: &HashSet<SessionId>) -> Option<Selection> {
        if ticked.is_empty() {
            return None;
        }
        let listed = sessions_of(view);
        let picked = |bulk: Bulk| -> Vec<&Listed> {
            listed
                .iter()
                .filter(|(_, facts)| ticked.contains(&facts.session) && bulk.allows(facts))
                .collect()
        };
        let question = |bulk: Bulk, text: fn(&[&Listed], usize) -> String| {
            let picked = picked(bulk);
            (!picked.is_empty()).then(|| Question {
                sessions: ids(&picked),
                text: text(&picked, ticked.len() - picked.len()),
            })
        };
        Some(Selection {
            count: ticked.len(),
            archive: ids(&picked(Bulk::Archive)),
            remove: question(Bulk::Remove, wording::remove_question),
            delete_everywhere: question(Bulk::DeleteEverywhere, wording::delete_question),
        })
    }
}

fn ids(picked: &[&Listed]) -> Vec<SessionId> {
    picked.iter().map(|(_, facts)| facts.session).collect()
}

/// The sessions' list, whichever one shows.
pub(super) fn sessions_of(view: &StorageView) -> Vec<Listed> {
    rows(view, Grouping::Sessions)
        .into_iter()
        .filter_map(|row| {
            let facts = row.session.clone()?;
            Some((row, facts))
        })
        .collect()
}

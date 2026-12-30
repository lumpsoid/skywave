//! The ticked sessions: what may be done to them at once, and what is asked
//! before what can't be undone.

use std::collections::HashSet;

use skywave_present::storage::{Grouping, Row, SessionFacts, rows};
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

    pub(super) fn action(self, session_id: SessionId) -> Action {
        match self {
            Bulk::Archive => Action::SetSessionArchived {
                session_id,
                archived: true,
            },
            Bulk::Remove => Action::DeleteSessionsLocally {
                session_ids: vec![session_id],
            },
            Bulk::DeleteEverywhere => Action::DeleteSessionEverywhere { session_id },
        }
    }

    /// That it could not be stored for the session called `title`.
    pub(super) fn failure(self, title: String) -> StoragePageError {
        match self {
            Bulk::Archive => StoragePageError::NotArchived { title },
            Bulk::Remove => StoragePageError::NotRemoved { title },
            Bulk::DeleteEverywhere => StoragePageError::NotDeleted { title },
        }
    }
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

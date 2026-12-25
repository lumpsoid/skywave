//! A search over the sessions, one session a step, run by the thread that
//! owns the core ([`Core::search`](crate::Core::search)). What matches, and
//! which hits are kept, is [`engine::search`](crate::engine::search)'s.

use std::collections::{HashMap, VecDeque};

use crate::blobs::searched_text;
use crate::engine::search::{
    BlobText, Gathering, Query, SearchTarget, SessionsFound, find_in_timeline,
};
use crate::store::StoreError;
use crate::view::{BlobId, SessionId, TimelineItem};

/// A search over the sessions under way, taken a session at a time
/// ([`Core::search_step`](crate::Core::search_step)), so its holder answers
/// what else it is asked between two steps. Each step reads the replica as it
/// is then, so what it finds is no snapshot of one moment.
#[derive(Debug)]
pub struct SessionSearch {
    query: Query,
    /// The sessions still to search, in the session list's order.
    targets: VecDeque<SearchTarget>,
    gathering: Gathering,
}

/// What a [`Core::search_step`](crate::Core::search_step) left to do.
#[must_use]
#[derive(Debug, Clone, PartialEq)]
pub enum SearchStep {
    /// Call it again.
    More,
    /// The search is over: every session's items `query` matches, and the
    /// sessions whose name or workdir it matches (see [`SessionsFound`]).
    Done(SessionsFound),
}

impl SessionSearch {
    /// A search for `query` through `targets`. An empty query searches
    /// nothing: its first step is the last.
    pub(crate) fn new(query: Query, targets: Vec<SearchTarget>) -> SessionSearch {
        let targets = if query.is_empty() {
            VecDeque::new()
        } else {
            targets.into()
        };
        SessionSearch {
            query,
            targets,
            gathering: Gathering::default(),
        }
    }

    /// Searches the next session, its timeline read through `timeline`, and
    /// its downloaded outputs' heads after that. A session that can't be read
    /// is skipped with a warning. A step after [`SearchStep::Done`] is
    /// `Done` with nothing found.
    pub(crate) fn step(
        &mut self,
        timeline: impl FnOnce(SessionId) -> Result<Vec<TimelineItem>, StoreError>,
    ) -> SearchStep {
        if let Some(target) = self.targets.pop_front()
            && self.gathering.take_session(&target, &self.query)
        {
            match timeline(target.id) {
                Ok(timeline) => {
                    let mut texts: HashMap<BlobId, BlobText> = HashMap::new();
                    let found = find_in_timeline(&timeline, &self.query, &mut |blob| {
                        let text = searched_text(blob)?;
                        texts.insert(blob.id, text.clone());
                        Some(text)
                    });
                    self.gathering
                        .take_items(&target, &timeline, &found, &self.query, &texts);
                }
                Err(error) => {
                    tracing::warn!(session = %target.id.0, %error, "a session was not searched");
                }
            }
        }
        if self.targets.is_empty() {
            SearchStep::Done(std::mem::take(&mut self.gathering).finish())
        } else {
            SearchStep::More
        }
    }
}

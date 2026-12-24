//! Running a search over the sessions, off the replica owner's thread.
//! What matches is [`engine::search`](crate::engine::search)'s.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Weak};

use crate::blobs::searched_text;
use crate::client::{Shared, State, lock};
use crate::engine::search::{
    BlobText, Query, SEARCH_HITS_MAX, SessionHit, SessionsFound, find, item_hit,
};
use crate::store::StoreError;
use crate::view::{BlobId, SessionId};

/// Searches the sessions of the core it came from ([`Core::searcher`]), on any
/// thread. It holds the core weakly, and its state only while one session's
/// timeline is built: matching and reading downloaded outputs happen outside
/// the lock, so what is written meanwhile gets its turn. What it finds is thus
/// no snapshot of one moment.
///
/// [`Core::searcher`]: crate::Core::searcher
#[derive(Clone)]
pub struct Searcher(Weak<Shared>);

impl fmt::Debug for Searcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Searcher").finish_non_exhaustive()
    }
}

impl Searcher {
    pub(crate) fn new(shared: &Arc<Shared>) -> Searcher {
        Searcher(Arc::downgrade(shared))
    }

    /// Every session's items `query` matches, or only `scope`'s, and the
    /// sessions whose name or workdir it matches (see [`SessionsFound`]).
    /// Blocks: a long history takes a while. Fails with
    /// [`StoreError::Closed`] once the core is closed.
    pub fn search(
        &self,
        query: &Query,
        scope: Option<SessionId>,
    ) -> Result<SessionsFound, StoreError> {
        if query.is_empty() {
            return Ok(SessionsFound::default());
        }
        let targets = self.with_state(|state| state.model.search_targets(scope))?;
        let mut found = SessionsFound::default();
        let mut items: Vec<SessionHit> = Vec::new();
        for target in targets {
            let workdir_matches = target
                .workdir
                .as_deref()
                .is_some_and(|workdir| query.matches(workdir));
            // An unnamed session's title is its first prompt, already an item hit.
            if (target.named && query.matches(&target.title)) || workdir_matches {
                found.hits.push(SessionHit {
                    session: target.id,
                    title: target.title.clone(),
                    workdir: target.workdir.clone(),
                    last_activity: target.last_activity,
                    item: None,
                });
            }
            if items.len() >= SEARCH_HITS_MAX {
                found.more = true;
                continue;
            }
            let timeline = self.with_state(|state| {
                let events = state.store.session_events(target.id)?;
                Ok::<_, StoreError>(state.model.search_timeline(target.id, &events))
            })?;
            let timeline = match timeline {
                Ok(timeline) => timeline,
                Err(error) => {
                    tracing::warn!(session = %target.id.0, %error, "a session was not searched");
                    continue;
                }
            };
            let mut texts: HashMap<BlobId, BlobText> = HashMap::new();
            let result = find(&timeline, query, &mut |blob| {
                let text = searched_text(blob)?;
                texts.insert(blob.id, text.clone());
                Some(text)
            });
            found.not_downloaded += result.not_downloaded;
            found.cut += result.cut;
            // Newest first, so the cap keeps each session's newest hits.
            for hit in result.hits.iter().rev() {
                if items.len() >= SEARCH_HITS_MAX {
                    found.more = true;
                    break;
                }
                if let Some(item) = item_hit(&timeline[hit.index], hit, query, &texts) {
                    items.push(SessionHit {
                        session: target.id,
                        title: target.title.clone(),
                        workdir: target.workdir.clone(),
                        last_activity: target.last_activity,
                        item: Some(item),
                    });
                }
            }
        }
        items.sort_by_key(|hit| Reverse(hit.item.as_ref().map(|item| item.at)));
        found.hits.extend(items);
        Ok(found)
    }

    /// Runs `read` with the state locked for it alone.
    fn with_state<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, StoreError> {
        let shared = self.0.upgrade().ok_or(StoreError::Closed)?;
        let state = lock(&shared.state);
        Ok(read(&state))
    }
}

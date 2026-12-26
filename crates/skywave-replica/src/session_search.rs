//! A search over the sessions, a step at a time, run by the thread that
//! owns the core ([`Core::search`](crate::Core::search)). What matches, and
//! which hits are kept, is [`engine::search`](crate::engine::search)'s.

use std::collections::{HashMap, VecDeque};

use crate::blobs::searched_text;
use crate::engine::search::{
    BlobText, Gathering, Query, SEARCH_STEP_HEAD_BYTES, ScanStep, SearchTarget, SessionsFound,
    TimelineScan,
};
use crate::store::StoreError;
use crate::view::{BlobId, SessionId, TimelineItem};

/// A search over the sessions under way, taken a step at a time
/// ([`Core::search_step`](crate::Core::search_step)), so its holder answers
/// what else it is asked between two steps. A step searches one session, but
/// stops once it has read a few MiB of downloaded outputs
/// ([`SEARCH_STEP_HEAD_BYTES`]), and the steps after it
/// go on in the same timeline. Each step reads the replica as it is then, so
/// what it finds is no snapshot of one moment; a session searched over
/// several steps is searched as its first step built its timeline.
#[derive(Debug)]
pub struct SessionSearch {
    query: Query,
    /// The sessions still to search, in the session list's order.
    targets: VecDeque<SearchTarget>,
    /// The session a step left partly searched.
    scanning: Option<Scanning>,
    gathering: Gathering,
}

/// A session being searched over several steps: its timeline as the first
/// of them built it, how far through it the search is, and the heads read.
#[derive(Debug)]
struct Scanning {
    target: SearchTarget,
    timeline: Vec<TimelineItem>,
    scan: TimelineScan,
    texts: HashMap<BlobId, BlobText>,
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
            scanning: None,
            gathering: Gathering::default(),
        }
    }

    /// Searches on in the session the last step left partly searched, or
    /// else in the next session, its timeline read through `timeline`, and
    /// stops once it has read [`SEARCH_STEP_HEAD_BYTES`] of downloaded heads.
    /// A session that can't be read is skipped with a warning. A step after
    /// [`SearchStep::Done`] is `Done` with nothing found.
    pub(crate) fn step(
        &mut self,
        timeline: impl FnOnce(SessionId) -> Result<Vec<TimelineItem>, StoreError>,
    ) -> SearchStep {
        let scanning = match self.scanning.take() {
            Some(scanning) => Some(scanning),
            None => self.next_session(timeline),
        };
        if let Some(mut scanning) = scanning {
            let Scanning {
                target,
                timeline,
                scan,
                texts,
            } = &mut scanning;
            let step = scan.advance(timeline, &self.query, SEARCH_STEP_HEAD_BYTES, &mut |blob| {
                let text = searched_text(blob)?;
                texts.insert(blob.id, text.clone());
                Some(text)
            });
            match step {
                ScanStep::More => self.scanning = Some(scanning),
                ScanStep::Done => {
                    self.gathering
                        .take_items(target, timeline, scan.found(), &self.query, texts);
                }
            }
        }
        if self.scanning.is_none() && self.targets.is_empty() {
            SearchStep::Done(std::mem::take(&mut self.gathering).finish())
        } else {
            SearchStep::More
        }
    }

    /// The next session whose items are still wanted, its timeline read
    /// through `timeline`; `None` when there is none, or when it can't be
    /// read.
    fn next_session(
        &mut self,
        timeline: impl FnOnce(SessionId) -> Result<Vec<TimelineItem>, StoreError>,
    ) -> Option<Scanning> {
        let target = self.targets.pop_front()?;
        if !self.gathering.take_session(&target, &self.query) {
            return None;
        }
        match timeline(target.id) {
            Ok(timeline) => Some(Scanning {
                target,
                timeline,
                scan: TimelineScan::default(),
                texts: HashMap::new(),
            }),
            Err(error) => {
                tracing::warn!(session = %target.id.0, %error, "a session was not searched");
                None
            }
        }
    }
}

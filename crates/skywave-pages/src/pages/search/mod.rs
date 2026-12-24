//! The search page: a query over every session, or over the one the page was
//! opened from.
//!
//! The page keeps the query, the scope and the last answer; the engine runs
//! each search, as it reads whole histories. What matches is
//! [`skywave_replica::engine::search`]'s.

use std::ops::Range;

use chrono::{DateTime, Local, Utc};
use skywave_present::format::activity_label;
use skywave_present::search_hits;
use skywave_present::text::clean_line;
use skywave_replica::engine::search::{SessionHit, SessionsFound};
use skywave_replica::{Core, Query, Request, Seq, SessionId};

/// What the search page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchScreen {
    /// The one session searched; `None` when all are.
    pub scope: Option<Scope>,
    /// The query as last typed.
    pub query: String,
    /// How the search went: `searching…`, `3 matches · 2 outputs not
    /// downloaded`, or why it failed. `None` without a query.
    pub status: Option<String>,
    /// The query `hits` answer: it lags `query` until the next answer.
    pub found_query: String,
    /// Sessions first, then items, newest first.
    pub hits: Vec<Hit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub session: SessionId,
    pub title: String,
}

/// A session, or an item of one, that the query matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub session: SessionId,
    /// The item; `None` when the session itself matches.
    pub at: Option<Seq>,
    pub title: String,
    /// `Prompt`, `Bash output`, `Session`, ….
    pub kind: String,
    pub time: String,
    pub snippet: String,
    /// Where the query matches in `snippet`, in bytes.
    pub matched: Vec<Range<usize>>,
}

/// The shared modules a search operation uses, lent for one call.
#[derive(Clone, Copy)]
pub struct SearchModules<'a> {
    pub core: &'a Core,
}

/// The search page.
#[derive(Debug, Default)]
pub struct SearchPage {
    /// Kept over a close: the page opens again with it.
    query: String,
    /// Id of the latest search asked for. Kept over a close and never reused,
    /// so a late answer fits no later page.
    last_req: u64,
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open(Box<Opened>),
}

#[derive(Debug)]
struct Opened {
    /// The `Open` that showed the page; only its own `Close` ends it.
    visit: u32,
    scope: Option<SessionId>,
    /// The search under way.
    asked: Option<u64>,
    /// The last answer in this scope, and the query it is to.
    found: Option<(Query, Result<SessionsFound, String>)>,
    /// The screen last answered with.
    shown: Option<SearchScreen>,
}

impl SearchPage {
    /// Opens the page for `visit` on `scope`, or on every session if there is
    /// none or it is gone, and searches at once. Without a `query` it takes the
    /// one last typed.
    pub fn open(
        &mut self,
        visit: u32,
        scope: Option<SessionId>,
        query: Option<&str>,
        modules: SearchModules<'_>,
        now: i64,
    ) -> SearchScreen {
        if let Some(query) = query {
            self.query = clean_query(query);
        }
        let mut open = Box::new(Opened {
            visit,
            scope: scope.filter(|&id| modules.core.session_title(id).is_some()),
            asked: None,
            found: None,
            shown: None,
        });
        open.ask(&self.query, &mut self.last_req, modules.core);
        let screen = open.answer(&self.query, &mut self.last_req, modules.core, now);
        self.state = State::Open(open);
        screen
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing. The query stays.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open(open) if open.visit == visit) {
            self.state = State::Closed;
        }
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// Searches for `query`, also when it is the one already searched, as the
    /// sessions may have changed. The hits shown stay until the answer; an
    /// empty query drops them. `None` while closed.
    pub fn search(
        &mut self,
        query: &str,
        modules: SearchModules<'_>,
        now: i64,
    ) -> Option<SearchScreen> {
        let State::Open(open) = &mut self.state else {
            return None;
        };
        self.query = clean_query(query);
        open.ask(&self.query, &mut self.last_req, modules.core);
        Some(open.answer(&self.query, &mut self.last_req, modules.core, now))
    }

    /// Drops the scope and searches every session. Without a scope nothing
    /// changes. `None` while closed.
    pub fn search_everywhere(
        &mut self,
        modules: SearchModules<'_>,
        now: i64,
    ) -> Option<SearchScreen> {
        let State::Open(open) = &mut self.state else {
            return None;
        };
        if open.scope.is_some() {
            open.widen(&self.query, &mut self.last_req, modules.core);
        }
        Some(open.answer(&self.query, &mut self.last_req, modules.core, now))
    }

    /// Takes the answer to search `req`; one to an older search changes
    /// nothing. `None` while closed, and when the screen is the one already
    /// shown.
    pub fn searched(
        &mut self,
        req: u64,
        result: Result<SessionsFound, String>,
        modules: SearchModules<'_>,
        now: i64,
    ) -> Option<SearchScreen> {
        if let State::Open(open) = &mut self.state
            && open.asked == Some(req)
        {
            open.asked = None;
            // Typing asks anew, so the search under way is for the query held.
            open.found = Some((Query::new(&self.query), result));
        }
        self.synced(modules, now)
    }

    /// The screen after the replica changed or time passed; `None` while
    /// closed, and when it is the one already shown.
    pub fn synced(&mut self, modules: SearchModules<'_>, now: i64) -> Option<SearchScreen> {
        let State::Open(open) = &mut self.state else {
            return None;
        };
        let before = open.shown.take();
        let next = open.answer(&self.query, &mut self.last_req, modules.core, now);
        (before.as_ref() != Some(&next)).then_some(next)
    }
}

impl Opened {
    /// Asks for `query`'s hits; the answer to an earlier search is no longer
    /// waited for.
    fn ask(&mut self, query: &str, last_req: &mut u64, core: &Core) {
        if query.is_empty() {
            self.asked = None;
            self.found = None;
            return;
        }
        *last_req += 1;
        self.asked = Some(*last_req);
        core.request(Request::Search {
            req: *last_req,
            query: Query::new(query),
            scope: self.scope,
        });
    }

    /// Searches every session from now on. The hits were the old scope's.
    fn widen(&mut self, query: &str, last_req: &mut u64, core: &Core) {
        self.scope = None;
        self.found = None;
        self.ask(query, last_req, core);
    }

    /// The page as the replica now has it, kept as the last answer. A scope
    /// whose session is gone becomes every session.
    fn answer(&mut self, query: &str, last_req: &mut u64, core: &Core, now: i64) -> SearchScreen {
        let scope = self.scope.and_then(|session| {
            core.session_title(session).map(|title| Scope {
                session,
                title: clean_line(&title),
            })
        });
        if scope.is_none() && self.scope.is_some() {
            self.widen(query, last_req, core);
        }
        let now = DateTime::<Utc>::from_timestamp(now, 0).unwrap_or_default();
        let (found_query, hits) = match &self.found {
            Some((query, Ok(found))) => (
                query.as_str().to_owned(),
                found.hits.iter().map(|it| hit(it, query, now)).collect(),
            ),
            Some((_, Err(_))) | None => (String::new(), Vec::new()),
        };
        let screen = SearchScreen {
            scope,
            query: query.to_owned(),
            status: self.status(),
            found_query,
            hits,
        };
        self.shown = Some(screen.clone());
        screen
    }

    fn status(&self) -> Option<String> {
        let found = self.found.as_ref().map(|(_, result)| result.as_ref());
        let went = match (self.asked, found) {
            (Some(_), _) => "searching…".to_owned(),
            (None, Some(Ok(found))) => search_hits::count_label(found),
            (None, Some(Err(error))) => format!("The search failed: {}", clean_line(error)),
            (None, None) => return None,
        };
        let partial = found.and_then(Result::ok).and_then(search_hits::partial);
        Some(match partial {
            Some(partial) => format!("{went} · {partial}"),
            None => went,
        })
    }
}

/// `hit` as a row. Titles and what matched are the server's text.
fn hit(hit: &SessionHit, query: &Query, now: DateTime<Utc>) -> Hit {
    let (snippet, matched) = search_hits::snippet(hit, query);
    let at = hit.item.as_ref().map_or(hit.last_activity, |item| item.at);
    Hit {
        session: hit.session,
        at: hit.item.as_ref().map(|item| item.seq),
        title: clean_line(&hit.title),
        kind: search_hits::kind_label(hit),
        time: activity_label(at, now, &Local),
        snippet,
        matched,
    }
}

/// `query` as one line without control characters, as a pasted one may not be.
fn clean_query(query: &str) -> String {
    query
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

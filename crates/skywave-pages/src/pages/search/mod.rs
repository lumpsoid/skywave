//! The search page: a query over every session, or over the one the page was
//! opened from.
//!
//! The page keeps the query, the scope, the search under way and the last
//! answer. A search reads whole histories, so it runs in steps of one
//! session, or of part of a session's downloaded outputs
//! ([`SearchPage::step`]), whenever the page's holder has nothing else to
//! do. What matches is the replica's
//! ([`SessionSearch`](skywave_replica::SessionSearch)).

use std::fmt;
use std::ops::Range;

use chrono::{DateTime, Local, TimeZone, Utc};
use skywave_present::format::activity_label;
use skywave_present::search_hits;
use skywave_present::text::clean_line;
use skywave_replica::{Core, Query, SearchStep, Seq, SessionId, SessionSearch};
use skywave_replica::{SessionHit, SessionsFound};

/// What the search page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchScreen {
    /// The one session searched; `None` when all are.
    pub scope: Option<Scope>,
    /// The query as last typed.
    pub query: String,
    /// How the search went: `searching…` or `3 matches · 2 outputs not
    /// downloaded`. `None` without a query.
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
#[derive(Debug)]
pub struct SearchPage<Tz = Local> {
    /// Says when a hit happened: the device's own zone, or a test's.
    zone: Tz,
    /// Kept over a close: the page opens again with it.
    query: String,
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
    /// The search under way, for the query held: typing starts another.
    running: Option<SessionSearch>,
    /// The last answer in this scope, and the query it is to.
    found: Option<(Query, SessionsFound)>,
    /// The screen last answered with.
    shown: Option<SearchScreen>,
}

impl<Tz: TimeZone> SearchPage<Tz>
where
    Tz::Offset: fmt::Display,
{
    /// A closed page with no query, which says when hits happened in `zone`.
    pub fn new(zone: Tz) -> Self {
        Self {
            zone,
            query: String::new(),
            state: State::Closed,
        }
    }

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
            running: None,
            found: None,
            shown: None,
        });
        open.start(&self.query, modules.core);
        let screen = open.answer(&self.query, modules.core, now, &self.zone);
        self.state = State::Open(open);
        screen
    }

    /// Closes the page if `visit` is the one it was opened for, dropping the
    /// search under way; a `Close` that comes after the next `Open` changes
    /// nothing. The query stays.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open(open) if open.visit == visit) {
            self.state = State::Closed;
        }
    }

    /// Whether the page is open. A closed page answers nothing, so a caller
    /// that must read the time first asks this before it does: a clock that
    /// can't be read then fails no closed page.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// Whether a search is under way: its holder then takes its next
    /// [`step`](SearchPage::step) once nothing else waits.
    pub fn searching(&self) -> bool {
        matches!(&self.state, State::Open(open) if open.running.is_some())
    }

    /// Searches for `query`, also when it is the one already searched, as the
    /// sessions may have changed; the search under way is dropped. The hits
    /// shown stay until the new search is over; an empty query drops them.
    /// `None` while closed.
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
        open.follow(&self.query, modules.core);
        open.start(&self.query, modules.core);
        Some(open.answer(&self.query, modules.core, now, &self.zone))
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
            open.widen(&self.query, modules.core);
        }
        Some(open.answer(&self.query, modules.core, now, &self.zone))
    }

    /// Takes the next step of the search under way
    /// ([`Core::search_step`]); after the last, its answer replaces the hits.
    /// Nothing while closed or with no search under way. Only the last step
    /// changes the screen, which [`SearchPage::synced`] then answers with.
    pub fn step(&mut self, modules: SearchModules<'_>) {
        let State::Open(open) = &mut self.state else {
            return;
        };
        let Some(search) = &mut open.running else {
            return;
        };
        match modules.core.search_step(search) {
            SearchStep::More => {}
            SearchStep::Done(found) => {
                open.running = None;
                open.found = Some((Query::new(&self.query), found));
            }
        }
    }

    /// Drops the search under way, as the app is closing; what the page
    /// shows stays.
    pub fn stop(&mut self) {
        if let State::Open(open) = &mut self.state {
            open.running = None;
        }
    }

    /// The screen after the replica changed or time passed; `None` while
    /// closed, and when it is the one already shown.
    pub fn synced(&mut self, modules: SearchModules<'_>, now: i64) -> Option<SearchScreen> {
        let State::Open(open) = &mut self.state else {
            return None;
        };
        open.follow(&self.query, modules.core);
        let before = open.shown.take();
        let next = open.answer(&self.query, modules.core, now, &self.zone);
        (before.as_ref() != Some(&next)).then_some(next)
    }
}

impl Opened {
    /// Starts searching for `query`, in place of the search under way.
    fn start(&mut self, query: &str, core: &Core) {
        if query.is_empty() {
            self.running = None;
            self.found = None;
            return;
        }
        self.running = Some(core.search(Query::new(query), self.scope));
    }

    /// Searches every session from now on. The hits were the old scope's.
    fn widen(&mut self, query: &str, core: &Core) {
        self.scope = None;
        self.found = None;
        self.start(query, core);
    }

    /// Follows the replica: a scope whose session is gone becomes every
    /// session, searched anew.
    fn follow(&mut self, query: &str, core: &Core) {
        if self
            .scope
            .is_some_and(|session| core.session_title(session).is_none())
        {
            self.widen(query, core);
        }
    }

    /// The page as the replica now has it, kept as the last answer. Searches
    /// nothing: [`Opened::follow`] first drops a scope whose session is gone.
    fn answer<Tz: TimeZone>(
        &mut self,
        query: &str,
        core: &Core,
        now: i64,
        zone: &Tz,
    ) -> SearchScreen
    where
        Tz::Offset: fmt::Display,
    {
        let scope = self.scope.and_then(|session| {
            core.session_title(session).map(|title| Scope {
                session,
                title: clean_line(&title),
            })
        });
        let now = DateTime::<Utc>::from_timestamp(now, 0).unwrap_or_default();
        let (found_query, hits) = match &self.found {
            Some((query, found)) => (
                query.as_str().to_owned(),
                found
                    .hits
                    .iter()
                    .map(|it| hit(it, query, now, zone))
                    .collect(),
            ),
            None => (String::new(), Vec::new()),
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
        let found = self.found.as_ref().map(|(_, found)| found);
        let went = match (&self.running, found) {
            (Some(_), _) => "searching…".to_owned(),
            (None, Some(found)) => search_hits::count_label(found),
            (None, None) => return None,
        };
        let partial = found.and_then(search_hits::partial);
        Some(match partial {
            Some(partial) => format!("{went} · {partial}"),
            None => went,
        })
    }
}

/// `hit` as a row. Titles and what matched are the server's text.
fn hit<Tz: TimeZone>(hit: &SessionHit, query: &Query, now: DateTime<Utc>, zone: &Tz) -> Hit
where
    Tz::Offset: fmt::Display,
{
    let (snippet, matched) = search_hits::snippet(hit, query);
    let at = hit.item.as_ref().map_or(hit.last_activity, |item| item.at);
    Hit {
        session: hit.session,
        at: hit.item.as_ref().map(|item| item.seq),
        title: clean_line(&hit.title),
        kind: search_hits::kind_label(hit),
        time: activity_label(at, now, zone),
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

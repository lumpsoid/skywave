use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::search::Utf16Range;

/// A search-page intent from Dart, answered with a [`SearchShown`] while the
/// page is open. The hits of a search follow once it has run.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum SearchIntent {
    /// The page is on screen. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this run
    /// of the app. It searches `session_id`'s session, or every session, for
    /// `query`; without one, for the query last typed.
    Open {
        epoch: u32,
        visit: u32,
        session_id: Option<String>,
        query: Option<String>,
    },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Searches for `query`, also when it is the one already searched. Sent
    /// once typing pauses.
    Search { query: String },
    /// Searches every session from now on, not the one the page was opened on.
    SearchEverywhere,
}

/// What the search page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum SearchShown {
    Hits {
        /// The one session searched; `None` when all are.
        scope: Option<SearchScopeView>,
        /// The query as last searched for.
        query: String,
        /// `searching…`, `no matches`, `3 matches · 2 outputs not downloaded`,
        /// or why the search failed. `None` without a query.
        status: Option<String>,
        /// The query `hits` answer, to mark in the session a hit opens: it
        /// lags `query` until the search has run.
        found_query: String,
        /// Sessions first, then items, newest first.
        hits: Vec<SearchHitRow>,
    },
    /// The page keeps what it showed and shows `message` until the user's next
    /// intent.
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SearchScopeView {
    pub session_id: String,
    pub title: String,
}

/// A session, or an item of one, that the query matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SearchHitRow {
    pub session_id: String,
    /// The item's key on its session's timeline; `None` when the session
    /// itself matches.
    pub at: Option<String>,
    pub session_title: String,
    /// `Prompt`, `Bash output`, `Session`, ….
    pub kind_label: String,
    pub time_label: String,
    pub snippet: String,
    /// Where the query matches in `snippet`.
    pub matched: Vec<Utf16Range>,
}

//! Two pages only the tests have, so that the worker is driven through a
//! page, a shared store and a follow before a real page needs each of them.
//! The probe page raises a tally; the echo page shows it, and follows.

#![allow(clippy::panic)]

use skywave_replica::Db;

use super::forward::PageIntent;
use super::{Clock, Out, Shared};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeIntent {
    Open { epoch: u32 },
    Close,
    Add,
    Panic,
}

impl PageIntent for ProbeIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            ProbeIntent::Open { epoch } => Some(*epoch),
            ProbeIntent::Close | ProbeIntent::Add | ProbeIntent::Panic => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ProbeShown {
    Count { count: u32, at: i64 },
    Failed { message: String },
}

#[derive(Debug, Default)]
pub(crate) struct ProbePage {
    open: bool,
}

/// Answers one probe intent. An add counts while the page is closed too, but
/// shows nothing.
pub(crate) fn handle(
    shared: &Shared,
    page: &mut ProbePage,
    intent: ProbeIntent,
    clock: Clock,
) -> Vec<Out> {
    let changed = match intent {
        ProbeIntent::Open { .. } => {
            page.open = true;
            Ok(())
        }
        ProbeIntent::Close => {
            page.open = false;
            Ok(())
        }
        ProbeIntent::Add => raise(&shared.db),
        ProbeIntent::Panic => panic!("a page blew up"),
    };
    if !page.open {
        return Vec::new();
    }
    let shown = changed.and_then(|()| {
        clock.run(|at| tally(&shared.db).map(|count| ProbeShown::Count { count, at }))
    });
    vec![Out::Probe(
        shown.unwrap_or_else(|message| ProbeShown::Failed { message }),
    )]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EchoIntent {
    Open,
    Close,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EchoShown {
    pub(crate) count: u32,
}

#[derive(Debug, Default)]
pub(crate) struct EchoPage {
    open: bool,
}

/// Answers one echo intent.
pub(crate) fn handle_echo(shared: &Shared, page: &mut EchoPage, intent: EchoIntent) -> Vec<Out> {
    page.open = intent == EchoIntent::Open;
    refresh_echo(shared, page).into_iter().collect()
}

/// The echo page's screen as it stands, for a follow; `None` while closed.
pub(crate) fn refresh_echo(shared: &Shared, page: &mut EchoPage) -> Option<Out> {
    let count = page.open.then(|| tally(&shared.db))?.ok()?;
    Some(Out::Echo(EchoShown { count }))
}

/// The table is the connection's own (`TEMP`): another connection to the
/// same file sees none.
const TABLE: &str = "CREATE TEMP TABLE IF NOT EXISTS probe (n INTEGER)";

fn raise(db: &Db) -> Result<(), String> {
    db.lock()
        .execute_batch(&format!("{TABLE}; INSERT INTO probe VALUES (1);"))
        .map_err(|err| err.to_string())
}

/// How often the tally was raised over `db`'s connection.
pub(crate) fn tally(db: &Db) -> Result<u32, String> {
    let conn = db.lock();
    conn.execute_batch(TABLE).map_err(|err| err.to_string())?;
    conn.query_row("SELECT count(*) FROM probe", [], |row| row.get(0))
        .map_err(|err| err.to_string())
}

//! Two pages only the tests have, so that the worker is driven through a
//! page, a shared store and a follow before a real page needs each of them.
//! The probe page raises a tally; the echo page shows it, and follows.

#![allow(clippy::panic)]

use skywave_replica::Db;

use super::forward::PageIntent;
use super::{Clock, Out, Shared};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeIntent {
    Open {
        epoch: u32,
    },
    Close,
    Add,
    Panic,
    /// Panics between two requests: when the worker is next asked what is due.
    PanicWaiting,
}

impl PageIntent for ProbeIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            ProbeIntent::Open { epoch } => Some(*epoch),
            ProbeIntent::Close
            | ProbeIntent::Add
            | ProbeIntent::Panic
            | ProbeIntent::PanicWaiting => None,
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
    panics_waiting: bool,
}

impl ProbePage {
    /// Nothing is ever due here; panics once [`ProbeIntent::PanicWaiting`] came.
    pub(crate) fn next_wake(&self) {
        assert!(!self.panics_waiting, "the wait blew up");
    }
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
        ProbeIntent::Add => raise(&shared.core.db()),
        ProbeIntent::Panic => panic!("a page blew up"),
        ProbeIntent::PanicWaiting => {
            page.panics_waiting = true;
            Ok(())
        }
    };
    if !page.open {
        return Vec::new();
    }
    let shown = changed.and_then(|()| {
        clock.run(|at| tally(&shared.core.db()).map(|count| ProbeShown::Count { count, at }))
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
    let count = page.open.then(|| tally(&shared.core.db()))?.ok()?;
    Some(Out::Echo(EchoShown { count }))
}

/// The tally lives in the replica's settings, under this namespace.
const NAMESPACE: &str = "probe";

fn raise(db: &Db) -> Result<(), String> {
    let next = (tally(db)? + 1).to_string();
    db.put_settings(NAMESPACE, &[("tally", &next)])
        .map_err(|err| err.to_string())
}

/// How often the tally was raised over `db`.
pub(crate) fn tally(db: &Db) -> Result<u32, String> {
    let stored = db.settings(NAMESPACE).map_err(|err| err.to_string())?;
    Ok(stored
        .iter()
        .find_map(|(key, value)| (key == "tally").then(|| value.parse().unwrap_or(0)))
        .unwrap_or(0))
}

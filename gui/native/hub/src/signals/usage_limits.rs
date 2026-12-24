use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

/// A usage-limits-page intent from Dart, answered with a [`UsageLimitsShown`]
/// while the page is open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum UsageLimitsIntent {
    /// The page is on screen: shows the limits last read, and asks for them
    /// when none are stored. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this run
    /// of the app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Ask the agent for its limits again. While they are asked for already,
    /// nothing changes.
    Refresh,
}

/// What the usage limits page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum UsageLimitsShown {
    /// The limits of the account the server's agent runs as. A read that
    /// failed is their status line.
    Limits { limits: LimitsView },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

/// The usage limits as listed, on their page and a session's info page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct LimitsView {
    /// Asking, offline or failed; `None` otherwise.
    pub status_label: Option<String>,
    /// `Read 12 min ago`; `None` without limits to list.
    pub read_label: Option<String>,
    /// In the agent's order.
    pub rows: Vec<LimitRowView>,
    /// Why there is nothing to list; `None` when there are rows.
    pub empty_label: Option<String>,
}

/// One limit of [`LimitsView`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct LimitRowView {
    /// `Session`, `Weekly`, `Weekly · Fable`.
    pub label: String,
    /// `75%`; `None` when the agent did not say.
    pub percent_label: Option<String>,
    /// How full its bar is, 0 to 100; `None` without a percent.
    pub fill_percent: Option<u32>,
    /// The agent warns that this limit is close.
    pub warning: bool,
    /// `resets in 2 h 13 min`; `None` when the agent did not say.
    pub resets_label: Option<String>,
}

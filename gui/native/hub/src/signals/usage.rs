use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

/// A usage-page intent from Dart, answered with a [`UsageShown`] while the
/// page is open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum UsageIntent {
    /// The page is on screen. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this run
    /// of the app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing. What was picked is kept.
    Close { visit: u32 },
    /// Count the days of `span`.
    PickSpan { span: UsageSpanView },
    /// List what was counted by `grouping`.
    PickGrouping { grouping: UsageGroupingView },
}

/// What the usage page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum UsageShown {
    /// Cost and tokens across sessions, from the replica alone.
    Usage {
        /// The days counted; `PickSpan` picks them.
        span: UsageSpanView,
        /// What the rows are; `PickGrouping` picks it.
        grouping: UsageGroupingView,
        /// Every turn in the span.
        total: UsageRowView,
        /// Newest day first, else costliest first.
        rows: Vec<UsageRowView>,
        /// What an empty span says; `None` when it has rows.
        empty_label: Option<String>,
        /// What the totals leave out: sessions deleted from this device.
        note: String,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum UsageSpanView {
    Today,
    Week,
    Month,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum UsageGroupingView {
    Day,
    Session,
    Workdir,
    Model,
}

/// One line of the usage page: a day, session, directory or model, or the
/// total.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct UsageRowView {
    /// `2026-11-02 Mon`, a session's title, a directory, a model, `Total`.
    pub label: String,
    /// A session row whose session is archived.
    pub archived: bool,
    /// `$1.27`, `$1.27 + 2 unpriced`, `cost unknown`.
    pub cost_label: String,
    /// `3.1k in · 812 out`, `tokens unknown`.
    pub tokens_label: String,
    /// `7 turns`.
    pub turns_label: String,
}

use rinf::{DartSignal, RustSignal};
use serde::{Deserialize, Serialize};

use super::screen::LimitsView;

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

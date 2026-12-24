use rinf::{DartSignal, SignalPiece};
use serde::Deserialize;

/// What the GUI tells the hub after boot but for the pages' channels and
/// the app's moves (`LifecycleIntent`). Only the answer to `HubFailed` is
/// left, which goes with this type (25).
#[derive(Debug, Clone, PartialEq, Deserialize, DartSignal)]
pub enum GuiIntent {
    /// Dart got `HubFailed` with this `epoch`. Sent once per `HubFailed`;
    /// the hub only logs it.
    HubFailedSeen { epoch: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum DecisionView {
    Approve,
    Deny,
}

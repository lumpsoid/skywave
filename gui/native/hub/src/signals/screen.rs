use rinf::{RustSignal, SignalPiece};
use serde::Serialize;

/// The screen to show, with everything on it but the timeline (its own
/// signal) and the banner. Sent whole whenever it changes; Dart replaces
/// it, and the navigator follows `screen` (D18).
#[derive(Debug, Clone, PartialEq, Serialize, RustSignal)]
pub struct ScreenUpdate {
    pub screen: ScreenView,
    /// `Back` goes somewhere; when false, system back leaves the app.
    pub can_go_back: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, SignalPiece)]
pub enum ScreenView {
    /// Never paired: Dart shows the pairing page, which has its own channel.
    Unpaired,
    /// The session list, which has its own channel.
    SessionList,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum AgentState {
    Idle,
    /// Its create is on its way: the server has not made it yet.
    Creating,
    Working,
    AwaitingApproval,
    Errored,
    Stopped,
}

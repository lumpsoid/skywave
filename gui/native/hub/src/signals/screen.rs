use rinf::{RustSignal, SignalPiece};
use serde::Serialize;

use super::session_list::CreatePrompt;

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
#[expect(
    clippy::large_enum_variant,
    reason = "one screen at a time, sent whole; boxing gains nothing"
)]
pub enum ScreenView {
    /// Never paired: Dart shows the pairing page, which has its own channel.
    Unpaired,
    /// The session list, which has its own channel.
    SessionList,
    Session {
        session: SessionScreen,
    },
}

/// The open session, but its timeline and what the session page's own channel
/// holds (`SessionShown`).
#[derive(Debug, Clone, PartialEq, Serialize, SignalPiece)]
pub struct SessionScreen {
    pub session_id: String,
    /// The `Agent` call of the subagent whose page Rust is on, over the
    /// session's; `None` on the session's own. Only which page it is: what it
    /// says comes by `SessionShown`.
    pub subagent: Option<String>,
    /// The create prompt, while recreating this refused session.
    pub create: Option<CreatePrompt>,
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

use rinf::SignalPiece;
use serde::Serialize;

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

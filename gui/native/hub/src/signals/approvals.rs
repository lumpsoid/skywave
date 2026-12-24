use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::timeline::OutgoingView;

/// An answer to an approval, here or on the session page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum DecisionView {
    Approve,
    Deny,
}

/// An approvals-page intent from Dart, answered with an [`ApprovalsShown`]
/// while the page is open. An answer names its approval: one that no longer
/// waits here (a second tap, another device's answer) changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum ApprovalsIntent {
    /// The page is on screen. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this run
    /// of the app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Answers `approval_id`; `rule` grants the offered rule of that index with
    /// an approval.
    Resolve {
        approval_id: String,
        decision: DecisionView,
        rule: Option<u32>,
    },
    /// Trusts each of `rules`, the first words of a command the approval
    /// offers, then approves it.
    TrustAndApprove {
        approval_id: String,
        rules: Vec<Vec<String>>,
    },
}

/// What the approvals page shows, or why an answer was not given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum ApprovalsShown {
    /// Every approval this device can answer, from every session, oldest first.
    List { items: Vec<WaitingApprovalView> },
    /// The page keeps what it showed and shows `message` until the user's next
    /// intent.
    Failed { message: String },
}

/// One approval or question, and the session that waits on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WaitingApprovalView {
    pub session_id: String,
    pub session_title: String,
    pub approval_id: String,
    pub ask: ApprovalAsk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum ApprovalAsk {
    /// Answered here.
    Here { prompt: Box<ApprovalPromptView> },
    /// Answered in its session, as `note` says: `a question · answer it in its
    /// session`.
    InSession { note: String },
}

/// A tool call to approve or deny.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ApprovalPromptView {
    /// `from subagent: Explore · open it to see the call`; `None` for the main
    /// agent's.
    pub from: Option<String>,
    pub tool: String,
    pub title: String,
    /// The rest of what the call will do, a few lines of it.
    pub preview: Vec<String>,
    /// What `preview` leaves out: `… +12 lines`.
    pub preview_note: Option<String>,
    /// The whole input's name, when there is no preview: `full input 4.0 KiB`.
    pub input_label: Option<String>,
    /// The server could not keep some of what the user decides on.
    pub lost: Option<String>,
    /// The lasting rules to approve with, by index.
    pub rules: Vec<String>,
    /// `always allow · <rule> (<scope>)`; `None` when no rule is offered.
    pub always_label: Option<String>,
    /// The simple commands of a shell call, each to trust from its first word
    /// on (D61); empty when it is not a shell call.
    pub commands: Vec<Vec<String>>,
    /// This device's answer in words, refused in a way that leaves it open to
    /// another; with `answer`, how it stands.
    pub answer_label: Option<String>,
    pub answer: Option<OutgoingView>,
}

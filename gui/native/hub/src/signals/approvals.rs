use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::timeline::{OutgoingView, SectionView};

/// How an approval is approved always, with one of its lasting rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct AlwaysAllowView {
    /// `Always allow <rule> (<scope>)` for one rule, `Always allow…` for
    /// several.
    pub label: String,
    pub rule: AlwaysRule,
}

/// Which rule approving always grants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum AlwaysRule {
    /// The one offered, `rules[0]`.
    One,
    /// The one of `rules` the user picks first.
    Pick,
}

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
    /// Dart could not open a link in a prompt, for the system's `reason`
    /// (`None`: no app opens it): answered with `Failed` and why. Sent only
    /// on a failure; the link's dialog stays and shows the answer.
    LinkNotOpened { reason: Option<String> },
}

/// What the approvals page shows, or why an answer was not given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum ApprovalsShown {
    /// Every approval this device can answer, from every session, oldest
    /// first; `empty_label` says so when there is none.
    List {
        items: Vec<WaitingApprovalView>,
        empty_label: Option<String>,
    },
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

/// A tool call to approve or deny, as the session page's Now strip and the
/// approvals page both show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ApprovalPromptView {
    pub approval_id: String,
    /// `from subagent: Explore`, with `· open it to see the call` where the
    /// view does not show the call; `None` for the main agent's.
    pub from: Option<String>,
    /// The timeline row of the call (to reveal and expand it).
    pub call_key: Option<String>,
    pub tool: String,
    pub title: String,
    pub detail: Option<String>,
    /// What the call will do, a few lines of it; its note says what is left
    /// out.
    pub preview: Option<SectionView>,
    /// The whole input's name, when there is no preview: `full input 4.0 KiB`.
    pub input_label: Option<String>,
    /// `approval input: differs from the call's · 4.0 KiB`: the call, once
    /// revealed, shows that input.
    pub asked_label: Option<String>,
    /// The server could not keep some of what the user decides on.
    pub lost: Option<String>,
    /// This device may answer (again).
    pub can_answer: bool,
    /// The lasting rules to approve with, by index; empty unless `can_answer`.
    pub rules: Vec<String>,
    /// How approving always goes; `None` without `rules`.
    pub always: Option<AlwaysAllowView>,
    /// The simple commands of a shell call, each to trust from its first word
    /// on (D61); empty unless `can_answer`.
    pub commands: Vec<Vec<String>>,
    pub answer: Option<GivenAnswerView>,
}

/// This device's answer: `you approved · queued 14:02:11`, `you answered: Rye
/// · sent`, and how it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct GivenAnswerView {
    pub label: String,
    pub outgoing: OutgoingView,
}

use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::usage_limits::LimitsView;

/// A session-info-page intent from Dart, answered with a [`SessionInfoShown`]
/// while the page is open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum SessionInfoIntent {
    /// The page is on screen, on `session_id`: shows the session, and asks for
    /// the usage limits when none are stored. `epoch` is the last
    /// `HubFailed::epoch` Dart saw (0 before any). `visit` tells this opening
    /// from every other of this run of the app.
    Open {
        epoch: u32,
        visit: u32,
        session_id: String,
    },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Ask the agent for its limits again. While they are asked for already,
    /// nothing changes.
    RefreshLimits,
}

/// What a session's info page shows, or why it has nothing new to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
#[expect(
    clippy::large_enum_variant,
    reason = "one screen at a time, sent whole; boxing gains nothing"
)]
pub enum SessionInfoShown {
    /// A session's particulars: what it is, the account's usage limits (as the
    /// usage limits page's), what its turns took, its agent's settings, its
    /// models and every subagent it ran.
    Info {
        session_id: String,
        /// Each context's agent conversation, in the session's order.
        conversations: Vec<ConversationIdView>,
        /// Shown for a context whose conversation is `None`.
        no_conversation_label: String,
        /// The session, its usage, its agent and its models (left out while no
        /// turn reported usage), in that order.
        sections: Vec<InfoSectionView>,
        limits: LimitsView,
        /// In the order they were launched, nested ones included.
        subagents: Vec<SubagentRowView>,
        /// What an empty subagent list says; `None` when it has rows.
        subagents_empty_label: Option<String>,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

/// A titled group of a session info page's figures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct InfoSectionView {
    /// `Session`, `Usage`, `Agent`, `Models`.
    pub title: String,
    pub fields: Vec<InfoFieldView>,
}

/// One context and the agent's own id for its conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ConversationIdView {
    /// The context's name.
    pub label: String,
    pub conversation: Option<String>,
}

/// A subagent on a session's info page, as its row in the timeline reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SubagentRowView {
    pub title: String,
    /// The kind of subagent (e.g. `Explore`).
    pub detail: Option<String>,
    /// The subagents it ran under, outermost first: `outer › inner`; empty
    /// for one the main agent launched.
    pub trail: String,
    /// `finished · 14 steps · 4.3s · ctx 12k`.
    pub status_label: String,
    /// Still at work.
    pub live: bool,
}

/// One labelled figure: `Tokens in` `153k`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct InfoFieldView {
    pub label: String,
    pub value: String,
}

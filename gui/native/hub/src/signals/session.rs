use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

/// A session-page intent from Dart, answered with a [`SessionShown`] while the
/// page is open and its session is on this device. The rest of the page still
/// goes by `GuiIntent`.
///
/// A switch names its session, and changes nothing if the page is not open on
/// it, or if it asks for what is already so or waited for. The current mode,
/// model or effort takes back a switch still waiting.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum SessionIntent {
    /// The page is on top, on `session_id`, in place of any other session it
    /// was open on. `epoch` is the last `HubFailed::epoch` Dart saw (0 before
    /// any). `visit` tells this opening from every other of this run of the
    /// app.
    Open {
        epoch: u32,
        visit: u32,
        session_id: String,
    },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    SetMode {
        session_id: String,
        mode: PermissionModeView,
    },
    /// `model` is an offered model's id, or any name typed in.
    SetModel { session_id: String, model: String },
    SetEffort {
        session_id: String,
        effort: EffortView,
    },
    /// `on` is the switch's `turn_on`.
    SetSafetyCheck { session_id: String, on: bool },
}

/// What the session page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum SessionShown {
    Page {
        session_id: String,
        /// The agent's mode, model and effort, and what switches them.
        agent: Box<AgentSettingsView>,
        /// Skywave's safety check: its switch and what a tap on it asks for.
        safety_check: SafetyCheckView,
    },
    /// The page keeps what it showed and shows `message` until the user's next
    /// intent.
    Failed { message: String },
}

/// The session agent's permission mode, model and reasoning effort: the
/// composer's pill and the agent settings sheet's pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct AgentSettingsView {
    /// `ask`, `ask → plan` while a switch waits for the agent, `mode
    /// unknown` until it says (`unknown → plan` once one is asked for).
    pub mode_label: String,
    /// `Sonnet`, `Sonnet → Opus`, `model unknown` until the agent names
    /// one (`unknown → Opus` once one is asked for).
    pub model_label: String,
    /// `effort high`, `high → max` while a switch waits for the agent,
    /// `no effort` for a model that takes none, `effort unknown` until the
    /// agent says (`unknown → max` once one is asked for).
    pub effort_label: String,
    /// The composer's settings pill: mode, model and effort, `ask · Sonnet
    /// · high` (each worded as above, the effort alone and left out when
    /// the model takes none or it is unknown).
    pub pill_label: String,
    /// The pill on a narrow window: model and effort, `Sonnet · high`.
    pub pill_short: String,
    /// The model as the agent names it, for the picker's name field.
    pub model_name: Option<String>,
    /// `bypass refused: <why>`, `plan failed: <why>`: the newest refusal
    /// of a mode, until the next switch.
    pub mode_refusal: Option<String>,
    /// Likewise for a model.
    pub model_refusal: Option<String>,
    /// Likewise for an effort.
    pub effort_refusal: Option<String>,
    /// The modes to offer, from the most asking to the least: bypass only
    /// where the server allows it (`skywave_present::format::offered_modes`).
    pub modes: Vec<ModeOption>,
    /// The models the agents offer; empty until one has, when only a name
    /// typed in switches.
    pub models: Vec<ModelOption>,
    /// The efforts the running model takes, least to most; empty when it
    /// takes none.
    pub efforts: Vec<EffortOption>,
}

/// The session's safety check switch: on or off, and this device's switch
/// while it waits for the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SafetyCheckView {
    /// `safety check off`, `safety check off → on` while this device's
    /// switch waits.
    pub label: String,
    /// What a tap asks for: the opposite of the switch as it will be once
    /// a waiting switch lands (so a tap while `off → on` asks for off).
    pub turn_on: bool,
    /// The switch is on (or this device's waiting switch turns it on).
    pub on: bool,
    /// A switch of this device's is still waiting.
    pub pending: bool,
    /// `safety check on failed: <why>` until the next switch.
    pub refusal: Option<String>,
}

/// A mode the picker lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ModeOption {
    pub mode: PermissionModeView,
    /// `accept edits`.
    pub label: String,
    /// `file edits run without asking`.
    pub detail: String,
    /// It lets every tool run unasked.
    pub unasked: bool,
    /// Ask once more before switching to it.
    pub needs_confirmation: bool,
    /// The agent runs in it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

/// A model the picker lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ModelOption {
    /// What `SessionIntent::SetModel` sends back.
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
    /// The agent runs it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

/// An effort the picker lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct EffortOption {
    pub effort: EffortView,
    /// `extra high`.
    pub label: String,
    /// The agent runs at it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum EffortView {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum PermissionModeView {
    Ask,
    AcceptEdits,
    Plan,
    Auto,
    DontAsk,
    Bypass,
}

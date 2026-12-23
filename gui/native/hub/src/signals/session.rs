use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::session_info::InfoFieldView;
use super::session_list::NoteView;

/// A session-page intent from Dart, answered with a [`SessionShown`] while the
/// page is open and its session is on this device. The rest of the page still
/// goes by `GuiIntent`.
///
/// An intent names its session, and changes nothing if the page is not open on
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
    Close {
        visit: u32,
    },
    SetMode {
        session_id: String,
        mode: PermissionModeView,
    },
    /// `model` is an offered model's id, or any name typed in.
    SetModel {
        session_id: String,
        model: String,
    },
    SetEffort {
        session_id: String,
        effort: EffortView,
    },
    /// `on` is the switch's `turn_on`.
    SetSafetyCheck {
        session_id: String,
        on: bool,
    },
    /// A blank `name` restores the default title.
    Rename {
        session_id: String,
        name: String,
    },
    SetArchived {
        session_id: String,
        archived: bool,
    },
    /// Start a session in the same workdir; Rust opens it.
    CreateLike {
        session_id: String,
    },
    /// Stop the agent; a message starts it again.
    StopAgent {
        session_id: String,
    },
    /// End one of the background tasks, the agent otherwise running on.
    StopTask {
        session_id: String,
        task_id: String,
    },
}

/// What the session page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum SessionShown {
    Page {
        session_id: String,
        /// The header, and what the session panel says of the session and
        /// offers to do to it.
        frame: Box<SessionFrameView>,
        /// What the agent runs outside a turn.
        work: Box<BackgroundWorkView>,
        /// The agent's mode, model and effort, and what switches them.
        agent: Box<AgentSettingsView>,
        /// Skywave's safety check: its switch and what a tap on it asks for.
        safety_check: SafetyCheckView,
    },
    /// The page keeps what it showed and shows `message` until the user's next
    /// intent.
    Failed { message: String },
}

/// The session's name and place, with what the panel offers to do to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SessionFrameView {
    pub title: String,
    /// What the rename field starts with: the name, or empty for a default
    /// title.
    pub rename_initial: String,
    /// This device's rename on its way, or why it failed; `None` once settled.
    pub rename: Option<NoteView>,
    pub workdir: Option<String>,
    /// The workdir's last component, `skywave`, for a narrow header.
    pub workdir_name: Option<String>,
    pub archived: bool,
    /// `archived · a message brings it back`, while archived.
    pub archived_label: Option<String>,
    /// `CreateLike` can start a session.
    pub can_create_here: bool,
    /// `StopAgent` has an agent to stop, and no stop is on its way.
    pub can_stop: bool,
    /// Why there is nothing to stop, or `stop queued`, `stop failed: <why>`.
    pub stop_label: Option<String>,
    /// What the turns took, one figure a row: `Last turn` `12.4s · $0.04`,
    /// `Turn tokens`, `Context` (`unknown` while unknown), `Session cost`,
    /// then `Model` until the agent names its model.
    pub usage: Vec<InfoFieldView>,
    /// The lasting rules granted here, `label (scope)`.
    pub rules: Vec<String>,
    /// `2 rules`; `None` for none.
    pub rules_label: Option<String>,
}

/// What the agent runs outside a turn, and what stopping it does to that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct BackgroundWorkView {
    /// `2 background tasks · 1 loop`; `None` while there is nothing to say.
    pub label: Option<String>,
    /// A task under the one that started it.
    pub tasks: Vec<TaskRow>,
    /// Information only: Skywave cannot end a loop.
    pub loops: Vec<LoopRow>,
    /// Beneath the loops; `None` without any.
    pub loops_note: Option<String>,
    /// For the list when it has no rows.
    pub empty_label: String,
    /// What stopping the agent does to its work; `None` when nothing is lost,
    /// and no confirmation is needed.
    pub stop_warning: Option<String>,
    pub stop_headings: StopHeadings,
}

/// The questions the stop confirmations ask, one per action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StopHeadings {
    pub stop_agent: String,
    pub new_context: String,
    pub switch_context: String,
    /// Stopping the shown subagent's task.
    pub stop_task: String,
}

/// One background task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct TaskRow {
    /// What `SessionIntent::StopTask` sends back.
    pub task_id: String,
    /// Levels under the task that started it; 0 for a top task.
    pub depth: u32,
    /// `shell`, `subagent`, `task`.
    pub kind_label: String,
    pub title: String,
    /// `watcher` for an ambient task; `None` otherwise.
    pub ambient_label: Option<String>,
    /// `queued`, `sending`, `failed: <why>`: this device's stop of it.
    pub stop_label: Option<String>,
    /// No stop of this device's is on its way.
    pub can_stop: bool,
    /// The `Agent` call of the subagent it runs, to open with
    /// `ViewSubagent`; `None` for any other task.
    pub call: Option<String>,
}

/// One loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct LoopRow {
    /// When it fires, as the agent said.
    pub when: String,
    /// `repeats`, `once`.
    pub repeat_label: String,
    pub prompt: String,
    /// `saved in this folder`, when known to outlive the agent.
    pub saved_label: Option<String>,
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

//! How the session's agent is set, in words, with every choice to switch to.

use skywave_present::format::{
    agent_effort_label, agent_effort_level, agent_mode_label, agent_model_label, effort_label,
    effort_refusal, fail_reason, mode_detail, mode_label, mode_needs_confirmation, mode_refusal,
    model_refusal, offered_modes, on_off, safety_check_label,
};
use skywave_present::text::clean_line;
use skywave_replica::{
    AgentView, Effort, FailReason, Outgoing, PermissionMode, SessionSettingsView, SettingChange,
};

/// The agent's permission mode, model and reasoning effort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSettings {
    /// `ask`, `ask → plan` while a switch waits for the agent, `mode unknown`
    /// until it says (`unknown → plan` once one is asked for).
    pub mode_label: String,
    /// `Sonnet`, `Sonnet → Opus`, `model unknown` until the agent names one
    /// (`unknown → Opus` once one is asked for).
    pub model_label: String,
    /// `effort high`, `high → max` while a switch waits for the agent, `no
    /// effort` for a model that takes none, `effort unknown` until the agent
    /// says (`unknown → max` once one is asked for).
    pub effort_label: String,
    /// All three on one line, `ask · Sonnet · high`: the effort's level alone,
    /// left out when the model takes none or it is unknown.
    pub pill_label: String,
    /// The same on a narrow window, without the mode: `Sonnet · high`.
    pub pill_short: String,
    /// The model as the agent names it.
    pub model_name: Option<String>,
    /// `bypass refused: <why>`, `plan failed: <why>`: the newest refusal of a
    /// mode, until the next switch.
    pub mode_refusal: Option<String>,
    /// Likewise for a model.
    pub model_refusal: Option<String>,
    /// Likewise for an effort.
    pub effort_refusal: Option<String>,
    /// The modes to offer, from the most asking to the least: bypass only where
    /// the server allows it.
    pub modes: Vec<ModeOption>,
    /// The models the agents offer; empty until one has, when only a name typed
    /// in switches.
    pub models: Vec<ModelOption>,
    /// The efforts the running model takes, least to most; empty when it takes
    /// none.
    pub efforts: Vec<EffortOption>,
}

/// A mode to switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeOption {
    pub mode: PermissionMode,
    pub label: &'static str,
    pub detail: &'static str,
    /// It lets every tool run unasked.
    pub unasked: bool,
    /// Ask once more before switching: a pick of it would start letting every
    /// tool run unasked. Not one that takes a waiting switch back to it, nor
    /// one already waited for.
    pub needs_confirmation: bool,
    /// The agent runs in it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

/// A model to switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
    /// The agent runs it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

/// An effort to switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffortOption {
    pub effort: Effort,
    pub label: &'static str,
    /// The agent runs at it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

/// The session's safety check: on or off, and this device's switch while it
/// waits for the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyCheck {
    /// `safety check off`, `safety check off → on` while a switch waits.
    pub label: String,
    /// What a tap asks for: the opposite of what the check will be once a
    /// waiting switch lands.
    pub turn_on: bool,
    /// The check is on, or a waiting switch turns it on.
    pub on: bool,
    /// A switch of this device's is still waiting.
    pub pending: bool,
    /// `safety check on failed: <why>` until the next switch.
    pub refusal: Option<String>,
}

/// Models, their names and refusals are the server's text.
pub(super) fn agent_settings(agent: &AgentView) -> AgentSettings {
    let waiting = without_failed(agent);
    // A bare `unknown` would not say what is unknown, alone or on one line with
    // the others.
    let mode = match (waiting.mode, &waiting.mode_change) {
        (None, None) => "mode unknown".to_owned(),
        _ => clean_line(&agent_mode_label(&waiting)),
    };
    let model = agent_model_label(&waiting)
        .map_or_else(|| "model unknown".to_owned(), |label| clean_line(&label));
    let effort = agent_effort_level(&waiting).map(|level| clean_line(&level));
    let one_line = |parts: &[Option<&str>]| {
        let known: Vec<&str> = parts.iter().flatten().copied().collect();
        known.join(" · ")
    };
    AgentSettings {
        pill_label: one_line(&[Some(&mode), Some(&model), effort.as_deref()]),
        pill_short: one_line(&[Some(&model), effort.as_deref()]),
        mode_label: mode,
        model_label: model,
        effort_label: agent_effort_label(&waiting)
            .map_or_else(|| "effort unknown".to_owned(), |label| clean_line(&label)),
        model_name: agent.model.as_deref().map(clean_line),
        mode_refusal: failure(&agent.mode_change, |mode| mode_label(*mode))
            .or_else(|| mode_refusal(agent))
            .map(|refusal| clean_line(&refusal)),
        model_refusal: failure(&agent.model_change, |model| {
            agent
                .choice(model)
                .map_or(model.as_str(), |choice| choice.label.as_str())
        })
        .or_else(|| model_refusal(agent))
        .map(|refusal| clean_line(&refusal)),
        effort_refusal: failure(&agent.effort_change, |effort| effort_label(*effort))
            .or_else(|| effort_refusal(agent))
            .map(|refusal| clean_line(&refusal)),
        modes: modes(&waiting),
        models: models(&waiting),
        efforts: efforts(&waiting),
    }
}

fn modes(agent: &AgentView) -> Vec<ModeOption> {
    let awaited = agent.mode_change.as_ref().map(|change| change.value);
    offered_modes(agent.bypass_allowed)
        .into_iter()
        .map(|mode| {
            let current = agent.mode == Some(mode);
            let pending = !current && awaited == Some(mode);
            let unasked = mode_needs_confirmation(mode);
            ModeOption {
                mode,
                label: mode_label(mode),
                detail: mode_detail(mode),
                unasked,
                needs_confirmation: unasked && !current && !pending,
                current,
                pending,
            }
        })
        .collect()
}

fn models(agent: &AgentView) -> Vec<ModelOption> {
    let running = agent.model.as_deref().map(|model| model_id(agent, model));
    let awaited = agent
        .model_change
        .as_ref()
        .map(|change| model_id(agent, &change.value));
    agent
        .models
        .iter()
        .map(|choice| {
            let id = Some(choice.id.as_str());
            ModelOption {
                id: choice.id.clone(),
                label: clean_line(&choice.label),
                detail: choice.detail.as_deref().map(clean_line),
                current: running == id,
                pending: running != id && awaited == id,
            }
        })
        .collect()
}

fn efforts(agent: &AgentView) -> Vec<EffortOption> {
    let awaited = agent.effort_change.as_ref().map(|change| change.value);
    agent
        .efforts()
        .iter()
        .map(|&effort| {
            let current = agent.effort == Some(Some(effort));
            EffortOption {
                effort,
                label: effort_label(effort),
                current,
                pending: !current && awaited == Some(effort),
            }
        })
        .collect()
}

pub(super) fn safety_check(settings: &SessionSettingsView) -> SafetyCheck {
    let change = &settings.safety_check_change;
    let waiting = still_waiting(change).map(|change| change.value);
    let on = waiting.unwrap_or(settings.safety_check);
    SafetyCheck {
        label: safety_check_label(settings.safety_check, waiting),
        turn_on: !on,
        on,
        pending: on != settings.safety_check,
        refusal: failure(change, |on| on_off(*on)).map(|why| format!("safety check {why}")),
    }
}

/// `mode` is offered, and is not what the agent will run in once a waiting
/// switch lands. So the current mode takes a waiting switch back.
pub(super) fn switches_mode(agent: &AgentView, mode: PermissionMode) -> bool {
    let agent = without_failed(agent);
    let next = agent.mode_change.map(|change| change.value).or(agent.mode);
    offered_modes(agent.bypass_allowed).contains(&mode) && next != Some(mode)
}

/// As [`switches_mode`], for a model: any name may be asked for, offered or
/// not.
pub(super) fn switches_model(agent: &AgentView, model: &str) -> bool {
    let agent = without_failed(agent);
    let awaited = agent.model_change.as_ref().map(|change| &change.value);
    let next = awaited.or(agent.model.as_ref());
    next.map(|next| model_id(&agent, next)) != Some(model_id(&agent, model))
}

/// As [`switches_mode`], for an effort.
pub(super) fn switches_effort(agent: &AgentView, effort: Effort) -> bool {
    let agent = without_failed(agent);
    let awaited = agent.effort_change.as_ref().map(|change| change.value);
    let next = awaited.or(agent.effort.flatten());
    agent.efforts().contains(&effort) && next != Some(effort)
}

/// The offered model that `model` names, by id, else `model` itself.
fn model_id<'a>(agent: &'a AgentView, model: &'a str) -> &'a str {
    agent.choice(model).map_or(model, |choice| &choice.id)
}

/// `agent` without the switches the server refused: they wait for nothing, and
/// show as their refusal.
fn without_failed(agent: &AgentView) -> AgentView {
    AgentView {
        mode_change: still_waiting(&agent.mode_change),
        model_change: still_waiting(&agent.model_change),
        effort_change: still_waiting(&agent.effort_change),
        ..agent.clone()
    }
}

fn still_waiting<T: Clone>(change: &Option<SettingChange<T>>) -> Option<SettingChange<T>> {
    change
        .clone()
        .filter(|change| failed(change.outgoing.as_ref()).is_none())
}

/// `plan failed: <why>` of a switch the server refused.
fn failure<'a, T>(
    change: &'a Option<SettingChange<T>>,
    label: impl FnOnce(&'a T) -> &'a str,
) -> Option<String> {
    let change = change.as_ref()?;
    let why = fail_reason(failed(change.outgoing.as_ref())?);
    Some(format!("{} failed: {why}", label(&change.value)))
}

fn failed(outgoing: Option<&Outgoing>) -> Option<FailReason> {
    match outgoing? {
        Outgoing::Failed(reason) => Some(*reason),
        Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_) => None,
    }
}

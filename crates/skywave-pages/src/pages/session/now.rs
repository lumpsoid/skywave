//! The Now strip: what the agent does right now, or the subagent shown, in
//! words.

use skywave_present::format::{COMPACTING_LABEL, fail_reason, subagent_status, work_summary};
use skywave_present::now::resting_usage;
use skywave_present::text::clean_line;
use skywave_replica::{
    Link, Outgoing, SessionFrameView, SessionNowView, SessionState, SubagentStatus, TaskId,
};

use super::frame::on_its_way;
use crate::link::{can_retry, offline_label};

/// What the agent does right now, with what can be stopped of it. Nothing in it
/// counts time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Now {
    pub state: NowState,
    /// The state in words: `agent idle`, `agent error: <message>`, `running · 3
    /// steps · ls`.
    pub state_label: String,
    /// What the agent is on while it works; `None` at rest, while it compacts,
    /// and before the turn's first step.
    pub step: Option<Step>,
    /// At rest in the main view, what the last turn took: `2m 41s · 41k ctx ·
    /// $0.82`.
    pub usage_label: Option<String>,
    /// The agent's background tasks, while it has any.
    pub background: Option<Background>,
    /// Stop, while there is something to stop.
    pub stop: Option<Stop>,
    /// The agent has a turn to interrupt, and no interrupt of this device's is
    /// on its way. Also in the view of a subagent whose `stop` ends its task.
    pub can_interrupt: bool,
    /// `Stop failed: <why>`, while the turn this device could not interrupt goes
    /// on.
    pub interrupt_refusal: Option<String>,
    /// While the link is down and retrying.
    pub offline: Option<Offline>,
}

/// The agent's state, or in a subagent's view the subagent's: working while it
/// runs, idle once finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NowState {
    Idle,
    /// The server has not made the session yet.
    Creating,
    /// In a turn, or running background work.
    Working,
    AwaitingApproval,
    Errored,
    Stopped,
}

/// A tool call, or a message the agent wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The agent's own tool name; `None` for a message.
    pub tool: Option<String>,
    /// The call's argument, or the message's first line.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Background {
    pub count: usize,
    /// `2 background tasks · 1 loop`.
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub target: StopTarget,
    /// `Stop`, `Stop subagent`, `Stopping…`, `Stop failed: <why>`.
    pub label: String,
    /// This device's stop is on its way: no other can be asked for.
    pub busy: bool,
    /// This device's stop failed and the work goes on.
    pub refused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopTarget {
    /// The agent's turn.
    Interrupt,
    /// The background task that runs the subagent shown.
    Task(TaskId),
}

/// The link is down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offline {
    /// `Offline · server unreachable`.
    pub label: String,
    /// `2 queued`: this device's messages in this view that wait for the link,
    /// those sent and not answered before it dropped included; `None` for none.
    pub queued_label: Option<String>,
    pub can_retry: bool,
}

/// `now` in words, with `frame`'s usage and background work, over `link`.
pub(super) fn now(now: &SessionNowView, frame: &SessionFrameView, link: &Link) -> Now {
    let turn = in_turn(&now.state);
    let (state, state_label) = match &now.subagent {
        Some(status) if status.live => (NowState::Working, subagent_status(status)),
        Some(status) => (NowState::Idle, subagent_status(status)),
        None => (agent_state(now), agent_label(now)),
    };
    let works = match &now.subagent {
        Some(status) => status.live,
        None => turn && now.creating.is_none(),
    };
    // While the agent compacts, its last step is not what it does.
    let on_a_step = works && (now.subagent.is_some() || !now.compacting);
    Now {
        state,
        state_label: clean_line(&state_label),
        step: now.step.as_ref().filter(|_| on_a_step).map(|step| Step {
            tool: step.tool.as_deref().map(clean_line),
            text: clean_line(&step.text),
        }),
        usage_label: frame
            .usage
            .as_ref()
            .filter(|_| !works && now.subagent.is_none())
            .and_then(resting_usage),
        background: (!frame.work.tasks.is_empty()).then(|| Background {
            count: frame.work.tasks.len(),
            label: work_summary(&frame.work).unwrap_or_default(),
        }),
        stop: stop(now, frame),
        can_interrupt: can_interrupt(now),
        interrupt_refusal: match now.interrupt {
            Some(Outgoing::Failed(reason)) => Some(stop_failed(reason)),
            Some(Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_)) | None => None,
        },
        offline: offline(now, link),
    }
}

/// The agent has a turn, and no interrupt of this device's is on its way.
pub(super) fn can_interrupt(now: &SessionNowView) -> bool {
    in_turn(&now.state) && !on_its_way(now.interrupt.as_ref())
}

fn in_turn(state: &SessionState) -> bool {
    match state {
        SessionState::AgentWorking | SessionState::AwaitingApproval(_) => true,
        SessionState::Idle
        | SessionState::BackgroundWork
        | SessionState::Errored(_)
        | SessionState::Stopped => false,
    }
}

fn agent_state(now: &SessionNowView) -> NowState {
    match (&now.creating, &now.state) {
        (Some(Outgoing::Failed(_)), _) => NowState::Errored,
        (Some(_), _) => NowState::Creating,
        (None, SessionState::Idle) => NowState::Idle,
        (None, SessionState::AgentWorking | SessionState::BackgroundWork) => NowState::Working,
        (None, SessionState::AwaitingApproval(_)) => NowState::AwaitingApproval,
        (None, SessionState::Errored(_)) => NowState::Errored,
        (None, SessionState::Stopped) => NowState::Stopped,
    }
}

fn agent_label(now: &SessionNowView) -> String {
    match (&now.creating, &now.state) {
        (Some(Outgoing::Failed(reason)), _) => {
            format!("session not created: {}", fail_reason(*reason))
        }
        (Some(_), _) => "creating the session".to_owned(),
        (None, SessionState::Idle) => "agent idle".to_owned(),
        (None, SessionState::AgentWorking) if now.compacting => COMPACTING_LABEL.to_owned(),
        (None, SessionState::AgentWorking) => "agent working".to_owned(),
        (None, SessionState::BackgroundWork) => "background work running".to_owned(),
        (None, SessionState::AwaitingApproval(_)) if now.question => {
            "agent waiting for an answer".to_owned()
        }
        (None, SessionState::AwaitingApproval(_)) => "agent waiting for an approval".to_owned(),
        (None, SessionState::Errored(info)) => format!("agent error: {}", info.message),
        (None, SessionState::Stopped) => "agent stopped · a message restarts it".to_owned(),
    }
}

/// What Stop ends: the turn, or the task of the subagent shown. A foreground
/// subagent has no task: it ends with the turn it runs in.
fn stop(now: &SessionNowView, frame: &SessionFrameView) -> Option<Stop> {
    match &now.subagent {
        Some(SubagentStatus { live: false, .. }) => None,
        Some(SubagentStatus {
            task: Some(task), ..
        }) => {
            let asked = frame.task_stops.iter().find(|(id, _)| id == task);
            Some(stop_of(
                StopTarget::Task(task.clone()),
                "Stop subagent",
                asked.map(|(_, outgoing)| outgoing),
            ))
        }
        Some(SubagentStatus { task: None, .. }) | None => {
            let interrupt = now.interrupt.as_ref();
            (in_turn(&now.state) || on_its_way(interrupt))
                .then(|| stop_of(StopTarget::Interrupt, "Stop", interrupt))
        }
    }
}

/// A stop of `target`, labelled `label` until this device's (`asked`) is on its
/// way or failed.
fn stop_of(target: StopTarget, label: &str, asked: Option<&Outgoing>) -> Stop {
    let (label, busy, refused) = match asked {
        Some(Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_)) => {
            ("Stopping…".to_owned(), true, false)
        }
        Some(Outgoing::Failed(reason)) => (stop_failed(*reason), false, true),
        None => (label.to_owned(), false, false),
    };
    Stop {
        target,
        label,
        busy,
        refused,
    }
}

fn stop_failed(reason: skywave_replica::FailReason) -> String {
    format!("Stop failed: {}", fail_reason(reason))
}

fn offline(now: &SessionNowView, link: &Link) -> Option<Offline> {
    match link {
        Link::Reconnecting { reason, .. } => Some(Offline {
            label: offline_label(*reason),
            queued_label: (now.waiting > 0).then(|| format!("{} queued", now.waiting)),
            can_retry: can_retry(link),
        }),
        Link::Unpaired
        | Link::Connecting
        | Link::Online { .. }
        | Link::CatchingUp { .. }
        | Link::Rejected(_) => None,
    }
}

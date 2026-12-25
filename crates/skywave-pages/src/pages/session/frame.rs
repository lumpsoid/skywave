//! What the session is called, where it stands, and what its agent runs
//! outside a turn, in words.

use skywave_present::approval::rule_text;
use skywave_present::format::{
    AMBIENT_WORD, BackgroundRow, LOOPS_NOTE, NOTHING_RUNNING, SAVED_IN_FOLDER, StopAction,
    background_rows, dir_name, outgoing_label, rename_label, repeat_word, stop_heading,
    stop_warning, task_kind_word, work_summary,
};
use skywave_present::session_info::{Field, panel_usage};
use skywave_present::text::clean_line;
use skywave_replica::{CallId, Outgoing, SessionFrameView, SessionId, TaskId};

/// The session's name and place, with what the panel offers to do to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub title: String,
    /// What a rename starts from: its name, or empty for a default title.
    pub rename_initial: String,
    /// This device's rename on its way, or why it failed.
    pub rename: Option<RenameNote>,
    pub workdir: Option<String>,
    /// The workdir's last component, for a narrow header.
    pub workdir_name: Option<String>,
    pub archived: bool,
    /// `archived · a message brings it back`, while archived.
    pub archived_label: Option<String>,
    /// A session can be started in the same workdir.
    pub can_create_here: bool,
    /// The id New session here gives the session it starts: the intent sends
    /// it back, so a second tap of this screen starts none. Another once one
    /// is started.
    pub next_session: SessionId,
    /// The agent runs, and no stop of this device's is on its way.
    pub can_stop: bool,
    /// Why there is nothing to stop, or how this device's stop stands.
    pub stop_label: Option<String>,
    /// What the turns took, one figure a row; with the model until the agent
    /// names its own.
    pub usage: Vec<Field>,
    /// The lasting rules granted here, `label (scope)`.
    pub rules: Vec<String>,
    /// `2 rules`; `None` for none.
    pub rules_label: Option<String>,
}

/// How this device's rename stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameNote {
    pub label: String,
    /// It was refused, or can't be sent.
    pub failed: bool,
}

/// What the agent runs outside a turn, and what stopping it does to that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundWork {
    /// `2 background tasks · 1 loop`; `None` while there is nothing to say.
    pub label: Option<String>,
    /// A task under the one that started it.
    pub tasks: Vec<Task>,
    /// Information only: Skywave can't end a loop.
    pub loops: Vec<Loop>,
    /// Beneath the loops; `None` without any.
    pub loops_note: Option<&'static str>,
    /// For the list when it has no rows.
    pub empty_label: &'static str,
    /// What stopping the agent does to its work; `None` when nothing is lost,
    /// and no confirmation is needed.
    pub stop_warning: Option<String>,
    pub stop_headings: StopHeadings,
}

/// The questions the stop confirmations ask, one per action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopHeadings {
    pub stop_agent: &'static str,
    pub new_context: &'static str,
    pub switch_context: &'static str,
    pub stop_task: &'static str,
}

/// One background task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: TaskId,
    /// Levels under the task that started it; 0 for a top task.
    pub depth: usize,
    /// `shell`, `subagent`, `task`.
    pub kind_label: &'static str,
    pub title: String,
    /// `watcher` for an ambient task.
    pub ambient_label: Option<&'static str>,
    /// `queued`, `sending`, `failed: <why>`: this device's stop of it.
    pub stop_label: Option<String>,
    /// It can be stopped: no stop of this device's is on its way.
    pub can_stop: bool,
    /// The call of the subagent it runs; `None` for any other task.
    pub call: Option<CallId>,
}

/// One loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loop {
    /// When it fires, as the agent said.
    pub when: String,
    /// `repeats`, `once`.
    pub repeat_label: &'static str,
    pub prompt: String,
    /// `saved in this folder`, when known to outlive the agent.
    pub saved_label: Option<&'static str>,
}

/// `view` in words, offering `next_session` to New session here. `names_model`
/// adds the model to the usage, for a session whose agent has not named its
/// own.
pub(super) fn frame(view: &SessionFrameView, next_session: SessionId, names_model: bool) -> Frame {
    Frame {
        next_session,
        title: clean_line(&view.title),
        rename_initial: if view.named {
            view.title.clone()
        } else {
            String::new()
        },
        rename: view.rename.as_ref().and_then(|rename| {
            Some(RenameNote {
                label: rename_label(rename)?,
                failed: matches!(rename, Outgoing::Failed(_)),
            })
        }),
        workdir: view.workdir.as_deref().map(clean_line),
        workdir_name: view.workdir.as_deref().map(|w| clean_line(dir_name(w))),
        archived: view.archived,
        archived_label: view
            .archived
            .then(|| "archived · a message brings it back".to_owned()),
        can_create_here: view.workdir.is_some(),
        can_stop: !view.stopped && !on_its_way(view.stop.as_ref()),
        stop_label: if view.stopped {
            Some("Already stopped · a message restarts it".to_owned())
        } else {
            view.stop
                .as_ref()
                .map(|stop| format!("stop {}", outgoing_label(stop)))
        },
        usage: view
            .usage
            .as_ref()
            .map(|usage| panel_usage(usage, names_model))
            .unwrap_or_default()
            .into_iter()
            .map(|field| Field {
                label: clean_line(&field.label),
                value: clean_line(&field.value),
            })
            .collect(),
        rules: view.rules.iter().map(rule_text).collect(),
        rules_label: match view.rules.len() {
            0 => None,
            1 => Some("1 rule".to_owned()),
            n => Some(format!("{n} rules")),
        },
    }
}

pub(super) fn background_work(view: &SessionFrameView) -> BackgroundWork {
    let work = &view.work;
    BackgroundWork {
        label: work_summary(work),
        tasks: background_rows(work)
            .into_iter()
            .filter_map(|row| match row {
                BackgroundRow::Task(task, depth) => {
                    let stop = view
                        .task_stops
                        .iter()
                        .find(|(id, _)| *id == task.id)
                        .map(|(_, stop)| stop);
                    Some(Task {
                        id: task.id.clone(),
                        depth,
                        kind_label: task_kind_word(task.kind),
                        title: clean_line(&task.title),
                        ambient_label: task.ambient.then_some(AMBIENT_WORD),
                        stop_label: stop.map(outgoing_label),
                        can_stop: !on_its_way(stop),
                        call: task.call,
                    })
                }
                BackgroundRow::Loop(_) => None,
            })
            .collect(),
        loops: work
            .schedules
            .iter()
            .map(|schedule| Loop {
                when: clean_line(&schedule.when),
                repeat_label: repeat_word(schedule.recurring),
                prompt: clean_line(&schedule.prompt),
                saved_label: (schedule.outlives_agent == Some(true)).then_some(SAVED_IN_FOLDER),
            })
            .collect(),
        loops_note: (!work.schedules.is_empty()).then_some(LOOPS_NOTE),
        empty_label: NOTHING_RUNNING,
        stop_warning: stop_warning(work),
        stop_headings: StopHeadings {
            stop_agent: stop_heading(StopAction::Agent),
            new_context: stop_heading(StopAction::NewContext),
            switch_context: stop_heading(StopAction::SwitchContext),
            stop_task: stop_heading(StopAction::Task),
        },
    }
}

/// This device's stop is neither refused nor in the log yet: asking again
/// would only queue a second one.
pub(super) fn on_its_way(stop: Option<&Outgoing>) -> bool {
    match stop {
        Some(Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_)) => true,
        Some(Outgoing::Failed(_)) | None => false,
    }
}

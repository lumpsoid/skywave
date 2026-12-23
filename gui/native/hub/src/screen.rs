//! The screen as [`ScreenUpdate`]: core's [`Screen`] with the head's own
//! state (the open prompt), every label
//! worded here as the TUI words it without its key hints.

use skywave_replica::{Effort, PermissionMode, Screen, SessionId, SessionView, ViewState};

use crate::signals::{
    CreatePrompt, EffortView, PermissionModeView, ScreenUpdate, ScreenView, SessionScreen,
};

/// The head's own state the screen shows.
#[derive(Debug, Clone, Copy)]
pub struct Ui<'a> {
    pub recreate: Option<&'a RecreateUi>,
}

/// The prompt that recreates a refused session, its fields as the hub knows
/// them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecreateUi {
    pub session: SessionId,
    /// Of the hub's one fill of the fields; an edit names it.
    pub rev: u32,
    pub workdir: String,
    /// The outside conversation to continue; blank for none.
    pub conversation: String,
    /// The branch of the worktree to run in; blank for none.
    pub worktree: String,
}

/// The screen for `view` with the head's `ui`.
pub fn update(view: &ViewState, ui: Ui) -> ScreenUpdate {
    let screen = match &view.screen {
        Screen::Pairing(_) => ScreenView::Unpaired,
        Screen::SessionList(_) => ScreenView::SessionList,
        Screen::Session(session) => ScreenView::Session {
            session: session_view(session, ui),
        },
        // The TUI's. The GUI never sends the core there: they are pages of
        // Dart's, over the session list or a session.
        Screen::Settings(_)
        | Screen::Storage(_)
        | Screen::Usage(_)
        | Screen::UsageLimits(_)
        | Screen::SessionInfo(_)
        | Screen::Workdir(_)
        | Screen::Crop(_)
        | Screen::Approvals(_) => ScreenView::SessionList,
    };
    ScreenUpdate {
        screen,
        can_go_back: view.can_go_back,
    }
}

/// The prompt that recreates a refused session. Nothing completes its workdir.
fn recreate_prompt(recreate: &RecreateUi) -> CreatePrompt {
    CreatePrompt {
        input: recreate.workdir.clone(),
        input_rev: recreate.rev,
        workdir_problem: None,
        popup: None,
        conversation: recreate.conversation.clone(),
        worktree: recreate.worktree.clone(),
    }
}

fn session_view(session: &SessionView, ui: Ui) -> SessionScreen {
    SessionScreen {
        session_id: session.id.0.to_string(),
        subagent: session
            .subagent
            .as_ref()
            .map(|header| header.call.0.to_string()),
        create: ui
            .recreate
            .filter(|recreate| recreate.session == session.id)
            .map(recreate_prompt),
    }
}

pub(crate) fn effort_view(effort: Effort) -> EffortView {
    match effort {
        Effort::Low => EffortView::Low,
        Effort::Medium => EffortView::Medium,
        Effort::High => EffortView::High,
        Effort::XHigh => EffortView::XHigh,
        Effort::Max => EffortView::Max,
    }
}

pub(crate) fn mode_view(mode: PermissionMode) -> PermissionModeView {
    match mode {
        PermissionMode::Ask => PermissionModeView::Ask,
        PermissionMode::AcceptEdits => PermissionModeView::AcceptEdits,
        PermissionMode::Plan => PermissionModeView::Plan,
        PermissionMode::Auto => PermissionModeView::Auto,
        PermissionMode::DontAsk => PermissionModeView::DontAsk,
        PermissionMode::Bypass => PermissionModeView::Bypass,
    }
}

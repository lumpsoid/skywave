//! The screen as [`ScreenUpdate`]: core's [`Screen`], every label
//! worded here as the TUI words it without its key hints.

use skywave_replica::{Effort, PermissionMode, Screen, SessionView, ViewState};

use crate::signals::{EffortView, PermissionModeView, ScreenUpdate, ScreenView, SessionScreen};

/// The screen for `view`.
pub fn update(view: &ViewState) -> ScreenUpdate {
    let screen = match &view.screen {
        Screen::Pairing(_) => ScreenView::Unpaired,
        Screen::SessionList(_) => ScreenView::SessionList,
        Screen::Session(session) => ScreenView::Session {
            session: session_view(session),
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

fn session_view(session: &SessionView) -> SessionScreen {
    SessionScreen {
        session_id: session.id.0.to_string(),
        subagent: session
            .subagent
            .as_ref()
            .map(|header| header.call.0.to_string()),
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

//! The screen as [`ScreenUpdate`]: core's [`Screen`], every label
//! worded here as the TUI words it without its key hints.

use skywave_replica::{Effort, PermissionMode, Screen, ViewState};

use crate::signals::{EffortView, PermissionModeView, ScreenUpdate, ScreenView};

/// The screen for `view`.
pub fn update(view: &ViewState) -> ScreenUpdate {
    let screen = match &view.screen {
        Screen::Pairing(_) => ScreenView::Unpaired,
        Screen::SessionList(_) => ScreenView::SessionList,
        // The GUI's session is a page of Dart's (D72), over the list, whose
        // `Open` puts the core on it. The rest are the TUI's: the GUI never
        // sends the core there, as they are pages of Dart's too.
        Screen::Session(_)
        | Screen::Settings(_)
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

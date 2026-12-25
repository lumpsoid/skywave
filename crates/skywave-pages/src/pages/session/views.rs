//! Which view of the session the page shows: one of its tabs, or a subagent's
//! own steps.

use skywave_present::app_screen::waiting;
use skywave_present::format::{TRAIL_SEPARATOR, subagent_status, trail};
use skywave_present::text::clean_line;
use skywave_replica::{
    AppScreenView, CallId, ComposerMode, ScreenAction, SessionScopeView, SubagentHeader, TaskId,
};

/// What the page's body is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// The session itself, by one of its tabs.
    Session {
        view: ViewKind,
        /// The tabs to switch between, in order, `view` among them; empty
        /// when Chat is the only one, as there is nothing to switch to.
        tabs: Vec<ViewTab>,
    },
    /// A subagent's own steps: always its timeline.
    Subagent(ShownSubagent),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    /// The timeline, the composer writing messages.
    Chat,
    /// The shell runs, the composer writing commands.
    Shell,
    /// The app screen.
    Screen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewTab {
    pub kind: ViewKind,
    pub label: &'static str,
}

/// The header of a subagent's view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownSubagent {
    /// The `Agent` call that started it.
    pub call: CallId,
    pub title: String,
    /// Where it runs: `work › outer`, the session and the subagents it is under.
    pub trail: String,
    /// `running · 3 steps · Backoff::`.
    pub status_label: String,
    pub live: bool,
    /// The task that stops it alone. `None` once it ended, and for one in the
    /// foreground: Interrupt ends that with the turn.
    pub task: Option<TaskId>,
}

/// The view `scope` names of the session titled `title`; `app_screen` says
/// whether the user opened the app screen.
pub(super) fn shown(scope: &SessionScopeView, app_screen: bool, title: &str) -> Shown {
    match &scope.subagent {
        Some(header) => Shown::Subagent(subagent(header, title)),
        None => Shown::Session {
            view: view_on(scope, app_screen),
            tabs: match tabs(scope) {
                lone if lone.len() == 1 => Vec::new(),
                tabs => tabs,
            },
        },
    }
}

/// `view` can be switched to: it is a tab offered, and not the one on.
pub(super) fn can_show(scope: &SessionScopeView, app_screen: bool, view: ViewKind) -> bool {
    scope.subagent.is_none()
        && view != view_on(scope, app_screen)
        && tabs(scope).iter().any(|tab| tab.kind == view)
}

/// The app screen has no devices to show, and no listing of them on its way.
pub(super) fn needs_devices(app: &AppScreenView) -> bool {
    app.devices.is_empty()
        && !app
            .requests
            .iter()
            .any(|request| matches!(request.action, ScreenAction::Devices) && waiting(request))
}

fn view_on(scope: &SessionScopeView, app_screen: bool) -> ViewKind {
    if app_screen && scope.screen_enabled {
        return ViewKind::Screen;
    }
    match scope.mode {
        ComposerMode::Agent => ViewKind::Chat,
        ComposerMode::Shell => ViewKind::Shell,
    }
}

fn tabs(scope: &SessionScopeView) -> Vec<ViewTab> {
    let tab = |kind, label| ViewTab { kind, label };
    let mut tabs = vec![tab(ViewKind::Chat, "Chat")];
    // In shell mode too where the server runs no commands, so it can be left.
    if scope.shell_enabled || scope.mode == ComposerMode::Shell {
        tabs.push(tab(ViewKind::Shell, "Shell"));
    }
    if scope.screen_enabled {
        tabs.push(tab(ViewKind::Screen, "Screen"));
    }
    tabs
}

fn subagent(header: &SubagentHeader, session: &str) -> ShownSubagent {
    let status = &header.status;
    let path = [session.to_owned(), trail(&header.trail)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(TRAIL_SEPARATOR);
    ShownSubagent {
        call: header.call,
        title: clean_line(&header.title),
        trail: clean_line(&path),
        status_label: clean_line(&subagent_status(status)),
        live: status.live,
        task: status.task.clone().filter(|_| status.live),
    }
}

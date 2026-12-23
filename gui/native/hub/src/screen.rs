//! The screen as [`ScreenUpdate`]: core's [`Screen`] with the head's own
//! state (the open prompts, the composer), every label
//! worded here as the TUI words it without its key hints.

use skywave_replica::{Effort, PermissionMode, Screen, SessionId, SessionView, Snippet, ViewState};

use crate::signals::{
    ComposerModeView, ComposerView, CreatePrompt, EffortView, PermissionModeView, ScreenUpdate,
    ScreenView, SessionScreen, SnippetView,
};
use skywave_present::text::clean_line;

/// The head's own state the screen shows.
#[derive(Debug, Clone, Copy)]
pub struct Ui<'a> {
    pub recreate: Option<&'a RecreateUi>,
    /// The open session's composer.
    pub composer: Option<&'a ComposerView>,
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
            session: session_view(session, view, ui),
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

fn session_view(session: &SessionView, view: &ViewState, ui: Ui) -> SessionScreen {
    SessionScreen {
        session_id: session.id.0.to_string(),
        subagent: session
            .subagent
            .as_ref()
            .map(|header| header.call.0.to_string()),
        composer: ui.composer.cloned().unwrap_or_else(|| ComposerView {
            text: String::new(),
            cursor_utf16: 0,
            rev: 0,
            history_label: None,
            history_search: None,
            to_label: None,
            mode: ComposerModeView::Agent,
            prompt: None,
            images: Vec::new(),
            files: Vec::new(),
            preparing: 0,
            microphone: false,
            transcription: None,
        }),
        // The composer's kind only: saved prompts in agent mode, saved
        // commands in shell mode.
        snippets: view
            .snippets
            .iter()
            .filter(|s| s.kind == session.mode)
            .map(snippet_view)
            .collect(),
        create: ui
            .recreate
            .filter(|recreate| recreate.session == session.id)
            .map(recreate_prompt),
    }
    .with_recipient(session)
}

fn snippet_view(snippet: &Snippet) -> SnippetView {
    let first = clean_line(snippet.text.trim_start());
    SnippetView {
        snippet_id: snippet.id.0.to_string(),
        label: snippet
            .name
            .as_deref()
            .map_or_else(|| first.clone(), clean_line),
        detail: snippet.name.is_some().then_some(first),
        name: snippet.name.clone(),
        text: snippet.text.clone(),
    }
}

impl SessionScreen {
    /// Says on the composer, in a subagent's view, who a message goes to.
    fn with_recipient(mut self, session: &SessionView) -> SessionScreen {
        self.composer.to_label = session
            .subagent
            .is_some()
            .then(|| "to the main agent".to_owned());
        self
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

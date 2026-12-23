//! The screen as [`ScreenUpdate`]: core's [`Screen`] with the head's own
//! state (the open prompts, the composer), every label
//! worded here as the TUI words it without its key hints.

use skywave_present::format::{
    TRAIL_SEPARATOR, context_moved_label, context_row, move_refusal, outgoing_label,
    subagent_status, trail, viewing_hint,
};
use skywave_replica::{
    ComposerMode, Effort, PermissionMode, Screen, SessionId, SessionView, Snippet, SubagentHeader,
    ViewState,
};

use crate::signals::{
    ComposerModeView, ComposerView, ContextRow, CreatePrompt, EffortView, PermissionModeView,
    ScreenUpdate, ScreenView, SessionScreen, SessionViewKind, SnippetView, SubagentHeaderView,
    ViewTab,
};
use skywave_present::text::clean_line;

/// The head's own state the screen shows.
#[derive(Debug, Clone, Copy)]
pub struct Ui<'a> {
    pub recreate: Option<&'a RecreateUi>,
    /// The open session's composer.
    pub composer: Option<&'a ComposerView>,
    /// The open session's app screen is open (`ShowView`).
    pub app_screen: bool,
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
        clear_label: session
            .clear
            .as_ref()
            .map(|o| format!("new context {}", outgoing_label(o))),
        switch_label: session
            .switch
            .as_ref()
            .map(|o| format!("switch {}", outgoing_label(o))),
        can_clear: session.can_clear,
        contexts: session
            .contexts
            .iter()
            .map(|c| ContextRow {
                context_id: c.id.0.to_string(),
                label: clean_line(&context_row(c)),
                current: c.current,
                outgoing_label: c.outgoing.as_ref().map(outgoing_label),
                moved_to_session_id: c.moved_to.as_ref().map(|to| to.id.0.to_string()),
                moved_label: context_moved_label(c).map(|l| clean_line(&l)),
                can_move: c.can_move,
                move_refusal: (!c.can_move && c.moved_to.is_none())
                    .then(|| move_refusal(c).to_owned()),
                discard_move: c.discard_move.map(|id| id.0.to_string()),
            })
            .collect(),
        context_id: session.context.0.to_string(),
        viewing_id: session.viewing.map(|v| v.0.to_string()),
        viewing_hint: viewing_hint(&session.contexts, session.context, session.viewing)
            .map(|h| clean_line(&h)),
        subagent: session
            .subagent
            .as_ref()
            .map(|header| subagent_header(header, &session.title)),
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
        view: shown_view(session, ui.app_screen),
        tabs: view_tabs(session),
    }
    .with_recipient(session)
}

/// What `session`'s page shows: its app screen while open where the
/// server drives screens, else its shell runs in shell mode, else the
/// timeline; a subagent's view is always its timeline.
fn shown_view(session: &SessionView, app_screen: bool) -> SessionViewKind {
    if session.subagent.is_some() {
        SessionViewKind::Chat
    } else if app_screen && session.screen_enabled {
        SessionViewKind::Screen
    } else if session.mode == ComposerMode::Shell {
        SessionViewKind::Shell
    } else {
        SessionViewKind::Chat
    }
}

/// The tabs `session`'s page offers: Shell while the server runs shell
/// commands, or while in shell mode (so it can be left), Screen where the
/// server drives screens; none in a subagent's view.
fn view_tabs(session: &SessionView) -> Vec<ViewTab> {
    if session.subagent.is_some() {
        return Vec::new();
    }
    let tab = |kind, label: &str| ViewTab {
        kind,
        label: label.to_owned(),
    };
    let mut tabs = vec![tab(SessionViewKind::Chat, "Chat")];
    if session.shell.enabled || session.mode == ComposerMode::Shell {
        tabs.push(tab(SessionViewKind::Shell, "Shell"));
    }
    if session.screen_enabled {
        tabs.push(tab(SessionViewKind::Screen, "Screen"));
    }
    tabs
}

/// The header of a subagent's view in the session titled `session`.
fn subagent_header(header: &SubagentHeader, session: &str) -> SubagentHeaderView {
    let status = &header.status;
    let path = [session.to_owned(), trail(&header.trail)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(TRAIL_SEPARATOR);
    SubagentHeaderView {
        call: header.call.0.to_string(),
        title: clean_line(&header.title),
        trail: clean_line(&path),
        status_label: clean_line(&subagent_status(status)),
        live: status.live,
        // A foreground subagent has no task: the server refuses to stop
        // one, and Interrupt ends it with the turn.
        task_id: status
            .task
            .as_ref()
            .filter(|_| status.live)
            .map(|task| task.0.clone()),
    }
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::{
        AgentView, AgentWork, Attention, Link, Outgoing, Seq, SessionState, TaskId,
    };

    use super::*;

    /// The open session `session` as the screen the hub sends.
    fn screen_of(session: SessionView) -> SessionScreen {
        let view = ViewState {
            link: Link::Connecting,
            queued: 0,
            attention: Attention::default(),
            screen: Screen::Session(Box::new(session)),
            can_go_back: true,
            snippets: Vec::new(),
            shell_history: Default::default(),
            login_expires: None,
            agent_login_offered: false,
            agent_logged_out: false,
        };
        let ui = Ui {
            recreate: None,
            composer: None,
            app_screen: false,
        };
        match update(&view, ui).screen {
            ScreenView::Session { session } => session,
            other => panic!("not a session: {other:?}"),
        }
    }

    fn session_view(work: AgentWork, task_stops: Vec<(TaskId, Outgoing)>) -> SessionView {
        SessionView {
            subagent: None,
            id: skywave_replica::SessionId::new(),
            title: "x".into(),
            named: false,
            rename: None,
            archived: false,
            workdir: None,
            state: SessionState::Idle,
            creating: None,
            covered: false,
            timeline: Vec::new(),
            pending_approval: None,
            pending_question: None,
            compacting: false,
            rules: Vec::new(),
            usage: None,
            agent: AgentView::default(),
            safety_check: false,
            safety_check_change: None,
            contexts: Vec::new(),
            context: skywave_replica::ContextId::new(),
            viewing: None,
            can_clear: false,
            clear: None,
            switch: None,
            interrupt: None,
            stop: None,
            work,
            task_stops,
            mode: skywave_replica::ComposerMode::Agent,
            draft: None,
            draft_images: Vec::new(),
            draft_files: Vec::new(),
            shell_draft: None,
            draft_rev: 0,
            shell: Default::default(),
            screen_enabled: false,
            transcribe_offered: false,
            transcription: None,
            app_screen: Default::default(),
            last_seq: Seq(0),
            unread_from: None,
        }
    }

    /// A subagent's view has no tabs and shows its timeline, whatever the
    /// session's mode; the main view's tabs follow the server.
    #[test]
    fn a_subagents_view_has_no_tabs_and_shows_its_timeline() {
        let mut session = session_view(AgentWork::default(), Vec::new());
        session.mode = skywave_replica::ComposerMode::Shell;
        session.shell.enabled = true;
        session.screen_enabled = true;
        let main = screen_of(session.clone());
        assert_eq!(main.view, SessionViewKind::Shell);
        let kinds: Vec<_> = main.tabs.iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            [
                SessionViewKind::Chat,
                SessionViewKind::Shell,
                SessionViewKind::Screen
            ]
        );

        session.subagent = Some(SubagentHeader {
            call: skywave_replica::CallId::new(),
            title: "Review the diff".into(),
            detail: None,
            prompt: None,
            status: skywave_replica::SubagentStatus {
                task: None,
                live: true,
                steps: 0,
                last: None,
                usage: None,
            },
            trail: Vec::new(),
        });
        let sub = screen_of(session);
        assert_eq!(sub.view, SessionViewKind::Chat);
        assert!(sub.tabs.is_empty(), "{:?}", sub.tabs);
    }
}

//! The screen as [`ScreenUpdate`]: core's [`Screen`] with the head's own
//! state (the open prompts, the composer), every label
//! worded here as the TUI words it without its key hints.

use skywave_pages::link::{can_retry, offline_label};
use skywave_present::approval::{always_label, answer_label, full_input_label, rule_text};
use skywave_present::format::{
    COMPACTING_LABEL, TRAIL_SEPARATOR, approval_origin, context_moved_label, context_row,
    delivery_label, fail_reason, move_refusal, outgoing_label, subagent_status, trail,
    viewing_hint, work_summary,
};
use skywave_present::now::{current_step, resting_usage};
use skywave_present::policy::{question_unanswered, unanswered};
use skywave_present::question::reply_text;
use skywave_present::sections::{
    ItemKey, Section, approval_lost, asked_note, gated_item, sections, tool_sections,
};
use skywave_replica::{
    ApprovalPrompt, ApprovalStatus, ComposerMode, Effort, Entry, Link, Outgoing, PermissionMode,
    QuestionPrompt, Screen, SessionId, SessionState, SessionView, Snippet, SubagentHeader,
    TimelineItem, ViewState,
};

use crate::signals::{
    AgentState, ApprovalPanel, ComposerModeView, ComposerView, ContextRow, CreatePrompt,
    EffortView, NowBackground, NowOffline, NowStep, NowStop, NowStrip, PermissionModeView,
    QuestionOptionView, QuestionPanel, QuestionView, RuleOption, ScreenUpdate, ScreenView,
    SessionScreen, SessionViewKind, SnippetView, StopTarget, SubagentHeaderView, ToolKindView,
    ViewTab, count,
};
use skywave_present::text::{clean, clean_line};

use crate::item_row::{key_string, outgoing_view, preview_view, tool_kind};

/// Most lines of the gated call's content the approval panel shows.
pub const APPROVAL_LINES: usize = 10;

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
        now: now_strip(session, &view.link),
        can_interrupt: matches!(
            session.state,
            SessionState::AgentWorking | SessionState::AwaitingApproval(_)
        ),
        interrupt_busy: matches!(
            session.interrupt,
            Some(Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_))
        ),
        interrupt_refusal: match session.interrupt {
            Some(Outgoing::Failed(reason)) => Some(stop_failed(reason)),
            _ => None,
        },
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
        viewing_hint: viewing_hint(session).map(|h| clean_line(&h)),
        approval: session
            .pending_approval
            .as_ref()
            .map(|prompt| approval_panel(prompt, session)),
        question: session
            .pending_question
            .as_ref()
            .map(|prompt| question_panel(prompt, session)),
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

/// The state of `session`'s agent, a session still being created included.
fn session_agent_state(session: &SessionView) -> AgentState {
    match &session.creating {
        Some(pending) if matches!(pending.outgoing, Outgoing::Failed(_)) => AgentState::Errored,
        Some(_) => AgentState::Creating,
        None => agent_state(&session.state),
    }
}

/// `session`'s agent state in words: `agent idle`, `agent error: <message>`.
fn agent_label(session: &SessionView) -> String {
    match (&session.creating, &session.state) {
        (Some(pending), _) => match pending.outgoing {
            Outgoing::Failed(reason) => format!("session not created: {}", fail_reason(reason)),
            _ => "creating the session".to_owned(),
        },
        (None, SessionState::Idle) => "agent idle".to_owned(),
        (None, SessionState::AgentWorking) if session.compacting => COMPACTING_LABEL.to_owned(),
        (None, SessionState::AgentWorking) => "agent working".to_owned(),
        (None, SessionState::BackgroundWork) => "background work running".to_owned(),
        (None, SessionState::AwaitingApproval(_)) if session.pending_question.is_some() => {
            "agent waiting for an answer".to_owned()
        }
        (None, SessionState::AwaitingApproval(_)) => "agent waiting for an approval".to_owned(),
        (None, SessionState::Errored(info)) => {
            format!("agent error: {}", clean_line(&info.message))
        }
        (None, SessionState::Stopped) => "agent stopped · a message restarts it".to_owned(),
    }
}

/// The Now strip of `session`: in the main view the agent's state, its
/// step while it has a turn, what the last turn took while it rests, and
/// Stop interrupting the turn; in a subagent's view the subagent's state
/// and step, and Stop stopping its task (a foreground subagent has none:
/// Stop interrupts the turn it runs in).
fn now_strip(session: &SessionView, link: &Link) -> NowStrip {
    let offline = now_offline(session, link);
    let interrupt = || {
        let busy = matches!(
            session.interrupt,
            Some(Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_))
        );
        let turn = matches!(
            session.state,
            SessionState::AgentWorking | SessionState::AwaitingApproval(_)
        );
        (turn || busy).then(|| {
            stop_button(
                StopTarget::Interrupt,
                "Stop",
                session.interrupt.as_ref(),
                Some("Ctrl+X"),
            )
        })
    };
    let background = (!session.work.tasks.is_empty()).then(|| NowBackground {
        count: session.work.tasks.len() as u32,
        label: work_summary(&session.work).unwrap_or_default(),
    });
    let step = || {
        current_step(&session.timeline).map(|step| NowStep {
            tool: step.tool,
            text: step.text,
        })
    };
    match &session.subagent {
        Some(header) => {
            let status = &header.status;
            let stop = match (&status.task, status.live) {
                (Some(task), true) => {
                    let outgoing = session
                        .task_stops
                        .iter()
                        .find(|(id, _)| id == task)
                        .map(|(_, outgoing)| outgoing);
                    Some(stop_button(
                        StopTarget::Task {
                            task_id: task.0.clone(),
                        },
                        "Stop subagent",
                        outgoing,
                        None,
                    ))
                }
                (None, true) => interrupt(),
                (_, false) => None,
            };
            NowStrip {
                state: if status.live {
                    AgentState::Working
                } else {
                    AgentState::Idle
                },
                state_label: clean_line(&subagent_status(status)),
                step: status.live.then(step).flatten(),
                usage_label: None,
                background,
                stop,
                offline,
            }
        }
        None => {
            let working = session.creating.is_none()
                && matches!(
                    session.state,
                    SessionState::AgentWorking | SessionState::AwaitingApproval(_)
                );
            NowStrip {
                state: session_agent_state(session),
                state_label: agent_label(session),
                // While it compacts, its last step is not what it does.
                step: (working && !session.compacting).then(step).flatten(),
                usage_label: (!working)
                    .then(|| session.usage.as_ref().and_then(resting_usage))
                    .flatten(),
                background,
                stop: interrupt(),
                offline,
            }
        }
    }
}

/// The Now strip's offline view while `link` is down and retrying: this
/// device's messages in `session`'s view that wait for the link, and
/// Retry. Counted off the timeline the page shows, so the count matches
/// the queued rows on screen (a subagent's view holds none).
fn now_offline(session: &SessionView, link: &Link) -> Option<NowOffline> {
    let Link::Reconnecting { reason, .. } = link else {
        return None;
    };
    // Sending counts too: sent before the link dropped and not answered,
    // it goes again once the link is back.
    let queued = session
        .timeline
        .iter()
        .filter(|item| {
            matches!(
                item,
                TimelineItem::Pending {
                    outgoing: Outgoing::Queued | Outgoing::Sending,
                    ..
                }
            )
        })
        .count();
    Some(NowOffline {
        label: offline_label(*reason),
        queued: count(queued),
        queued_label: (queued > 0).then(|| format!("{queued} queued")),
        retry_label: "Retry the link now".to_owned(),
        can_retry: can_retry(link),
    })
}

/// A refused stop, in words: Stop's tooltip and the page's snack bar.
fn stop_failed(reason: skywave_replica::FailReason) -> String {
    format!("Stop failed: {}", fail_reason(reason))
}

/// A Stop for `target`, labelled `label` until this device's stop
/// (`outgoing`) is on its way or failed; `key` while it is ready.
fn stop_button(
    target: StopTarget,
    label: &str,
    outgoing: Option<&Outgoing>,
    key: Option<&str>,
) -> NowStop {
    let (label, busy, refused) = match outgoing {
        Some(Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_)) => {
            ("Stopping…".to_owned(), true, false)
        }
        Some(Outgoing::Failed(reason)) => (stop_failed(*reason), false, true),
        None => (label.to_owned(), false, false),
    };
    NowStop {
        target,
        key_hint: (!busy && !refused)
            .then(|| key.map(str::to_owned))
            .flatten(),
        label,
        busy,
        refused,
    }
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

/// The panel over the composer while the agent is blocked: the call it
/// gates as the timeline shows it, what it will do, the rules offered, and
/// this device's answer.
fn approval_panel(prompt: &ApprovalPrompt, session: &SessionView) -> ApprovalPanel {
    let gated = gated_item(session);
    let gated_key = gated.map(|(_, item)| key_string(ItemKey::of(item)));
    // The legacy entry an approval with no logged call stands for.
    let standalone = Entry::Approval {
        id: prompt.id,
        tool: prompt.tool.clone(),
        summary: prompt.summary.clone(),
        input: prompt.input.clone(),
        status: ApprovalStatus::Pending,
        answer: None,
    };
    let (kind, tool, title, detail, sections): (_, _, _, _, Vec<Section>) = match gated {
        Some((
            _,
            TimelineItem::Logged {
                entry: Entry::Tool(view),
                ..
            },
        )) => (
            tool_kind(view.kind),
            clean_line(&view.name),
            clean_line(&view.title),
            view.detail.as_deref().map(clean_line),
            tool_sections(view),
        ),
        _ => (
            ToolKindView::Other,
            clean_line(&prompt.tool),
            clean_line(&prompt.summary),
            None,
            sections(&standalone),
        ),
    };
    let preview = sections
        .iter()
        .find(|s| !s.hidden)
        .map(|s| preview_view(s, APPROVAL_LINES));
    let input_label = preview
        .is_none()
        .then(|| sections.iter().filter(|s| !s.asked).find_map(Section::blob))
        .flatten()
        .map(full_input_label);
    let can_answer = unanswered(prompt);
    let always_label = can_answer
        .then(|| always_label(&prompt.suggestions))
        .flatten();
    let always_link = match prompt.suggestions.as_slice() {
        _ if !can_answer => None,
        [] => None,
        [rule] => Some(format!("Always allow {}", rule_text(rule))),
        _ => Some("Always allow…".to_owned()),
    };
    ApprovalPanel {
        approval_id: prompt.id.0.to_string(),
        from: prompt
            .from
            .as_deref()
            .map(|from| clean_line(&approval_origin(from, gated.is_some()))),
        gated_key,
        kind,
        tool,
        title,
        detail,
        preview,
        input_label,
        asked_label: asked_note(&sections),
        lost: approval_lost(prompt, &sections).map(str::to_owned),
        can_answer,
        suggestions: prompt
            .suggestions
            .iter()
            .enumerate()
            .map(|(index, rule)| RuleOption {
                index: count(index),
                label: rule_text(rule),
            })
            .collect(),
        rule_candidates: prompt
            .shell
            .as_deref()
            .map(skywave_safety::simple_commands)
            .unwrap_or_default(),
        always_picks: can_answer && prompt.suggestions.len() > 1,
        always_label,
        always_link,
        answer_label: answer_label(prompt),
        answer: prompt.answer.as_ref().map(|a| outgoing_view(&a.outgoing)),
    }
}

fn question_panel(prompt: &QuestionPrompt, session: &SessionView) -> QuestionPanel {
    let call_key = prompt.call.and_then(|call| {
        session.timeline.iter().find_map(|item| match item {
            TimelineItem::Logged {
                entry: Entry::Tool(view),
                ..
            } if view.call == call => Some(key_string(ItemKey::of(item))),
            _ => None,
        })
    });
    let answer_label = prompt.answer.as_ref().map(|answer| {
        let label = match (&answer.outgoing, &answer.delivery) {
            (Outgoing::Queued | Outgoing::Sending, Some(delivery)) => {
                delivery_label(delivery, &answer.outgoing)
            }
            _ => outgoing_label(&answer.outgoing),
        };
        let words = clean_line(&reply_text(prompt).unwrap_or_default());
        format!("{words} · {label}")
    });
    QuestionPanel {
        approval_id: prompt.id.0.to_string(),
        from: prompt
            .from
            .as_deref()
            .map(|from| clean_line(&format!("from subagent: {from}"))),
        call_key,
        questions: prompt
            .questions
            .iter()
            .map(|q| QuestionView {
                header: clean_line(&q.header),
                text: clean(&q.text),
                options: q
                    .options
                    .iter()
                    .map(|o| QuestionOptionView {
                        label: clean_line(&o.label),
                        description: clean(&o.description),
                        preview: o.preview.as_deref().map(clean),
                    })
                    .collect(),
                multi_select: q.multi_select,
            })
            .collect(),
        can_answer: question_unanswered(prompt),
        answer_label,
        answer: prompt.answer.as_ref().map(|a| outgoing_view(&a.outgoing)),
    }
}

fn agent_state(state: &SessionState) -> AgentState {
    match state {
        SessionState::Idle => AgentState::Idle,
        SessionState::AgentWorking => AgentState::Working,
        SessionState::BackgroundWork => AgentState::Working,
        SessionState::AwaitingApproval(_) => AgentState::AwaitingApproval,
        SessionState::Errored(_) => AgentState::Errored,
        SessionState::Stopped => AgentState::Stopped,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_present::sections::INPUT_LOST;
    use skywave_replica::{
        AgentView, AgentWork, Attention, FullView, Link, Outgoing, RuleScope, RuleSuggestion, Seq,
        TaskId,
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

    /// A question's panel carries every question and option as asked, and
    /// once this device answered, what it picked, not how it is sent.
    #[test]
    fn a_question_panel_shows_the_options_and_this_devices_answer() {
        let session = session_view(AgentWork::default(), Vec::new());
        let option = |label: &str, preview: Option<&str>| skywave_replica::QuestionOption {
            label: label.into(),
            description: format!("{label} bread"),
            preview: preview.map(str::to_owned),
        };
        let mut prompt = QuestionPrompt {
            id: skywave_replica::ApprovalId::new(),
            call: None,
            from: Some("Explore".into()),
            questions: vec![skywave_replica::Question {
                header: "Bread".into(),
                text: "Which bread?".into(),
                options: vec![option("Rye", None), option("Spelt", Some("| LOAF |"))],
                multi_select: false,
            }],
            answer: None,
            answers: Vec::new(),
        };
        let panel = question_panel(&prompt, &session);
        assert!(panel.can_answer);
        assert_eq!(panel.from.as_deref(), Some("from subagent: Explore"));
        assert_eq!(panel.answer_label, None);
        assert_eq!(
            panel.questions,
            [QuestionView {
                header: "Bread".into(),
                text: "Which bread?".into(),
                options: vec![
                    QuestionOptionView {
                        label: "Rye".into(),
                        description: "Rye bread".into(),
                        preview: None,
                    },
                    QuestionOptionView {
                        label: "Spelt".into(),
                        description: "Spelt bread".into(),
                        preview: Some("| LOAF |".into()),
                    },
                ],
                multi_select: false,
            }]
        );

        prompt.answer = Some(skywave_replica::Answer {
            decision: skywave_replica::Decision::Approve,
            rule: None,
            outgoing: Outgoing::Sending,
            delivery: None,
            retryable: false,
        });
        prompt.answers = vec![skywave_replica::QuestionAnswer {
            picked: vec![1],
            other: None,
        }];
        let panel = question_panel(&prompt, &session);
        assert!(!panel.can_answer);
        let label = panel.answer_label.unwrap();
        assert!(label.starts_with("you answered: Spelt · "), "{label}");
    }

    #[test]
    fn an_approval_whose_input_was_lost_says_so_up_front() {
        let session = session_view(AgentWork::default(), Vec::new());
        let prompt = |input| ApprovalPrompt {
            id: skywave_replica::ApprovalId::new(),
            call: None,
            from: None,
            tool: "write".into(),
            summary: "a.txt".into(),
            input: Some(input),
            suggestions: Vec::new(),
            shell: None,
            answer: None,
        };
        let panel = approval_panel(&prompt(FullView::Lost), &session);
        assert_eq!(panel.lost.as_deref(), Some(INPUT_LOST));
        assert_eq!(panel.input_label, None, "no blob to offer");

        // Control: a kept input is offered and nothing is said.
        let kept = FullView::Blob(skywave_replica::BlobView {
            id: skywave_replica::BlobId::new(),
            state: skywave_replica::BlobState::NotDownloaded { size: 2048 },
            change: None,
            pending: None,
        });
        let panel = approval_panel(&prompt(kept), &session);
        assert_eq!(panel.lost, None);
        assert_eq!(panel.input_label.as_deref(), Some("full input 2.0 KiB"));
    }

    /// The strip's link names the one rule it grants, or that there are
    /// rules to pick from; with none offered there is no link.
    #[test]
    fn an_approval_words_its_always_allow_link() {
        let session = session_view(AgentWork::default(), Vec::new());
        let rule = |label: &str, scope| RuleSuggestion {
            label: label.into(),
            scope,
        };
        let link = |suggestions| {
            let prompt = ApprovalPrompt {
                id: skywave_replica::ApprovalId::new(),
                call: None,
                from: None,
                tool: "Bash".into(),
                summary: "git push".into(),
                input: None,
                suggestions,
                shell: None,
                answer: None,
            };
            approval_panel(&prompt, &session).always_link
        };
        let one = link(vec![rule("Bash(git push:*)", RuleScope::Project)]);
        let one = one.unwrap();
        assert!(one.starts_with("Always allow Bash(git push:*) ("), "{one}");
        assert_eq!(
            link(vec![
                rule("Bash(git push:*)", RuleScope::Project),
                rule("Bash(*)", RuleScope::Session),
            ])
            .as_deref(),
            Some("Always allow…")
        );
        assert_eq!(link(Vec::new()), None);
    }

    /// The panel shows the gated call, but the request's own input (other
    /// than the call's) is what was lost; and a call whose body was kept
    /// but whose input was lost warns too.
    #[test]
    fn an_approval_of_a_call_warns_of_its_own_lost_input() {
        let kept = || {
            Some(FullView::Blob(skywave_replica::BlobView {
                id: skywave_replica::BlobId::new(),
                state: skywave_replica::BlobState::NotDownloaded { size: 2048 },
                change: None,
                pending: None,
            }))
        };
        let panel = |call_input: Option<FullView>, asked: Option<FullView>| {
            let call = skywave_replica::CallId::new();
            let mut session = session_view(AgentWork::default(), Vec::new());
            session.timeline = vec![TimelineItem::Logged {
                parent: None,
                seq: Seq(1),
                at: chrono::Utc::now(),
                context: session.context,
                entry: Entry::Tool(Box::new(skywave_replica::ToolView {
                    call,
                    name: "Edit".into(),
                    kind: skywave_replica::ToolKind::FileEdit,
                    title: "src/lib.rs".into(),
                    detail: None,
                    body: Some(skywave_replica::BodyView {
                        format: skywave_replica::BodyFormat::Diff,
                        preview: "-a\n+b".into(),
                        lines: 400,
                        full: kept(),
                    }),
                    input: call_input,
                    approval: None,
                    safety_check: None,
                    safety_feedback: None,
                    shell: None,
                    outcome: skywave_replica::ToolOutcome::Running {
                        since: chrono::Utc::now(),
                    },
                    subagent: None,
                })),
            }];
            let prompt = ApprovalPrompt {
                id: skywave_replica::ApprovalId::new(),
                call: Some(call),
                from: None,
                tool: "Edit".into(),
                summary: "src/lib.rs".into(),
                input: asked,
                suggestions: Vec::new(),
                shell: None,
                answer: None,
            };
            // The gated call is found through the session's pending prompt.
            session.pending_approval = Some(prompt.clone());
            let panel = approval_panel(&prompt, &session);
            assert_eq!(panel.title, "src/lib.rs", "the gated call shows");
            assert!(panel.gated_key.is_some(), "the gated call shows");
            panel.lost
        };
        assert_eq!(
            panel(kept(), Some(FullView::Lost)).as_deref(),
            Some(INPUT_LOST)
        );
        assert_eq!(
            panel(Some(FullView::Lost), None).as_deref(),
            Some(INPUT_LOST)
        );
        // Control: all kept, nothing said.
        assert_eq!(panel(kept(), kept()), None);
    }

    /// A gated call whose approval asked about an input other than the
    /// call's names that input in the panel; one asking what the call
    /// holds names nothing extra.
    #[test]
    fn an_approval_names_its_own_input_when_it_differs() {
        let panel = |asked: Option<FullView>| {
            let call = skywave_replica::CallId::new();
            let id = skywave_replica::ApprovalId::new();
            let mut session = session_view(AgentWork::default(), Vec::new());
            session.timeline = vec![TimelineItem::Logged {
                parent: None,
                seq: Seq(1),
                at: chrono::Utc::now(),
                context: session.context,
                entry: Entry::Tool(Box::new(skywave_replica::ToolView {
                    call,
                    name: "Bash".into(),
                    kind: skywave_replica::ToolKind::Shell,
                    title: "$ make".into(),
                    detail: None,
                    body: None,
                    input: None,
                    approval: Some(skywave_replica::ToolApproval {
                        id,
                        question: false,
                        status: ApprovalStatus::Pending,
                        answer: None,
                        input: asked.clone(),
                    }),
                    safety_check: None,
                    safety_feedback: None,
                    shell: None,
                    outcome: skywave_replica::ToolOutcome::Running {
                        since: chrono::Utc::now(),
                    },
                    subagent: None,
                })),
            }];
            let prompt = ApprovalPrompt {
                id,
                call: Some(call),
                from: None,
                tool: "Bash".into(),
                summary: "$ make".into(),
                input: asked,
                suggestions: Vec::new(),
                shell: None,
                answer: None,
            };
            session.pending_approval = Some(prompt.clone());
            approval_panel(&prompt, &session)
        };
        let asked = FullView::Blob(skywave_replica::BlobView {
            id: skywave_replica::BlobId::new(),
            state: skywave_replica::BlobState::NotDownloaded { size: 2048 },
            change: None,
            pending: None,
        });
        let shown = panel(Some(asked));
        assert_eq!(
            shown.asked_label.as_deref(),
            Some("approval input: differs from the call's · 2.0 KiB")
        );
        // Not offered as the call's own whole input.
        assert_eq!(shown.input_label, None);
        // Control: nothing asked beyond the call, nothing named.
        assert_eq!(panel(None).asked_label, None);
    }

    /// Background work on an idle turn shows as working, and offers no
    /// interrupt; a working turn is the control.
    #[test]
    fn background_work_shows_working_without_interrupt() {
        let mut session = session_view(AgentWork::default(), Vec::new());
        session.state = SessionState::BackgroundWork;
        let screen = screen_of(session.clone());
        assert_eq!(screen.now.state, AgentState::Working);
        assert_eq!(screen.now.state_label, "background work running");
        assert!(!screen.can_interrupt);
        assert_eq!(screen.now.stop, None);

        session.state = SessionState::AgentWorking;
        let screen = screen_of(session);
        assert_eq!(screen.now.state_label, "agent working");
        assert!(screen.can_interrupt);
        assert!(screen.now.stop.is_some());
    }
}

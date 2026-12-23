//! The session page's mapping: intents to calls of its controller, and its
//! screen to [`SessionShown`].

use std::time::Instant;

use skywave_pages::pages::session::{
    AgentSettings, ApprovalAsk, Ask, Attachments, BackgroundWork, ContextRow as PageContextRow,
    Contexts, Frame, GivenAnswer, Now, NowState, Preview, QuestionAsk, QuestionPart, SafetyCheck,
    SessionModules, SessionPage, SessionScreen, Shown, StopTarget as PageStopTarget, ViewKind,
};
use skywave_present::sections::ItemKey;
use skywave_replica::attachment::{AttachSource, Attached};
use skywave_replica::{Seq, TaskId};

use super::forward::PageIntent;
use super::session_info::info_field;
use super::{Out, Shared};
use crate::intents;
use crate::item_row::{blob_facts, format_view, key_string, line_style_view, outgoing_view};
use crate::screen::{effort_view, mode_view};
use crate::signals::{
    AgentSettingsView, AgentState, AskView, AttachmentsView, BackgroundWorkView, ComposerFile,
    ComposerImage, ContextRow, ContextsView, EffortOption, GivenAnswerView, LoopRow, ModeOption,
    ModelOption, NoteView, NowBackground, NowOffline, NowStep, NowStop, NowStrip, OwnAnswerView,
    PastedImage, QuestionChoiceView, QuestionPartView, SafetyCheckView, SectionLine, SectionView,
    SessionApprovalView, SessionFrameView, SessionIntent, SessionQuestionView, SessionShown,
    SessionViewKind, ShownView, StopHeadings, StopTarget, SubagentHeaderView, TaskRow, ViewTab,
    count,
};

impl PageIntent for SessionIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            SessionIntent::Open { epoch, .. } => Some(*epoch),
            SessionIntent::Close { .. }
            | SessionIntent::SetMode { .. }
            | SessionIntent::SetModel { .. }
            | SessionIntent::SetEffort { .. }
            | SessionIntent::SetSafetyCheck { .. }
            | SessionIntent::Rename { .. }
            | SessionIntent::SetArchived { .. }
            | SessionIntent::CreateLike { .. }
            | SessionIntent::StopAgent { .. }
            | SessionIntent::StopTask { .. }
            | SessionIntent::NewContext { .. }
            | SessionIntent::SwitchContext { .. }
            | SessionIntent::MoveContext { .. }
            | SessionIntent::DiscardMove { .. }
            | SessionIntent::ViewContext { .. }
            | SessionIntent::ShowView { .. }
            | SessionIntent::ViewSubagent { .. }
            | SessionIntent::Interrupt { .. }
            | SessionIntent::RetryLink { .. }
            | SessionIntent::Resolve { .. }
            | SessionIntent::TrustAndApprove { .. }
            | SessionIntent::Pick { .. }
            | SessionIntent::WriteAnswer { .. }
            | SessionIntent::SendAnswers { .. }
            | SessionIntent::AttachFiles { .. }
            | SessionIntent::AttachImageBytes { .. }
            | SessionIntent::DetachImage { .. }
            | SessionIntent::DetachFile { .. } => None,
        }
    }
}

/// Answers one session intent with the page's screen, or its failure. Nothing
/// while the page is closed or its session is not on this device.
pub(crate) fn handle(
    shared: &Shared,
    page: &mut SessionPage,
    intent: SessionIntent,
    now: Instant,
) -> Vec<Out> {
    let shown = match screen(shared, page, intent, now) {
        Ok(screen) => screen.map(shown),
        Err(message) => Some(SessionShown::Failed { message }),
    };
    shown.map(Out::Session).into_iter().collect()
}

fn screen(
    shared: &Shared,
    page: &mut SessionPage,
    intent: SessionIntent,
    now: Instant,
) -> Result<Option<SessionScreen>, String> {
    let modules = modules(shared);
    let session = |id: &str| intents::id("session", id);
    let asked = |id: &str| intents::id("approval", id);
    let context = |id: &str| intents::id("context", id);
    let answer = match intent {
        SessionIntent::Open {
            epoch: _,
            visit,
            session_id,
        } => return Ok(page.open(visit, session(&session_id)?, now, modules)),
        SessionIntent::Close { visit } => {
            page.close(visit, now, modules);
            return Ok(None);
        }
        SessionIntent::SetMode { session_id, mode } => page.set_mode(
            session(&session_id)?,
            intents::permission_mode(mode),
            modules,
        ),
        SessionIntent::SetModel { session_id, model } => {
            page.set_model(session(&session_id)?, &model, modules)
        }
        SessionIntent::SetEffort { session_id, effort } => {
            page.set_effort(session(&session_id)?, intents::effort(effort), modules)
        }
        SessionIntent::SetSafetyCheck { session_id, on } => {
            page.set_safety_check(session(&session_id)?, on, modules)
        }
        SessionIntent::Rename { session_id, name } => {
            page.rename(session(&session_id)?, &name, modules)
        }
        SessionIntent::SetArchived {
            session_id,
            archived,
        } => page.set_archived(session(&session_id)?, archived, modules),
        SessionIntent::CreateLike { session_id } => {
            page.create_like(session(&session_id)?, now, modules)
        }
        SessionIntent::StopAgent { session_id } => page.stop_agent(session(&session_id)?, modules),
        SessionIntent::StopTask {
            session_id,
            task_id,
        } => page.stop_task(session(&session_id)?, &TaskId(task_id), modules),
        SessionIntent::NewContext { session_id } => {
            page.new_context(session(&session_id)?, modules)
        }
        SessionIntent::SwitchContext {
            session_id,
            context_id,
        } => page.switch_context(session(&session_id)?, context(&context_id)?, modules),
        SessionIntent::MoveContext {
            session_id,
            context_id,
        } => page.move_context(session(&session_id)?, context(&context_id)?, modules),
        SessionIntent::DiscardMove {
            session_id,
            context_id,
        } => page.discard_move(session(&session_id)?, context(&context_id)?, modules),
        SessionIntent::ViewContext {
            session_id,
            context_id,
        } => page.view_context(
            session(&session_id)?,
            context_id.as_deref().map(context).transpose()?,
            modules,
        ),
        SessionIntent::ShowView { session_id, view } => {
            page.show_view(session(&session_id)?, view.into(), now, modules)
        }
        SessionIntent::ViewSubagent { session_id, call } => {
            page.view_subagent(session(&session_id)?, intents::id("call", &call)?, modules)
        }
        SessionIntent::Interrupt { session_id } => page.interrupt(session(&session_id)?, modules),
        SessionIntent::RetryLink { session_id } => page.retry_link(session(&session_id)?, modules),
        SessionIntent::Resolve {
            session_id,
            approval_id,
            decision,
            rule,
        } => page.resolve(
            session(&session_id)?,
            asked(&approval_id)?,
            intents::decision(decision),
            intents::rule(rule)?,
            modules,
        ),
        SessionIntent::TrustAndApprove {
            session_id,
            approval_id,
            rules,
        } => page.trust_and_approve(session(&session_id)?, asked(&approval_id)?, rules, modules),
        SessionIntent::Pick {
            session_id,
            question_id,
            part,
            option,
            on,
        } => page.pick(
            session(&session_id)?,
            asked(&question_id)?,
            position(part),
            position(option),
            on,
            modules,
        ),
        SessionIntent::WriteAnswer {
            session_id,
            question_id,
            part,
            rev,
            text,
        } => page.write_answer(
            session(&session_id)?,
            asked(&question_id)?,
            position(part),
            rev,
            &text,
            modules,
        ),
        SessionIntent::SendAnswers {
            session_id,
            question_id,
        } => page.send_answers(session(&session_id)?, asked(&question_id)?, modules),
        SessionIntent::AttachFiles { session_id, paths } => {
            let sources = paths
                .into_iter()
                .map(|path| AttachSource::File(path.into()));
            page.attach(session(&session_id)?, sources.collect(), modules)
        }
        SessionIntent::AttachImageBytes {
            session_id,
            image: PastedImage { bytes },
        } => page.attach(
            session(&session_id)?,
            vec![AttachSource::Bytes(bytes)],
            modules,
        ),
        SessionIntent::DetachImage { session_id, sha256 } => page.detach_image(
            session(&session_id)?,
            sha256.parse().map_err(|_| "bad image hash".to_owned())?,
            modules,
        ),
        SessionIntent::DetachFile { session_id, name } => {
            page.detach_file(session(&session_id)?, name, modules)
        }
    };
    answer.map_err(|error| error.to_string())
}

/// A position in a list, as Dart names it.
fn position(at: u32) -> usize {
    usize::try_from(at).unwrap_or(usize::MAX)
}

/// Hands the page what preparation `req` made, whether or not it is open on the
/// session it was for; the page if that changed it.
pub(crate) fn attachment_prepared(
    shared: &Shared,
    page: &mut SessionPage,
    req: u64,
    prepared: Result<Attached, String>,
    now: Instant,
) -> Option<Out> {
    page.attachment_prepared(req, prepared, now, modules(shared))
        .map(shown)
        .map(Out::Session)
}

/// The page if the replica's change changed it, for a follow; `None` while
/// closed.
pub(crate) fn refresh(shared: &Shared, page: &mut SessionPage, now: Instant) -> Option<Out> {
    page.synced(now, modules(shared))
        .map(shown)
        .map(Out::Session)
}

fn modules(shared: &Shared) -> SessionModules<'_> {
    SessionModules { core: &shared.core }
}

fn shown(screen: SessionScreen) -> SessionShown {
    SessionShown::Page {
        session_id: screen.session.0.to_string(),
        frame: Box::new(frame_view(screen.frame)),
        shown: Box::new(shown_view(screen.shown)),
        contexts: Box::new(contexts_view(screen.contexts)),
        now: Box::new(now_strip(screen.now)),
        ask: screen.ask.map(ask_view),
        attachments: attachments_view(screen.attachments),
        work: Box::new(work_view(screen.work)),
        agent: Box::new(agent_view(screen.agent)),
        safety_check: safety_check_view(screen.safety_check),
    }
}

fn attachments_view(attachments: Attachments) -> AttachmentsView {
    AttachmentsView {
        images: attachments
            .images
            .into_iter()
            .map(|image| ComposerImage {
                sha256: image.sha256.to_string(),
                path: image.path.display().to_string(),
                size_label: image.size_label,
            })
            .collect(),
        files: attachments
            .files
            .into_iter()
            .map(|file| ComposerFile {
                name: file.name,
                size_label: file.size_label,
                replaces: file.replaces,
            })
            .collect(),
        preparing: count(attachments.preparing),
        refusals: attachments.refusals,
    }
}

fn shown_view(shown: Shown) -> ShownView {
    match shown {
        Shown::Session { view, tabs } => ShownView::Session {
            view: view.into(),
            tabs: tabs
                .into_iter()
                .map(|tab| ViewTab {
                    kind: tab.kind.into(),
                    label: tab.label.to_owned(),
                })
                .collect(),
        },
        Shown::Subagent(subagent) => ShownView::Subagent {
            subagent: SubagentHeaderView {
                call: subagent.call.0.to_string(),
                title: subagent.title,
                trail: subagent.trail,
                status_label: subagent.status_label,
                live: subagent.live,
                task_id: subagent.task.map(|task| task.0),
            },
        },
    }
}

impl From<ViewKind> for SessionViewKind {
    fn from(view: ViewKind) -> SessionViewKind {
        match view {
            ViewKind::Chat => SessionViewKind::Chat,
            ViewKind::Shell => SessionViewKind::Shell,
            ViewKind::Screen => SessionViewKind::Screen,
        }
    }
}

impl From<SessionViewKind> for ViewKind {
    fn from(view: SessionViewKind) -> ViewKind {
        match view {
            SessionViewKind::Chat => ViewKind::Chat,
            SessionViewKind::Shell => ViewKind::Shell,
            SessionViewKind::Screen => ViewKind::Screen,
        }
    }
}

fn frame_view(frame: Frame) -> SessionFrameView {
    SessionFrameView {
        title: frame.title,
        rename_initial: frame.rename_initial,
        rename: frame.rename.map(|note| NoteView {
            label: note.label,
            failed: note.failed,
        }),
        workdir: frame.workdir,
        workdir_name: frame.workdir_name,
        archived: frame.archived,
        archived_label: frame.archived_label,
        can_create_here: frame.can_create_here,
        can_stop: frame.can_stop,
        stop_label: frame.stop_label,
        usage: frame.usage.into_iter().map(info_field).collect(),
        rules: frame.rules,
        rules_label: frame.rules_label,
    }
}

fn contexts_view(contexts: Contexts) -> ContextsView {
    ContextsView {
        rows: contexts.rows.into_iter().map(context_row).collect(),
        current_label: contexts.current_label,
        can_start: contexts.can_start,
        start_label: contexts.start_label,
        switch_label: contexts.switch_label,
        viewing_hint: contexts.viewing_hint,
    }
}

fn context_row(row: PageContextRow) -> ContextRow {
    ContextRow {
        context_id: row.id.0.to_string(),
        label: row.label,
        current: row.current,
        outgoing_label: row.outgoing_label,
        moved_to_session_id: row.moved_to.map(|to| to.0.to_string()),
        moved_label: row.moved_label,
        can_switch: row.can_switch,
        can_view: row.can_view,
        can_move: row.can_move,
        move_refusal: row.move_refusal,
        move_warning: row.move_warning,
        can_discard_move: row.can_discard_move,
    }
}

fn now_strip(now: Now) -> NowStrip {
    NowStrip {
        state: now.state.into(),
        state_label: now.state_label,
        step: now.step.map(|step| NowStep {
            tool: step.tool,
            text: step.text,
        }),
        usage_label: now.usage_label,
        background: now.background.map(|background| NowBackground {
            count: count(background.count),
            label: background.label,
        }),
        stop: now.stop.map(|stop| NowStop {
            target: match stop.target {
                PageStopTarget::Interrupt => StopTarget::Interrupt,
                PageStopTarget::Task(task) => StopTarget::Task { task_id: task.0 },
            },
            label: stop.label,
            busy: stop.busy,
            refused: stop.refused,
        }),
        can_interrupt: now.can_interrupt,
        interrupt_refusal: now.interrupt_refusal,
        offline: now.offline.map(|offline| NowOffline {
            label: offline.label,
            queued_label: offline.queued_label,
            can_retry: offline.can_retry,
        }),
    }
}

impl From<NowState> for AgentState {
    fn from(state: NowState) -> AgentState {
        match state {
            NowState::Idle => AgentState::Idle,
            NowState::Creating => AgentState::Creating,
            NowState::Working => AgentState::Working,
            NowState::AwaitingApproval => AgentState::AwaitingApproval,
            NowState::Errored => AgentState::Errored,
            NowState::Stopped => AgentState::Stopped,
        }
    }
}

fn ask_view(ask: Ask) -> AskView {
    match ask {
        Ask::Approval(approval) => AskView::Approval {
            approval: Box::new(approval_view(*approval)),
        },
        Ask::Question(question) => AskView::Question {
            question: Box::new(question_view(*question)),
        },
    }
}

fn approval_view(ask: ApprovalAsk) -> SessionApprovalView {
    SessionApprovalView {
        approval_id: ask.approval.0.to_string(),
        from: ask.from,
        call_key: ask.call.map(call_key),
        tool: ask.tool,
        title: ask.title,
        detail: ask.detail,
        preview: ask.preview.map(preview_view),
        input_label: ask.input_label,
        asked_label: ask.asked_label,
        lost: ask.lost.map(str::to_owned),
        can_answer: ask.can_answer,
        rules: ask.rules,
        always_label: ask.always_label,
        commands: ask.commands,
        answer: ask.answer.map(answer_view),
    }
}

fn question_view(ask: QuestionAsk) -> SessionQuestionView {
    SessionQuestionView {
        question_id: ask.question.0.to_string(),
        from: ask.from,
        call_key: ask.call.map(call_key),
        parts: ask.parts.into_iter().map(part_view).collect(),
        one_tap: ask.one_tap,
        can_answer: ask.can_answer,
        can_send: ask.can_send,
        answer: ask.answer.map(answer_view),
    }
}

fn part_view(part: QuestionPart) -> QuestionPartView {
    QuestionPartView {
        header: part.header,
        text: part.text,
        options: part
            .options
            .into_iter()
            .map(|choice| QuestionChoiceView {
                label: choice.label,
                description: choice.description,
                preview: choice.preview,
                picked: choice.picked,
            })
            .collect(),
        multi_select: part.multi_select,
        own: OwnAnswerView {
            text: part.own.text,
            rev: part.own.rev,
        },
    }
}

/// The timeline row of the call logged at `seq`.
fn call_key(seq: Seq) -> String {
    key_string(ItemKey::Logged(seq))
}

fn answer_view(answer: GivenAnswer) -> GivenAnswerView {
    GivenAnswerView {
        label: answer.label,
        outgoing: outgoing_view(&answer.outgoing),
    }
}

/// A preview as the timeline's sections are shown.
fn preview_view(preview: Preview) -> SectionView {
    SectionView {
        format: format_view(preview.format),
        numbered: preview.numbered,
        first_line: 1,
        input: false,
        label: None,
        lines: preview
            .lines
            .into_iter()
            .map(|line| SectionLine {
                text: line.text,
                style: line_style_view(line.style),
            })
            .collect(),
        markdown: Vec::new(),
        note: preview.note,
        blob: preview.blob.as_ref().map(blob_facts),
        cut_short: false,
    }
}

fn work_view(work: BackgroundWork) -> BackgroundWorkView {
    BackgroundWorkView {
        label: work.label,
        tasks: work
            .tasks
            .into_iter()
            .map(|task| TaskRow {
                task_id: task.id.0,
                depth: count(task.depth),
                kind_label: task.kind_label.to_owned(),
                title: task.title,
                ambient_label: task.ambient_label.map(str::to_owned),
                stop_label: task.stop_label,
                can_stop: task.can_stop,
                call: task.call.map(|call| call.0.to_string()),
            })
            .collect(),
        loops: work
            .loops
            .into_iter()
            .map(|row| LoopRow {
                when: row.when,
                repeat_label: row.repeat_label.to_owned(),
                prompt: row.prompt,
                saved_label: row.saved_label.map(str::to_owned),
            })
            .collect(),
        loops_note: work.loops_note.map(str::to_owned),
        empty_label: work.empty_label.to_owned(),
        stop_warning: work.stop_warning,
        stop_headings: StopHeadings {
            stop_agent: work.stop_headings.stop_agent.to_owned(),
            new_context: work.stop_headings.new_context.to_owned(),
            switch_context: work.stop_headings.switch_context.to_owned(),
            stop_task: work.stop_headings.stop_task.to_owned(),
        },
    }
}

fn agent_view(agent: AgentSettings) -> AgentSettingsView {
    AgentSettingsView {
        mode_label: agent.mode_label,
        model_label: agent.model_label,
        effort_label: agent.effort_label,
        pill_label: agent.pill_label,
        pill_short: agent.pill_short,
        model_name: agent.model_name,
        mode_refusal: agent.mode_refusal,
        model_refusal: agent.model_refusal,
        effort_refusal: agent.effort_refusal,
        modes: agent
            .modes
            .into_iter()
            .map(|option| ModeOption {
                mode: mode_view(option.mode),
                label: option.label.to_owned(),
                detail: option.detail.to_owned(),
                unasked: option.unasked,
                needs_confirmation: option.needs_confirmation,
                current: option.current,
                pending: option.pending,
            })
            .collect(),
        models: agent
            .models
            .into_iter()
            .map(|option| ModelOption {
                id: option.id,
                label: option.label,
                detail: option.detail,
                current: option.current,
                pending: option.pending,
            })
            .collect(),
        efforts: agent
            .efforts
            .into_iter()
            .map(|option| EffortOption {
                effort: effort_view(option.effort),
                label: option.label.to_owned(),
                current: option.current,
                pending: option.pending,
            })
            .collect(),
    }
}

fn safety_check_view(check: SafetyCheck) -> SafetyCheckView {
    SafetyCheckView {
        label: check.label,
        turn_on: check.turn_on,
        on: check.on,
        pending: check.pending,
        refusal: check.refusal,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{
        CallId, CommandKind, DeviceId, Effort, Event, EventBatch, EventKind, HelloResponse,
        PermissionMode, RuleScope, RuleSuggestion, SessionState, ToolCall, ToolDisplay, ToolKind,
    };
    use skywave_replica::model::{AttachedFile, AttachedImage};
    use skywave_replica::{
        Action, ApprovalId, BackgroundTask, ContentHash, ContextId, Decision, ImageType,
        LinkReport, PageAnswer, PairedLink, Question, QuestionAnswer, QuestionOption,
        Request as CoreRequest, SessionId, SyncReport, TaskKind,
    };

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked};
    use super::*;
    use crate::signals::{
        ApprovalsIntent, DecisionView, EffortView, LinkIntent, ListKindView, PermissionModeView,
        SessionInfoIntent, SessionsIntent,
    };

    fn answer(synced: &mut Synced, intent: SessionIntent) -> Vec<Out> {
        synced.worker.answer(Request::Session(intent))
    }

    fn open(session: SessionId) -> SessionIntent {
        SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
        }
    }

    /// The batch that logs `kind` as event `seq` of `session`.
    fn logged(session: SessionId, seq: u64, kind: EventKind) -> LinkReport {
        LinkReport::Batch(EventBatch {
            from: Seq(seq),
            events: vec![Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(session),
                kind,
            }],
        })
    }

    /// An online worker with one session, and no page open.
    fn synced() -> (Synced, SessionId) {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let session = SessionId::new();
        let created = EventKind::SessionCreated {
            workdir: "/srv/work".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        synced.report(logged(session, 1, created));
        (synced, session)
    }

    /// The mode's label, of a page that is the first of `outs`.
    fn mode(outs: &[Out]) -> &str {
        match outs.first() {
            Some(Out::Session(SessionShown::Page { agent, .. })) => &agent.mode_label,
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    fn queued(synced: &Synced) -> Vec<CommandKind> {
        let pending = synced.replica.core.seam().pending_outbox().unwrap();
        pending.into_iter().map(|e| e.command.kind).collect()
    }

    #[test]
    fn it_shows_its_session_and_follows_what_sync_brings() {
        let (mut synced, session) = synced();
        let outs = answer(&mut synced, open(session));
        let [Out::Session(SessionShown::Page { session_id, .. })] = &outs[..] else {
            panic!("expected the page, got {outs:?}");
        };
        assert_eq!(*session_id, session.0.to_string());
        assert_eq!(mode(&outs), "mode unknown");

        let plan = EventKind::PermissionModeChanged {
            mode: PermissionMode::Plan,
            answers: None,
        };
        let outs = synced.worker.answer(linked(logged(session, 2, plan)));
        assert_eq!(mode(&outs), "plan");
        assert_eq!(outs.len(), 1, "{outs:?}");
        assert_eq!(synced.worker.answer(Request::ReplicaChanged), []);
    }

    #[test]
    fn each_switch_is_queued_and_moves_the_info_page() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        synced
            .worker
            .answer(Request::SessionInfo(SessionInfoIntent::Open {
                epoch: 0,
                visit: 1,
                session_id: session_id.clone(),
            }));
        answer(&mut synced, open(session));
        let set_mode = SessionIntent::SetMode {
            session_id: session_id.clone(),
            mode: PermissionModeView::DontAsk,
        };
        let outs = answer(&mut synced, set_mode);
        assert_eq!(mode(&outs), "unknown → don't ask");
        assert!(matches!(&outs[1..], [Out::SessionInfo(_)]), "{outs:?}");
        for intent in [
            SessionIntent::SetModel {
                session_id: session_id.clone(),
                model: "opus".into(),
            },
            SessionIntent::SetEffort {
                session_id: session_id.clone(),
                effort: EffortView::XHigh,
            },
            SessionIntent::SetSafetyCheck {
                session_id,
                on: true,
            },
        ] {
            answer(&mut synced, intent);
        }
        assert_eq!(
            queued(&synced),
            [
                CommandKind::SetPermissionMode {
                    session_id: session,
                    mode: PermissionMode::DontAsk,
                },
                CommandKind::SetModel {
                    session_id: session,
                    model: "opus".into(),
                },
                CommandKind::SetEffort {
                    session_id: session,
                    effort: Effort::XHigh,
                },
                CommandKind::SetSafetyCheck {
                    session_id: session,
                    on: true,
                },
            ]
        );
    }

    #[test]
    fn the_frame_and_the_work_are_changed_from_the_page() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        let tasks = EventKind::BackgroundTasksChanged {
            tasks: vec![BackgroundTask {
                id: TaskId("t1".into()),
                kind: TaskKind::Shell,
                title: "npm test".into(),
                parent: None,
                call: None,
                ambient: false,
            }],
        };
        synced.report(logged(session, 2, tasks));
        synced
            .replica
            .core
            .dispatch(Action::OpenSession(session))
            .unwrap();
        answer(&mut synced, open(session));

        let page = |outs: &[Out]| match outs.first() {
            Some(Out::Session(SessionShown::Page { frame, work, .. })) => {
                (frame.clone(), work.clone())
            }
            _ => panic!("expected the page, got {outs:?}"),
        };
        let rename = SessionIntent::Rename {
            session_id: session_id.clone(),
            name: "better".into(),
        };
        let outs = answer(&mut synced, rename);
        let (frame, _) = page(&outs);
        assert_eq!(frame.title, "better");
        assert_eq!(frame.rename.unwrap().label, "queued");

        let archive = SessionIntent::SetArchived {
            session_id: session_id.clone(),
            archived: true,
        };
        let outs = answer(&mut synced, archive);
        assert!(page(&outs).0.archived);

        let stop_task = SessionIntent::StopTask {
            session_id: session_id.clone(),
            task_id: "t1".into(),
        };
        let outs = answer(&mut synced, stop_task);
        let (_, work) = page(&outs);
        assert_eq!(work.label.as_deref(), Some("1 background task"));
        assert_eq!(work.tasks[0].stop_label.as_deref(), Some("queued"));
        assert!(!work.tasks[0].can_stop);

        let stop_agent = SessionIntent::StopAgent {
            session_id: session_id.clone(),
        };
        let outs = answer(&mut synced, stop_agent);
        assert_eq!(page(&outs).0.stop_label.as_deref(), Some("stop queued"));
        answer(&mut synced, SessionIntent::CreateLike { session_id });
        assert!(matches!(
            &queued(&synced)[..],
            [
                CommandKind::RenameSession { .. },
                CommandKind::SetSessionArchived { archived: true, .. },
                CommandKind::StopTask { .. },
                CommandKind::StopSession { .. },
                CommandKind::CreateSession { .. },
            ]
        ));
    }

    /// The contexts, of a page that is the first of `outs`.
    fn contexts(outs: &[Out]) -> &ContextsView {
        match outs.first() {
            Some(Out::Session(SessionShown::Page { contexts, .. })) => contexts,
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    #[test]
    fn the_contexts_are_changed_from_the_page() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        let said = EventKind::UserMessage {
            device_id: DeviceId::new(),
            text: "fix it".into(),
            attachments: Vec::new(),
        };
        synced.report(logged(session, 2, said));
        let working = EventKind::SessionStateChanged(SessionState::AgentWorking);
        synced.report(logged(session, 3, working));
        let answered = EventKind::AgentMessage {
            parent: None,
            text: "done".into(),
            full: None,
        };
        synced.report(logged(session, 4, answered));
        synced
            .replica
            .core
            .dispatch(Action::OpenSession(session))
            .unwrap();
        answer(&mut synced, open(session));
        let start = ContextId::first_of(session).0.to_string();

        let new = SessionIntent::NewContext {
            session_id: session_id.clone(),
        };
        let outs = answer(&mut synced, new);
        let shown = contexts(&outs);
        assert_eq!(shown.start_label, "new context queued");
        assert_eq!(shown.rows[0].context_id, start);
        assert!(shown.rows[0].can_switch && shown.rows[1].current);

        let view = |context_id: Option<&str>| SessionIntent::ViewContext {
            session_id: session_id.clone(),
            context_id: context_id.map(str::to_owned),
        };
        let outs = answer(&mut synced, view(Some(&start)));
        assert!(contexts(&outs).viewing_hint.is_some());
        let outs = answer(&mut synced, view(None));
        assert_eq!(contexts(&outs).viewing_hint, None);

        let move_it = SessionIntent::MoveContext {
            session_id: session_id.clone(),
            context_id: start.clone(),
        };
        let outs = answer(&mut synced, move_it);
        assert!(contexts(&outs).rows[0].can_discard_move);
        let discard = SessionIntent::DiscardMove {
            session_id: session_id.clone(),
            context_id: start.clone(),
        };
        let outs = answer(&mut synced, discard);
        assert!(!contexts(&outs).rows[0].can_discard_move);

        let switch = SessionIntent::SwitchContext {
            session_id: session_id.clone(),
            context_id: start,
        };
        let outs = answer(&mut synced, switch);
        assert!(contexts(&outs).rows[0].current);
        assert!(matches!(
            &queued(&synced)[..],
            [
                CommandKind::ClearContext { .. },
                CommandKind::SwitchContext { .. },
            ]
        ));

        let unknown = SessionIntent::SwitchContext {
            session_id,
            context_id: "c1".into(),
        };
        let failed = Out::Session(SessionShown::Failed {
            message: "not a context id: \"c1\"".into(),
        });
        assert_eq!(answer(&mut synced, unknown), [failed]);
    }

    /// The view shown, of a page that is the first of `outs`.
    fn view(outs: &[Out]) -> &ShownView {
        match outs.first() {
            Some(Out::Session(SessionShown::Page { shown, .. })) => shown,
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    /// The tab shown, of a page that is the first of `outs`, and those offered.
    fn tabs(outs: &[Out]) -> (SessionViewKind, Vec<SessionViewKind>) {
        match view(outs) {
            ShownView::Session { view, tabs } => (*view, tabs.iter().map(|tab| tab.kind).collect()),
            ShownView::Subagent { .. } => panic!("expected the session's view, got {outs:?}"),
        }
    }

    #[test]
    fn the_views_are_changed_from_the_page() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        // One whose log is behind the replica's would be refused.
        synced.report(LinkReport::Hello(HelloResponse {
            head: Seq(1),
            shell: true,
            ..hello()
        }));
        let agent = CallId::new();
        let launch = EventKind::ToolCall(ToolCall {
            call: Some(agent),
            parent: None,
            name: "Agent".into(),
            display: ToolDisplay {
                kind: ToolKind::Subagent,
                title: "Explore sync".into(),
                detail: None,
                body: None,
            },
            input: None,
        });
        synced.report(logged(session, 2, launch));
        synced
            .replica
            .core
            .dispatch(Action::OpenSession(session))
            .unwrap();
        answer(&mut synced, open(session));

        let show = |view| SessionIntent::ShowView {
            session_id: session_id.clone(),
            view,
        };
        let chat = SessionViewKind::Chat;
        let shell = SessionViewKind::Shell;
        let outs = answer(&mut synced, show(SessionViewKind::Screen));
        assert_eq!(tabs(&outs), (chat, vec![chat, shell]), "not offered");
        let outs = answer(&mut synced, show(shell));
        assert_eq!(tabs(&outs), (shell, vec![chat, shell]));

        let steps = |call: String| SessionIntent::ViewSubagent {
            session_id: session_id.clone(),
            call,
        };
        let outs = answer(&mut synced, steps(agent.0.to_string()));
        let ShownView::Subagent { subagent } = view(&outs) else {
            panic!("expected the subagent's view, got {outs:?}");
        };
        assert_eq!(subagent.call, agent.0.to_string());
        assert_eq!(subagent.title, "Explore sync");

        let failed = Out::Session(SessionShown::Failed {
            message: "not a call id: \"c1\"".into(),
        });
        assert_eq!(answer(&mut synced, steps("c1".into())), [failed]);
    }

    /// The Now strip, of a page that is the first of `outs`.
    fn now(outs: &[Out]) -> &NowStrip {
        match outs.first() {
            Some(Out::Session(SessionShown::Page { now, .. })) => now,
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    #[test]
    fn an_interrupt_is_queued_and_moves_the_link_page() {
        let (mut synced, session) = synced();
        let works = EventKind::SessionStateChanged(SessionState::AgentWorking);
        synced.report(logged(session, 2, works));
        // Online, the link page has no word of what is queued.
        synced.report(LinkReport::Shown(PairedLink::CatchingUp {
            have: Seq(2),
            server: Seq(9),
        }));
        synced
            .worker
            .answer(Request::Link(LinkIntent::Open { epoch: 0, visit: 1 }));
        let outs = answer(&mut synced, open(session));
        let strip = now(&outs);
        assert_eq!(strip.state, AgentState::Working);
        assert!(strip.can_interrupt);
        let stop = strip.stop.as_ref().unwrap();
        assert_eq!((&stop.target, stop.busy), (&StopTarget::Interrupt, false));

        let interrupt = SessionIntent::Interrupt {
            session_id: session.0.to_string(),
        };
        let outs = answer(&mut synced, interrupt);
        let strip = now(&outs);
        assert!(!strip.can_interrupt);
        assert!(strip.stop.as_ref().unwrap().busy);
        assert!(matches!(&outs[1..], [Out::Link(_)]), "{outs:?}");
        assert_eq!(
            queued(&synced),
            [CommandKind::Interrupt {
                session_id: session
            }]
        );
    }

    #[test]
    fn a_retry_on_the_strip_reaches_the_engine() {
        let (mut synced, session) = synced();
        answer(&mut synced, open(session));
        let down = LinkReport::Shown(PairedLink::Reconnecting {
            attempt: 1,
            retry_at: chrono::Utc::now(),
            offline_since: chrono::Utc::now(),
            reason: skywave_replica::LinkFailure::Unreachable,
        });
        let outs = synced.worker.answer(linked(down));
        let offline = now(&outs).offline.as_ref().unwrap();
        assert_eq!(offline.label, "Offline · server unreachable");
        assert!(offline.can_retry);

        synced.requests.try_iter().for_each(drop);
        let retry = SessionIntent::RetryLink {
            session_id: session.0.to_string(),
        };
        answer(&mut synced, retry);
        assert!(
            synced
                .requests
                .try_iter()
                .any(|request| matches!(request, skywave_replica::Request::RetryNow))
        );
    }

    #[test]
    fn a_rename_on_the_session_list_reaches_the_page() {
        let (mut synced, session) = synced();
        synced
            .worker
            .answer(Request::Sessions(SessionsIntent::Open {
                epoch: 0,
                visit: 1,
                list: ListKindView::Active,
            }));
        answer(&mut synced, open(session));
        let rename = SessionsIntent::Rename {
            session_id: session.0.to_string(),
            name: "better".into(),
        };
        let outs = synced.worker.answer(Request::Sessions(rename));
        assert!(outs.iter().any(|out| matches!(
            out,
            Out::Session(SessionShown::Page { frame, .. }) if frame.title == "better"
        )));
    }

    /// [`synced`] with `kind` logged, the core's screen on the session and the
    /// session, link and approvals pages open. Online, the link page has no word
    /// of what is queued, so it catches up.
    fn asked(kind: EventKind) -> (Synced, SessionId, Vec<Out>) {
        let (mut synced, session) = synced();
        synced.report(logged(session, 2, kind));
        synced.report(LinkReport::Shown(PairedLink::CatchingUp {
            have: Seq(2),
            server: Seq(9),
        }));
        let open_session = Action::OpenSession(session);
        synced.replica.core.dispatch(open_session).unwrap();
        for request in [
            Request::Link(LinkIntent::Open { epoch: 0, visit: 1 }),
            Request::Approvals(ApprovalsIntent::Open { epoch: 0, visit: 1 }),
        ] {
            synced.worker.answer(request);
        }
        let outs = answer(&mut synced, open(session));
        (synced, session, outs)
    }

    /// What the agent asks, of a page that is the first of `outs`.
    fn ask(outs: &[Out]) -> &AskView {
        match outs.first() {
            Some(Out::Session(SessionShown::Page { ask: Some(ask), .. })) => ask,
            _ => panic!("expected an ask, got {outs:?}"),
        }
    }

    fn approval(outs: &[Out]) -> &SessionApprovalView {
        match ask(outs) {
            AskView::Approval { approval } => approval,
            AskView::Question { .. } => panic!("expected an approval, got {outs:?}"),
        }
    }

    fn question(outs: &[Out]) -> &SessionQuestionView {
        match ask(outs) {
            AskView::Question { question } => question,
            AskView::Approval { .. } => panic!("expected a question, got {outs:?}"),
        }
    }

    /// The agent waits on `git status`, with one rule offered.
    fn asks_to_run(id: ApprovalId) -> EventKind {
        EventKind::ApprovalRequested {
            id,
            call: None,
            tool: "Bash".into(),
            summary: "$ git status".into(),
            input: None,
            suggestions: vec![RuleSuggestion {
                label: "Bash(git:*)".into(),
                scope: RuleScope::Project,
            }],
            shell: Some("git status".into()),
        }
    }

    /// The agent asks one question per entry of `multi`, whether it takes
    /// several of its two options.
    fn asks_about(id: ApprovalId, multi: &[bool]) -> EventKind {
        let option = |label: &str| QuestionOption {
            label: label.into(),
            description: String::new(),
            preview: None,
        };
        let question = |multi_select: &bool| Question {
            header: "Bread".into(),
            text: "Which bread?".into(),
            options: vec![option("Rye"), option("Spelt")],
            multi_select: *multi_select,
        };
        EventKind::QuestionAsked {
            id,
            call: None,
            questions: multi.iter().map(question).collect(),
        }
    }

    #[test]
    fn an_approval_is_answered_with_its_rule_and_leaves_the_approvals_page() {
        let id = ApprovalId::new();
        let (mut synced, session, outs) = asked(asks_to_run(id));
        let shown = approval(&outs);
        assert_eq!(shown.approval_id, id.0.to_string());
        assert_eq!(shown.call_key.as_deref(), Some("s:2"));
        assert_eq!((shown.can_answer, shown.rules.len()), (true, 1));
        assert_eq!(shown.commands, [["git", "status"]]);

        let resolve = |rule| SessionIntent::Resolve {
            session_id: session.0.to_string(),
            approval_id: id.0.to_string(),
            decision: DecisionView::Approve,
            rule: Some(rule),
        };
        let failed = Out::Session(SessionShown::Failed {
            message: "no rule 300".into(),
        });
        assert_eq!(answer(&mut synced, resolve(300)), [failed]);
        let outs = answer(&mut synced, resolve(0));
        let shown = approval(&outs);
        assert!(!shown.can_answer);
        let given = shown.answer.as_ref().unwrap();
        assert!(given.label.starts_with("you approved"), "{given:?}");
        assert!(
            matches!(&outs[1..], [Out::Approvals(_), Out::Link(_)]),
            "{outs:?}"
        );
        assert_eq!(
            queued(&synced),
            [CommandKind::ResolveApproval {
                id,
                decision: Decision::Approve,
                rule: Some(0),
            }]
        );
    }

    #[test]
    fn an_answer_on_the_approvals_page_shows_on_the_session_page() {
        let id = ApprovalId::new();
        let (mut synced, _, _) = asked(asks_to_run(id));
        let deny = ApprovalsIntent::Resolve {
            approval_id: id.0.to_string(),
            decision: DecisionView::Deny,
            rule: None,
        };
        let outs = synced.worker.answer(Request::Approvals(deny));
        assert!(outs.iter().any(|out| matches!(
            out,
            Out::Session(SessionShown::Page {
                ask: Some(AskView::Approval { approval }),
                ..
            }) if !approval.can_answer
        )));
    }

    #[test]
    fn trusting_a_command_queues_the_rule_then_the_approval() {
        let id = ApprovalId::new();
        let (mut synced, session, _) = asked(asks_to_run(id));
        let trust = SessionIntent::TrustAndApprove {
            session_id: session.0.to_string(),
            approval_id: id.0.to_string(),
            rules: vec![vec!["git".into()]],
        };
        assert!(!approval(&answer(&mut synced, trust)).can_answer);
        assert!(matches!(
            &queued(&synced)[..],
            [
                CommandKind::SetSafetyRule { on: true, .. },
                CommandKind::ResolveApproval { .. },
            ]
        ));
    }

    #[test]
    fn picks_and_words_wait_for_send_and_words_move_no_other_page() {
        let id = ApprovalId::new();
        let (mut synced, session, outs) = asked(asks_about(id, &[false, true]));
        let shown = question(&outs);
        assert!(shown.can_answer && !shown.can_send && !shown.one_tap);

        let session_id = session.0.to_string();
        let question_id = id.0.to_string();
        let pick = SessionIntent::Pick {
            session_id: session_id.clone(),
            question_id: question_id.clone(),
            part: 1,
            option: 1,
            on: true,
        };
        let outs = answer(&mut synced, pick);
        let options = &question(&outs).parts[1].options;
        assert_eq!((options[0].picked, options[1].picked), (false, true));

        let write = SessionIntent::WriteAnswer {
            session_id: session_id.clone(),
            question_id: question_id.clone(),
            part: 0,
            rev: 0,
            text: "Barley".into(),
        };
        let outs = answer(&mut synced, write);
        assert_eq!(outs.len(), 1, "{outs:?}");
        let shown = question(&outs);
        assert_eq!(shown.parts[0].own.text, "Barley");
        assert!(shown.can_send);

        let send = SessionIntent::SendAnswers {
            session_id,
            question_id,
        };
        assert!(!question(&answer(&mut synced, send)).can_answer);
        let answers = vec![
            QuestionAnswer {
                picked: Vec::new(),
                other: Some("Barley".into()),
            },
            QuestionAnswer {
                picked: vec![1],
                other: None,
            },
        ];
        assert_eq!(
            queued(&synced),
            [CommandKind::AnswerQuestion { id, answers }]
        );
    }

    fn attachments(outs: &[Out]) -> &AttachmentsView {
        match outs.first() {
            Some(Out::Session(SessionShown::Page { attachments, .. })) => attachments,
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    /// What the page asked the engine to prepare, by number.
    fn to_prepare(synced: &Synced) -> Vec<(u64, AttachSource)> {
        let requests = synced.requests.try_iter();
        requests
            .filter_map(|request| match request {
                CoreRequest::PrepareAttachment { req, source } => Some((req, source)),
                _ => None,
            })
            .collect()
    }

    fn prepared(synced: &mut Synced, req: u64, prepared: Result<Attached, String>) -> Vec<Out> {
        let answer = PageAnswer::AttachmentPrepared(prepared);
        let report = SyncReport::Answer { req, answer };
        synced.worker.answer(Request::Sync(report))
    }

    #[test]
    fn what_is_attached_once_prepared_and_what_is_detached_move_the_session_list() {
        let (mut synced, session) = synced();
        synced
            .worker
            .answer(Request::Sessions(SessionsIntent::Open {
                epoch: 0,
                visit: 1,
                list: ListKindView::Active,
            }));
        answer(&mut synced, open(session));
        let session_id = session.0.to_string();

        let files = SessionIntent::AttachFiles {
            session_id: session_id.clone(),
            paths: vec!["/tmp/a.png".into(), "/tmp/notes.pdf".into()],
        };
        let outs = answer(&mut synced, files);
        assert_eq!((outs.len(), attachments(&outs).preparing), (1, 2));
        let paste = SessionIntent::AttachImageBytes {
            session_id: session_id.clone(),
            image: PastedImage { bytes: vec![7] },
        };
        assert_eq!(attachments(&answer(&mut synced, paste)).preparing, 3);
        let asked = to_prepare(&synced);
        let sources: Vec<_> = asked.iter().map(|(_, source)| source.clone()).collect();
        assert_eq!(
            sources,
            [
                AttachSource::File("/tmp/a.png".into()),
                AttachSource::File("/tmp/notes.pdf".into()),
                AttachSource::Bytes(vec![7]),
            ]
        );

        let sha256 = ContentHash::of(b"a");
        let image = Attached::Image(AttachedImage {
            sha256,
            media_type: ImageType::Png,
            size: 1024,
            width: 1,
            height: 1,
        });
        let outs = prepared(&mut synced, asked[0].0, Ok(image));
        assert!(matches!(&outs[1..], [Out::Sessions(_)]), "{outs:?}");
        let shown = attachments(&outs);
        assert_eq!(shown.images[0].sha256, sha256.to_string());
        assert!(shown.images[0].path.ends_with(&sha256.to_string()));
        let notes = Attached::File(AttachedFile {
            sha256,
            name: "notes.pdf".into(),
            size: 2048,
            replace: None,
        });
        let outs = prepared(&mut synced, asked[1].0, Ok(notes));
        assert_eq!(attachments(&outs).files[0].name, "notes.pdf");
        let outs = prepared(&mut synced, asked[2].0, Err("not an image".into()));
        let shown = attachments(&outs);
        assert_eq!((shown.preparing, shown.refusals.len()), (0, 1));

        let detach = |sha256: String| SessionIntent::DetachImage {
            session_id: session_id.clone(),
            sha256,
        };
        let outs = answer(&mut synced, detach("nope".into()));
        let message = "bad image hash".into();
        assert_eq!(outs[0], Out::Session(SessionShown::Failed { message }));
        answer(&mut synced, detach(sha256.to_string()));
        let file = SessionIntent::DetachFile {
            session_id: session_id.clone(),
            name: "notes.pdf".into(),
        };
        let outs = answer(&mut synced, file);
        assert!(matches!(&outs[1..], [Out::Sessions(_)]), "{outs:?}");
        let shown = attachments(&outs);
        assert!(shown.images.is_empty() && shown.files.is_empty());
    }

    #[test]
    fn an_attachment_prepared_after_the_page_closed_is_attached() {
        let (mut synced, session) = synced();
        answer(&mut synced, open(session));
        let files = SessionIntent::AttachFiles {
            session_id: session.0.to_string(),
            paths: vec!["/tmp/notes.pdf".into()],
        };
        answer(&mut synced, files);
        answer(&mut synced, SessionIntent::Close { visit: 1 });
        let notes = Attached::File(AttachedFile {
            sha256: ContentHash::of(b"notes"),
            name: "notes.pdf".into(),
            size: 2048,
            replace: None,
        });
        let asked = to_prepare(&synced);
        assert_eq!(prepared(&mut synced, asked[0].0, Ok(notes)), []);
        let outs = answer(&mut synced, open(session));
        assert_eq!(attachments(&outs).files.len(), 1);
    }

    #[test]
    fn a_pasted_image_prints_its_size_not_its_bytes() {
        let paste = SessionIntent::AttachImageBytes {
            session_id: "s".into(),
            image: PastedImage {
                bytes: vec![7; 1_000_000],
            },
        };
        let printed = format!("{paste:?}");
        assert!(printed.contains("1000000 bytes"), "{printed}");
        assert!(printed.len() < 200, "{printed}");
    }

    #[test]
    fn a_failure_goes_out_as_failed_and_a_closed_page_answers_nothing() {
        let (mut synced, session) = synced();
        answer(&mut synced, open(session));
        let check = |session_id: &str| SessionIntent::SetSafetyCheck {
            session_id: session_id.into(),
            on: true,
        };
        let failed = Out::Session(SessionShown::Failed {
            message: "not a session id: \"s1\"".into(),
        });
        assert_eq!(answer(&mut synced, check("s1")), [failed]);

        assert_eq!(answer(&mut synced, SessionIntent::Close { visit: 1 }), []);
        assert_eq!(answer(&mut synced, check(&session.0.to_string())), []);
        assert_eq!(queued(&synced), []);
    }
}

//! The session page's mapping: intents to calls of its controller, and its
//! screen to [`SessionShown`].

use std::time::Instant;

use skywave_pages::pages::session::{
    AgentSettings, Ask, Attachments, BackgroundWork, ComposerScreen, ContextMove,
    ContextRow as PageContextRow, Contexts, CopyTarget, DraftEdit, Frame, HistorySearch,
    Microphone, Now, NowState, PromptField, QuestionAsk, QuestionPart, Recreate, SafetyCheck,
    SessionModules, SessionPage, SessionScreen, SessionShow, Shown, StopTarget as PageStopTarget,
    ViewKind,
};
use skywave_present::sections::ItemKey;
use skywave_present::utf16::{chars_to_utf16, utf16_to_chars};
use skywave_replica::{AttachSource, Attached};
use skywave_replica::{BlobId, CommandId, ComposerMode, Seq, SessionId, SnippetId, TaskId};

pub(super) mod rows;
mod screen;

use super::forward::PageIntent;
use super::session_info::info_field;
use super::{Out, Shared};
use crate::intents;
use crate::signals::{
    AgentSettingsView, AgentState, AskView, AttachmentsView, BackgroundWorkView, ComposerFile,
    ComposerImage, ComposerModeView, ComposerScreenView, ComposerTranscription, ContextMoveView,
    ContextRow, ContextsView, CopyWhat, CreatePrompt, CreatePromptIntent, EffortOption,
    HistoryRowView, HistorySearchView, LoopRow, MicrophoneView, ModeOption, ModelOption, NoteView,
    NowBackground, NowOffline, NowStep, NowStop, NowStrip, OwnAnswerView, PastedImage,
    QuestionChoiceView, QuestionPartView, SafetyCheckView, SessionFrameView, SessionHit,
    SessionIntent, SessionQuestionView, SessionShown, SessionViewKind, ShellPromptView, ShownView,
    SnippetView, StopHeadings, StopTarget, SubagentHeaderView, TaskRow, Utf16Range, ViewTab, count,
};
use crate::views::key_string;

impl PageIntent for SessionIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            SessionIntent::Open { epoch, .. } => Some(*epoch),
            SessionIntent::Close { .. }
            | SessionIntent::Cover { .. }
            | SessionIntent::Following { .. }
            | SessionIntent::SetMode { .. }
            | SessionIntent::SetModel { .. }
            | SessionIntent::SetEffort { .. }
            | SessionIntent::SetSafetyCheck { .. }
            | SessionIntent::Rename { .. }
            | SessionIntent::SetArchived { .. }
            | SessionIntent::CreateLike { .. }
            | SessionIntent::StartRecreate { .. }
            | SessionIntent::Recreate { .. }
            | SessionIntent::StopAgent { .. }
            | SessionIntent::StopTask { .. }
            | SessionIntent::NewContext { .. }
            | SessionIntent::SwitchContext { .. }
            | SessionIntent::MoveContext { .. }
            | SessionIntent::DiscardMove { .. }
            | SessionIntent::ViewContext { .. }
            | SessionIntent::ShowView { .. }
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
            | SessionIntent::DetachFile { .. }
            | SessionIntent::DraftEdited { .. }
            | SessionIntent::Send { .. }
            | SessionIntent::Recall { .. }
            | SessionIntent::OpenHistorySearch { .. }
            | SessionIntent::MoveHistorySearch { .. }
            | SessionIntent::AcceptHistorySearch { .. }
            | SessionIntent::CloseHistorySearch { .. }
            | SessionIntent::CycleCondition { .. }
            | SessionIntent::InsertSnippet { .. }
            | SessionIntent::RunSnippet { .. }
            | SessionIntent::SaveAsSnippet { .. }
            | SessionIntent::EditSnippet { .. }
            | SessionIntent::DeleteSnippet { .. }
            | SessionIntent::Transcribe { .. }
            | SessionIntent::RetryTranscription { .. }
            | SessionIntent::EndTranscription { .. }
            | SessionIntent::ExpandItem { .. }
            | SessionIntent::CollapseItem { .. }
            | SessionIntent::UnfoldSteps { .. }
            | SessionIntent::StepSearch { .. }
            | SessionIntent::CloseSearch { .. }
            | SessionIntent::DownloadItem { .. }
            | SessionIntent::DownloadBlob { .. }
            | SessionIntent::DeleteBlob { .. }
            | SessionIntent::Discard { .. }
            | SessionIntent::ResendReplacing { .. }
            | SessionIntent::SafetyCheckFeedback { .. }
            | SessionIntent::TrustCommand { .. }
            | SessionIntent::EditQueued { .. }
            | SessionIntent::SaveSnippet { .. }
            | SessionIntent::Copy { .. }
            | SessionIntent::OpenFull { .. }
            | SessionIntent::OpenFailed { .. }
            | SessionIntent::LinkNotOpened { .. }
            | SessionIntent::ShowCall { .. }
            | SessionIntent::StopShell { .. }
            | SessionIntent::StopShellRun { .. }
            | SessionIntent::ExpandShellRun { .. }
            | SessionIntent::CollapseShellRun { .. }
            | SessionIntent::CopyShellOutput { .. }
            | SessionIntent::SaveShellCommand { .. }
            | SessionIntent::ListScreenDevices { .. }
            | SessionIntent::PickScreenDevice { .. }
            | SessionIntent::CaptureScreen { .. }
            | SessionIntent::TapScreen { .. }
            | SessionIntent::SwipeScreen { .. }
            | SessionIntent::PressScreenKey { .. }
            | SessionIntent::TypeOnScreen { .. } => None,
        }
    }
}

/// Answers one session intent with the page's screen, or its failure; an `Open`
/// on a session not on this device, that it is gone. Nothing while the page is
/// closed, or to another intent on a session not on this device. `away` says
/// the app is off screen, where a draft is saved at once.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut SessionPage,
    intent: SessionIntent,
    now: Instant,
    away: bool,
) -> Vec<Out> {
    match screen(shared, page, intent, now, away) {
        Ok(screen) => screen.map(|show| outs(page, show)).unwrap_or_default(),
        Err(message) => vec![Out::Session(SessionShown::Failed { message })],
    }
}

fn screen(
    shared: &mut Shared,
    page: &mut SessionPage,
    intent: SessionIntent,
    now: Instant,
    away: bool,
) -> Result<Option<SessionShow>, String> {
    let modules = modules(shared);
    let session = |id: &str| intents::id("session", id);
    let snippet = |id: &str| intents::id::<SnippetId>("snippet", id);
    let asked = |id: &str| intents::id("approval", id);
    let context = |id: &str| intents::id("context", id);
    let blob = |id: &str| intents::id::<BlobId>("blob", id);
    let command = |id: &str| intents::id::<CommandId>("command", id);
    let run = |id: &str| intents::id::<CommandId>("run", id);
    let aim = |id: &str| intents::id::<CommandId>("capture", id);
    let answer = match intent {
        SessionIntent::Open {
            epoch: _,
            visit,
            session_id,
            subagent,
            hit,
        } => {
            let session = session(&session_id)?;
            let subagent = subagent
                .as_deref()
                .map(|call| intents::id("call", call))
                .transpose()?;
            let hit = match hit {
                Some(SessionHit { at, query }) => rows::logged_item(&at)?.map(|at| (query, at)),
                None => None,
            };
            return Ok(Some(match (subagent, hit) {
                (Some(call), _) => page.open_subagent(visit, session, call, now, modules),
                (None, Some((query, at))) => {
                    page.open_at_hit(visit, session, query, at, now, modules)
                }
                (None, None) => page.open(visit, session, now, modules),
            }));
        }
        SessionIntent::Close { visit } => {
            page.close(visit, now, modules);
            return Ok(None);
        }
        SessionIntent::Cover { visit } => {
            page.cover(visit, now, modules);
            return Ok(None);
        }
        SessionIntent::Following {
            session_id,
            subagent,
            following,
        } => {
            let subagent = subagent
                .as_deref()
                .map(|call| intents::id("call", call))
                .transpose()?;
            page.set_following(session(&session_id)?, subagent, following);
            return Ok(None);
        }
        SessionIntent::SetMode { session_id, mode } => {
            page.set_mode(session(&session_id)?, mode.into(), modules)
        }
        SessionIntent::SetModel { session_id, model } => {
            page.set_model(session(&session_id)?, &model, modules)
        }
        SessionIntent::SetEffort { session_id, effort } => {
            page.set_effort(session(&session_id)?, effort.into(), modules)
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
        SessionIntent::CreateLike {
            session_id,
            new_session_id,
        } => {
            let new = session(&new_session_id)?;
            page.create_like(session(&session_id)?, new, SessionId::new(), now, modules)
        }
        SessionIntent::StartRecreate { session_id } => {
            page.start_recreate(session(&session_id)?, modules)
        }
        SessionIntent::Recreate { session_id, intent } => {
            let session = session(&session_id)?;
            match intent {
                CreatePromptIntent::WorkdirTyped { rev, workdir } => {
                    page.edit_recreate(session, PromptField::Workdir, rev, &workdir, modules)
                }
                CreatePromptIntent::ConversationTyped { rev, conversation } => page.edit_recreate(
                    session,
                    PromptField::Conversation,
                    rev,
                    &conversation,
                    modules,
                ),
                CreatePromptIntent::WorktreeTyped { rev, worktree } => {
                    page.edit_recreate(session, PromptField::Worktree, rev, &worktree, modules)
                }
                CreatePromptIntent::Accept => page.accept_recreate(session, modules),
                CreatePromptIntent::Cancel => page.cancel_recreate(session, modules),
                CreatePromptIntent::Complete
                | CreatePromptIntent::Move { .. }
                | CreatePromptIntent::Enter { .. } => return Ok(None),
            }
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
            decision.into(),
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
        SessionIntent::DraftEdited {
            session_id,
            rev,
            text,
            cursor_utf16,
        } => {
            let cursor = utf16_to_chars(&text, cursor_utf16.into());
            let edit = DraftEdit { rev, text, cursor };
            let screen = page.edit_draft(session(&session_id)?, edit, away, now, modules);
            return Ok(screen.map(on_screen));
        }
        SessionIntent::Send { session_id, rev } => {
            page.send(session(&session_id)?, rev, now, modules)
        }
        SessionIntent::Recall { session_id, older } => {
            page.recall(session(&session_id)?, older, now, modules)
        }
        SessionIntent::OpenHistorySearch { session_id } => {
            page.open_history_search(session(&session_id)?, now, modules)
        }
        SessionIntent::MoveHistorySearch { session_id, older } => {
            page.move_history_search(session(&session_id)?, older, now, modules)
        }
        SessionIntent::AcceptHistorySearch { session_id, row } => {
            page.accept_history_search(session(&session_id)?, row.map(position), now, modules)
        }
        SessionIntent::CloseHistorySearch { session_id } => {
            page.close_history_search(session(&session_id)?, now, modules)
        }
        SessionIntent::CycleCondition { session_id } => {
            page.cycle_condition(session(&session_id)?, now, modules)
        }
        SessionIntent::InsertSnippet {
            session_id,
            snippet_id,
        } => page.insert_snippet(session(&session_id)?, snippet(&snippet_id)?, now, modules),
        SessionIntent::RunSnippet {
            session_id,
            snippet_id,
        } => page.run_snippet(session(&session_id)?, snippet(&snippet_id)?, now, modules),
        SessionIntent::SaveAsSnippet { session_id, name } => {
            page.save_as_snippet(session(&session_id)?, name, now, modules)
        }
        SessionIntent::EditSnippet {
            session_id,
            snippet_id,
            name,
            text,
        } => page.edit_snippet(
            session(&session_id)?,
            snippet(&snippet_id)?,
            name,
            text,
            now,
            modules,
        ),
        SessionIntent::DeleteSnippet {
            session_id,
            snippet_id,
        } => page.delete_snippet(session(&session_id)?, snippet(&snippet_id)?, now, modules),
        SessionIntent::Transcribe { session_id, path } => {
            page.transcribe(session(&session_id)?, path.into(), now, modules)
        }
        SessionIntent::RetryTranscription { session_id } => {
            page.retry_transcription(session(&session_id)?, now, modules)
        }
        SessionIntent::EndTranscription { session_id } => {
            page.end_transcription(session(&session_id)?, now, modules)
        }
        SessionIntent::ExpandItem { session_id, key } => {
            let session = session(&session_id)?;
            match rows::logged_item(&key)? {
                Some(seq) => page.expand_item(session, seq, modules),
                None => return Ok(None),
            }
        }
        SessionIntent::CollapseItem { session_id, key } => {
            let session = session(&session_id)?;
            match rows::logged_item(&key)? {
                Some(seq) => page.collapse_item(session, seq, modules),
                None => return Ok(None),
            }
        }
        SessionIntent::UnfoldSteps {
            session_id,
            key,
            unfold,
        } => page.unfold_steps(
            session(&session_id)?,
            rows::steps_run(&key)?,
            unfold,
            modules,
        ),
        SessionIntent::StepSearch { session_id, older } => {
            page.step_search(session(&session_id)?, older, modules)
        }
        SessionIntent::CloseSearch { session_id } => {
            page.close_search(session(&session_id)?, modules)
        }
        SessionIntent::DownloadItem { session_id, key } => {
            let session = session(&session_id)?;
            match rows::logged_item(&key)? {
                Some(seq) => page.download_item(session, seq, modules),
                None => return Ok(None),
            }
        }
        SessionIntent::DownloadBlob {
            session_id,
            blob_id,
        } => page.download_blob(session(&session_id)?, blob(&blob_id)?, modules),
        SessionIntent::DeleteBlob {
            session_id,
            blob_id,
        } => page.delete_blob(session(&session_id)?, blob(&blob_id)?, modules),
        SessionIntent::Discard {
            session_id,
            command_id,
        } => page.discard(session(&session_id)?, command(&command_id)?, modules),
        SessionIntent::ResendReplacing {
            session_id,
            command_id,
        } => page.resend_replacing(session(&session_id)?, command(&command_id)?, modules),
        SessionIntent::SafetyCheckFeedback {
            session_id,
            call,
            note,
        } => page.send_feedback(
            session(&session_id)?,
            intents::id("call", &call)?,
            note,
            modules,
        ),
        SessionIntent::TrustCommand { session_id, words } => {
            page.trust_command(session(&session_id)?, words, modules)
        }
        SessionIntent::EditQueued {
            session_id,
            command_id,
        } => page.edit_queued(session(&session_id)?, command(&command_id)?, now, modules),
        SessionIntent::SaveSnippet {
            session_id,
            key,
            name,
        } => page.save_snippet(session(&session_id)?, rows::item(&key)?, name, modules),
        SessionIntent::Copy {
            session_id,
            key,
            what,
        } => page.copy(
            session(&session_id)?,
            rows::item(&key)?,
            what.into(),
            modules,
        ),
        SessionIntent::OpenFull {
            session_id,
            blob_id,
        } => page.open_full(session(&session_id)?, blob(&blob_id)?, modules),
        SessionIntent::OpenFailed { session_id, reason } => {
            page.open_failed(session(&session_id)?, reason)
        }
        SessionIntent::LinkNotOpened { session_id, reason } => {
            page.link_not_opened(session(&session_id)?, reason)
        }
        SessionIntent::ShowCall { session_id, key } => {
            let session = session(&session_id)?;
            match rows::logged_item(&key)? {
                Some(seq) => page.show_call(session, seq, modules),
                None => return Ok(None),
            }
        }
        SessionIntent::StopShell { session_id } => page.stop_shell(session(&session_id)?, modules),
        SessionIntent::StopShellRun { session_id, run_id } => {
            page.stop_shell_run(session(&session_id)?, run(&run_id)?, modules)
        }
        SessionIntent::ExpandShellRun { session_id, run_id } => {
            page.expand_shell_run(session(&session_id)?, run(&run_id)?, modules)
        }
        SessionIntent::CollapseShellRun { session_id, run_id } => {
            page.collapse_shell_run(session(&session_id)?, run(&run_id)?, modules)
        }
        SessionIntent::CopyShellOutput { session_id, run_id } => {
            page.copy_shell_output(session(&session_id)?, run(&run_id)?, modules)
        }
        SessionIntent::SaveShellCommand {
            session_id,
            run_id,
            name,
        } => page.save_shell_command(session(&session_id)?, run(&run_id)?, name, modules),
        SessionIntent::ListScreenDevices { session_id } => {
            page.list_screen_devices(session(&session_id)?, modules)
        }
        SessionIntent::PickScreenDevice { session_id, serial } => {
            page.pick_screen_device(session(&session_id)?, serial, modules)
        }
        SessionIntent::CaptureScreen { session_id } => {
            page.capture_screen(session(&session_id)?, modules)
        }
        SessionIntent::TapScreen {
            session_id,
            capture_id,
            x,
            y,
        } => page.tap_screen(session(&session_id)?, aim(&capture_id)?, (x, y), modules),
        SessionIntent::SwipeScreen {
            session_id,
            capture_id,
            from_x,
            from_y,
            to_x,
            to_y,
        } => page.swipe_screen(
            session(&session_id)?,
            aim(&capture_id)?,
            (from_x, from_y),
            (to_x, to_y),
            modules,
        ),
        SessionIntent::PressScreenKey {
            session_id,
            capture_id,
            key,
        } => page.press_screen_key(
            session(&session_id)?,
            aim(&capture_id)?,
            key.into(),
            modules,
        ),
        SessionIntent::TypeOnScreen {
            session_id,
            capture_id,
            rev,
            text,
        } => page.type_on_screen(session(&session_id)?, aim(&capture_id)?, rev, text, modules),
    };
    answer
        .map(|screen| screen.map(on_screen))
        .map_err(|error| error.to_string())
}

/// A position in a list, as Dart names it.
fn position(at: u32) -> usize {
    usize::try_from(at).unwrap_or(usize::MAX)
}

/// Hands the page what preparation `req` made, whether or not it is open on the
/// session it was for; the page if that changed it.
pub(crate) fn attachment_prepared(
    shared: &mut Shared,
    page: &mut SessionPage,
    req: u64,
    prepared: Result<Attached, String>,
    now: Instant,
) -> Vec<Out> {
    page.attachment_prepared(req, prepared, now, modules(shared))
        .map(|show| outs(page, show))
        .unwrap_or_default()
}

/// Saves the draft whose typing paused long enough by `now`: the wake-up
/// [`Worker::next_wake`](super::Worker::next_wake) asked for. The page itself is a follow's to send.
pub(crate) fn wake(shared: &mut Shared, page: &mut SessionPage, now: Instant) {
    page.save_due(now, modules(shared));
}

/// Saves the draft and marks what was seen read, both at once: the app leaves
/// the screen, or the hub stops.
pub(crate) fn away(shared: &mut Shared, page: &mut SessionPage, now: Instant) {
    page.away(now, modules(shared));
}

/// Marks the session the page shows read if a mark is due by `now`; true once
/// it is marked.
pub(crate) fn mark_due(shared: &mut Shared, page: &mut SessionPage, now: Instant) -> bool {
    page.mark_due(now, modules(shared))
}

/// When the page has something due by itself at or after `now`.
pub(crate) fn next_wake(shared: &Shared, page: &SessionPage, now: Instant) -> Option<Instant> {
    page.next_wake(now, &shared.core)
}

/// Has the page follow the replica's change: the composer takes the core's
/// draft, and the expanded rows ask for the downloads they need and read what
/// came. Before the follows.
pub(crate) fn follow(shared: &mut Shared, page: &mut SessionPage, now: Instant) {
    page.follow(now, modules(shared));
}

/// The page if the replica's change changed it, or that its session is gone,
/// for a follow; nothing while closed. Asks for nothing.
pub(crate) fn refresh(shared: &Shared, page: &mut SessionPage) -> Vec<Out> {
    page.synced(&shared.core)
        .map(|show| outs(page, show))
        .unwrap_or_default()
}

fn modules(shared: &mut Shared) -> SessionModules<'_> {
    SessionModules {
        core: &mut shared.core,
    }
}

/// What Dart is sent for `show`: what changed of the rows and their search
/// on `TimelineShown`, then the rest of the page, so the rows a row effect
/// names are there before it. Nothing is sent of rows the page holds already.
fn outs(page: &mut SessionPage, show: SessionShow) -> Vec<Out> {
    let mut screen = match show {
        SessionShow::Screen(screen) => *screen,
        SessionShow::Gone(session) => {
            return vec![Out::Session(SessionShown::Gone {
                session_id: session.0.to_string(),
            })];
        }
    };
    let rows = std::mem::take(&mut screen.rows);
    let update = page.rows_update(rows, screen.search.take());
    let timeline = update.map(|update| {
        let view = TimelineOf {
            session_id: screen.session.0.to_string(),
            subagent: match &screen.shown {
                Shown::Session { .. } => None,
                Shown::Subagent(subagent) => Some(subagent.call.0.to_string()),
            },
        };
        Out::Timeline(rows::timeline_shown(view, update))
    });
    timeline
        .into_iter()
        .chain([Out::Session(page_shown(screen))])
        .collect()
}

/// The view a [`TimelineShown`](crate::signals::TimelineShown) is of.
pub(super) struct TimelineOf {
    pub(super) session_id: String,
    pub(super) subagent: Option<String>,
}

/// An intent's answer, which shows the session as it is.
fn on_screen(screen: SessionScreen) -> SessionShow {
    SessionShow::Screen(Box::new(screen))
}

fn page_shown(screen: SessionScreen) -> SessionShown {
    SessionShown::Page {
        session_id: screen.session.0.to_string(),
        frame: Box::new(frame_view(screen.frame)),
        shown: Box::new(shown_view(screen.shown)),
        contexts: Box::new(contexts_view(screen.contexts)),
        now: Box::new(now_strip(screen.now)),
        ask: screen.ask.map(ask_view),
        attachments: Box::new(attachments_view(screen.attachments)),
        composer: Box::new(composer_view(screen.composer)),
        work: Box::new(work_view(screen.work)),
        agent: Box::new(agent_view(screen.agent)),
        safety_check: Box::new(safety_check_view(screen.safety_check)),
        shell: screen.shell.into_iter().map(Into::into).collect(),
        app_screen: screen.app_screen.map(|app| Box::new(app.into())),
        row_effect: screen.row_effect.map(|effect| Box::new(effect.into())),
        recreate: screen
            .recreate
            .map(|prompt| Box::new(recreate_prompt(prompt))),
        opened_id: screen.opened.map(|id| id.0.to_string()),
    }
}

/// The prompt that recreates a refused session, as the session list's prompt
/// is sent. Nothing completes its workdir.
fn recreate_prompt(prompt: Recreate) -> CreatePrompt {
    CreatePrompt {
        input: prompt.workdir,
        input_rev: prompt.rev,
        workdir_problem: prompt.workdir_problem,
        popup: None,
        status_line: prompt.status_line,
        conversation: prompt.conversation,
        worktree: prompt.worktree,
    }
}

/// The bytes Dart gets for `show`, the screen `page` answered with, one
/// signal's after another's: [`outs`], then rinf's serialization. For the
/// `session_cost` probe only (`examples/session_cost.rs`).
#[doc(hidden)]
pub fn shown_bytes(page: &mut SessionPage, show: SessionShow) -> Result<Vec<Vec<u8>>, String> {
    outs(page, show)
        .iter()
        .map(|out| match out {
            Out::Timeline(shown) => rinf::serialize(shown),
            Out::Session(shown) => rinf::serialize(shown),
            other => unreachable!("not the session page's: {other:?}"),
        })
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())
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

fn composer_view(composer: ComposerScreen) -> ComposerScreenView {
    let cursor = chars_to_utf16(&composer.text, composer.cursor);
    ComposerScreenView {
        mode: match composer.mode {
            ComposerMode::Agent => ComposerModeView::Agent,
            ComposerMode::Shell => ComposerModeView::Shell,
        },
        cursor_utf16: u32::try_from(cursor).unwrap_or(u32::MAX),
        text: composer.text,
        rev: composer.rev,
        history_label: composer.history_label,
        history_search: composer.history_search.map(history_search_view),
        to_label: composer.to_label.map(str::to_owned),
        prompt: composer.prompt.map(|prompt| ShellPromptView {
            cwd: prompt.cwd,
            when_label: prompt.when_label.map(str::to_owned),
            sigil: prompt.sigil.to_owned(),
        }),
        microphone: match composer.microphone {
            Microphone::Off => MicrophoneView::Off,
            Microphone::Offered => MicrophoneView::Offered,
            Microphone::Busy => MicrophoneView::Busy,
        },
        transcription: composer
            .transcription
            .map(|transcription| ComposerTranscription {
                failure: transcription.failure,
            }),
        snippets: composer
            .snippets
            .into_iter()
            .map(|snippet| SnippetView {
                snippet_id: snippet.id.0.to_string(),
                label: snippet.label,
                detail: snippet.detail,
                name: snippet.name,
                text: snippet.text,
            })
            .collect(),
        can_save_snippet: composer.can_save_snippet,
        can_send: composer.can_send,
        send_note: composer.send_note,
        unsaved_note: composer.unsaved_note.map(str::to_owned),
    }
}

fn history_search_view(search: HistorySearch) -> HistorySearchView {
    HistorySearchView {
        rows: search
            .rows
            .into_iter()
            .map(|row| HistoryRowView {
                matched: utf16_ranges(&row.command, &row.matched),
                command: row.command,
            })
            .collect(),
        selected: search.selected.map(count),
        count_label: search.count_label,
        empty_label: search.empty_label.map(str::to_owned),
    }
}

/// The UTF-16 ranges of the chars at `chars` (char indices, ascending) of
/// `text`; adjacent chars make one range.
fn utf16_ranges(text: &str, chars: &[usize]) -> Vec<Utf16Range> {
    let mut ranges: Vec<Utf16Range> = Vec::new();
    let mut offset = 0;
    for (index, c) in text.chars().enumerate() {
        let start = offset;
        offset += u32::try_from(c.len_utf16()).unwrap_or(u32::MAX);
        if chars.binary_search(&index).is_err() {
            continue;
        }
        match ranges.last_mut() {
            Some(last) if last.end == start => last.end = offset,
            _ => ranges.push(Utf16Range { start, end: offset }),
        }
    }
    ranges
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

impl From<CopyWhat> for CopyTarget {
    fn from(what: CopyWhat) -> CopyTarget {
        match what {
            CopyWhat::Main => CopyTarget::Main,
            CopyWhat::Call => CopyTarget::Call,
        }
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
        next_session_id: frame.next_session.0.to_string(),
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
        can_switch: row.can_switch,
        can_view: row.can_view,
        movement: context_move(row.movement),
        can_discard_move: row.can_discard_move,
    }
}

fn context_move(movement: ContextMove) -> ContextMoveView {
    match movement {
        ContextMove::Offered { warning } => ContextMoveView::Offered { warning },
        ContextMove::Refused { reason } => ContextMoveView::Refused { reason },
        ContextMove::Moved { to, label } => ContextMoveView::Moved {
            session_id: to.0.to_string(),
            label,
        },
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
            approval: Box::new((*approval).into()),
        },
        Ask::Question(question) => AskView::Question {
            question: Box::new(question_view(*question)),
        },
    }
}

fn question_view(ask: QuestionAsk) -> SessionQuestionView {
    SessionQuestionView {
        question_id: ask.question.0.to_string(),
        from: ask.from,
        call_key: ask.call.map(call_key),
        title: ask.title,
        parts: ask.parts.into_iter().map(part_view).collect(),
        one_tap: ask.one_tap,
        can_answer: ask.can_answer,
        can_send: ask.can_send,
        answer: ask.answer.map(Into::into),
    }
}

fn part_view(part: QuestionPart) -> QuestionPartView {
    QuestionPartView {
        header: part.header,
        text: part.text,
        show_text: part.show_text,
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
                mode: option.mode.into(),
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
                effort: option.effort.into(),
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
        BlobId, BlobRef, Body, BodyFormat, CallId, CaptureFormat, CommandKind, DeviceId, Effort,
        Event, EventBatch, EventKind, Full, HelloResponse, PermissionMode, RuleScope,
        RuleSuggestion, ScreenImage, ScreenOutcome, ScreenShot, SessionState, ToolCall,
        ToolDisplay, ToolKind, ToolResult,
    };
    use skywave_replica::{
        Action, ApprovalId, BackgroundTask, ContentHash, ContextId, Decision, ImageType,
        LinkReport, PageAnswer, PairedLink, Question, QuestionAnswer, QuestionOption,
        Request as CoreRequest, ScreenAction, ScreenKey, SessionId, SyncReport, TaskKind,
    };
    use skywave_replica::{AttachedFile, AttachedImage};

    use skywave_pages::pages::session::SessionPageError;

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked, next_request, without_alerts};
    use super::*;
    use crate::signals::{
        AppScreenKeyView, ApprovalPromptView, ApprovalsIntent, DecisionView, EffortView,
        LinkIntent, PermissionModeView, RowEffectKind, RowEffectView, RowKind, ScreenPaneView,
        SearchChange, SessionHit, SessionInfoIntent, SessionsIntent, SettingsIntent, ShellRunKind,
        ShellRunView, TimelineHit, TimelineLineHit, TimelineRow, TimelineSearchView, TimelineShown,
    };

    /// The answer to `intent` but what it sends of the rows, which
    /// [`answer_rows`] keeps.
    fn answer(synced: &mut Synced, intent: SessionIntent) -> Vec<Out> {
        without_rows(answer_rows(synced, intent))
    }

    fn answer_rows(synced: &mut Synced, intent: SessionIntent) -> Vec<Out> {
        synced.worker.answer(Request::Session(intent))
    }

    fn without_rows(outs: Vec<Out>) -> Vec<Out> {
        outs.into_iter()
            .filter(|out| !matches!(out, Out::Timeline(_)))
            .collect()
    }

    /// The first of `outs` that is not of the rows: the page, its failure or
    /// its end.
    fn page_out(outs: &[Out]) -> Option<&Out> {
        outs.iter().find(|out| !matches!(out, Out::Timeline(_)))
    }

    /// The rows and search as Dart holds them, from each `TimelineShown` it
    /// is sent: a patch applies only to the rows of its `base`.
    #[derive(Debug, Default)]
    struct Held {
        rev: Option<u32>,
        rows: Vec<TimelineRow>,
        search: Option<TimelineSearchView>,
    }

    /// The rows `outs` send, whole or in a splice.
    fn inserted(outs: &[Out]) -> impl Iterator<Item = &TimelineRow> {
        outs.iter().flat_map(|out| match out {
            Out::Timeline(TimelineShown::Reset { rows, .. }) => rows.iter().collect(),
            Out::Timeline(TimelineShown::Patch { splices, .. }) => {
                splices.iter().flat_map(|splice| &splice.inserted).collect()
            }
            _ => Vec::new(),
        })
    }

    impl Held {
        /// Takes the `TimelineShown`s of `outs`, in order.
        fn take(&mut self, outs: &[Out]) -> &Self {
            for out in outs {
                let Out::Timeline(shown) = out else {
                    continue;
                };
                match shown.clone() {
                    TimelineShown::Reset {
                        rev, rows, search, ..
                    } => {
                        self.rev = Some(rev);
                        self.rows = rows;
                        self.search = search.map(|search| *search);
                    }
                    TimelineShown::Patch {
                        base,
                        rev,
                        splices,
                        search,
                        ..
                    } => {
                        assert_eq!(self.rev, Some(base), "a patch of rows not held");
                        self.rev = Some(rev);
                        for splice in splices {
                            let at = position(splice.at);
                            self.rows
                                .splice(at..at + position(splice.removed), splice.inserted);
                        }
                        match search {
                            SearchChange::Same => {}
                            SearchChange::Closed => self.search = None,
                            SearchChange::Open { search } => self.search = Some(*search),
                        }
                    }
                }
            }
            self
        }
    }

    fn open(session: SessionId) -> SessionIntent {
        SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
            subagent: None,
            hit: None,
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
        match page_out(outs) {
            Some(Out::Session(SessionShown::Page { agent, .. })) => &agent.mode_label,
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    fn queued(synced: &Synced) -> Vec<CommandKind> {
        let pending = synced.replica.core.seam().pending_outbox().unwrap();
        pending.into_iter().map(|e| e.command.kind).collect()
    }

    /// The prompt that recreates a refused session, of a page that is the
    /// first of `outs`.
    fn recreate(outs: &[Out]) -> Option<&CreatePrompt> {
        match page_out(outs) {
            Some(Out::Session(SessionShown::Page { recreate, .. })) => recreate.as_deref(),
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    #[test]
    fn a_refused_create_is_recreated_from_the_page() {
        let (mut synced, _) = synced();
        let core = &mut synced.replica.core;
        core.dispatch(Action::CreateSession {
            session_id: SessionId::new(),
            workdir: "/srv/app".into(),
            conversation: None,
            worktree: None,
        })
        .unwrap();
        let pending = core.seam().pending_outbox().unwrap();
        let (command, created) = pending
            .iter()
            .find_map(|entry| match &entry.command.kind {
                CommandKind::CreateSession { session_id, .. } => {
                    Some((entry.command.id, *session_id))
                }
                _ => None,
            })
            .unwrap();
        core.seam().command_undeliverable(command).unwrap();
        answer(&mut synced, open(created));
        let session_id = created.0.to_string();

        let start = SessionIntent::StartRecreate {
            session_id: session_id.clone(),
        };
        let outs = answer(&mut synced, start);
        let prompt = recreate(&outs).expect("the prompt opens").clone();
        assert_eq!((&*prompt.input, prompt.popup), ("/srv/app", None));

        let typed = |workdir: &str| SessionIntent::Recreate {
            session_id: session_id.clone(),
            intent: CreatePromptIntent::WorkdirTyped {
                rev: prompt.input_rev,
                workdir: workdir.into(),
            },
        };
        let outs = answer(&mut synced, typed("/srv/api"));
        assert_eq!(recreate(&outs).unwrap().input, "/srv/api");
        let complete = SessionIntent::Recreate {
            session_id: session_id.clone(),
            intent: CreatePromptIntent::Complete,
        };
        assert_eq!(answer(&mut synced, complete), [], "nothing completes it");

        let accept = SessionIntent::Recreate {
            session_id,
            intent: CreatePromptIntent::Accept,
        };
        let outs = answer(&mut synced, accept);
        assert_eq!(recreate(&outs), None, "the prompt closes once taken");
        assert!(matches!(
            &queued(&synced)[..],
            [CommandKind::CreateSession { workdir, .. }] if workdir == "/srv/api"
        ));
    }

    #[test]
    fn it_shows_its_session_and_follows_what_sync_brings() {
        let (mut synced, session) = synced();
        let outs = answer(&mut synced, open(session));
        let Some(Out::Session(SessionShown::Page { session_id, .. })) = page_out(&outs) else {
            panic!("expected the page, got {outs:?}");
        };
        assert_eq!(*session_id, session.0.to_string());
        assert_eq!(mode(&outs), "mode unknown");

        let plan = EventKind::PermissionModeChanged {
            mode: PermissionMode::Plan,
            answers: None,
        };
        let outs = without_rows(synced.worker.answer(linked(logged(session, 2, plan))));
        assert_eq!(mode(&outs), "plan");
        assert_eq!(outs.len(), 1, "{outs:?}");
        assert_eq!(synced.worker.answer(next_request()), []);
    }

    #[test]
    fn a_session_not_on_this_device_goes_out_as_gone() {
        let (mut synced, session) = synced();
        let unknown = SessionId::new();
        let gone = |session: SessionId| {
            Out::Session(SessionShown::Gone {
                session_id: session.0.to_string(),
            })
        };
        assert_eq!(answer(&mut synced, open(unknown)), [gone(unknown)]);

        let archived = EventKind::SessionArchived {
            archived: true,
            by: DeviceId::new(),
        };
        synced.worker.answer(linked(logged(session, 2, archived)));
        answer(&mut synced, open(session));
        synced
            .replica
            .core
            .dispatch(Action::DeleteSessionsLocally {
                session_ids: vec![session],
            })
            .unwrap();
        let outs = synced.worker.answer(next_request());
        assert!(outs.contains(&gone(session)), "{outs:?}");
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

        let page = |outs: &[Out]| match page_out(outs) {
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
        let create_like = SessionIntent::CreateLike {
            session_id,
            new_session_id: page(&outs).0.next_session_id,
        };
        answer(&mut synced, create_like.clone());
        // A second tap of the same screen starts none.
        answer(&mut synced, create_like);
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
        match page_out(outs) {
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
        match page_out(outs) {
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

        let steps = |call: &str| SessionIntent::Open {
            epoch: 0,
            visit: 2,
            session_id: session_id.clone(),
            subagent: Some(call.into()),
            hit: None,
        };
        let outs = answer(&mut synced, steps(&agent.0.to_string()));
        let ShownView::Subagent { subagent } = view(&outs) else {
            panic!("expected the subagent's view, got {outs:?}");
        };
        assert_eq!(subagent.call, agent.0.to_string());
        assert_eq!(subagent.title, "Explore sync");

        let failed = Out::Session(SessionShown::Failed {
            message: "not a call id: \"c1\"".into(),
        });
        assert_eq!(answer(&mut synced, steps("c1")), [failed]);
    }

    /// The Now strip, of a page that is the first of `outs`.
    fn now(outs: &[Out]) -> &NowStrip {
        match page_out(outs) {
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
        match page_out(outs) {
            Some(Out::Session(SessionShown::Page { ask: Some(ask), .. })) => ask,
            _ => panic!("expected an ask, got {outs:?}"),
        }
    }

    fn approval(outs: &[Out]) -> &ApprovalPromptView {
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
        let outs = without_alerts(answer(&mut synced, resolve(0)));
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
        match page_out(outs) {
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

    /// The row of the call titled `title`, if it shows.
    fn row_of<'a>(held: &'a Held, title: &str) -> Option<&'a TimelineRow> {
        held.rows
            .iter()
            .find(|row| row.tool.as_ref().is_some_and(|tool| tool.title == title))
    }

    /// Logs a finished shell call titled `title` as events `seq` and `seq + 1`;
    /// with `blob`, its display body is that blob, not downloaded.
    fn ran(synced: &mut Synced, session: SessionId, seq: u64, title: &str, blob: Option<BlobId>) {
        let body = blob.map(|id| Body {
            format: BodyFormat::Text,
            preview: "line 1\n".into(),
            lines: 400,
            full: Some(Full::Blob(BlobRef {
                id,
                size: 4096,
                sha256: ContentHash::of(title.as_bytes()),
            })),
        });
        let call = CallId::new();
        let launch = EventKind::ToolCall(ToolCall {
            call: Some(call),
            parent: None,
            name: "Bash".into(),
            display: ToolDisplay {
                kind: ToolKind::Shell,
                title: title.into(),
                detail: None,
                body,
            },
            input: None,
        });
        synced.report(logged(session, seq, launch));
        let result = EventKind::ToolResult(ToolResult {
            call: Some(call),
            is_error: false,
            status: Some("exit 0".into()),
            preview: String::new(),
            lines: 0,
            output: None,
        });
        synced.report(logged(session, seq + 1, result));
    }

    #[test]
    fn each_row_intent_reaches_its_operation_and_a_bad_key_goes_out_as_failed() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        let blob = BlobId::new();
        ran(&mut synced, session, 2, "cargo test", Some(blob));
        ran(&mut synced, session, 4, "cargo doc", None);
        synced
            .replica
            .core
            .dispatch(Action::OpenSession(session))
            .unwrap();
        let mut held = Held::default();
        let outs = answer_rows(&mut synced, open(session));
        let run = held
            .take(&outs)
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Steps)
            .map(|row| row.key.clone())
            .unwrap();
        assert_eq!(run, "g:2");
        assert!(row_of(&held, "cargo test").is_none(), "folded");

        let unfold = |key: &str, unfold| SessionIntent::UnfoldSteps {
            session_id: session_id.clone(),
            key: key.into(),
            unfold,
        };
        let outs = answer_rows(&mut synced, unfold(&run, true));
        let row = row_of(held.take(&outs), "cargo test").unwrap();
        assert_eq!(row.key, "s:2");
        assert!(row.expandable && !row.expanded);
        synced.requests.try_iter().for_each(drop);

        let expand = SessionIntent::ExpandItem {
            session_id: session_id.clone(),
            key: "s:2".into(),
        };
        let outs = answer_rows(&mut synced, expand);
        assert!(row_of(held.take(&outs), "cargo test").unwrap().expanded);
        let downloads: Vec<_> = synced
            .requests
            .try_iter()
            .filter_map(|request| match request {
                CoreRequest::DownloadBlob(id) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(downloads, [blob]);

        let collapse = SessionIntent::CollapseItem {
            session_id: session_id.clone(),
            key: "s:2".into(),
        };
        let outs = answer_rows(&mut synced, collapse);
        assert!(!row_of(held.take(&outs), "cargo test").unwrap().expanded);

        let outs = answer_rows(&mut synced, unfold(&run, false));
        assert!(
            row_of(held.take(&outs), "cargo test").is_none(),
            "folded again"
        );

        let failed = Out::Session(SessionShown::Failed {
            message: "not a timeline key: \"g:2\"".into(),
        });
        let expand_run = SessionIntent::ExpandItem {
            session_id: session_id.clone(),
            key: run.clone(),
        };
        assert_eq!(answer_rows(&mut synced, expand_run), [failed]);
        let failed = Out::Session(SessionShown::Failed {
            message: "not a steps key: \"s:2\"".into(),
        });
        assert_eq!(answer_rows(&mut synced, unfold("s:2", true)), [failed]);
    }

    #[test]
    fn each_search_intent_reaches_its_operation_and_a_bad_id_goes_out_as_failed() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        let mut held = Held::default();
        let outs = answer_rows(&mut synced, open(session));
        assert_eq!(held.take(&outs).search, None);

        let step = |session_id: &str| SessionIntent::StepSearch {
            session_id: session_id.into(),
            older: true,
        };
        let outs = answer_rows(&mut synced, step(&session_id));
        assert_eq!(held.take(&outs).search, None, "no search open to step");
        let close = SessionIntent::CloseSearch {
            session_id: session_id.clone(),
        };
        assert_eq!(held.take(&answer_rows(&mut synced, close)).search, None);

        let failed = Out::Session(SessionShown::Failed {
            message: "not a session id: \"s1\"".into(),
        });
        assert_eq!(answer_rows(&mut synced, step("s1")), [failed]);
    }

    #[test]
    fn an_open_with_a_hit_answers_with_the_search_open_on_it() {
        let (mut synced, session) = synced();
        let said = |text: &str| EventKind::AgentMessage {
            parent: None,
            text: text.into(),
            full: None,
        };
        synced.report(logged(session, 2, said("a needle")));
        synced.report(logged(session, 3, said("another needle")));
        synced
            .replica
            .core
            .dispatch(Action::OpenSession(session))
            .unwrap();
        let open_at = |at: &str| SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
            subagent: None,
            hit: Some(SessionHit {
                at: at.into(),
                query: "needle".into(),
            }),
        };

        let outs = answer_rows(&mut synced, open_at("s:2"));
        let mut held = Held::default();
        let search = held
            .take(&outs)
            .search
            .as_ref()
            .expect("the search is open");
        assert_eq!(
            (search.count_label.as_str(), search.current_key.as_deref()),
            ("1 of 2", Some("s:2"))
        );

        let outs = answer_rows(&mut synced, open_at("not a key"));
        assert!(
            matches!(&outs[..], [Out::Session(SessionShown::Failed { .. })]),
            "{outs:?}"
        );
    }

    #[test]
    fn the_search_goes_out_with_its_rows_named_by_key() {
        use skywave_pages::pages::session::{LineMarks, RowKey, RowMarks, TimelineSearchScreen};

        let row = RowKey::Item(ItemKey::Logged(Seq(7)));
        let screen = TimelineSearchScreen {
            query: "needle".into(),
            count_label: "1 of 2".into(),
            wrapped: true,
            partial_label: Some("1 output not downloaded".into()),
            current: Some(row),
            current_line: Some(3),
            hits: vec![RowMarks {
                key: row,
                text: vec![0..6, 10..16],
                title: Vec::new(),
                detail: Vec::new(),
                lines: vec![LineMarks {
                    section: 1,
                    line: 3,
                    ranges: vec![4..10, 12..18],
                }],
            }],
        };
        let range = |start, end| Utf16Range { start, end };
        assert_eq!(
            TimelineSearchView::from(screen),
            TimelineSearchView {
                query: "needle".into(),
                count_label: "1 of 2".into(),
                wrapped: true,
                partial_label: Some("1 output not downloaded".into()),
                current_key: Some("s:7".into()),
                current_line: Some(3),
                hits: vec![TimelineHit {
                    key: "s:7".into(),
                    text: vec![range(0, 6), range(10, 16)],
                    title: Vec::new(),
                    detail: Vec::new(),
                    lines: vec![TimelineLineHit {
                        section: 1,
                        line: 3,
                        ranges: vec![range(4, 10), range(12, 18)],
                    }],
                }],
            }
        );
    }

    fn composer(outs: &[Out]) -> &ComposerScreenView {
        match page_out(outs) {
            Some(Out::Session(SessionShown::Page { composer, .. })) => composer,
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    /// `text` typed into the field filled at `rev`, the cursor at its end.
    fn edited(session: SessionId, rev: u32, text: &str) -> SessionIntent {
        SessionIntent::DraftEdited {
            session_id: session.0.to_string(),
            rev,
            text: text.into(),
            cursor_utf16: u32::try_from(text.encode_utf16().count()).unwrap(),
        }
    }

    fn saved_draft(synced: &Synced, session: SessionId) -> Option<String> {
        let view = synced.replica.core.session_composer(session).unwrap();
        view.draft.map(|draft| draft.text)
    }

    /// The commands this device queued to run in a shell, oldest first.
    fn runs(synced: &Synced) -> Vec<String> {
        let queued = queued(synced).into_iter();
        queued
            .filter_map(|kind| match kind {
                CommandKind::RunShell { command, .. } => Some(command),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_draft_is_saved_at_its_wake_or_at_once_off_screen() {
        let (mut synced, session) = synced();
        let rev = composer(&answer(&mut synced, open(session))).rev;
        answer(&mut synced, edited(session, rev, "draft"));
        assert_eq!(saved_draft(&synced, session), None, "not while typing");
        let due = synced.worker.next_wake(Instant::now()).unwrap();
        synced.worker.answer(Request::Wake(due));
        assert_eq!(saved_draft(&synced, session).as_deref(), Some("draft"));
        assert_eq!(synced.worker.next_wake(Instant::now()), None);

        answer(&mut synced, edited(session, rev, "draft, left"));
        synced.worker.answer(Request::OnScreen(false));
        assert_eq!(
            saved_draft(&synced, session).as_deref(),
            Some("draft, left")
        );
        answer(&mut synced, edited(session, rev, "draft, away"));
        assert_eq!(
            saved_draft(&synced, session).as_deref(),
            Some("draft, away")
        );
        assert_eq!(synced.worker.next_wake(Instant::now()), None);

        synced.worker.answer(Request::OnScreen(true));
        answer(&mut synced, edited(session, rev, "draft, stopped"));
        synced.worker.answer(Request::Stop);
        assert_eq!(
            saved_draft(&synced, session).as_deref(),
            Some("draft, stopped")
        );
    }

    #[test]
    fn a_read_mark_follows_the_session_list_and_waits_for_its_wake() {
        let (mut synced, session) = synced();
        synced
            .worker
            .answer(Request::Sessions(SessionsIntent::Open {
                epoch: 0,
                visit: 1,
            }));
        answer(&mut synced, open(session));
        let moves_list = |outs: &[Out]| outs.iter().any(|out| matches!(out, Out::Sessions(_)));
        let following = |following: bool| SessionIntent::Following {
            session_id: session.0.to_string(),
            subagent: None,
            following,
        };
        let said = |text: &str| EventKind::AgentMessage {
            parent: None,
            text: text.into(),
            full: None,
        };
        // The list changes only once what it counts as news is read.
        synced
            .worker
            .answer(linked(logged(session, 2, said("one"))));

        let outs = answer(&mut synced, following(true));
        assert!(
            moves_list(&outs),
            "the first mark is made at once: {outs:?}"
        );
        assert_eq!(synced.worker.next_wake(Instant::now()), None);

        synced
            .worker
            .answer(linked(logged(session, 3, said("two"))));
        let due = synced
            .worker
            .next_wake(Instant::now())
            .expect("the next mark waits for its wake");
        let outs = synced.worker.answer(Request::Wake(due));
        assert!(moves_list(&outs), "{outs:?}");
        assert_eq!(synced.worker.next_wake(Instant::now()), None);

        answer(&mut synced, following(false));
        synced
            .worker
            .answer(linked(logged(session, 4, said("unseen"))));
        assert_eq!(
            synced.worker.next_wake(Instant::now()),
            None,
            "nothing is read while the newest row is out of sight"
        );
    }

    #[test]
    fn a_message_is_sent_once_and_a_refused_one_goes_out_as_failed() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        let rev = composer(&answer(&mut synced, open(session))).rev;
        let shown = composer(&answer(&mut synced, edited(session, rev, "hi"))).clone();
        assert!(shown.can_send, "{shown:?}");
        let send = |rev| SessionIntent::Send {
            session_id: session_id.clone(),
            rev,
        };
        let outs = answer(&mut synced, send(rev));
        let shown = composer(&outs);
        assert_eq!((shown.text.as_str(), shown.can_send), ("", false));
        assert!(shown.rev > rev);
        let sent = shown.rev;
        answer(&mut synced, send(rev));
        let messages = |synced: &Synced| {
            let queued = queued(synced).into_iter();
            queued
                .filter(|kind| matches!(kind, CommandKind::SendMessage { .. }))
                .count()
        };
        assert_eq!(messages(&synced), 1, "a stale tap sends nothing");

        answer(&mut synced, edited(session, sent, "again"));
        synced.replica.core.db().refuse_writes().unwrap();
        let message = SessionPageError::NotSent.to_string();
        assert_eq!(
            answer(&mut synced, send(sent)),
            [Out::Session(SessionShown::Failed { message })]
        );
        assert_eq!(messages(&synced), 1);
    }

    #[test]
    fn each_shell_composer_intent_reaches_its_operation() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        synced.report(LinkReport::Hello(HelloResponse {
            head: Seq(1),
            shell: true,
            ..hello()
        }));
        synced
            .replica
            .core
            .dispatch(Action::OpenSession(session))
            .unwrap();
        answer(&mut synced, open(session));
        let show = SessionIntent::ShowView {
            session_id: session_id.clone(),
            view: SessionViewKind::Shell,
        };
        let outs = answer(&mut synced, show);
        let shown = composer(&outs);
        assert_eq!(shown.mode, ComposerModeView::Shell);
        let rev = shown.rev;
        let id = || session_id.clone();

        let outs = answer(
            &mut synced,
            SessionIntent::CycleCondition { session_id: id() },
        );
        let prompt = composer(&outs).prompt.clone().unwrap();
        assert_eq!(prompt.when_label.as_deref(), Some("if ok ✓"));
        answer(&mut synced, edited(session, rev, "make"));
        answer(
            &mut synced,
            SessionIntent::Send {
                session_id: id(),
                rev,
            },
        );
        assert_eq!(runs(&synced), ["make"]);

        let outs = answer(
            &mut synced,
            SessionIntent::OpenHistorySearch { session_id: id() },
        );
        assert!(composer(&outs).history_search.is_some(), "{outs:?}");
        let older = SessionIntent::MoveHistorySearch {
            session_id: id(),
            older: true,
        };
        assert!(
            composer(&answer(&mut synced, older))
                .history_search
                .is_some()
        );
        let close = SessionIntent::CloseHistorySearch { session_id: id() };
        assert_eq!(composer(&answer(&mut synced, close)).history_search, None);
        answer(
            &mut synced,
            SessionIntent::OpenHistorySearch { session_id: id() },
        );
        let accept = SessionIntent::AcceptHistorySearch {
            session_id: id(),
            row: None,
        };
        let outs = answer(&mut synced, accept);
        assert_eq!(composer(&outs).history_search, None);
        // What the picker put in, if anything, comes under a new `rev`.
        let rev = composer(&outs).rev;

        answer(&mut synced, edited(session, rev, "ls -la"));
        let save = SessionIntent::SaveAsSnippet {
            session_id: id(),
            name: String::new(),
        };
        let outs = answer(&mut synced, save);
        let snippet = composer(&outs).snippets[0].clone();
        assert_eq!(
            (snippet.label.as_str(), snippet.text.as_str()),
            ("ls -la", "ls -la")
        );
        let run = SessionIntent::RunSnippet {
            session_id: id(),
            snippet_id: snippet.snippet_id.clone(),
        };
        assert_eq!(composer(&answer(&mut synced, run)).text, "ls -la", "kept");
        assert_eq!(runs(&synced), ["make", "ls -la"]);
        let insert = SessionIntent::InsertSnippet {
            session_id: id(),
            snippet_id: snippet.snippet_id.clone(),
        };
        let shown = composer(&answer(&mut synced, insert)).clone();
        assert_eq!(shown.text.matches("ls -la").count(), 2, "{shown:?}");
        assert!(shown.rev > rev);
        let edit = SessionIntent::EditSnippet {
            session_id: id(),
            snippet_id: snippet.snippet_id.clone(),
            name: "list".into(),
            text: "ls -l".into(),
        };
        let edited = composer(&answer(&mut synced, edit)).snippets[0].clone();
        assert_eq!(
            (edited.label.as_str(), edited.text.as_str()),
            ("list", "ls -l")
        );
        let delete = SessionIntent::DeleteSnippet {
            session_id: id(),
            snippet_id: snippet.snippet_id,
        };
        assert!(composer(&answer(&mut synced, delete)).snippets.is_empty());

        let recall = SessionIntent::Recall {
            session_id: id(),
            older: true,
        };
        let shown = composer(&answer(&mut synced, recall)).clone();
        assert_eq!(shown.history_label.as_deref(), Some("1 of 2"), "{shown:?}");
    }

    #[test]
    fn a_recording_is_sent_to_be_transcribed_and_can_be_given_up() {
        let (mut synced, session) = synced();
        let id = || session.0.to_string();
        answer(&mut synced, open(session));
        let transcribe = SessionIntent::Transcribe {
            session_id: id(),
            path: "/data/recordings/a.m4a".into(),
        };
        let outs = answer(&mut synced, transcribe);
        let transcription = Some(ComposerTranscription { failure: None });
        assert_eq!(composer(&outs).transcription, transcription);
        let asked = synced.requests.try_iter();
        let sent: Vec<_> = asked
            .filter_map(|request| match request {
                CoreRequest::Transcribe { recording, .. } => Some(recording),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [std::path::PathBuf::from("/data/recordings/a.m4a")]);

        // Only a failed one is tried again.
        let retry = SessionIntent::RetryTranscription { session_id: id() };
        assert_eq!(
            composer(&answer(&mut synced, retry)).transcription,
            transcription
        );
        let end = SessionIntent::EndTranscription { session_id: id() };
        assert_eq!(composer(&answer(&mut synced, end)).transcription, None);
    }

    #[test]
    fn each_row_action_reaches_its_operation_and_moves_the_pages_it_queues_for() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        let blob = BlobId::new();
        ran(&mut synced, session, 2, "cargo test", Some(blob));
        let call = CallId::new();
        let checked = [
            EventKind::ToolCall(ToolCall {
                call: Some(call),
                parent: None,
                name: "Bash".into(),
                display: ToolDisplay {
                    kind: ToolKind::Shell,
                    title: "cat a".into(),
                    detail: None,
                    body: None,
                },
                input: None,
            }),
            EventKind::SafetyCheckApproved {
                call: Some(call),
                tool: "Bash".into(),
                summary: "cat a".into(),
                reason: "read-only".into(),
                shell: Some("cat a".into()),
            },
        ];
        for (seq, kind) in (4..).zip(checked) {
            synced.report(logged(session, seq, kind));
        }
        // Online, the link page has no word of what is queued.
        synced.report(LinkReport::Shown(PairedLink::CatchingUp {
            have: Seq(5),
            server: Seq(9),
        }));
        synced
            .replica
            .core
            .dispatch(Action::OpenSession(session))
            .unwrap();
        synced
            .worker
            .answer(Request::Link(LinkIntent::Open { epoch: 0, visit: 1 }));
        synced
            .worker
            .answer(Request::Settings(SettingsIntent::Open {
                epoch: 0,
                visit: 1,
            }));
        let mut held = Held::default();
        held.take(&answer_rows(&mut synced, open(session)));
        let outs = answer_rows(
            &mut synced,
            SessionIntent::UnfoldSteps {
                session_id: session_id.clone(),
                key: "g:2".into(),
                unfold: true,
            },
        );
        let words = row_of(held.take(&outs), "cat a")
            .unwrap()
            .tool
            .as_ref()
            .unwrap()
            .rule_candidates[0]
            .clone();
        synced.requests.try_iter().for_each(drop);

        let download = SessionIntent::DownloadBlob {
            session_id: session_id.clone(),
            blob_id: blob.0.to_string(),
        };
        let outs = answer(&mut synced, download);
        assert_eq!(outs.len(), 1, "on the session page alone: {outs:?}");
        let downloads: Vec<_> = synced
            .requests
            .try_iter()
            .filter_map(|request| match request {
                CoreRequest::DownloadBlob(id) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(downloads, [blob]);

        let feedback = |call: &str| SessionIntent::SafetyCheckFeedback {
            session_id: session_id.clone(),
            call: call.into(),
            note: None,
        };
        let failed = Out::Session(SessionShown::Failed {
            message: "not a call id: \"c1\"".into(),
        });
        assert_eq!(answer(&mut synced, feedback("c1")), [failed]);
        let outs = answer(&mut synced, feedback(&call.0.to_string()));
        assert!(matches!(&outs[1..], [Out::Link(_)]), "{outs:?}");

        let trust = SessionIntent::TrustCommand {
            session_id: session_id.clone(),
            words: words.clone(),
        };
        let outs = answer(&mut synced, trust);
        assert!(
            outs[1..].iter().any(|out| matches!(out, Out::Link(_))),
            "{outs:?}"
        );
        assert!(
            outs[1..].iter().any(|out| matches!(out, Out::Settings(_))),
            "{outs:?}"
        );
        assert!(
            matches!(
                &queued(&synced)[..],
                [
                    CommandKind::SafetyCheckFeedback { call: sent, .. },
                    CommandKind::SetSafetyRule { words: trusted, on: true, .. },
                ] if *sent == call && *trusted == words
            ),
            "{:?}",
            queued(&synced)
        );

        let discard = SessionIntent::Discard {
            session_id: session_id.clone(),
            command_id: skywave_replica::CommandId::new().0.to_string(),
        };
        answer(&mut synced, discard);
        assert_eq!(queued(&synced).len(), 2, "no row takes that back");
    }

    #[test]
    fn a_queued_message_is_kept_as_a_snippet_and_taken_back_into_the_composer() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        // Online, the link page has no word of what is queued.
        synced.report(LinkReport::Shown(PairedLink::CatchingUp {
            have: Seq(1),
            server: Seq(9),
        }));
        synced
            .worker
            .answer(Request::Link(LinkIntent::Open { epoch: 0, visit: 1 }));
        let mut held = Held::default();
        let opened = answer_rows(&mut synced, open(session));
        held.take(&opened);
        let rev = composer(&opened).rev;
        held.take(&answer_rows(&mut synced, edited(session, rev, "hi")));
        let send = SessionIntent::Send {
            session_id: session_id.clone(),
            rev,
        };
        let outs = answer_rows(&mut synced, send);
        let pending = held
            .take(&outs)
            .rows
            .iter()
            .find(|row| row.kind == RowKind::PendingMessage)
            .unwrap()
            .clone();
        let rev = composer(&outs).rev;
        answer_rows(&mut synced, edited(session, rev, "more"));

        let save = |key: &str| SessionIntent::SaveSnippet {
            session_id: session_id.clone(),
            key: key.into(),
            name: "greeting".into(),
        };
        assert!(matches!(
            &answer_rows(&mut synced, save("x1"))[..],
            [Out::Session(SessionShown::Failed { .. })]
        ));
        let outs = answer_rows(&mut synced, save(&pending.key));
        assert_eq!(outs.len(), 1, "on the session page alone: {outs:?}");
        let snippets: Vec<_> = composer(&outs)
            .snippets
            .iter()
            .map(|snippet| (snippet.label.as_str(), snippet.text.as_str()))
            .collect();
        assert_eq!(snippets, [("greeting", "hi")]);

        let edit = |command_id: &str| SessionIntent::EditQueued {
            session_id: session_id.clone(),
            command_id: command_id.into(),
        };
        let failed = Out::Session(SessionShown::Failed {
            message: "not a command id: \"c1\"".into(),
        });
        assert_eq!(answer_rows(&mut synced, edit("c1")), [failed]);
        let command_id = pending.command_id.unwrap();
        let outs = answer_rows(&mut synced, edit(&command_id));
        assert_eq!(composer(&outs).text, "hi\n\nmore");
        assert!(composer(&outs).rev > rev, "the field is set");
        assert!(
            outs[1..].iter().any(|out| matches!(out, Out::Link(_))),
            "{outs:?}"
        );
        assert_eq!(queued(&synced), [], "taken back");
    }

    #[test]
    fn a_refused_take_back_goes_out_as_failed() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        let mut held = Held::default();
        let opened = answer_rows(&mut synced, open(session));
        held.take(&opened);
        let rev = composer(&opened).rev;
        held.take(&answer_rows(&mut synced, edited(session, rev, "hi")));
        let send = SessionIntent::Send {
            session_id: session_id.clone(),
            rev,
        };
        let outs = answer_rows(&mut synced, send);
        let command_id = held
            .take(&outs)
            .rows
            .iter()
            .find_map(|row| row.command_id.clone())
            .unwrap();

        synced.replica.core.db().refuse_writes().unwrap();
        let edit = SessionIntent::EditQueued {
            session_id,
            command_id,
        };
        let message = SessionPageError::NotEdited.to_string();
        let outs = answer_rows(&mut synced, edit);
        assert_eq!(
            outs.first(),
            Some(&Out::Session(SessionShown::Failed { message }))
        );
        // A refused write resyncs the replica, which counts as a change: the
        // page may follow it with its screen, which keeps the failure shown.
        assert!(
            outs[1..]
                .iter()
                .all(|out| matches!(out, Out::Session(SessionShown::Page { .. }))),
            "{outs:?}"
        );
        assert_eq!(queued(&synced).len(), 1, "still on its way");
    }

    fn row_effect(outs: &[Out]) -> Option<&RowEffectView> {
        match page_out(outs) {
            Some(Out::Session(SessionShown::Page { row_effect, .. })) => row_effect.as_deref(),
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    #[test]
    fn copy_open_and_show_in_chat_reach_their_operations_and_move_no_other_page() {
        let (mut synced, session) = synced();
        let session_id = session.0.to_string();
        let blob = BlobId::new();
        ran(&mut synced, session, 2, "cargo test", Some(blob));
        ran(&mut synced, session, 4, "cargo doc", None);
        let open_session = Action::OpenSession(session);
        synced.replica.core.dispatch(open_session).unwrap();
        answer(&mut synced, open(session));
        let unfold = SessionIntent::UnfoldSteps {
            session_id: session_id.clone(),
            key: "g:2".into(),
            unfold: true,
        };
        answer(&mut synced, unfold);

        let copy = |key: &str| SessionIntent::Copy {
            session_id: session_id.clone(),
            key: key.into(),
            what: CopyWhat::Call,
        };
        let outs = answer(&mut synced, copy("s:4"));
        assert_eq!(outs.len(), 1, "on the session page alone: {outs:?}");
        let copied = RowEffectView {
            number: 1,
            key: "s:4".into(),
            kind: RowEffectKind::Copy {
                text: "cargo doc".into(),
                note: "copied 9 B".into(),
            },
        };
        assert_eq!(row_effect(&outs), Some(&copied));

        let open_full = |blob_id: &str| SessionIntent::OpenFull {
            session_id: session_id.clone(),
            blob_id: blob_id.into(),
        };
        let outs = answer(&mut synced, open_full(&blob.0.to_string()));
        let note = RowEffectKind::Note {
            note: "not downloaded yet".into(),
        };
        assert_eq!(
            row_effect(&outs).map(|e| (&*e.key, &e.kind)),
            Some(("s:2", &note))
        );
        let path = synced.replica.core.data_dir().join("blob-58");
        std::fs::write(&path, "line 1\n").unwrap();
        let here = skywave_replica::BlobStatus::Available { path: path.clone() };
        synced.replica.core.seam().blob_status(blob, here).unwrap();
        let outs = answer(&mut synced, open_full(&blob.0.to_string()));
        let opened = RowEffectKind::Open {
            path: path.display().to_string(),
        };
        assert_eq!(
            row_effect(&outs).map(|e| (e.number, &e.kind)),
            Some((3, &opened))
        );

        let failed = |message: &str| {
            [Out::Session(SessionShown::Failed {
                message: message.into(),
            })]
        };
        assert_eq!(
            answer(&mut synced, copy("g:2")),
            failed("not a timeline key: \"g:2\"")
        );
        assert_eq!(
            answer(&mut synced, open_full("b1")),
            failed("not a blob id: \"b1\"")
        );
    }

    #[test]
    fn show_in_chat_names_the_row_to_scroll_to() {
        let (mut synced, session, _) = asked(asks_to_run(ApprovalId::new()));
        let show = |key: &str| SessionIntent::ShowCall {
            session_id: session.0.to_string(),
            key: key.into(),
        };
        let outs = answer(&mut synced, show("s:2"));
        assert_eq!(outs.len(), 1, "on the session page alone: {outs:?}");
        let shown = row_effect(&outs).unwrap();
        assert_eq!((&*shown.key, &shown.kind), ("s:2", &RowEffectKind::Reveal));
        let outs = answer(&mut synced, show("s:9"));
        assert_eq!(row_effect(&outs), None, "not the call asked about");
    }

    /// The shell runs, of a page that is the first of `outs`.
    fn shell(outs: &[Out]) -> &[ShellRunView] {
        match page_out(outs) {
            Some(Out::Session(SessionShown::Page { shell, .. })) => shell,
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    /// [`synced`] with a shell, the session open on the Shell tab and the link
    /// page open, catching up so it counts what is queued; and the composer's
    /// `rev`.
    fn in_shell() -> (Synced, SessionId, u32) {
        let (mut synced, session) = synced();
        synced.report(LinkReport::Hello(HelloResponse {
            head: Seq(1),
            shell: true,
            ..hello()
        }));
        synced.report(LinkReport::Shown(PairedLink::CatchingUp {
            have: Seq(1),
            server: Seq(9),
        }));
        let open_session = Action::OpenSession(session);
        synced.replica.core.dispatch(open_session).unwrap();
        synced
            .worker
            .answer(Request::Link(LinkIntent::Open { epoch: 0, visit: 1 }));
        answer(&mut synced, open(session));
        let show = SessionIntent::ShowView {
            session_id: session.0.to_string(),
            view: SessionViewKind::Shell,
        };
        let rev = composer(&answer(&mut synced, show)).rev;
        (synced, session, rev)
    }

    /// Runs `command` from the composer filled at `rev`; the answer.
    fn run_in_shell(synced: &mut Synced, session: SessionId, rev: u32, command: &str) -> Vec<Out> {
        answer(synced, edited(session, rev, command));
        let send = SessionIntent::Send {
            session_id: session.0.to_string(),
            rev,
        };
        answer(synced, send)
    }

    #[test]
    fn the_runs_go_out_named_by_their_command_id() {
        let (mut synced, session, rev) = in_shell();
        let outs = run_in_shell(&mut synced, session, rev, "sleep 9");
        let id = queued_runs(&synced)[0].0.0.to_string();
        let [run] = shell(&outs) else {
            panic!("one run: {outs:?}");
        };
        assert_eq!(
            (&*run.key, &*run.command, run.state),
            (&*id, "sleep 9", ShellRunKind::Pending)
        );
        assert!(run.can_stop && run.discardable, "{run:?}");
        let as_row = format!("p:{id}");
        assert!(
            inserted(&outs).all(|row| row.key != as_row),
            "the Chat tab's rows stay apart: {outs:?}"
        );
    }

    /// This device's queued shell runs, oldest first: their ids and commands.
    fn queued_runs(synced: &Synced) -> Vec<(skywave_replica::CommandId, String)> {
        let pending = synced.replica.core.seam().pending_outbox().unwrap();
        pending
            .into_iter()
            .filter_map(|entry| match entry.command.kind {
                CommandKind::RunShell { command, .. } => Some((entry.command.id, command)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn each_run_action_reaches_its_operation_and_moves_no_other_page() {
        let (mut synced, session, rev) = in_shell();
        let outs = run_in_shell(&mut synced, session, rev, "sleep 9");
        let id = shell(&outs)[0].key.clone();
        let session_id = || session.0.to_string();

        let expand = SessionIntent::ExpandShellRun {
            session_id: session_id(),
            run_id: id.clone(),
        };
        let outs = answer(&mut synced, expand);
        assert_eq!(outs.len(), 1, "on the session page alone: {outs:?}");
        assert!(shell(&outs)[0].expanded);
        let collapse = SessionIntent::CollapseShellRun {
            session_id: session_id(),
            run_id: id.clone(),
        };
        let outs = answer(&mut synced, collapse);
        assert_eq!(outs.len(), 1, "on the session page alone: {outs:?}");
        assert!(!shell(&outs)[0].expanded);

        let copy = SessionIntent::CopyShellOutput {
            session_id: session_id(),
            run_id: id.clone(),
        };
        let outs = answer(&mut synced, copy);
        assert_eq!(outs.len(), 1, "on the session page alone: {outs:?}");
        let key = format!("r:{id}");
        assert_eq!(row_effect(&outs).map(|e| &*e.key), Some(&*key));

        let save = SessionIntent::SaveShellCommand {
            session_id: session_id(),
            run_id: id.clone(),
            name: String::new(),
        };
        let outs = answer(&mut synced, save);
        assert_eq!(outs.len(), 1, "on the session page alone: {outs:?}");
        let snippets: Vec<_> = composer(&outs)
            .snippets
            .iter()
            .map(|snippet| snippet.text.as_str())
            .collect();
        assert_eq!(snippets, ["sleep 9"]);

        let failed = Out::Session(SessionShown::Failed {
            message: "not a run id: \"r1\"".into(),
        });
        let expand = SessionIntent::ExpandShellRun {
            session_id: session_id(),
            run_id: "r1".into(),
        };
        assert_eq!(answer(&mut synced, expand), [failed]);
    }

    #[test]
    fn a_runs_stop_and_the_stop_key_take_runs_back_and_move_the_link_page() {
        let (mut synced, session, rev) = in_shell();
        let outs = run_in_shell(&mut synced, session, rev, "sleep 9");
        let first = shell(&outs)[0].key.clone();
        let rev = composer(&outs).rev;
        run_in_shell(&mut synced, session, rev, "make");
        let commands = |synced: &Synced| -> Vec<String> {
            queued_runs(synced).into_iter().map(|(_, c)| c).collect()
        };
        assert_eq!(commands(&synced), ["sleep 9", "make"]);
        let stop_run = || SessionIntent::StopShellRun {
            session_id: session.0.to_string(),
            run_id: first.clone(),
        };

        let outs = answer(&mut synced, stop_run());
        assert_eq!(commands(&synced), ["make"], "never sent, so taken back");
        assert!(matches!(&outs[1..], [Out::Link(_)]), "{outs:?}");
        answer(&mut synced, stop_run());
        assert_eq!(commands(&synced), ["make"], "a second tap changes nothing");

        let stop_key = || SessionIntent::StopShell {
            session_id: session.0.to_string(),
        };
        let outs = answer(&mut synced, stop_key());
        assert_eq!(commands(&synced), Vec::<String>::new());
        assert!(shell(&outs).is_empty(), "{outs:?}");
        assert!(matches!(&outs[1..], [Out::Link(_)]), "{outs:?}");

        let rev = composer(&outs).rev;
        run_in_shell(&mut synced, session, rev, "ls");
        synced.replica.core.db().refuse_writes().unwrap();
        let message = SessionPageError::RunNotStopped.to_string();
        assert_eq!(
            answer(&mut synced, stop_key()),
            [Out::Session(SessionShown::Failed { message })]
        );
        assert_eq!(commands(&synced), ["ls"]);
    }

    /// The app screen, of a page that is the first of `outs`.
    fn app_screen(outs: &[Out]) -> Option<&ScreenPaneView> {
        match page_out(outs) {
            Some(Out::Session(SessionShown::Page { app_screen, .. })) => app_screen.as_deref(),
            _ => panic!("expected the page, got {outs:?}"),
        }
    }

    /// Logs `kind` as event `seq` of `session`, of the command `request`.
    fn logged_screen(
        synced: &mut Synced,
        session: SessionId,
        seq: u64,
        request: Option<skywave_replica::CommandId>,
        kind: EventKind,
    ) {
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(seq),
            events: vec![Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: request,
                context: ContextId::first_of(session),
                kind,
            }],
        }));
    }

    /// [`synced`] with an app screen whose server lists `emulator-5554` and
    /// `pixel`, a 1080x2400 capture of `pixel` logged, the session open on the
    /// Chat tab and the link page open, catching up so it counts what is
    /// queued; and the capture's id.
    fn on_app_screen() -> (Synced, SessionId, skywave_replica::CommandId) {
        let (mut synced, session) = synced();
        let me = DeviceId::new();
        synced.report(LinkReport::Hello(HelloResponse {
            head: Seq(1),
            device_id: me,
            screen: true,
            ..hello()
        }));
        let listing = skywave_replica::CommandId::new();
        let asked = EventKind::ScreenRequested {
            action: ScreenAction::Devices,
            by: me,
        };
        logged_screen(&mut synced, session, 2, Some(listing), asked);
        let device = |serial: &str, state: &str| skywave_proto::ScreenDevice {
            serial: serial.into(),
            state: state.into(),
            model: None,
        };
        let devices = vec![
            device("emulator-5554", "offline"),
            device("pixel", "device"),
        ];
        let listed = EventKind::ScreenDone {
            request: listing,
            by: me,
            outcome: ScreenOutcome::Devices { devices },
            pruned: Vec::new(),
        };
        logged_screen(&mut synced, session, 3, None, listed);
        let capture = skywave_replica::CommandId::new();
        let asked = EventKind::ScreenRequested {
            action: ScreenAction::Capture {
                device: "pixel".into(),
                full: false,
            },
            by: me,
        };
        logged_screen(&mut synced, session, 4, Some(capture), asked);
        let image = ScreenImage {
            image: BlobRef {
                id: BlobId::new(),
                size: 1,
                sha256: ContentHash::of(b""),
            },
            format: CaptureFormat::Png,
            width: 1080,
            height: 2400,
            screen_width: 1080,
            screen_height: 2400,
            pixels: ContentHash::of(b""),
        };
        let done = EventKind::ScreenDone {
            request: capture,
            by: me,
            outcome: ScreenOutcome::Done {
                shot: ScreenShot::Image(image),
            },
            pruned: Vec::new(),
        };
        logged_screen(&mut synced, session, 5, None, done);
        synced.report(LinkReport::Shown(PairedLink::CatchingUp {
            have: Seq(5),
            server: Seq(9),
        }));
        let open_session = Action::OpenSession(session);
        synced.replica.core.dispatch(open_session).unwrap();
        synced
            .worker
            .answer(Request::Link(LinkIntent::Open { epoch: 0, visit: 1 }));
        answer(&mut synced, open(session));
        (synced, session, capture)
    }

    /// The screen actions this device queued, in order.
    fn screen_queued(synced: &Synced) -> Vec<ScreenAction> {
        queued(synced)
            .into_iter()
            .filter_map(|kind| match kind {
                CommandKind::Screen { action, .. } => Some(action),
                _ => None,
            })
            .collect()
    }

    fn show_screen(session: SessionId) -> SessionIntent {
        SessionIntent::ShowView {
            session_id: session.0.to_string(),
            view: SessionViewKind::Screen,
        }
    }

    #[test]
    fn the_app_screen_goes_out_while_it_is_the_view_shown() {
        let (mut synced, session, capture) = on_app_screen();
        let outs = answer(&mut synced, open(session));
        assert_eq!(app_screen(&outs), None, "on the Chat tab");

        let outs = answer(&mut synced, show_screen(session));
        let app = app_screen(&outs).expect("on its view");
        let serials: Vec<(&str, bool)> = app
            .devices
            .iter()
            .map(|device| (device.serial.as_str(), device.ready))
            .collect();
        assert_eq!(serials, [("emulator-5554", false), ("pixel", true)]);
        assert_eq!(app.device.as_deref(), Some("pixel"));
        let shot = app.capture.as_ref().expect("its capture");
        assert_eq!(
            (&*shot.capture_id, shot.width, shot.height, &shot.path),
            (&*capture.0.to_string(), 1080, 2400, &None)
        );
        assert_eq!(screen_queued(&synced), [], "the devices are known");
    }

    #[test]
    fn each_app_screen_intent_reaches_its_operation_and_moves_the_link_page() {
        let (mut synced, session, capture) = on_app_screen();
        let outs = answer(&mut synced, show_screen(session));
        let rev = app_screen(&outs).unwrap().text_rev;
        let session_id = || session.0.to_string();
        let capture_id = || capture.0.to_string();
        let device = || "pixel".to_owned();
        let moves_the_link = |outs: &[Out]| {
            assert!(app_screen(outs).is_some(), "{outs:?}");
            assert!(matches!(&outs[1..], [Out::Link(_)]), "{outs:?}");
        };

        let tap = SessionIntent::TapScreen {
            session_id: session_id(),
            capture_id: capture_id(),
            x: 540,
            y: 1200,
        };
        moves_the_link(&answer(&mut synced, tap));
        let swipe = SessionIntent::SwipeScreen {
            session_id: session_id(),
            capture_id: capture_id(),
            from_x: 10,
            from_y: 10,
            to_x: 500,
            to_y: 10,
        };
        moves_the_link(&answer(&mut synced, swipe));
        let key = SessionIntent::PressScreenKey {
            session_id: session_id(),
            capture_id: capture_id(),
            key: AppScreenKeyView::Back,
        };
        moves_the_link(&answer(&mut synced, key));
        let text = || SessionIntent::TypeOnScreen {
            session_id: session_id(),
            capture_id: capture_id(),
            rev,
            text: "hi".into(),
        };
        let outs = answer(&mut synced, text());
        moves_the_link(&outs);
        assert_eq!(app_screen(&outs).unwrap().text_rev, rev + 1, "it empties");
        answer(&mut synced, text());
        assert_eq!(
            screen_queued(&synced),
            [
                ScreenAction::Tap {
                    device: device(),
                    aim: capture,
                    x: 540,
                    y: 1200
                },
                ScreenAction::Swipe {
                    device: device(),
                    aim: capture,
                    from_x: 10,
                    from_y: 10,
                    to_x: 500,
                    to_y: 10,
                    duration_ms: skywave_present::app_screen::SWIPE_MS
                },
                ScreenAction::Key {
                    device: device(),
                    aim: capture,
                    key: ScreenKey::Back
                },
                ScreenAction::Text {
                    device: device(),
                    aim: capture,
                    text: "hi".into()
                },
            ],
            "a second press of the same `rev` changes nothing"
        );

        let list = SessionIntent::ListScreenDevices {
            session_id: session_id(),
        };
        moves_the_link(&answer(&mut synced, list));
        let again = SessionIntent::CaptureScreen {
            session_id: session_id(),
        };
        moves_the_link(&answer(&mut synced, again));
        let pick = SessionIntent::PickScreenDevice {
            session_id: session_id(),
            serial: "emulator-5554".into(),
        };
        let outs = answer(&mut synced, pick);
        moves_the_link(&outs);
        assert_eq!(
            app_screen(&outs).unwrap().device.as_deref(),
            Some("emulator-5554")
        );
        let capture_of = |device: &str| ScreenAction::Capture {
            device: device.into(),
            full: false,
        };
        assert_eq!(
            screen_queued(&synced)[4..],
            [
                ScreenAction::Devices,
                capture_of("pixel"),
                capture_of("emulator-5554")
            ]
        );

        let failed = Out::Session(SessionShown::Failed {
            message: "not a capture id: \"c1\"".into(),
        });
        let tap = SessionIntent::TapScreen {
            session_id: session_id(),
            capture_id: "c1".into(),
            x: 1,
            y: 1,
        };
        assert_eq!(answer(&mut synced, tap), [failed]);
    }

    #[test]
    fn an_app_screen_input_that_can_t_be_saved_goes_out_as_failed() {
        let (mut synced, session, capture) = on_app_screen();
        answer(&mut synced, show_screen(session));
        synced.replica.core.db().refuse_writes().unwrap();
        let tap = SessionIntent::TapScreen {
            session_id: session.0.to_string(),
            capture_id: capture.0.to_string(),
            x: 1,
            y: 1,
        };
        let message = SessionPageError::InputNotSent.to_string();
        assert_eq!(
            answer(&mut synced, tap),
            [Out::Session(SessionShown::Failed { message })]
        );
    }
}

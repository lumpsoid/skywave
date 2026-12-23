//! The session page's mapping: intents to calls of its controller, and its
//! screen to [`SessionShown`].

use skywave_pages::pages::session::{
    AgentSettings, BackgroundWork, Frame, Now, NowState, SafetyCheck, SessionModules, SessionPage,
    SessionScreen, StopTarget as PageStopTarget,
};
use skywave_replica::TaskId;

use super::forward::PageIntent;
use super::session_info::info_field;
use super::{Out, Shared};
use crate::intents;
use crate::screen::{effort_view, mode_view};
use crate::signals::{
    AgentSettingsView, AgentState, BackgroundWorkView, EffortOption, LoopRow, ModeOption,
    ModelOption, NoteView, NowBackground, NowOffline, NowStep, NowStop, NowStrip, SafetyCheckView,
    SessionFrameView, SessionIntent, SessionShown, StopHeadings, StopTarget, TaskRow, count,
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
            | SessionIntent::Interrupt { .. }
            | SessionIntent::RetryLink { .. } => None,
        }
    }
}

/// Answers one session intent with the page's screen, or its failure. Nothing
/// while the page is closed or its session is not on this device.
pub(crate) fn handle(shared: &Shared, page: &mut SessionPage, intent: SessionIntent) -> Vec<Out> {
    let shown = match screen(shared, page, intent) {
        Ok(screen) => screen.map(shown),
        Err(message) => Some(SessionShown::Failed { message }),
    };
    shown.map(Out::Session).into_iter().collect()
}

fn screen(
    shared: &Shared,
    page: &mut SessionPage,
    intent: SessionIntent,
) -> Result<Option<SessionScreen>, String> {
    let modules = modules(shared);
    let session = |id: &str| intents::id("session", id);
    let answer = match intent {
        SessionIntent::Open {
            epoch: _,
            visit,
            session_id,
        } => return Ok(page.open(visit, session(&session_id)?, modules)),
        SessionIntent::Close { visit } => {
            page.close(visit);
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
            page.create_like(session(&session_id)?, modules)
        }
        SessionIntent::StopAgent { session_id } => page.stop_agent(session(&session_id)?, modules),
        SessionIntent::StopTask {
            session_id,
            task_id,
        } => page.stop_task(session(&session_id)?, &TaskId(task_id), modules),
        SessionIntent::Interrupt { session_id } => page.interrupt(session(&session_id)?, modules),
        SessionIntent::RetryLink { session_id } => page.retry_link(session(&session_id)?, modules),
    };
    answer.map_err(|error| error.to_string())
}

/// The page if the replica's change changed it, for a follow; `None` while
/// closed.
pub(crate) fn refresh(shared: &Shared, page: &mut SessionPage) -> Option<Out> {
    page.synced(modules(shared)).map(shown).map(Out::Session)
}

fn modules(shared: &Shared) -> SessionModules<'_> {
    SessionModules { core: &shared.core }
}

fn shown(screen: SessionScreen) -> SessionShown {
    SessionShown::Page {
        session_id: screen.session.0.to_string(),
        frame: Box::new(frame_view(screen.frame)),
        now: Box::new(now_strip(screen.now)),
        work: Box::new(work_view(screen.work)),
        agent: Box::new(agent_view(screen.agent)),
        safety_check: safety_check_view(screen.safety_check),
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
        CommandKind, Effort, Event, EventBatch, EventKind, PermissionMode, SessionState,
    };
    use skywave_replica::{
        Action, BackgroundTask, ContextId, LinkReport, PairedLink, Seq, SessionId, TaskKind,
    };

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked};
    use super::*;
    use crate::signals::{
        EffortView, LinkIntent, ListKindView, PermissionModeView, SessionInfoIntent, SessionsIntent,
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

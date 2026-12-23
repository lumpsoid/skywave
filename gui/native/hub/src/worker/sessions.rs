//! The session list's mapping: intents to calls of its controller, and its
//! screen to [`SessionsShown`].

use skywave_pages::pages::sessions::{
    Creating, DeleteFrom, Group, Note, Row, RowState, SessionsModules, SessionsPage,
    SessionsPageError, SessionsScreen,
};
use skywave_replica::ListKind;

use super::forward::PageIntent;
use super::{Clock, Out, Shared};
use crate::intents;
use crate::signals::{
    AgentState, CreatingView, DeleteFromView, ListKindView, NoteView, SessionGroupView,
    SessionRowView, SessionsIntent, SessionsShown, count,
};

impl PageIntent for SessionsIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            SessionsIntent::Open { epoch, .. } => Some(*epoch),
            SessionsIntent::Close { .. }
            | SessionsIntent::Show { .. }
            | SessionsIntent::SetArchived { .. }
            | SessionsIntent::Rename { .. }
            | SessionsIntent::Delete { .. }
            | SessionsIntent::RemoveWorktree { .. }
            | SessionsIntent::CreateLike { .. }
            | SessionsIntent::Dismiss { .. } => None,
        }
    }
}

/// Answers one intent of the session list with its screen, or its failure.
/// Nothing while the page is closed.
pub(crate) fn handle(
    shared: &Shared,
    page: &mut SessionsPage,
    intent: SessionsIntent,
    clock: Clock,
) -> Vec<Out> {
    if let SessionsIntent::Close { visit } = intent {
        page.close(visit);
        return Vec::new();
    }
    let modules = modules(shared);
    let screen = clock.run(|now| operate(page, intent, modules, now));
    answer(screen).into_iter().collect()
}

fn operate(
    page: &mut SessionsPage,
    intent: SessionsIntent,
    modules: SessionsModules<'_>,
    now: i64,
) -> Result<Option<SessionsScreen>, String> {
    let session = |id: String| intents::id("session", &id);
    let answered = match intent {
        SessionsIntent::Open {
            epoch: _,
            visit,
            list,
        } => Ok(Some(page.open(visit, list.into(), modules, now))),
        SessionsIntent::Close { .. } => Ok(None),
        SessionsIntent::Show { list } => Ok(page.show(list.into(), modules, now)),
        SessionsIntent::SetArchived {
            session_id,
            archived,
        } => page.set_archived(session(session_id)?, archived, modules, now),
        SessionsIntent::Rename { session_id, name } => {
            page.rename(session(session_id)?, name, modules, now)
        }
        SessionsIntent::Delete { session_id, from } => {
            page.delete(session(session_id)?, from.into(), modules, now)
        }
        SessionsIntent::RemoveWorktree { session_id } => {
            page.remove_worktree(session(session_id)?, modules, now)
        }
        SessionsIntent::CreateLike { session_id } => {
            page.create_like(session(session_id)?, modules, now)
        }
        SessionsIntent::Dismiss { command_id } => {
            page.dismiss(intents::id("command", &command_id)?, modules, now)
        }
    };
    answered.map_err(|error| error.to_string())
}

/// The list if the replica's change, or the time passed, changed it. `None`
/// while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut SessionsPage, clock: Clock) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    let modules = modules(shared);
    answer(clock.run(|now| Ok::<_, SessionsPageError>(page.synced(modules, now))))
}

fn modules(shared: &Shared) -> SessionsModules<'_> {
    SessionsModules { core: &shared.core }
}

fn answer(screen: Result<Option<SessionsScreen>, String>) -> Option<Out> {
    let shown = match screen {
        Ok(screen) => shown(screen?),
        Err(message) => SessionsShown::Failed { message },
    };
    Some(Out::Sessions(shown))
}

fn shown(screen: SessionsScreen) -> SessionsShown {
    SessionsShown::List {
        list: screen.list.into(),
        rows: screen.rows.into_iter().map(row_view).collect(),
        groups: screen.groups.into_iter().map(group_view).collect(),
        creating: screen.creating.into_iter().map(creating_view).collect(),
        empty_label: screen.empty,
        can_create: screen.can_create,
        marks_archived: screen.marks_archived,
    }
}

fn row_view(row: Row) -> SessionRowView {
    SessionRowView {
        session_id: row.id.0.to_string(),
        title: row.title,
        rename_initial: row.rename_initial,
        rename: row.rename.map(note_view),
        workdir: row.workdir,
        workdir_name: row.workdir_name,
        branch: row.branch,
        state: row.state.into(),
        error: row.error,
        unread: u32::try_from(row.unread).unwrap_or(u32::MAX),
        approvals_label: row.approvals,
        has_draft: row.has_draft,
        cost_label: row.cost,
        last_activity_label: row.last_activity,
        importing_label: row.importing,
        archived: row.archived,
        deletable: row.deletable,
        deletable_everywhere: row.deletable_everywhere,
        delete_blocked_label: row.delete_blocked,
        removable: row.removable,
        worktree_removed: row.worktree_removed,
    }
}

fn group_view(group: Group) -> SessionGroupView {
    SessionGroupView {
        key: group.key,
        name: group.name,
        rows: group.rows.into_iter().map(count).collect(),
    }
}

fn creating_view(creating: Creating) -> CreatingView {
    CreatingView {
        session_id: creating.id.0.to_string(),
        command_id: creating.command.0.to_string(),
        workdir: creating.workdir,
        note: note_view(creating.note),
        dismissable: creating.dismissable,
    }
}

fn note_view(note: Note) -> NoteView {
    NoteView {
        label: note.label,
        failed: note.failed,
    }
}

impl From<RowState> for AgentState {
    fn from(state: RowState) -> AgentState {
        match state {
            RowState::Idle => AgentState::Idle,
            RowState::Working => AgentState::Working,
            RowState::AwaitingApproval => AgentState::AwaitingApproval,
            RowState::Errored => AgentState::Errored,
            RowState::Stopped => AgentState::Stopped,
        }
    }
}

impl From<ListKindView> for ListKind {
    fn from(list: ListKindView) -> ListKind {
        match list {
            ListKindView::Active => ListKind::Active,
            ListKindView::Archived => ListKind::Archived,
            ListKindView::All => ListKind::All,
        }
    }
}

impl From<ListKind> for ListKindView {
    fn from(list: ListKind) -> ListKindView {
        match list {
            ListKind::Active => ListKindView::Active,
            ListKind::Archived => ListKindView::Archived,
            ListKind::All => ListKindView::All,
        }
    }
}

impl From<DeleteFromView> for DeleteFrom {
    fn from(from: DeleteFromView) -> DeleteFrom {
        match from {
            DeleteFromView::ThisDevice => DeleteFrom::ThisDevice,
            DeleteFromView::Everywhere => DeleteFrom::Everywhere,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{
        CommandKind, CommandResult, ContextId, Event, EventBatch, EventKind, RejectReason, Worktree,
    };
    use skywave_replica::{DeviceId, LinkReport, PairedLink, Seq, SessionId};

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked};
    use super::*;

    const OPEN: SessionsIntent = SessionsIntent::Open {
        epoch: 0,
        visit: 1,
        list: ListKindView::Active,
    };

    /// The session's event `kind`, logged at `seq`, when the test clock
    /// started counting, as the link brings it.
    fn logged(session_id: SessionId, kind: EventKind, seq: u64) -> Request {
        let event = Event {
            session_id,
            at: chrono::DateTime::UNIX_EPOCH,
            command_id: None,
            context: ContextId::first_of(session_id),
            kind,
        };
        linked(LinkReport::Batch(EventBatch {
            from: Seq(seq),
            events: vec![event],
        }))
    }

    /// An online worker over a replica with one session, in a worktree.
    fn synced() -> (Synced, SessionId) {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let session = SessionId::new();
        let created = EventKind::SessionCreated {
            workdir: "/srv/app.worktrees/feat-x".into(),
            context_name: "start".into(),
            from: None,
            worktree: Some(Worktree {
                repo: "/srv/app".into(),
                branch: "feat-x".into(),
            }),
        };
        assert_eq!(synced.worker.answer(logged(session, created, 1)), []);
        (synced, session)
    }

    fn sessions(synced: &mut Synced, intent: SessionsIntent) -> Vec<Out> {
        synced.worker.answer(Request::Sessions(intent))
    }

    /// The first row of the list that went out.
    fn row(outs: &[Out]) -> &SessionRowView {
        match outs {
            [Out::Sessions(SessionsShown::List { rows, .. })] => &rows[0],
            other => panic!("expected the list, got {other:?}"),
        }
    }

    fn creating(outs: &[Out]) -> &[CreatingView] {
        match outs {
            [Out::Sessions(SessionsShown::List { creating, .. })] => creating,
            other => panic!("expected the list, got {other:?}"),
        }
    }

    /// The commands waiting to be sent, oldest first.
    fn queued(synced: &Synced) -> Vec<CommandKind> {
        let outbox = synced.replica.core.seam().pending_outbox().unwrap();
        outbox.into_iter().map(|e| e.command.kind).collect()
    }

    #[test]
    fn opening_and_switching_lists_send_them_whole() {
        let (mut synced, session) = synced();
        let outs = sessions(&mut synced, OPEN);
        let row = SessionRowView {
            session_id: session.0.to_string(),
            // Worded by the core, whose tests cover both.
            title: row(&outs).title.clone(),
            last_activity_label: row(&outs).last_activity_label.clone(),
            rename_initial: String::new(),
            rename: None,
            workdir: Some("/srv/app.worktrees/feat-x".into()),
            workdir_name: Some("feat-x".into()),
            branch: Some("feat-x".into()),
            state: AgentState::Idle,
            error: None,
            unread: 0,
            approvals_label: None,
            has_draft: false,
            cost_label: None,
            importing_label: None,
            archived: false,
            deletable: false,
            deletable_everywhere: false,
            delete_blocked_label: None,
            removable: true,
            worktree_removed: false,
        };
        let shown = SessionsShown::List {
            list: ListKindView::Active,
            rows: vec![row],
            groups: vec![SessionGroupView {
                key: "/srv/app".into(),
                name: "app".into(),
                rows: vec![0],
            }],
            creating: Vec::new(),
            empty_label: None,
            can_create: true,
            marks_archived: false,
        };
        assert_eq!(outs, [Out::Sessions(shown)]);

        let archived = SessionsIntent::Show {
            list: ListKindView::Archived,
        };
        let shown = SessionsShown::List {
            list: ListKindView::Archived,
            rows: Vec::new(),
            groups: Vec::new(),
            creating: Vec::new(),
            empty_label: Some("No archived sessions.".into()),
            can_create: false,
            marks_archived: false,
        };
        assert_eq!(sessions(&mut synced, archived), [Out::Sessions(shown)]);
    }

    #[test]
    fn each_row_intent_reaches_its_operation() {
        let (mut synced, session) = synced();
        sessions(&mut synced, OPEN);
        let session_id = || session.0.to_string();

        let rename = SessionsIntent::Rename {
            session_id: session_id(),
            name: "better".into(),
        };
        let outs = sessions(&mut synced, rename);
        assert!(!row(&outs).rename.as_ref().unwrap().failed);
        let like = SessionsIntent::CreateLike {
            session_id: session_id(),
        };
        assert_eq!(creating(&sessions(&mut synced, like)).len(), 1);
        let remove = SessionsIntent::RemoveWorktree {
            session_id: session_id(),
        };
        sessions(&mut synced, remove);
        let archive = SessionsIntent::SetArchived {
            session_id: session_id(),
            archived: true,
        };
        sessions(&mut synced, archive);

        let queued = queued(&synced);
        assert!(
            matches!(
                &queued[..],
                [
                    CommandKind::RenameSession { .. },
                    CommandKind::CreateSession { .. },
                    CommandKind::RemoveWorktree { .. },
                    CommandKind::SetSessionArchived { archived: true, .. },
                ]
            ),
            "{queued:?}"
        );
    }

    #[test]
    fn a_session_is_deleted_from_this_device_or_everywhere() {
        for from in [DeleteFromView::ThisDevice, DeleteFromView::Everywhere] {
            let (mut synced, session) = synced();
            let by = DeviceId::new();
            let removed = EventKind::WorktreeRemoved { by };
            synced.worker.answer(logged(session, removed, 2));
            let archived = EventKind::SessionArchived { archived: true, by };
            synced.worker.answer(logged(session, archived, 3));
            sessions(&mut synced, OPEN);
            let delete = SessionsIntent::Delete {
                session_id: session.0.to_string(),
                from,
            };
            sessions(&mut synced, delete);
            let asked = matches!(&queued(&synced)[..], [CommandKind::DeleteSession { .. }]);
            assert_eq!(asked, from == DeleteFromView::Everywhere, "{from:?}");
            let kept = synced.replica.core.sessions(ListKind::All).sessions.len();
            if from == DeleteFromView::ThisDevice {
                assert_eq!(kept, 0);
            }
        }
    }

    #[test]
    fn a_refused_creation_is_dismissed() {
        let (mut synced, session) = synced();
        sessions(&mut synced, OPEN);
        let like = SessionsIntent::CreateLike {
            session_id: session.0.to_string(),
        };
        sessions(&mut synced, like);
        let seam = synced.replica.core.seam();
        let id = seam.pending_outbox().unwrap()[0].command.id;
        seam.command_sending(id).unwrap();
        let refused = CommandResult::Rejected {
            reason: RejectReason::ShellRunning,
        };
        seam.command_result(id, &refused).unwrap();

        let outs = synced.worker.answer(Request::ReplicaChanged);
        let shown = &creating(&outs)[0];
        assert!(shown.note.failed && shown.dismissable, "{shown:?}");
        let dismiss = SessionsIntent::Dismiss {
            command_id: shown.command_id.clone(),
        };
        assert_eq!(creating(&sessions(&mut synced, dismiss)), []);
    }

    #[test]
    fn a_failure_goes_out_as_failed() {
        let (mut synced, session) = synced();
        sessions(&mut synced, OPEN);
        let archive = |session_id: String| SessionsIntent::SetArchived {
            session_id,
            archived: true,
        };
        let message = "not a session id: \"nope\"".to_owned();
        assert_eq!(
            sessions(&mut synced, archive("nope".into())),
            [Out::Sessions(SessionsShown::Failed { message })]
        );
        synced.replica.core.db().refuse_writes().unwrap();
        let outs = sessions(&mut synced, archive(session.0.to_string()));
        assert!(
            matches!(&outs[..], [Out::Sessions(SessionsShown::Failed { .. })]),
            "{outs:?}"
        );
    }

    #[test]
    fn it_follows_the_minutes_and_sync_and_says_nothing_twice() {
        let (mut synced, session) = synced();
        sessions(&mut synced, OPEN);
        assert_eq!(synced.worker.answer(Request::ReplicaChanged), []);

        // The test clock goes on a second at each read.
        let ticked = (0..60)
            .map(|_| synced.worker.answer(Request::Tick))
            .find(|outs| !outs.is_empty())
            .expect("the age changes within a minute");
        assert_eq!(row(&ticked).session_id, session.0.to_string());

        // Another device archived it.
        let by = DeviceId::new();
        let archived = EventKind::SessionArchived { archived: true, by };
        let outs = synced.worker.answer(logged(session, archived, 2));
        let [Out::Sessions(SessionsShown::List { rows, .. })] = &outs[..] else {
            panic!("expected the list, got {outs:?}");
        };
        assert_eq!(rows[..], []);
    }

    #[test]
    fn a_closed_list_answers_nothing() {
        let (mut synced, session) = synced();
        sessions(&mut synced, OPEN);
        let close = SessionsIntent::Close { visit: 1 };
        assert_eq!(sessions(&mut synced, close), []);
        let rename = SessionsIntent::Rename {
            session_id: session.0.to_string(),
            name: "late".into(),
        };
        assert_eq!(sessions(&mut synced, rename), []);
        assert_eq!(synced.worker.answer(Request::Tick), []);
    }
}

//! The session list's mapping: intents to calls of its controller, and its
//! screen to [`SessionsShown`].

use skywave_pages::pages::sessions::{
    Creating, DeleteFrom, DeleteOffer, Directories, Directory, Group, NewSession, Note,
    OutsideConversation, OutsideConversations, Row, RowState, SessionsModules, SessionsPage,
    SessionsPageError, SessionsScreen,
};
use skywave_pages::preferences::Preferences;
use skywave_proto::{ConversationsResult, DirsResult};
use skywave_replica::{Core, ListKind, SessionId, TransportError};

use super::forward::PageIntent;
use super::{Clock, Out, Shared};
use crate::intents;
use crate::signals::{
    AgentState, CandidateView, CompletionPopup, ConversationRowView, ConversationsView,
    CreatePrompt, CreatePromptIntent, CreatingView, DeleteFromView, DeleteOfferView, ListKindView,
    NewSessionView, NoteView, SessionGroupView, SessionRowView, SessionsIntent, SessionsShown,
    count,
};

impl PageIntent for SessionsIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            SessionsIntent::Open { epoch, .. } => Some(*epoch),
            SessionsIntent::Close { .. }
            | SessionsIntent::Cover { .. }
            | SessionsIntent::Show { .. }
            | SessionsIntent::Back
            | SessionsIntent::SetPlain { .. }
            | SessionsIntent::SetArchived { .. }
            | SessionsIntent::Rename { .. }
            | SessionsIntent::Delete { .. }
            | SessionsIntent::RemoveWorktree { .. }
            | SessionsIntent::CreateLike { .. }
            | SessionsIntent::Dismiss { .. }
            | SessionsIntent::CreateOpen
            | SessionsIntent::Create { .. }
            | SessionsIntent::CreateClose
            | SessionsIntent::ConversationsOpen
            | SessionsIntent::ConversationPick { .. }
            | SessionsIntent::ConversationsClose => None,
        }
    }
}

/// Answers one intent of the session list with its screen, or its failure.
/// Nothing while the page is closed or covered.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut SessionsPage,
    intent: SessionsIntent,
    clock: Clock,
) -> Vec<Out> {
    if let SessionsIntent::Close { visit } = intent {
        page.close(visit);
        return Vec::new();
    }
    if let SessionsIntent::Cover { visit } = intent {
        page.cover(visit);
        return Vec::new();
    }
    let screen = clock.run(|now| operate(page, intent, shared, now));
    answer(screen).into_iter().collect()
}

fn operate(
    page: &mut SessionsPage,
    intent: SessionsIntent,
    shared: &mut Shared,
    now: i64,
) -> Result<Option<SessionsScreen>, String> {
    let session = |id: String| intents::id("session", &id);
    let (core, preferences) = (&shared.core, &shared.preferences);
    let answered = match intent {
        SessionsIntent::Open { epoch: _, visit } => {
            Ok(Some(page.open(visit, core, preferences, now)))
        }
        // `handle` took it.
        SessionsIntent::Close { .. } | SessionsIntent::Cover { .. } => Ok(None),
        SessionsIntent::Show { list } => Ok(page.show(list.into(), core, preferences, now)),
        SessionsIntent::Back => Ok(page.back(core, preferences, now)),
        SessionsIntent::SetPlain { on } => page.set_plain(on, modules(shared), now),
        SessionsIntent::SetArchived {
            session_id,
            archived,
        } => page.set_archived(session(session_id)?, archived, modules(shared), now),
        SessionsIntent::Rename { session_id, name } => {
            page.rename(session(session_id)?, name, modules(shared), now)
        }
        SessionsIntent::Delete { session_id, from } => {
            page.delete(session(session_id)?, from.into(), modules(shared), now)
        }
        SessionsIntent::RemoveWorktree { session_id } => {
            page.remove_worktree(session(session_id)?, modules(shared), now)
        }
        SessionsIntent::CreateLike {
            session_id,
            new_session_id,
        } => {
            let new = session(new_session_id)?;
            let fresh = SessionId::new();
            page.create_like(session(session_id)?, new, fresh, modules(shared), now)
        }
        SessionsIntent::Dismiss { command_id } => {
            page.dismiss(intents::id("command", &command_id)?, modules(shared), now)
        }
        SessionsIntent::CreateOpen => Ok(page.start_new(core, preferences, now)),
        SessionsIntent::Create { intent } => prompt(page, intent, shared, now),
        SessionsIntent::CreateClose => Ok(page.close_new(core, preferences, now)),
        SessionsIntent::ConversationsOpen => Ok(page.list_conversations(core, preferences, now)),
        SessionsIntent::ConversationPick { conversation_id } => {
            let new = SessionId::new();
            page.continue_conversation(&conversation_id, new, modules(shared), now)
        }
        SessionsIntent::ConversationsClose => Ok(page.close_conversations(core, preferences, now)),
    };
    answered.map_err(|error| error.to_string())
}

fn prompt(
    page: &mut SessionsPage,
    intent: CreatePromptIntent,
    shared: &mut Shared,
    now: i64,
) -> Result<Option<SessionsScreen>, SessionsPageError> {
    let (core, preferences) = (&shared.core, &shared.preferences);
    match intent {
        CreatePromptIntent::WorkdirTyped { rev, workdir } => {
            Ok(page.workdir_typed(rev, &workdir, core, preferences, now))
        }
        CreatePromptIntent::ConversationTyped { rev, conversation } => {
            Ok(page.conversation_typed(rev, &conversation, core, preferences, now))
        }
        CreatePromptIntent::WorktreeTyped { rev, worktree } => {
            Ok(page.worktree_typed(rev, &worktree, core, preferences, now))
        }
        CreatePromptIntent::Complete => Ok(page.complete_workdir(core, preferences, now)),
        CreatePromptIntent::Move { up } => Ok(page.move_highlight(up, core, preferences, now)),
        CreatePromptIntent::Enter { path } => {
            Ok(page.enter_directory(&path, core, preferences, now))
        }
        CreatePromptIntent::Accept => page.accept(SessionId::new(), modules(shared), now),
        CreatePromptIntent::Cancel => Ok(page.cancel_new(core, preferences, now)),
    }
}

/// Takes the server's answer to the listing `req` of a directory. Nothing
/// while the page is closed.
pub(crate) fn directories_listed(
    shared: &Shared,
    page: &mut SessionsPage,
    req: u64,
    result: Result<DirsResult, TransportError>,
    clock: Clock,
) -> Vec<Out> {
    listed(shared, page, clock, |page, core, preferences, now| {
        page.directories_listed(req, result, core, preferences, now)
    })
}

/// Takes the server's answer to the listing `req` of its agent's
/// conversations. Nothing while the page is closed.
pub(crate) fn conversations_listed(
    shared: &Shared,
    page: &mut SessionsPage,
    req: u64,
    result: Result<ConversationsResult, TransportError>,
    clock: Clock,
) -> Vec<Out> {
    listed(shared, page, clock, |page, core, preferences, now| {
        page.conversations_listed(req, result, core, preferences, now)
    })
}

fn listed(
    shared: &Shared,
    page: &mut SessionsPage,
    clock: Clock,
    take: impl FnOnce(&mut SessionsPage, &Core, &Preferences, i64) -> Option<SessionsScreen>,
) -> Vec<Out> {
    let screen = clock
        .run(|now| Ok::<_, SessionsPageError>(take(page, &shared.core, &shared.preferences, now)));
    answer(screen).into_iter().collect()
}

/// Has the page follow the replica's change: an open prompt, paired again,
/// lists its directories anew. Before the follows.
pub(crate) fn follow(shared: &Shared, page: &mut SessionsPage) {
    page.follow(&shared.core);
}

/// The list if the replica's change, or the time passed, changed it. `None`
/// while closed or covered. Asks for nothing.
pub(crate) fn refresh(shared: &Shared, page: &mut SessionsPage, clock: Clock) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    let (core, preferences) = (&shared.core, &shared.preferences);
    answer(clock.run(|now| Ok::<_, SessionsPageError>(page.synced(core, preferences, now))))
}

fn modules(shared: &mut Shared) -> SessionsModules<'_> {
    SessionsModules {
        core: &mut shared.core,
        preferences: &mut shared.preferences,
    }
}

fn answer(screen: Result<Option<SessionsScreen>, String>) -> Option<Out> {
    let shown = match screen {
        Ok(screen) => shown(screen?),
        Err(message) => SessionsShown::Failed { message },
    };
    Some(Out::Sessions(shown))
}

pub(super) fn shown(screen: SessionsScreen) -> SessionsShown {
    SessionsShown::List {
        list: screen.list.into(),
        can_go_back: screen.can_go_back,
        plain: screen.plain,
        rows: screen.rows.into_iter().map(row_view).collect(),
        groups: screen.groups.into_iter().map(group_view).collect(),
        creating: screen.creating.into_iter().map(creating_view).collect(),
        empty_label: screen.empty,
        can_create: screen.can_create,
        marks_archived: screen.marks_archived,
        new_session: screen.new_session.map(new_session_view),
        opened_id: screen.opened.map(|id| id.0.to_string()),
        next_session_id: screen.next_session.0.to_string(),
    }
}

fn new_session_view(new: NewSession) -> NewSessionView {
    NewSessionView {
        prompt: CreatePrompt {
            input: new.workdir,
            input_rev: new.rev,
            workdir_problem: new.workdir_problem,
            popup: new.directories.map(popup_view),
            status_line: new.status_line,
            conversation: new.conversation,
            worktree: new.worktree,
        },
        conversations: new.conversations.map(conversations_view),
    }
}

fn popup_view(directories: Directories) -> CompletionPopup {
    let candidate = |directory: Directory| CandidateView {
        path: directory.path,
        label: directory.label,
        recent: directory.recent,
    };
    CompletionPopup {
        candidates: directories.rows.into_iter().map(candidate).collect(),
        selected: directories.highlighted.map(count),
        stale: directories.stale,
        loading: directories.loading,
        empty_label: directories.empty,
    }
}

fn conversations_view(conversations: OutsideConversations) -> ConversationsView {
    let row = |row: OutsideConversation| ConversationRowView {
        conversation_id: row.id,
        title: row.title,
        detail: row.detail,
        link_label: row.link,
        session_id: row.session.map(|id| id.0.to_string()),
    };
    ConversationsView {
        rows: conversations.rows.into_iter().map(row).collect(),
        status_label: conversations.status,
        empty_label: conversations.empty,
        unavailable: conversations.unavailable,
    }
}

fn row_view(row: Row) -> SessionRowView {
    SessionRowView {
        session_id: row.id.0.to_string(),
        title: row.title,
        rename_initial: row.rename_initial,
        rename: row.rename.map(note_view),
        rename_spoken: row.rename_spoken,
        workdir: row.workdir,
        workdir_name: row.workdir_name,
        branch: row.branch,
        state: row.state.into(),
        marks_state: row.marks_state,
        error: row.error,
        unread: u32::try_from(row.unread).unwrap_or(u32::MAX),
        approvals_label: row.approvals,
        has_draft: row.has_draft,
        cost_label: row.cost,
        last_activity_label: row.last_activity,
        importing_label: row.importing,
        archived: row.archived,
        delete: row.delete.into(),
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

impl From<DeleteOffer> for DeleteOfferView {
    fn from(offer: DeleteOffer) -> DeleteOfferView {
        match offer {
            DeleteOffer::None => DeleteOfferView::None,
            DeleteOffer::Blocked { reason } => DeleteOfferView::Blocked { reason },
            DeleteOffer::Offered { everywhere } => DeleteOfferView::Offered { everywhere },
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
    use skywave_proto::OutsideConversation as Outside;
    use skywave_proto::{
        CommandKind, CommandResult, ContextId, Event, EventBatch, EventKind, RejectReason, Worktree,
    };
    use skywave_replica::{
        DeviceId, LinkReport, PageAnswer, PairedLink, Request as CoreRequest, Seq, SessionId,
        SyncReport,
    };

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked, next_request};
    use super::*;

    const OPEN: SessionsIntent = SessionsIntent::Open { epoch: 0, visit: 1 };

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

    /// The id the list that went out offers New session here.
    fn next_session_id(outs: &[Out]) -> String {
        match outs {
            [
                Out::Sessions(SessionsShown::List {
                    next_session_id, ..
                }),
            ] => next_session_id.clone(),
            other => panic!("expected the list, got {other:?}"),
        }
    }

    /// A row's New session here, as Dart sends it from the list `outs`.
    fn create_like(session: SessionId, outs: &[Out]) -> SessionsIntent {
        SessionsIntent::CreateLike {
            session_id: session.0.to_string(),
            new_session_id: next_session_id(outs),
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
            rename_spoken: None,
            workdir: Some("/srv/app.worktrees/feat-x".into()),
            workdir_name: Some("feat-x".into()),
            branch: Some("feat-x".into()),
            state: AgentState::Idle,
            marks_state: false,
            error: None,
            unread: 0,
            approvals_label: None,
            has_draft: false,
            cost_label: None,
            importing_label: None,
            archived: false,
            delete: DeleteOfferView::None,
            removable: true,
            worktree_removed: false,
        };
        let shown = SessionsShown::List {
            list: ListKindView::Active,
            can_go_back: false,
            plain: false,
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
            new_session: None,
            opened_id: None,
            next_session_id: next_session_id(&outs),
        };
        let next = next_session_id(&outs);
        assert_eq!(outs, [Out::Sessions(shown)]);

        let archived = SessionsIntent::Show {
            list: ListKindView::Archived,
        };
        let shown = SessionsShown::List {
            list: ListKindView::Archived,
            can_go_back: true,
            plain: false,
            rows: Vec::new(),
            groups: Vec::new(),
            creating: Vec::new(),
            empty_label: Some("No archived sessions.".into()),
            can_create: false,
            marks_archived: false,
            new_session: None,
            opened_id: None,
            next_session_id: next,
        };
        assert_eq!(sessions(&mut synced, archived), [Out::Sessions(shown)]);

        let back = sessions(&mut synced, SessionsIntent::Back);
        let [
            Out::Sessions(SessionsShown::List {
                list, can_go_back, ..
            }),
        ] = back.as_slice()
        else {
            panic!("{back:?}");
        };
        assert_eq!((*list, *can_go_back), (ListKindView::Active, false));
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
        let like = create_like(session, &outs);
        let created = sessions(&mut synced, like.clone());
        assert_eq!(creating(&created).len(), 1);
        assert_ne!(next_session_id(&created), next_session_id(&outs));
        // A second tap of the same list starts none.
        sessions(&mut synced, like);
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
        let outs = sessions(&mut synced, OPEN);
        sessions(&mut synced, create_like(session, &outs));
        let seam = synced.replica.core.seam();
        let id = seam.pending_outbox().unwrap()[0].command.id;
        seam.command_sending(id).unwrap();
        let refused = CommandResult::Rejected {
            reason: RejectReason::ShellRunning,
        };
        seam.command_result(id, &refused).unwrap();

        let outs = synced.worker.answer(next_request());
        let shown = &creating(&outs)[0];
        assert!(shown.note.failed && shown.dismissable, "{shown:?}");
        let dismiss = SessionsIntent::Dismiss {
            command_id: shown.command_id.clone(),
        };
        assert_eq!(creating(&sessions(&mut synced, dismiss)), []);
    }

    #[test]
    fn the_layout_is_switched_for_every_list() {
        let (mut synced, _) = synced();
        sessions(&mut synced, OPEN);
        let plain = |outs: &[Out]| match outs {
            [Out::Sessions(SessionsShown::List { plain, .. })] => *plain,
            other => panic!("expected the list, got {other:?}"),
        };
        let switch = SessionsIntent::SetPlain { on: true };
        assert!(plain(&sessions(&mut synced, switch)));
        let archived = SessionsIntent::Show {
            list: ListKindView::Archived,
        };
        assert!(plain(&sessions(&mut synced, archived)));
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
        assert_eq!(synced.worker.answer(next_request()), []);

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

    #[test]
    fn a_covered_list_is_sent_nothing_until_it_opens_again() {
        let (mut synced, session) = synced();
        sessions(&mut synced, OPEN);
        let cover = SessionsIntent::Cover { visit: 1 };
        assert_eq!(sessions(&mut synced, cover), []);
        let archived = EventKind::SessionArchived {
            archived: true,
            by: DeviceId::new(),
        };
        assert_eq!(synced.worker.answer(logged(session, archived, 2)), []);

        let outs = sessions(&mut synced, OPEN);
        let [Out::Sessions(SessionsShown::List { rows, .. })] = &outs[..] else {
            panic!("expected the list, got {outs:?}");
        };
        assert_eq!(rows[..], []);
    }

    /// The new-session prompt that went out, and the picker over it.
    fn new_session(outs: &[Out]) -> Option<&NewSessionView> {
        match outs.first() {
            Some(Out::Sessions(SessionsShown::List { new_session, .. })) => new_session.as_ref(),
            other => panic!("expected the list, got {other:?}"),
        }
    }

    fn prompt(outs: &[Out]) -> &CreatePrompt {
        &new_session(outs).expect("the prompt is open").prompt
    }

    /// An online worker with the prompt open.
    fn prompted() -> (Synced, SessionId) {
        let (mut synced, session) = synced();
        sessions(&mut synced, OPEN);
        sessions(&mut synced, SessionsIntent::CreateOpen);
        (synced, session)
    }

    fn create(synced: &mut Synced, intent: CreatePromptIntent) -> Vec<Out> {
        sessions(synced, SessionsIntent::Create { intent })
    }

    /// What the server answers to the newest listing asked of it.
    fn server_answers(synced: &mut Synced) -> Vec<Out> {
        let asked = synced.requests.try_iter().filter_map(|asked| match asked {
            CoreRequest::ListDirs { req, .. } => Some((
                req,
                PageAnswer::Dirs(Ok(DirsResult::Listed {
                    dir: "/srv".into(),
                    names: vec!["app".into(), "web".into()],
                    truncated: false,
                })),
            )),
            CoreRequest::ListConversations { req } => {
                let conversations = vec![Outside {
                    id: "abc-123".into(),
                    workdir: "/srv/web".into(),
                    title: Some("fix the build".into()),
                    first_prompt: None,
                    last_active: chrono::DateTime::UNIX_EPOCH,
                    messages: 42,
                    session: None,
                }];
                Some((
                    req,
                    PageAnswer::Conversations(Ok(ConversationsResult::Listed {
                        conversations,
                        truncated: false,
                    })),
                ))
            }
            _ => None,
        });
        let (req, answer) = asked.last().expect("a listing was asked for");
        let report = SyncReport::Answer { req, answer };
        synced.worker.answer(Request::Sync(report))
    }

    #[test]
    fn each_prompt_intent_reaches_its_operation() {
        let (mut synced, _) = prompted();
        let typed = CreatePromptIntent::WorkdirTyped {
            rev: 1,
            workdir: "/srv/".into(),
        };
        assert_eq!(prompt(&create(&mut synced, typed)).input, "/srv/");
        let outs = server_answers(&mut synced);
        let popup = prompt(&outs).popup.as_ref().unwrap();
        let web = popup.candidates.iter().find(|c| c.label == "web");
        assert_eq!(web.unwrap().path, "/srv/web");

        let down = CreatePromptIntent::Move { up: false };
        let outs = create(&mut synced, down);
        assert_eq!(prompt(&outs).popup.as_ref().unwrap().selected, Some(0));
        let up = CreatePromptIntent::Move { up: true };
        let outs = create(&mut synced, up);
        assert_eq!(prompt(&outs).popup.as_ref().unwrap().selected, None);

        let enter = CreatePromptIntent::Enter {
            path: "/srv/web".into(),
        };
        let filled = prompt(&create(&mut synced, enter)).clone();
        assert_eq!(filled.input, "/srv/web/");
        assert!(filled.input_rev > 1);

        synced.requests.try_iter().for_each(drop);
        create(&mut synced, CreatePromptIntent::Complete);
        let asked_again = synced
            .requests
            .try_iter()
            .any(|asked| matches!(asked, CoreRequest::ListDirs { .. }));
        assert!(asked_again, "with nothing to fill it lists again");

        let rev = filled.input_rev;
        let conversation = CreatePromptIntent::ConversationTyped {
            rev,
            conversation: "abc".into(),
        };
        let outs = create(&mut synced, conversation);
        assert_eq!(prompt(&outs).conversation, "abc");
        let worktree = CreatePromptIntent::WorktreeTyped {
            rev,
            worktree: "feat-y".into(),
        };
        let outs = create(&mut synced, worktree);
        assert_eq!(prompt(&outs).worktree, "feat-y");

        let outs = create(&mut synced, CreatePromptIntent::Accept);
        assert_eq!(new_session(&outs), None);
        let queued = queued(&synced);
        let [
            CommandKind::CreateSession {
                session_id,
                workdir,
                conversation: Some(id),
                worktree: Some(branch),
                ..
            },
        ] = &queued[..]
        else {
            panic!("one create: {queued:?}");
        };
        assert!(workdir.starts_with("/srv/web") && id == "abc" && branch == "feat-y");
        let opened = match &outs[..] {
            [Out::Sessions(SessionsShown::List { opened_id, .. })] => opened_id.clone(),
            other => panic!("expected the list, got {other:?}"),
        };
        assert_eq!(opened, Some(session_id.0.to_string()), "for Dart to open");
    }

    #[test]
    fn a_blank_workdir_is_refused_under_its_field() {
        let (mut synced, _) = prompted();
        let outs = create(&mut synced, CreatePromptIntent::Accept);
        assert!(prompt(&outs).workdir_problem.is_some());
        assert_eq!(queued(&synced), []);
    }

    #[test]
    fn the_prompt_is_cancelled_or_closed() {
        for intent in [
            SessionsIntent::Create {
                intent: CreatePromptIntent::Cancel,
            },
            SessionsIntent::CreateClose,
        ] {
            let (mut synced, _) = prompted();
            assert_eq!(new_session(&sessions(&mut synced, intent)), None);
        }
    }

    #[test]
    fn a_listed_conversation_is_continued() {
        let (mut synced, _) = prompted();
        sessions(&mut synced, SessionsIntent::ConversationsOpen);
        let outs = server_answers(&mut synced);
        let picker = new_session(&outs).unwrap().conversations.as_ref();
        let row = &picker.expect("the picker is open").rows[0];
        assert_eq!(row.conversation_id, "abc-123");
        assert_eq!(row.title, "fix the build");

        let outs = sessions(&mut synced, SessionsIntent::ConversationsClose);
        assert_eq!(new_session(&outs).unwrap().conversations, None);

        sessions(&mut synced, SessionsIntent::ConversationsOpen);
        server_answers(&mut synced);
        let pick = SessionsIntent::ConversationPick {
            conversation_id: "abc-123".into(),
        };
        assert_eq!(new_session(&sessions(&mut synced, pick)), None);
        let queued = queued(&synced);
        assert!(
            matches!(
                &queued[..],
                [CommandKind::CreateSession { workdir, conversation: Some(id), .. }]
                    if workdir == "/srv/web" && id == "abc-123"
            ),
            "{queued:?}"
        );
    }

    #[test]
    fn a_session_that_could_not_be_saved_is_a_failure_and_keeps_the_prompt() {
        let (mut synced, _) = prompted();
        let typed = CreatePromptIntent::WorkdirTyped {
            rev: 1,
            workdir: "/srv/web".into(),
        };
        create(&mut synced, typed);
        synced.replica.core.db().refuse_writes().unwrap();
        let outs = create(&mut synced, CreatePromptIntent::Accept);
        assert!(
            matches!(&outs[..], [Out::Sessions(SessionsShown::Failed { .. })]),
            "{outs:?}"
        );
        let down = CreatePromptIntent::Move { up: false };
        assert_eq!(prompt(&create(&mut synced, down)).input, "/srv/web");
    }
}

//! [`Core`]: the client's public face. It owns the local store and runs
//! the pure [`Model`]; heads read it when [`Core::changes`] says it changed.

use std::collections::HashMap;
use std::convert::Infallible;
use std::fmt;
use std::path::{Path, PathBuf};
#[cfg(any(test, feature = "fakes"))]
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::Utc;

use crate::action::Action;
use crate::attachment::attachment_path;
use crate::blobs::{remove_all_blob_files, remove_blob_files};
use crate::completion::Completer;
use crate::conversations::Conversations;
use crate::engine::search::Query;
use crate::identity::{IdentityError, Pairing};
use crate::lock::{DataDirLock, LockError};
use crate::model::{
    BlobLease, BlobPolicy, ChangeCount, Changes, LinkFacts, ServerAddresses, Touched,
    WorktreeSession,
};
use crate::pairing::PairUri;
use crate::seam::{Ask, EngineStart, LinkServer, OwnerRequest, Request, Seam};
use crate::session_search::{SearchStep, SessionSearch};
use crate::shell_history::SHELL_HISTORY_MAX;
use crate::state_machine::{Effect, Model, Paired};
use crate::storage::Storage;
use crate::store::{Db, DeviceScan, DeviceScanStep, Purge, Reclaim, Store, StoreError};
use crate::view::{
    AppScreenView, ApprovalsView, BlobId, BlobPending, BlobState, Completion, ConversationPicker,
    ListKind, PairingView, Screen, Seq, SessionAskView, SessionComposerView, SessionContextsView,
    SessionFrameView, SessionId, SessionInfoView, SessionListView, SessionNowView,
    SessionScopeView, SessionSettingsView, SessionTimelineView, StorageView, UsageLimitsView,
    UsageView, WorkdirPane, WorkdirView,
};
use crate::view::{Attention, ComposerMode, DraftAttachments, SettingsView, ShellView};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Identity(#[from] IdentityError),
    /// The data dir is locked, most likely by another client using it.
    #[error(transparent)]
    Lock(#[from] LockError),
    /// The device paired with another server since this engine-side
    /// handle was bound ([`Seam::bound_to`]): what it would write belongs to
    /// the old server's replica, which is gone.
    #[error("the device paired with another server; this work belongs to the old one")]
    Superseded,
    /// [`Core::open`] found a replica this build cannot read: written for
    /// another protocol or schema version, or a stored row that no longer
    /// decodes ([`StoreError::unreadable`]). Heads offer
    /// [`Core::reset_replica`].
    #[error("the local data cannot be read ({reason}); reset it to sync again from the server")]
    ReplicaUnreadable { reason: String },
}

impl CoreError {
    /// A store error, as [`CoreError::ReplicaUnreadable`] when it says the
    /// replica cannot be read.
    fn opening(err: StoreError) -> CoreError {
        if err.unreadable() {
            CoreError::ReplicaUnreadable {
                reason: err.to_string(),
            }
        } else {
            CoreError::Store(err)
        }
    }
}

/// Why [`Core::close`] did not close the store: another handle still holds it
/// (a clone of the core, a [`Seam`]), so it closes when that goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the core is still in use elsewhere; its store stays open")]
pub struct StillInUse;

/// The client core. Cheap to clone; every clone is the same core. It runs
/// nothing itself: whoever opens it runs the engine.
#[derive(Clone)]
pub struct Core {
    pub(crate) shared: Arc<Shared>,
}

/// By its data dir: the replica itself would fill a log.
impl fmt::Debug for Core {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Core")
            .field("data_dir", &self.shared.data_dir)
            .finish_non_exhaustive()
    }
}

pub(crate) struct Shared {
    pub(crate) data_dir: PathBuf,
    pub(crate) state: Mutex<State>,
    /// Where requests go: to the engine, or to whoever took the receiver.
    requests: Box<dyn Fn(Request) + Send + Sync>,
    /// Where owner requests go: to the replica's owner, or to whoever took
    /// the receiver.
    owner: Box<dyn Fn(OwnerRequest) + Send + Sync>,
    /// A detached core's receiver, for [`Seam::take_requests`].
    #[cfg(any(test, feature = "fakes"))]
    pub(crate) request_rx: Mutex<Option<Receiver<Request>>>,
    /// A detached core's receiver, for [`Seam::take_owner_requests`].
    #[cfg(any(test, feature = "fakes"))]
    pub(crate) owner_rx: Mutex<Option<Receiver<OwnerRequest>>>,
    /// Last, so it is released only once the store above has closed.
    _lock: DataDirLock,
}

pub(crate) struct State {
    pub(crate) store: Store,
    pub(crate) model: Model,
    /// The device's pairing as stored; the model holds what it shows of it
    /// ([`Paired::of`]).
    pub(crate) pairing: Option<Arc<Pairing>>,
    /// Bumped whenever pairing with another server resets the replica; a
    /// [`Seam`] bound to an older one may no longer write.
    pub(crate) server_epoch: u64,
    /// The lease handed out for each blob's current registration
    /// ([`State::blob_lease`]), from `last_lease`. A download holds the
    /// one it read ([`BlobLease`]); purging the blob drops its entry
    /// ([`State::blobs_purged`]), so the download's reports fail from then
    /// on, even if a workdir answer registers the same id again meanwhile:
    /// a later lease on it is a fresh number. Only blobs in the replica
    /// that a download read have an entry, however often workdir
    /// refreshes purge and register ids.
    leases: HashMap<BlobId, u64>,
    /// The last lease handed out; never reused in this process.
    last_lease: u64,
    /// Whether a purge step is asked for and not taken yet: there is one at a
    /// time, however many sessions are deleted meanwhile, so the owner gets to
    /// the rest of its queue between two steps.
    purging: bool,
    /// Every change counted, and whose views each moved:
    /// [`Core::change_count`], [`Core::session_touched_since`].
    pub(crate) changes: Changes,
}

impl Core {
    /// Opens the core over `data_dir`: the replica and, if the device is
    /// paired, its identity. The first snapshot renders from local data
    /// alone. The core reaches no network; the returned [`EngineStart`] is
    /// what an engine starts from (`SyncEngine::start`).
    ///
    /// Every later [`Request`] goes to `requests`, in the order the changes
    /// were made, and every [`OwnerRequest`] to `owner`, which queues it for
    /// the replica's owner. Both are called while the state is locked, so
    /// they must only hand the request on: never block, nor call the core.
    ///
    pub fn open(
        data_dir: &Path,
        requests: impl Fn(Request) + Send + Sync + 'static,
        owner: impl Fn(OwnerRequest) + Send + Sync + 'static,
    ) -> Result<(Core, EngineStart), CoreError> {
        let sinks = Sinks {
            requests: Box::new(requests),
            owner: Box::new(owner),
            #[cfg(any(test, feature = "fakes"))]
            request_rx: None,
            #[cfg(any(test, feature = "fakes"))]
            owner_rx: None,
        };
        let shared = Shared::open(data_dir, sinks)?;
        let core = Core { shared };
        let start = core.seam().engine_start();
        // For a purge the last run left unfinished. Whether there is one is the
        // first step's to find: looking here would hold the start up.
        core.shared
            .update_touching::<(), Infallible>(|state, asks| {
                state.ask_purge(asks);
                Ok(((), Touched::Nothing))
            })
            .unwrap_or_else(|never| match never {});
        Ok((core, start))
    }

    /// Opens the core without a sync engine or an owner: requests wait in
    /// [`Seam::take_requests`] for whoever plays the engine, and owner
    /// requests in [`Seam::take_owner_requests`] for whoever plays the owner
    /// (tests).
    #[cfg(any(test, feature = "fakes"))]
    pub fn open_detached(data_dir: &Path) -> Result<Core, CoreError> {
        let (requests, request_rx) = mpsc::channel();
        let (owner, owner_rx) = mpsc::channel();
        // No receiver means nobody plays the engine or the owner; the outbox
        // keeps the work for when one starts.
        let sinks = Sinks {
            requests: Box::new(move |request| drop(requests.send(request))),
            owner: Box::new(move |request| {
                let _ = owner.send(request);
            }),
            request_rx: Some(request_rx),
            owner_rx: Some(owner_rx),
        };
        let shared = Shared::open(data_dir, sinks)?;
        Ok(Core { shared })
    }

    /// Starts the replica in `data_dir` again for the same server, after
    /// [`open`](Core::open) failed with [`CoreError::ReplicaUnreadable`]:
    /// the replicated log, cursor, sessions, outbox and blobs (rows and
    /// files) go, while the device identity, settings, drafts and snippets
    /// stay ([`Store::reset_replica`]). The next open syncs from seq 0.
    ///
    /// Needs no open core, but takes the data dir's lock, so it fails with
    /// [`LockError::InUse`] while a core has the dir open. Works on a
    /// readable replica too.
    pub fn reset_replica(data_dir: &Path) -> Result<(), CoreError> {
        let _lock = DataDirLock::take(data_dir)?;
        Store::reset_replica(data_dir)?;
        // Once the rows are gone, as when pairing with another server.
        remove_all_blob_files(data_dir);
        tracing::info!(dir = %data_dir.display(), "replica reset");
        Ok(())
    }

    /// Applies a user action. Everything the action changes is written to
    /// the local store before any request reaches the network side; when
    /// this returns `Ok`, the action survives a crash.
    pub fn dispatch(&mut self, action: Action) -> Result<(), CoreError> {
        let data_dir = &self.shared.data_dir;
        self.shared.update(|state, requests| {
            if let Action::DownloadBlob(id) | Action::OpenCrop { blob: id, .. } = &action {
                state.load_blob(*id)?;
            }
            let effects = state.model.dispatch(action);
            state.run_effects(effects, data_dir, requests)
        })
    }

    /// The core's one database connection, for the modules that keep their
    /// own tables in it. [`close`](Core::close) can't see who holds a
    /// clone: whoever took one drops every clone first, or the database
    /// stays open after the data dir's lock is released.
    pub fn db(&self) -> Db {
        lock(&self.shared.state).store.db()
    }

    /// Whether the device is paired and the server may answer a request now:
    /// the link neither waits to reconnect nor was refused.
    pub fn online(&self) -> bool {
        lock(&self.shared.state).model.reachable()
    }

    /// Every session in the replica's order, most recently active first, with
    /// what this device's own commands on their way change of it.
    pub fn worktree_sessions(&self) -> Vec<WorktreeSession> {
        lock(&self.shared.state).model.worktree_sessions()
    }

    /// The `kind` list as of now, with no completion and no conversations:
    /// those are the shown list's.
    pub fn sessions(&self, kind: ListKind) -> SessionListView {
        lock(&self.shared.state).model.sessions_of(kind)
    }

    /// What `completer` offers as of now, the replica's workdirs as the recent
    /// ones; `None` while it completes nothing.
    pub fn completion(&self, completer: &Completer) -> Option<Completion> {
        lock(&self.shared.state).model.completion(completer)
    }

    /// What `conversations` lists as of now, with the replica's sessions that
    /// have each; `None` while it is closed.
    pub fn conversation_picker(&self, conversations: &Conversations) -> Option<ConversationPicker> {
        lock(&self.shared.state)
            .model
            .conversation_picker(conversations)
    }

    /// The link and what else is said on every page, as of now.
    pub fn link_facts(&self) -> LinkFacts {
        lock(&self.shared.state).model.link_facts()
    }

    /// What Settings shows of the replica, as of now.
    pub fn settings(&self) -> SettingsView {
        lock(&self.shared.state).model.settings_view()
    }

    /// Every turn that reported usage and the sessions they ran in, as of now.
    pub fn usage(&self) -> UsageView {
        lock(&self.shared.state).model.usage_view()
    }

    /// What `storage` was answered, with what the replica knows of the sessions
    /// and blobs it names, as of now.
    pub fn storage_view(&self, storage: &Storage) -> StorageView {
        lock(&self.shared.state).model.storage_view(storage)
    }

    /// Session `id`'s particulars as of now; `None` for one the replica does
    /// not hold. For a head with a page of its own: unlike
    /// [`Action::OpenSessionInfo`], it moves no screen. It reads the session's
    /// events from the store unless the core's screen shows that session.
    pub fn session_info(&self, id: SessionId) -> Result<Option<SessionInfoView>, CoreError> {
        let state = lock(&self.shared.state);
        let stored = || state.store.session_events(id);
        Ok(state.model.session_info(id, stored)?)
    }

    /// How session `id`'s agent is set, with this device's switches on their way,
    /// as of now; `None` for one the replica does not hold. It moves no screen
    /// and reads no events.
    pub fn session_settings(&self, id: SessionId) -> Option<SessionSettingsView> {
        lock(&self.shared.state).model.session_settings(id)
    }

    /// Session `id`'s name, place, usage and background work, with this device's
    /// changes on their way, as of now; `None` for one the replica does not
    /// hold. It moves no screen and reads no events from the store: the granted
    /// rules, and a refused stop of a task, come from those the core's screen
    /// has loaded.
    pub fn session_frame(&self, id: SessionId) -> Option<SessionFrameView> {
        lock(&self.shared.state).model.session_frame(id)
    }

    /// Session `id`'s contexts, with this device's changes of them on their way,
    /// as of now; `None` for one the replica does not hold. It moves no screen
    /// and reads no events from the store: the contexts come from those the
    /// core's screen has loaded.
    pub fn session_contexts(&self, id: SessionId) -> Option<SessionContextsView> {
        lock(&self.shared.state).model.session_contexts(id)
    }

    /// Which view of session `id` the core's screen shows, and what others the
    /// server offers; `None` for one the replica does not hold. It moves no
    /// screen and reads no events from the store: the subagent shown comes from
    /// those the core's screen has loaded.
    pub fn session_scope(&self, id: SessionId) -> Option<SessionScopeView> {
        lock(&self.shared.state).model.session_scope(id)
    }

    /// What session `id`'s composer starts from and offers on this device, as of
    /// now; `None` for one the replica does not hold. It moves no screen and
    /// reads no events from the store: the shell's cwd comes from those the
    /// core's screen has loaded.
    pub fn session_composer(&self, id: SessionId) -> Option<SessionComposerView> {
        lock(&self.shared.state).model.session_composer(id)
    }

    /// What session `id`'s composer recalls in `mode`, newest first: its
    /// messages as the core's screen shows them, or its shell commands. It
    /// moves no screen and reads no events from the store; it folds the
    /// timeline, so ask once per browse, not per screen.
    pub fn session_recalls(&self, id: SessionId, mode: ComposerMode) -> Vec<String> {
        lock(&self.shared.state).model.session_recalls(id, mode)
    }

    /// What session `id`'s next message carries on this device besides its text,
    /// as of now; `None` for one the replica does not hold.
    pub fn draft_attachments(&self, id: SessionId) -> Option<DraftAttachments> {
        let (images, files) = lock(&self.shared.state).model.draft_attachments(id)?;
        let path = |sha256| attachment_path(&self.shared.data_dir, sha256);
        Some(DraftAttachments {
            images: images
                .into_iter()
                .map(|image| (image.clone(), path(image.sha256)))
                .collect(),
            files,
        })
    }

    /// Session `id`'s app screen, from the events the core's screen has loaded:
    /// empty until it has. It moves no screen.
    pub fn session_app_screen(&self, id: SessionId) -> AppScreenView {
        lock(&self.shared.state).model.session_app_screen(id)
    }

    /// Session `id`'s shell runs: every device's logged runs, from the events
    /// the core's screen has loaded (none before), then this device's not in
    /// the log yet. It moves no screen.
    pub fn session_shell(&self, id: SessionId) -> ShellView {
        lock(&self.shared.state).model.session_shell(id)
    }

    /// What session `id`'s agent does now, or the subagent's that the core's
    /// screen shows; `None` for one the replica does not hold. It moves no
    /// screen and reads no events from the store: the step, and which messages
    /// the log already has, come from those the core's screen has loaded.
    pub fn session_now(&self, id: SessionId) -> Option<SessionNowView> {
        lock(&self.shared.state).model.session_now(id)
    }

    /// Session `id`'s timeline as the core's screen shows it, with this device's
    /// messages and switches on their way; `None` for one the replica does not
    /// hold. It moves no screen and reads no events from the store: the items
    /// come from those the core's screen has loaded, none before. It folds the
    /// timeline whole.
    pub fn session_timeline(&self, id: SessionId) -> Option<SessionTimelineView> {
        lock(&self.shared.state).model.session_timeline(id)
    }

    /// Where the core keeps its data: under it, the images and files attached
    /// to this device's drafts and messages on their way
    /// ([`attachment_path`](crate::attachment::attachment_path)).
    pub fn data_dir(&self) -> &Path {
        &self.shared.data_dir
    }

    /// What session `id`'s agent waits on the user for, with this device's
    /// answer on its way; `None` while it waits for nothing. It moves no screen
    /// and reads no events from the store: `None` too until the core's screen
    /// has loaded the session's.
    pub fn session_ask(&self, id: SessionId) -> Option<SessionAskView> {
        lock(&self.shared.state).model.session_ask(id)
    }

    /// What session `id` is called now; `None` for one the replica does not
    /// hold.
    pub fn session_title(&self, id: SessionId) -> Option<String> {
        lock(&self.shared.state).model.session_title(id)
    }

    /// Seq of session `id`'s newest event: what
    /// [`Action::MarkRead`](crate::Action::MarkRead) marks through once the
    /// newest row is on screen. `None` for one the replica does not hold, or
    /// holds only as this device's create on its way. Reads no events.
    pub fn session_last_seq(&self, id: SessionId) -> Option<Seq> {
        lock(&self.shared.state).model.session_last_seq(id)
    }

    /// Every approval this device can answer, from every session, oldest
    /// first. For a head with a page of its own: unlike
    /// [`Route::Approvals`](crate::Route::Approvals), it moves no screen. It
    /// reads the events of a session with an approval not seen before; one
    /// whose events can't be read asks [`Asks::Unknown`](crate::Asks::Unknown)
    /// and is read again next time.
    pub fn approvals(&self) -> ApprovalsView {
        let mut state = lock(&self.shared.state);
        let State { store, model, .. } = &mut *state;
        for id in model.approvals_unread() {
            match store.session_events(id) {
                Ok(events) => model.approvals_loaded(id, events),
                Err(error) => {
                    tracing::warn!(session = %id.0, %error, "a session's approvals not read");
                }
            }
        }
        model.approvals_view()
    }

    /// The approvals waiting on the user, and the alerts the replica counted,
    /// as of now.
    pub fn attention(&self) -> Attention {
        lock(&self.shared.state).model.attention()
    }

    /// The agent account's usage limits as last read, and where a read of them
    /// stands.
    pub fn usage_limits(&self) -> UsageLimitsView {
        lock(&self.shared.state).model.usage_limits_view()
    }

    /// Asks for the usage limits if none are stored and no read is on its way.
    /// Offline nothing is asked, and [`usage_limits`](Core::usage_limits) says
    /// so.
    pub fn open_usage_limits(&mut self) {
        self.ask(Model::open_usage_limits);
    }

    /// Asks for the usage limits again, keeping the stored ones until the
    /// answer. An answer to an earlier ask is then dropped. Offline nothing is
    /// asked, and [`usage_limits`](Core::usage_limits) says so. For a head
    /// with a page of its own: unlike
    /// [`Action::RefreshUsageLimits`], it asks from any screen.
    pub fn refresh_usage_limits(&mut self) {
        self.ask(Model::refresh_usage_limits);
    }

    /// Session `id`'s workdir at `pane`, as last read, with its downloads and
    /// pushes; `None` for a session the replica does not hold. `last_dir` is
    /// the view's own. For a head with a page of its own: unlike
    /// [`Action::OpenWorkdir`] and [`Action::ShowWorkdir`], this and the three
    /// below move no screen.
    pub fn workdir(
        &self,
        id: SessionId,
        pane: &WorkdirPane,
        last_dir: &str,
    ) -> Option<WorkdirView> {
        lock(&self.shared.state)
            .model
            .workdir_view(id, pane, last_dir)
    }

    /// Asks for what `pane` shows, as [`Action::ShowWorkdir`] does: its read if
    /// it has no stored answer and none on its way (offline that fails at
    /// once), and its content if that is a blob not downloaded.
    pub fn read_workdir(&mut self, id: SessionId, pane: &WorkdirPane) {
        self.ask(|model| model.read_workdir(id, pane));
    }

    /// Reads again what `pane` shows, as [`Action::RefreshWorkdir`] does.
    pub fn reread_workdir(&mut self, id: SessionId, pane: &WorkdirPane) {
        self.ask(|model| model.reread_workdir(id, pane));
    }

    /// Asks for the content of `pane` once its read is answered, unless that
    /// is here, asked for, failed or stopped by the user.
    pub fn want_workdir_content(&mut self, id: SessionId, pane: &WorkdirPane) {
        self.ask(|model| model.want_workdir_content(id, pane));
    }

    /// Where the content of blob `id` stands on this device; `None` once it was
    /// deleted or cropped, by any device, or left the replica.
    pub fn blob_state(&self, id: BlobId) -> Option<BlobState> {
        let mut state = lock(&self.shared.state);
        if let Err(error) = state.load_blob(id) {
            tracing::warn!(blob = %id.0, %error, "a blob's record not read");
        }
        state.model.blob_state(id)
    }

    /// This device's own delete or crop of blob `id` on its way, or refused, as
    /// [`BlobView::pending`](crate::BlobView::pending) shows it.
    pub fn blob_pending(&self, id: BlobId) -> Option<BlobPending> {
        lock(&self.shared.state).model.blob_pending(id)
    }

    /// The device's pairing, and how the last attempt to pair went.
    pub fn pairing(&self) -> PairingView {
        lock(&self.shared.state).model.pairing_view()
    }

    /// Starts an attempt to pair with `to`, unless one is under way. What it
    /// comes to is in [`pairing`](Core::pairing) once the engine's
    /// [`SyncReport::Pairing`](crate::SyncReport::Pairing) is taken. For a
    /// head with a pairing page of its own: unlike [`Action::Pair`], it moves
    /// no screen.
    pub fn pair(&mut self, to: PairUri) {
        self.ask(|model| model.begin_pairing(to));
    }

    /// Changes the model alone, and asks the engine for what that returns.
    fn ask<R: IntoIterator<Item = Request>>(&mut self, change: impl FnOnce(&mut Model) -> R) {
        self.shared
            .update::<(), Infallible>(|state, requests| {
                requests.extend(change(&mut state.model));
                Ok(())
            })
            .unwrap_or_else(|never| match never {});
    }

    /// Asks the engine, or the replica's owner, for `ask`, behind what
    /// earlier changes asked. For a page's own reads; what must survive a
    /// crash goes through [`dispatch`](Core::dispatch).
    pub fn request(&self, ask: impl Into<Ask>) {
        self.shared.ask(ask.into());
    }

    /// How many changes the core has made since it opened, by whatever
    /// handle: the replica, the outbox, what the model shows or asked for.
    /// Two equal counts mean nothing changed between the reads, so a head
    /// that reads the core as it needs can tell when to look again without
    /// subscribing.
    pub fn changes(&self) -> u64 {
        lock(&self.shared.state).changes.read().all()
    }

    /// [`changes`](Core::changes), with how many of them only moved a
    /// running download's count of bytes, read at once. A head that redraws
    /// as the replica changes can show a download's progress less often
    /// than anything else ([`ChangeCount::since`]).
    pub fn change_count(&self) -> ChangeCount {
        lock(&self.shared.state).changes.read()
    }

    /// Whether what the views of session `id` show may have changed since
    /// `before`, an earlier [`change_count`](Core::change_count) of this core:
    /// false only when every change since was of other sessions alone (D73).
    /// It speaks of the views of that one session, not of lists it is in.
    pub fn session_touched_since(&self, id: SessionId, before: ChangeCount) -> bool {
        lock(&self.shared.state).changes.touched_since(id, before)
    }

    /// The screen the replica's own navigation shows (`Route`, `Action::Back`),
    /// as of now. For a head that navigates with [`Action`]s and reads it
    /// again when [`changes`](Core::changes) moved.
    pub fn screen(&self) -> Screen {
        lock(&self.shared.state).model.screen()
    }

    /// Whether [`Action::Back`] goes somewhere from [`screen`](Core::screen).
    /// When false, back leaves the app (or does whatever a head does at its
    /// root).
    pub fn can_go_back(&self) -> bool {
        lock(&self.shared.state).model.can_go_back()
    }

    /// A search for `query` through every session, or only `scope`'s, to
    /// take a step at a time with [`Core::search_step`]. An empty query
    /// searches nothing.
    pub fn search(&self, query: Query, scope: Option<SessionId>) -> SessionSearch {
        let targets = lock(&self.shared.state).model.search_targets(scope);
        SessionSearch::new(query, targets)
    }

    /// Takes the next step of `search`: the next session, or more of the
    /// session the last step left, up to a few MiB of downloaded outputs
    /// ([`SessionSearch`]). It holds the state only while a session's
    /// timeline is built: matching and reading its downloaded outputs happen
    /// outside the lock. A session that can't be read is
    /// skipped with a warning, so a search can't fail. A session deleted from
    /// this device since the search began is not in what it found.
    pub fn search_step(&self, search: &mut SessionSearch) -> SearchStep {
        let step = search.step(|session| {
            let state = lock(&self.shared.state);
            let events = state.store.session_events(session)?;
            Ok(state.model.search_timeline(session, &events))
        });
        match step {
            SearchStep::More => SearchStep::More,
            SearchStep::Done(mut found) => {
                let state = lock(&self.shared.state);
                found.hits.retain(|hit| !state.model.deleted(hit.session));
                SearchStep::Done(found)
            }
        }
    }

    /// Takes one step of `scan`, this device's storage report
    /// ([`Store::device_scan_step`]), for a holder of [`Storage`] that keeps
    /// it.
    pub fn device_scan_step(&self, scan: &mut DeviceScan) -> Result<DeviceScanStep, StoreError> {
        lock(&self.shared.state)
            .store
            .device_scan_step(&self.shared.data_dir, scan)
    }

    /// Gives a few of this device's database's free pages back to the disk for
    /// the reclaim `req`, then asks the owner for the next step, or after the
    /// last one for the report `req` waits on. The next step is queued on the
    /// owner, so what else it has to do goes in between.
    pub fn reclaim_step(&self, req: u64) -> Result<(), StoreError> {
        let next = match lock(&self.shared.state).store.reclaim_step()? {
            Reclaim::More => OwnerRequest::ReclaimDeviceStorage { req },
            Reclaim::Done => OwnerRequest::DeviceStorage { req },
        };
        self.shared.ask(next.into());
        Ok(())
    }

    /// Deletes a few of the events that sessions deleted from this device left,
    /// with their blobs, rows and files ([`Store::purge_step`]), then asks the
    /// owner for the next step until none is left. The next step is queued on
    /// the owner, so what else it has to do goes in between. No view shows a
    /// deleted session, so only the last step counts as a change; it also has
    /// the open storage screen read this device again. A step that fails ends
    /// the purge until the next delete or start.
    pub fn purge_step(&self) -> Result<Purge, StoreError> {
        self.shared.update_touching(|state, asks| {
            state.purging = false;
            let purged = state.store.purge_step()?;
            state.model.fates_purged(&purged.blobs);
            state.blobs_left(&purged.blobs, &self.shared.data_dir, asks);
            let touched = match purged.left {
                Purge::More => {
                    state.ask_purge(asks);
                    Touched::Nothing
                }
                Purge::Done => {
                    asks.extend(state.model.purge_ended());
                    Touched::Everything
                }
            };
            Ok((purged.left, touched))
        })
    }

    /// Closes the store, so the same data dir can be opened again at once,
    /// unless another handle still holds it. The caller stops what it runs
    /// beside the core first: the engine and the
    /// [`SyncInbox`](crate::SyncInbox).
    pub fn close(self) -> Result<(), StillInUse> {
        // The last handle closes the store (and its SQLite connection) here.
        Arc::try_unwrap(self.shared)
            .map(drop)
            .map_err(|_| StillInUse)
    }

    /// The replica's side of the engine and the owner, which [`SyncInbox`]
    /// writes through. Heads never use it; the tests above play the engine
    /// and the owner through it (`fakes`).
    #[cfg(any(test, feature = "fakes"))]
    pub fn seam(&self) -> Seam {
        Seam::new(self.clone())
    }

    /// See the `fakes` build of this method.
    #[cfg(not(any(test, feature = "fakes")))]
    pub(crate) fn seam(&self) -> Seam {
        Seam::new(self.clone())
    }
}

/// Where a core's requests and owner requests go, and, detached, the
/// receivers they wait in.
struct Sinks {
    requests: Box<dyn Fn(Request) + Send + Sync>,
    owner: Box<dyn Fn(OwnerRequest) + Send + Sync>,
    #[cfg(any(test, feature = "fakes"))]
    request_rx: Option<Receiver<Request>>,
    #[cfg(any(test, feature = "fakes"))]
    owner_rx: Option<Receiver<OwnerRequest>>,
}

/// What one change asks for, sent once it is made ([`Shared::update`]).
#[derive(Debug, Default)]
pub(crate) struct Asks(Vec<Ask>);

impl Asks {
    pub(crate) fn push(&mut self, ask: impl Into<Ask>) {
        self.0.push(ask.into());
    }
}

impl<A: Into<Ask>> Extend<A> for Asks {
    fn extend<I: IntoIterator<Item = A>>(&mut self, asks: I) {
        self.0.extend(asks.into_iter().map(Into::into));
    }
}

impl Shared {
    fn open(data_dir: &Path, sinks: Sinks) -> Result<Arc<Shared>, CoreError> {
        let lock = DataDirLock::take(data_dir)?;
        let store = Store::open(data_dir).map_err(CoreError::opening)?;
        let pairing = Pairing::open(data_dir, &store)?.map(Arc::new);
        let snapshot = store.load().map_err(CoreError::opening)?;
        let model = Model::new(snapshot, pairing.as_deref().map(Paired::of));
        Ok(Arc::new(Shared {
            data_dir: data_dir.to_path_buf(),
            state: Mutex::new(State {
                store,
                model,
                pairing,
                server_epoch: 0,
                leases: HashMap::new(),
                last_lease: 0,
                purging: false,
                changes: Changes::default(),
            }),
            requests: sinks.requests,
            owner: sinks.owner,
            #[cfg(any(test, feature = "fakes"))]
            request_rx: Mutex::new(sinks.request_rx),
            #[cfg(any(test, feature = "fakes"))]
            owner_rx: Mutex::new(sinks.owner_rx),
            _lock: lock,
        }))
    }

    /// [`Shared::update_touching`] with a change that may move any view,
    /// which every change counts as unless its path says otherwise (D73).
    pub(crate) fn update<R, E>(
        &self,
        change: impl FnOnce(&mut State, &mut Asks) -> Result<R, E>,
    ) -> Result<R, E> {
        self.update_touching(|state, asks| Ok((change(state, asks)?, Touched::Everything)))
    }

    /// Runs `change` under the state lock, hands the requests it pushed to
    /// the engine and counts the change as touching what it returns. After
    /// an error it counts as touching everything, since the model may have
    /// been resynced.
    ///
    /// Every request `change` pushed is sent, whether it then returns `Ok`
    /// or `Err`: a step that committed before a later one failed must
    /// still be heard of (a purge's `BlobsPurged`, for one). So a change
    /// pushes a request only once what it reports is committed, or kept
    /// in memory, never ahead of the write it depends on.
    ///
    /// The requests are sent before the lock is released (sending never
    /// blocks), so the engine receives them in the order the changes were
    /// made. The blob queue relies on it: a `BlobsPurged` for a blob always
    /// reaches it before the `DownloadBlob` of a later change that
    /// registered the same id again, never after.
    pub(crate) fn update_touching<R, E>(
        &self,
        change: impl FnOnce(&mut State, &mut Asks) -> Result<(R, Touched), E>,
    ) -> Result<R, E> {
        let mut state = lock(&self.state);
        let mut asks = Asks::default();
        let (result, touched) = match change(&mut state, &mut asks) {
            Ok((result, touched)) => (Ok(result), touched),
            Err(error) => (Err(error), Touched::Everything),
        };
        let asked = asks.0.len();
        // Whatever made the crop page's blob available (a download, a
        // local crop, opening the page), its count is asked here, once.
        asks.extend(state.model.count_wanted());
        asks.extend(state.model.want_captures());
        // What is asked for shows as asked, in whatever view wanted it.
        let wanted = asks.0.len() > asked;
        state
            .changes
            .count(if wanted { Touched::Everything } else { touched });
        for ask in asks.0 {
            self.ask(ask);
        }
        result
    }

    /// Asks the engine for `request`, behind what earlier changes asked.
    pub(crate) fn request(&self, request: Request) {
        (self.requests)(request);
    }

    /// Asks the engine or the replica's owner for `ask`, behind what earlier
    /// changes asked of it.
    pub(crate) fn ask(&self, ask: Ask) {
        match ask {
            Ask::Engine(request) => (self.requests)(request),
            Ask::Owner(request) => (self.owner)(request),
        }
    }
}

impl State {
    /// These blobs left the replica: a download that read one before now
    /// writes for a registration that is gone ([`BlobLease`]). Their
    /// leases go with them; nothing can be current for a purged blob.
    pub(crate) fn blobs_purged(&mut self, ids: &[BlobId]) {
        for id in ids {
            self.leases.remove(id);
        }
    }

    /// The store hid `ids` ([`Store::hide_sessions`]), and `blobs` went with
    /// them: the model lets the sessions go, and the purge of what they left
    /// is asked for.
    pub(crate) fn sessions_hidden(
        &mut self,
        ids: &[SessionId],
        blobs: &[BlobId],
        data_dir: &Path,
        asks: &mut Asks,
    ) {
        self.model.sessions_deleted(ids);
        // The model doesn't know which session ran a command. The sessions are
        // gone either way; a failed read leaves the old list until a restart.
        match self.store.shell_history(SHELL_HISTORY_MAX) {
            Ok(commands) => self.model.shell_history_read(commands),
            Err(error) => {
                tracing::warn!(%error, "cannot read the shell history after a delete");
            }
        }
        self.blobs_left(blobs, data_dir, asks);
        self.ask_purge(asks);
    }

    /// These blobs' rows went: their leases and records go, and their files,
    /// and the engine is told. A download still writing one finds its blob
    /// unknown and removes it too.
    pub(crate) fn blobs_left(&mut self, blobs: &[BlobId], data_dir: &Path, asks: &mut Asks) {
        if blobs.is_empty() {
            return;
        }
        self.blobs_purged(blobs);
        self.model.blobs_purged(blobs);
        for blob in blobs {
            remove_blob_files(data_dir, *blob);
        }
        asks.push(Request::BlobsPurged(blobs.to_vec()));
    }

    /// Asks the owner for a purge step ([`Core::purge_step`]) unless one is
    /// asked for already.
    pub(crate) fn ask_purge(&mut self, asks: &mut Asks) {
        if !std::mem::replace(&mut self.purging, true) {
            asks.push(OwnerRequest::PurgeDeleted);
        }
    }

    /// Gives the model the record of blob `id`, if it has none and the
    /// replica knows the blob ([`Model::blob_loaded`]). For an id that comes
    /// without the event or answer naming it.
    pub(crate) fn load_blob(&mut self, id: BlobId) -> Result<(), StoreError> {
        if !self.model.has_blob(id)
            && let Some(record) = self.store.blob(id)?
        {
            self.model.blob_loaded(record.into());
        }
        Ok(())
    }

    /// The lease a download of `id` reading its record now holds: the
    /// one this registration of `id` has, or a fresh one. Call it only
    /// for a blob in the replica, so every entry goes with a purge.
    pub(crate) fn blob_lease(&mut self, id: BlobId) -> BlobLease {
        let next = self.last_lease + 1;
        let lease = *self.leases.entry(id).or_insert(next);
        if lease == next {
            self.last_lease = next;
        }
        BlobLease(lease)
    }

    /// Whether `lease` is for the registration of `id` in the replica now.
    pub(crate) fn lease_current(&self, id: BlobId, lease: BlobLease) -> bool {
        self.leases.get(&id) == Some(&lease.0)
    }

    /// How many blobs have a lease: the bound that purging keeps.
    #[cfg(test)]
    pub(crate) fn leases_held(&self) -> usize {
        self.leases.len()
    }

    /// The server a link would connect to now; `None` before pairing.
    pub(crate) fn link_server(&self) -> Option<LinkServer> {
        Some(LinkServer {
            replica: self.server_epoch,
            pairing: self.pairing.clone()?,
        })
    }

    /// Stores `pairing` as the device's, replacing the record whole, and
    /// only then shows it: the model switches to it.
    pub(crate) fn save_pairing(
        &mut self,
        data_dir: &Path,
        pairing: Pairing,
    ) -> Result<(), IdentityError> {
        pairing.save(data_dir)?;
        self.model.paired(Paired::of(&pairing));
        self.pairing = Some(Arc::new(pairing));
        Ok(())
    }

    /// Stores `addresses`, which the model switched to, as the pairing's.
    /// The model asks only while paired; unpaired, there is no record to
    /// hold them.
    fn save_addresses(
        &mut self,
        data_dir: &Path,
        addresses: ServerAddresses,
    ) -> Result<(), IdentityError> {
        let Some(old) = &self.pairing else {
            return Ok(());
        };
        let pairing = Pairing {
            credentials: old.credentials.clone(),
            addresses,
        };
        pairing.save(data_dir)?;
        self.pairing = Some(Arc::new(pairing));
        Ok(())
    }

    /// Runs a dispatched action's effects in order, pushing their requests
    /// as each commits. The first that fails resyncs the model and ends
    /// the run; the requests of those before it still go
    /// ([`Shared::update`]), as what they report is stored, or is the
    /// model's in-memory state (an ask waited on, the link), which a
    /// resync keeps.
    fn run_effects(
        &mut self,
        effects: Vec<Effect>,
        data_dir: &Path,
        requests: &mut Asks,
    ) -> Result<(), CoreError> {
        for effect in effects {
            let done = match effect {
                Effect::Enqueue(command, files) => self.store.enqueue(&command, &files),
                Effect::EnqueueAll(commands) => self.store.enqueue_all(&commands),
                Effect::SaveBlobPolicy(policy) => self.store.set_blob_policy(policy),
                Effect::SaveDefaultMode(mode) => self.store.set_default_mode(mode),
                Effect::SaveDefaultSafetyCheck(on) => self.store.set_default_safety_check(on),
                Effect::SaveServerAddresses(addresses) => {
                    // The pairing record, not the store.
                    if let Err(err) = self.save_addresses(data_dir, addresses) {
                        self.resync();
                        return Err(err.into());
                    }
                    Ok(())
                }
                Effect::SaveDraft((id, mode), draft) => {
                    self.store.set_draft(id, mode, draft.as_ref())
                }
                Effect::AttachToDraft(id, image) => {
                    self.store.attach_to_draft(id, &image, Utc::now())
                }
                Effect::DetachFromDraft(id, sha256) => self.store.detach_from_draft(id, sha256),
                Effect::AttachFileToDraft(id, file) => self.store.attach_file_to_draft(id, &file),
                Effect::DetachFileFromDraft(id, name) => {
                    self.store.detach_file_from_draft(id, &name)
                }
                Effect::SaveComposerMode(id, mode) => self.store.set_composer_mode(id, mode),
                Effect::SaveReadMark(id, mark) => self.store.set_read_mark(id, mark),
                Effect::SaveSnippet(snippet) => self.store.set_snippet(&snippet),
                Effect::DeleteSnippet(id) => self.store.delete_snippet(id),
                // Refused when the store disagrees with the model; the
                // resync below then shows what the store holds.
                Effect::Withdraw {
                    id,
                    draft,
                    images,
                    files,
                } => self.store.withdraw(
                    id,
                    draft.as_ref().map(|(key, d)| (*key, d)),
                    images
                        .as_ref()
                        .map(|(session, hashes)| (*session, hashes.as_slice())),
                    files
                        .as_ref()
                        .map(|(session, files)| (*session, files.as_slice())),
                ),
                // Refused, writing nothing, when the store disagrees with the
                // model; the resync below then shows what the store holds.
                Effect::WithdrawAll(ids) => self.store.withdraw_all(&ids),
                // Refused when the store disagrees with the model; the
                // resync below then shows what the store holds.
                Effect::Requeue { id, replaces } => {
                    match self.store.requeue_replacing(id, &replaces) {
                        Ok(true) => Ok(()),
                        Ok(false) => Err(StoreError::NotResendable(id)),
                        Err(err) => Err(err),
                    }
                }
                Effect::LoadSession(id) => self
                    .store
                    .session_events(id)
                    .map(|events| self.model.session_loaded(id, events)),
                Effect::LoadApprovals(id) => self
                    .store
                    .session_events(id)
                    .map(|events| self.model.approvals_loaded(id, events)),
                Effect::DeleteLocally(ids) => self
                    .store
                    .hide_sessions(&ids, Utc::now())
                    .map(|blobs| self.sessions_hidden(&ids, &blobs, data_dir, requests)),
                Effect::ResetReplica => self.store.reset_for_lost_history().and_then(|blobs| {
                    // The link is stopped, but a handle bound to the old
                    // replica must not write into the new. What the
                    // committed reset purged goes before the model reloads,
                    // which may fail.
                    self.server_epoch += 1;
                    self.blobs_purged(&blobs);
                    remove_all_blob_files(data_dir);
                    if !blobs.is_empty() {
                        requests.push(Request::BlobsPurged(blobs));
                    }
                    requests.extend(self.model.end_transcriptions());
                    self.model.history_reset(self.store.load()?);
                    Ok(())
                }),
                // Only `Eager` queues from the blobs. A failed read queues
                // none; the policy is stored and holds all the same.
                Effect::ApplyBlobPolicy(policy) => {
                    let blobs = match policy {
                        BlobPolicy::OnDemand => Vec::new(),
                        BlobPolicy::Eager => self.store.blobs().unwrap_or_else(|error| {
                            tracing::warn!(%error, "cannot read blobs; queueing none");
                            Vec::new()
                        }),
                    };
                    requests.push(Request::BlobPolicyChanged { policy, blobs });
                    Ok(())
                }
                Effect::Connect => {
                    requests.extend(self.link_server().map(Request::Connect));
                    Ok(())
                }
                Effect::Request(request) => {
                    requests.push(request);
                    Ok(())
                }
                Effect::Owner(request) => {
                    requests.push(request);
                    Ok(())
                }
            };
            if let Err(err) = done {
                self.resync();
                return Err(err.into());
            }
        }
        Ok(())
    }

    /// Rebuilds the model from the store and the pairing after a failed
    /// write, so it never shows what was not persisted. Best effort: if the
    /// store cannot be read either, the model keeps the rest of its state.
    pub(crate) fn resync(&mut self) {
        if let Some(pairing) = &self.pairing {
            self.model.addresses_stored(pairing.addresses.clone());
        }
        let Ok(snapshot) = self.store.load() else {
            return;
        };
        self.model.reload(snapshot);
        if let Some(Err(error)) = self.model.crop_blob().map(|id| self.load_blob(id)) {
            tracing::warn!(%error, "the crop page's blob not read");
        }
        let open = self.model.loaded_session();
        if let Some((id, Ok(events))) = open.map(|id| (id, self.store.session_events(id))) {
            self.model.session_loaded(id, events);
        }
        for id in self.model.approvals_to_load() {
            if let Ok(events) = self.store.session_events(id) {
                self.model.approvals_loaded(id, events);
            }
        }
    }
}

/// Locks a mutex, carrying on after a panic elsewhere: every critical
/// section leaves its data consistent.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use skywave_proto::{
        BlobRef, ContentHash, ContextId, Event, EventBatch, EventKind, Full, Seq, SessionId,
        ToolResult,
    };

    use super::*;
    use crate::action::Route;
    use crate::model::BlobStatus;
    use crate::store::DB_FILE;
    use crate::view::Screen;

    /// SQLite removes the write-ahead log when its last connection closes.
    fn wal_exists(dir: &Path) -> bool {
        dir.join(format!("{DB_FILE}-wal")).exists()
    }

    fn navigate(core: &mut Core) {
        core.dispatch(Action::Navigate(Route::Settings)).unwrap();
    }

    #[test]
    fn every_db_handed_out_is_the_cores_one_connection() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open_detached(dir.path()).unwrap();
        // A temporary table is seen only by the connection that made it.
        core.db()
            .lock()
            .execute_batch("CREATE TEMP TABLE mine (n INTEGER)")
            .unwrap();
        core.db()
            .lock()
            .execute_batch("INSERT INTO mine VALUES (1)")
            .unwrap();
        // Handed out, not held: the core still works through it.
        core.dispatch(Action::RetryNow).unwrap();
    }

    #[test]
    fn every_change_is_counted_and_no_read() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open_detached(dir.path()).unwrap();
        let opened = core.changes();
        let _ = (
            core.screen(),
            core.can_go_back(),
            core.attention(),
            core.link_facts(),
        );
        assert_eq!(core.changes(), opened, "a read changes nothing");
        navigate(&mut core);
        let navigated = core.changes();
        assert!(navigated > opened);
        // Through another handle, as sync's writes go.
        let mut other = core.clone();
        other
            .dispatch(Action::Navigate(Route::UsageLimits))
            .unwrap();
        assert!(core.changes() > navigated);
    }

    #[test]
    fn close_closes_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open_detached(dir.path()).unwrap();
        navigate(&mut core);
        let shared = Arc::downgrade(&core.shared);
        assert_eq!(core.close(), Ok(()));
        assert!(shared.upgrade().is_none());
        assert!(!wal_exists(dir.path()));
    }

    #[test]
    fn close_leaves_the_store_to_a_live_clone() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let mut clone = core.clone();
        let shared = Arc::downgrade(&core.shared);
        assert_eq!(core.close(), Err(StillInUse));
        // The clone still works on the local store; the last one closes it.
        navigate(&mut clone);
        assert!(matches!(clone.screen(), Screen::Pairing(_)));
        drop(clone);
        assert!(shared.upgrade().is_none());
        assert!(!wal_exists(dir.path()));
    }

    /// A detached core over `dir` that knows one session, whose one tool
    /// result is a blob of three bytes.
    fn with_a_blob(dir: &Path) -> (Core, SessionId, BlobId) {
        let core = Core::open_detached(dir).unwrap();
        let (id, blob) = (SessionId::new(), BlobId::new());
        let event = |kind: EventKind| Event {
            session_id: id,
            at: Utc::now(),
            command_id: None,
            context: ContextId::first_of(id),
            kind,
        };
        core.seam()
            .apply_events(&EventBatch {
                from: Seq(1),
                events: vec![
                    event(EventKind::SessionCreated {
                        workdir: "/srv/a".into(),
                        context_name: "start".into(),
                        from: None,
                        worktree: None,
                    }),
                    event(EventKind::ToolResult(ToolResult {
                        call: None,
                        is_error: false,
                        status: None,
                        preview: "log".into(),
                        lines: 1,
                        output: Some(Full::Blob(BlobRef {
                            id: blob,
                            size: 3,
                            sha256: ContentHash::of(b"abc"),
                        })),
                    })),
                ],
            })
            .unwrap();
        (core, id, blob)
    }

    /// A blob whose session was not opened since the core was has no record in
    /// the model: its download, its stop, what a download of it reports and
    /// the page that crops it find it in the store.
    #[test]
    fn a_blob_of_a_session_never_opened_is_found_by_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let (core, _, blob) = with_a_blob(dir.path());
        core.close().unwrap();
        let mut core = Core::open_detached(dir.path()).unwrap();
        let requests = core.seam().take_requests().unwrap();
        let has_blob = |core: &Core| lock(&core.shared.state).model.has_blob(blob);
        assert!(!has_blob(&core));

        let unknown = BlobId::new();
        core.dispatch(Action::DownloadBlob(unknown)).unwrap();
        assert_eq!(requests.try_iter().count(), 0);
        assert_eq!(core.blob_state(unknown), None);

        core.dispatch(Action::DownloadBlob(blob)).unwrap();
        assert_eq!(
            requests.try_iter().collect::<Vec<_>>(),
            [Request::DownloadBlob(blob)]
        );
        assert!(matches!(
            core.blob_state(blob),
            Some(BlobState::Requested { .. })
        ));
        core.dispatch(Action::StopBlobDownload(blob)).unwrap();
        assert_eq!(
            requests.try_iter().collect::<Vec<_>>(),
            [Request::StopBlob(blob)]
        );

        // Merely registered, a reload leaves it out again.
        lock(&core.shared.state).resync();
        assert!(!has_blob(&core));
        assert!(matches!(
            core.blob_state(blob),
            Some(BlobState::NotDownloaded { .. })
        ));

        lock(&core.shared.state).resync();
        let path = std::path::PathBuf::from("/b/x");
        let available = BlobStatus::Available { path: path.clone() };
        core.seam().blob_status(blob, available).unwrap();
        assert!(has_blob(&core));
        assert_eq!(core.blob_state(blob), Some(BlobState::Available { path }));
    }

    /// The engine reads no blobs itself: the policy brings them.
    #[test]
    fn a_policy_asks_with_the_stored_blobs_only_when_eager() {
        let dir = tempfile::tempdir().unwrap();
        let (mut core, _, blob) = with_a_blob(dir.path());
        let requests = core.seam().take_requests().unwrap();
        requests.try_iter().for_each(drop);

        let blobs = core.seam().blobs().unwrap();
        assert_eq!(blobs.iter().map(|b| b.id).collect::<Vec<_>>(), [blob]);
        for (policy, blobs) in [
            (BlobPolicy::Eager, blobs),
            (BlobPolicy::OnDemand, Vec::new()),
        ] {
            core.dispatch(Action::SetBlobPolicy(policy)).unwrap();
            assert_eq!(
                requests.try_iter().collect::<Vec<_>>(),
                [Request::BlobPolicyChanged { policy, blobs }]
            );
            assert_eq!(core.seam().settings().unwrap().blob_policy, policy);
        }
    }

    /// An action whose later effect fails still tells the engine what the
    /// effects before it committed: the blob queue hears of the blobs a
    /// local delete purged, in order, although the dispatch fails.
    #[test]
    fn a_failed_effect_keeps_the_requests_of_those_committed_before_it() {
        use skywave_proto::CommandId;

        let dir = tempfile::tempdir().unwrap();
        let (core, id, blob) = with_a_blob(dir.path());
        let seam = core.seam();
        let requests = seam.take_requests().unwrap();
        let owner = seam.take_owner_requests().unwrap();
        let file = crate::blob_dir(dir.path()).join(blob.0.to_string());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "abc").unwrap();
        requests.try_iter().for_each(drop);
        owner.try_iter().for_each(drop);

        // A withdrawal the store refuses: no such command.
        let effects = vec![
            Effect::DeleteLocally(vec![id]),
            Effect::Owner(OwnerRequest::OutboxChanged),
            Effect::Withdraw {
                id: CommandId::new(),
                draft: None,
                images: None,
                files: None,
            },
            Effect::Request(Request::RetryNow),
        ];
        let err = core
            .shared
            .update(|state, requests| state.run_effects(effects, dir.path(), requests))
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Store(StoreError::NotWithdrawable(_))),
            "{err}"
        );
        assert_eq!(requests.try_iter().collect::<Vec<_>>(), []);
        assert_eq!(
            owner.try_iter().collect::<Vec<_>>(),
            [OwnerRequest::PurgeDeleted, OwnerRequest::OutboxChanged]
        );
        // What the committed delete asked for finishes it.
        assert_eq!(core.purge_step().unwrap(), Purge::Done);
        assert_eq!(
            requests.try_iter().collect::<Vec<_>>(),
            [Request::BlobsPurged(vec![blob])]
        );
        assert!(!file.exists(), "its file is gone");
        assert!(seam.blob(blob).unwrap().is_none());
    }

    // ---- delivery ----------------------------------------------------------
}

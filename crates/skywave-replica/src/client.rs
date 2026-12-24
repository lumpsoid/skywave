//! [`Core`]: the client's public face. It owns the local store, runs the
//! pure [`Model`] and pushes a full [`ViewState`] to subscribers after every
//! change.

use std::any::Any;
use std::collections::HashMap;
use std::convert::Infallible;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};

use chrono::Utc;

use crate::action::Action;
use crate::attachment::attachment_path;
use crate::blobs::{remove_all_blob_files, remove_blob_files};
use crate::completion::Completer;
use crate::conversations::Conversations;
use crate::identity::{IdentityError, Pairing};
use crate::lock::{DataDirLock, LockError};
use crate::model::{BlobLease, BlobPolicy, LinkFacts, ServerAddresses, WorktreeSession};
use crate::pairing::PairUri;
use crate::seam::{EngineStart, LinkServer, Request, Seam};
use crate::searcher::Searcher;
use crate::state_machine::{Effect, Model, Paired};
use crate::storage::Storage;
use crate::store::{Db, Store, StoreError};
use crate::view::{
    AppScreenView, ApprovalsView, BlobId, BlobPending, BlobState, Completion, ConversationPicker,
    ListKind, PairingView, Seq, SessionAskView, SessionComposerView, SessionContextsView,
    SessionFrameView, SessionId, SessionInfoView, SessionListView, SessionNowView,
    SessionScopeView, SessionSettingsView, SessionTimelineView, StorageView, UsageLimitsView,
    UsageView, ViewState, WorkdirPane, WorkdirView,
};
use crate::view::{Attention, ComposerMode, DraftAttachments, SettingsView, ShellView};

#[derive(Debug, thiserror::Error)]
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
/// (a clone of the core, a [`Seam`], a [`Deliverer`] still running), so it
/// closes when that goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the core is still in use elsewhere; its store stays open")]
pub struct StillInUse;

/// Handle returned by [`Core::subscribe`], for [`Core::unsubscribe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u64);

type Callback = Box<dyn FnMut(ViewState) + Send>;

/// The client core. Cheap to clone; every clone is the same core. It runs
/// nothing itself: whoever opens it runs the engine and, if it wants
/// snapshots off the changing threads, a [`Deliverer`].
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
    /// A detached core's receiver, for [`Seam::take_requests`].
    pub(crate) request_rx: Mutex<Option<Receiver<Request>>>,
    delivery: Delivery,
    /// Last, so it is released only once the store above has closed.
    _lock: DataDirLock,
}

/// Runs a core's subscriber callbacks on the thread that calls
/// [`run`](Deliverer::run), and alone does so from
/// [`Core::deliver_apart`] until it is dropped. A handle to the core: it must
/// go before [`Core::close`].
pub struct Deliverer(Arc<Shared>);

impl Deliverer {
    /// Delivers until [`Core::stop_delivery`]. A panic in a callback is
    /// logged and skipped; any other is the caller's to catch, and nothing
    /// is delivered here any more.
    pub fn run(self) {
        self.0.deliver_until_stopped();
    }
}

impl Drop for Deliverer {
    fn drop(&mut self) {
        // From now on whoever publishes delivers.
        lock(&self.0.delivery.pending).apart = false;
    }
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
    /// Bumped for every change, so delivery never goes back in time.
    pub(crate) version: u64,
}

impl Core {
    /// Opens the core over `data_dir`: the replica and, if the device is
    /// paired, its identity. The first snapshot renders from local data
    /// alone. The core reaches no network; the returned [`EngineStart`] is
    /// what an engine starts from (`SyncEngine::start`).
    ///
    /// Every later [`Request`] goes to `requests`, in the order the changes
    /// were made. It is called while the state is locked, so it must only
    /// hand the request on: never block, nor call the core.
    ///
    pub fn open(
        data_dir: &Path,
        requests: impl Fn(Request) + Send + Sync + 'static,
    ) -> Result<(Core, EngineStart), CoreError> {
        let shared = Shared::open(data_dir, Box::new(requests), None)?;
        let core = Core { shared };
        let start = core.seam().engine_start();
        Ok((core, start))
    }

    /// Opens the core without a sync engine: requests wait in
    /// [`Seam::take_requests`] for whoever plays the engine (tests).
    pub fn open_detached(data_dir: &Path) -> Result<Core, CoreError> {
        let (requests, request_rx) = mpsc::channel();
        // No receiver means nobody plays the engine; the outbox keeps the
        // work for when one starts.
        let requests = move |request| drop(requests.send(request));
        let shared = Shared::open(data_dir, Box::new(requests), Some(request_rx))?;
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
    pub fn dispatch(&self, action: Action) -> Result<(), CoreError> {
        let data_dir = &self.shared.data_dir;
        self.shared.update(|state, requests| {
            let effects = state.model.dispatch(action);
            state.run_effects(effects, data_dir, requests)
        })
    }

    /// Registers `callback`, calls it with the current snapshot, then
    /// again after every change. Snapshots arrive in order; one may be
    /// skipped in favour of a newer one (the first, too, if a change
    /// overtakes it). Callbacks may call [`dispatch`](Core::dispatch) but
    /// must not call `subscribe` or `unsubscribe`, which would wait for
    /// themselves.
    ///
    /// While a [`Deliverer`] is out ([`deliver_apart`](Core::deliver_apart)),
    /// its thread runs every callback, one at a time — the first snapshot
    /// too, so this returns without waiting for it. Whoever changes the core
    /// only marks the change and returns; the deliverer renders the latest
    /// snapshot and hands it on, skipping those that a newer change overtook.
    /// A slow callback delays only later snapshots.
    ///
    /// Without one, whoever changes the core — or calls `subscribe` or
    /// `unsubscribe` — runs the callbacks before returning, unless another
    /// thread is delivering already, which then delivers its snapshot too.
    pub fn subscribe(&self, callback: impl FnMut(ViewState) + Send + 'static) -> SubscriptionId {
        let id = {
            let mut subs = lock(&self.shared.delivery.subscribers);
            let id = SubscriptionId(subs.next_id);
            subs.next_id += 1;
            subs.list.push(Subscriber {
                id,
                last: None,
                callback: Box::new(callback),
            });
            id
        };
        // Nothing changed, but this subscriber has seen nothing yet.
        self.shared.publish();
        id
    }

    /// Detaches the callback `id`; once this returns it is not called
    /// again, since it waits for a callback in progress to return. Like
    /// [`subscribe`](Core::subscribe), it must not be called from a
    /// callback.
    pub fn unsubscribe(&self, id: SubscriptionId) {
        lock(&self.shared.delivery.subscribers)
            .list
            .retain(|s| s.id != id);
        // Snapshots published while we held the list are still waiting.
        self.shared.deliver_inline();
    }

    /// From now on snapshots are delivered by the returned [`Deliverer`]
    /// alone, on the thread it is run on. Have one at a time.
    pub fn deliver_apart(&self) -> Deliverer {
        lock(&self.shared.delivery.pending).apart = true;
        Deliverer(self.shared.clone())
    }

    /// Makes [`Deliverer::run`] return once the callback in progress has.
    /// Does not wait for it: join its thread.
    pub fn stop_delivery(&self) {
        lock(&self.shared.delivery.pending).apart = false;
        self.shared.delivery.wake.notify_all();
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
    /// as of now: what [`ViewState::attention`] says, without the rest of a
    /// snapshot.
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
    pub fn open_usage_limits(&self) {
        self.ask(Model::open_usage_limits);
    }

    /// Asks for the usage limits again, keeping the stored ones until the
    /// answer. An answer to an earlier ask is then dropped. Offline nothing is
    /// asked, and [`usage_limits`](Core::usage_limits) says so. For a head
    /// with a page of its own: unlike
    /// [`Action::RefreshUsageLimits`], it asks from any screen.
    pub fn refresh_usage_limits(&self) {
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
    pub fn read_workdir(&self, id: SessionId, pane: &WorkdirPane) {
        self.ask(|model| model.read_workdir(id, pane));
    }

    /// Reads again what `pane` shows, as [`Action::RefreshWorkdir`] does.
    pub fn reread_workdir(&self, id: SessionId, pane: &WorkdirPane) {
        self.ask(|model| model.reread_workdir(id, pane));
    }

    /// Asks for the content of `pane` once its read is answered, unless that
    /// is here, asked for, failed or stopped by the user.
    pub fn want_workdir_content(&self, id: SessionId, pane: &WorkdirPane) {
        self.ask(|model| model.want_workdir_content(id, pane));
    }

    /// Where the content of blob `id` stands on this device; `None` once it was
    /// deleted or cropped, by any device, or left the replica.
    pub fn blob_state(&self, id: BlobId) -> Option<BlobState> {
        lock(&self.shared.state).model.blob_state(id)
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
    pub fn pair(&self, to: PairUri) {
        self.ask(|model| model.begin_pairing(to));
    }

    /// Changes the model alone, and asks the engine for what that returns.
    fn ask<R: IntoIterator<Item = Request>>(&self, change: impl FnOnce(&mut Model) -> R) {
        self.shared
            .update::<(), Infallible>(|state, requests| {
                requests.extend(change(&mut state.model));
                Ok(())
            })
            .unwrap_or_else(|never| match never {});
    }

    /// Asks the engine for `request`, behind what earlier changes asked. For
    /// a page's own reads; what must survive a crash goes through
    /// [`dispatch`](Core::dispatch).
    pub fn request(&self, request: Request) {
        self.shared.request(request);
    }

    /// How many changes the core has made since it opened, by whatever
    /// handle: the replica, the outbox, what the model shows or asked for.
    /// Two equal counts mean nothing changed between the reads, so a head
    /// that reads the core as it needs can tell when to look again without
    /// subscribing.
    pub fn changes(&self) -> u64 {
        lock(&self.shared.state).version
    }

    /// The current snapshot, for heads that poll instead of subscribing.
    pub fn view(&self) -> ViewState {
        lock(&self.shared.state).model.view()
    }

    /// What searches the sessions, off this thread.
    pub fn searcher(&self) -> Searcher {
        Searcher::new(&self.shared)
    }

    /// Closes the store, so the same data dir can be opened again at once,
    /// unless another handle still holds it. The caller stops what it runs
    /// beside the core first: the engine, the [`Deliverer`] and the
    /// [`SyncInbox`](crate::SyncInbox).
    pub fn close(self) -> Result<(), StillInUse> {
        // The last handle closes the store (and its SQLite connection) here.
        Arc::try_unwrap(self.shared)
            .map(drop)
            .map_err(|_| StillInUse)
    }

    /// The engine-side API (T13 transport and pairing, T14 sync, T15
    /// blobs). Heads never use it.
    pub fn seam(&self) -> Seam {
        Seam::new(self.clone())
    }
}

impl Shared {
    fn open(
        data_dir: &Path,
        requests: Box<dyn Fn(Request) + Send + Sync>,
        request_rx: Option<Receiver<Request>>,
    ) -> Result<Arc<Shared>, CoreError> {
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
                version: 0,
            }),
            requests,
            request_rx: Mutex::new(request_rx),
            delivery: Delivery::default(),
            _lock: lock,
        }))
    }

    /// Runs `change` under the state lock, hands the requests it pushed to
    /// the engine and publishes the change — also after an error, since
    /// the model may have been resynced. The snapshot is rendered at
    /// delivery, not here.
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
    pub(crate) fn update<R, E>(
        &self,
        change: impl FnOnce(&mut State, &mut Vec<Request>) -> Result<R, E>,
    ) -> Result<R, E> {
        let outcome = {
            let mut state = lock(&self.state);
            let mut requests = Vec::new();
            let result = change(&mut state, &mut requests);
            state.version += 1;
            // Whatever made the crop page's blob available (a download, a
            // local crop, opening the page), its count is asked here, once.
            requests.extend(state.model.count_wanted());
            requests.extend(state.model.want_captures());
            for request in requests {
                (self.requests)(request);
            }
            result
        };
        self.publish();
        outcome
    }

    /// Asks the engine for `request`, behind what earlier changes asked.
    pub(crate) fn request(&self, request: Request) {
        (self.requests)(request);
    }

    /// Marks a snapshot due and has it delivered: by the
    /// [`Deliverer`] if one is out, else right here.
    fn publish(&self) {
        let apart = {
            let mut pending = lock(&self.delivery.pending);
            pending.due = true;
            pending.apart
        };
        if apart {
            self.delivery.wake.notify_one();
        } else {
            self.drain(false);
        }
    }

    /// Delivers what is due here, unless a [`Deliverer`] does.
    fn deliver_inline(&self) {
        if !lock(&self.delivery.pending).apart {
            self.drain(false);
        }
    }

    /// [`Deliverer::run`]'s loop. Once stopped, it delivers what is left
    /// if nobody else is delivering, as any publisher would.
    fn deliver_until_stopped(&self) {
        let delivery = &self.delivery;
        loop {
            {
                let mut pending = lock(&delivery.pending);
                while !pending.due && pending.apart {
                    pending = delivery
                        .wake
                        .wait(pending)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
                if !pending.apart {
                    break;
                }
                pending.due = false;
            }
            // One round per hold of the list, so a stream of changes does
            // not keep `subscribe` and `unsubscribe` waiting.
            self.hand_out(&mut lock(&delivery.subscribers), true);
        }
        self.drain(true);
    }

    /// Delivers what is due if nobody else holds the subscriber list; the
    /// holder delivers it otherwise.
    fn drain(&self, contain: bool) {
        let subs = match self.delivery.subscribers.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        self.deliver(subs, contain);
    }

    /// Hands out snapshots until nothing is due, then lets go of the list.
    fn deliver(&self, mut subs: MutexGuard<'_, Subscribers>, contain: bool) {
        loop {
            {
                let mut pending = lock(&self.delivery.pending);
                if !pending.due {
                    // Release the list while `pending` is still locked, so
                    // a publisher either sees us holding nothing or marked
                    // its change before we looked.
                    drop(subs);
                    return;
                }
                pending.due = false;
            }
            self.hand_out(&mut subs, contain);
        }
    }

    /// Renders the latest snapshot and hands it to every subscriber that
    /// has not seen it. With `contain`, a panicking callback is logged and
    /// skipped, so it cannot end the delivery thread.
    fn hand_out(&self, subs: &mut Subscribers, contain: bool) {
        let seen = |sub: &Subscriber, version| sub.last.is_some_and(|last| last >= version);
        let (version, view) = {
            let state = lock(&self.state);
            if subs.list.iter().all(|sub| seen(sub, state.version)) {
                // Nobody to render it for.
                return;
            }
            (state.version, state.model.view())
        };
        for sub in subs.list.iter_mut() {
            if seen(sub, version) {
                continue;
            }
            sub.last = Some(version);
            let call = AssertUnwindSafe(|| (sub.callback)(view.clone()));
            if !contain {
                call();
            } else if let Err(panic) = catch_unwind(call) {
                let reason = panic_reason(panic.as_ref());
                tracing::error!(reason, "subscriber callback panicked");
            }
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
        requests: &mut Vec<Request>,
    ) -> Result<(), CoreError> {
        for effect in effects {
            let done = match effect {
                Effect::Enqueue(command, files) => self.store.enqueue(&command, &files),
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
                // The files go once the rows are gone; a download still
                // writing one finds its blob unknown and removes it too.
                Effect::DeleteLocally(id) => {
                    self.store
                        .delete_session_locally(id, Utc::now())
                        .map(|blobs| {
                            self.model.session_deleted(id, &blobs);
                            self.blobs_purged(&blobs);
                            for blob in &blobs {
                                remove_blob_files(data_dir, *blob);
                            }
                            requests.push(Request::BlobsPurged(blobs));
                        })
                }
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

struct Subscriber {
    id: SubscriptionId,
    /// Version of the last snapshot this subscriber saw; `None` before the
    /// first.
    last: Option<u64>,
    callback: Callback,
}

#[derive(Default)]
struct Subscribers {
    next_id: u64,
    list: Vec<Subscriber>,
}

/// Hands snapshots to subscribers in version order without holding the state
/// lock, so a callback may dispatch. Whoever holds the subscriber list
/// delivers: the delivery thread while it runs, else whoever marked the
/// change; others leave it marked for the holder.
#[derive(Default)]
struct Delivery {
    pending: Mutex<Pending>,
    /// Wakes the delivery thread.
    wake: Condvar,
    subscribers: Mutex<Subscribers>,
}

#[derive(Default)]
struct Pending {
    /// Some subscriber may not have seen the latest snapshot.
    due: bool,
    /// A [`Deliverer`] is out and alone delivers.
    apart: bool,
}

/// A panic's message, if it has one.
pub(crate) fn panic_reason(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("unknown panic")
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
    use std::sync::mpsc::Sender;
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use skywave_proto::{
        BlobRef, ContentHash, ContextId, Event, EventBatch, EventKind, Full, Seq, SessionId,
        ToolResult,
    };

    use super::*;
    use crate::action::Route;
    use crate::store::DB_FILE;
    use crate::view::Screen;

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// SQLite removes the write-ahead log when its last connection closes.
    fn wal_exists(dir: &Path) -> bool {
        dir.join(format!("{DB_FILE}-wal")).exists()
    }

    fn navigate(core: &Core) {
        core.dispatch(Action::Navigate(Route::Settings)).unwrap();
    }

    #[test]
    fn every_db_handed_out_is_the_cores_one_connection() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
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
        let core = Core::open_detached(dir.path()).unwrap();
        let opened = core.changes();
        let _ = (core.view(), core.attention(), core.link_facts());
        assert_eq!(core.changes(), opened, "a read changes nothing");
        navigate(&core);
        let navigated = core.changes();
        assert!(navigated > opened);
        // Through another handle, as sync's writes go.
        let other = core.clone();
        other
            .dispatch(Action::Navigate(Route::UsageLimits))
            .unwrap();
        assert!(core.changes() > navigated);
    }

    #[test]
    fn close_closes_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        navigate(&core);
        let shared = Arc::downgrade(&core.shared);
        assert_eq!(core.close(), Ok(()));
        assert!(shared.upgrade().is_none());
        assert!(!wal_exists(dir.path()));
    }

    #[test]
    fn close_leaves_the_store_to_a_live_clone() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let clone = core.clone();
        let shared = Arc::downgrade(&core.shared);
        assert_eq!(core.close(), Err(StillInUse));
        // The clone still works on the local store; the last one closes it.
        navigate(&clone);
        assert!(matches!(clone.view().screen, Screen::Pairing(_)));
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

    /// The engine reads no blobs itself: the policy brings them.
    #[test]
    fn a_policy_asks_with_the_stored_blobs_only_when_eager() {
        let dir = tempfile::tempdir().unwrap();
        let (core, _, blob) = with_a_blob(dir.path());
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
        let file = crate::blob_dir(dir.path()).join(blob.0.to_string());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "abc").unwrap();
        requests.try_iter().for_each(drop);

        // A withdrawal the store refuses: no such command.
        let effects = vec![
            Effect::DeleteLocally(id),
            Effect::Request(Request::OutboxChanged),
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
        assert_eq!(
            requests.try_iter().collect::<Vec<_>>(),
            [Request::BlobsPurged(vec![blob]), Request::OutboxChanged]
        );
        assert!(!file.exists(), "its file is gone");
        assert!(seam.blob(blob).unwrap().is_none());
    }

    // ---- delivery ----------------------------------------------------------

    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// Polls `done` until it holds.
    fn eventually(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The name of the thread a [`Delivering`] core's callbacks run on.
    const DELIVERY: &str = "deliver";

    /// A core whose snapshots a thread of its own delivers, as in a head.
    struct Delivering {
        core: Core,
        thread: JoinHandle<()>,
    }

    impl Delivering {
        fn open(dir: &Path) -> Delivering {
            let core = Core::open_detached(dir).unwrap();
            let deliverer = core.deliver_apart();
            let thread = thread::Builder::new()
                .name(DELIVERY.into())
                .spawn(move || deliverer.run())
                .unwrap();
            Delivering { core, thread }
        }

        /// Ends the thread, which lets the core close.
        fn close(self) {
            self.core.stop_delivery();
            self.thread.join().unwrap();
            assert_eq!(self.core.close(), Ok(()));
        }
    }

    impl std::ops::Deref for Delivering {
        type Target = Core;

        fn deref(&self) -> &Core {
            &self.core
        }
    }

    /// Every snapshot a subscriber received.
    #[derive(Clone, Default)]
    struct Views(Arc<Mutex<Vec<ViewState>>>);

    impl Views {
        fn subscribe(core: &Core) -> (Views, SubscriptionId) {
            let views = Views::default();
            let sink = views.clone();
            let id = core.subscribe(move |view| lock(&sink.0).push(view));
            (views, id)
        }

        fn count(&self) -> usize {
            lock(&self.0).len()
        }

        fn last(&self) -> Option<ViewState> {
            lock(&self.0).last().cloned()
        }

        /// Waits until this subscriber has seen what the core shows now.
        fn caught_up(&self, core: &Core) {
            eventually("the latest snapshot", || {
                self.last().is_some_and(|last| last == core.view())
            });
        }
    }

    /// A callback that, while armed, reports its thread and then blocks
    /// until released.
    struct Gate {
        armed: AtomicBool,
        entered: Mutex<Sender<Option<String>>>,
        release: Mutex<Receiver<()>>,
        calls: AtomicUsize,
        returned: AtomicUsize,
    }

    impl Gate {
        fn new() -> (Arc<Gate>, Receiver<Option<String>>, Sender<()>) {
            let (entered, entered_rx) = mpsc::channel();
            let (release, release_rx) = mpsc::channel();
            let gate = Arc::new(Gate {
                armed: AtomicBool::new(true),
                entered: Mutex::new(entered),
                release: Mutex::new(release_rx),
                calls: AtomicUsize::new(0),
                returned: AtomicUsize::new(0),
            });
            (gate, entered_rx, release)
        }

        fn subscribe(self: &Arc<Gate>, core: &Core) -> SubscriptionId {
            let gate = self.clone();
            core.subscribe(move |_| gate.call())
        }

        fn call(&self) {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let name = thread::current().name().map(str::to_owned);
            let _ = lock(&self.entered).send(name);
            if self.armed.load(Ordering::SeqCst) {
                let _ = lock(&self.release).recv_timeout(TIMEOUT);
            }
            self.returned.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn dispatch_returns_while_a_callback_blocks_the_delivery_thread() {
        let dir = tempfile::tempdir().unwrap();
        let core = Delivering::open(dir.path());
        let (gate, entered, release) = Gate::new();
        gate.subscribe(&core);
        // The first snapshot goes out on the delivery thread too, which the
        // gate now holds.
        let thread = entered.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(thread.as_deref(), Some(DELIVERY));

        let started = Instant::now();
        let dispatcher = thread::spawn({
            let core = core.core.clone();
            move || {
                for _ in 0..10 {
                    navigate(&core);
                }
            }
        });
        dispatcher.join().unwrap();
        navigate(&core);
        assert!(
            started.elapsed() < TIMEOUT / 2,
            "dispatch waited for delivery"
        );
        assert_eq!(gate.calls.load(Ordering::SeqCst), 1);

        // Once released, the latest snapshot follows, on the same thread.
        gate.armed.store(false, Ordering::SeqCst);
        release.send(()).unwrap();
        let (views, _) = Views::subscribe(&core);
        views.caught_up(&core);
        eventually("the gate's second call", || {
            gate.returned.load(Ordering::SeqCst) >= 2
        });
        for thread in entered.try_iter() {
            assert_eq!(thread.as_deref(), Some(DELIVERY));
        }
        core.close();
    }

    #[test]
    fn every_subscriber_ends_on_the_latest_snapshot_under_concurrent_changes() {
        let dir = tempfile::tempdir().unwrap();
        let core = Delivering::open(dir.path());
        let seam = core.seam();
        let (watching, _) = Views::subscribe(&core);
        // A callback that dispatches from the delivery thread.
        let (reacting, reacting_id) = {
            let views = Views::default();
            let sink = views.clone();
            let handle = core.core.clone();
            let id = core.subscribe(move |view| {
                let mut seen = lock(&sink.0);
                seen.push(view);
                if seen.len() <= 3 {
                    drop(seen);
                    navigate(&handle);
                }
            });
            (views, id)
        };
        let threads: Vec<_> = (0..4)
            .map(|t| {
                let seam = seam.clone();
                thread::spawn(move || {
                    for i in 0..50 {
                        seam.set_link(crate::view::PairedLink::Online {
                            latency_ms: t * 1000 + i,
                        });
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        // Each of the callback's own dispatches is heard.
        eventually("the callback's dispatches", || reacting.count() > 3);
        watching.caught_up(&core);
        reacting.caught_up(&core);
        // Its handle on the core goes with it.
        core.unsubscribe(reacting_id);
        drop(seam);
        core.close();
    }

    #[test]
    fn unsubscribe_waits_for_a_callback_in_progress_and_ends_the_calls() {
        let dir = tempfile::tempdir().unwrap();
        let core = Delivering::open(dir.path());
        let (gate, entered, release) = Gate::new();
        let id = gate.subscribe(&core);
        entered.recv_timeout(TIMEOUT).unwrap();

        let (done_tx, done) = mpsc::channel();
        let unsubscriber = thread::spawn({
            let core = core.core.clone();
            move || {
                core.unsubscribe(id);
                let _ = done_tx.send(());
            }
        });
        assert!(
            done.recv_timeout(Duration::from_millis(200)).is_err(),
            "unsubscribe returned during the callback"
        );
        release.send(()).unwrap();
        done.recv_timeout(TIMEOUT).unwrap();
        unsubscriber.join().unwrap();
        assert_eq!(gate.returned.load(Ordering::SeqCst), 1);

        // Changes after it reach the others, never the gate.
        gate.armed.store(false, Ordering::SeqCst);
        let (views, _) = Views::subscribe(&core);
        views.caught_up(&core);
        let before = views.count();
        navigate(&core);
        eventually("the change", || views.count() > before);
        assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
        core.close();
    }

    #[test]
    fn delivery_stops_once_the_callback_in_progress_returns() {
        let dir = tempfile::tempdir().unwrap();
        let core = Delivering::open(dir.path());
        navigate(&core);
        let (gate, entered, release) = Gate::new();
        gate.subscribe(&core);
        entered.recv_timeout(TIMEOUT).unwrap();
        let shared = Arc::downgrade(&core.shared);
        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            release.send(()).unwrap();
        });
        core.close();
        assert_eq!(gate.returned.load(Ordering::SeqCst), 1);
        assert!(shared.upgrade().is_none());
        assert!(!wal_exists(dir.path()));
        releaser.join().unwrap();
    }

    #[test]
    fn a_panicking_callback_does_not_end_delivery() {
        let dir = tempfile::tempdir().unwrap();
        let core = Delivering::open(dir.path());
        core.subscribe(|_| panic!("callback blew up"));
        let (views, _) = Views::subscribe(&core);
        views.caught_up(&core);
        let before = views.count();
        navigate(&core);
        eventually("a later snapshot", || views.count() > before);
        views.caught_up(&core);
        core.close();
    }

    #[test]
    fn without_a_deliverer_the_caller_delivers_before_it_returns() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let caller = thread::current().id();
        let on_caller = Arc::new(AtomicBool::new(true));
        let flag = on_caller.clone();
        let views = Views::default();
        let sink = views.clone();
        core.subscribe(move |view| {
            flag.fetch_and(thread::current().id() == caller, Ordering::SeqCst);
            lock(&sink.0).push(view);
        });
        assert_eq!(views.count(), 1);
        navigate(&core);
        assert_eq!(views.last(), Some(core.view()));
        assert!(on_caller.load(Ordering::SeqCst));
    }
}

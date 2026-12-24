//! What the tests of crates above this one do to a core that only its owner
//! may: play the engine or the owner, and look at the store behind the model.
//! And the servers they stand in for the network with: [`LinkOnly`] over
//! the link's four endpoints, and [`Offline`], which reaches none.

use std::future::Future;
use std::sync::Arc;

use skywave_proto::{
    BlobId, ChangesResult, Command, CommandResult, ContentHash, ConversationsResult, DirsResult,
    EventBatch, EventsQuery, FileResult, HelloResponse, ListResult, LogResult, LoginFinish,
    LoginFinishResult, LoginStartResult, RunId, StorageReport, TranscribeRequest, TranscribeResult,
    UploadResult, UsageLimitsResult, WorkdirQuery, WorktreeList, WriteFileRequest, WriteFileResult,
};

use crate::client::{Core, lock};
use crate::identity::Identity;
use crate::model::ServerAddress;
use crate::pairing::{PairError, Paired};
use crate::seam::{OwnerRequest, Request, Seam};
use crate::store::Store;
use crate::transport::{
    BlobDownload, Connector, ExpectedRun, StagedUpload, Transport, TransportError, UploadFile,
};

impl Seam {
    /// The core this handle is to.
    pub fn core(&self) -> &Core {
        &self.core
    }

    /// The next request a detached core made, if one waits. The receiver
    /// stays for the next call, unlike with [`Seam::take_requests`].
    pub fn next_request(&self) -> Option<Request> {
        lock(&self.core.shared.request_rx)
            .as_ref()
            .and_then(|requests| requests.try_recv().ok())
    }

    /// The next owner request a detached core made, if one waits. The
    /// receiver stays for the next call, unlike with
    /// [`Seam::take_owner_requests`].
    pub fn next_owner_request(&self) -> Option<OwnerRequest> {
        lock(&self.core.shared.owner_rx)
            .as_ref()
            .and_then(|requests| requests.try_recv().ok())
    }

    /// Reads or changes the store past the model; [`Seam::resync`] shows it.
    pub fn with_store<R>(&self, access: impl FnOnce(&mut Store) -> R) -> R {
        access(&mut lock(&self.core.shared.state).store)
    }

    /// Reloads the model from the store, as opening the core does.
    pub fn resync(&self) {
        lock(&self.core.shared.state).resync();
    }
}

/// The four endpoints the link uses, as a fake server serves them; wrapped
/// in [`LinkOnly`], it is a [`Transport`].
pub trait LinkEndpoints: Send + Sync {
    /// [`Transport::hello`].
    fn hello(
        &self,
        since: Option<RunId>,
    ) -> impl Future<Output = Result<HelloResponse, TransportError>> + Send;

    /// [`Transport::send_command`].
    fn send_command(
        &self,
        command: &Command,
    ) -> impl Future<Output = Result<CommandResult, TransportError>> + Send;

    /// [`Transport::events`].
    fn events(
        &self,
        query: EventsQuery,
    ) -> impl Future<Output = Result<EventBatch, TransportError>> + Send;

    /// [`Transport::blob`].
    fn blob(
        &self,
        id: BlobId,
        from: u64,
    ) -> impl Future<Output = Result<BlobDownload, TransportError>> + Send;
}

/// A test that keeps the fake to look at it later serves through its `Arc`.
impl<S: LinkEndpoints> LinkEndpoints for Arc<S> {
    fn hello(
        &self,
        since: Option<RunId>,
    ) -> impl Future<Output = Result<HelloResponse, TransportError>> + Send {
        S::hello(self, since)
    }

    fn send_command(
        &self,
        command: &Command,
    ) -> impl Future<Output = Result<CommandResult, TransportError>> + Send {
        S::send_command(self, command)
    }

    fn events(
        &self,
        query: EventsQuery,
    ) -> impl Future<Output = Result<EventBatch, TransportError>> + Send {
        S::events(self, query)
    }

    fn blob(
        &self,
        id: BlobId,
        from: u64,
    ) -> impl Future<Output = Result<BlobDownload, TransportError>> + Send {
        S::blob(self, id, from)
    }
}

/// A server with no other endpoint than the link's four, which `S` serves:
/// every other call is [`TransportError::NotFound`].
#[derive(Debug, Clone, Default)]
pub struct LinkOnly<S>(pub S);

impl<S: LinkEndpoints> Transport for LinkOnly<S> {
    fn hello(
        &self,
        since: Option<RunId>,
    ) -> impl Future<Output = Result<HelloResponse, TransportError>> + Send {
        self.0.hello(since)
    }

    fn send_command(
        &self,
        command: &Command,
    ) -> impl Future<Output = Result<CommandResult, TransportError>> + Send {
        self.0.send_command(command)
    }

    fn events(
        &self,
        query: EventsQuery,
    ) -> impl Future<Output = Result<EventBatch, TransportError>> + Send {
        self.0.events(query)
    }

    fn blob(
        &self,
        id: BlobId,
        from: u64,
    ) -> impl Future<Output = Result<BlobDownload, TransportError>> + Send {
        self.0.blob(id, from)
    }

    async fn list_dirs(&self, _: &str) -> Result<DirsResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn list_conversations(&self) -> Result<ConversationsResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn storage_report(&self) -> Result<StorageReport, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn storage_reclaim(&self) -> Result<StorageReport, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn worktrees(&self) -> Result<WorktreeList, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn usage_limits(&self) -> Result<UsageLimitsResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn login_start(&self) -> Result<LoginStartResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn login_finish(&self, _: &LoginFinish) -> Result<LoginFinishResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn transcribe(&self, _: &TranscribeRequest) -> Result<TranscribeResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn workdir_changes(&self, _: &WorkdirQuery) -> Result<ChangesResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn workdir_log(&self, _: &WorkdirQuery) -> Result<LogResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn workdir_list(&self, _: &WorkdirQuery) -> Result<ListResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn workdir_file(&self, _: &WorkdirQuery) -> Result<FileResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn workdir_download(&self, _: &WorkdirQuery) -> Result<FileResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn attachment_staged(&self, _: ContentHash) -> Result<StagedUpload, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn upload_attachment(
        &self,
        _: ContentHash,
        _: UploadFile,
        _: u64,
    ) -> Result<UploadResult, TransportError> {
        Err(TransportError::NotFound)
    }

    async fn write_workdir_file(
        &self,
        _: &WriteFileRequest,
    ) -> Result<WriteFileResult, TransportError> {
        Err(TransportError::NotFound)
    }
}

/// No server to reach: every connect fails as unreachable, and so does
/// every pairing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Offline;

/// The transport [`Offline`] never builds: no value of it exists.
#[derive(Debug)]
pub enum NoTransport {}

impl LinkEndpoints for NoTransport {
    async fn hello(&self, _: Option<RunId>) -> Result<HelloResponse, TransportError> {
        match *self {}
    }

    async fn send_command(&self, _: &Command) -> Result<CommandResult, TransportError> {
        match *self {}
    }

    async fn events(&self, _: EventsQuery) -> Result<EventBatch, TransportError> {
        match *self {}
    }

    async fn blob(&self, _: BlobId, _: u64) -> Result<BlobDownload, TransportError> {
        match *self {}
    }
}

impl Connector for Offline {
    type Transport = LinkOnly<NoTransport>;

    fn connect(
        &self,
        _: &ServerAddress,
        _: &dyn Identity,
        _: &ExpectedRun,
    ) -> Result<Arc<Self::Transport>, TransportError> {
        Err(TransportError::Unreachable("no network".into()))
    }

    async fn pair(
        &self,
        _: &ServerAddress,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Paired, PairError> {
        Err(PairError::Unreachable("no network".into()))
    }
}

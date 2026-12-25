//! How the core talks to the server (architecture.md "Protocol", D15): the [`Transport`]
//! trait and its typed errors, and the [`Connector`] that builds one or
//! pairs. The crate `skywave-replica-https` implements both; QUIC or SSE can
//! replace it behind these traits.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use skywave_proto::{
    BlobId, ChangesResult, Command, CommandResult, ContentHash, ConversationsResult, DirsResult,
    EventBatch, EventsQuery, FileResult, HelloResponse, ListResult, LogResult, LoginFinish,
    LoginFinishResult, LoginStartResult, RunId, StorageReport, TranscribeRequest, TranscribeResult,
    UploadResult, UsageLimitsResult, WorkdirQuery, WorktreeList, WriteFileRequest, WriteFileResult,
};

use crate::identity::Identity;
use crate::model::ServerAddress;
use crate::pairing::{PairError, PairUri, Paired};
use crate::view::{LinkFailure, LinkRejection};

/// A boxed, sendable future. It exists so [`BlobBody`] stays object-safe:
/// a transport picks a blob's body at run time (as received, or decoded).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The run of the server the replica is synced with, as every request of
/// one link names it ([`RUN_HEADER`](skywave_proto::RUN_HEADER)), except a
/// `hello` asking about a run: a server in another run refuses the request
/// as [`TransportError::RunChanged`]. Unset, requests name none and nothing
/// is checked (first contact).
///
/// One per link, shared by every transport the engine builds for it (the
/// link's own, the blob downloader's and the side transport's for listings
/// and workdir reads), each reading it per request. Only the link sets it,
/// once a connection's `hello` found the log still holds the replica, so a
/// clean restart the link has carried on from reaches every transport at
/// once, and none of them is left naming a run that is gone.
#[derive(Debug, Clone, Default)]
pub struct ExpectedRun(Arc<Mutex<Option<RunId>>>);

impl ExpectedRun {
    /// From now on, every request names `run`.
    pub fn expect(&self, run: RunId) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(run);
    }

    /// The run requests name now, if any.
    pub fn get(&self) -> Option<RunId> {
        *self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Longest a directory listing for completion may take, connecting included.
pub const DIRS_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest a conversation listing for the picker may take, connecting
/// included: above the server's own 10 s for the scan, so its `503` (or
/// a truncated listing) arrives before this gives up.
pub const CONVERSATIONS_TIMEOUT: Duration = Duration::from_secs(12);
/// Longest a storage report may take, connecting included: above the
/// server's own 10 s, so its `503` arrives before this gives up.
pub const STORAGE_TIMEOUT: Duration = Duration::from_secs(12);
/// Longest a storage reclaim may take, connecting included: above the
/// server's own 600 s for the `VACUUM`, so its answer arrives before this
/// gives up.
pub const RECLAIM_TIMEOUT: Duration = Duration::from_secs(610);
/// How long the worktrees screen waits for the list: the server runs git in
/// every worktree.
pub const WORKTREES_TIMEOUT: Duration = Duration::from_secs(20);
/// Longest a usage limits read may take, connecting included: above the
/// server's own 20 s, so its `503` arrives before this gives up.
pub const USAGE_LIMITS_TIMEOUT: Duration = Duration::from_secs(25);
/// Longest a login start or finish may take, connecting included: above
/// the server's own 20 s, so its `503` arrives before this gives up. A
/// finish cut short keeps going on the server; resending it gets its
/// outcome.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(25);

/// The way to a server. A boundary: the real one, in `skywave-replica-https`,
/// needs the network. A head starts the sync engine with one; tests wrap
/// or replace it.
pub trait Connector: Send + Sync {
    /// What [`connect`](Connector::connect) builds.
    type Transport: Transport + 'static;

    /// The [`Transport`] to the server at `address` for `identity`, naming
    /// the run `run` holds on every request. Built without connecting: an
    /// error says the identity can't be used. One that ignores `run` leaves
    /// the server's run unchecked.
    fn connect(
        &self,
        address: &ServerAddress,
        identity: &dyn Identity,
        run: &ExpectedRun,
    ) -> Result<Arc<Self::Transport>, TransportError>;

    /// Pairs with the server at `to`'s address using its one-time code,
    /// trusting it only if its CA has `to`'s fingerprint, as `device_name`.
    /// Stores nothing.
    fn pair(
        &self,
        to: &PairUri,
        device_name: &str,
    ) -> impl Future<Output = Result<Paired, PairError>> + Send;
}

/// A device file to upload: the first `len` bytes of `path`, the bytes
/// whose hash names the upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadFile {
    pub path: PathBuf,
    pub len: u64,
}

/// What `HEAD /v1/attachments/{sha256}` says of an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StagedUpload {
    /// The server holds the whole file, staged.
    Staged,
    /// Not staged. The server holds the first `held` bytes of it from an
    /// interrupted upload, 0 when none, so a `PUT` may start there.
    Missing { held: u64 },
}

/// The v1 API as seen by a paired device. Every endpoint is required: a
/// server without one answers [`TransportError::NotFound`], and so does the
/// implementation that reaches it.
pub trait Transport: Send + Sync {
    /// `GET /v1/hello`, asking what became of run `since` of the server
    /// ([`HelloQuery`](skywave_proto::HelloQuery)). A server speaking another
    /// protocol version is [`TransportError::ProtocolMismatch`].
    fn hello(
        &self,
        since: Option<RunId>,
    ) -> impl Future<Output = Result<HelloResponse, TransportError>> + Send;

    /// `POST /v1/commands`. Resending a command id is safe (the server
    /// returns the original result).
    fn send_command(
        &self,
        command: &Command,
    ) -> impl Future<Output = Result<CommandResult, TransportError>> + Send;

    /// `GET /v1/events`: a long-poll when `query.wait` is set. The request
    /// timeout always exceeds the wait.
    fn events(
        &self,
        query: EventsQuery,
    ) -> impl Future<Output = Result<EventBatch, TransportError>> + Send;

    /// `GET /v1/blobs/{id}` from byte `from` on (`Range: bytes=<from>-`
    /// when `from > 0`, so an interrupted download resumes). `from` at or
    /// past the end is [`TransportError::RangeNotSatisfiable`].
    fn blob(
        &self,
        id: BlobId,
        from: u64,
    ) -> impl Future<Output = Result<BlobDownload, TransportError>> + Send;

    /// `GET /v1/dirs?dir=`: the subdirectories of `dir` for workdir
    /// completion; an empty `dir` asks for the roots. A server without the
    /// endpoint answers [`TransportError::NotFound`].
    fn list_dirs(
        &self,
        dir: &str,
    ) -> impl Future<Output = Result<DirsResult, TransportError>> + Send;

    /// `GET /v1/conversations`: the conversations the server's agent keeps
    /// for workdirs under the roots, for the conversation picker. A server
    /// without the endpoint answers [`TransportError::NotFound`].
    fn list_conversations(
        &self,
    ) -> impl Future<Output = Result<ConversationsResult, TransportError>> + Send;

    /// `GET /v1/storage`: what the server's data takes on its disk, for
    /// the storage screen. A server without the endpoint answers
    /// [`TransportError::NotFound`].
    fn storage_report(&self) -> impl Future<Output = Result<StorageReport, TransportError>> + Send;

    /// `POST /v1/storage/reclaim`, which takes no body: compacts the server's
    /// database and answers its storage report. A server without the
    /// endpoint answers [`TransportError::NotFound`].
    fn storage_reclaim(&self)
    -> impl Future<Output = Result<StorageReport, TransportError>> + Send;

    /// `GET /v1/worktrees`: every worktree of the repositories sessions'
    /// worktrees came from, for the worktrees screen. A server without the
    /// endpoint answers [`TransportError::NotFound`].
    fn worktrees(&self) -> impl Future<Output = Result<WorktreeList, TransportError>> + Send;

    /// `GET /v1/usage-limits`: the usage limits of the account the
    /// server's agent runs as, for the usage limits page. A server without
    /// the endpoint answers [`TransportError::NotFound`].
    fn usage_limits(
        &self,
    ) -> impl Future<Output = Result<UsageLimitsResult, TransportError>> + Send;

    /// `POST /v1/agent-login/start`: start logging the server's agent in,
    /// or join the login it has open. A server without the endpoint answers
    /// [`TransportError::NotFound`].
    fn login_start(&self) -> impl Future<Output = Result<LoginStartResult, TransportError>> + Send;

    /// `POST /v1/agent-login/finish`: the code the login page showed, for
    /// the flow `finish` names. A server without the endpoint answers
    /// [`TransportError::NotFound`].
    fn login_finish(
        &self,
        finish: &LoginFinish,
    ) -> impl Future<Output = Result<LoginFinishResult, TransportError>> + Send;

    /// `POST /v1/transcribe`: the words of the staged recording `request`
    /// names (D69). The server answers 503 while it is still transcribing
    /// past its wait; asking again collects the outcome. A server without
    /// the endpoint answers [`TransportError::NotFound`].
    fn transcribe(
        &self,
        request: &TranscribeRequest,
    ) -> impl Future<Output = Result<TranscribeResult, TransportError>> + Send;

    /// `GET /v1/workdir/changes?session=`: what changed in the session's
    /// workdir. Every domain outcome is an answer; a server without the
    /// endpoint answers [`TransportError::NotFound`].
    fn workdir_changes(
        &self,
        query: &WorkdirQuery,
    ) -> impl Future<Output = Result<ChangesResult, TransportError>> + Send;

    /// `GET /v1/workdir/log?session=`: the newest commits of the session's
    /// workdir `HEAD`. A server without the endpoint answers
    /// [`TransportError::NotFound`].
    fn workdir_log(
        &self,
        query: &WorkdirQuery,
    ) -> impl Future<Output = Result<LogResult, TransportError>> + Send;

    /// `GET /v1/workdir/list?session=&path=`: one directory of the
    /// session's workdir. A server without the endpoint answers
    /// [`TransportError::NotFound`].
    fn workdir_list(
        &self,
        query: &WorkdirQuery,
    ) -> impl Future<Output = Result<ListResult, TransportError>> + Send;

    /// `GET /v1/workdir/file?session=&path=`: one file of the session's
    /// workdir, its content as a blob. A server without the endpoint
    /// answers [`TransportError::NotFound`].
    fn workdir_file(
        &self,
        query: &WorkdirQuery,
    ) -> impl Future<Output = Result<FileResult, TransportError>> + Send;

    /// `GET /v1/workdir/download?session=&path=`: one file of the session's
    /// workdir to save, text or binary, its content as a blob. A server
    /// without the endpoint answers [`TransportError::NotFound`].
    fn workdir_download(
        &self,
        query: &WorkdirQuery,
    ) -> impl Future<Output = Result<FileResult, TransportError>> + Send;

    /// `HEAD /v1/attachments/{sha256}`: whether the server holds a staged
    /// upload with this hash, and how many bytes of an interrupted upload
    /// of it the server holds otherwise. A server without the endpoint
    /// answers [`TransportError::NotFound`].
    fn attachment_staged(
        &self,
        sha256: ContentHash,
    ) -> impl Future<Output = Result<StagedUpload, TransportError>> + Send;

    /// `PUT /v1/attachments/{sha256}`: stage a device file under its hash.
    /// The body is the file's bytes from `from` to its `len`; a `from` above
    /// 0 is sent as [`UPLOAD_OFFSET_HEADER`](skywave_proto::UPLOAD_OFFSET_HEADER)
    /// and must be what the server holds or 0 (a restart), else the answer
    /// is [`UploadResult::OffsetMismatch`]. A refusal is an `Ok`
    /// [`UploadResult`], not an error. A server without the endpoint
    /// answers [`TransportError::NotFound`].
    fn upload_attachment(
        &self,
        sha256: ContentHash,
        file: UploadFile,
        from: u64,
    ) -> impl Future<Output = Result<UploadResult, TransportError>> + Send;

    /// `POST /v1/workdir/write`: writes a staged upload into the session's
    /// workdir. Every outcome the server decides is an `Ok`
    /// [`WriteFileResult`]; a server without the endpoint answers
    /// [`TransportError::NotFound`].
    fn write_workdir_file(
        &self,
        request: &WriteFileRequest,
    ) -> impl Future<Output = Result<WriteFileResult, TransportError>> + Send;
}

/// A blob response whose body is still arriving. Offsets, sizes and chunks
/// are the blob's own bytes, whatever the transport compressed (D45).
pub struct BlobDownload {
    /// Offset of the first body byte. Normally the requested `from`; 0 if
    /// the server sent the whole blob instead of the range.
    pub offset: u64,
    /// Size of the whole blob.
    pub total: u64,
    pub body: Box<dyn BlobBody>,
}

impl std::fmt::Debug for BlobDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlobDownload")
            .field("offset", &self.offset)
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}

/// The body of a [`BlobDownload`], chunk by chunk.
pub trait BlobBody: Send {
    /// The next chunk, or `None` at the end. A read that stalls longer
    /// than the request timeout is [`TransportError::Timeout`].
    fn next_chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>>;
}

/// Why a transport call failed. [`is_retryable`](Self::is_retryable) and
/// [`rejection`](Self::rejection) tell the sync engine what to do with it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    /// No connection: DNS, TCP connect or a refused connection.
    #[error("server unreachable: {0}")]
    Unreachable(String),
    /// The TLS handshake failed for a reason other than the server's
    /// identity, e.g. the server rejected our certificate or the
    /// connection broke mid-handshake.
    #[error("TLS handshake failed: {0}")]
    Tls(String),
    /// The server presented a certificate that does not chain to the
    /// pinned CA (rustls `UnknownIssuer`).
    #[error("the server's certificate is not from the CA this device trusts: {0}")]
    UntrustedServer(String),
    /// The server's certificate chains to the pinned CA but does not
    /// cover the address connected to (rustls `NotValidForName`).
    #[error("the server's certificate does not cover this address: {0}")]
    ServerNameMismatch(String),
    /// Connect, request or body read took too long.
    #[error("timed out")]
    Timeout,
    /// The connection broke during a request.
    #[error("connection error: {0}")]
    Io(String),
    /// 401: the server saw no client certificate.
    #[error("the server did not accept this device's certificate (401)")]
    Unauthorized,
    /// 403: the device is unknown to the server or revoked.
    #[error("this device was revoked or is unknown to the server (403)")]
    Revoked,
    #[error("protocol mismatch: this device speaks v{client}, the server v{server}")]
    ProtocolMismatch { client: u32, server: u32 },
    /// 404: e.g. an unknown blob.
    #[error("not found (404)")]
    NotFound,
    /// 416: the requested offset is past the blob's end; `size` is the
    /// blob's size when the server said it.
    #[error("range not satisfiable (416)")]
    RangeNotSatisfiable { size: Option<u64> },
    /// 412: the server is in another run than the one the request named
    /// ([`ExpectedRun`]): it restarted, or was rolled back under
    /// a connection that never closed. It did nothing with the request.
    /// The next connection's `hello` tells which.
    #[error("the server is in another run than this device expects (412)")]
    RunChanged,
    /// Any other non-2xx status.
    #[error("unexpected HTTP status {0}")]
    BadStatus(u16),
    /// A 2xx response whose body or headers could not be understood.
    #[error("invalid response: {0}")]
    Decode(String),
    /// The stored identity cannot be used for TLS (bad PEM, key mismatch).
    #[error("the device identity is unusable: {0}")]
    BadIdentity(String),
}

impl TransportError {
    /// Why a side request (a workdir read, a listing) fails at once while
    /// the link is down, unpaired, suspended or rejected: in the engine and,
    /// for a workdir read the model does not send, in the model.
    pub fn not_connected() -> TransportError {
        TransportError::Unreachable("not connected".into())
    }

    /// Worth retrying with backoff (D7): the link, not the device, failed.
    /// 5xx statuses count; other statuses and decode errors do not.
    pub fn is_retryable(&self) -> bool {
        match self {
            TransportError::Unreachable(_)
            | TransportError::Tls(_)
            | TransportError::Timeout
            | TransportError::Io(_)
            | TransportError::RunChanged => true,
            TransportError::BadStatus(status) => *status >= 500,
            TransportError::Unauthorized
            | TransportError::Revoked
            | TransportError::UntrustedServer(_)
            | TransportError::ServerNameMismatch(_)
            | TransportError::ProtocolMismatch { .. }
            | TransportError::NotFound
            | TransportError::RangeNotSatisfiable { .. }
            | TransportError::Decode(_)
            | TransportError::BadIdentity(_) => false,
        }
    }

    /// What this error does to the link, decided from its kind alone: a
    /// rejection stops it until the user acts; anything else is a failure
    /// it retries, shown with the countdown.
    pub fn link_verdict(&self) -> Result<LinkFailure, LinkRejection> {
        match self {
            TransportError::Unauthorized | TransportError::Revoked => Err(LinkRejection::Revoked),
            TransportError::UntrustedServer(_) => Err(LinkRejection::ServerChanged),
            TransportError::ServerNameMismatch(_) => Err(LinkRejection::NameMismatch),
            TransportError::BadIdentity(_) => Err(LinkRejection::BadIdentity),
            TransportError::ProtocolMismatch { client, server } => {
                Err(LinkRejection::ProtocolMismatch {
                    client: *client,
                    server: *server,
                })
            }
            TransportError::Unreachable(_) => Ok(LinkFailure::Unreachable),
            TransportError::Tls(_) => Ok(LinkFailure::Handshake),
            TransportError::Timeout => Ok(LinkFailure::TimedOut),
            TransportError::Io(_) => Ok(LinkFailure::ConnectionLost),
            TransportError::RunChanged => Ok(LinkFailure::ServerRestarted),
            TransportError::NotFound => Ok(LinkFailure::ServerError(404)),
            TransportError::RangeNotSatisfiable { .. } => Ok(LinkFailure::ServerError(416)),
            TransportError::BadStatus(status) => Ok(LinkFailure::ServerError(*status)),
            TransportError::Decode(_) => Ok(LinkFailure::BadResponse),
        }
    }

    /// The server refused this one command for good, so the outbox gives
    /// up on it rather than resend it ahead of every later one: a 4xx that
    /// is about the request (not the device, 401/403, nor the endpoint,
    /// 404; 408 and 429 only ask to come back later). An unreadable
    /// response is not a refusal: the server may have taken the command,
    /// and failing it would invite the user to send it twice. A
    /// [`CommandResult`] rejection is an answer, not an error, and never
    /// gets here.
    pub fn refuses_command(&self) -> bool {
        match self {
            TransportError::BadStatus(status) => {
                (400..500).contains(status) && !matches!(status, 408 | 429)
            }
            _ => false,
        }
    }

    /// The server answered with an error of its own (5xx): it is up, and
    /// the request reached something that could not handle it. Unlike a
    /// timeout or a broken connection, this is a definitive answer, so the
    /// outbox counts it against the command
    /// ([`MAX_SERVER_ERRORS`](crate::MAX_SERVER_ERRORS)).
    pub fn is_server_error(&self) -> bool {
        matches!(self, TransportError::BadStatus(status) if (500..600).contains(status))
    }

    /// This one request failed, which says nothing yet about the link: it
    /// timed out ([`Timeout`](Self::Timeout): for a command, its upload
    /// stalled or its reply never came), its connection broke, or the
    /// server gave up waiting for its body (408). Each request has a
    /// connection of its own, so the others, the long-poll among them, may
    /// be fine; if the link is down, they fail too. Unlike a server error,
    /// it is no answer: the outbox resends without counting it against
    /// the command.
    pub fn failed_request(&self) -> bool {
        matches!(
            self,
            TransportError::Timeout | TransportError::Io(_) | TransportError::BadStatus(408)
        )
    }

    /// No retry can succeed: the link becomes
    /// [`Link::Rejected`](crate::Link::Rejected) until the user acts
    /// ([`link_verdict`](Self::link_verdict)).
    pub fn rejection(&self) -> Option<LinkRejection> {
        self.link_verdict().err()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_errors_for_the_link() {
        assert!(TransportError::Timeout.is_retryable());
        assert!(TransportError::BadStatus(503).is_retryable());
        assert!(!TransportError::BadStatus(400).is_retryable());
        assert_eq!(
            TransportError::Revoked.rejection(),
            Some(LinkRejection::Revoked)
        );
        assert_eq!(
            TransportError::Unauthorized.rejection(),
            Some(LinkRejection::Revoked)
        );
        assert_eq!(
            TransportError::ProtocolMismatch {
                client: 1,
                server: 2
            }
            .rejection(),
            Some(LinkRejection::ProtocolMismatch {
                client: 1,
                server: 2
            })
        );
        assert_eq!(TransportError::Io("x".into()).rejection(), None);
        assert!(TransportError::BadStatus(400).refuses_command());
        assert!(TransportError::BadStatus(413).refuses_command());
        assert!(!TransportError::Decode("x".into()).refuses_command());
        assert!(!TransportError::BadStatus(429).refuses_command());
        assert!(!TransportError::BadStatus(500).refuses_command());
        assert!(!TransportError::NotFound.refuses_command());
        assert!(!TransportError::Revoked.refuses_command());
        assert!(!TransportError::Timeout.refuses_command());
        // Another run: the connection ends and its `hello` decides; the
        // command was not refused, nor the device.
        assert!(TransportError::RunChanged.is_retryable());
        assert!(!TransportError::RunChanged.refuses_command());
        assert!(!TransportError::RunChanged.is_server_error());
        assert_eq!(TransportError::RunChanged.rejection(), None);
        assert!(TransportError::BadStatus(500).is_server_error());
        assert!(TransportError::BadStatus(503).is_server_error());
        assert!(!TransportError::BadStatus(429).is_server_error());
        assert!(!TransportError::Timeout.is_server_error());
        assert!(!TransportError::Io("x".into()).is_server_error());
    }

    /// An identity fault is a rejection from its kind alone; a handshake
    /// that failed otherwise, and a restarted server, stay retryable and
    /// say why.
    #[test]
    fn identity_faults_reject_and_transient_failures_say_why() {
        let rejected = [
            (
                TransportError::UntrustedServer("x".into()),
                LinkRejection::ServerChanged,
            ),
            (
                TransportError::ServerNameMismatch("x".into()),
                LinkRejection::NameMismatch,
            ),
            (
                TransportError::BadIdentity("x".into()),
                LinkRejection::BadIdentity,
            ),
        ];
        for (error, rejection) in rejected {
            assert!(!error.is_retryable(), "{error:?}");
            assert_eq!(error.link_verdict(), Err(rejection), "{error:?}");
            assert!(rejection.needs_repair(), "{rejection:?}");
        }
        let retried = [
            (TransportError::Tls("x".into()), LinkFailure::Handshake),
            (TransportError::RunChanged, LinkFailure::ServerRestarted),
            (
                TransportError::Unreachable("x".into()),
                LinkFailure::Unreachable,
            ),
            (TransportError::Timeout, LinkFailure::TimedOut),
            (TransportError::Io("x".into()), LinkFailure::ConnectionLost),
            (
                TransportError::BadStatus(503),
                LinkFailure::ServerError(503),
            ),
        ];
        for (error, failure) in retried {
            assert_eq!(error.link_verdict(), Ok(failure), "{error:?}");
        }
        assert!(LinkRejection::ServerChanged.can_retry());
        assert!(LinkRejection::NameMismatch.can_retry());
        assert!(!LinkRejection::BadIdentity.can_retry());
        assert!(!LinkRejection::Revoked.can_retry());
        assert!(
            !LinkRejection::ProtocolMismatch {
                client: 1,
                server: 2
            }
            .needs_repair()
        );
    }
}

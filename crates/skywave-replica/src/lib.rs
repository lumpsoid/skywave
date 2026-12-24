//! Skywave client core: all client logic lives here; heads only render.
//!
//! Heads use [`Core::open`], [`Core::dispatch`] with an [`Action`], and
//! read the core again when [`Core::changes`] moved (architecture.md "Client core"). They
//! depend on this crate only, never on `skywave-proto`. The core runs
//! nothing: the head starts the sync engine (`skywave-sync`), which pairs,
//! pulls the log, drains the outbox and reconnects, from what the core opened
//! with, and runs the [`SyncInbox`] that writes what it reports.
//!
//! Everything a consumer uses is re-exported here; the modules are private.
//!
//! - What heads render: [`SessionView`], [`Screen`] and the other views,
//!   and the [`Action`]s they dispatch.
//! - [`Request`] and [`EngineStart`]: what the core asks of the sync engine
//!   and what an engine starts from; [`SyncInbox`] writes what it reports.
//! - The value types the replica and the pages share ([`SessionSummary`],
//!   [`Settings`], [`ServerAddress`], ...).
//! - The local replica (SQLite) — events, session projection, outbox,
//!   cursor, blobs, settings — over the one connection, [`Db`].
//! - `fakes` (a feature, for the tests of crates above): `Seam`, which
//!   plays the engine and the owner against a detached core
//!   (`Core::open_detached`), the `Store` behind the model, and fake
//!   servers.
//! - [`engine`]: the pure rules, such as the fold from events to session
//!   summaries, when the link connects again, and what a failed send or an
//!   upload's answer means.
//! - The device's pairing — its credentials behind [`Identity`] and the
//!   server's addresses — as one stored record ([`Pairing`]).
//! - The [`Transport`] trait to the server and its typed errors, and the
//!   [`Connector`] a head opens the core with; `skywave-replica-https`
//!   implements both.
//! - Blob files ([`blob_dir`]): the engine downloads them by the
//!   [`BlobPolicy`], apart from event sync.
//! - Reads of a session's workdir ([`WorkdirAsk`]) and the answers the
//!   replica keeps ([`WorkdirAnswer`]).
//! - [`engine::search`]: what a search of the open session's timeline matches.
//! - Pairing codes, fingerprints and URIs ([`parse_pair_uri`]), and what an
//!   attempt to pair came to ([`Paired`], [`PairError`]).

mod action;
mod attachment;
mod blobs;
mod client;
mod completion;
mod conversations;
pub mod engine;
#[cfg(feature = "fakes")]
mod fakes;
mod identity;
mod limits;
mod lines;
mod lock;
mod login;
mod model;
mod pairing;
mod seam;
mod session_search;
mod shell_history;
mod snippets;
mod state_machine;
mod storage;
mod store;
mod sync_inbox;
mod sync_messages;
mod transcription;
mod transport;
mod view;
mod workdir;

pub use action::{Action, Route};
pub use attachment::{
    AttachSource, Attached, attach, attachment_dir, attachment_path, store_attachment_file,
};
pub use blobs::{blob_dir, part_path, read_head, remove_blob_files, searched_text};
pub use client::{Core, CoreError, StillInUse};
pub use completion::Completer;
pub use conversations::Conversations;
pub use engine::backoff::Backoff;
pub use engine::downloads::{BlobFacts, BlobQueueChange};
pub use engine::link::WALL_CHECK;
pub use engine::outbox::MAX_SERVER_ERRORS;
pub use engine::search::Query;
#[cfg(feature = "fakes")]
pub use fakes::{LinkEndpoints, LinkOnly, NoTransport, Offline};
pub use identity::{
    DeviceKey, Identity, IdentityError, PairedCredentials, Pairing, cert_fingerprint,
};
pub use lines::LineIndex;
pub use lock::LockError;
pub use login::LoginCode;
pub use model::{
    AddressError, ApprovalsElsewhere, AttachedFile, AttachedImage, AttachmentRefusal, BlobFate,
    BlobLease, BlobPolicy, BlobRecord, BlobRefusal, BlobStatus, ComposerMode, ContextFill,
    CropSource, DEFAULT_PORT, Draft, LinkFacts, OutboxEntry, OutboxFile, OutboxStatus, PendingCrop,
    ReadMark, SafetyRule, ServerAddress, ServerAddresses, ServerFacts, SessionSummary,
    SessionUsage, Settings, Snippet, SnippetId, TurnRecord, WorktreeSession,
};
pub use pairing::{PairCode, PairError, PairUri, Paired, parse_fingerprint, parse_pair_uri};
#[cfg(feature = "fakes")]
pub use seam::Seam;
pub use seam::{Ask, EngineStart, LinkServer, OwnerRequest, Request};
pub use session_search::{SearchStep, SessionSearch};
pub use skywave_proto::PROTOCOL_VERSION;
pub use skywave_proto::{
    CaptureFormat, ContentHash, Fingerprint, ImageType, ScreenAction, ScreenDevice, ScreenImage,
    ScreenKey, ScreenOutcome, ScreenShot,
};
pub use storage::Storage;
#[cfg(feature = "fakes")]
pub use store::{Applied, LogCheck, Store};
pub use store::{DB_FILE, Db, DeviceScan, DeviceScanStep, Reclaim, SCHEMA_VERSION, StoreError};
pub use sync_inbox::SyncInbox;
pub use sync_messages::{
    BlobAnswer, BlobAsk, ConnectionId, LinkOrder, LinkReport, OpenedBlob, PageAnswer, SendOutcome,
    SyncReport,
};
pub use transcription::{TRANSCRIBE_TIMEOUT, discard_recording};
pub use transport::{
    BlobBody, BlobDownload, BoxFuture, CONVERSATIONS_TIMEOUT, Connector, DIRS_TIMEOUT, ExpectedRun,
    LOGIN_TIMEOUT, RECLAIM_TIMEOUT, STORAGE_TIMEOUT, StagedUpload, Transport, TransportError,
    USAGE_LIMITS_TIMEOUT, UploadFile, WORKTREES_TIMEOUT,
};
pub use view::TranscriptionState;
pub use view::{
    AgentSetting, AgentView, AgentWork, Answer, AppCapture, AppScreenView, ApprovalId,
    ApprovalPrompt, ApprovalStatus, ApprovalsView, Asks, Attention, BackgroundTask, BlobChange,
    BlobCommand, BlobId, BlobPending, BlobState, BlobView, BodyFormat, BodyView, CallId, Candidate,
    CandidateSource, CommandId, CompactionOutcome, CompactionTrigger, Completion, CompletionStatus,
    ContextId, ContextView, ConversationItem, ConversationPicker, ConversationsStatus,
    ConversationsUnavailable, CropContent, CropView, Decision, Delivery, DeviceId, DeviceRef,
    Effort, Entry, ErrorInfo, FailReason, FeedbackSent, FullView, IdleAlert, ImportOutcome,
    ImportedEntry, Link, LinkFailure, LinkRejection, ListKind, MessageImage, ModelChoice, Outgoing,
    PairedInfo, PairedLink, PairingStatus, PairingView, Pause, PendingApprovalRef, PendingChange,
    PendingSafetyRule, PendingSession, PermissionMode, PushState, QUESTION_TOOL, Question,
    QuestionAnswer, QuestionOption, QuestionPrompt, Refusal, RejectReason, RuleScope,
    RuleSuggestion, RunWhen, SHELL_ALERT_AFTER, SafetyFeedbackView, SafetyJudgment, SafetyRuleView,
    Schedule, ScheduleId, Screen, ScreenRequest, ScreenRequestState, Seq, SessionId,
    SessionListView, SessionRef, SessionRow, SessionState, SessionView, SettingChange,
    SettingsView, ShellAlert, ShellEnd, ShellRun, ShellRunState, ShellView, SubagentHeader,
    SubagentStatus, SubagentUsage, TaskId, TaskKind, TimelineItem, ToolApproval, ToolKind,
    ToolOutcome, ToolView, TurnUsage, UsageSession, UsageView, WaitingApproval, WorkdirBody,
    WorkdirDownload, WorkdirFetch, WorkdirPane, WorkdirPush, WorkdirView,
};
pub use view::{
    BlobStorage, BlobUse, DeviceSessionStorage, DeviceStatus, DeviceStorage, LineSpan,
    SessionStorage, ShellRunStorage, StorageReport, StorageSession, StorageStatus,
    StorageUnavailable, StorageView,
};
pub use view::{
    ChangeSet, ChangedFile, ChangesResult, DiffBody, DirEntry, EntryKind, FileBody, FileChange,
    FileResult, LinkTarget, ListResult,
};
pub use view::{
    DraftAttachments, LimitSeverity, LimitWindow, SessionAskView, SessionComposerView,
    SessionContextsView, SessionFrameView, SessionInfoView, SessionNowView, SessionScopeView,
    SessionSettingsView, SessionTimelineView, StepView, UsageLimit, UsageLimitsResult,
    UsageLimitsStatus, UsageLimitsUnavailable, UsageLimitsView,
};
pub use view::{LoginCodeRefused, LoginFlowView, LoginNoAnswer, LoginOutcome, LoginView};
pub use workdir::{
    PUSH_MAX_BYTES, PushOutcome, WORKDIR_TIMEOUT, WORKDIR_WRITE_TIMEOUT, WorkdirAnswer, WorkdirAsk,
};

//! Skywave client core: all client logic lives here; heads only render.
//!
//! Heads use [`Core::open`], [`Core::dispatch`] with an [`Action`], and
//! [`Core::subscribe`] to receive [`ViewState`] snapshots (architecture.md "Client core"). They
//! depend on this crate only, never on `skywave-proto`. `Core::open` also
//! starts the sync engine ([`EngineConfig`]), which pairs, pulls the log,
//! drains the outbox and reconnects; heads that background call
//! [`Core::suspend`] and [`Core::resume`]. A head with a thread that owns
//! the replica opens the core with [`Core::open_with_reports`] and runs the
//! [`SyncInbox`] there.
//!
//! - [`view`]: the snapshot types heads render.
//! - [`action`]: the user intents heads dispatch.
//! - [`seam`]: the engine-side API for transport, sync and blob downloads.
//! - [`model`]: the value types the replica and the pages share.
//! - [`store`]: the local replica (SQLite) — events, session projection,
//!   outbox, cursor, blobs, settings — over the one connection, [`Db`].
//! - [`engine`]: the pure rules, such as the fold from events to session
//!   summaries, when the link connects again, and what a failed send or an
//!   upload's answer means.
//! - [`identity`]: the device's pairing — its credentials behind
//!   [`Identity`] and the server's addresses — as one stored record.
//! - [`transport`]: the [`Transport`] trait to the server and its typed
//!   errors; [`HttpsTransport`] is the mTLS implementation.
//! - blob downloads ([`blob_dir`]) follow the [`BlobPolicy`] apart from
//!   event sync.
//! - [`workdir`]: reads of a session's workdir and the answers the replica
//!   keeps.
//! - [`search`]: what a search of the open session's timeline matches.
//! - [`pairing`]: the pairing client, plus code, fingerprint and pairing
//!   URI parsing for heads.

pub mod action;
pub mod attachment;
mod blobs;
mod client;
mod completion;
mod conversations;
mod encoding;
pub mod engine;
mod https;
pub mod identity;
mod jitter;
mod limits;
mod lines;
pub mod lock;
mod login;
pub mod model;
pub mod pairing;
pub mod seam;
pub mod search;
mod shell_history;
mod snippets;
mod state_machine;
mod storage;
pub mod store;
mod sync;
mod sync_inbox;
mod sync_messages;
mod tls;
pub mod transcription;
pub mod transport;
pub mod view;
pub mod workdir;
mod worktrees;

pub use action::{Action, Route};
pub use blobs::{blob_dir, read_head};
pub use client::{Core, CoreError, ShutdownError, SubscriptionId};
pub use engine::backoff::Backoff;
pub use engine::downloads::{BlobFacts, BlobQueueChange};
pub use engine::link::WALL_CHECK;
pub use engine::outbox::MAX_SERVER_ERRORS;
pub use https::{HttpsTransport, TransportConfig};
pub use identity::{DeviceKey, Identity, IdentityError, PairedCredentials, Pairing};
pub use jitter::Jitter;
pub use lines::LineIndex;
pub use lock::LockError;
pub use login::LoginCode;
pub use model::{
    AddressError, AttachmentRefusal, BlobFate, BlobLease, BlobPolicy, BlobRecord, BlobRefusal,
    BlobStatus, ComposerMode, ContextFill, CropSource, DEFAULT_PORT, Draft, OutboxEntry,
    OutboxFile, OutboxStatus, PendingCrop, ReadMark, SafetyRule, ServerAddress, ServerAddresses,
    ServerFacts, SessionSummary, SessionUsage, Settings, Snippet, SnippetId, TurnRecord,
};
pub use pairing::{PairError, PairUri, Paired, normalize_code, pair, parse_pair_uri};
pub use seam::{LinkServer, Request, Seam};
pub use search::Query;
pub use skywave_proto::PROTOCOL_VERSION;
pub use skywave_proto::{
    CaptureFormat, ContentHash, Fingerprint, ImageType, ScreenAction, ScreenDevice, ScreenImage,
    ScreenKey, ScreenOutcome, ScreenShot,
};
pub use store::{Applied, Db, LogCheck, Snapshot, Store, StoreError};
pub use sync::{
    CONVERSATIONS_TIMEOUT, Connector, DEFAULT_WAIT_SECS, EngineConfig, LOGIN_TIMEOUT,
    RECLAIM_TIMEOUT, STORAGE_TIMEOUT, USAGE_LIMITS_TIMEOUT, WORKTREES_TIMEOUT, WallClock,
    default_device_name,
};
pub use sync_inbox::SyncInbox;
pub use sync_messages::{
    BlobAnswer, BlobAsk, ConnectionId, LinkOrder, LinkReport, OpenedBlob, PageAnswer, SendOutcome,
    SyncReport,
};
pub use transport::{
    BlobBody, BlobDownload, BoxFuture, ExpectedRun, StagedUpload, Transport, TransportError,
    UploadFile,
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
    Schedule, ScheduleId, Screen, ScreenRequest, ScreenRequestState, Seq, ServerAddressesView,
    SessionId, SessionListView, SessionRef, SessionRow, SessionState, SessionView, SettingChange,
    SettingsView, ShellAlert, ShellEnd, ShellRun, ShellRunState, ShellView, SubagentHeader,
    SubagentStatus, SubagentUsage, TaskId, TaskKind, TimelineItem, ToolApproval, ToolKind,
    ToolOutcome, ToolView, TurnUsage, UsageSession, UsageView, ViewState, WaitingApproval,
    WorkdirBody, WorkdirDownload, WorkdirFetch, WorkdirPane, WorkdirPush, WorkdirView,
};
pub use view::{
    BlobStorage, BlobUse, DeviceSessionStorage, DeviceStorage, LineSpan, SessionStorage,
    ShellRunStorage, StorageReport, StorageSession, StorageStatus, StorageUnavailable, StorageView,
};
pub use view::{
    ChangeSet, ChangedFile, ChangesResult, DiffBody, DirEntry, EntryKind, FileBody, FileChange,
    FileResult, LinkTarget, ListResult,
};
pub use view::{
    LimitSeverity, LimitWindow, SessionInfoView, UsageLimit, UsageLimitsResult, UsageLimitsStatus,
    UsageLimitsUnavailable, UsageLimitsView,
};
pub use view::{LoginCodeRefused, LoginFlowView, LoginNoAnswer, LoginOutcome, LoginView};
pub use view::{SearchScope, SearchView};
pub use view::{WorktreeSession, WorktreesStatus, WorktreesUnavailable, WorktreesView};

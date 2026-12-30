//! Skywave's replica: the device's copy of the server's log and its outbox,
//! their storage and their pure rules. What a screen shows is decided above
//! it, in `skywave-present` and the GUI's `skywave-pages`.
//!
//! Heads open it with [`Core::open`], change it through `Core`'s methods or
//! [`Core::dispatch`] with an [`Action`], and read it again when
//! [`Core::changes`] moved (architecture.md "Client core"). The core runs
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
//! - The pure rules the sync engine runs: when the link connects again
//!   ([`Reconnect`]), what a failed send ([`Resends`]) or an upload's answer
//!   ([`Uploaded`]) means, which blob downloads next ([`BlobQueue`]).
//!   Their names say what they are about (`Blob…`, `Link…`, `Send…`), as the
//!   root is their one namespace.
//! - The device's pairing — its credentials behind [`Identity`] and the
//!   server's addresses — as one stored record ([`Pairing`]).
//! - The [`Transport`] trait to the server and its typed errors, and the
//!   [`Connector`] a head opens the core with; `skywave-replica-https`
//!   implements both.
//! - Blob files ([`blob_dir`]): the engine downloads them by the
//!   [`BlobPolicy`], apart from event sync.
//! - Reads of a session's workdir ([`WorkdirAsk`]) and the answers the
//!   replica keeps ([`WorkdirAnswer`]).
//! - What a search of the open session's timeline matches
//!   ([`find_in_timeline`]) and of every session ([`SessionSearch`]).
//! - Pairing codes, fingerprints and URIs ([`parse_pair_uri`]), and what an
//!   attempt to pair came to ([`Paired`], [`PairError`]).

mod action;
mod attachment;
mod blobs;
mod client;
mod completion;
mod conversations;
mod engine;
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
pub use engine::downloads::{
    BlobAfterFailure, BlobBackingOff, BlobFacts, BlobFetchError, BlobLetGo, BlobQueue,
    BlobQueueChange, BlobSlot, BlobStart, BlobTries, QueuedBlob, blob_body_start, blob_resume_from,
    check_blob_fits,
};
pub use engine::link::{
    LinkEnded, LinkError, LinkNext, LinkWait, Reconnect, WALL_CHECK, synced_link,
};
pub use engine::outbox::{MAX_SERVER_ERRORS, Resends, SendAfterFailure};
pub use engine::search::{
    BlobLine, BlobText, HitKind, ItemHit, Query, SEARCH_HEAD_BYTES, SEARCH_HITS_MAX,
    SEARCH_STEP_HEAD_BYTES, SessionHit, SessionsFound, TimelineFound, TimelineHit, entry_blobs,
    find_in_timeline,
};
pub use engine::staging::{DraftStaging, DraftStep, MessagePosting, MessageStaged};
pub use engine::transcription::{TranscribeStep, Transcription};
pub use engine::upload::{
    AfterPut, AfterWrite, FileSend, FileWrite, ImageStaging, UploadRefusal, UploadResume, Uploaded,
    check_upload_size,
};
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
    BlobLease, BlobPolicy, BlobRecord, BlobRefusal, BlobStatus, ChangeCount, ChangedSince,
    ComposerMode, ContextFill, CropSource, DEFAULT_PORT, Draft, LinkFacts, LocalBlob, OutboxEntry,
    OutboxFile, OutboxStatus, PendingCrop, ReadMark, SafetyRule, ServerAddress, ServerAddresses,
    ServerFacts, SessionSummary, SessionUsage, Settings, Snippet, SnippetId, TurnRecord,
    WorktreeSession,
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
pub use store::{
    DB_FILE, Db, DeviceScan, DeviceScanStep, Purge, Reclaim, SCHEMA_VERSION, StoreError,
};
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

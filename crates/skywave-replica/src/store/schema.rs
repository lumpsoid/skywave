//! Every table and column name of the replica's database. SQL names them
//! through these, captured by `format!`, never as bare literals.
//!
//! A released migration must go on naming a table or column as it was then,
//! so the value of a const never changes. To rename a table or column, append
//! the migration that renames it and add a const for the new name.
//!
//! A column name several tables share is one const: it stands for the name,
//! not for one table's column. The names inside the stored JSON
//! (`'$.kind.type'`) are the wire's, not columns.

// ---- tables, in the order the migrations create them ----

pub const EVENTS: &str = "events";
pub const SESSIONS: &str = "sessions";
pub const CURSOR: &str = "cursor";
pub const OUTBOX: &str = "outbox";
pub const BLOBS: &str = "blobs";
pub const SETTINGS: &str = "settings";
pub const DRAFTS: &str = "drafts";
pub const READ_MARKS: &str = "read_marks";
pub const DELETED_SESSIONS: &str = "deleted_sessions";
pub const ALERTED_APPROVALS: &str = "alerted_approvals";
pub const DEVICES: &str = "devices";
pub const OFFERED_MODELS: &str = "offered_models";
pub const SNIPPETS: &str = "snippets";
pub const COMPOSER_MODES: &str = "composer_modes";
/// Only while a migration rebuilds [`DRAFTS`].
pub const DRAFTS_BY_MODE: &str = "drafts_by_mode";
pub const TURNS: &str = "turns";
pub const WORKDIR_SNAPSHOTS: &str = "workdir_snapshots";
pub const WORKDIR_BLOB_REFS: &str = "workdir_blob_refs";
pub const PROTOCOL_STAMP: &str = "protocol_stamp";
pub const SERVER_LOG: &str = "server_log";
pub const BLOB_HASHES: &str = "blob_hashes";
pub const BLOB_FATES: &str = "blob_fates";
pub const BLOB_FAILURES: &str = "blob_failures";
pub const USAGE_LIMITS: &str = "usage_limits";
pub const SERVER_FACTS: &str = "server_facts";
pub const ATTACHMENTS: &str = "attachments";
pub const DRAFT_ATTACHMENTS: &str = "draft_attachments";
/// Only while a migration rebuilds [`WORKDIR_SNAPSHOTS`].
pub const WORKDIR_SNAPSHOTS_WITH_LOG: &str = "workdir_snapshots_with_log";
/// Only while a migration rebuilds [`WORKDIR_SNAPSHOTS`].
pub const WORKDIR_SNAPSHOTS_WITH_DOWNLOAD: &str = "workdir_snapshots_with_download";
pub const DRAFT_FILES: &str = "draft_files";
pub const OUTBOX_FILES: &str = "outbox_files";
pub const SAFETY_RULES: &str = "safety_rules";

// ---- columns, under the first table to have one of the name ----

// events
pub const SEQ: &str = "seq";
pub const SESSION_ID: &str = "session_id";
pub const EVENT: &str = "event";

// sessions
pub const ID: &str = "id";
pub const WORKDIR: &str = "workdir";
pub const STATE: &str = "state";
pub const PENDING_APPROVALS: &str = "pending_approvals";
pub const LAST_ACTIVITY: &str = "last_activity";
pub const LAST_SEQ: &str = "last_seq";
pub const STOPPED: &str = "stopped";
pub const NOTABLE: &str = "notable";
pub const NAME: &str = "name";
pub const FIRST_PROMPT: &str = "first_prompt";
pub const ARCHIVED: &str = "archived";
pub const USAGE: &str = "usage";
pub const AGENT: &str = "agent";
pub const CONTEXT: &str = "context";
pub const WORK: &str = "work";
pub const IMPORTING: &str = "importing";
pub const ADOPTED: &str = "adopted";
pub const LAST_MESSAGE_SEQ: &str = "last_message_seq";
pub const WORKTREE: &str = "worktree";
pub const WORKTREE_REMOVED: &str = "worktree_removed";
pub const SAFETY_CHECK: &str = "safety_check";

// outbox
pub const POSITION: &str = "position";
pub const COMMAND_ID: &str = "command_id";
pub const COMMAND: &str = "command";
pub const SENDING: &str = "sending";
pub const RESULT: &str = "result";
pub const TRIES: &str = "tries";
pub const FIRST_SENT_AT: &str = "first_sent_at";
pub const ANSWERED_AT: &str = "answered_at";

// blobs
pub const SIZE: &str = "size";
pub const GOT: &str = "got";
pub const PATH: &str = "path";

// settings
pub const KEY: &str = "key";
pub const VALUE: &str = "value";

// drafts
pub const TEXT: &str = "text";
/// Where the cursor stands in a draft; [`CURSOR`] is a table.
pub const DRAFT_CURSOR: &str = "cursor";
/// An SQL keyword: quote it.
pub const WHEN: &str = "when";

// deleted_sessions
pub const AT: &str = "at";

// offered_models
pub const MODELS: &str = "models";

// snippets
pub const USED: &str = "used";
pub const KIND: &str = "kind";

// composer_modes
pub const MODE: &str = "mode";

// workdir_blob_refs
pub const BLOB_ID: &str = "blob_id";

// protocol_stamp
pub const VERSION: &str = "version";

// server_log
pub const LOG_ID: &str = "log_id";
pub const RUN_ID: &str = "run_id";

// blob_hashes
pub const SHA256: &str = "sha256";

// blob_fates
pub const FATE: &str = "fate";

// blob_failures
pub const REASON: &str = "reason";

// server_facts
pub const SHELL_ENABLED: &str = "shell_enabled";
pub const BYPASS_ALLOWED: &str = "bypass_allowed";
pub const LOGIN_EXPIRES: &str = "login_expires";
pub const AGENT_LOGIN_OFFERED: &str = "agent_login_offered";
pub const AGENT_LOGGED_OUT: &str = "agent_logged_out";
pub const SCREEN_ENABLED: &str = "screen_enabled";
pub const TRANSCRIBE_OFFERED: &str = "transcribe_offered";

// attachments
pub const MEDIA_TYPE: &str = "media_type";
pub const WIDTH: &str = "width";
pub const HEIGHT: &str = "height";
pub const CREATED_AT: &str = "created_at";

// draft_files
pub const REPLACE: &str = "replace";

// outbox_files
pub const EXISTING: &str = "existing";

// safety_rules
pub const WORDS: &str = "words";
pub const ACTIVE: &str = "active";

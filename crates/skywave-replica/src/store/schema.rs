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

pub(crate) const EVENTS: &str = "events";
pub(crate) const SESSIONS: &str = "sessions";
pub(crate) const CURSOR: &str = "cursor";
pub(crate) const OUTBOX: &str = "outbox";
pub(crate) const BLOBS: &str = "blobs";
pub(crate) const SETTINGS: &str = "settings";
pub(crate) const DRAFTS: &str = "drafts";
pub(crate) const READ_MARKS: &str = "read_marks";
pub(crate) const DELETED_SESSIONS: &str = "deleted_sessions";
pub(crate) const ALERTED_APPROVALS: &str = "alerted_approvals";
pub(crate) const DEVICES: &str = "devices";
pub(crate) const OFFERED_MODELS: &str = "offered_models";
pub(crate) const SNIPPETS: &str = "snippets";
pub(crate) const COMPOSER_MODES: &str = "composer_modes";
/// Only while a migration rebuilds [`DRAFTS`].
pub(crate) const DRAFTS_BY_MODE: &str = "drafts_by_mode";
pub(crate) const TURNS: &str = "turns";
pub(crate) const WORKDIR_SNAPSHOTS: &str = "workdir_snapshots";
pub(crate) const WORKDIR_BLOB_REFS: &str = "workdir_blob_refs";
pub(crate) const PROTOCOL_STAMP: &str = "protocol_stamp";
pub(crate) const SERVER_LOG: &str = "server_log";
pub(crate) const BLOB_HASHES: &str = "blob_hashes";
pub(crate) const BLOB_FATES: &str = "blob_fates";
pub(crate) const BLOB_FAILURES: &str = "blob_failures";
pub(crate) const USAGE_LIMITS: &str = "usage_limits";
pub(crate) const SERVER_FACTS: &str = "server_facts";
pub(crate) const ATTACHMENTS: &str = "attachments";
pub(crate) const DRAFT_ATTACHMENTS: &str = "draft_attachments";
/// Only while a migration rebuilds [`WORKDIR_SNAPSHOTS`].
pub(crate) const WORKDIR_SNAPSHOTS_WITH_LOG: &str = "workdir_snapshots_with_log";
/// Only while a migration rebuilds [`WORKDIR_SNAPSHOTS`].
pub(crate) const WORKDIR_SNAPSHOTS_WITH_DOWNLOAD: &str = "workdir_snapshots_with_download";
pub(crate) const DRAFT_FILES: &str = "draft_files";
pub(crate) const OUTBOX_FILES: &str = "outbox_files";
pub(crate) const SAFETY_RULES: &str = "safety_rules";
pub(crate) const SHELL_COMMANDS: &str = "shell_commands";

// ---- indexes a query names ----

/// The blobs with more to say than that they are not downloaded
/// ([`Store::local_blobs`](crate::Store::local_blobs)).
pub(crate) const LOCAL_BLOBS: &str = "local_blobs";

// ---- columns, under the first table to have one of the name ----

// events
pub(crate) const SEQ: &str = "seq";
pub(crate) const SESSION_ID: &str = "session_id";
pub(crate) const EVENT: &str = "event";

// sessions
pub(crate) const ID: &str = "id";
pub(crate) const WORKDIR: &str = "workdir";
pub(crate) const STATE: &str = "state";
pub(crate) const PENDING_APPROVALS: &str = "pending_approvals";
pub(crate) const LAST_ACTIVITY: &str = "last_activity";
pub(crate) const LAST_SEQ: &str = "last_seq";
pub(crate) const STOPPED: &str = "stopped";
pub(crate) const NOTABLE: &str = "notable";
pub(crate) const NAME: &str = "name";
pub(crate) const FIRST_PROMPT: &str = "first_prompt";
pub(crate) const ARCHIVED: &str = "archived";
pub(crate) const USAGE: &str = "usage";
pub(crate) const AGENT: &str = "agent";
pub(crate) const CONTEXT: &str = "context";
pub(crate) const WORK: &str = "work";
pub(crate) const IMPORTING: &str = "importing";
pub(crate) const ADOPTED: &str = "adopted";
pub(crate) const LAST_MESSAGE_SEQ: &str = "last_message_seq";
pub(crate) const WORKTREE: &str = "worktree";
pub(crate) const WORKTREE_REMOVED: &str = "worktree_removed";
pub(crate) const SAFETY_CHECK: &str = "safety_check";

// outbox
pub(crate) const POSITION: &str = "position";
pub(crate) const COMMAND_ID: &str = "command_id";
pub(crate) const COMMAND: &str = "command";
pub(crate) const SENDING: &str = "sending";
pub(crate) const RESULT: &str = "result";
pub(crate) const TRIES: &str = "tries";
pub(crate) const FIRST_SENT_AT: &str = "first_sent_at";
pub(crate) const ANSWERED_AT: &str = "answered_at";

// blobs
pub(crate) const SIZE: &str = "size";
pub(crate) const GOT: &str = "got";
pub(crate) const PATH: &str = "path";

// settings
pub(crate) const KEY: &str = "key";
pub(crate) const VALUE: &str = "value";

// drafts
pub(crate) const TEXT: &str = "text";
/// Where the cursor stands in a draft; [`CURSOR`] is a table.
pub(crate) const DRAFT_CURSOR: &str = "cursor";
/// An SQL keyword: quote it.
pub(crate) const WHEN: &str = "when";

// deleted_sessions
pub(crate) const AT: &str = "at";

// offered_models
pub(crate) const MODELS: &str = "models";

// snippets
pub(crate) const USED: &str = "used";
pub(crate) const KIND: &str = "kind";

// composer_modes
pub(crate) const MODE: &str = "mode";

// workdir_blob_refs
pub(crate) const BLOB_ID: &str = "blob_id";

// protocol_stamp
pub(crate) const VERSION: &str = "version";

// server_log
pub(crate) const LOG_ID: &str = "log_id";
pub(crate) const RUN_ID: &str = "run_id";

// blob_hashes
pub(crate) const SHA256: &str = "sha256";

// blob_fates
pub(crate) const FATE: &str = "fate";

// blob_failures
pub(crate) const REASON: &str = "reason";

// server_facts
pub(crate) const SHELL_ENABLED: &str = "shell_enabled";
pub(crate) const BYPASS_ALLOWED: &str = "bypass_allowed";
pub(crate) const LOGIN_EXPIRES: &str = "login_expires";
pub(crate) const AGENT_LOGIN_OFFERED: &str = "agent_login_offered";
pub(crate) const AGENT_LOGGED_OUT: &str = "agent_logged_out";
pub(crate) const SCREEN_ENABLED: &str = "screen_enabled";
pub(crate) const TRANSCRIBE_OFFERED: &str = "transcribe_offered";

// attachments
pub(crate) const MEDIA_TYPE: &str = "media_type";
pub(crate) const WIDTH: &str = "width";
pub(crate) const HEIGHT: &str = "height";
pub(crate) const CREATED_AT: &str = "created_at";

// draft_files
pub(crate) const REPLACE: &str = "replace";

// outbox_files
pub(crate) const EXISTING: &str = "existing";

// safety_rules
pub(crate) const WORDS: &str = "words";
pub(crate) const ACTIVE: &str = "active";

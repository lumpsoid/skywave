//! The replica's migrations: the schema's, by SQLite's `user_version`, then
//! the stored wire JSON's, by the protocol version stamped beside it (D43).
//! Both lists are append-only; a database from a newer build is refused.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use skywave_proto::{MIGRATED_SINCE, PROTOCOL_VERSION, SessionId};
use uuid::Uuid;

use super::schema::*;
use super::{KEY_OTHER_ADDRESSES, KEY_SERVER_ADDRESS, StoreError, put_setting_in, uuid_col};
use crate::model::ServerAddress;

/// One schema migration: SQL, or code for what SQL cannot express.
enum Migration {
    Sql(fn() -> String),
    Code(fn(&Transaction<'_>) -> Result<(), StoreError>),
}
use Migration::{Code, Sql};

/// Schema migrations; entry `i` moves the schema from version `i` to `i + 1`.
/// The schema version is SQLite's `user_version`.
const MIGRATIONS: &[Migration] = &[
    Sql(|| {
        format!(
            r#"
CREATE TABLE {EVENTS} (
    {SEQ} INTEGER PRIMARY KEY,
    {SESSION_ID} TEXT NOT NULL,
    {EVENT} TEXT NOT NULL
);
CREATE INDEX events_by_session ON {EVENTS} ({SESSION_ID}, {SEQ});

CREATE TABLE {SESSIONS} (
    {ID} TEXT PRIMARY KEY,
    {WORKDIR} TEXT,
    {STATE} TEXT NOT NULL,
    {PENDING_APPROVALS} TEXT NOT NULL,
    {LAST_ACTIVITY} TEXT NOT NULL,
    {LAST_SEQ} INTEGER NOT NULL
);

CREATE TABLE {CURSOR} (
    {ID} INTEGER PRIMARY KEY CHECK ({ID} = 0),
    {SEQ} INTEGER NOT NULL
);
INSERT INTO {CURSOR} ({ID}, {SEQ}) VALUES (0, 0);

CREATE TABLE {OUTBOX} (
    {POSITION} INTEGER PRIMARY KEY AUTOINCREMENT,
    {COMMAND_ID} TEXT NOT NULL UNIQUE,
    {COMMAND} TEXT NOT NULL,
    {SENDING} INTEGER NOT NULL DEFAULT 0,
    {RESULT} TEXT
);

CREATE TABLE {BLOBS} (
    {ID} TEXT PRIMARY KEY,
    {SIZE} INTEGER NOT NULL,
    {STATE} TEXT NOT NULL CHECK ({STATE} IN ('not_downloaded', 'downloading', 'available')),
    {GOT} INTEGER,
    {PATH} TEXT
);

CREATE TABLE {SETTINGS} (
    {KEY} TEXT PRIMARY KEY,
    {VALUE} TEXT NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::stopped`, backfilled from the stored log: a session is
-- stopped if its newest stop is newer than its newest message.
ALTER TABLE {SESSIONS} ADD COLUMN {STOPPED} INTEGER NOT NULL DEFAULT 0;
UPDATE {SESSIONS} SET {STOPPED} = 1 WHERE
    (SELECT MAX({SEQ}) FROM {EVENTS} WHERE {SESSION_ID} = {SESSIONS}.{ID}
        AND json_extract({EVENT}, '$.kind.type') = 'session_stopped')
    > COALESCE((SELECT MAX({SEQ}) FROM {EVENTS} WHERE {SESSION_ID} = {SESSIONS}.{ID}
        AND json_extract({EVENT}, '$.kind.type') = 'user_message'), 0);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- Delivery bookkeeping: how often a command was claimed for sending, when it
-- first was, and when the server answered. Any row that predates this may
-- already have gone out, so it counts as attempted.
ALTER TABLE {OUTBOX} ADD COLUMN {TRIES} INTEGER NOT NULL DEFAULT 0;
ALTER TABLE {OUTBOX} ADD COLUMN {FIRST_SENT_AT} TEXT;
ALTER TABLE {OUTBOX} ADD COLUMN {ANSWERED_AT} TEXT;
UPDATE {OUTBOX} SET {TRIES} = 1;
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- Unsent messages, one per session; `cursor` counts Unicode scalar values.
CREATE TABLE {DRAFTS} (
    {SESSION_ID} TEXT PRIMARY KEY,
    {TEXT} TEXT NOT NULL,
    {DRAFT_CURSOR} INTEGER NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::notable`, backfilled from the stored log with the kinds
-- `projection::is_notable` counts: agent messages, approval requests, errors.
-- It ran on rows from before subagent events: none has a `parent`, so every
-- agent message there is the main agent's and counts.
ALTER TABLE {SESSIONS} ADD COLUMN {NOTABLE} INTEGER NOT NULL DEFAULT 0;
UPDATE {SESSIONS} SET {NOTABLE} = (SELECT COUNT(*) FROM {EVENTS}
    WHERE {SESSION_ID} = {SESSIONS}.{ID}
        AND (json_extract({EVENT}, '$.kind.type') IN ('agent_message', 'approval_requested')
            OR json_extract({EVENT}, '$.kind.type') = 'session_state_changed'
                AND json_extract({EVENT}, '$.kind.state') = 'errored'));

-- How far this device has read each session (D5: never synced). Everything
-- stored before this counts as read, so an upgrade shows nothing as new.
CREATE TABLE {READ_MARKS} (
    {SESSION_ID} TEXT PRIMARY KEY,
    {SEQ} INTEGER NOT NULL,
    {NOTABLE} INTEGER NOT NULL
);
INSERT INTO {READ_MARKS} ({SESSION_ID}, {SEQ}, {NOTABLE}) SELECT {ID}, {LAST_SEQ}, {NOTABLE} FROM {SESSIONS};
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::name` and `first_prompt`. A replica from before this
-- holds no renames, so `name` starts empty; `first_prompt` is backfilled
-- like `projection::first_line` cuts it: the first line of the session's
-- earliest non-blank message, leading whitespace skipped, at most 200 chars.
ALTER TABLE {SESSIONS} ADD COLUMN {NAME} TEXT;
ALTER TABLE {SESSIONS} ADD COLUMN {FIRST_PROMPT} TEXT;
UPDATE {SESSIONS} SET {FIRST_PROMPT} = (
    SELECT substr(rtrim(substr(t, 1, instr(t || char(10), char(10)) - 1), char(32, 9, 13)), 1, 200)
    FROM (SELECT ltrim(json_extract({EVENT}, '$.kind.text'), char(32, 9, 10, 13)) AS t, {SEQ}
        FROM {EVENTS}
        WHERE {SESSION_ID} = {SESSIONS}.{ID}
            AND json_extract({EVENT}, '$.kind.type') = 'user_message')
    WHERE t != ''
    ORDER BY {SEQ}
    LIMIT 1);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::archived`. A replica from before this holds no archive
-- events, so every session starts active: nothing to backfill.
ALTER TABLE {SESSIONS} ADD COLUMN {ARCHIVED} INTEGER NOT NULL DEFAULT 0;
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::usage` as JSON. A replica from before this holds no
-- turn usage events, so every session starts without: nothing to backfill.
ALTER TABLE {SESSIONS} ADD COLUMN {USAGE} TEXT;
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- Sessions deleted from this device only (D5, D6: they stay on the server).
-- Permanent: later events for one advance the cursor but are never stored.
CREATE TABLE {DELETED_SESSIONS} (
    {SESSION_ID} TEXT PRIMARY KEY,
    {AT} TEXT NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- Pending approvals this device alerted on or judged no news (D5: never
-- synced), so a restart alerts only for the rest. A row goes when its
-- approval stops pending. Everything pending before this counts as
-- alerted, so an upgrade alerts for nothing old.
CREATE TABLE {ALERTED_APPROVALS} (
    {ID} TEXT PRIMARY KEY,
    {SESSION_ID} TEXT NOT NULL
);
INSERT OR IGNORE INTO {ALERTED_APPROVALS} ({ID}, {SESSION_ID})
    SELECT approval.value, {SESSIONS}.{ID} FROM {SESSIONS}, json_each({SESSIONS}.{PENDING_APPROVALS}) AS approval;
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- The names of the server's devices, as its last `hello` listed them, so
-- the views name who answered or wrote while offline too.
CREATE TABLE {DEVICES} (
    {ID} TEXT PRIMARY KEY,
    {NAME} TEXT NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::agent` as JSON, and the models of the newest
-- `ModelsOffered`. A replica from before this holds no such events, so
-- every session starts without: nothing to backfill.
ALTER TABLE {SESSIONS} ADD COLUMN {AGENT} TEXT;
CREATE TABLE {OFFERED_MODELS} (
    {ID} INTEGER PRIMARY KEY CHECK ({ID} = 0),
    {MODELS} TEXT NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- Prompts saved to use again in any session (D5: never synced). `used`
-- orders them: higher was saved or used later.
CREATE TABLE {SNIPPETS} (
    {ID} TEXT PRIMARY KEY,
    {NAME} TEXT,
    {TEXT} TEXT NOT NULL,
    {USED} INTEGER NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- Session contexts (protocol v9). `SessionSummary::context`: a replica from
-- before this holds no context events, so every session is in its first
-- context, which has the session's id. Stored events and queued commands
-- are rewritten to the v9 shapes (no serde defaults): every event belongs
-- to its session's first context, which the server's own migration names
-- "start", and a queued message was written in it. The server's migration
-- makes that context current, so such a message is still accepted.
ALTER TABLE {SESSIONS} ADD COLUMN {CONTEXT} TEXT NOT NULL DEFAULT '';
UPDATE {SESSIONS} SET {CONTEXT} = {ID};
UPDATE {EVENTS} SET {EVENT} = json_set({EVENT}, '$.context', {SESSION_ID});
UPDATE {EVENTS} SET {EVENT} = json_set({EVENT}, '$.kind.context_name', 'start')
    WHERE json_extract({EVENT}, '$.kind.type') = 'session_created';
UPDATE {OUTBOX} SET {COMMAND} = json_set({COMMAND}, '$.kind.context',
        json_extract({COMMAND}, '$.kind.session_id'))
    WHERE json_extract({COMMAND}, '$.kind.type') = 'send_message';
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::work` as JSON (protocol v11). A replica from before this
-- holds no background work events, so every session starts with none:
-- nothing to backfill.
ALTER TABLE {SESSIONS} ADD COLUMN {WORK} TEXT;
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- Shell commands (protocol v14), all of it this device's (D5: never
-- synced). What each session's composer writes: a session with no row
-- writes to its agent.
CREATE TABLE {COMPOSER_MODES} (
    {SESSION_ID} TEXT PRIMARY KEY,
    {MODE} TEXT NOT NULL CHECK ({MODE} IN ('agent', 'shell'))
);
-- A draft per session and composer mode; `when` is the condition a shell
-- draft runs on, `always` for an agent draft. SQLite cannot change a
-- primary key in place, so the table is rebuilt; every draft from before
-- this was written to the agent. Nothing else indexes or references it.
CREATE TABLE {DRAFTS_BY_MODE} (
    {SESSION_ID} TEXT NOT NULL,
    {MODE} TEXT NOT NULL CHECK ({MODE} IN ('agent', 'shell')),
    {TEXT} TEXT NOT NULL,
    {DRAFT_CURSOR} INTEGER NOT NULL,
    "{WHEN}" TEXT NOT NULL DEFAULT 'always'
        CHECK ("{WHEN}" IN ('always', 'on_success', 'on_failure')),
    PRIMARY KEY ({SESSION_ID}, {MODE})
);
INSERT INTO {DRAFTS_BY_MODE} ({SESSION_ID}, {MODE}, {TEXT}, {DRAFT_CURSOR}, "{WHEN}")
    SELECT {SESSION_ID}, 'agent', {TEXT}, {DRAFT_CURSOR}, 'always' FROM {DRAFTS};
DROP TABLE {DRAFTS};
ALTER TABLE {DRAFTS_BY_MODE} RENAME TO {DRAFTS};
-- The composer a snippet is for; a text is saved once per kind. Every
-- snippet from before this was a prompt.
ALTER TABLE {SNIPPETS} ADD COLUMN {KIND} TEXT NOT NULL DEFAULT 'agent'
    CHECK ({KIND} IN ('agent', 'shell'));
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `TurnRecord`s: each `TurnUsage` event's figures by seq, what the usage
-- screen totals without replaying the log. `usage` is the `TurnUsage` as
-- JSON. Backfilled from the stored events.
CREATE TABLE {TURNS} (
    {SEQ} INTEGER PRIMARY KEY,
    {SESSION_ID} TEXT NOT NULL,
    {AT} TEXT NOT NULL,
    {USAGE} TEXT NOT NULL
);
INSERT INTO {TURNS} ({SEQ}, {SESSION_ID}, {AT}, {USAGE})
    SELECT {SEQ}, {SESSION_ID}, json_extract({EVENT}, '$.at'),
        json_remove(json_extract({EVENT}, '$.kind'), '$.type')
    FROM {EVENTS} WHERE json_extract({EVENT}, '$.kind.type') = 'turn_usage';
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- The latest answer to each workdir read (`Store::put_workdir`): `path` as
-- requested, '' for changes; `result` the `ChangesResult`, `ListResult`,
-- `FileResult` or, since the migration that allows 'log', `LogResult` as JSON.
CREATE TABLE {WORKDIR_SNAPSHOTS} (
    {SESSION_ID} TEXT NOT NULL,
    {KIND} TEXT NOT NULL CHECK ({KIND} IN ('changes', 'list', 'file')),
    {PATH} TEXT NOT NULL,
    {RESULT} TEXT NOT NULL CHECK (json_valid({RESULT})),
    PRIMARY KEY ({SESSION_ID}, {KIND}, {PATH})
);
-- The blobs each stored answer names. A blob row goes once no ref names it,
-- whatever session or read: workdir blob ids are shared across sessions.
CREATE TABLE {WORKDIR_BLOB_REFS} (
    {SESSION_ID} TEXT NOT NULL,
    {KIND} TEXT NOT NULL,
    {PATH} TEXT NOT NULL,
    {BLOB_ID} TEXT NOT NULL,
    PRIMARY KEY ({SESSION_ID}, {KIND}, {PATH}, {BLOB_ID})
);
CREATE INDEX workdir_blob_refs_by_blob ON {WORKDIR_BLOB_REFS} ({BLOB_ID});
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::importing` (protocol v16): an adopted session whose
-- `ImportFinished` is not stored yet. A replica from before this holds no
-- events of v16, so no session is mid-import: nothing to backfill.
ALTER TABLE {SESSIONS} ADD COLUMN {IMPORTING} INTEGER NOT NULL DEFAULT 0;
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::adopted`: the outside conversation a session adopted, as
-- its `SessionCreated` names it (`from` of kind `agent`, protocol v12 on).
-- Backfilled from the stored log.
ALTER TABLE {SESSIONS} ADD COLUMN {ADOPTED} TEXT;
UPDATE {SESSIONS} SET {ADOPTED} = (SELECT json_extract({EVENT}, '$.kind.from.conversation')
    FROM {EVENTS}
    WHERE {SESSION_ID} = {SESSIONS}.{ID}
        AND json_extract({EVENT}, '$.kind.type') = 'session_created'
        AND json_extract({EVENT}, '$.kind.from.kind') = 'agent'
    ORDER BY {SEQ}
    LIMIT 1);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- The skywave_proto::PROTOCOL_VERSION whose wire JSON the replica's JSON
-- columns hold; one row, written by `migrate` when the replica is created
-- and only rewritten by `Store::reset_replica`. `IF NOT EXISTS`: the
-- migration tests rerun later migrations over a current schema.
CREATE TABLE IF NOT EXISTS {PROTOCOL_STAMP} (
    {ID} INTEGER PRIMARY KEY CHECK ({ID} = 1),
    {VERSION} INTEGER NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- The server log the replica holds (skywave_proto::LogId), and the run of
-- the server it last took a `hello` from (RunId), which the next `hello`
-- asks about; one row once a `hello` was taken, cleared with the replica.
-- `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS {SERVER_LOG} (
    {ID} INTEGER PRIMARY KEY CHECK ({ID} = 1),
    {LOG_ID} TEXT NOT NULL,
    {RUN_ID} TEXT NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- The content hash a blob's download is checked against
-- (skywave_proto::BlobRef::sha256, lowercase hex): one row per `blobs` row,
-- inserted with it and deleted with it by the trigger. A table, not a
-- column, so this migration reruns over a current schema as the two above
-- do. A blob row without one (a replica from before hashes, whose events no
-- longer decode either) does not read, so the replica is reset.
CREATE TABLE IF NOT EXISTS {BLOB_HASHES} (
    {BLOB_ID} TEXT PRIMARY KEY,
    {SHA256} TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS blob_hashes_go_with_blobs AFTER DELETE ON {BLOBS}
BEGIN
    DELETE FROM {BLOB_HASHES} WHERE {BLOB_ID} = old.{ID};
END;
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- What the server did to a blob (crate::BlobFate, JSON), folded from the
-- log's `BlobDeleted` and `BlobCropped` (protocol v23), with the seq of
-- that event. Cleared with the events. A replica from before this holds no
-- such events: nothing to backfill. `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS {BLOB_FATES} (
    {BLOB_ID} TEXT PRIMARY KEY,
    {FATE} TEXT NOT NULL,
    {SEQ} INTEGER NOT NULL
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- Why the download of a `not_downloaded` blob was given up
-- (BlobStatus::Failed), so a restart keeps it failed and `Eager` leaves it
-- until it is asked for again. Any other status written deletes the row,
-- as does the trigger with the blob's row. A table, not a state, so the
-- `blobs` CHECK stays and this reruns over a current schema; a replica
-- from before this kept failures in memory only: nothing to backfill.
CREATE TABLE IF NOT EXISTS {BLOB_FAILURES} (
    {BLOB_ID} TEXT PRIMARY KEY,
    {REASON} TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS blob_failures_go_with_blobs AFTER DELETE ON {BLOBS}
BEGIN
    DELETE FROM {BLOB_FAILURES} WHERE {BLOB_ID} = old.{ID};
END;
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- The latest answer to the usage limits read (`Store::put_usage_limits`,
-- protocol v27): one row, the `UsageLimitsResult` as JSON. Cleared with
-- the replica. A replica from before this never asked: nothing to
-- backfill. `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS {USAGE_LIMITS} (
    {ID} INTEGER PRIMARY KEY CHECK ({ID} = 0),
    {RESULT} TEXT NOT NULL CHECK (json_valid({RESULT}))
);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::last_message_seq`, the session list's order, backfilled
-- from the stored log: the session's newest message, else its first event.
ALTER TABLE {SESSIONS} ADD COLUMN {LAST_MESSAGE_SEQ} INTEGER NOT NULL DEFAULT 0;
UPDATE {SESSIONS} SET {LAST_MESSAGE_SEQ} = COALESCE(
    (SELECT MAX({SEQ}) FROM {EVENTS} WHERE {SESSION_ID} = {SESSIONS}.{ID}
        AND json_extract({EVENT}, '$.kind.type') = 'user_message'),
    (SELECT MIN({SEQ}) FROM {EVENTS} WHERE {SESSION_ID} = {SESSIONS}.{ID}),
    {LAST_SEQ});
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- What the server's last `hello` said of itself (crate::ServerFacts): one
-- row once a `hello` was taken, written whole by each and cleared with the
-- replica, so no fact of one server outlives a switch to another. Moved
-- from the `settings` rows that kept each fact apart; a flag stored as
-- anything but 'true' reads as false. Over a current schema those rows
-- are gone and nothing moves; `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS {SERVER_FACTS} (
    {ID} INTEGER PRIMARY KEY CHECK ({ID} = 1),
    {SHELL_ENABLED} INTEGER NOT NULL CHECK ({SHELL_ENABLED} IN (0, 1)),
    {BYPASS_ALLOWED} INTEGER NOT NULL CHECK ({BYPASS_ALLOWED} IN (0, 1)),
    {LOGIN_EXPIRES} TEXT,
    {AGENT_LOGIN_OFFERED} INTEGER NOT NULL CHECK ({AGENT_LOGIN_OFFERED} IN (0, 1)),
    {AGENT_LOGGED_OUT} INTEGER NOT NULL CHECK ({AGENT_LOGGED_OUT} IN (0, 1))
);
INSERT OR REPLACE INTO {SERVER_FACTS} ({ID}, {SHELL_ENABLED}, {BYPASS_ALLOWED}, {LOGIN_EXPIRES},
        {AGENT_LOGIN_OFFERED}, {AGENT_LOGGED_OUT})
    SELECT 1,
        EXISTS (SELECT 1 FROM {SETTINGS} WHERE {KEY} = 'shell_enabled' AND {VALUE} = 'true'),
        EXISTS (SELECT 1 FROM {SETTINGS} WHERE {KEY} = 'bypass_allowed' AND {VALUE} = 'true'),
        (SELECT {VALUE} FROM {SETTINGS} WHERE {KEY} = 'login_expires'),
        EXISTS (SELECT 1 FROM {SETTINGS} WHERE {KEY} = 'agent_login_offered' AND {VALUE} = 'true'),
        EXISTS (SELECT 1 FROM {SETTINGS} WHERE {KEY} = 'agent_logged_out' AND {VALUE} = 'true')
    WHERE EXISTS (SELECT 1 FROM {SETTINGS} WHERE {KEY} IN ('shell_enabled', 'bypass_allowed',
        'login_expires', 'agent_login_offered', 'agent_logged_out'));
DELETE FROM {SETTINGS} WHERE {KEY} IN ('shell_enabled', 'bypass_allowed', 'login_expires',
    'agent_login_offered', 'agent_logged_out');
"#
        )
    }),
    // The server addresses in their canonical form (`ServerAddress`).
    Code(canonicalize_server_addresses),
    Sql(|| {
        format!(
            r#"
-- The images a draft holds (`Store::attach_to_draft`). `attachments` keeps
-- each image once, by its sha256, with what the composer and the model need
-- of it; its bytes are its file under the data dir (`attachment_path`).
-- `draft_attachments` keeps a session's agent draft's images in `position`
-- order. A table of its own, not a column of `drafts`: a blank text deletes
-- the `drafts` row, and the images stay. A replica from before this held no
-- images: nothing to backfill. `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS {ATTACHMENTS} (
    {SHA256} TEXT PRIMARY KEY,
    {MEDIA_TYPE} TEXT NOT NULL CHECK ({MEDIA_TYPE} IN ('png', 'jpeg', 'gif', 'webp')),
    {SIZE} INTEGER NOT NULL,
    {WIDTH} INTEGER NOT NULL,
    {HEIGHT} INTEGER NOT NULL,
    {CREATED_AT} TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS {DRAFT_ATTACHMENTS} (
    {SESSION_ID} TEXT NOT NULL,
    {MODE} TEXT NOT NULL CHECK ({MODE} = 'agent'),
    {POSITION} INTEGER NOT NULL,
    {SHA256} TEXT NOT NULL REFERENCES {ATTACHMENTS} ({SHA256}),
    PRIMARY KEY ({SESSION_ID}, {MODE}, {POSITION})
);
"#
        )
    }),
    // The workdir commit log (`WorkdirAsk::Log`) is a fourth read kind. SQLite
    // keeps a column's CHECK as created, so `workdir_snapshots` is rebuilt
    // (create, copy, drop, rename) to allow 'log'. Its rows keep their kind
    // and path; no index, trigger or foreign key names the table.
    Sql(|| {
        format!(
            r#"
CREATE TABLE {WORKDIR_SNAPSHOTS_WITH_LOG} (
    {SESSION_ID} TEXT NOT NULL,
    {KIND} TEXT NOT NULL CHECK ({KIND} IN ('changes', 'list', 'file', 'log')),
    {PATH} TEXT NOT NULL,
    {RESULT} TEXT NOT NULL CHECK (json_valid({RESULT})),
    PRIMARY KEY ({SESSION_ID}, {KIND}, {PATH})
);
INSERT INTO {WORKDIR_SNAPSHOTS_WITH_LOG} ({SESSION_ID}, {KIND}, {PATH}, {RESULT})
    SELECT {SESSION_ID}, {KIND}, {PATH}, {RESULT} FROM {WORKDIR_SNAPSHOTS};
DROP TABLE {WORKDIR_SNAPSHOTS};
ALTER TABLE {WORKDIR_SNAPSHOTS_WITH_LOG} RENAME TO {WORKDIR_SNAPSHOTS};
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::worktree` (protocol v32): the git worktree a session runs
-- in, as its `SessionCreated` names it. json_extract returns the object's JSON
-- text, which is what the column holds; NULL when the event has none.
-- Backfilled from the stored log.
ALTER TABLE {SESSIONS} ADD COLUMN {WORKTREE} TEXT;
UPDATE {SESSIONS} SET {WORKTREE} = (SELECT json_extract({EVENT}, '$.kind.worktree')
    FROM {EVENTS}
    WHERE {SESSION_ID} = {SESSIONS}.{ID}
        AND json_extract({EVENT}, '$.kind.type') = 'session_created'
    ORDER BY {SEQ}
    LIMIT 1);
"#
        )
    }),
    Sql(|| {
        format!(
            r#"
-- `SessionSummary::worktree_removed` (protocol v32): the session's worktree
-- was removed by `RemoveWorktree`. Backfilled from the stored log.
ALTER TABLE {SESSIONS} ADD COLUMN {WORKTREE_REMOVED} INTEGER NOT NULL DEFAULT 0;
UPDATE {SESSIONS} SET {WORKTREE_REMOVED} = EXISTS (SELECT 1 FROM {EVENTS}
    WHERE {SESSION_ID} = {SESSIONS}.{ID}
        AND json_extract({EVENT}, '$.kind.type') = 'worktree_removed');
"#
        )
    }),
    // A saved download's answer (protocol v36) is a fifth read kind. As for
    // 'log', `workdir_snapshots` is rebuilt (create, copy, drop, rename) to
    // allow 'download' in its CHECK; its rows keep their kind and path.
    Sql(|| {
        format!(
            r#"
CREATE TABLE {WORKDIR_SNAPSHOTS_WITH_DOWNLOAD} (
    {SESSION_ID} TEXT NOT NULL,
    {KIND} TEXT NOT NULL CHECK ({KIND} IN ('changes', 'list', 'file', 'log', 'download')),
    {PATH} TEXT NOT NULL,
    {RESULT} TEXT NOT NULL CHECK (json_valid({RESULT})),
    PRIMARY KEY ({SESSION_ID}, {KIND}, {PATH})
);
INSERT INTO {WORKDIR_SNAPSHOTS_WITH_DOWNLOAD} ({SESSION_ID}, {KIND}, {PATH}, {RESULT})
    SELECT {SESSION_ID}, {KIND}, {PATH}, {RESULT} FROM {WORKDIR_SNAPSHOTS};
DROP TABLE {WORKDIR_SNAPSHOTS};
ALTER TABLE {WORKDIR_SNAPSHOTS_WITH_DOWNLOAD} RENAME TO {WORKDIR_SNAPSHOTS};
"#
        )
    }),
    // The non-image files a draft or a queued message carries (`OutboxFile`,
    // `Store::attach_file_to_draft`). Each one's copy is its file under the
    // data dir (`attachment_path`). `replace` is the hash of the file the user
    // agreed to replace; `existing` is the hash of the file the sender found
    // at `name`. Like `draft_attachments`, the draft's rows keep their order by
    // `position`. `IF NOT EXISTS` as the attachment tables above: a rewind that
    // only sets `user_version` leaves these tables in place.
    Sql(|| {
        format!(
            r#"
CREATE TABLE IF NOT EXISTS {DRAFT_FILES} (
    {SESSION_ID} TEXT NOT NULL,
    {POSITION} INTEGER NOT NULL,
    {SHA256} TEXT NOT NULL,
    {NAME} TEXT NOT NULL,
    {SIZE} INTEGER NOT NULL,
    {REPLACE} TEXT,
    PRIMARY KEY ({SESSION_ID}, {POSITION}),
    UNIQUE ({SESSION_ID}, {NAME})
);
CREATE TABLE IF NOT EXISTS {OUTBOX_FILES} (
    {COMMAND_ID} TEXT NOT NULL,
    {POSITION} INTEGER NOT NULL,
    {SHA256} TEXT NOT NULL,
    {NAME} TEXT NOT NULL,
    {SIZE} INTEGER NOT NULL,
    {REPLACE} TEXT,
    {EXISTING} TEXT,
    PRIMARY KEY ({COMMAND_ID}, {POSITION})
);
"#
        )
    }),
    // `SessionSummary::safety_check`: on if the session's newest
    // `SafetyCheckSet` turned it on, off if it has none. Backfilled from the
    // stored log.
    Sql(|| {
        format!(
            r#"
ALTER TABLE {SESSIONS} ADD COLUMN {SAFETY_CHECK} INTEGER NOT NULL DEFAULT 0;
UPDATE {SESSIONS} SET {SAFETY_CHECK} = COALESCE((SELECT json_extract({EVENT}, '$.kind.on') FROM {EVENTS}
    WHERE {SESSION_ID} = {SESSIONS}.{ID}
        AND json_extract({EVENT}, '$.kind.type') = 'safety_check_set'
    ORDER BY {SEQ} DESC
    LIMIT 1), 0);
"#
        )
    }),
    // `SafetyRuleSet`: one row per distinct `words` (JSON array text), holding
    // the newest event's switch, the session it was logged in and its seq.
    // Backfilled from the stored log.
    Sql(|| {
        format!(
            r#"
CREATE TABLE {SAFETY_RULES} (
    {WORDS} TEXT PRIMARY KEY,
    {ACTIVE} INTEGER NOT NULL,
    {SESSION_ID} TEXT NOT NULL,
    {SEQ} INTEGER NOT NULL
);
INSERT INTO {SAFETY_RULES} ({WORDS}, {ACTIVE}, {SESSION_ID}, {SEQ})
SELECT json_extract({EVENT}, '$.kind.words'), json_extract({EVENT}, '$.kind.on'), {SESSION_ID}, {SEQ}
FROM {EVENTS}
WHERE json_extract({EVENT}, '$.kind.type') = 'safety_rule_set'
    AND {SEQ} IN (SELECT MAX({SEQ}) FROM {EVENTS}
        WHERE json_extract({EVENT}, '$.kind.type') = 'safety_rule_set'
        GROUP BY json_extract({EVENT}, '$.kind.words'));
"#
        )
    }),
    // `ServerFacts::screen_enabled`. A replica migrated from before reads
    // "off" until the next `hello` rewrites the row.
    Sql(|| {
        format!(
            r#"
ALTER TABLE {SERVER_FACTS} ADD COLUMN {SCREEN_ENABLED} INTEGER NOT NULL DEFAULT 0
    CHECK ({SCREEN_ENABLED} IN (0, 1));
"#
        )
    }),
    // `ServerFacts::transcribe_offered` (protocol v46). A replica migrated
    // from before reads "off" until the next `hello` rewrites the row.
    Sql(|| {
        format!(
            r#"
ALTER TABLE {SERVER_FACTS} ADD COLUMN {TRANSCRIBE_OFFERED} INTEGER NOT NULL DEFAULT 0
    CHECK ({TRANSCRIBE_OFFERED} IN (0, 1));
"#
        )
    }),
    // `ShellRequested`: one row per run of a shell command, by the seq of its
    // event, for `Store::shell_history`. Backfilled from the stored log.
    Sql(|| {
        format!(
            r#"
CREATE TABLE {SHELL_COMMANDS} (
    {SEQ} INTEGER PRIMARY KEY,
    {SESSION_ID} TEXT NOT NULL,
    {COMMAND} TEXT NOT NULL
);
INSERT INTO {SHELL_COMMANDS} ({SEQ}, {SESSION_ID}, {COMMAND})
SELECT {SEQ}, {SESSION_ID}, json_extract({EVENT}, '$.kind.command')
FROM {EVENTS}
WHERE json_extract({EVENT}, '$.kind.type') = 'shell_requested';
"#
        )
    }),
    // For `Store::local_blobs`: the few rows a download touched, with every
    // column it reads, apart from the rows of all the blobs of the log.
    Sql(|| {
        format!(
            r#"
CREATE INDEX {LOCAL_BLOBS} ON {BLOBS} ({ID}, {SIZE}, {STATE}, {GOT}, {PATH})
    WHERE {STATE} <> 'not_downloaded' OR {GOT} IS NOT NULL;
"#
        )
    }),
];

/// Rewrites the stored server addresses to their canonical form
/// ([`ServerAddress`]'s `Display`), as the settings now read them. Before
/// this the settings took any string: one typed in `SetServerAddress` was
/// kept as typed (`MyHost`), so the same server could be stored as several
/// strings. An address that does not parse is dropped, with the reason
/// logged: connecting to it could only fail, over and over. The others
/// lose duplicates and the current address.
fn canonicalize_server_addresses(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let stored = |key: &str| -> rusqlite::Result<Option<Option<String>>> {
        tx.query_row(
            &format!("SELECT {VALUE} FROM {SETTINGS} WHERE {KEY} = ?1"),
            [key],
            |row| Ok(row.get_ref(0)?.as_str().ok().map(str::to_owned)),
        )
        .optional()
    };
    let parse = |text: &str| {
        ServerAddress::parse(text)
            .inspect_err(|error| {
                tracing::warn!(%error, "dropping a stored server address that does not parse");
            })
            .ok()
    };
    let current = match stored(KEY_SERVER_ADDRESS)? {
        None => None,
        Some(value) => value.as_deref().and_then(parse),
    };
    let mut others: Vec<ServerAddress> = Vec::new();
    if let Some(value) = stored(KEY_OTHER_ADDRESSES)? {
        let texts = value
            .as_deref()
            .and_then(|json| serde_json::from_str::<Vec<String>>(json).ok());
        if texts.is_none() {
            tracing::warn!("dropping stored server addresses that are not a list of strings");
        }
        for address in texts.iter().flatten().filter_map(|text| parse(text)) {
            if current.as_ref() != Some(&address) && !others.contains(&address) {
                others.push(address);
            }
        }
    }
    put_setting_in(
        tx,
        KEY_SERVER_ADDRESS,
        current.map(|a| a.to_string()).as_deref(),
    )?;
    put_setting_in(
        tx,
        KEY_OTHER_ADDRESSES,
        other_addresses_json(&others).as_deref(),
    )?;
    Ok(())
}

/// First schema version with `protocol_stamp`.
const STAMPED_SINCE: i64 = 21;

/// Highest schema version this build understands.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Rewrites the wire JSON the replica holds (events, the outbox's commands,
/// ...) from one `PROTOCOL_VERSION` to the next. It runs in the open's
/// transaction, after the schema migrations, so it reads the current schema.
type ProtocolStep = fn(&Transaction<'_>) -> Result<(), StoreError>;

/// Step `i` moves the stored wire JSON from protocol version
/// `MIGRATED_SINCE + i` to the next (D43), as the server's step of the same
/// bump moves its log. Every bump adds one, a no-op saying so if nothing
/// stored changed; the length makes a bump without one fail to compile.
/// Append; never edit a released one.
const PROTOCOL_STEPS: [ProtocolStep; (PROTOCOL_VERSION - MIGRATED_SINCE) as usize] = [
    v23_to_v24, v24_to_v25, v25_to_v26, v26_to_v27, v27_to_v28, v28_to_v29, v29_to_v30, v30_to_v31,
    v31_to_v32, v32_to_v33, v33_to_v34, v34_to_v35, v35_to_v36, v36_to_v37, v37_to_v38, v38_to_v39,
    v39_to_v40, v40_to_v41, v41_to_v42, v42_to_v43, v43_to_v44, v44_to_v45, v45_to_v46, v46_to_v47,
    v47_to_v48,
];

/// v23 to v24, as the server's step of the same name. What v24 changed of
/// what is stored, and how each is moved:
/// - `Full::Inline` (a small tool output carried in its event): new, so no
///   v23 event has one; v23's `Full::Blob` and `Full::Lost` read unchanged.
/// - `full` on `AgentMessage` and on an imported `UserMessage` or
///   `AgentMessage` (a long message's whole text as a blob): a new
///   optional field, which v23 JSON lacks and reads as `None`, so no event
///   is rewritten; v23's long messages stay whole in their events.
/// - Compressed event batches and blob bodies (D45): transport only. A
///   `.part` file and its recorded progress count decoded bytes, as they
///   did, so a v23 download resumes unchanged; nothing stored changes.
fn v23_to_v24(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v24 to v25, as the server's step of the same name. What v25 changed of
/// what is stored, and how each is moved:
/// - `context_tokens` and `context_window` on `TurnUsage` (in `TurnUsage`
///   events, `turns.usage` and `sessions.usage`): new optional fields,
///   which v24 JSON lacks and reads as `None`, so nothing is rewritten.
/// - `context` on the `SessionUsage` in `sessions.usage`: an optional field
///   v24 lacks, read as `None`, the unknown fill a session shows until its
///   next turn reports one.
/// - `EventKind::SubagentUsage`: new, so no v24 event is one.
fn v24_to_v25(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v25 to v26, as the server's step of the same name. What v26 changed of
/// what is stored, and how each is moved:
/// - `EventKind::QuestionAsked` and `QuestionAnswered`: new, so no v25
///   event is one; a v25 pending approval in `sessions.pending_approvals`
///   stays a plain one.
/// - `CommandKind::AnswerQuestion` and `RejectReason::BadAnswer`: new, so
///   no v25 outbox entry holds either.
fn v25_to_v26(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v26 to v27, as the server's step of the same name. v27 added the usage
/// limits read, whose answer lives in `usage_limits`, a table the schema
/// migration before this step made empty: no v26 row holds one, and
/// nothing else stored changes.
fn v26_to_v27(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v27 to v28, as the server's step of the same name. v28 added
/// `login_expires` to `hello`, kept under its own `settings` key that no
/// v27 replica wrote: a missing key reads as no expiry until the next
/// `hello` says one, and nothing stored changes.
fn v27_to_v28(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v28 to v29, as the server's step of the same name. v29 added
/// `agent_login_offered` and `agent_logged_out` to `hello`, each kept under
/// its own `settings` key that no v28 replica wrote: a missing key reads as
/// `false` until the next `hello` says otherwise. The agent login's URL and
/// code are never stored. Nothing stored changes.
fn v28_to_v29(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v29 to v30, as the server's step of the same name. v30 added image
/// attachments: outbox `send_message` commands and replica `user_message`
/// events read as no attachments, as their JSON lacks the field. Nothing
/// stored changes.
fn v29_to_v30(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v30 to v31, as the server's step of the same name. v31 added the
/// workdir commit log, a new read; no stored workdir answer or event
/// changes shape. Nothing stored changes.
fn v30_to_v31(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v31 to v32, as the server's step of the same name. v32 added an optional
/// `worktree` to `session_created` events, which v31 JSON lacks and reads as
/// `None`. v32 also added `RemoveWorktree` and `WorktreeRemoved`, which v31
/// data cannot hold, so nothing stored changes.
fn v31_to_v32(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v32 to v33, as the server's step of the same name. v33 added the
/// `RejectReason` `ShellRunning` and nothing else; a v32 command result cannot
/// hold it, so nothing stored changes.
fn v32_to_v33(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v33 to v34, as the server's step of the same name. v34 added the read-only
/// `GET /v1/worktrees` answer and nothing that is stored, so nothing stored
/// changes.
fn v33_to_v34(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v34 to v35, as the server's step of the same name. v35 added
/// `context_compacted` to `TurnUsage`, in `TurnUsage` events, `turns.usage`
/// and `sessions.usage`: a new field, which v34 JSON lacks and reads as
/// `false`, so nothing is rewritten and no v34 turn is marked. It also added
/// `fills` to the `SessionUsage` in `sessions.usage`, which v34 JSON lacks
/// and reads as empty, so a context switched back to shows unknown until its
/// next turn reports a fill.
fn v34_to_v35(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v35 to v36, as the server's step of the same name. v36 added the route
/// `GET /v1/workdir/download` and staging answers that are not stored either.
/// It also added the event `FileWritten`, which data stored before v36 never
/// holds; no stored event or command result changes.
fn v35_to_v36(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v36 to v37, as the server's step of the same name. v37 made staging
/// resumable, which stores nothing; no stored event or command result
/// changes.
fn v36_to_v37(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v37 to v38, as the server's step of the same name. v38 added the safety
/// check: a command and two events, all new, so no stored event or command
/// result changes.
fn v37_to_v38(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v38 to v39. v39 added safety check feedback (a command, an event, a reject
/// reason, all new) and an optional `shell` on `ApprovalRequested` and
/// `SafetyCheckApproved`, which v38 JSON lacks and reads as `None`; nothing
/// stored changes.
fn v38_to_v39(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v39 to v40, as the server's step of the same name. v40 added safety rules:
/// a command, an event and a reject reason, all new, so no stored event or
/// command result changes.
fn v39_to_v40(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v40 to v41: adds `DeleteSession` and two event kinds; nothing stored changes.
fn v40_to_v41(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v41 to v42: adds the `Screen` command, two event kinds and a blob use;
/// nothing stored changes.
fn v41_to_v42(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v42 to v43: `HelloResponse::screen`; nothing stored changes (the facts a hello reports are
/// kept as columns, not wire JSON).
fn v42_to_v43(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v43 to v44: `mode` and `safety_check` on `CreateSession`; an outboxed v43
/// `CreateSession` without them reads as `None` and `false`, so nothing stored
/// changes.
fn v43_to_v44(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v44 to v45: `session_id` on `CreateSession`. An outboxed create gets the
/// id its logged events carry, or a fresh one if none is logged yet. A create
/// the replica already holds has its `session_created` logged under the
/// command's id, so the id the device opens stays the one the server logged;
/// minting a new one there would orphan the logged session.
fn v44_to_v45(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let command_ids = {
        let mut stmt = tx.prepare(&format!(
            "SELECT {COMMAND_ID} FROM {OUTBOX}
             WHERE json_extract({COMMAND}, '$.kind.type') = 'create_session'
               AND json_extract({COMMAND}, '$.kind.session_id') IS NULL"
        ))?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()?
    };
    for command_id in command_ids {
        let logged: Option<Uuid> = tx
            .query_row(
                &format!(
                    "SELECT {SESSION_ID} FROM {EVENTS}
                 WHERE json_extract({EVENT}, '$.command_id') = ?1
                 LIMIT 1"
                ),
                [&command_id],
                |row| uuid_col(row, 0),
            )
            .optional()?;
        let session_id = logged.unwrap_or_else(|| SessionId::new().0);
        tx.execute(
            &format!(
                "UPDATE {OUTBOX} SET {COMMAND} = json_set({COMMAND}, '$.kind.session_id', ?2)
             WHERE {COMMAND_ID} = ?1"
            ),
            params![command_id, session_id.to_string()],
        )?;
    }
    Ok(())
}

/// v45 to v46, as the server's step of the same name. v46 added
/// `transcribe` to `hello`, kept in `server_facts.transcribe_offered`, a
/// column the schema migration before this step added as 0: a v45 replica
/// reads "off" until the next `hello` says otherwise. A recording waiting
/// for its transcript is a file under `recordings/`, not a row. Nothing
/// stored changes.
fn v45_to_v46(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v46 to v47, as the server's step of the same name. v47 added
/// `EventKind::AgentConversation`, a new kind: nothing stored changes.
fn v46_to_v47(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// v47 to v48, as the server's step of the same name. v48 added
/// `EventKind::ContextLimitChanged`, `ContextCompactionStarted` and
/// `ContextCompactionEnded`, new kinds: nothing stored changes.
/// The session summaries' usage gained per-context limits, which read as
/// none where a v47 build left them out.
fn v47_to_v48(_tx: &Transaction<'_>) -> Result<(), StoreError> {
    Ok(())
}

/// The other addresses as an older build stored them: a JSON array of
/// canonical addresses, `None` (no row) when empty.
#[expect(clippy::expect_used, reason = "an address serializes as a string")]
fn other_addresses_json(addresses: &[ServerAddress]) -> Option<String> {
    (!addresses.is_empty()).then(|| serde_json::to_string(addresses).expect("addresses serialize"))
}

/// Whether [`migrate`] migrates the stored wire JSON from the replica's
/// protocol stamp, refusing one it cannot migrate.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stamp {
    Check,
    /// [`Store::reset_replica`], which restamps it once it is cleared.
    Ignore,
}

pub(super) fn migrate(conn: &mut Connection, stamp: Stamp) -> Result<(), StoreError> {
    let tx = conn.transaction()?;
    migrate_in(&tx, stamp)?;
    tx.commit()?;
    Ok(())
}

/// [`migrate`] inside the caller's transaction, which commits it.
pub(super) fn migrate_in(tx: &Transaction<'_>, stamp: Stamp) -> Result<(), StoreError> {
    let found: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if found > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema { found });
    }
    // Before any migration reads the stored JSON.
    let protocol = if stamp == Stamp::Check && found >= STAMPED_SINCE {
        match stamped_protocol(tx)? {
            Some(found) if (MIGRATED_SINCE..=PROTOCOL_VERSION).contains(&found) => Some(found),
            Some(found) => {
                return Err(StoreError::ProtocolMismatch {
                    found,
                    current: PROTOCOL_VERSION,
                });
            }
            None => return Err(StoreError::Corrupt("protocol_stamp has no row")),
        }
    } else {
        None
    };
    let start = usize::try_from(found).unwrap_or(0);
    for migration in &MIGRATIONS[start..] {
        match migration {
            Sql(script) => tx.execute_batch(&script())?,
            Code(step) => step(tx)?,
        }
    }
    if let Some(protocol) = protocol {
        migrate_protocol(tx, protocol, &PROTOCOL_STEPS)?;
    }
    // A fresh replica, or one from before the stamp, gets this build's.
    tx.execute(
        &format!("INSERT OR IGNORE INTO {PROTOCOL_STAMP} ({ID}, {VERSION}) VALUES (1, ?1)"),
        [PROTOCOL_VERSION],
    )?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

/// Runs the `steps` from protocol version `stamp` on and restamps the
/// replica with the version they end at.
fn migrate_protocol(
    tx: &Transaction<'_>,
    stamp: u32,
    steps: &[ProtocolStep],
) -> Result<(), StoreError> {
    let first = (stamp - MIGRATED_SINCE) as usize;
    for (i, step) in steps.iter().enumerate().skip(first) {
        let from = MIGRATED_SINCE + i as u32;
        tracing::info!(from, to = from + 1, "migrating the replica's protocol data");
        step(tx)?;
    }
    tx.execute(
        &format!("UPDATE {PROTOCOL_STAMP} SET {VERSION} = ?1 WHERE {ID} = 1"),
        [MIGRATED_SINCE + steps.len() as u32],
    )?;
    Ok(())
}

fn stamped_protocol(conn: &Connection) -> Result<Option<u32>, StoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {VERSION} FROM {PROTOCOL_STAMP} WHERE {ID} = 1"),
            [],
            |r| r.get(0),
        )
        .optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps that each record that they ran.
    const TEST_STEPS: [ProtocolStep; 3] = [
        |tx| Ok(tx.execute("INSERT INTO ran VALUES (0)", []).map(drop)?),
        |tx| Ok(tx.execute("INSERT INTO ran VALUES (1)", []).map(drop)?),
        |tx| Ok(tx.execute("INSERT INTO ran VALUES (2)", []).map(drop)?),
    ];

    #[test]
    fn protocol_steps_run_from_the_stamp_on() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, Stamp::Check).unwrap();
        let tx = conn.transaction().unwrap();
        tx.execute_batch("CREATE TEMP TABLE ran (step INTEGER)")
            .unwrap();
        migrate_protocol(&tx, MIGRATED_SINCE + 1, &TEST_STEPS).unwrap();
        let ran: Vec<u32> = tx
            .prepare("SELECT step FROM ran ORDER BY rowid")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(ran, [1, 2], "from the stamp's step on, in order");
        assert_eq!(stamped_protocol(&tx).unwrap(), Some(MIGRATED_SINCE + 3));
    }
}

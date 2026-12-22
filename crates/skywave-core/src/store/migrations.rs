//! The replica's migrations: the schema's, by SQLite's `user_version`, then
//! the stored wire JSON's, by the protocol version stamped beside it (D43).
//! Both lists are append-only; a database from a newer build is refused.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use skywave_proto::{MIGRATED_SINCE, PROTOCOL_VERSION, SessionId};
use uuid::Uuid;

use super::{KEY_OTHER_ADDRESSES, KEY_SERVER_ADDRESS, StoreError, put_setting_in, uuid_col};
use crate::model::ServerAddress;

/// One schema migration: SQL, or code for what SQL cannot express.
enum Migration {
    Sql(&'static str),
    Code(fn(&Transaction<'_>) -> Result<(), StoreError>),
}
use Migration::{Code, Sql};

/// Schema migrations; entry `i` moves the schema from version `i` to `i + 1`.
/// The schema version is SQLite's `user_version`.
const MIGRATIONS: &[Migration] = &[
    Sql(r#"
CREATE TABLE events (
    seq INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL,
    event TEXT NOT NULL
);
CREATE INDEX events_by_session ON events (session_id, seq);

CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    workdir TEXT,
    state TEXT NOT NULL,
    pending_approvals TEXT NOT NULL,
    last_activity TEXT NOT NULL,
    last_seq INTEGER NOT NULL
);

CREATE TABLE cursor (
    id INTEGER PRIMARY KEY CHECK (id = 0),
    seq INTEGER NOT NULL
);
INSERT INTO cursor (id, seq) VALUES (0, 0);

CREATE TABLE outbox (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    command_id TEXT NOT NULL UNIQUE,
    command TEXT NOT NULL,
    sending INTEGER NOT NULL DEFAULT 0,
    result TEXT
);

CREATE TABLE blobs (
    id TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('not_downloaded', 'downloading', 'available')),
    got INTEGER,
    path TEXT
);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#),
    Sql(r#"
-- `SessionSummary::stopped`, backfilled from the stored log: a session is
-- stopped if its newest stop is newer than its newest message.
ALTER TABLE sessions ADD COLUMN stopped INTEGER NOT NULL DEFAULT 0;
UPDATE sessions SET stopped = 1 WHERE
    (SELECT MAX(seq) FROM events WHERE session_id = sessions.id
        AND json_extract(event, '$.kind.type') = 'session_stopped')
    > COALESCE((SELECT MAX(seq) FROM events WHERE session_id = sessions.id
        AND json_extract(event, '$.kind.type') = 'user_message'), 0);
"#),
    Sql(r#"
-- Delivery bookkeeping: how often a command was claimed for sending, when it
-- first was, and when the server answered. Any row that predates this may
-- already have gone out, so it counts as attempted.
ALTER TABLE outbox ADD COLUMN tries INTEGER NOT NULL DEFAULT 0;
ALTER TABLE outbox ADD COLUMN first_sent_at TEXT;
ALTER TABLE outbox ADD COLUMN answered_at TEXT;
UPDATE outbox SET tries = 1;
"#),
    Sql(r#"
-- Unsent messages, one per session; `cursor` counts Unicode scalar values.
CREATE TABLE drafts (
    session_id TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    cursor INTEGER NOT NULL
);
"#),
    Sql(r#"
-- `SessionSummary::notable`, backfilled from the stored log with the kinds
-- `projection::is_notable` counts: agent messages, approval requests, errors.
-- It ran on rows from before subagent events: none has a `parent`, so every
-- agent message there is the main agent's and counts.
ALTER TABLE sessions ADD COLUMN notable INTEGER NOT NULL DEFAULT 0;
UPDATE sessions SET notable = (SELECT COUNT(*) FROM events
    WHERE session_id = sessions.id
        AND (json_extract(event, '$.kind.type') IN ('agent_message', 'approval_requested')
            OR json_extract(event, '$.kind.type') = 'session_state_changed'
                AND json_extract(event, '$.kind.state') = 'errored'));

-- How far this device has read each session (D5: never synced). Everything
-- stored before this counts as read, so an upgrade shows nothing as new.
CREATE TABLE read_marks (
    session_id TEXT PRIMARY KEY,
    seq INTEGER NOT NULL,
    notable INTEGER NOT NULL
);
INSERT INTO read_marks (session_id, seq, notable) SELECT id, last_seq, notable FROM sessions;
"#),
    Sql(r#"
-- `SessionSummary::name` and `first_prompt`. A replica from before this
-- holds no renames, so `name` starts empty; `first_prompt` is backfilled
-- like `projection::first_line` cuts it: the first line of the session's
-- earliest non-blank message, leading whitespace skipped, at most 200 chars.
ALTER TABLE sessions ADD COLUMN name TEXT;
ALTER TABLE sessions ADD COLUMN first_prompt TEXT;
UPDATE sessions SET first_prompt = (
    SELECT substr(rtrim(substr(t, 1, instr(t || char(10), char(10)) - 1), char(32, 9, 13)), 1, 200)
    FROM (SELECT ltrim(json_extract(event, '$.kind.text'), char(32, 9, 10, 13)) AS t, seq
        FROM events
        WHERE session_id = sessions.id
            AND json_extract(event, '$.kind.type') = 'user_message')
    WHERE t != ''
    ORDER BY seq
    LIMIT 1);
"#),
    Sql(r#"
-- `SessionSummary::archived`. A replica from before this holds no archive
-- events, so every session starts active: nothing to backfill.
ALTER TABLE sessions ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
"#),
    Sql(r#"
-- `SessionSummary::usage` as JSON. A replica from before this holds no
-- turn usage events, so every session starts without: nothing to backfill.
ALTER TABLE sessions ADD COLUMN usage TEXT;
"#),
    Sql(r#"
-- Sessions deleted from this device only (D5, D6: they stay on the server).
-- Permanent: later events for one advance the cursor but are never stored.
CREATE TABLE deleted_sessions (
    session_id TEXT PRIMARY KEY,
    at TEXT NOT NULL
);
"#),
    Sql(r#"
-- Pending approvals this device alerted on or judged no news (D5: never
-- synced), so a restart alerts only for the rest. A row goes when its
-- approval stops pending. Everything pending before this counts as
-- alerted, so an upgrade alerts for nothing old.
CREATE TABLE alerted_approvals (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL
);
INSERT OR IGNORE INTO alerted_approvals (id, session_id)
    SELECT approval.value, sessions.id FROM sessions, json_each(sessions.pending_approvals) AS approval;
"#),
    Sql(r#"
-- The names of the server's devices, as its last `hello` listed them, so
-- the views name who answered or wrote while offline too.
CREATE TABLE devices (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL
);
"#),
    Sql(r#"
-- `SessionSummary::agent` as JSON, and the models of the newest
-- `ModelsOffered`. A replica from before this holds no such events, so
-- every session starts without: nothing to backfill.
ALTER TABLE sessions ADD COLUMN agent TEXT;
CREATE TABLE offered_models (
    id INTEGER PRIMARY KEY CHECK (id = 0),
    models TEXT NOT NULL
);
"#),
    Sql(r#"
-- Prompts saved to use again in any session (D5: never synced). `used`
-- orders them: higher was saved or used later.
CREATE TABLE snippets (
    id TEXT PRIMARY KEY,
    name TEXT,
    text TEXT NOT NULL,
    used INTEGER NOT NULL
);
"#),
    Sql(r#"
-- Session contexts (protocol v9). `SessionSummary::context`: a replica from
-- before this holds no context events, so every session is in its first
-- context, which has the session's id. Stored events and queued commands
-- are rewritten to the v9 shapes (no serde defaults): every event belongs
-- to its session's first context, which the server's own migration names
-- "start", and a queued message was written in it. The server's migration
-- makes that context current, so such a message is still accepted.
ALTER TABLE sessions ADD COLUMN context TEXT NOT NULL DEFAULT '';
UPDATE sessions SET context = id;
UPDATE events SET event = json_set(event, '$.context', session_id);
UPDATE events SET event = json_set(event, '$.kind.context_name', 'start')
    WHERE json_extract(event, '$.kind.type') = 'session_created';
UPDATE outbox SET command = json_set(command, '$.kind.context',
        json_extract(command, '$.kind.session_id'))
    WHERE json_extract(command, '$.kind.type') = 'send_message';
"#),
    Sql(r#"
-- `SessionSummary::work` as JSON (protocol v11). A replica from before this
-- holds no background work events, so every session starts with none:
-- nothing to backfill.
ALTER TABLE sessions ADD COLUMN work TEXT;
"#),
    Sql(r#"
-- Shell commands (protocol v14), all of it this device's (D5: never
-- synced). What each session's composer writes: a session with no row
-- writes to its agent.
CREATE TABLE composer_modes (
    session_id TEXT PRIMARY KEY,
    mode TEXT NOT NULL CHECK (mode IN ('agent', 'shell'))
);
-- A draft per session and composer mode; `when` is the condition a shell
-- draft runs on, `always` for an agent draft. SQLite cannot change a
-- primary key in place, so the table is rebuilt; every draft from before
-- this was written to the agent. Nothing else indexes or references it.
CREATE TABLE drafts_by_mode (
    session_id TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('agent', 'shell')),
    text TEXT NOT NULL,
    cursor INTEGER NOT NULL,
    "when" TEXT NOT NULL DEFAULT 'always'
        CHECK ("when" IN ('always', 'on_success', 'on_failure')),
    PRIMARY KEY (session_id, mode)
);
INSERT INTO drafts_by_mode (session_id, mode, text, cursor, "when")
    SELECT session_id, 'agent', text, cursor, 'always' FROM drafts;
DROP TABLE drafts;
ALTER TABLE drafts_by_mode RENAME TO drafts;
-- The composer a snippet is for; a text is saved once per kind. Every
-- snippet from before this was a prompt.
ALTER TABLE snippets ADD COLUMN kind TEXT NOT NULL DEFAULT 'agent'
    CHECK (kind IN ('agent', 'shell'));
"#),
    Sql(r#"
-- `TurnRecord`s: each `TurnUsage` event's figures by seq, what the usage
-- screen totals without replaying the log. `usage` is the `TurnUsage` as
-- JSON. Backfilled from the stored events.
CREATE TABLE turns (
    seq INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL,
    at TEXT NOT NULL,
    usage TEXT NOT NULL
);
INSERT INTO turns (seq, session_id, at, usage)
    SELECT seq, session_id, json_extract(event, '$.at'),
        json_remove(json_extract(event, '$.kind'), '$.type')
    FROM events WHERE json_extract(event, '$.kind.type') = 'turn_usage';
"#),
    Sql(r#"
-- The latest answer to each workdir read (`Store::put_workdir`): `path` as
-- requested, '' for changes; `result` the `ChangesResult`, `ListResult`,
-- `FileResult` or, since the migration that allows 'log', `LogResult` as JSON.
CREATE TABLE workdir_snapshots (
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('changes', 'list', 'file')),
    path TEXT NOT NULL,
    result TEXT NOT NULL CHECK (json_valid(result)),
    PRIMARY KEY (session_id, kind, path)
);
-- The blobs each stored answer names. A blob row goes once no ref names it,
-- whatever session or read: workdir blob ids are shared across sessions.
CREATE TABLE workdir_blob_refs (
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    path TEXT NOT NULL,
    blob_id TEXT NOT NULL,
    PRIMARY KEY (session_id, kind, path, blob_id)
);
CREATE INDEX workdir_blob_refs_by_blob ON workdir_blob_refs (blob_id);
"#),
    Sql(r#"
-- `SessionSummary::importing` (protocol v16): an adopted session whose
-- `ImportFinished` is not stored yet. A replica from before this holds no
-- events of v16, so no session is mid-import: nothing to backfill.
ALTER TABLE sessions ADD COLUMN importing INTEGER NOT NULL DEFAULT 0;
"#),
    Sql(r#"
-- `SessionSummary::adopted`: the outside conversation a session adopted, as
-- its `SessionCreated` names it (`from` of kind `agent`, protocol v12 on).
-- Backfilled from the stored log.
ALTER TABLE sessions ADD COLUMN adopted TEXT;
UPDATE sessions SET adopted = (SELECT json_extract(event, '$.kind.from.conversation')
    FROM events
    WHERE session_id = sessions.id
        AND json_extract(event, '$.kind.type') = 'session_created'
        AND json_extract(event, '$.kind.from.kind') = 'agent'
    ORDER BY seq
    LIMIT 1);
"#),
    Sql(r#"
-- The skywave_proto::PROTOCOL_VERSION whose wire JSON the replica's JSON
-- columns hold; one row, written by `migrate` when the replica is created
-- and only rewritten by `Store::reset_replica`. `IF NOT EXISTS`: the
-- migration tests rerun later migrations over a current schema.
CREATE TABLE IF NOT EXISTS protocol_stamp (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL
);
"#),
    Sql(r#"
-- The server log the replica holds (skywave_proto::LogId), and the run of
-- the server it last took a `hello` from (RunId), which the next `hello`
-- asks about; one row once a `hello` was taken, cleared with the replica.
-- `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS server_log (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    log_id TEXT NOT NULL,
    run_id TEXT NOT NULL
);
"#),
    Sql(r#"
-- The content hash a blob's download is checked against
-- (skywave_proto::BlobRef::sha256, lowercase hex): one row per `blobs` row,
-- inserted with it and deleted with it by the trigger. A table, not a
-- column, so this migration reruns over a current schema as the two above
-- do. A blob row without one (a replica from before hashes, whose events no
-- longer decode either) does not read, so the replica is reset.
CREATE TABLE IF NOT EXISTS blob_hashes (
    blob_id TEXT PRIMARY KEY,
    sha256 TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS blob_hashes_go_with_blobs AFTER DELETE ON blobs
BEGIN
    DELETE FROM blob_hashes WHERE blob_id = old.id;
END;
"#),
    Sql(r#"
-- What the server did to a blob (crate::BlobFate, JSON), folded from the
-- log's `BlobDeleted` and `BlobCropped` (protocol v23), with the seq of
-- that event. Cleared with the events. A replica from before this holds no
-- such events: nothing to backfill. `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS blob_fates (
    blob_id TEXT PRIMARY KEY,
    fate TEXT NOT NULL,
    seq INTEGER NOT NULL
);
"#),
    Sql(r#"
-- Why the download of a `not_downloaded` blob was given up
-- (BlobStatus::Failed), so a restart keeps it failed and `Eager` leaves it
-- until it is asked for again. Any other status written deletes the row,
-- as does the trigger with the blob's row. A table, not a state, so the
-- `blobs` CHECK stays and this reruns over a current schema; a replica
-- from before this kept failures in memory only: nothing to backfill.
CREATE TABLE IF NOT EXISTS blob_failures (
    blob_id TEXT PRIMARY KEY,
    reason TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS blob_failures_go_with_blobs AFTER DELETE ON blobs
BEGIN
    DELETE FROM blob_failures WHERE blob_id = old.id;
END;
"#),
    Sql(r#"
-- The latest answer to the usage limits read (`Store::put_usage_limits`,
-- protocol v27): one row, the `UsageLimitsResult` as JSON. Cleared with
-- the replica. A replica from before this never asked: nothing to
-- backfill. `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS usage_limits (
    id INTEGER PRIMARY KEY CHECK (id = 0),
    result TEXT NOT NULL CHECK (json_valid(result))
);
"#),
    Sql(r#"
-- `SessionSummary::last_message_seq`, the session list's order, backfilled
-- from the stored log: the session's newest message, else its first event.
ALTER TABLE sessions ADD COLUMN last_message_seq INTEGER NOT NULL DEFAULT 0;
UPDATE sessions SET last_message_seq = COALESCE(
    (SELECT MAX(seq) FROM events WHERE session_id = sessions.id
        AND json_extract(event, '$.kind.type') = 'user_message'),
    (SELECT MIN(seq) FROM events WHERE session_id = sessions.id),
    last_seq);
"#),
    Sql(r#"
-- What the server's last `hello` said of itself (crate::ServerFacts): one
-- row once a `hello` was taken, written whole by each and cleared with the
-- replica, so no fact of one server outlives a switch to another. Moved
-- from the `settings` rows that kept each fact apart; a flag stored as
-- anything but 'true' reads as false. Over a current schema those rows
-- are gone and nothing moves; `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS server_facts (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    shell_enabled INTEGER NOT NULL CHECK (shell_enabled IN (0, 1)),
    bypass_allowed INTEGER NOT NULL CHECK (bypass_allowed IN (0, 1)),
    login_expires TEXT,
    agent_login_offered INTEGER NOT NULL CHECK (agent_login_offered IN (0, 1)),
    agent_logged_out INTEGER NOT NULL CHECK (agent_logged_out IN (0, 1))
);
INSERT OR REPLACE INTO server_facts (id, shell_enabled, bypass_allowed, login_expires,
        agent_login_offered, agent_logged_out)
    SELECT 1,
        EXISTS (SELECT 1 FROM settings WHERE key = 'shell_enabled' AND value = 'true'),
        EXISTS (SELECT 1 FROM settings WHERE key = 'bypass_allowed' AND value = 'true'),
        (SELECT value FROM settings WHERE key = 'login_expires'),
        EXISTS (SELECT 1 FROM settings WHERE key = 'agent_login_offered' AND value = 'true'),
        EXISTS (SELECT 1 FROM settings WHERE key = 'agent_logged_out' AND value = 'true')
    WHERE EXISTS (SELECT 1 FROM settings WHERE key IN ('shell_enabled', 'bypass_allowed',
        'login_expires', 'agent_login_offered', 'agent_logged_out'));
DELETE FROM settings WHERE key IN ('shell_enabled', 'bypass_allowed', 'login_expires',
    'agent_login_offered', 'agent_logged_out');
"#),
    // The server addresses in their canonical form (`ServerAddress`).
    Code(canonicalize_server_addresses),
    Sql(r#"
-- The images a draft holds (`Store::attach_to_draft`). `attachments` keeps
-- each image once, by its sha256, with what the composer and the model need
-- of it; its bytes are its file under the data dir (`attachment_path`).
-- `draft_attachments` keeps a session's agent draft's images in `position`
-- order. A table of its own, not a column of `drafts`: a blank text deletes
-- the `drafts` row, and the images stay. A replica from before this held no
-- images: nothing to backfill. `IF NOT EXISTS` as above.
CREATE TABLE IF NOT EXISTS attachments (
    sha256 TEXT PRIMARY KEY,
    media_type TEXT NOT NULL CHECK (media_type IN ('png', 'jpeg', 'gif', 'webp')),
    size INTEGER NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS draft_attachments (
    session_id TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode = 'agent'),
    position INTEGER NOT NULL,
    sha256 TEXT NOT NULL REFERENCES attachments (sha256),
    PRIMARY KEY (session_id, mode, position)
);
"#),
    // The workdir commit log (`WorkdirAsk::Log`) is a fourth read kind. SQLite
    // keeps a column's CHECK as created, so `workdir_snapshots` is rebuilt
    // (create, copy, drop, rename) to allow 'log'. Its rows keep their kind
    // and path; no index, trigger or foreign key names the table.
    Sql(r#"
CREATE TABLE workdir_snapshots_with_log (
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('changes', 'list', 'file', 'log')),
    path TEXT NOT NULL,
    result TEXT NOT NULL CHECK (json_valid(result)),
    PRIMARY KEY (session_id, kind, path)
);
INSERT INTO workdir_snapshots_with_log (session_id, kind, path, result)
    SELECT session_id, kind, path, result FROM workdir_snapshots;
DROP TABLE workdir_snapshots;
ALTER TABLE workdir_snapshots_with_log RENAME TO workdir_snapshots;
"#),
    Sql(r#"
-- `SessionSummary::worktree` (protocol v32): the git worktree a session runs
-- in, as its `SessionCreated` names it. json_extract returns the object's JSON
-- text, which is what the column holds; NULL when the event has none.
-- Backfilled from the stored log.
ALTER TABLE sessions ADD COLUMN worktree TEXT;
UPDATE sessions SET worktree = (SELECT json_extract(event, '$.kind.worktree')
    FROM events
    WHERE session_id = sessions.id
        AND json_extract(event, '$.kind.type') = 'session_created'
    ORDER BY seq
    LIMIT 1);
"#),
    Sql(r#"
-- `SessionSummary::worktree_removed` (protocol v32): the session's worktree
-- was removed by `RemoveWorktree`. Backfilled from the stored log.
ALTER TABLE sessions ADD COLUMN worktree_removed INTEGER NOT NULL DEFAULT 0;
UPDATE sessions SET worktree_removed = EXISTS (SELECT 1 FROM events
    WHERE session_id = sessions.id
        AND json_extract(event, '$.kind.type') = 'worktree_removed');
"#),
    // A saved download's answer (protocol v36) is a fifth read kind. As for
    // 'log', `workdir_snapshots` is rebuilt (create, copy, drop, rename) to
    // allow 'download' in its CHECK; its rows keep their kind and path.
    Sql(r#"
CREATE TABLE workdir_snapshots_with_download (
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('changes', 'list', 'file', 'log', 'download')),
    path TEXT NOT NULL,
    result TEXT NOT NULL CHECK (json_valid(result)),
    PRIMARY KEY (session_id, kind, path)
);
INSERT INTO workdir_snapshots_with_download (session_id, kind, path, result)
    SELECT session_id, kind, path, result FROM workdir_snapshots;
DROP TABLE workdir_snapshots;
ALTER TABLE workdir_snapshots_with_download RENAME TO workdir_snapshots;
"#),
    // The non-image files a draft or a queued message carries (`OutboxFile`,
    // `Store::attach_file_to_draft`). Each one's copy is its file under the
    // data dir (`attachment_path`). `replace` is the hash of the file the user
    // agreed to replace; `existing` is the hash of the file the sender found
    // at `name`. Like `draft_attachments`, the draft's rows keep their order by
    // `position`. `IF NOT EXISTS` as the attachment tables above: a rewind that
    // only sets `user_version` leaves these tables in place.
    Sql(r#"
CREATE TABLE IF NOT EXISTS draft_files (
    session_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    replace TEXT,
    PRIMARY KEY (session_id, position),
    UNIQUE (session_id, name)
);
CREATE TABLE IF NOT EXISTS outbox_files (
    command_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    replace TEXT,
    existing TEXT,
    PRIMARY KEY (command_id, position)
);
"#),
    // `SessionSummary::safety_check`: on if the session's newest
    // `SafetyCheckSet` turned it on, off if it has none. Backfilled from the
    // stored log.
    Sql(r#"
ALTER TABLE sessions ADD COLUMN safety_check INTEGER NOT NULL DEFAULT 0;
UPDATE sessions SET safety_check = COALESCE((SELECT json_extract(event, '$.kind.on') FROM events
    WHERE session_id = sessions.id
        AND json_extract(event, '$.kind.type') = 'safety_check_set'
    ORDER BY seq DESC
    LIMIT 1), 0);
"#),
    // `SafetyRuleSet`: one row per distinct `words` (JSON array text), holding
    // the newest event's switch, the session it was logged in and its seq.
    // Backfilled from the stored log.
    Sql(r#"
CREATE TABLE safety_rules (
    words TEXT PRIMARY KEY,
    active INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    seq INTEGER NOT NULL
);
INSERT INTO safety_rules (words, active, session_id, seq)
SELECT json_extract(event, '$.kind.words'), json_extract(event, '$.kind.on'), session_id, seq
FROM events
WHERE json_extract(event, '$.kind.type') = 'safety_rule_set'
    AND seq IN (SELECT MAX(seq) FROM events
        WHERE json_extract(event, '$.kind.type') = 'safety_rule_set'
        GROUP BY json_extract(event, '$.kind.words'));
"#),
    // `ServerFacts::screen_enabled`. A replica migrated from before reads
    // "off" until the next `hello` rewrites the row.
    Sql(r#"
ALTER TABLE server_facts ADD COLUMN screen_enabled INTEGER NOT NULL DEFAULT 0
    CHECK (screen_enabled IN (0, 1));
"#),
    // `ServerFacts::transcribe_offered` (protocol v46). A replica migrated
    // from before reads "off" until the next `hello` rewrites the row.
    Sql(r#"
ALTER TABLE server_facts ADD COLUMN transcribe_offered INTEGER NOT NULL DEFAULT 0
    CHECK (transcribe_offered IN (0, 1));
"#),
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
        tx.query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            Ok(row.get_ref(0)?.as_str().ok().map(str::to_owned))
        })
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
        let mut stmt = tx.prepare(
            "SELECT command_id FROM outbox
             WHERE json_extract(command, '$.kind.type') = 'create_session'
               AND json_extract(command, '$.kind.session_id') IS NULL",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()?
    };
    for command_id in command_ids {
        let logged: Option<Uuid> = tx
            .query_row(
                "SELECT session_id FROM events
                 WHERE json_extract(event, '$.command_id') = ?1
                 LIMIT 1",
                [&command_id],
                |row| uuid_col(row, 0),
            )
            .optional()?;
        let session_id = logged.unwrap_or_else(|| SessionId::new().0);
        tx.execute(
            "UPDATE outbox SET command = json_set(command, '$.kind.session_id', ?2)
             WHERE command_id = ?1",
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
            Sql(script) => tx.execute_batch(script)?,
            Code(step) => step(tx)?,
        }
    }
    if let Some(protocol) = protocol {
        migrate_protocol(tx, protocol, &PROTOCOL_STEPS)?;
    }
    // A fresh replica, or one from before the stamp, gets this build's.
    tx.execute(
        "INSERT OR IGNORE INTO protocol_stamp (id, version) VALUES (1, ?1)",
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
        "UPDATE protocol_stamp SET version = ?1 WHERE id = 1",
        [MIGRATED_SINCE + steps.len() as u32],
    )?;
    Ok(())
}

fn stamped_protocol(conn: &Connection) -> Result<Option<u32>, StoreError> {
    Ok(conn
        .query_row("SELECT version FROM protocol_stamp WHERE id = 1", [], |r| {
            r.get(0)
        })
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

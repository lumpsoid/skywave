//! The local replica: one SQLite database in the core's data directory
//! (architecture.md "Client core", D6).
//!
//! Holds the replicated event log, projected session summaries, the outbox,
//! the pull cursor, blob rows, settings, the server's device names (from
//! `hello`), the latest answer to each workdir read and to the usage limits
//! read, and this device's
//! drafts, read
//! marks, locally deleted sessions and alerted approvals (D5: never
//! synced). Startup always reads everything back from here
//! ([`Store::load`]), so a cold start is the normal start.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use skywave_proto::{
    ApprovalId, BlobId, BlobRef, Command, CommandId, CommandKind, CommandResult, ContentHash,
    ContextId, DeviceId, DeviceInfo, Event, EventBatch, EventKind, ImageType, LogId, LogRun,
    MIGRATED_SINCE, ModelChoice, PROTOCOL_VERSION, PermissionMode, RunId, RunsSince, Seq,
    SessionId, UsageLimitsResult,
};
use uuid::Uuid;

use crate::attachment;
use crate::engine::projection::blob_refs;
use crate::model::{
    AttachedFile, AttachedImage, AttachmentRefusal, BlobFate, BlobPolicy, BlobRecord, BlobStatus,
    ComposerMode, Draft, LocalBlob, OutboxEntry, OutboxFile, OutboxStatus, PendingCrop, ReadMark,
    SafetyRule, ServerAddress, ServerAddresses, ServerFacts, SessionSummary, Settings, Snippet,
    SnippetId, TurnRecord,
};
use crate::shell_history::SHELL_HISTORY_MAX;
use crate::view::RunWhen;
use crate::workdir::{WorkdirAnswer, WorkdirAsk};

mod db;
mod device;
mod migrations;
pub(crate) mod schema;

pub use db::{DB_FILE, Db};
pub use device::{DeviceScan, DeviceScanStep};
pub use migrations::SCHEMA_VERSION;

use db::{ask_reclaimable_pages, connect};
use migrations::{Stamp, migrate, migrate_in};
use schema::*;

/// The files SQLite keeps beside [`DB_FILE`] in WAL mode.
const WAL_FILES: [&str; 2] = ["core.db-wal", "core.db-shm"];

/// Where [`Store::reset_replica`] builds a new database before renaming it
/// over [`DB_FILE`].
const FRESH_DB_FILE: &str = "core.db.new";
const FRESH_JOURNAL_FILE: &str = "core.db.new-journal";

/// Why the store failed, in the replica's words: SQLite's, serde's and the
/// file system's errors are turned into these where they arise, their cause
/// kept as text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// The database failed for a reason of the moment (a busy lock, I/O),
    /// not because of what it holds.
    #[error("the local database failed: {0}")]
    Database(String),
    /// A stored value no longer decodes, or the database file is damaged:
    /// this build cannot read the replica.
    #[error("the local data cannot be read: {0}")]
    Undecodable(String),
    /// The device's disk, or the user's quota, is full.
    #[error("the device's disk is full")]
    DiskFull,
    #[error("cannot create data directory {path}: {reason}")]
    DataDir { path: PathBuf, reason: String },
    #[error("database schema version {found} is newer than supported version {SCHEMA_VERSION}")]
    NewerSchema { found: i64 },
    /// The replica was written by a protocol version this build cannot
    /// migrate (older than `MIGRATED_SINCE`, or newer than its own), whose
    /// stored wire JSON it may not read; [`Store::reset_replica`] starts it
    /// again.
    #[error(
        "the replica was written for protocol version {found}, this build migrates versions {} to {current}",
        MIGRATED_SINCE
    )]
    ProtocolMismatch { found: u32, current: u32 },
    /// The replica breaks an invariant of its own schema.
    #[error("the replica is corrupt: {0}")]
    Corrupt(&'static str),
    /// Replacing the database file ([`Store::reset_replica`]) failed.
    #[error("cannot replace {path}: {reason}")]
    Replace { path: PathBuf, reason: String },
    /// The batch starts after `cursor + 1`; applying it would leave a hole.
    #[error("event batch from {from:?} leaves a gap after cursor {cursor:?}")]
    Gap { cursor: Seq, from: Seq },
    /// Seq 0 is "before everything" and never names an event.
    #[error("event batch starts at seq 0")]
    BatchFromZero,
    #[error("value {0} does not fit an SQLite integer")]
    OutOfRange(u64),
    /// [`Store::withdraw`] found no row it may delete: the command is gone
    /// or was accepted.
    #[error("command {0:?} cannot be withdrawn")]
    NotWithdrawable(CommandId),
    /// [`Store::requeue_replacing`] found no message refused for a file in the
    /// workdir: the command is gone, or refused for another reason.
    #[error("command {0:?} cannot be resent replacing its files")]
    NotResendable(CommandId),
    #[error("blob {0:?} is not known")]
    UnknownBlob(BlobId),
    #[error("path {0} is not valid UTF-8")]
    NonUtf8Path(PathBuf),
    /// [`Store::put_workdir`] was given an answer of another kind than its ask.
    #[error("a workdir answer of another kind than its ask")]
    WorkdirMismatch,
    /// The database keeps its free pages: turning it into one that gives them
    /// back failed when it was opened ([`Db::open`]).
    #[error(
        "the database cannot give its free space back until the app starts with more free disk"
    )]
    NotReclaimable,
}

impl StoreError {
    /// Whether the error says the replica itself cannot be read by this
    /// build — written by another protocol or schema version, a stored row
    /// that no longer decodes, or a damaged database file — as opposed to
    /// a failure of the moment (I/O, a busy lock) or of the call. Only
    /// [`Store::reset_replica`] gets past it.
    pub fn unreadable(&self) -> bool {
        match self {
            StoreError::ProtocolMismatch { .. }
            | StoreError::NewerSchema { .. }
            | StoreError::Corrupt(_)
            | StoreError::Undecodable(_) => true,
            StoreError::Database(_)
            | StoreError::DiskFull
            | StoreError::DataDir { .. }
            | StoreError::Replace { .. }
            | StoreError::Gap { .. }
            | StoreError::BatchFromZero
            | StoreError::OutOfRange(_)
            | StoreError::NotWithdrawable(_)
            | StoreError::NotResendable(_)
            | StoreError::UnknownBlob(_)
            | StoreError::NonUtf8Path(_)
            | StoreError::WorkdirMismatch
            | StoreError::NotReclaimable => false,
        }
    }

    /// Whether the write failed because the device's disk (or the user's
    /// quota) is full: SQLite's `SQLITE_FULL`, or a file the store writes
    /// failing as [`io_disk_full`] says.
    pub fn disk_full(&self) -> bool {
        *self == StoreError::DiskFull
    }

    /// A file system error at `path`: [`StoreError::DiskFull`] when it says
    /// the disk is full, else what `at` makes of its text.
    fn io(
        error: &std::io::Error,
        path: PathBuf,
        at: fn(PathBuf, String) -> StoreError,
    ) -> StoreError {
        if io_disk_full(error) {
            StoreError::DiskFull
        } else {
            at(path, error.to_string())
        }
    }

    /// Cannot create the data directory `path`.
    pub(crate) fn data_dir(path: PathBuf, error: &std::io::Error) -> StoreError {
        StoreError::io(error, path, |path, reason| StoreError::DataDir {
            path,
            reason,
        })
    }

    /// Cannot replace the file `path`.
    fn replace(path: PathBuf, error: &std::io::Error) -> StoreError {
        StoreError::io(error, path, |path, reason| StoreError::Replace {
            path,
            reason,
        })
    }
}

/// SQLite's error, sorted by what it says of the replica: a value that no
/// longer decodes and a damaged file are [`StoreError::Undecodable`], a
/// full disk is [`StoreError::DiskFull`], and the rest
/// [`StoreError::Database`].
impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> StoreError {
        use rusqlite::Error as Sql;
        use rusqlite::ErrorCode as Code;
        match &error {
            Sql::FromSqlConversionFailure(..)
            | Sql::InvalidColumnType(..)
            | Sql::IntegralValueOutOfRange(..)
            | Sql::QueryReturnedNoRows => StoreError::Undecodable(error.to_string()),
            Sql::SqliteFailure(failure, _) => match failure.code {
                Code::DatabaseCorrupt | Code::NotADatabase => {
                    StoreError::Undecodable(error.to_string())
                }
                Code::DiskFull => StoreError::DiskFull,
                _ => StoreError::Database(error.to_string()),
            },
            _ => StoreError::Database(error.to_string()),
        }
    }
}

/// Stored JSON that no longer decodes (or, never in practice, a value that
/// does not encode).
impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> StoreError {
        StoreError::Undecodable(error.to_string())
    }
}

/// Whether an I/O error says the device's disk is full: `ENOSPC`
/// (`StorageFull`) or a quota (`EDQUOT`, `QuotaExceeded`).
pub(crate) fn io_disk_full(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
    )
}

impl Settings {
    /// Takes in the stored row `key` = `value`; an error if this build
    /// cannot read the value. Keys written by a newer build are left alone,
    /// as are the server addresses an older build kept here, which opening
    /// the core moves into the pairing ([`Store::legacy_server_addresses`]).
    fn read(&mut self, key: &str, value: String) -> Result<(), StoreError> {
        if key == KEY_BLOB_POLICY {
            self.blob_policy = match value.as_str() {
                "eager" => BlobPolicy::Eager,
                "on_demand" => BlobPolicy::OnDemand,
                _ => {
                    return Err(bad_value(1, Type::Text, format!("blob policy {value:?}")).into());
                }
            }
        }
        if key == KEY_DEFAULT_MODE {
            self.default_mode = match value.as_str() {
                "ask" => Some(PermissionMode::Ask),
                "accept_edits" => Some(PermissionMode::AcceptEdits),
                "plan" => Some(PermissionMode::Plan),
                "auto" => Some(PermissionMode::Auto),
                "dont_ask" => Some(PermissionMode::DontAsk),
                "bypass" => Some(PermissionMode::Bypass),
                _ => {
                    return Err(bad_value(1, Type::Text, format!("default mode {value:?}")).into());
                }
            }
        }
        if key == KEY_DEFAULT_SAFETY_CHECK {
            self.default_safety_check = match value.as_str() {
                "on" => true,
                "off" => false,
                _ => {
                    return Err(bad_value(
                        1,
                        Type::Text,
                        format!("default safety check {value:?}"),
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    /// Whether [`read`](Settings::read) takes the row in.
    fn readable(key: &str, value: &str) -> bool {
        Settings::default().read(key, value.to_owned()).is_ok()
    }
}

/// What [`Store::take_server_log`] found.
#[cfg_attr(
    not(any(test, feature = "fakes")),
    expect(unreachable_pub, reason = "public to the tests above through `fakes`")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogCheck {
    /// The log holds everything the replica has seen of it.
    Continues,
    /// The log lost events the replica has seen, up to `seen`.
    Lost { seen: Seq },
}

/// What the outbox `result` column holds once a command is settled: the
/// server's answer, or a marker the core wrote itself. Both are objects
/// tagged `result`, so `json_extract(result, '$.result')` tells them apart.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Settled {
    Answered(CommandResult),
    Local(LocalResult),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum LocalResult {
    Undeliverable,
    AttachmentRefused { reason: AttachmentRefusal },
}

/// How many free pages one [`Store::reclaim_step`] gives back: 1 MiB at
/// SQLite's default page size.
const RECLAIM_STEP_PAGES: u32 = 256;

/// What a [`Store::reclaim_step`] left to do.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reclaim {
    /// Free pages are left: take another step.
    More,
    /// Every free page went back to the disk.
    Done,
}

/// How many events of hidden sessions one [`Store::purge_step`] deletes. A
/// session that ran beside others has its events all over the log, and just
/// after a start each is read from the disk: 100 take a phone up to 170 ms.
const PURGE_STEP_EVENTS: usize = 100;

/// Whether hidden sessions' events are left after a [`Store::purge_step`].
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purge {
    /// Some may be: take another step.
    More,
    /// None is.
    Done,
}

/// Result of a [`Store::purge_step`].
#[cfg_attr(
    not(any(test, feature = "fakes")),
    expect(unreachable_pub, reason = "public to the tests above through `fakes`")
)]
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purged {
    /// The blobs the deleted events named, whose files the caller removes.
    pub blobs: Vec<BlobId>,
    pub left: Purge,
}

/// Result of a [`Store::put_workdir`] that wrote.
#[cfg_attr(
    not(feature = "fakes"),
    expect(unreachable_pub, reason = "public to the tests above through `fakes`")
)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkdirStored {
    /// Blobs the answer names that the replica did not know, now registered
    /// as [`BlobStatus::NotDownloaded`].
    pub registered: Vec<BlobId>,
    /// Blobs the previous answer named that nothing names any more, whose
    /// rows are gone and whose files the caller removes.
    pub purged: Vec<BlobId>,
}

/// Result of [`Store::apply_batch`].
#[cfg_attr(
    not(any(test, feature = "fakes")),
    expect(unreachable_pub, reason = "public to the tests above through `fakes`")
)]
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// Cursor after the batch.
    pub cursor: Seq,
    /// Number of events newly stored; 0 when the batch was already applied.
    pub new_events: usize,
    /// Sessions whose summaries changed.
    pub sessions: Vec<SessionId>,
    /// Blobs first referenced by this batch, now registered as
    /// [`BlobStatus::NotDownloaded`], in log order; none the batch also
    /// purged, and none a [`local_crops`](Applied::local_crops) entry
    /// produces.
    pub blobs: Vec<BlobId>,
    /// Blobs the batch deleted or cropped away on the server whose rows are
    /// gone, and whose files (complete and partial) the caller removes.
    pub purged: Vec<BlobId>,
    /// Crops of held blobs the batch left pending, in log order: this
    /// device makes their `into` from the bytes it has.
    pub local_crops: Vec<PendingCrop>,
    /// Outbox commands still unanswered that the batch settled as accepted
    /// at the seq of their event, in log order.
    pub settled: Vec<(CommandId, Seq)>,
    /// Sessions whose server tombstone (`EventKind::SessionDeleted`) arrived
    /// in this batch, hidden as a local delete hides them.
    pub dropped: Vec<SessionId>,
    /// The workdir blobs that went with them, whose files the caller removes.
    pub dropped_blobs: Vec<BlobId>,
}

/// Everything the replica holds except the events themselves, as read on
/// startup.
#[cfg_attr(
    not(feature = "fakes"),
    expect(unreachable_pub, reason = "public to the tests above through `fakes`")
)]
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub cursor: Seq,
    /// Most recently active first.
    pub sessions: Vec<SessionSummary>,
    /// Oldest first.
    pub outbox: Vec<OutboxEntry>,
    /// The blobs that are not just registered ([`Store::local_blobs`]).
    pub blobs: Vec<LocalBlob>,
    /// What the server did to blobs, by the blob it names
    /// ([`Store::blob_fates`]).
    pub fates: HashMap<BlobId, BlobFate>,
    /// Crops this device still makes itself, in log order
    /// ([`Store::pending_crops`]).
    pub pending_crops: Vec<PendingCrop>,
    pub settings: Settings,
    pub drafts: HashMap<(SessionId, ComposerMode), Draft>,
    /// The images each session's agent draft holds, in order
    /// ([`Store::draft_images`]).
    pub draft_images: HashMap<SessionId, Vec<AttachedImage>>,
    /// The non-image files each session's agent draft holds, in order
    /// ([`Store::draft_files`]).
    pub draft_files: HashMap<SessionId, Vec<AttachedFile>>,
    /// Every known image's metadata, by its sha256 ([`Store::attachments`]).
    pub attachments: HashMap<ContentHash, AttachedImage>,
    /// Sessions whose composer does not write to the agent
    /// ([`Store::set_composer_mode`]).
    pub composer_modes: HashMap<SessionId, ComposerMode>,
    pub read_marks: HashMap<SessionId, ReadMark>,
    /// Sessions deleted from this device ([`Store::hide_sessions`]).
    pub deleted: HashSet<SessionId>,
    /// Pending approvals this device alerted on or judged no news
    /// ([`Store::mark_alerted`]).
    pub alerted: HashSet<ApprovalId>,
    /// The server's devices by name ([`Store::set_devices`]).
    pub devices: HashMap<DeviceId, String>,
    /// The models of the newest `ModelsOffered` in the log, in any session;
    /// empty until one comes.
    pub models: Vec<ModelChoice>,
    /// Every rule ever set, on or off, ordered by its newest event.
    pub safety_rules: Vec<SafetyRule>,
    /// This device's saved prompts, in no order ([`Store::set_snippet`]).
    pub snippets: Vec<Snippet>,
    /// Shell commands from every session, newest first, each once ([`Store::shell_history`]).
    pub shell_history: Vec<String>,
    /// Every stored turn's usage, in log order ([`Store::turns`]).
    pub turns: Vec<TurnRecord>,
    /// The latest stored answer to each workdir read
    /// ([`Store::put_workdir`]).
    pub workdirs: HashMap<WorkdirAsk, WorkdirAnswer>,
    /// The latest stored answer to the usage limits read
    /// ([`Store::put_usage_limits`]); `None` until one is.
    pub usage_limits: Option<UsageLimitsResult>,
}

/// Handle to the replica database.
#[cfg_attr(
    not(feature = "fakes"),
    expect(unreachable_pub, reason = "public to the tests above through `fakes`")
)]
pub struct Store {
    db: Db,
}

#[cfg_attr(
    not(feature = "fakes"),
    expect(unreachable_pub, reason = "public to the tests above through `fakes`")
)]
impl Store {
    /// Opens (creating if needed) the replica in `data_dir` and migrates it
    /// to the current schema.
    ///
    /// Takes no lock: the [`Core`](crate::Core) holds the data dir's
    /// ([`LOCK_FILE`](crate::lock::LOCK_FILE)). A bare store beside a live
    /// core is for inspecting the replica (tests).
    ///
    /// Commands left in `Sending` by a previous run go back to `Queued`:
    /// nothing is in flight after a restart, and the server dedups the
    /// resend (D7). Their `tries` are kept: they may have gone out.
    ///
    /// A replica stamped with an older `PROTOCOL_VERSION` since
    /// `MIGRATED_SINCE` is migrated to this build's; any other is refused
    /// with [`StoreError::ProtocolMismatch`] before anything reads it.
    ///
    /// Then collects the images nothing needs any more
    /// ([`Store::collect_attachments`]), and the files no image, draft or
    /// outbox entry needs. A failure there is logged and the open goes on.
    pub fn open(data_dir: &Path) -> Result<Store, StoreError> {
        let store = Store::over(Db::open(data_dir)?)?;
        store.collect_image_files(data_dir);
        // No transcription is under way yet: every recording is left over.
        crate::transcription::sweep(data_dir);
        Ok(store)
    }

    /// A replica that lives only in memory, for tests of components above
    /// the store.
    #[cfg(any(test, feature = "fakes"))]
    pub fn open_in_memory() -> Result<Store, StoreError> {
        Store::over(Db::open_in_memory()?)
    }

    /// The replica in `db`, with nothing in flight.
    fn over(db: Db) -> Result<Store, StoreError> {
        db.lock().execute(
            &format!("UPDATE {OUTBOX} SET {SENDING} = 0 WHERE {RESULT} IS NULL"),
            [],
        )?;
        Ok(Store { db })
    }

    /// Another handle on this store's one connection.
    pub(crate) fn db(&self) -> Db {
        self.db.clone()
    }

    /// Makes the replica in `data_dir` a fresh one for the same server,
    /// for a replica this build cannot read ([`StoreError::unreadable`]):
    /// the event log, session summaries, cursor, outbox, blob rows, stored
    /// workdir answers, offered models, safety rules and device names go, and the
    /// replica is stamped with this build's `PROTOCOL_VERSION`, so the
    /// next sync pulls the whole log again. What is this device's stays —
    /// settings (the server address with them), drafts, composer modes,
    /// snippets, read marks, local deletes and alerted approvals — as does
    /// the device identity, which lives beside the database.
    ///
    /// A settings row this build cannot read goes, with a warning.
    ///
    /// If even that cannot be done in place (the file is damaged, from a
    /// newer schema, or a kept row does not decode either), the database
    /// is replaced by a new one holding only the settings rows this build
    /// can read, built beside it and renamed over it, so a crash leaves
    /// either the old database or the whole new one. The caller holds the data dir's
    /// lock and removes the blob files.
    pub fn reset_replica(data_dir: &Path) -> Result<(), StoreError> {
        match clear_replica_at(data_dir) {
            Ok(()) => Ok(()),
            Err(err) if err.unreadable() => {
                tracing::warn!(%err, "cannot reset the replica in place; creating it again");
                recreate_replica(data_dir)
            }
            Err(err) => Err(err),
        }
    }

    /// Reads back the whole replica state except the event log.
    pub fn load(&self) -> Result<Snapshot, StoreError> {
        // Its guard must be gone before the next read locks.
        let deleted = read_deleted(&self.db.lock())?;
        Ok(Snapshot {
            cursor: self.cursor()?,
            sessions: self.sessions()?,
            outbox: self.outbox()?,
            blobs: self.local_blobs()?,
            fates: self.blob_fates()?,
            pending_crops: self.pending_crops()?,
            settings: self.settings()?,
            drafts: self.drafts()?,
            draft_images: self.draft_images()?,
            draft_files: self.draft_files()?,
            attachments: self.attachments()?,
            composer_modes: self.composer_modes()?,
            read_marks: self.read_marks()?,
            deleted,
            alerted: self.alerted()?,
            devices: self.devices()?,
            models: self.offered_models()?,
            safety_rules: self.safety_rules()?,
            snippets: self.snippets()?,
            shell_history: self.shell_history(SHELL_HISTORY_MAX)?,
            turns: self.turns()?,
            workdirs: self.workdirs()?,
            usage_limits: self.usage_limits()?,
        })
    }

    /// The models of the newest `ModelsOffered` stored; empty if none.
    pub fn offered_models(&self) -> Result<Vec<ModelChoice>, StoreError> {
        let json: Option<String> = self
            .db
            .lock()
            .query_row(
                &format!("SELECT {MODELS} FROM {OFFERED_MODELS} WHERE {ID} = 0"),
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default())
    }

    /// Every safety rule stored, in the order of their newest events.
    fn safety_rules(&self) -> Result<Vec<SafetyRule>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {WORDS}, {ACTIVE}, {SESSION_ID} FROM {SAFETY_RULES} ORDER BY {SEQ}"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(SafetyRule {
                words: json_col(row, 0)?,
                on: row.get(1)?,
                session_id: SessionId(uuid_col(row, 2)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ---- events, sessions, cursor -------------------------------------

    /// Seq of the newest applied event; [`Seq::ZERO`] for a fresh replica.
    pub fn cursor(&self) -> Result<Seq, StoreError> {
        read_cursor(&self.db.lock())
    }

    /// The run of the server the last `hello` taken came from
    /// ([`Store::take_server_log`]), to ask the next one about; `None`
    /// before the first.
    pub fn server_run(&self) -> Result<Option<RunId>, StoreError> {
        Ok(self
            .db
            .lock()
            .query_row(
                &format!("SELECT {RUN_ID} FROM {SERVER_LOG} WHERE {ID} = 1"),
                [],
                |row| Ok(RunId(uuid_col(row, 0)?)),
            )
            .optional()?)
    }

    /// Takes the log a `hello` reported, with its `head`, and says whether
    /// that log still holds what this replica has seen of it: the cursor,
    /// and the seq of every command the server accepted from this device
    /// that the pull may not have reached yet. The `hello` must have asked
    /// about [`Store::server_run`]. In one transaction: when it does, the
    /// log and run are kept for the next `hello`; when it does not, nothing
    /// is written.
    ///
    /// The log lost events this replica has seen (architecture.md, "A log
    /// that went backwards") when `head` is below what was seen; when it is
    /// another log than the one the replica holds; or when its record of
    /// runs no longer has the run last seen, or a run since started below
    /// what was seen: a run starts from the head the server found on disk,
    /// and within one log only the end of it can be lost. Equal is a clean
    /// restart. An unknown run is lost history even when everything seen
    /// may still be in the log: the record went back past that run, and
    /// nothing says how far. A replica that took no `hello` yet (fresh, or
    /// reset) has seen nothing to compare, beyond `head`; nor has one that
    /// has seen nothing.
    pub fn take_server_log(&mut self, head: Seq, log: &LogRun) -> Result<LogCheck, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let cursor = read_cursor(&tx)?;
        let accepted: Option<i64> = tx.query_row(
            &format!(
                "SELECT MAX(json_extract({RESULT}, '$.seq')) FROM {OUTBOX}
             WHERE json_extract({RESULT}, '$.result') = 'accepted'"
            ),
            [],
            |row| row.get(0),
        )?;
        let accepted = accepted.map_or(Ok(Seq::ZERO), |seq| {
            u64::try_from(seq)
                .map(Seq)
                .map_err(|_| StoreError::Corrupt("an accepted command's seq is negative"))
        })?;
        let seen = cursor.max(accepted);
        let held: Option<LogId> = tx
            .query_row(
                &format!("SELECT {LOG_ID} FROM {SERVER_LOG} WHERE {ID} = 1"),
                [],
                |row| Ok(LogId(uuid_col(row, 0)?)),
            )
            .optional()?;
        let lost = head < seen
            || (seen > Seq::ZERO
                && held.is_some_and(|held| {
                    held != log.log
                        || match log.since {
                            // Not answered about the run last seen: nothing
                            // vouches for it.
                            None | Some(RunsSince::Unknown) => true,
                            Some(RunsSince::Known { next_start }) => {
                                next_start.is_some_and(|start| start < seen)
                            }
                        }
                }));
        if lost {
            return Ok(LogCheck::Lost { seen });
        }
        tx.execute(
            &format!("INSERT INTO {SERVER_LOG} ({ID}, {LOG_ID}, {RUN_ID}) VALUES (1, ?1, ?2)
             ON CONFLICT ({ID}) DO UPDATE SET {LOG_ID} = excluded.{LOG_ID}, {RUN_ID} = excluded.{RUN_ID}"),
            params![log.log.0.to_string(), log.run.0.to_string()],
        )?;
        tx.commit()?;
        Ok(LogCheck::Continues)
    }

    /// Clears the replica for the same server after its log lost events
    /// this replica holds ([`Store::take_server_log`]): what
    /// [`Store::reset_replica`] clears goes, in one transaction, and what
    /// is this device's (settings, drafts, composer modes, snippets, read
    /// marks, local deletes, alerted approvals) stays. Returns the blobs
    /// that were known, whose files the caller removes.
    pub fn reset_for_lost_history(&mut self) -> Result<Vec<BlobId>, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let blobs = {
            let mut stmt = tx.prepare(&format!("SELECT {ID} FROM {BLOBS} ORDER BY {ID}"))?;
            let rows = stmt.query_map([], |row| Ok(BlobId(uuid_col(row, 0)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        clear_replica(&tx)?;
        tx.commit()?;
        Ok(blobs)
    }

    /// Stores the batch's new events, updates the session projection and
    /// registers referenced blobs, then advances the cursor — all in one
    /// transaction.
    ///
    /// Idempotent: events at or below the cursor are skipped, so replaying a
    /// batch or an overlapping range is a no-op for the old part. A batch
    /// starting after `cursor + 1` is rejected with [`StoreError::Gap`] and
    /// changes nothing.
    ///
    /// Approvals that stop pending leave the alerted ones
    /// ([`mark_alerted`](Store::mark_alerted)) in the same transaction.
    ///
    /// The log acknowledges commands too: an event naming an outbox command
    /// still unanswered settles it as `Accepted` at the event's seq,
    /// answered at `now` — what the reply would have recorded, had it been
    /// readable ([`record_result`](Store::record_result)). Whichever comes
    /// first is kept; the other changes nothing.
    ///
    /// A `BlobDeleted` or `BlobCropped` keeps the blob's fate
    /// ([`BlobFate`]), which says what to show instead. Its content is gone
    /// from the server, so a download of it cannot finish: the blob's row
    /// is purged ([`Applied::purged`]), unless a crop finds it held — its
    /// row `available`, or itself the `into` of a pending crop (a crop of a
    /// crop). A held blob keeps its row until the device made the crop's
    /// `into` from it ([`Applied::local_crops`], [`PendingCrop`]); that
    /// `into` registers but is left out of [`Applied::blobs`], so nothing
    /// fetches it eagerly. A blob purged also purges the blob of any crop
    /// pending to produce it. Otherwise a crop's `into` registers like any
    /// referenced blob. A blob with a fate never registers again.
    ///
    /// Events of a session deleted from this device advance the cursor but
    /// are not stored, project no summary and register no blob. Contiguity
    /// is the cursor's alone and events are read per session, so the holes
    /// they leave between stored events are harmless.
    ///
    /// A `SessionDeleted` tombstone hides its session as
    /// [`hide_sessions`](Store::hide_sessions) does, in this transaction and
    /// after the batch's own events of it are written, which
    /// [`purge_step`](Store::purge_step) then deletes with the rest. The
    /// session's later events in the batch are skipped, as those of a deleted
    /// one are, and no blob of it is in [`Applied::blobs`].
    pub fn apply_batch(
        &mut self,
        batch: &EventBatch,
        now: DateTime<Utc>,
    ) -> Result<Applied, StoreError> {
        if batch.from == Seq::ZERO {
            return Err(StoreError::BatchFromZero);
        }
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let cursor = read_cursor(&tx)?;
        if batch.from > cursor.next() {
            return Err(StoreError::Gap {
                cursor,
                from: batch.from,
            });
        }

        let mut deleted = read_deleted(&tx)?;
        let mut tombstoned: Vec<SessionId> = Vec::new();
        let mut touched: BTreeMap<SessionId, SessionSummary> = BTreeMap::new();
        let mut new_cursor = cursor;
        let mut new_events = 0;
        // Each with its session: one the batch deletes takes them along.
        let mut blobs: Vec<(SessionId, BlobId)> = Vec::new();
        let mut purged = Vec::new();
        let mut local_crops: Vec<(SessionId, PendingCrop)> = Vec::new();
        let mut settled = Vec::new();
        for (seq, event) in batch.iter().filter(|(seq, _)| *seq > cursor) {
            new_cursor = seq;
            if let Some(id) = event.command_id {
                let accepted = Settled::Answered(CommandResult::Accepted { seq });
                if settle_in(&tx, id, &accepted, now)? {
                    settled.push((id, seq));
                }
            }
            // Offered for every session, so kept whatever session said so.
            if let EventKind::ModelsOffered { models } = &event.kind {
                tx.execute(
                    &format!(
                        "INSERT INTO {OFFERED_MODELS} ({ID}, {MODELS}) VALUES (0, ?1)
                     ON CONFLICT ({ID}) DO UPDATE SET {MODELS} = excluded.{MODELS}"
                    ),
                    [to_json(models)?],
                )?;
            }
            // Kept whatever session said so, like offered models: the server
            // applies a rule in every session, deleted here or not.
            if let EventKind::SafetyRuleSet { words, on, .. } = &event.kind {
                tx.execute(
                    &format!("INSERT INTO {SAFETY_RULES} ({WORDS}, {ACTIVE}, {SESSION_ID}, {SEQ}) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT ({WORDS}) DO UPDATE SET
                         {ACTIVE} = excluded.{ACTIVE},
                         {SESSION_ID} = excluded.{SESSION_ID},
                         {SEQ} = excluded.{SEQ}"),
                    params![
                        to_json(words)?,
                        *on,
                        event.session_id.0.to_string(),
                        seq_sql(seq)?
                    ],
                )?;
            }
            if deleted.contains(&event.session_id) {
                continue;
            }
            // Later events of the session in this batch are skipped, and its
            // rows go once the batch's own are written.
            if matches!(event.kind, EventKind::SessionDeleted { .. }) {
                deleted.insert(event.session_id);
                tombstoned.push(event.session_id);
            }
            tx.execute(
                &format!("INSERT INTO {EVENTS} ({SEQ}, {SESSION_ID}, {EVENT}) VALUES (?1, ?2, ?3)"),
                params![
                    seq_sql(seq)?,
                    event.session_id.0.to_string(),
                    to_json(event)?
                ],
            )?;
            match touched.get_mut(&event.session_id) {
                Some(summary) => summary.apply(seq, event),
                None => {
                    let summary = match read_session(&tx, event.session_id)? {
                        Some(mut summary) => {
                            summary.apply(seq, event);
                            summary
                        }
                        None => SessionSummary::new(seq, event),
                    };
                    touched.insert(event.session_id, summary);
                }
            }
            // Decided before a crop's `into` registers below.
            for (blob, fate) in BlobFate::all(&event.kind) {
                let into = match &fate {
                    BlobFate::Cropped { into, .. } => Some(into.id),
                    BlobFate::Deleted { .. } => None,
                };
                let held = into.is_some() && blob_held(&tx, blob)?;
                put_fate(&tx, seq, blob, &fate)?;
                if let (true, Some(into)) = (held, into) {
                    local_crops.push((event.session_id, PendingCrop { into, from: blob }));
                } else {
                    for gone in purge_blob(&tx, blob)? {
                        blobs.retain(|(_, id)| *id != gone);
                        purged.push(gone);
                    }
                }
            }
            for blob in blob_refs(&event.kind) {
                if register_blob(&tx, blob)? {
                    blobs.push((event.session_id, blob.id));
                }
            }
            if let Some(turn) = TurnRecord::of(seq, event) {
                tx.execute(
                    &format!("INSERT INTO {TURNS} ({SEQ}, {SESSION_ID}, {AT}, {USAGE}) VALUES (?1, ?2, ?3, ?4)"),
                    params![
                        seq_sql(seq)?,
                        turn.session_id.0.to_string(),
                        turn.at.to_rfc3339(),
                        to_json(&turn.usage)?
                    ],
                )?;
            }
            if let EventKind::ShellRequested { command, .. } = &event.kind {
                tx.execute(
                    &format!("INSERT INTO {SHELL_COMMANDS} ({SEQ}, {SESSION_ID}, {COMMAND}) VALUES (?1, ?2, ?3)"),
                    params![seq_sql(seq)?, event.session_id.0.to_string(), command],
                )?;
            }
            new_events += 1;
        }
        for summary in touched.values() {
            write_session(&tx, summary)?;
            tx.execute(
                &format!(
                    "DELETE FROM {ALERTED_APPROVALS} WHERE {SESSION_ID} = ?1
                    AND {ID} NOT IN (SELECT value FROM json_each(?2))"
                ),
                params![
                    summary.id.0.to_string(),
                    to_json(&summary.pending_approvals)?
                ],
            )?;
        }
        // After the summaries are written: hiding removes the rows just
        // written for a tombstoned session.
        let dropped_blobs = if tombstoned.is_empty() {
            Vec::new()
        } else {
            hide_in(&tx, &tombstoned, now)?
        };
        if new_cursor != cursor {
            tx.execute(
                &format!("UPDATE {CURSOR} SET {SEQ} = ?1 WHERE {ID} = 0"),
                [seq_sql(new_cursor)?],
            )?;
        }
        tx.commit()?;
        // A later event of the batch may have purged a crop's `into`, and
        // with it the crop's blob; a dropped session's are about to go too.
        let kept = |session: SessionId, id: BlobId| {
            !purged.contains(&id) && !tombstoned.contains(&session)
        };
        let local_crops: Vec<PendingCrop> = local_crops
            .into_iter()
            .filter(|(session, crop)| kept(*session, crop.into) && kept(*session, crop.from))
            .map(|(_, crop)| crop)
            .collect();
        let blobs = blobs
            .into_iter()
            .filter(|(session, id)| {
                kept(*session, *id) && !local_crops.iter().any(|crop| crop.into == *id)
            })
            .map(|(_, id)| id)
            .collect();
        Ok(Applied {
            cursor: new_cursor,
            new_events,
            sessions: touched.into_keys().collect(),
            blobs,
            purged,
            local_crops,
            settled,
            dropped: tombstoned,
            dropped_blobs,
        })
    }

    /// All session summaries, most recently written to first.
    pub fn sessions(&self) -> Result<Vec<SessionSummary>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM {SESSIONS} ORDER BY {LAST_MESSAGE_SEQ} DESC",
            session_columns()
        ))?;
        let rows = stmt.query_map([], session_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    #[cfg(any(test, feature = "fakes"))]
    pub fn session(&self, id: SessionId) -> Result<Option<SessionSummary>, StoreError> {
        read_session(&self.db.lock(), id)
    }

    /// Hides sessions deleted from this device, all or none, in one short
    /// transaction: their summaries, shell commands, drafts and the drafts'
    /// images (the image files stay), read marks, alerted approvals,
    /// stored workdir answers and the commands naming them go, and a tombstone
    /// each keeps them out of the replica for good
    /// ([`apply_batch`](Store::apply_batch), [`put_workdir`](Store::put_workdir)).
    /// Their events, and the turns, blobs and fates of those, are left to
    /// [`purge_step`](Store::purge_step); no read gives them meanwhile
    /// ([`session_events`](Store::session_events), [`turns`](Store::turns)).
    /// Returns the workdir blobs no other session's answer still names, whose
    /// files the caller removes. Whether a session may go (archived, nothing
    /// pending) is the caller's rule.
    pub fn hide_sessions(
        &mut self,
        sessions: &[SessionId],
        now: DateTime<Utc>,
    ) -> Result<Vec<BlobId>, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let blobs = hide_in(&tx, sessions, now)?;
        tx.commit()?;
        Ok(blobs)
    }

    /// Deletes at most [`PURGE_STEP_EVENTS`] events of hidden sessions
    /// ([`hide_sessions`](Store::hide_sessions)), with their turns and the rows
    /// and fates of the blobs they name, in one transaction, so nobody waits long for the
    /// connection. Call it until it answers [`Purge::Done`]. A tombstone whose
    /// session still has events is all that says a purge is unfinished, so one
    /// cut off by a crash goes on whenever this is called next. An event that no
    /// longer decodes does not hold it back: it is logged and deleted with the
    /// rest, and a blob only it named keeps its row until a reset.
    pub fn purge_step(&mut self) -> Result<Purged, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let mut seqs: Vec<i64> = Vec::new();
        let mut blobs = Vec::new();
        {
            // `CROSS JOIN` keeps the tombstones outside: the index finds each
            // one's events, where the other way round reads the whole log.
            let mut stmt = tx.prepare(&format!(
                "SELECT e.{SEQ}, e.{EVENT} FROM {DELETED_SESSIONS} d
                 CROSS JOIN {EVENTS} e ON e.{SESSION_ID} = d.{SESSION_ID}
                 LIMIT {PURGE_STEP_EVENTS}"
            ))?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let seq = row.get(0)?;
                seqs.push(seq);
                // The blobs table has no session column: the events say which.
                match json_col::<Event>(row, 1) {
                    Ok(event) => blobs.extend(blob_refs(&event.kind).map(|blob| blob.id)),
                    Err(error) => {
                        tracing::warn!(seq, %error, "deleting an event that does not decode");
                    }
                }
            }
        }
        blobs.sort();
        blobs.dedup();
        {
            let mut row = tx.prepare(&format!("DELETE FROM {BLOBS} WHERE {ID} = ?1"))?;
            // The fates of its blobs: its events named every one, a crop's
            // `into` included.
            let mut fate = tx.prepare(&format!("DELETE FROM {BLOB_FATES} WHERE {BLOB_ID} = ?1"))?;
            for blob in &blobs {
                let id = blob.0.to_string();
                row.execute([&id])?;
                fate.execute([&id])?;
            }
            // A turn's usage is kept under its event's place in the log.
            let mut turn = tx.prepare(&format!("DELETE FROM {TURNS} WHERE {SEQ} = ?1"))?;
            let mut event = tx.prepare(&format!("DELETE FROM {EVENTS} WHERE {SEQ} = ?1"))?;
            for seq in &seqs {
                turn.execute([seq])?;
                event.execute([seq])?;
            }
        }
        tx.commit()?;
        let left = if seqs.len() < PURGE_STEP_EVENTS {
            Purge::Done
        } else {
            Purge::More
        };
        Ok(Purged { blobs, left })
    }

    /// Makes the replica a fresh one for another server, in one
    /// transaction: the event log, session summaries, cursor, outbox,
    /// stored workdir answers and blob rows the old server produced go, as
    /// do its device names, offered models and everything its `hello` said
    /// ([`ServerFacts`]), and so does what this device kept beside them —
    /// drafts and their images, composer modes, read marks, locally deleted
    /// sessions and alerted approvals. The settings — the blob policy, a
    /// preference of this device, and keys a newer build wrote — stay, as do
    /// snippets, this device's too. Returns the blobs that were known, whose
    /// files the caller removes.
    pub fn reset_for_server(&mut self) -> Result<Vec<BlobId>, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let blobs = {
            let mut stmt = tx.prepare(&format!("SELECT {ID} FROM {BLOBS} ORDER BY {ID}"))?;
            let rows = stmt.query_map([], |row| Ok(BlobId(uuid_col(row, 0)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        clear_replica(&tx)?;
        tx.execute_batch(&format!(
            "DELETE FROM {DRAFTS};
             DELETE FROM {DRAFT_ATTACHMENTS};
             DELETE FROM {DRAFT_FILES};
             DELETE FROM {COMPOSER_MODES};
             DELETE FROM {READ_MARKS};
             DELETE FROM {DELETED_SESSIONS};
             DELETE FROM {ALERTED_APPROVALS};"
        ))?;
        tx.commit()?;
        Ok(blobs)
    }

    /// Gives at most [`RECLAIM_STEP_PAGES`] of the database's free pages back
    /// to the disk, so nobody waits long for the connection. The last step
    /// truncates the WAL too. Call it until it answers [`Reclaim::Done`].
    pub fn reclaim_step(&mut self) -> Result<Reclaim, StoreError> {
        let conn = self.db.lock();
        let free = |conn: &Connection| -> rusqlite::Result<u64> {
            conn.query_row("PRAGMA freelist_count", [], |row| u64_col(row, 0))
        };
        let before = free(&conn)?;
        {
            // Each step of the statement frees one page: it must run to its end.
            let mut stmt =
                conn.prepare(&format!("PRAGMA incremental_vacuum({RECLAIM_STEP_PAGES})"))?;
            let mut rows = stmt.query([])?;
            while rows.next()?.is_some() {}
        }
        let left = free(&conn)?;
        if left > 0 && left < before {
            return Ok(Reclaim::More);
        }
        // The pragma answers a row (busy, log and checkpointed frames); a
        // reader still in the WAL only leaves it to the next checkpoint.
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        if left > 0 {
            return Err(StoreError::NotReclaimable);
        }
        Ok(Reclaim::Done)
    }

    /// Every stored turn's usage, in log order; none of a session deleted from
    /// this device, whose turns may still be there
    /// ([`purge_step`](Store::purge_step)).
    pub fn turns(&self) -> Result<Vec<TurnRecord>, StoreError> {
        let conn = self.db.lock();
        // Read once: a lookup in SQL for every turn is work each start does.
        let deleted = read_deleted(&conn)?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {SEQ}, {SESSION_ID}, {AT}, {USAGE} FROM {TURNS} ORDER BY {SEQ}"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(TurnRecord {
                seq: seq_col(row, 0)?,
                session_id: SessionId(uuid_col(row, 1)?),
                at: time_col(row, 2)?,
                usage: json_col(row, 3)?,
            })
        })?;
        let mut turns = rows.collect::<Result<Vec<_>, _>>()?;
        turns.retain(|turn| !deleted.contains(&turn.session_id));
        Ok(turns)
    }

    /// The session's events in log order; none of one deleted from this device,
    /// whose events may still be there ([`purge_step`](Store::purge_step)).
    pub fn session_events(&self, id: SessionId) -> Result<Vec<(Seq, Event)>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {SEQ}, {EVENT} FROM {EVENTS} WHERE {SESSION_ID} = ?1
             AND NOT EXISTS (SELECT 1 FROM {DELETED_SESSIONS} WHERE {SESSION_ID} = ?1)
             ORDER BY {SEQ}"
        ))?;
        let rows = stmt.query_map([id.0.to_string()], |row| {
            Ok((seq_col(row, 0)?, json_col(row, 1)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ---- outbox ---------------------------------------------------------

    /// Persists a command as `Queued`, with the non-image `files` it carries,
    /// in order. Enqueuing a [`CommandId`] that is already in the outbox
    /// changes nothing, the files included.
    ///
    /// A message also deletes its session's agent draft and the draft's
    /// images (their rows and files stay until nothing needs them, see
    /// [`Store::collect_attachments`]), and a
    /// shell run its shell draft, in the same transaction: a crash never
    /// leaves both the queued command and the draft it was written in, which
    /// would invite sending it twice.
    pub fn enqueue(&self, command: &Command, files: &[AttachedFile]) -> Result<(), StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        enqueue_in(&tx, command, files)?;
        tx.commit()?;
        Ok(())
    }

    /// Persists `commands` as [`Store::enqueue`] does, with no files, in
    /// one transaction: a refused one leaves none queued.
    pub fn enqueue_all(&self, commands: &[Command]) -> Result<(), StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        for command in commands {
            enqueue_in(&tx, command, &[])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Every outbox entry, oldest first, including finished ones.
    pub fn outbox(&self) -> Result<Vec<OutboxEntry>, StoreError> {
        self.query_outbox("")
    }

    /// Entries still awaiting a result, oldest first: the send order.
    pub fn pending_outbox(&self) -> Result<Vec<OutboxEntry>, StoreError> {
        self.query_outbox(&format!("WHERE {RESULT} IS NULL"))
    }

    fn query_outbox(&self, filter: &str) -> Result<Vec<OutboxEntry>, StoreError> {
        let conn = self.db.lock();
        let mut files = outbox_files(&conn)?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {COMMAND}, {SENDING}, {RESULT}, {TRIES}, {FIRST_SENT_AT}, {ANSWERED_AT}
             FROM {OUTBOX} {filter} ORDER BY {POSITION}"
        ))?;
        let rows = stmt.query_map([], |row| {
            let command: Command = json_col(row, 0)?;
            let files = files.remove(&command.id).unwrap_or_default();
            let sending: bool = row.get(1)?;
            let result: Option<Settled> = opt_json_col(row, 2)?;
            let status = match (result, sending) {
                (Some(Settled::Answered(result)), _) => OutboxStatus::Done(result),
                (Some(Settled::Local(LocalResult::Undeliverable)), _) => {
                    OutboxStatus::Undeliverable
                }
                (Some(Settled::Local(LocalResult::AttachmentRefused { reason })), _) => {
                    OutboxStatus::AttachmentRefused(reason)
                }
                (None, true) => OutboxStatus::Sending,
                (None, false) => OutboxStatus::Queued,
            };
            Ok(OutboxEntry {
                command,
                status,
                tries: row.get(3)?,
                first_sent_at: opt_time_col(row, 4)?,
                answered_at: opt_time_col(row, 5)?,
                files,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Claims a pending command for sending at `now`: marks it `Sending`,
    /// counts the try and keeps the first send time. The claim is durable
    /// when this returns (autocommit on a `synchronous = FULL` connection),
    /// so the server never sees a command whose `tries` is 0 on disk.
    /// `false` when there is nothing to send: the command is not in the
    /// outbox or already answered.
    pub fn claim_send(&self, id: CommandId, now: DateTime<Utc>) -> Result<bool, StoreError> {
        let changed = self.db.lock().execute(
            &format!(
                "UPDATE {OUTBOX} SET {SENDING} = 1, {TRIES} = {TRIES} + 1,
                 {FIRST_SENT_AT} = COALESCE({FIRST_SENT_AT}, ?2)
             WHERE {COMMAND_ID} = ?1 AND {RESULT} IS NULL"
            ),
            params![id.0.to_string(), now.to_rfc3339()],
        )?;
        Ok(changed == 1)
    }

    /// Records the server's answer, received at `now`. The first recorded
    /// result is kept; the server returns the same one for every resend
    /// anyway. `false` when nothing changed: the command was already
    /// settled, or is not in the outbox.
    pub fn record_result(
        &self,
        id: CommandId,
        result: &CommandResult,
        now: DateTime<Utc>,
    ) -> Result<bool, StoreError> {
        settle_in(&self.db.lock(), id, &Settled::Answered(result.clone()), now)
    }

    /// Gives up on a command the server refused without an answer, at
    /// `now` ([`OutboxStatus::Undeliverable`]). Like an answer, it is final
    /// and the first one is kept; `false` when nothing changed, as for
    /// [`record_result`](Store::record_result).
    pub fn record_undeliverable(
        &self,
        id: CommandId,
        now: DateTime<Utc>,
    ) -> Result<bool, StoreError> {
        settle_in(
            &self.db.lock(),
            id,
            &Settled::Local(LocalResult::Undeliverable),
            now,
        )
    }

    /// Gives up on a message whose image the outbox could not stage, at
    /// `now` ([`OutboxStatus::AttachmentRefused`]). Like an answer, it is
    /// final and the first one is kept; `false` when nothing changed, as for
    /// [`record_result`](Store::record_result).
    pub fn record_attachment_refused(
        &self,
        id: CommandId,
        reason: AttachmentRefusal,
        now: DateTime<Utc>,
    ) -> Result<bool, StoreError> {
        settle_in(
            &self.db.lock(),
            id,
            &Settled::Local(LocalResult::AttachmentRefused { reason }),
            now,
        )
    }

    /// Gives up on a message whose file `position` is already in the
    /// workdir with other content, at `now` ([`AttachmentRefusal::FileExists`]),
    /// and keeps `existing`, the hash found there, on that file. Settles the
    /// entry as [`record_attachment_refused`](Store::record_attachment_refused)
    /// does; `false` when nothing changed, and the file keeps its hash.
    pub fn record_file_exists(
        &self,
        id: CommandId,
        position: usize,
        existing: ContentHash,
        now: DateTime<Utc>,
    ) -> Result<bool, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let settled = settle_in(
            &tx,
            id,
            &Settled::Local(LocalResult::AttachmentRefused {
                reason: AttachmentRefusal::FileExists,
            }),
            now,
        )?;
        if settled {
            tx.execute(
                &format!(
                    "UPDATE {OUTBOX_FILES} SET {EXISTING} = ?3
                 WHERE {COMMAND_ID} = ?1 AND {POSITION} = ?2"
                ),
                params![
                    id.0.to_string(),
                    u64_sql(position as u64)?,
                    existing.to_hex()
                ],
            )?;
        }
        tx.commit()?;
        Ok(settled)
    }

    /// Requeues a message refused with [`AttachmentRefusal::FileExists`] to
    /// go out again, keeping its place in the outbox. Its refusal and the
    /// hashes found for its files are cleared, and each `(position, hash)` of
    /// `replaces` becomes that file's `replace`, so the sender overwrites the
    /// file found there. All of it is one transaction. `false` when nothing
    /// changed: the command is not in the outbox or not refused that way, and
    /// nothing is written.
    pub fn requeue_replacing(
        &self,
        id: CommandId,
        replaces: &[(usize, ContentHash)],
    ) -> Result<bool, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let requeued = tx.execute(
            &format!(
                "UPDATE {OUTBOX} SET {RESULT} = NULL, {SENDING} = 0, {ANSWERED_AT} = NULL
             WHERE {COMMAND_ID} = ?1
                AND json_extract({RESULT}, '$.result') = 'attachment_refused'
                AND json_extract({RESULT}, '$.reason') = 'file_exists'"
            ),
            [id.0.to_string()],
        )?;
        if requeued == 0 {
            return Ok(false);
        }
        for (position, hash) in replaces {
            tx.execute(
                &format!(
                    "UPDATE {OUTBOX_FILES} SET {REPLACE} = ?3, {EXISTING} = NULL
                 WHERE {COMMAND_ID} = ?1 AND {POSITION} = ?2"
                ),
                params![id.0.to_string(), u64_sql(*position as u64)?, hash.to_hex()],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Takes a command back: deletes it from the outbox if the server has
    /// not answered it or refused it (or its request), and keeps `draft` as
    /// its session's draft in that mode. With `images`, the session's agent
    /// draft images become these hashes, in order, too. All of it is one
    /// transaction, so a crash keeps the text and the images in exactly one
    /// place. An accepted command stays and the call fails with
    /// [`StoreError::NotWithdrawable`], writing nothing. One already sent may
    /// still reach the server ([`OutboxEntry::discardable`]). With `files`,
    /// the session's agent draft files become these, in order, as the images
    /// do; the entry's own files go with it.
    pub fn withdraw(
        &self,
        id: CommandId,
        draft: Option<((SessionId, ComposerMode), &Draft)>,
        images: Option<(SessionId, &[ContentHash])>,
        files: Option<(SessionId, &[AttachedFile])>,
    ) -> Result<(), StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        delete_withdrawn(&tx, id)?;
        if let Some((key, draft)) = draft {
            upsert_draft(&tx, key, draft)?;
        }
        if let Some((session_id, hashes)) = images {
            let session = session_id.0.to_string();
            tx.execute(
                &format!(
                    "DELETE FROM {DRAFT_ATTACHMENTS} WHERE {SESSION_ID} = ?1 AND {MODE} = 'agent'"
                ),
                [&session],
            )?;
            for (position, hash) in hashes.iter().enumerate() {
                tx.execute(
                    &format!("INSERT INTO {DRAFT_ATTACHMENTS} ({SESSION_ID}, {MODE}, {POSITION}, {SHA256})
                     VALUES (?1, 'agent', ?2, ?3)"),
                    params![session, u64_sql(position as u64)?, hash.to_hex()],
                )?;
            }
        }
        if let Some((session_id, file_list)) = files {
            let session = session_id.0.to_string();
            tx.execute(
                &format!("DELETE FROM {DRAFT_FILES} WHERE {SESSION_ID} = ?1"),
                [&session],
            )?;
            for (position, file) in file_list.iter().enumerate() {
                tx.execute(
                    &format!("INSERT INTO {DRAFT_FILES} ({SESSION_ID}, {POSITION}, {SHA256}, {NAME}, {SIZE}, {REPLACE})
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)"),
                    params![
                        session,
                        u64_sql(position as u64)?,
                        file.sha256.to_hex(),
                        file.name,
                        u64_sql(file.size)?,
                        file.replace.map(|hash| hash.to_hex()),
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Takes several commands back, as [`withdraw`](Self::withdraw) does
    /// one without a draft, in one transaction: all of them go, or, if any
    /// is accepted or gone, none does and the call fails with
    /// [`StoreError::NotWithdrawable`] for that one.
    pub fn withdraw_all(&self, ids: &[CommandId]) -> Result<(), StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        for &id in ids {
            delete_withdrawn(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---- blobs ------------------------------------------------------------

    /// Every blob the replica knows of, event and workdir ones alike, by id.
    /// It reads a row per blob the log ever named: at startup, take
    /// [`local_blobs`](Store::local_blobs).
    pub fn blobs(&self) -> Result<Vec<LocalBlob>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM {BLOBS} ORDER BY {ID}",
            local_blob_columns()
        ))?;
        let rows = stmt.query_map([], local_blob_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The blobs whose status is not [`BlobStatus::NotDownloaded`], by id:
    /// those with a file on this device, and those given up. Any other blob
    /// the replica knows is as its event or workdir answer registered it.
    pub fn local_blobs(&self) -> Result<Vec<LocalBlob>, StoreError> {
        let conn = self.db.lock();
        let columns = local_blob_columns();
        // A failed blob's row looks like one never asked for: its reason,
        // in a table of its own, tells. `INDEXED BY` makes a query the index
        // can't serve an error, not a scan of every blob.
        let mut stmt = conn.prepare(&format!(
            "SELECT {columns} FROM {BLOBS} INDEXED BY {LOCAL_BLOBS}
             WHERE {STATE} <> 'not_downloaded' OR {GOT} IS NOT NULL
             UNION ALL
             SELECT {columns} FROM {BLOBS}
             WHERE {ID} IN (SELECT {BLOB_ID} FROM {BLOB_FAILURES})
             ORDER BY 1"
        ))?;
        let rows = stmt.query_map([], local_blob_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Whether the replica knows `id`, registered or fated: a batch that
    /// references it cannot register it again.
    pub(crate) fn knows_blob(&self, id: BlobId) -> Result<bool, StoreError> {
        Ok(self.db.lock().query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM {BLOBS} WHERE {ID} = ?1)
                     OR EXISTS (SELECT 1 FROM {BLOB_FATES} WHERE {BLOB_ID} = ?1)"
            ),
            [id.0.to_string()],
            |row| row.get(0),
        )?)
    }

    /// What the server did to blobs, by the blob each fate names: folded
    /// from the log's `BlobDeleted` and `BlobCropped`
    /// ([`apply_batch`](Store::apply_batch)).
    pub fn blob_fates(&self) -> Result<HashMap<BlobId, BlobFate>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!("SELECT {BLOB_ID}, {FATE} FROM {BLOB_FATES}"))?;
        let rows = stmt.query_map([], |row| Ok((BlobId(uuid_col(row, 0)?), json_col(row, 1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// What the server did to `blob`, if anything.
    pub fn blob_fate(&self, blob: BlobId) -> Result<Option<BlobFate>, StoreError> {
        Ok(self
            .db
            .lock()
            .query_row(
                &format!("SELECT {FATE} FROM {BLOB_FATES} WHERE {BLOB_ID} = ?1"),
                [blob.0.to_string()],
                |row| json_col(row, 0),
            )
            .optional()?)
    }

    /// The crops this device still makes itself, in log order: a `Cropped`
    /// fate whose blob still has a row ([`apply_batch`](Store::apply_batch)).
    pub fn pending_crops(&self) -> Result<Vec<PendingCrop>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT from_id, into_id FROM ({}) ORDER BY {SEQ}",
            pending_crops_sql()
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(PendingCrop {
                from: BlobId(uuid_col(row, 0)?),
                into: BlobId(uuid_col(row, 1)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The pending crop that makes `into`, if any.
    pub fn pending_crop_into(&self, into: BlobId) -> Result<Option<PendingCrop>, StoreError> {
        Ok(self
            .db
            .lock()
            .query_row(
                &format!(
                    "SELECT from_id FROM ({}) WHERE into_id = ?1",
                    pending_crops_sql()
                ),
                [into.0.to_string()],
                |row| {
                    Ok(PendingCrop {
                        into,
                        from: BlobId(uuid_col(row, 0)?),
                    })
                },
            )
            .optional()?)
    }

    /// The device made `crop`'s `into` or gave up on it: the blob it was
    /// made from goes. Returns the blobs whose rows went; none if the crop
    /// was no longer pending.
    pub fn end_local_crop(&mut self, crop: PendingCrop) -> Result<Vec<BlobId>, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let pending: bool = tx.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM ({})
                     WHERE from_id = ?1 AND into_id = ?2)",
                pending_crops_sql()
            ),
            [crop.from.0.to_string(), crop.into.0.to_string()],
            |row| row.get(0),
        )?;
        let purged = if pending {
            purge_blob(&tx, crop.from)?
        } else {
            Vec::new()
        };
        tx.commit()?;
        Ok(purged)
    }

    pub fn blob(&self, id: BlobId) -> Result<Option<BlobRecord>, StoreError> {
        Ok(self
            .db
            .lock()
            .query_row(
                &format!("SELECT {} FROM {BLOBS} WHERE {ID} = ?1", blob_columns()),
                [id.0.to_string()],
                blob_from_row,
            )
            .optional()?)
    }

    /// Writes `status` as `id`'s; a failure's reason goes to
    /// `blob_failures`, and any other status clears it, in one transaction.
    pub fn set_blob_status(&self, id: BlobId, status: &BlobStatus) -> Result<(), StoreError> {
        let (state, got, path) = match status {
            BlobStatus::NotDownloaded | BlobStatus::Failed { .. } => ("not_downloaded", None, None),
            BlobStatus::Downloading { got, path } => {
                ("downloading", Some(u64_sql(*got)?), Some(path_sql(path)?))
            }
            BlobStatus::Stopped { got, path } => (
                "not_downloaded",
                Some(u64_sql(*got)?),
                Some(path_sql(path)?),
            ),
            BlobStatus::Available { path } => ("available", None, Some(path_sql(path)?)),
        };
        let id_sql = id.0.to_string();
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let changed = tx.execute(
            &format!("UPDATE {BLOBS} SET {STATE} = ?2, {GOT} = ?3, {PATH} = ?4 WHERE {ID} = ?1"),
            params![id_sql, state, got, path],
        )?;
        if changed == 0 {
            return Err(StoreError::UnknownBlob(id));
        }
        tx.execute(
            &format!("DELETE FROM {BLOB_FAILURES} WHERE {BLOB_ID} = ?1"),
            [&id_sql],
        )?;
        if let BlobStatus::Failed { reason } = status {
            tx.execute(
                &format!("INSERT INTO {BLOB_FAILURES} ({BLOB_ID}, {REASON}) VALUES (?1, ?2)"),
                params![id_sql, reason],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Of these blobs, the ones not downloaded yet whose content is an image
    /// this device attached (its hash is an `attachments` row), with that
    /// image's hash: their bytes are on this device already.
    pub fn own_images(&self, ids: &[BlobId]) -> Result<Vec<(BlobId, ContentHash)>, StoreError> {
        let ids: Vec<String> = ids.iter().map(|id| id.0.to_string()).collect();
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT b.{ID}, h.{SHA256} FROM {BLOBS} b
                JOIN {BLOB_HASHES} h ON h.{BLOB_ID} = b.{ID}
                JOIN {ATTACHMENTS} a ON a.{SHA256} = h.{SHA256}
             WHERE b.{STATE} = 'not_downloaded' AND b.{ID} IN (SELECT value FROM json_each(?1))"
        ))?;
        let rows = stmt.query_map([to_json(&ids)?], |row| {
            let sha256: String = row.get(1)?;
            Ok((
                BlobId(uuid_col(row, 0)?),
                sha256.parse().map_err(|e| bad_value(1, Type::Text, e))?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ---- workdir answers ------------------------------------------------------

    /// Keeps `answer` as the latest to `ask`, in one transaction: it replaces
    /// the stored answer and the blobs it names, registers the blobs the
    /// replica did not know as [`BlobStatus::NotDownloaded`], and deletes
    /// the rows of the blobs the replaced answer named that no stored answer
    /// (any session, any read) names any more.
    ///
    /// Stores whatever it is given; which answers are worth keeping (not a
    /// `ChangesResult::Failed`) is the caller's rule. Writes nothing and
    /// returns `None` when `ask`'s session is not in the replica: no
    /// summary, or deleted from this device (an answer that was in flight
    /// across [`hide_sessions`](Store::hide_sessions) or
    /// [`reset_for_server`](Store::reset_for_server)).
    ///
    /// The registered blobs are not event blobs: they must not go through
    /// the blob queue's `registered`, which downloads eagerly.
    pub fn put_workdir(
        &mut self,
        ask: &WorkdirAsk,
        answer: &WorkdirAnswer,
    ) -> Result<Option<WorkdirStored>, StoreError> {
        if !answer.answers(ask) {
            return Err(StoreError::WorkdirMismatch);
        }
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let session = ask.session().0.to_string();
        let known: bool = tx.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM {SESSIONS} WHERE {ID} = ?1)
                AND NOT EXISTS (SELECT 1 FROM {DELETED_SESSIONS} WHERE {SESSION_ID} = ?1)"
            ),
            [&session],
            |row| row.get(0),
        )?;
        if !known {
            return Ok(None);
        }
        let key = params![session, ask.kind(), ask.path()];
        let result = match answer {
            WorkdirAnswer::Changes(result) => to_json(result)?,
            WorkdirAnswer::List(result) => to_json(result)?,
            WorkdirAnswer::File(result) => to_json(result)?,
            WorkdirAnswer::Log(result) => to_json(result)?,
        };
        tx.execute(
            &format!(
                "INSERT INTO {WORKDIR_SNAPSHOTS} ({SESSION_ID}, {KIND}, {PATH}, {RESULT})
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT ({SESSION_ID}, {KIND}, {PATH}) DO UPDATE SET {RESULT} = excluded.{RESULT}"
            ),
            params![session, ask.kind(), ask.path(), result],
        )?;
        let before: HashSet<BlobId> = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {BLOB_ID} FROM {WORKDIR_BLOB_REFS}
                 WHERE {SESSION_ID} = ?1 AND {KIND} = ?2 AND {PATH} = ?3"
            ))?;
            let rows = stmt.query_map(key, |row| Ok(BlobId(uuid_col(row, 0)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        tx.execute(
            &format!("DELETE FROM {WORKDIR_BLOB_REFS} WHERE {SESSION_ID} = ?1 AND {KIND} = ?2 AND {PATH} = ?3"),
            key,
        )?;
        let refs = answer.blob_refs();
        let mut stored = WorkdirStored::default();
        for blob in &refs {
            let id = blob.id.0.to_string();
            tx.execute(
                &format!(
                    "INSERT INTO {WORKDIR_BLOB_REFS} ({SESSION_ID}, {KIND}, {PATH}, {BLOB_ID})
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING"
                ),
                params![session, ask.kind(), ask.path(), id],
            )?;
            if register_blob(&tx, blob)? && !stored.registered.contains(&blob.id) {
                stored.registered.push(blob.id);
            }
        }
        let mut dropped: Vec<BlobId> = before
            .into_iter()
            .filter(|id| !refs.iter().any(|blob| blob.id == *id))
            .collect();
        dropped.sort();
        stored.purged = purge_workdir_blobs(&tx, &dropped)?;
        tx.commit()?;
        Ok(Some(stored))
    }

    /// Keeps `result` as the latest answer to the usage limits read,
    /// replacing the one before. Stores whatever it is given; which
    /// answers are worth keeping (not a `Failed`) is the caller's rule.
    pub fn put_usage_limits(&mut self, result: &UsageLimitsResult) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!(
                "INSERT INTO {USAGE_LIMITS} ({ID}, {RESULT}) VALUES (0, ?1)
             ON CONFLICT ({ID}) DO UPDATE SET {RESULT} = excluded.{RESULT}"
            ),
            [to_json(result)?],
        )?;
        Ok(())
    }

    /// The latest stored answer to the usage limits read; `None` until one
    /// is stored.
    pub fn usage_limits(&self) -> Result<Option<UsageLimitsResult>, StoreError> {
        let json: Option<String> = self
            .db
            .lock()
            .query_row(
                &format!("SELECT {RESULT} FROM {USAGE_LIMITS} WHERE {ID} = 0"),
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(json.as_deref().map(serde_json::from_str).transpose()?)
    }

    /// The latest stored answer to each workdir read.
    pub fn workdirs(&self) -> Result<HashMap<WorkdirAsk, WorkdirAnswer>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {SESSION_ID}, {KIND}, {PATH}, {RESULT} FROM {WORKDIR_SNAPSHOTS}"
        ))?;
        let rows = stmt.query_map([], |row| {
            let session = SessionId(uuid_col(row, 0)?);
            let kind: String = row.get(1)?;
            let path: String = row.get(2)?;
            let ask = WorkdirAsk::from_parts(session, &kind, path)
                .ok_or_else(|| bad_value(1, Type::Text, format!("workdir kind {kind:?}")))?;
            let answer = match ask {
                WorkdirAsk::Changes { .. } => WorkdirAnswer::Changes(json_col(row, 3)?),
                WorkdirAsk::List { .. } => WorkdirAnswer::List(json_col(row, 3)?),
                WorkdirAsk::File { .. } | WorkdirAsk::Download { .. } => {
                    WorkdirAnswer::File(json_col(row, 3)?)
                }
                WorkdirAsk::Log { .. } => WorkdirAnswer::Log(json_col(row, 3)?),
            };
            Ok((ask, answer))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ---- drafts -------------------------------------------------------------

    /// This device's unsent messages and shell commands, by session and
    /// composer mode.
    pub fn drafts(&self) -> Result<HashMap<(SessionId, ComposerMode), Draft>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            r#"SELECT {SESSION_ID}, {MODE}, {TEXT}, {DRAFT_CURSOR}, "{WHEN}" FROM {DRAFTS}"#
        ))?;
        let rows = stmt.query_map([], |row| {
            let cursor: i64 = row.get(3)?;
            let draft = Draft {
                text: row.get(2)?,
                cursor: usize::try_from(cursor).map_err(|e| bad_value(3, Type::Integer, e))?,
                when: when_col(row, 4)?,
            };
            Ok(((SessionId(uuid_col(row, 0)?), mode_col(row, 1)?), draft))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps `draft` as the session's unsent text in `mode`; `None` deletes
    /// it. The images of an agent draft stay either way
    /// ([`Store::attach_to_draft`]).
    pub fn set_draft(
        &self,
        session_id: SessionId,
        mode: ComposerMode,
        draft: Option<&Draft>,
    ) -> Result<(), StoreError> {
        match draft {
            Some(draft) => upsert_draft(&self.db.lock(), (session_id, mode), draft),
            None => {
                self.db.lock().execute(
                    &format!("DELETE FROM {DRAFTS} WHERE {SESSION_ID} = ?1 AND {MODE} = ?2"),
                    params![session_id.0.to_string(), mode_sql(mode)],
                )?;
                Ok(())
            }
        }
    }

    /// The images each session's agent draft holds, in the order they were
    /// attached.
    pub fn draft_images(&self) -> Result<HashMap<SessionId, Vec<AttachedImage>>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT d.{SESSION_ID}, a.{SHA256}, a.{MEDIA_TYPE}, a.{SIZE}, a.{WIDTH}, a.{HEIGHT}
             FROM {DRAFT_ATTACHMENTS} d JOIN {ATTACHMENTS} a ON a.{SHA256} = d.{SHA256}
             WHERE d.{MODE} = 'agent' ORDER BY d.{SESSION_ID}, d.{POSITION}"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok((SessionId(uuid_col(row, 0)?), attached_image_cols(row, 1)?))
        })?;
        let mut images: HashMap<SessionId, Vec<AttachedImage>> = HashMap::new();
        for row in rows {
            let (session_id, image) = row?;
            images.entry(session_id).or_default().push(image);
        }
        Ok(images)
    }

    /// Every image row, by sha256. A row outlives its draft: a queued
    /// message names its images by hash, so the model can show them again.
    pub fn attachments(&self) -> Result<HashMap<ContentHash, AttachedImage>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {SHA256}, {MEDIA_TYPE}, {SIZE}, {WIDTH}, {HEIGHT} FROM {ATTACHMENTS}"
        ))?;
        let rows = stmt.query_map([], |row| attached_image_cols(row, 0))?;
        let mut images = HashMap::new();
        for row in rows {
            let image = row?;
            images.insert(image.sha256, image);
        }
        Ok(images)
    }

    /// Attaches `image` to the session's agent draft, after its images, in
    /// one transaction. A draft holds an image at most once: one it already
    /// holds changes nothing. The image's row is made on first sight, at
    /// `now`; its file is the caller's to store (`attachment::store`).
    pub fn attach_to_draft(
        &self,
        session_id: SessionId,
        image: &AttachedImage,
        now: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let sha256 = image.sha256.to_hex();
        tx.execute(
            &format!("INSERT INTO {ATTACHMENTS} ({SHA256}, {MEDIA_TYPE}, {SIZE}, {WIDTH}, {HEIGHT}, {CREATED_AT})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT ({SHA256}) DO NOTHING"),
            params![
                sha256,
                image_type_sql(image.media_type),
                u64_sql(image.size)?,
                i64::from(image.width),
                i64::from(image.height),
                now.to_rfc3339()
            ],
        )?;
        let session = session_id.0.to_string();
        let held: bool = tx.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM {DRAFT_ATTACHMENTS}
                WHERE {SESSION_ID} = ?1 AND {MODE} = 'agent' AND {SHA256} = ?2)"
            ),
            params![session, sha256],
            |row| row.get(0),
        )?;
        if !held {
            tx.execute(
                &format!(
                    "INSERT INTO {DRAFT_ATTACHMENTS} ({SESSION_ID}, {MODE}, {POSITION}, {SHA256})
                 VALUES (?1, 'agent',
                    (SELECT COALESCE(MAX({POSITION}), -1) + 1 FROM {DRAFT_ATTACHMENTS}
                        WHERE {SESSION_ID} = ?1 AND {MODE} = 'agent'),
                    ?2)"
                ),
                params![session, sha256],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Takes the image with `sha256` off the session's agent draft. The
    /// other images keep their positions, and the image's row and file stay.
    pub fn detach_from_draft(
        &self,
        session_id: SessionId,
        sha256: ContentHash,
    ) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!(
                "DELETE FROM {DRAFT_ATTACHMENTS}
             WHERE {SESSION_ID} = ?1 AND {MODE} = 'agent' AND {SHA256} = ?2"
            ),
            params![session_id.0.to_string(), sha256.to_hex()],
        )?;
        Ok(())
    }

    /// The files each session's agent draft holds, in the order they were
    /// attached.
    pub fn draft_files(&self) -> Result<HashMap<SessionId, Vec<AttachedFile>>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {SESSION_ID}, {SHA256}, {NAME}, {SIZE}, {REPLACE} FROM {DRAFT_FILES}
             ORDER BY {SESSION_ID}, {POSITION}"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok((SessionId(uuid_col(row, 0)?), attached_file_cols(row, 1)?))
        })?;
        let mut files: HashMap<SessionId, Vec<AttachedFile>> = HashMap::new();
        for row in rows {
            let (session_id, file) = row?;
            files.entry(session_id).or_default().push(file);
        }
        Ok(files)
    }

    /// Attaches `file` to the session's agent draft, after its files. A draft
    /// holds one file per name: a file it already holds under `file.name`
    /// changes nothing.
    pub fn attach_file_to_draft(
        &self,
        session_id: SessionId,
        file: &AttachedFile,
    ) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!("INSERT INTO {DRAFT_FILES} ({SESSION_ID}, {POSITION}, {SHA256}, {NAME}, {SIZE}, {REPLACE})
             VALUES (?1,
                (SELECT COALESCE(MAX({POSITION}), -1) + 1 FROM {DRAFT_FILES} WHERE {SESSION_ID} = ?1),
                ?2, ?3, ?4, ?5)
             ON CONFLICT ({SESSION_ID}, {NAME}) DO NOTHING"),
            params![
                session_id.0.to_string(),
                file.sha256.to_hex(),
                file.name,
                u64_sql(file.size)?,
                file.replace.map(|hash| hash.to_hex()),
            ],
        )?;
        Ok(())
    }

    /// Takes the file called `name` off the session's agent draft. The other
    /// files keep their positions, and the file's copy stays until nothing
    /// needs it.
    pub fn detach_file_from_draft(
        &self,
        session_id: SessionId,
        name: &str,
    ) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!("DELETE FROM {DRAFT_FILES} WHERE {SESSION_ID} = ?1 AND {NAME} = ?2"),
            params![session_id.0.to_string(), name],
        )?;
        Ok(())
    }

    /// Deletes, in one transaction, the rows of the images nothing needs any
    /// more, and returns their hashes; their files are the caller's to remove.
    /// An image is still needed while one of these holds:
    /// - a draft holds it: it is one of the draft's images;
    /// - a message naming it is unsettled (`result` NULL): it may still be
    ///   posted;
    /// - a message naming it was rejected, undeliverable or refused its
    ///   attachment: Edit puts its images back into the draft;
    /// - a message naming it was accepted at a `seq` past the cursor: the
    ///   reply can settle it before the pull applies its event, and the
    ///   event's own-copy step needs the file.
    ///
    /// Nothing else keeps an image, so an image no longer needed is collected
    /// when the store opens, not by the detach or settle that freed it.
    pub fn collect_attachments(&self) -> Result<Vec<ContentHash>, StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        let hashes = {
            let mut stmt = tx.prepare(
                &format!("SELECT a.{SHA256} FROM {ATTACHMENTS} a
                 WHERE NOT EXISTS (SELECT 1 FROM {DRAFT_ATTACHMENTS} d WHERE d.{SHA256} = a.{SHA256})
                   AND NOT EXISTS (
                     SELECT 1 FROM {OUTBOX} o, json_each(o.{COMMAND}, '$.kind.attachments') j
                     WHERE j.value = a.{SHA256}
                       AND (o.{RESULT} IS NULL
                         OR json_extract(o.{RESULT}, '$.result')
                             IN ('rejected', 'undeliverable', 'attachment_refused')
                         OR (json_extract(o.{RESULT}, '$.result') = 'accepted'
                             AND json_extract(o.{RESULT}, '$.seq')
                                 > (SELECT {SEQ} FROM {CURSOR} WHERE {ID} = 0))))"),
            )?;
            let rows = stmt.query_map([], |row| {
                let sha256: String = row.get(0)?;
                sha256.parse().map_err(|e| bad_value(0, Type::Text, e))
            })?;
            rows.collect::<rusqlite::Result<Vec<ContentHash>>>()?
        };
        for hash in &hashes {
            tx.execute(
                &format!("DELETE FROM {ATTACHMENTS} WHERE {SHA256} = ?1"),
                [hash.to_hex()],
            )?;
        }
        tx.commit()?;
        Ok(hashes)
    }

    /// At open, with the data dir's lock held: removes the files of the
    /// images [`Store::collect_attachments`] frees, forgets the file rows of
    /// outbox entries that are gone, then removes every file nothing keeps
    /// ([`Store::kept_file_copies`]), the `.tmp-*` files included. Only at
    /// open: a file nothing keeps may be a write whose row is still to come.
    /// A failure is logged; the sweep runs only when the keep set could be
    /// read.
    fn collect_image_files(&self, data_dir: &Path) {
        match self.collect_attachments() {
            Ok(collected) => {
                for hash in collected {
                    attachment::remove(data_dir, hash);
                }
            }
            Err(error) => tracing::warn!(%error, "cannot collect the replica's images"),
        }
        let forgotten = self.db.lock().execute(
            &format!("DELETE FROM {OUTBOX_FILES} WHERE {COMMAND_ID} NOT IN (SELECT {COMMAND_ID} FROM {OUTBOX})"),
            [],
        );
        if let Err(error) = forgotten {
            tracing::warn!(%error, "cannot forget the files of gone outbox entries");
        }
        match self.kept_file_copies() {
            Ok(keep) => attachment::sweep(data_dir, &keep),
            Err(error) => tracing::warn!(%error, "cannot read the replica's files"),
        }
    }

    /// The sha256s of the file copies still needed: an image row's, a draft
    /// file's, and those of an outbox entry not yet accepted. A file of an
    /// accepted entry is not kept: the server has it.
    fn kept_file_copies(&self) -> Result<HashSet<ContentHash>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(
            &format!("SELECT {SHA256} FROM {ATTACHMENTS}
             UNION SELECT {SHA256} FROM {DRAFT_FILES}
             UNION SELECT f.{SHA256} FROM {OUTBOX_FILES} f JOIN {OUTBOX} o ON o.{COMMAND_ID} = f.{COMMAND_ID}
             WHERE o.{RESULT} IS NULL
                OR json_extract(o.{RESULT}, '$.result')
                    IN ('rejected', 'undeliverable', 'attachment_refused')"),
        )?;
        let rows = stmt.query_map([], |row| hash_col(row, 0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- composer modes -------------------------------------------------------

    /// What each session's composer writes, for the sessions whose is not
    /// [`ComposerMode::Agent`].
    pub fn composer_modes(&self) -> Result<HashMap<SessionId, ComposerMode>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {SESSION_ID}, {MODE} FROM {COMPOSER_MODES}"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok((SessionId(uuid_col(row, 0)?), mode_col(row, 1)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps what the session's composer writes.
    pub fn set_composer_mode(
        &self,
        session_id: SessionId,
        mode: ComposerMode,
    ) -> Result<(), StoreError> {
        let session = session_id.0.to_string();
        match mode {
            // No row is the agent.
            ComposerMode::Agent => self.db.lock().execute(
                &format!("DELETE FROM {COMPOSER_MODES} WHERE {SESSION_ID} = ?1"),
                [session],
            )?,
            ComposerMode::Shell => self.db.lock().execute(
                &format!(
                    "INSERT INTO {COMPOSER_MODES} ({SESSION_ID}, {MODE}) VALUES (?1, ?2)
                 ON CONFLICT ({SESSION_ID}) DO UPDATE SET {MODE} = excluded.{MODE}"
                ),
                params![session, mode_sql(mode)],
            )?,
        };
        Ok(())
    }

    /// Every shell command logged in any session, newest first, each once (its
    /// newest run), at most `limit`.
    pub fn shell_history(&self, limit: usize) -> Result<Vec<String>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COMMAND}, MAX({SEQ}) AS last FROM {SHELL_COMMANDS}
             GROUP BY {COMMAND} ORDER BY last DESC LIMIT ?1"
        ))?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map([limit], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ---- snippets -----------------------------------------------------------

    /// This device's saved prompts, in no order.
    pub fn snippets(&self) -> Result<Vec<Snippet>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {ID}, {NAME}, {TEXT}, {USED}, {KIND} FROM {SNIPPETS}"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(Snippet {
                id: SnippetId(uuid_col(row, 0)?),
                name: row.get(1)?,
                text: row.get(2)?,
                used: u64_col(row, 3)?,
                kind: mode_col(row, 4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps the snippet, replacing the one with its id.
    pub fn set_snippet(&self, snippet: &Snippet) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!("INSERT INTO {SNIPPETS} ({ID}, {NAME}, {TEXT}, {USED}, {KIND}) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT ({ID}) DO UPDATE SET
                {NAME} = excluded.{NAME}, {TEXT} = excluded.{TEXT}, {USED} = excluded.{USED},
                {KIND} = excluded.{KIND}"),
            params![
                snippet.id.0.to_string(),
                snippet.name,
                snippet.text,
                u64_sql(snippet.used)?,
                mode_sql(snippet.kind)
            ],
        )?;
        Ok(())
    }

    pub fn delete_snippet(&self, id: SnippetId) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!("DELETE FROM {SNIPPETS} WHERE {ID} = ?1"),
            [id.0.to_string()],
        )?;
        Ok(())
    }

    // ---- read marks -------------------------------------------------------

    /// How far this device has read each session.
    pub fn read_marks(&self) -> Result<HashMap<SessionId, ReadMark>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {SESSION_ID}, {SEQ}, {NOTABLE} FROM {READ_MARKS}"
        ))?;
        let rows = stmt.query_map([], |row| {
            let mark = ReadMark {
                seq: seq_col(row, 1)?,
                notable: u64_col(row, 2)?,
            };
            Ok((SessionId(uuid_col(row, 0)?), mark))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps `mark` as how far the session is read.
    pub fn set_read_mark(&self, session_id: SessionId, mark: ReadMark) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!("INSERT INTO {READ_MARKS} ({SESSION_ID}, {SEQ}, {NOTABLE}) VALUES (?1, ?2, ?3)
             ON CONFLICT ({SESSION_ID}) DO UPDATE SET {SEQ} = excluded.{SEQ}, {NOTABLE} = excluded.{NOTABLE}"),
            params![
                session_id.0.to_string(),
                seq_sql(mark.seq)?,
                u64_sql(mark.notable)?
            ],
        )?;
        Ok(())
    }

    // ---- alerted approvals ------------------------------------------------

    /// The pending approvals this device alerted on or judged no news.
    pub fn alerted(&self) -> Result<HashSet<ApprovalId>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!("SELECT {ID} FROM {ALERTED_APPROVALS}"))?;
        let rows = stmt.query_map([], |row| Ok(ApprovalId(uuid_col(row, 0)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps that these approvals, pending in their sessions, need no
    /// alert any more, in one transaction. The row goes again once the
    /// approval stops pending ([`apply_batch`](Store::apply_batch)) or its
    /// session is deleted here.
    pub fn mark_alerted(
        &mut self,
        approvals: &[(SessionId, ApprovalId)],
    ) -> Result<(), StoreError> {
        if approvals.is_empty() {
            return Ok(());
        }
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        for (session, approval) in approvals {
            tx.execute(
                &format!(
                    "INSERT INTO {ALERTED_APPROVALS} ({ID}, {SESSION_ID}) VALUES (?1, ?2)
                 ON CONFLICT ({ID}) DO NOTHING"
                ),
                params![approval.0.to_string(), session.0.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---- device names ---------------------------------------------------------

    /// The server's devices by name.
    pub fn devices(&self) -> Result<HashMap<DeviceId, String>, StoreError> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!("SELECT {ID}, {NAME} FROM {DEVICES}"))?;
        let rows = stmt.query_map([], |row| Ok((DeviceId(uuid_col(row, 0)?), row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps the server's device names, in one transaction. A device the
    /// server no longer lists keeps its last known name: old events still
    /// name it.
    pub fn set_devices(&mut self, devices: &[DeviceInfo]) -> Result<(), StoreError> {
        let mut conn = self.db.lock();
        let tx = conn.transaction()?;
        for device in devices {
            tx.execute(
                &format!(
                    "INSERT INTO {DEVICES} ({ID}, {NAME}) VALUES (?1, ?2)
                 ON CONFLICT ({ID}) DO UPDATE SET {NAME} = excluded.{NAME}"
                ),
                params![device.id.0.to_string(), device.name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---- settings -----------------------------------------------------------

    pub fn settings(&self) -> Result<Settings, StoreError> {
        let mut settings = Settings::default();
        let conn = self.db.lock();
        let mut stmt = conn.prepare(&format!("SELECT {KEY}, {VALUE} FROM {SETTINGS}"))?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let value: String = row.get(1)?;
            settings.read(&key, value)?;
        }
        settings.server = conn
            .query_row(
                &format!("SELECT {SHELL_ENABLED}, {BYPASS_ALLOWED}, {LOGIN_EXPIRES}, {AGENT_LOGIN_OFFERED},
                    {AGENT_LOGGED_OUT}, {SCREEN_ENABLED}, {TRANSCRIBE_OFFERED}
                 FROM {SERVER_FACTS} WHERE {ID} = 1"),
                [],
                |row| {
                    Ok(ServerFacts {
                        shell_enabled: row.get(0)?,
                        bypass_allowed: row.get(1)?,
                        login_expires: opt_time_col(row, 2)?,
                        agent_login_offered: row.get(3)?,
                        agent_logged_out: row.get(4)?,
                        screen_enabled: row.get(5)?,
                        transcribe_offered: row.get(6)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default();
        Ok(settings)
    }

    pub fn set_blob_policy(&self, policy: BlobPolicy) -> Result<(), StoreError> {
        let value = match policy {
            BlobPolicy::Eager => "eager",
            BlobPolicy::OnDemand => "on_demand",
        };
        self.put_setting(KEY_BLOB_POLICY, Some(value))
    }

    /// Keeps the permission mode new sessions start in; `None` deletes the
    /// row, the agent's own.
    pub fn set_default_mode(&self, mode: Option<PermissionMode>) -> Result<(), StoreError> {
        let value = mode.map(|mode| match mode {
            PermissionMode::Ask => "ask",
            PermissionMode::AcceptEdits => "accept_edits",
            PermissionMode::Plan => "plan",
            PermissionMode::Auto => "auto",
            PermissionMode::DontAsk => "dont_ask",
            PermissionMode::Bypass => "bypass",
        });
        self.put_setting(KEY_DEFAULT_MODE, value)
    }

    /// Keeps whether new sessions start with the safety check on.
    pub fn set_default_safety_check(&self, on: bool) -> Result<(), StoreError> {
        let value = if on { "on" } else { "off" };
        self.put_setting(KEY_DEFAULT_SAFETY_CHECK, Some(value))
    }

    /// The server addresses an older build kept among the settings, before
    /// they moved into the pairing ([`Pairing`](crate::Pairing)); `None`
    /// without a current address that parses. Read leniently, as only the
    /// move to the pairing reads them: an address that does not parse is
    /// left out, with the reason logged.
    pub(crate) fn legacy_server_addresses(&self) -> Result<Option<ServerAddresses>, StoreError> {
        let stored = |key: &str| -> rusqlite::Result<Option<String>> {
            self.db
                .lock()
                .query_row(
                    &format!("SELECT {VALUE} FROM {SETTINGS} WHERE {KEY} = ?1"),
                    [key],
                    |row| Ok(row.get_ref(0)?.as_str().ok().map(str::to_owned)),
                )
                .optional()
                .map(Option::flatten)
        };
        let parse = |text: &str| {
            ServerAddress::parse(text)
                .inspect_err(|error| {
                    tracing::warn!(%error, "dropping a stored server address that does not parse");
                })
                .ok()
        };
        let Some(current) = stored(KEY_SERVER_ADDRESS)?.as_deref().and_then(parse) else {
            return Ok(None);
        };
        let others = stored(KEY_OTHER_ADDRESSES)?
            .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
            .unwrap_or_default();
        Ok(Some(ServerAddresses::with_others(
            current,
            others.iter().filter_map(|text| parse(text)),
        )))
    }

    /// Drops the settings rows [`legacy_server_addresses`](Store::legacy_server_addresses)
    /// reads, once the pairing holds what they said.
    pub(crate) fn drop_legacy_server_addresses(&self) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!("DELETE FROM {SETTINGS} WHERE {KEY} IN (?1, ?2)"),
            [KEY_SERVER_ADDRESS, KEY_OTHER_ADDRESSES],
        )?;
        Ok(())
    }

    /// Keeps what the server's `hello` said of itself, replacing all it
    /// said before.
    pub fn set_server_facts(&self, facts: &ServerFacts) -> Result<(), StoreError> {
        self.db.lock().execute(
            &format!("INSERT INTO {SERVER_FACTS} ({ID}, {SHELL_ENABLED}, {BYPASS_ALLOWED}, {LOGIN_EXPIRES},
                 {AGENT_LOGIN_OFFERED}, {AGENT_LOGGED_OUT}, {SCREEN_ENABLED}, {TRANSCRIBE_OFFERED})
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT ({ID}) DO UPDATE SET {SHELL_ENABLED} = excluded.{SHELL_ENABLED},
                 {BYPASS_ALLOWED} = excluded.{BYPASS_ALLOWED},
                 {LOGIN_EXPIRES} = excluded.{LOGIN_EXPIRES},
                 {AGENT_LOGIN_OFFERED} = excluded.{AGENT_LOGIN_OFFERED},
                 {AGENT_LOGGED_OUT} = excluded.{AGENT_LOGGED_OUT},
                 {SCREEN_ENABLED} = excluded.{SCREEN_ENABLED},
                 {TRANSCRIBE_OFFERED} = excluded.{TRANSCRIBE_OFFERED}"),
            params![
                facts.shell_enabled,
                facts.bypass_allowed,
                facts.login_expires.map(|at| at.to_rfc3339()),
                facts.agent_login_offered,
                facts.agent_logged_out,
                facts.screen_enabled,
                facts.transcribe_offered,
            ],
        )?;
        Ok(())
    }

    fn put_setting(&self, key: &str, value: Option<&str>) -> Result<(), StoreError> {
        put_setting_in(&self.db.lock(), key, value)
    }
}

/// Writes the settings row `key`, deleting it when `value` is `None`.
fn put_setting_in(conn: &Connection, key: &str, value: Option<&str>) -> Result<(), StoreError> {
    match value {
        Some(value) => conn.execute(
            &format!(
                "INSERT INTO {SETTINGS} ({KEY}, {VALUE}) VALUES (?1, ?2)
             ON CONFLICT ({KEY}) DO UPDATE SET {VALUE} = excluded.{VALUE}"
            ),
            params![key, value],
        )?,
        None => conn.execute(&format!("DELETE FROM {SETTINGS} WHERE {KEY} = ?1"), [key])?,
    };
    Ok(())
}

const KEY_BLOB_POLICY: &str = "blob_policy";
const KEY_DEFAULT_MODE: &str = "default_mode";
const KEY_DEFAULT_SAFETY_CHECK: &str = "default_safety_check";
/// Where an older build kept the current server address, before it moved
/// into the pairing ([`Store::legacy_server_addresses`]).
const KEY_SERVER_ADDRESS: &str = "server_address";
/// The server's other addresses as an older build kept them, a JSON array;
/// absent when empty.
const KEY_OTHER_ADDRESSES: &str = "other_server_addresses";

/// Deletes what the server's log produced: the events and what is folded
/// from them, the cursor, the outbox, blob rows, stored workdir answers,
/// the stored usage limits, offered models, safety rules, the server's device
/// names and what its last `hello` said of itself ([`ServerFacts`]). What is this
/// device's alone is the caller's to keep or drop.
fn clear_replica(tx: &Transaction<'_>) -> Result<(), StoreError> {
    tx.execute_batch(&format!(
        "DELETE FROM {EVENTS};
         DELETE FROM {TURNS};
         DELETE FROM {SHELL_COMMANDS};
         DELETE FROM {SESSIONS};
         UPDATE {CURSOR} SET {SEQ} = 0 WHERE {ID} = 0;
         DELETE FROM {OUTBOX};
         DELETE FROM {OUTBOX_FILES};
         DELETE FROM {BLOBS};
         DELETE FROM {BLOB_FATES};
         DELETE FROM {DEVICES};
         DELETE FROM {OFFERED_MODELS};
         DELETE FROM {SAFETY_RULES};
         DELETE FROM {WORKDIR_SNAPSHOTS};
         DELETE FROM {WORKDIR_BLOB_REFS};
         DELETE FROM {USAGE_LIMITS};
         DELETE FROM {SERVER_LOG};
         DELETE FROM {SERVER_FACTS};"
    ))?;
    Ok(())
}

/// [`Store::reset_replica`] in place: migrates the schema without checking
/// the stamp, then in one transaction clears the replica, drops the
/// settings rows this build cannot read and restamps it, then reads back
/// what was kept, so a reset that leaves it unreadable fails.
fn clear_replica_at(data_dir: &Path) -> Result<(), StoreError> {
    let mut conn = connect(data_dir)?;
    migrate(&mut conn, Stamp::Ignore)?;
    let tx = conn.transaction()?;
    clear_replica(&tx)?;
    let mut unreadable = Vec::new();
    for (rowid, setting) in setting_rows(&tx)? {
        if setting.is_none() {
            unreadable.push(rowid);
        }
    }
    for rowid in unreadable {
        tracing::warn!(rowid, "dropping a setting this build cannot read");
        tx.execute(&format!("DELETE FROM {SETTINGS} WHERE rowid = ?1"), [rowid])?;
    }
    tx.execute(
        &format!(
            "INSERT INTO {PROTOCOL_STAMP} ({ID}, {VERSION}) VALUES (1, ?1)
         ON CONFLICT ({ID}) DO UPDATE SET {VERSION} = excluded.{VERSION}"
        ),
        [PROTOCOL_VERSION],
    )?;
    tx.commit()?;
    Store::over(Db::migrated(conn)?)?.load()?;
    Ok(())
}

/// A settings row's rowid, with its key and value if this build can read
/// them ([`Settings::readable`]).
type SettingRow = (i64, Option<(String, String)>);

/// Every settings row.
fn setting_rows(conn: &Connection) -> rusqlite::Result<Vec<SettingRow>> {
    let mut stmt = conn.prepare(&format!("SELECT rowid, {KEY}, {VALUE} FROM {SETTINGS}"))?;
    let rows = stmt.query_map([], |row| {
        let text = |idx| row.get_ref(idx).map(|v| v.as_str().ok().map(str::to_owned));
        let setting = match (text(1)?, text(2)?) {
            (Some(key), Some(value)) if Settings::readable(&key, &value) => Some((key, value)),
            _ => None,
        };
        Ok((row.get(0)?, setting))
    })?;
    rows.collect()
}

/// [`Store::reset_replica`] when the replica cannot be reset in place:
/// builds a new database beside it — schema, stamp and the old settings
/// this build can read, in one transaction — checks that it loads, and
/// renames it over [`DB_FILE`]. The old WAL files go just before the
/// rename, never after, so SQLite never replays old frames into the new
/// file; a crash before the rename leaves the old database, to reset again.
fn recreate_replica(data_dir: &Path) -> Result<(), StoreError> {
    let replace = |path: PathBuf| move |error| StoreError::replace(path, &error);
    let remove = |path: PathBuf| match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(StoreError::replace(path, &error)),
    };
    let settings = salvage_settings(data_dir);
    let fresh = data_dir.join(FRESH_DB_FILE);
    // Left by a reset that crashed before its rename; its hot journal
    // first, which SQLite would otherwise roll back into the new file.
    remove(data_dir.join(FRESH_JOURNAL_FILE))?;
    remove(fresh.clone())?;
    {
        // The default rollback journal: the file stands alone once closed.
        let mut conn = Connection::open(&fresh)?;
        ask_reclaimable_pages(&conn)?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        let tx = conn.transaction()?;
        migrate_in(&tx, Stamp::Check)?;
        for (key, value) in &settings {
            tx.execute(
                &format!("INSERT INTO {SETTINGS} ({KEY}, {VALUE}) VALUES (?1, ?2)"),
                params![key, value],
            )?;
        }
        tx.commit()?;
        Store::over(Db::migrated(conn)?)?.load()?;
    }
    for name in WAL_FILES {
        remove(data_dir.join(name))?;
    }
    let db = data_dir.join(DB_FILE);
    fs::rename(&fresh, &db).map_err(replace(db))?;
    Ok(())
}

/// The settings rows of the database in `data_dir` that this build can
/// read; the rest, or all if the table does not read, are lost.
fn salvage_settings(data_dir: &Path) -> Vec<(String, String)> {
    let read = || -> rusqlite::Result<Vec<SettingRow>> {
        setting_rows(&Connection::open(data_dir.join(DB_FILE))?)
    };
    match read() {
        Ok(rows) => {
            let lost = rows.iter().filter(|(_, s)| s.is_none()).count();
            if lost > 0 {
                tracing::warn!(lost, "dropping settings this build cannot read");
            }
            rows.into_iter()
                .filter_map(|(_, setting)| setting)
                .collect()
        }
        Err(error) => {
            tracing::warn!(%error, "cannot read the old settings; they are lost");
            Vec::new()
        }
    }
}

/// Settles the outbox command `id` as `settled` at `now`, unless it is
/// already settled; `false` when nothing changed, as also for a command not
/// in the outbox (another device's, or taken back).
fn settle_in(
    conn: &Connection,
    id: CommandId,
    settled: &Settled,
    now: DateTime<Utc>,
) -> Result<bool, StoreError> {
    let changed = conn
        .prepare_cached(&format!(
            "UPDATE {OUTBOX} SET {RESULT} = ?2, {SENDING} = 0, {ANSWERED_AT} = ?3
             WHERE {COMMAND_ID} = ?1 AND {RESULT} IS NULL"
        ))?
        .execute(params![
            id.0.to_string(),
            to_json(settled)?,
            now.to_rfc3339()
        ])?;
    Ok(changed == 1)
}

fn read_cursor(conn: &Connection) -> Result<Seq, StoreError> {
    Ok(conn.query_row(
        &format!("SELECT {SEQ} FROM {CURSOR} WHERE {ID} = 0"),
        [],
        |row| seq_col(row, 0),
    )?)
}

fn read_deleted(conn: &Connection) -> Result<HashSet<SessionId>, StoreError> {
    let mut stmt = conn.prepare(&format!("SELECT {SESSION_ID} FROM {DELETED_SESSIONS}"))?;
    let rows = stmt.query_map([], |row| Ok(SessionId(uuid_col(row, 0)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Deletes a withdrawn command's outbox row and its files: one the server
/// has not answered, or refused (or its request). Anything else is
/// [`StoreError::NotWithdrawable`].
fn delete_withdrawn(conn: &Connection, id: CommandId) -> Result<(), StoreError> {
    let deleted = conn.execute(
        &format!(
            "DELETE FROM {OUTBOX} WHERE {COMMAND_ID} = ?1
            AND ({RESULT} IS NULL
                OR json_extract({RESULT}, '$.result')
                    IN ('rejected', 'undeliverable', 'attachment_refused'))"
        ),
        [id.0.to_string()],
    )?;
    if deleted == 0 {
        return Err(StoreError::NotWithdrawable(id));
    }
    conn.execute(
        &format!("DELETE FROM {OUTBOX_FILES} WHERE {COMMAND_ID} = ?1"),
        [id.0.to_string()],
    )?;
    Ok(())
}

fn upsert_draft(
    conn: &Connection,
    (session_id, mode): (SessionId, ComposerMode),
    draft: &Draft,
) -> Result<(), StoreError> {
    conn.execute(
        &format!(r#"INSERT INTO {DRAFTS} ({SESSION_ID}, {MODE}, {TEXT}, {DRAFT_CURSOR}, "{WHEN}") VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT ({SESSION_ID}, {MODE}) DO UPDATE SET
            {TEXT} = excluded.{TEXT}, {DRAFT_CURSOR} = excluded.{DRAFT_CURSOR}, "{WHEN}" = excluded."{WHEN}""#),
        params![
            session_id.0.to_string(),
            mode_sql(mode),
            draft.text,
            u64_sql(draft.cursor as u64)?,
            when_sql(draft.when)
        ],
    )?;
    Ok(())
}

fn mode_sql(mode: ComposerMode) -> &'static str {
    match mode {
        ComposerMode::Agent => "agent",
        ComposerMode::Shell => "shell",
    }
}

fn mode_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<ComposerMode> {
    let mode: String = row.get(idx)?;
    match mode.as_str() {
        "agent" => Ok(ComposerMode::Agent),
        "shell" => Ok(ComposerMode::Shell),
        _ => Err(bad_value(
            idx,
            Type::Text,
            format!("composer mode {mode:?}"),
        )),
    }
}

/// The serde name of `media_type`, as the `attachments` CHECK lists it.
fn image_type_sql(media_type: ImageType) -> &'static str {
    match media_type {
        ImageType::Png => "png",
        ImageType::Jpeg => "jpeg",
        ImageType::Gif => "gif",
        ImageType::Webp => "webp",
    }
}

fn image_type_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<ImageType> {
    let text: String = row.get(idx)?;
    match text.as_str() {
        "png" => Ok(ImageType::Png),
        "jpeg" => Ok(ImageType::Jpeg),
        "gif" => Ok(ImageType::Gif),
        "webp" => Ok(ImageType::Webp),
        _ => Err(bad_value(idx, Type::Text, format!("image type {text:?}"))),
    }
}

/// An [`AttachedImage`] from the five columns of `attachments` from `first`
/// on: sha256, media_type, size, width, height.
fn attached_image_cols(row: &Row<'_>, first: usize) -> rusqlite::Result<AttachedImage> {
    let sha256: String = row.get(first)?;
    Ok(AttachedImage {
        sha256: sha256
            .parse()
            .map_err(|e| bad_value(first, Type::Text, e))?,
        media_type: image_type_col(row, first + 1)?,
        size: u64_col(row, first + 2)?,
        width: u32_col(row, first + 3)?,
        height: u32_col(row, first + 4)?,
    })
}

/// An [`AttachedFile`] from the four columns of `draft_files` from `first`
/// on: sha256, name, size, replace.
fn attached_file_cols(row: &Row<'_>, first: usize) -> rusqlite::Result<AttachedFile> {
    Ok(AttachedFile {
        sha256: hash_col(row, first)?,
        name: row.get(first + 1)?,
        size: u64_col(row, first + 2)?,
        replace: opt_hash_col(row, first + 3)?,
    })
}

fn hash_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<ContentHash> {
    let text: String = row.get(idx)?;
    text.parse().map_err(|e| bad_value(idx, Type::Text, e))
}

fn opt_hash_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<ContentHash>> {
    let text: Option<String> = row.get(idx)?;
    text.map(|text| text.parse().map_err(|e| bad_value(idx, Type::Text, e)))
        .transpose()
}

/// The non-image files of every outbox entry that has some, in order. All at
/// once: few entries have any, and a query per entry was most of what reading
/// the outbox took.
fn outbox_files(conn: &Connection) -> Result<HashMap<CommandId, Vec<OutboxFile>>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SHA256}, {NAME}, {SIZE}, {REPLACE}, {EXISTING}, {COMMAND_ID} FROM {OUTBOX_FILES}
         ORDER BY {COMMAND_ID}, {POSITION}"
    ))?;
    let mut files: HashMap<CommandId, Vec<OutboxFile>> = HashMap::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let file = OutboxFile {
            file: attached_file_cols(row, 0)?,
            existing: opt_hash_col(row, 4)?,
        };
        let command = CommandId(uuid_col(row, 5)?);
        files.entry(command).or_default().push(file);
    }
    Ok(files)
}

/// [`Store::enqueue`]'s writes, inside `tx`.
fn enqueue_in(
    tx: &Transaction<'_>,
    command: &Command,
    files: &[AttachedFile],
) -> Result<(), StoreError> {
    let written = match &command.kind {
        CommandKind::SendMessage { session_id, .. } => Some((session_id, ComposerMode::Agent)),
        CommandKind::RunShell { session_id, .. } => Some((session_id, ComposerMode::Shell)),
        _ => None,
    };
    if let Some((session_id, mode)) = written {
        tx.execute(
            &format!("DELETE FROM {DRAFTS} WHERE {SESSION_ID} = ?1 AND {MODE} = ?2"),
            params![session_id.0.to_string(), mode_sql(mode)],
        )?;
        if mode == ComposerMode::Agent {
            tx.execute(
                &format!("DELETE FROM {DRAFT_ATTACHMENTS} WHERE {SESSION_ID} = ?1"),
                [session_id.0.to_string()],
            )?;
            tx.execute(
                &format!("DELETE FROM {DRAFT_FILES} WHERE {SESSION_ID} = ?1"),
                [session_id.0.to_string()],
            )?;
        }
    }
    let inserted = tx.execute(
        &format!(
            "INSERT INTO {OUTBOX} ({COMMAND_ID}, {COMMAND}) VALUES (?1, ?2)
             ON CONFLICT ({COMMAND_ID}) DO NOTHING"
        ),
        params![command.id.0.to_string(), to_json(command)?],
    )?;
    if inserted == 1 {
        insert_outbox_files(tx, command.id, files)?;
    }
    Ok(())
}

/// Writes `files` as the entry `id`'s files, in order, within `tx`.
fn insert_outbox_files(
    tx: &Transaction<'_>,
    id: CommandId,
    files: &[AttachedFile],
) -> Result<(), StoreError> {
    for (position, file) in files.iter().enumerate() {
        tx.execute(
            &format!("INSERT INTO {OUTBOX_FILES} ({COMMAND_ID}, {POSITION}, {SHA256}, {NAME}, {SIZE}, {REPLACE}, {EXISTING})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)"),
            params![
                id.0.to_string(),
                u64_sql(position as u64)?,
                file.sha256.to_hex(),
                file.name,
                u64_sql(file.size)?,
                file.replace.map(|hash| hash.to_hex()),
            ],
        )?;
    }
    Ok(())
}

fn when_sql(when: RunWhen) -> &'static str {
    match when {
        RunWhen::Always => "always",
        RunWhen::OnSuccess => "on_success",
        RunWhen::OnFailure => "on_failure",
    }
}

fn when_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<RunWhen> {
    let when: String = row.get(idx)?;
    match when.as_str() {
        "always" => Ok(RunWhen::Always),
        "on_success" => Ok(RunWhen::OnSuccess),
        "on_failure" => Ok(RunWhen::OnFailure),
        _ => Err(bad_value(
            idx,
            Type::Text,
            format!("run condition {when:?}"),
        )),
    }
}

fn session_columns() -> String {
    format!(
        "{ID}, {WORKDIR}, {STATE}, {PENDING_APPROVALS}, {LAST_ACTIVITY}, {LAST_SEQ}, \
    {STOPPED}, {NOTABLE}, {NAME}, {FIRST_PROMPT}, {ARCHIVED}, {USAGE}, {AGENT}, {CONTEXT}, {WORK}, {IMPORTING}, {ADOPTED}, \
    {LAST_MESSAGE_SEQ}, {WORKTREE}, {WORKTREE_REMOVED}, {SAFETY_CHECK}"
    )
}

fn read_session(conn: &Connection, id: SessionId) -> Result<Option<SessionSummary>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM {SESSIONS} WHERE {ID} = ?1",
                session_columns()
            ),
            [id.0.to_string()],
            session_from_row,
        )
        .optional()?)
}

fn write_session(tx: &Transaction<'_>, summary: &SessionSummary) -> Result<(), StoreError> {
    tx.execute(
        &format!(
            "INSERT OR REPLACE INTO {SESSIONS} ({}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)", session_columns()
        ),
        params![
            summary.id.0.to_string(),
            summary.workdir,
            to_json(&summary.state)?,
            to_json(&summary.pending_approvals)?,
            summary.last_activity.to_rfc3339(),
            seq_sql(summary.last_seq)?,
            summary.stopped,
            u64_sql(summary.notable)?,
            summary.name,
            summary.first_prompt,
            summary.archived,
            summary.usage.as_ref().map(to_json).transpose()?,
            to_json(&summary.agent)?,
            summary.context.0.to_string(),
            to_json(&summary.work)?,
            summary.importing,
            summary.adopted,
            seq_sql(summary.last_message_seq)?,
            summary.worktree.as_ref().map(to_json).transpose()?,
            summary.worktree_removed,
            summary.safety_check,
        ],
    )?;
    Ok(())
}

fn session_from_row(row: &Row<'_>) -> rusqlite::Result<SessionSummary> {
    Ok(SessionSummary {
        id: SessionId(uuid_col(row, 0)?),
        workdir: row.get(1)?,
        state: json_col(row, 2)?,
        pending_approvals: json_col(row, 3)?,
        last_activity: time_col(row, 4)?,
        last_seq: seq_col(row, 5)?,
        stopped: row.get(6)?,
        notable: u64_col(row, 7)?,
        name: row.get(8)?,
        first_prompt: row.get(9)?,
        archived: row.get(10)?,
        usage: opt_json_col(row, 11)?,
        agent: opt_json_col(row, 12)?.unwrap_or_default(),
        context: ContextId(uuid_col(row, 13)?),
        work: opt_json_col(row, 14)?.unwrap_or_default(),
        importing: row.get(15)?,
        adopted: row.get(16)?,
        last_message_seq: seq_col(row, 17)?,
        worktree: opt_json_col(row, 18)?,
        worktree_removed: row.get(19)?,
        safety_check: row.get(20)?,
    })
}

fn time_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<DateTime<Utc>> {
    let text: String = row.get(idx)?;
    DateTime::parse_from_rfc3339(&text)
        .map(|time| time.with_timezone(&Utc))
        .map_err(|e| bad_value(idx, Type::Text, e))
}

fn opt_time_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<DateTime<Utc>>> {
    let text: Option<String> = row.get(idx)?;
    text.map(|text| {
        DateTime::parse_from_rfc3339(&text)
            .map(|time| time.with_timezone(&Utc))
            .map_err(|e| bad_value(idx, Type::Text, e))
    })
    .transpose()
}

/// Hides `sessions` in the caller's transaction ([`Store::hide_sessions`]).
/// Returns the workdir blobs whose files the caller removes. Shared by a local
/// delete and a synced tombstone.
fn hide_in(
    tx: &Transaction<'_>,
    sessions: &[SessionId],
    now: DateTime<Utc>,
) -> Result<Vec<BlobId>, StoreError> {
    // One statement a table, however many go: the outbox and the shell commands
    // have no index by session, so each is read whole. The turns have none
    // either and are the slowest to read from the disk: they are left to the
    // purge, which finds each by its event.
    let ids: Vec<String> = sessions.iter().map(|id| id.0.to_string()).collect();
    let ids = to_json(&ids)?;
    let gone = "(SELECT value FROM json_each(?1))";
    // Their workdir answers' blobs go only if no other session's names them.
    let workdir_blobs = {
        let mut stmt = tx.prepare(&format!(
            "SELECT DISTINCT {BLOB_ID} FROM {WORKDIR_BLOB_REFS} WHERE {SESSION_ID} IN {gone}"
        ))?;
        let rows = stmt.query_map([&ids], |row| Ok(BlobId(uuid_col(row, 0)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for table in [
        WORKDIR_BLOB_REFS,
        WORKDIR_SNAPSHOTS,
        SHELL_COMMANDS,
        DRAFTS,
        DRAFT_ATTACHMENTS,
        DRAFT_FILES,
        COMPOSER_MODES,
        READ_MARKS,
        ALERTED_APPROVALS,
    ] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE {SESSION_ID} IN {gone}"),
            [&ids],
        )?;
    }
    let mut blobs = purge_workdir_blobs(tx, &workdir_blobs)?;
    blobs.sort();
    tx.execute(
        &format!("DELETE FROM {SESSIONS} WHERE {ID} IN {gone}"),
        [&ids],
    )?;
    // Unanswered ones too: a command sent after the tombstone is refused
    // as an unknown session, and would otherwise stay queued forever.
    tx.execute(
        &format!(
            "DELETE FROM {OUTBOX} WHERE json_extract({COMMAND}, '$.kind.session_id') IN {gone}"
        ),
        [&ids],
    )?;
    // `WHERE true`: SQLite would read `ON` as a join's.
    tx.execute(
        &format!(
            "INSERT INTO {DELETED_SESSIONS} ({SESSION_ID}, {AT})
             SELECT value, ?2 FROM json_each(?1) WHERE true
             ON CONFLICT ({SESSION_ID}) DO NOTHING"
        ),
        params![ids, now.to_rfc3339()],
    )?;
    Ok(blobs)
}

/// Deletes the rows of the `candidates` no workdir answer names any more and
/// returns their ids. Not checked against the events: workdir blob ids are
/// content ids the server mints apart from event blobs' random ones (D36),
/// so no event names one.
fn purge_workdir_blobs(
    tx: &Transaction<'_>,
    candidates: &[BlobId],
) -> Result<Vec<BlobId>, StoreError> {
    let mut purged = Vec::new();
    for blob in candidates {
        let deleted = tx.execute(
            &format!(
                "DELETE FROM {BLOBS} WHERE {ID} = ?1
                AND NOT EXISTS (SELECT 1 FROM {WORKDIR_BLOB_REFS} WHERE {BLOB_ID} = ?1)"
            ),
            [blob.0.to_string()],
        )?;
        if deleted > 0 {
            purged.push(*blob);
        }
    }
    Ok(purged)
}

/// Keeps `fate`, decided at `seq`, as `blob`'s. The first fate stays: the
/// server decides one per blob.
fn put_fate(
    tx: &Transaction<'_>,
    seq: Seq,
    blob: BlobId,
    fate: &BlobFate,
) -> Result<(), StoreError> {
    tx.execute(
        &format!(
            "INSERT INTO {BLOB_FATES} ({BLOB_ID}, {FATE}, {SEQ}) VALUES (?1, ?2, ?3)
         ON CONFLICT ({BLOB_ID}) DO NOTHING"
        ),
        params![blob.0.to_string(), to_json(fate)?, seq_sql(seq)?],
    )?;
    Ok(())
}

/// The pending crops ([`PendingCrop`]), as `from_id`, `into_id` and their
/// fate's `seq`: a `Cropped` fate whose blob still has a row.
fn pending_crops_sql() -> String {
    format!(
        "SELECT f.{BLOB_ID} AS from_id,
         json_extract(f.{FATE}, '$.into.id') AS into_id, f.{SEQ} AS {SEQ}
     FROM {BLOB_FATES} f JOIN {BLOBS} b ON b.{ID} = f.{BLOB_ID}
     WHERE json_extract(f.{FATE}, '$.type') = 'cropped'"
    )
}

/// Whether this device holds `blob`'s bytes, or will: its row is
/// `available`, or it is the `into` of a pending crop (whose own row is
/// there too).
fn blob_held(tx: &Transaction<'_>, blob: BlobId) -> Result<bool, StoreError> {
    Ok(tx.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM {BLOBS} WHERE {ID} = ?1 AND {STATE} = 'available')
                 OR (EXISTS (SELECT 1 FROM {BLOBS} WHERE {ID} = ?1)
                     AND EXISTS (SELECT 1 FROM ({}) WHERE into_id = ?1))",
            pending_crops_sql()
        ),
        [blob.0.to_string()],
        |row| row.get(0),
    )?)
}

/// Deletes `blob`'s row and, as nothing will produce `blob` any more, the
/// row of any blob a pending crop would have made it from (and so on down
/// a crop of a crop). Returns the blobs whose rows went.
fn purge_blob(tx: &Transaction<'_>, blob: BlobId) -> Result<Vec<BlobId>, StoreError> {
    let mut purged = Vec::new();
    let mut next = vec![blob];
    while let Some(blob) = next.pop() {
        let id = blob.0.to_string();
        let sources = {
            let mut stmt = tx.prepare(&format!(
                "SELECT from_id FROM ({}) WHERE into_id = ?1",
                pending_crops_sql()
            ))?;
            let rows = stmt.query_map([&id], |row| Ok(BlobId(uuid_col(row, 0)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        if tx.execute(&format!("DELETE FROM {BLOBS} WHERE {ID} = ?1"), [&id])? > 0 {
            purged.push(blob);
        }
        next.extend(sources);
    }
    Ok(purged)
}

/// Registers `blob` as `NotDownloaded`, with its hash, unless a blob with
/// its id is known already or has a fate; whether it was new.
fn register_blob(tx: &Transaction<'_>, blob: &BlobRef) -> Result<bool, StoreError> {
    let id = blob.id.0.to_string();
    let inserted = tx.execute(
        &format!(
            "INSERT INTO {BLOBS} ({ID}, {SIZE}, {STATE})
         SELECT ?1, ?2, 'not_downloaded'
         WHERE NOT EXISTS (SELECT 1 FROM {BLOB_FATES} WHERE {BLOB_ID} = ?1)
         ON CONFLICT ({ID}) DO NOTHING"
        ),
        params![id, u64_sql(blob.size)?],
    )?;
    if inserted == 0 {
        return Ok(false);
    }
    tx.execute(
        &format!("INSERT INTO {BLOB_HASHES} ({BLOB_ID}, {SHA256}) VALUES (?1, ?2)"),
        params![id, blob.sha256.to_hex()],
    )?;
    Ok(true)
}

/// Columns [`blob_from_row`] reads, from `blobs`.
fn blob_columns() -> String {
    format!(
        "{},
    (SELECT h.{SHA256} FROM {BLOB_HASHES} h WHERE h.{BLOB_ID} = {BLOBS}.{ID})",
        local_blob_columns()
    )
}

fn blob_from_row(row: &Row<'_>) -> rusqlite::Result<BlobRecord> {
    let LocalBlob {
        id,
        size,
        status,
        workdir,
    } = local_blob_from_row(row)?;
    let sha256: String = row.get(7)?;
    Ok(BlobRecord {
        id,
        size,
        sha256: sha256.parse().map_err(|e| bad_value(7, Type::Text, e))?,
        status,
        workdir,
    })
}

/// Columns [`local_blob_from_row`] reads, from `blobs`.
fn local_blob_columns() -> String {
    format!(
        "{ID}, {SIZE}, {STATE}, {GOT}, {PATH},
    EXISTS (SELECT 1 FROM {WORKDIR_BLOB_REFS} r WHERE r.{BLOB_ID} = {BLOBS}.{ID}),
    (SELECT f.{REASON} FROM {BLOB_FAILURES} f WHERE f.{BLOB_ID} = {BLOBS}.{ID})"
    )
}

fn local_blob_from_row(row: &Row<'_>) -> rusqlite::Result<LocalBlob> {
    let state: String = row.get(2)?;
    let got: Option<i64> = row.get(3)?;
    let path: Option<String> = row.get(4)?;
    let failed: Option<String> = row.get(6)?;
    let status = match (state.as_str(), got, path) {
        // A failure clears `got` and `path`, so the two never meet.
        ("not_downloaded", Some(got), Some(path)) if failed.is_none() => BlobStatus::Stopped {
            got: u64::try_from(got).map_err(|e| bad_value(3, Type::Integer, e))?,
            path: path.into(),
        },
        ("not_downloaded", _, _) => match failed {
            Some(reason) => BlobStatus::Failed { reason },
            None => BlobStatus::NotDownloaded,
        },
        ("downloading", Some(got), Some(path)) => BlobStatus::Downloading {
            got: u64::try_from(got).map_err(|e| bad_value(3, Type::Integer, e))?,
            path: path.into(),
        },
        ("available", _, Some(path)) => BlobStatus::Available { path: path.into() },
        _ => {
            return Err(bad_value(
                2,
                Type::Text,
                format!("blob state {state:?} with missing columns"),
            ));
        }
    };
    let size: i64 = row.get(1)?;
    Ok(LocalBlob {
        id: BlobId(uuid_col(row, 0)?),
        size: u64::try_from(size).map_err(|e| bad_value(1, Type::Integer, e))?,
        status,
        workdir: row.get(5)?,
    })
}

// ---- column conversions ------------------------------------------------------

fn bad_value(
    idx: usize,
    ty: Type,
    err: impl Into<Box<dyn std::error::Error + Send + Sync + 'static>>,
) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(idx, ty, err.into())
}

fn uuid_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<Uuid> {
    let text: String = row.get(idx)?;
    Uuid::parse_str(&text).map_err(|e| bad_value(idx, Type::Text, e))
}

fn seq_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<Seq> {
    let value: i64 = row.get(idx)?;
    u64::try_from(value)
        .map(Seq)
        .map_err(|e| bad_value(idx, Type::Integer, e))
}

fn u64_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(idx)?;
    u64::try_from(value).map_err(|e| bad_value(idx, Type::Integer, e))
}

fn u32_col(row: &Row<'_>, idx: usize) -> rusqlite::Result<u32> {
    let value: i64 = row.get(idx)?;
    u32::try_from(value).map_err(|e| bad_value(idx, Type::Integer, e))
}

fn json_col<T: DeserializeOwned>(row: &Row<'_>, idx: usize) -> rusqlite::Result<T> {
    let text: String = row.get(idx)?;
    serde_json::from_str(&text).map_err(|e| bad_value(idx, Type::Text, e))
}

fn opt_json_col<T: DeserializeOwned>(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(idx)?;
    text.map(|text| serde_json::from_str(&text).map_err(|e| bad_value(idx, Type::Text, e)))
        .transpose()
}

fn to_json(value: &impl Serialize) -> Result<String, StoreError> {
    Ok(serde_json::to_string(value)?)
}

fn seq_sql(seq: Seq) -> Result<i64, StoreError> {
    u64_sql(seq.0)
}

fn u64_sql(value: u64) -> Result<i64, StoreError> {
    i64::try_from(value).map_err(|_| StoreError::OutOfRange(value))
}

fn path_sql(path: &Path) -> Result<&str, StoreError> {
    path.to_str()
        .ok_or_else(|| StoreError::NonUtf8Path(path.to_path_buf()))
}

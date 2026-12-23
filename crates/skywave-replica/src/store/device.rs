//! This device's storage report: what the replica, its blobs and attachments
//! take on the disk.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::types::Type;
use rusqlite::{Connection, Row};
use skywave_proto::{BlobId, Event, Seq, SessionId};

use super::db::{DB_FILE, Db, WeakDb};
use super::schema::*;
use super::{StoreError, bad_value, u64_col, uuid_col};
use crate::engine::projection::blob_refs;
use crate::view::{DeviceSessionStorage, DeviceStorage};

/// How many events one query of the report reads.
const EVENTS_PER_READ: u32 = 500;

/// Reads the report over the core's one connection, on any thread. It holds
/// the connection weakly, and only for one query at a time: sizing every event
/// can take seconds on a big replica, and what is written meanwhile gets its
/// turn between two queries. The report is thus no snapshot of one moment.
#[derive(Debug, Clone)]
pub struct DeviceReader {
    db: WeakDb,
    data_dir: PathBuf,
}

/// The events of one read: each one's seq, session and stored JSON.
type EventRows = Vec<(Seq, SessionId, String)>;

impl DeviceReader {
    pub(super) fn new(db: &Db, data_dir: &Path) -> DeviceReader {
        DeviceReader {
            db: db.downgrade(),
            data_dir: data_dir.to_path_buf(),
        }
    }

    /// What this device keeps now. Fails with [`StoreError::Closed`] once the
    /// store is closed.
    pub fn read(&self) -> Result<DeviceStorage, StoreError> {
        let page_size =
            self.query(|conn| conn.query_row("PRAGMA page_size", [], |row| u64_col(row, 0)))?;
        let free_pages =
            self.query(|conn| conn.query_row("PRAGMA freelist_count", [], |row| u64_col(row, 0)))?;
        let database =
            file_len(&self.data_dir.join(DB_FILE)) + file_len(&self.data_dir.join("core.db-wal"));
        let blob_disk = self.query(blobs_on_disk)?;
        let attachments = self.query(attachment_bytes)?;
        Ok(DeviceStorage {
            database,
            reclaimable: page_size * free_pages,
            blobs: blob_disk.values().sum(),
            attachments,
            sessions: self.sessions(&blob_disk)?,
        })
    }

    /// What each session's events and the blobs they name take, largest first.
    fn sessions(
        &self,
        blob_disk: &HashMap<BlobId, u64>,
    ) -> Result<Vec<DeviceSessionStorage>, StoreError> {
        let mut per_session: HashMap<SessionId, (u64, HashSet<BlobId>)> = HashMap::new();
        let mut after = Seq(0);
        loop {
            let events = self.query(|conn| events_after(conn, after))?;
            let Some((last, _, _)) = events.last() else {
                break;
            };
            after = *last;
            for (_, session, text) in events {
                let (bytes, named) = per_session.entry(session).or_default();
                // The column is TEXT: its bytes are its UTF-8 length.
                *bytes += text.len() as u64;
                match serde_json::from_str::<Event>(&text) {
                    Ok(event) => named.extend(blob_refs(&event.kind).map(|blob| blob.id)),
                    Err(error) => tracing::warn!(%error, "sizing an event that does not decode"),
                }
            }
        }
        let mut sessions: Vec<DeviceSessionStorage> = per_session
            .into_iter()
            .map(|(session, (event_bytes, named))| DeviceSessionStorage {
                session,
                event_bytes,
                blob_bytes: named.iter().filter_map(|id| blob_disk.get(id)).sum(),
            })
            .collect();
        let size = |s: &DeviceSessionStorage| s.event_bytes + s.blob_bytes;
        sessions.sort_by(|a, b| size(b).cmp(&size(a)).then(a.session.cmp(&b.session)));
        Ok(sessions)
    }

    /// Runs one query, holding the connection for it alone.
    fn query<T>(
        &self,
        read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, StoreError> {
        let db = self.db.upgrade().ok_or(StoreError::Closed)?;
        let conn = db.lock();
        Ok(read(&conn)?)
    }
}

/// The next [`EVENTS_PER_READ`] events after `after`, in log order.
fn events_after(conn: &Connection, after: Seq) -> rusqlite::Result<EventRows> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {SEQ}, {SESSION_ID}, {EVENT} FROM {EVENTS}
         WHERE {SEQ} > ?1 ORDER BY {SEQ} LIMIT {EVENTS_PER_READ}"
    ))?;
    let after = i64::try_from(after.0).unwrap_or(i64::MAX);
    let rows = stmt.query_map([after], |row| {
        Ok((
            Seq(u64_col(row, 0)?),
            SessionId(uuid_col(row, 1)?),
            row.get(2)?,
        ))
    })?;
    rows.collect()
}

/// What each blob holds on disk, by id.
fn blobs_on_disk(conn: &Connection) -> rusqlite::Result<HashMap<BlobId, u64>> {
    let mut stmt = conn.prepare(&format!("SELECT {ID}, {SIZE}, {STATE}, {GOT} FROM {BLOBS}"))?;
    let rows = stmt.query_map([], |row| {
        Ok((BlobId(uuid_col(row, 0)?), blob_on_disk(row)?))
    })?;
    rows.collect()
}

/// The attachment files `kept_file_copies` keeps: an image row's, a draft
/// file's, and those of an outbox entry not yet accepted. Equal hashes are
/// one file, and equal hashes have equal sizes, so UNION counts it once.
fn attachment_bytes(conn: &Connection) -> rusqlite::Result<u64> {
    conn.query_row(
        &format!("SELECT COALESCE(SUM({SIZE}), 0) FROM (
            SELECT {SHA256}, {SIZE} FROM {ATTACHMENTS}
            UNION SELECT {SHA256}, {SIZE} FROM {DRAFT_FILES}
            UNION SELECT f.{SHA256}, f.{SIZE} FROM {OUTBOX_FILES} f JOIN {OUTBOX} o ON o.{COMMAND_ID} = f.{COMMAND_ID}
            WHERE o.{RESULT} IS NULL
               OR json_extract(o.{RESULT}, '$.result') IN ('rejected', 'undeliverable', 'attachment_refused'))"),
        [],
        |row| u64_col(row, 0),
    )
}

/// The size of the file at `path`; a file not there is 0. One that cannot be
/// read is 0 too, with a warning: the device report is best effort.
fn file_len(path: &Path) -> u64 {
    match fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "cannot size a database file");
            0
        }
    }
}

/// A `blobs` row's bytes on disk, from the columns `size, state, got`: its
/// whole size once available, else what its download got.
fn blob_on_disk(row: &Row<'_>) -> rusqlite::Result<u64> {
    let available = row.get::<_, String>(2)? == "available";
    let bytes: Option<i64> = if available { row.get(1)? } else { row.get(3)? };
    match bytes {
        Some(bytes) => u64::try_from(bytes).map_err(|e| bad_value(3, Type::Integer, e)),
        None => Ok(0),
    }
}

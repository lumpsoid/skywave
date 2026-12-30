//! This device's storage report: what the replica, its blobs and attachments
//! take on the disk.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use rusqlite::types::Type;
use rusqlite::{Connection, Row};
use skywave_proto::{BlobId, Event, Seq, SessionId};

use super::db::DB_FILE;
use super::schema::*;
use super::{Store, StoreError, bad_value, u64_col, uuid_col};
use crate::engine::projection::blob_refs;
use crate::view::{DeviceSessionStorage, DeviceStorage};

/// How many events one step of a scan reads.
const EVENTS_PER_STEP: u32 = 500;

/// This device's report being read, one short step at a time
/// ([`Store::device_scan_step`]) by the thread that owns the store: sizing
/// every event can take seconds on a big replica, and what that thread has
/// to do meanwhile gets its turn between two steps. The report is thus no
/// snapshot of one moment. A new scan has read nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceScan(Scan);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Scan {
    #[default]
    NotStarted,
    Sizing(Box<Sizing>),
}

/// What a scan has read so far.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sizing {
    /// The report but for its sessions.
    totals: DeviceStorage,
    /// What each blob with a file here holds on disk, by id.
    blob_disk: HashMap<BlobId, u64>,
    /// The last event sized.
    after: Seq,
    /// Each session's event bytes so far, and the blobs its events name.
    per_session: HashMap<SessionId, (u64, HashSet<BlobId>)>,
}

/// What a [`Store::device_scan_step`] left to do.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceScanStep {
    /// Call it again.
    More,
    /// The scan is over: this device's report.
    Done(DeviceStorage),
}

/// The events of one step: each one's seq, session and stored JSON.
type EventRows = Vec<(Seq, SessionId, String)>;

#[cfg_attr(
    not(feature = "fakes"),
    expect(unreachable_pub, reason = "public to the tests above through `fakes`")
)]
impl Store {
    /// Takes one step of `scan`, this device's report over `data_dir`: first
    /// the totals, then [`EVENTS_PER_STEP`] events at a time. Each step locks
    /// the connection for one query.
    pub fn device_scan_step(
        &self,
        data_dir: &Path,
        scan: &mut DeviceScan,
    ) -> Result<DeviceScanStep, StoreError> {
        let Scan::Sizing(sizing) = &mut scan.0 else {
            let (totals, blob_disk) = self.device_totals(data_dir)?;
            scan.0 = Scan::Sizing(Box::new(Sizing {
                totals,
                blob_disk,
                after: Seq(0),
                per_session: HashMap::new(),
            }));
            return Ok(DeviceScanStep::More);
        };
        let events = events_after(&self.db.lock(), sizing.after)?;
        let Some((last, _, _)) = events.last() else {
            return Ok(DeviceScanStep::Done(sizing.report()));
        };
        sizing.after = *last;
        sizing.size(events);
        Ok(DeviceScanStep::More)
    }

    /// The report without its sessions, and what each blob with a file here
    /// holds on disk.
    fn device_totals(
        &self,
        data_dir: &Path,
    ) -> Result<(DeviceStorage, HashMap<BlobId, u64>), StoreError> {
        let conn = self.db.lock();
        let page_size = conn.query_row("PRAGMA page_size", [], |row| u64_col(row, 0))?;
        let free_pages = conn.query_row("PRAGMA freelist_count", [], |row| u64_col(row, 0))?;
        let blob_disk = blobs_on_disk(&conn)?;
        let attachments = attachment_bytes(&conn)?;
        let database = file_len(&data_dir.join(DB_FILE)) + file_len(&data_dir.join("core.db-wal"));
        let totals = DeviceStorage {
            database,
            reclaimable: page_size * free_pages,
            blobs: blob_disk.values().sum(),
            attachments,
            sessions: Vec::new(),
        };
        Ok((totals, blob_disk))
    }
}

impl Sizing {
    /// Adds `events` to their sessions.
    fn size(&mut self, events: EventRows) {
        for (_, session, text) in events {
            let (bytes, named) = self.per_session.entry(session).or_default();
            // The column is TEXT: its bytes are its UTF-8 length.
            *bytes += text.len() as u64;
            match serde_json::from_str::<Event>(&text) {
                Ok(event) => named.extend(blob_refs(&event.kind).map(|blob| blob.id)),
                Err(error) => tracing::warn!(%error, "sizing an event that does not decode"),
            }
        }
    }

    /// The report: what each session's events and the blobs they name take,
    /// largest first.
    fn report(&self) -> DeviceStorage {
        let mut sessions: Vec<DeviceSessionStorage> = self
            .per_session
            .iter()
            .map(|(&session, (event_bytes, named))| DeviceSessionStorage {
                session,
                event_bytes: *event_bytes,
                blob_bytes: named.iter().filter_map(|id| self.blob_disk.get(id)).sum(),
            })
            .collect();
        let size = |s: &DeviceSessionStorage| s.event_bytes + s.blob_bytes;
        sessions.sort_by(|a, b| size(b).cmp(&size(a)).then(a.session.cmp(&b.session)));
        DeviceStorage {
            sessions,
            ..self.totals.clone()
        }
    }
}

/// The next [`EVENTS_PER_STEP`] events after `after`, in log order.
fn events_after(conn: &Connection, after: Seq) -> rusqlite::Result<EventRows> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {SEQ}, {SESSION_ID}, {EVENT} FROM {EVENTS}
         WHERE {SEQ} > ?1 ORDER BY {SEQ} LIMIT {EVENTS_PER_STEP}"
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

/// What each blob with a file here holds on disk, by id. Any other blob the
/// log names holds nothing, and its row is not read: there are tens of
/// thousands. `INDEXED BY` makes a query the index can't serve an error, not
/// a scan of every blob.
fn blobs_on_disk(conn: &Connection) -> rusqlite::Result<HashMap<BlobId, u64>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {ID}, {SIZE}, {STATE}, {GOT} FROM {BLOBS} INDEXED BY {LOCAL_BLOBS}
         WHERE {STATE} <> 'not_downloaded' OR {GOT} IS NOT NULL"
    ))?;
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

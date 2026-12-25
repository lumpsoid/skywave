//! The core's one database connection.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, params};

use super::StoreError;
use super::migrations::{Stamp, migrate};
use super::schema::{KEY, SETTINGS, VALUE};

/// File name of the database inside the core's data directory.
pub const DB_FILE: &str = "core.db";

/// How long a statement waits for SQLite's own lock before failing.
pub(super) const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The core's one connection to its database, migrated. Every store holds a
/// clone and locks it for one query or one transaction, never longer.
#[derive(Debug, Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    /// Opens (creating if needed) the database in `data_dir` and migrates it
    /// to the current schema. Takes no lock on the data dir: see
    /// [`Store::open`](super::Store::open), which says what it refuses, too.
    ///
    /// A database of an older build is first turned into one that can give its
    /// free pages back a few at a time
    /// ([`Store::reclaim_step`](super::Store::reclaim_step)). That rewrites
    /// the file, once. If it fails, most likely for lack of free disk, the
    /// database works as before, and the next open tries again.
    pub fn open(data_dir: &Path) -> Result<Db, StoreError> {
        let db = Db::migrated(connect(data_dir)?)?;
        if let Err(error) = keep_pages_reclaimable(&db.lock()) {
            tracing::warn!(%error, "the database cannot give its free pages back yet");
        }
        Ok(db)
    }

    /// A database that lives only in memory, migrated: for tests.
    #[cfg(any(test, feature = "fakes"))]
    pub fn open_in_memory() -> Result<Db, StoreError> {
        Db::migrated(Connection::open_in_memory()?)
    }

    /// `conn`, migrated to the current schema.
    pub(super) fn migrated(mut conn: Connection) -> Result<Db, StoreError> {
        migrate(&mut conn, Stamp::Check)?;
        Ok(Db(Arc::new(Mutex::new(conn))))
    }

    /// The connection, until the guard drops. Not reentrant: whoever holds
    /// the guard must not call anything that locks again. A thread that
    /// panicked with the guard rolled its transaction back, so its poison is
    /// ignored.
    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The values stored under `namespace` with [`Db::put_settings`], each
    /// by its key without the namespace. The replica never reads them, and
    /// every reset of it keeps them: they are this device's own.
    pub fn settings(&self, namespace: &str) -> Result<Vec<(String, String)>, StoreError> {
        let conn = self.lock();
        let mut stmt = conn.prepare(&format!("SELECT {KEY}, {VALUE} FROM {SETTINGS}"))?;
        let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?;
        let mut found = Vec::new();
        for row in rows {
            let (key, value) = row?;
            if let Some(key) = in_namespace(namespace, &key) {
                found.push((key.to_owned(), value));
            }
        }
        Ok(found)
    }

    /// Stores each `(key, value)` of `values` under `namespace`, replacing
    /// what was stored there, in one transaction: all of them or none.
    pub fn put_settings(&self, namespace: &str, values: &[(&str, &str)]) -> Result<(), StoreError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        for (key, value) in values {
            tx.execute(
                &format!(
                    "INSERT INTO {SETTINGS} ({KEY}, {VALUE}) VALUES (?1, ?2)
                     ON CONFLICT ({KEY}) DO UPDATE SET {VALUE} = excluded.{VALUE}"
                ),
                params![format!("{namespace}.{key}"), value],
            )?;
        }
        Ok(tx.commit()?)
    }

    /// Makes every later write fail, so a test can prove what a refused write
    /// leaves behind.
    #[cfg(any(test, feature = "fakes"))]
    pub fn refuse_writes(&self) -> Result<(), StoreError> {
        Ok(self.lock().pragma_update(None, "query_only", true)?)
    }

    /// Lets writes through again after [`Db::refuse_writes`].
    #[cfg(any(test, feature = "fakes"))]
    pub fn allow_writes(&self) -> Result<(), StoreError> {
        Ok(self.lock().pragma_update(None, "query_only", false)?)
    }

    /// Runs `sql`, one or more statements, on the connection: for a test
    /// that needs the database in a state no operation leaves it in (a
    /// trigger that refuses one write, free pages, a newer schema).
    #[cfg(any(test, feature = "fakes"))]
    pub fn run_sql(&self, sql: &str) -> Result<(), StoreError> {
        Ok(self.lock().execute_batch(sql)?)
    }
}

/// `key` without `namespace` and the dot after it; `None` for a key outside
/// it.
fn in_namespace<'a>(namespace: &str, key: &'a str) -> Option<&'a str> {
    key.strip_prefix(namespace)?.strip_prefix('.')
}

/// Opens the database in `data_dir`, creating both if needed, unmigrated.
pub(super) fn connect(data_dir: &Path) -> Result<Connection, StoreError> {
    fs::create_dir_all(data_dir)
        .map_err(|error| StoreError::data_dir(data_dir.to_path_buf(), &error))?;
    let conn = Connection::open(data_dir.join(DB_FILE))?;
    // rusqlite's default too; stated so it does not depend on that.
    conn.busy_timeout(BUSY_TIMEOUT)?;
    ask_reclaimable_pages(&conn)?;
    conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    // Every user action must survive power loss once dispatch returns.
    conn.pragma_update(None, "synchronous", "FULL")?;
    Ok(conn)
}

/// What `PRAGMA auto_vacuum` reads in a database that gives its free pages
/// back when asked (`INCREMENTAL`).
const INCREMENTAL: i64 = 2;

/// Makes a database created over `conn` one whose free pages can be given back
/// a few at a time. Must come before anything is written. One that exists
/// already changes at its next `VACUUM` over `conn`.
pub(super) fn ask_reclaimable_pages(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "auto_vacuum", INCREMENTAL)
}

/// Rewrites a database created before [`ask_reclaimable_pages`], which `conn`
/// was already asked.
fn keep_pages_reclaimable(conn: &Connection) -> rusqlite::Result<()> {
    let mode: i64 = conn.pragma_query_value(None, "auto_vacuum", |row| row.get(0))?;
    if mode != INCREMENTAL {
        tracing::info!("rewriting the database so that its free pages can be given back");
        conn.execute_batch("VACUUM;")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::schema::{CURSOR, SEQ};
    use super::*;

    fn cursor(db: &Db) -> i64 {
        db.lock()
            .query_row(&format!("SELECT {SEQ} FROM {CURSOR}"), [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn clones_share_one_migrated_database() {
        let db = Db::open_in_memory().unwrap();
        let other = db.clone();
        db.lock()
            .execute(&format!("UPDATE {CURSOR} SET {SEQ} = 7"), [])
            .unwrap();
        assert_eq!(cursor(&other), 7);
    }

    #[test]
    fn a_refused_write_leaves_the_database_as_it_was() {
        let db = Db::open_in_memory().unwrap();
        db.refuse_writes().unwrap();
        assert!(
            db.lock()
                .execute(&format!("UPDATE {CURSOR} SET {SEQ} = 7"), [])
                .is_err()
        );
        assert_eq!(cursor(&db), 0);
    }

    #[test]
    fn settings_stay_in_their_namespace() {
        let db = Db::open_in_memory().unwrap();
        db.put_settings("prefs", &[("a", "1"), ("b", "2")]).unwrap();
        db.put_settings("prefsx", &[("a", "3")]).unwrap();
        db.put_settings("prefs", &[("a", "4")]).unwrap();

        let mut prefs = db.settings("prefs").unwrap();
        prefs.sort();
        assert_eq!(
            prefs,
            [
                ("a".to_owned(), "4".to_owned()),
                ("b".to_owned(), "2".to_owned())
            ]
        );
        assert_eq!(
            db.settings("prefsx").unwrap(),
            [("a".to_owned(), "3".to_owned())]
        );
        assert!(db.settings("other").unwrap().is_empty());
    }

    #[test]
    fn refused_settings_store_none() {
        let db = Db::open_in_memory().unwrap();
        db.refuse_writes().unwrap();
        assert!(db.put_settings("prefs", &[("a", "1")]).is_err());
        assert!(db.settings("prefs").unwrap().is_empty());
    }

    #[test]
    fn a_panic_under_the_lock_does_not_poison_the_database() {
        let db = Db::open_in_memory().unwrap();
        let held = db.clone();
        let panicked = std::thread::spawn(move || {
            let mut conn = held.lock();
            let tx = conn.transaction().unwrap();
            tx.execute(&format!("UPDATE {CURSOR} SET {SEQ} = 7"), [])
                .unwrap();
            panic!("while a transaction is open");
        })
        .join();
        assert!(panicked.is_err());
        assert_eq!(cursor(&db), 0);
    }
}

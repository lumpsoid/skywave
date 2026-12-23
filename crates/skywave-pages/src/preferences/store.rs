//! The preferences' rows in the replica's `settings` table, which holds what is
//! this device's own: every reset of the replica keeps it, and the replica
//! leaves keys it does not know alone.

use rusqlite::params;
use skywave_replica::Db;
use skywave_replica::store::schema::{KEY, SETTINGS, VALUE};

use super::{Chosen, NotificationSwitches};

const STAY_CONNECTED: &str = "preferences.stay_connected";
const PLAIN_LIST: &str = "preferences.plain_list";
const NOTIFY_ALL: &str = "preferences.notify_all";
const NOTIFY_APPROVALS: &str = "preferences.notify_approvals";
const NOTIFY_IDLE: &str = "preferences.notify_idle";
const NOTIFY_SHELL: &str = "preferences.notify_shell";

const ON: &str = "on";
const OFF: &str = "off";

/// The stored preferences, the default for each missing or unreadable one;
/// `None` when none was ever stored.
pub(super) fn load(db: &Db) -> rusqlite::Result<Option<Chosen>> {
    let conn = db.lock();
    let mut stmt = conn.prepare(&format!("SELECT {KEY}, {VALUE} FROM {SETTINGS}"))?;
    let mut rows = stmt.query([])?;
    let mut chosen = Chosen::default();
    let mut found = false;
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let Some(field) = field(&mut chosen, &key) else {
            continue;
        };
        found = true;
        match row.get::<_, String>(1)?.as_str() {
            ON => *field = true,
            OFF => *field = false,
            value => tracing::warn!(key, value, "unreadable preference, using the default"),
        }
    }
    Ok(found.then_some(chosen))
}

/// Stores every preference, in one transaction.
pub(super) fn save(db: &Db, chosen: &Chosen) -> rusqlite::Result<()> {
    let Chosen {
        stay_connected,
        plain_list,
        notifications:
            NotificationSwitches {
                all,
                approvals,
                idle,
                shell,
            },
    } = *chosen;
    let mut conn = db.lock();
    let tx = conn.transaction()?;
    for (key, on) in [
        (STAY_CONNECTED, stay_connected),
        (PLAIN_LIST, plain_list),
        (NOTIFY_ALL, all),
        (NOTIFY_APPROVALS, approvals),
        (NOTIFY_IDLE, idle),
        (NOTIFY_SHELL, shell),
    ] {
        tx.execute(
            &format!(
                "INSERT INTO {SETTINGS} ({KEY}, {VALUE}) VALUES (?1, ?2)
                 ON CONFLICT ({KEY}) DO UPDATE SET {VALUE} = excluded.{VALUE}"
            ),
            params![key, if on { ON } else { OFF }],
        )?;
    }
    tx.commit()
}

/// The preference stored under `key`; `None` for a key of the replica's.
fn field<'a>(chosen: &'a mut Chosen, key: &str) -> Option<&'a mut bool> {
    match key {
        STAY_CONNECTED => Some(&mut chosen.stay_connected),
        PLAIN_LIST => Some(&mut chosen.plain_list),
        NOTIFY_ALL => Some(&mut chosen.notifications.all),
        NOTIFY_APPROVALS => Some(&mut chosen.notifications.approvals),
        NOTIFY_IDLE => Some(&mut chosen.notifications.idle),
        NOTIFY_SHELL => Some(&mut chosen.notifications.shell),
        _ => None,
    }
}

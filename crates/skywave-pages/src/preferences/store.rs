//! The preferences' values among the replica's settings, under their own
//! namespace: every reset of the replica keeps them, and the replica never
//! reads them.

use skywave_replica::{Db, StoreError};

use super::{Chosen, NotificationSwitches};

/// The namespace the preferences are stored under ([`Db::settings`]).
const NAMESPACE: &str = "preferences";

const STAY_CONNECTED: &str = "stay_connected";
const PLAIN_LIST: &str = "plain_list";
const NOTIFY_ALL: &str = "notify_all";
const NOTIFY_APPROVALS: &str = "notify_approvals";
const NOTIFY_IDLE: &str = "notify_idle";
const NOTIFY_SHELL: &str = "notify_shell";

const ON: &str = "on";
const OFF: &str = "off";

/// The stored preferences, the default for each missing or unreadable one;
/// `None` when none was ever stored.
pub(super) fn load(db: &Db) -> Result<Option<Chosen>, StoreError> {
    let mut chosen = Chosen::default();
    let mut found = false;
    for (key, value) in db.settings(NAMESPACE)? {
        let Some(field) = field(&mut chosen, &key) else {
            continue;
        };
        found = true;
        match value.as_str() {
            ON => *field = true,
            OFF => *field = false,
            value => tracing::warn!(key, value, "unreadable preference, using the default"),
        }
    }
    Ok(found.then_some(chosen))
}

/// Stores every preference, in one transaction.
pub(super) fn save(db: &Db, chosen: &Chosen) -> Result<(), StoreError> {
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
    let word = |on: bool| if on { ON } else { OFF };
    db.put_settings(
        NAMESPACE,
        &[
            (STAY_CONNECTED, word(stay_connected)),
            (PLAIN_LIST, word(plain_list)),
            (NOTIFY_ALL, word(all)),
            (NOTIFY_APPROVALS, word(approvals)),
            (NOTIFY_IDLE, word(idle)),
            (NOTIFY_SHELL, word(shell)),
        ],
    )
}

/// The preference stored under `key`; `None` for a key this build does not
/// know.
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

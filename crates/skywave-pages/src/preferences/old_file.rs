//! `skywave-gui.json`, where the hub kept the preferences before they moved
//! into the database. Only read, then removed.

use std::path::Path;
use std::{fs, io};

use serde::Deserialize;

use super::{Chosen, NotificationSwitches};

const FILE: &str = "skywave-gui.json";

/// A missing field is its default: older files lack the later ones.
#[derive(Deserialize)]
#[serde(default)]
struct Prefs {
    stay_connected: bool,
    plain_list: bool,
    notifications: Notifications,
}

#[derive(Deserialize)]
#[serde(default)]
struct Notifications {
    all: bool,
    approvals: bool,
    idle: bool,
    shell: bool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        let Chosen {
            stay_connected,
            plain_list,
            notifications: _,
        } = Chosen::default();
        Prefs {
            stay_connected,
            plain_list,
            notifications: Notifications::default(),
        }
    }
}

impl Default for Notifications {
    fn default() -> Notifications {
        let NotificationSwitches {
            all,
            approvals,
            idle,
            shell,
        } = NotificationSwitches::ON;
        Notifications {
            all,
            approvals,
            idle,
            shell,
        }
    }
}

/// What the file in `dir` says; `None` when there is none, or, logged, when it
/// can't be read.
pub(super) fn read(dir: &Path) -> Option<Chosen> {
    let text = match fs::read_to_string(dir.join(FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(%error, "cannot read the old preferences file");
            return None;
        }
    };
    let prefs: Prefs = serde_json::from_str(&text)
        .inspect_err(|error| tracing::warn!(%error, "unreadable old preferences file"))
        .ok()?;
    Some(Chosen {
        stay_connected: prefs.stay_connected,
        plain_list: prefs.plain_list,
        notifications: NotificationSwitches {
            all: prefs.notifications.all,
            approvals: prefs.notifications.approvals,
            idle: prefs.notifications.idle,
            shell: prefs.notifications.shell,
        },
    })
}

/// Removes the file from `dir`, if it is there.
pub(super) fn remove(dir: &Path) {
    match fs::remove_file(dir.join(FILE)) {
        Ok(()) => tracing::info!("the preferences are in the database; their old file is gone"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, "cannot remove the old preferences file"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn read_from(json: &str) -> Option<Chosen> {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), json).unwrap();
        read(dir.path())
    }

    #[test]
    fn a_field_the_file_lacks_is_its_default() {
        let expected = Chosen {
            stay_connected: true,
            ..Chosen::default()
        };
        assert_eq!(read_from(r#"{"stay_connected":true}"#), Some(expected));
        // One this build does not know is ignored.
        assert_eq!(
            read_from(r#"{"stay_connected":true,"later":1}"#),
            Some(expected)
        );
    }

    #[test]
    fn a_missing_or_unreadable_file_says_nothing() {
        for corrupt in ["not json", r#"{"stay_connected":"yes"}"#, ""] {
            assert_eq!(read_from(corrupt), None, "{corrupt:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
        fs::create_dir(dir.path().join(FILE)).unwrap();
        assert_eq!(read(dir.path()), None);
    }
}

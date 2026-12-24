//! What the user chose for the app on this device: Stay connected (D21), the
//! layout of the session list and which alerts become system notifications
//! (D64). No server and no other head sees them, and they outlive every reset
//! of the replica.
//!
//! - [`store`]: their rows in the replica's database.
//! - [`old_file`]: the file an older build kept them in.

mod old_file;
mod store;

use std::path::Path;

use skywave_replica::Db;

/// Which alerts become system notifications. A notice of a kind is shown only
/// when `all` and that kind are on. Switching off stops new notices alone: a
/// notice already shown stays, and dismissals still go out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationSwitches {
    /// Every notification; off stops all of them below.
    pub all: bool,
    /// A session needs an approval.
    pub approvals: bool,
    /// A session's agent went from working to idle.
    pub idle: bool,
    /// A long shell run of this device's finished.
    pub shell: bool,
}

impl NotificationSwitches {
    /// Every switch on: what a fresh install gets.
    pub const ON: NotificationSwitches = NotificationSwitches {
        all: true,
        approvals: true,
        idle: true,
        shell: true,
    };
}

/// One of the [`NotificationSwitches`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationSwitch {
    All,
    Approvals,
    Idle,
    Shell,
}

/// What to ask of the background service that Stay connected runs (D21).
/// Only Kotlin's report that it runs holds the link, never this ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAsk {
    Run,
    Stop,
}

/// Why a preference was not changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PreferencesError {
    #[error("Nothing was changed: this device could not save that choice. Try again.")]
    NotSaved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Chosen {
    stay_connected: bool,
    plain_list: bool,
    notifications: NotificationSwitches,
}

impl Default for Chosen {
    fn default() -> Chosen {
        Chosen {
            stay_connected: false,
            plain_list: false,
            notifications: NotificationSwitches::ON,
        }
    }
}

/// This device's preferences, in memory as the database holds them.
#[derive(Debug)]
pub struct Preferences {
    db: Db,
    /// This device has the background service that Stay connected runs.
    background_service: bool,
    chosen: Chosen,
}

impl Preferences {
    /// The preferences stored in `db`; the defaults for what was never chosen.
    /// The first time, those an older build kept in a file in `app_dir` are
    /// moved into `db`. Never fails: what can't be read is logged and gets its
    /// default, as a lost preference is not worth failing the start over.
    pub fn open(db: Db, app_dir: &Path, background_service: bool) -> Preferences {
        let chosen = match store::load(&db) {
            Ok(Some(chosen)) => {
                // Left by a move that stopped before it removed the file.
                old_file::remove(app_dir);
                chosen
            }
            Ok(None) => move_in(&db, app_dir),
            Err(error) => {
                tracing::warn!(%error, "cannot read the preferences, using the defaults");
                Chosen::default()
            }
        };
        Preferences {
            db,
            background_service,
            chosen,
        }
    }

    /// Whether the session list shows as one plain list, not by project.
    pub fn plain_list(&self) -> bool {
        self.chosen.plain_list
    }

    pub fn notifications(&self) -> NotificationSwitches {
        self.chosen.notifications
    }

    /// Whether the link is to stay open with the app in the background;
    /// `None` where this device can't do that, so it is not offered.
    pub fn stay_connected(&self) -> Option<bool> {
        self.background_service
            .then_some(self.chosen.stay_connected)
    }

    /// What to ask of the background service when the app boots or comes
    /// back on screen: to run while Stay connected is on, as the system may
    /// have stopped it; nothing otherwise.
    pub fn service_on_wake(&self) -> Option<ServiceAsk> {
        (self.stay_connected() == Some(true)).then_some(ServiceAsk::Run)
    }

    /// What to ask of the background service so that it follows the stored
    /// choice: to run or to stop; nothing where it is not offered.
    pub fn service_to_follow(&self) -> Option<ServiceAsk> {
        self.stay_connected().map(|on| {
            if on {
                ServiceAsk::Run
            } else {
                ServiceAsk::Stop
            }
        })
    }

    /// Lays the session list out plain, or by project. Stored before this
    /// returns; a refused write changes nothing.
    pub fn set_plain_list(&mut self, plain: bool) -> Result<(), PreferencesError> {
        self.save(Chosen {
            plain_list: plain,
            ..self.chosen
        })
    }

    /// Switches Stay connected; where it is not offered nothing changes.
    /// Stored before this returns; a refused write changes nothing.
    pub fn set_stay_connected(&mut self, on: bool) -> Result<(), PreferencesError> {
        if !self.background_service {
            return Ok(());
        }
        self.save(Chosen {
            stay_connected: on,
            ..self.chosen
        })
    }

    /// Turns one notification switch, leaving the others. Stored before this
    /// returns; a refused write changes nothing.
    pub fn set_notification(
        &mut self,
        switch: NotificationSwitch,
        on: bool,
    ) -> Result<(), PreferencesError> {
        let mut notifications = self.chosen.notifications;
        match switch {
            NotificationSwitch::All => notifications.all = on,
            NotificationSwitch::Approvals => notifications.approvals = on,
            NotificationSwitch::Idle => notifications.idle = on,
            NotificationSwitch::Shell => notifications.shell = on,
        }
        self.save(Chosen {
            notifications,
            ..self.chosen
        })
    }

    fn save(&mut self, chosen: Chosen) -> Result<(), PreferencesError> {
        if chosen == self.chosen {
            return Ok(());
        }
        store::save(&self.db, &chosen).map_err(|error| {
            tracing::warn!(%error, "cannot save the preferences");
            PreferencesError::NotSaved
        })?;
        self.chosen = chosen;
        Ok(())
    }
}

/// Moves the file's preferences into `db`, which has none. The file goes only
/// once they are stored.
fn move_in(db: &Db, app_dir: &Path) -> Chosen {
    let Some(chosen) = old_file::read(app_dir) else {
        return Chosen::default();
    };
    match store::save(db, &chosen) {
        Ok(()) => old_file::remove(app_dir),
        Err(error) => {
            tracing::warn!(%error, "cannot move the preferences into the database yet");
        }
    }
    chosen
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::fs;

    use skywave_replica::Store;

    use super::*;

    /// A device with the background service, over its app directory.
    struct Device {
        dir: tempfile::TempDir,
        db: Db,
    }

    impl Device {
        fn new() -> Device {
            Device {
                dir: tempfile::tempdir().unwrap(),
                db: Db::open_in_memory().unwrap(),
            }
        }

        fn with_file(json: &str) -> Device {
            let device = Device::new();
            fs::write(device.file(), json).unwrap();
            device
        }

        fn file(&self) -> std::path::PathBuf {
            self.dir.path().join("skywave-gui.json")
        }

        fn open(&self) -> Preferences {
            Preferences::open(self.db.clone(), self.dir.path(), true)
        }
    }

    #[test]
    fn nothing_chosen_is_the_defaults() {
        let preferences = Device::new().open();
        assert_eq!(preferences.stay_connected(), Some(false));
        assert!(!preferences.plain_list());
        assert_eq!(preferences.notifications(), NotificationSwitches::ON);
    }

    #[test]
    fn the_service_is_asked_to_run_on_waking_only_while_stay_connected_is_on() {
        let device = Device::new();
        let mut preferences = device.open();
        assert_eq!(preferences.service_on_wake(), None);
        assert_eq!(preferences.service_to_follow(), Some(ServiceAsk::Stop));
        preferences.set_stay_connected(true).unwrap();
        assert_eq!(preferences.service_on_wake(), Some(ServiceAsk::Run));
        assert_eq!(preferences.service_to_follow(), Some(ServiceAsk::Run));

        // The database may have been written by a device that offered it.
        let elsewhere = Preferences::open(device.db.clone(), device.dir.path(), false);
        assert_eq!(elsewhere.service_on_wake(), None);
        assert_eq!(elsewhere.service_to_follow(), None);
    }

    #[test]
    fn each_choice_is_kept_beside_the_others() {
        let device = Device::new();
        let mut preferences = device.open();
        preferences.set_stay_connected(true).unwrap();
        preferences.set_plain_list(true).unwrap();
        preferences
            .set_notification(NotificationSwitch::Idle, false)
            .unwrap();

        for preferences in [preferences, device.open()] {
            assert_eq!(preferences.stay_connected(), Some(true));
            assert!(preferences.plain_list());
            assert_eq!(
                preferences.notifications(),
                NotificationSwitches {
                    idle: false,
                    ..NotificationSwitches::ON
                }
            );
        }
    }

    #[test]
    fn each_switch_turns_its_own_kind() {
        let on = NotificationSwitches::ON;
        for (switch, expected) in [
            (
                NotificationSwitch::All,
                NotificationSwitches { all: false, ..on },
            ),
            (
                NotificationSwitch::Approvals,
                NotificationSwitches {
                    approvals: false,
                    ..on
                },
            ),
            (
                NotificationSwitch::Idle,
                NotificationSwitches { idle: false, ..on },
            ),
            (
                NotificationSwitch::Shell,
                NotificationSwitches { shell: false, ..on },
            ),
        ] {
            let device = Device::new();
            device.open().set_notification(switch, false).unwrap();
            assert_eq!(device.open().notifications(), expected, "{switch:?}");
        }
    }

    #[test]
    fn a_refused_write_changes_nothing() {
        let device = Device::new();
        let mut preferences = device.open();
        device.db.refuse_writes().unwrap();
        assert_eq!(
            preferences.set_plain_list(true),
            Err(PreferencesError::NotSaved)
        );
        assert!(!preferences.plain_list());
    }

    #[test]
    fn without_the_background_service_stay_connected_is_not_offered() {
        let device = Device::with_file(r#"{"stay_connected":true}"#);
        let mut preferences = Preferences::open(device.db.clone(), device.dir.path(), false);
        assert_eq!(preferences.stay_connected(), None);
        preferences.set_stay_connected(false).unwrap();
        assert_eq!(preferences.stay_connected(), None);
        assert_eq!(device.open().stay_connected(), Some(true), "left as it was");
    }

    #[test]
    fn the_old_file_moves_in_once() {
        let device = Device::with_file(
            r#"{"stay_connected":true,"plain_list":true,
                "notifications":{"all":true,"approvals":true,"idle":false,"shell":true}}"#,
        );
        for _ in 0..2 {
            let preferences = device.open();
            assert_eq!(preferences.stay_connected(), Some(true));
            assert!(preferences.plain_list());
            assert!(!preferences.notifications().idle);
            assert!(!device.file().exists());
        }
    }

    /// The move stored them and stopped before it removed the file; the user
    /// chose otherwise since.
    #[test]
    fn a_file_left_behind_does_not_undo_a_later_choice() {
        let device = Device::with_file(r#"{"plain_list":true}"#);
        device.open().set_plain_list(false).unwrap();
        fs::write(device.file(), r#"{"plain_list":true}"#).unwrap();
        assert!(!device.open().plain_list());
        assert!(!device.file().exists());
    }

    #[test]
    fn a_file_that_could_not_move_in_stays_and_is_used() {
        let device = Device::with_file(r#"{"plain_list":true}"#);
        device.db.refuse_writes().unwrap();
        assert!(device.open().plain_list());
        assert!(device.file().exists());
    }

    #[test]
    fn a_value_this_build_cannot_read_is_its_default() {
        let device = Device::new();
        device.open().set_plain_list(true).unwrap();
        device
            .db
            .lock()
            .execute(
                "UPDATE settings SET value = 'maybe' WHERE key = 'preferences.notify_all'",
                [],
            )
            .unwrap();
        let preferences = device.open();
        assert!(preferences.plain_list());
        assert_eq!(preferences.notifications(), NotificationSwitches::ON);
    }

    /// Both ways to reset it: in place, and by a new database when the old
    /// one is of a newer schema.
    #[test]
    fn they_outlive_a_reset_of_the_replica() {
        let app = tempfile::tempdir().unwrap();
        let data = app.path().join("skywave");
        let open = || Preferences::open(Db::open(&data).unwrap(), app.path(), true);
        open().set_plain_list(true).unwrap();
        Store::reset_replica(&data).unwrap();
        assert!(open().plain_list());

        Db::open(&data)
            .unwrap()
            .lock()
            .pragma_update(None, "user_version", 999)
            .unwrap();
        Store::reset_replica(&data).unwrap();
        assert!(open().plain_list());
    }
}

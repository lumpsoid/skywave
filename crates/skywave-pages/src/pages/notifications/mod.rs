//! The notifications page: which alerts become system notifications on this
//! device. The switches are the [`Preferences`]'.

use crate::preferences::{NotificationSwitch, NotificationSwitches, Preferences, PreferencesError};

/// What the notifications page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationsScreen {
    pub switches: NotificationSwitches,
    /// The kinds can be switched: not while all of them are off, when each
    /// keeps its value.
    pub kinds_enabled: bool,
}

/// The notifications page.
#[derive(Debug, Default)]
pub struct NotificationsPage {
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    /// Shown by the `Open` of `visit`; only its own `Close` ends it.
    Open { visit: u32 },
}

impl NotificationsPage {
    /// Opens the page for `visit`.
    pub fn open(&mut self, visit: u32, preferences: &Preferences) -> NotificationsScreen {
        self.state = State::Open { visit };
        screen(preferences)
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close`
    /// that comes after the next `Open` changes nothing.
    pub fn close(&mut self, visit: u32) {
        if matches!(self.state, State::Open { visit: open } if open == visit) {
            self.state = State::Closed;
        }
    }

    /// Turns `switch` on or off, stored before this returns. A kind changes
    /// nothing while all of them are off. `None` while closed.
    pub fn turn(
        &mut self,
        switch: NotificationSwitch,
        on: bool,
        preferences: &mut Preferences,
    ) -> Result<Option<NotificationsScreen>, PreferencesError> {
        if matches!(self.state, State::Closed) {
            return Ok(None);
        }
        if switch == NotificationSwitch::All || screen(preferences).kinds_enabled {
            preferences.set_notification(switch, on)?;
        }
        Ok(Some(screen(preferences)))
    }
}

fn screen(preferences: &Preferences) -> NotificationsScreen {
    let switches = preferences.notifications();
    NotificationsScreen {
        switches,
        kinds_enabled: switches.all,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::Db;

    use super::*;

    const ON: NotificationSwitches = NotificationSwitches::ON;

    struct Fixture {
        db: Db,
        preferences: Preferences,
        page: NotificationsPage,
    }

    impl Fixture {
        /// The page open for visit 1.
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let db = Db::open_in_memory().unwrap();
            let mut fixture = Fixture {
                preferences: Preferences::open(db.clone(), dir.path(), false),
                db,
                page: NotificationsPage::default(),
            };
            fixture.page.open(1, &fixture.preferences);
            fixture
        }

        fn turn(&mut self, switch: NotificationSwitch, on: bool) -> Option<NotificationsScreen> {
            self.page.turn(switch, on, &mut self.preferences).unwrap()
        }
    }

    #[test]
    fn a_kind_is_switched_and_the_others_stay() {
        let mut f = Fixture::new();
        let idle_off = NotificationsScreen {
            switches: NotificationSwitches { idle: false, ..ON },
            kinds_enabled: true,
        };
        assert_eq!(f.turn(NotificationSwitch::Idle, false), Some(idle_off));
        assert_eq!(f.page.open(2, &f.preferences), idle_off);
    }

    #[test]
    fn with_all_off_the_kinds_keep_their_values_and_cannot_change() {
        let mut f = Fixture::new();
        f.turn(NotificationSwitch::Shell, false);
        let off = NotificationsScreen {
            switches: NotificationSwitches {
                all: false,
                shell: false,
                ..ON
            },
            kinds_enabled: false,
        };
        assert_eq!(f.turn(NotificationSwitch::All, false), Some(off));
        assert_eq!(f.turn(NotificationSwitch::Shell, true), Some(off));
        assert_eq!(
            f.turn(NotificationSwitch::All, true),
            Some(NotificationsScreen {
                switches: NotificationSwitches { shell: false, ..ON },
                kinds_enabled: true,
            })
        );
    }

    #[test]
    fn a_refused_write_fails_and_the_switch_stays() {
        let mut f = Fixture::new();
        f.db.refuse_writes().unwrap();
        assert_eq!(
            f.page
                .turn(NotificationSwitch::Idle, false, &mut f.preferences),
            Err(PreferencesError::NotSaved)
        );
        assert_eq!(f.preferences.notifications(), ON);
    }

    #[test]
    fn only_its_own_close_ends_it_and_closed_it_changes_nothing() {
        let mut f = Fixture::new();
        f.page.open(2, &f.preferences);
        f.page.close(1);
        assert!(f.turn(NotificationSwitch::Idle, true).is_some());
        f.page.close(2);
        assert_eq!(f.turn(NotificationSwitch::Idle, false), None);
        assert_eq!(f.preferences.notifications(), ON);
    }
}

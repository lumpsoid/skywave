//! The notifications page's mapping: intents to calls of its controller, and
//! its screen to [`NotificationsShown`].

use skywave_pages::pages::notifications::{NotificationsPage, NotificationsScreen};
use skywave_pages::preferences::NotificationSwitch;

use super::forward::PageIntent;
use super::{Out, Shared};
use crate::signals::{NotificationSwitchView, NotificationsIntent, NotificationsShown};

impl PageIntent for NotificationsIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            NotificationsIntent::Open { epoch, .. } => Some(*epoch),
            NotificationsIntent::Close { .. } | NotificationsIntent::Turn { .. } => None,
        }
    }
}

/// Answers one notifications intent with the page's screen, or its failure.
/// Nothing while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut NotificationsPage,
    intent: NotificationsIntent,
) -> Vec<Out> {
    let preferences = &mut shared.preferences;
    let screen = match intent {
        NotificationsIntent::Open { epoch: _, visit } => Ok(Some(page.open(visit, preferences))),
        NotificationsIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        NotificationsIntent::Turn { which, on } => page.turn(which.into(), on, preferences),
    };
    let shown = match screen {
        Ok(screen) => screen.map(shown),
        Err(error) => Some(NotificationsShown::Failed {
            message: error.to_string(),
        }),
    };
    shown.map(Out::Notifications).into_iter().collect()
}

fn shown(screen: NotificationsScreen) -> NotificationsShown {
    let NotificationsScreen {
        switches,
        kinds_enabled,
    } = screen;
    NotificationsShown::Switches {
        all: switches.all,
        approvals: switches.approvals,
        idle: switches.idle,
        shell: switches.shell,
        kinds_enabled,
    }
}

impl From<NotificationSwitchView> for NotificationSwitch {
    fn from(switch: NotificationSwitchView) -> NotificationSwitch {
        match switch {
            NotificationSwitchView::All => NotificationSwitch::All,
            NotificationSwitchView::Approvals => NotificationSwitch::Approvals,
            NotificationSwitchView::Idle => NotificationSwitch::Idle,
            NotificationSwitchView::Shell => NotificationSwitch::Shell,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_pages::preferences::{NotificationSwitches, PreferencesError};

    use super::super::tests::Synced;
    use super::super::{Request, Worker};
    use super::*;
    use crate::head::HeadPreferences;

    const OPEN: NotificationsIntent = NotificationsIntent::Open { epoch: 0, visit: 1 };

    fn answer(worker: &mut Worker, intent: NotificationsIntent) -> Vec<Out> {
        worker.answer(Request::Notifications(intent))
    }

    fn turn(which: NotificationSwitchView, on: bool) -> NotificationsIntent {
        NotificationsIntent::Turn { which, on }
    }

    /// The page with `switches`, then what the head is told of them.
    fn turned(switches: NotificationSwitches) -> [Out; 2] {
        [
            Out::Notifications(NotificationsShown::Switches {
                all: switches.all,
                approvals: switches.approvals,
                idle: switches.idle,
                shell: switches.shell,
                kinds_enabled: switches.all,
            }),
            Out::Head(HeadPreferences {
                stay_connected: None,
                notifications: switches,
            }),
        ]
    }

    #[test]
    fn each_switch_turns_its_own_and_the_head_hears_of_it() {
        let mut worker = Synced::new().worker;
        let [shown, _] = turned(NotificationSwitches::ON);
        assert_eq!(answer(&mut worker, OPEN), [shown]);

        let mut switches = NotificationSwitches::ON;
        switches.approvals = false;
        let outs = answer(&mut worker, turn(NotificationSwitchView::Approvals, false));
        assert_eq!(outs, turned(switches));
        switches.idle = false;
        let outs = answer(&mut worker, turn(NotificationSwitchView::Idle, false));
        assert_eq!(outs, turned(switches));
        switches.shell = false;
        let outs = answer(&mut worker, turn(NotificationSwitchView::Shell, false));
        assert_eq!(outs, turned(switches));
        switches.all = false;
        let outs = answer(&mut worker, turn(NotificationSwitchView::All, false));
        assert_eq!(outs, turned(switches));
    }

    #[test]
    fn a_refused_write_goes_out_as_failed() {
        let mut synced = Synced::new();
        answer(&mut synced.worker, OPEN);
        synced.replica.core.db().refuse_writes().unwrap();
        let outs = answer(
            &mut synced.worker,
            turn(NotificationSwitchView::Idle, false),
        );
        let [_, unchanged] = turned(NotificationSwitches::ON);
        let failed = Out::Notifications(NotificationsShown::Failed {
            message: PreferencesError::NotSaved.to_string(),
        });
        assert_eq!(outs, [failed, unchanged]);
    }

    #[test]
    fn closing_answers_nothing() {
        let mut worker = Synced::new().worker;
        answer(&mut worker, OPEN);
        assert_eq!(
            answer(&mut worker, NotificationsIntent::Close { visit: 1 }),
            []
        );
    }
}

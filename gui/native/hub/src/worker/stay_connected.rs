//! The background service behind Stay connected (D21): when Dart is asked to
//! start or stop it. What holds the link is Kotlin's report that it runs,
//! never the preference.

use super::{Out, Shared};
use crate::signals::PlatformEffect;

/// Asks for the service while it is wanted: after a boot and on coming back on
/// screen, as the system may have stopped it. Starting a running service
/// starts nothing, but Kotlin reports `running` again, which a fresh head
/// needs.
pub(crate) fn ask(shared: &Shared) -> Vec<Out> {
    if shared.preferences.stay_connected() == Some(true) {
        vec![service(true)]
    } else {
        Vec::new()
    }
}

/// Asks for the service to follow the preference just stored: to run or to
/// stop. Nothing where it is not offered.
pub(crate) fn follow(shared: &Shared) -> Option<Out> {
    shared.preferences.stay_connected().map(service)
}

/// Switches Stay connected and asks for the service to follow, once stored.
/// Where it is not offered nothing changes.
pub(crate) fn set(shared: &mut Shared, on: bool) -> Vec<Out> {
    if shared.preferences.stay_connected().is_none() {
        tracing::debug!(on, "stay connected is not offered here");
        return Vec::new();
    }
    match shared.preferences.set_stay_connected(on) {
        Ok(()) => vec![service(on)],
        // Settings has no channel of its own to say it on yet.
        Err(error) => vec![Out::Effect(PlatformEffect::Error {
            text: error.to_string(),
        })],
    }
}

fn service(run: bool) -> Out {
    Out::Effect(PlatformEffect::BackgroundService { run })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_pages::preferences::{NotificationSwitches, PreferencesError};

    use super::super::tests::Replica;
    use super::super::{Clock, Request, Worker};
    use super::*;
    use crate::head::HeadPreferences;

    /// A worker on a device with the background service.
    fn android(replica: &Replica) -> Worker {
        replica.worker_with(Clock::WALL, true)
    }

    fn told(stay_connected: Option<bool>) -> Out {
        Out::Head(HeadPreferences {
            stay_connected,
            notifications: NotificationSwitches::ON,
        })
    }

    #[test]
    fn switching_it_asks_for_the_service_to_follow_and_is_kept() {
        let replica = Replica::new();
        let mut worker = android(&replica);
        assert_eq!(
            worker.answer(Request::SetStayConnected(true)),
            [service(true), told(Some(true))]
        );
        // The next worker finds it stored.
        let mut worker = android(&replica);
        assert_eq!(worker.answer(Request::Booted), [service(true)]);
        assert_eq!(
            worker.answer(Request::SetStayConnected(false)),
            [service(false), told(Some(false))]
        );
    }

    #[test]
    fn while_on_a_boot_and_coming_on_screen_ask_for_the_service_again() {
        let replica = Replica::new();
        let mut worker = android(&replica);
        assert_eq!(worker.answer(Request::Booted), []);
        worker.answer(Request::SetStayConnected(true));
        assert_eq!(worker.answer(Request::Booted), [service(true)]);
        assert_eq!(worker.answer(Request::OnScreen(false)), []);
        assert_eq!(worker.answer(Request::OnScreen(true)), [service(true)]);

        worker.answer(Request::SetStayConnected(false));
        assert_eq!(worker.answer(Request::Booted), []);
        assert_eq!(worker.answer(Request::OnScreen(true)), []);
    }

    #[test]
    fn a_choice_that_cannot_be_saved_is_said_and_leaves_the_service() {
        let replica = Replica::new();
        let mut worker = android(&replica);
        replica.core.db().refuse_writes().unwrap();
        let said = Out::Effect(PlatformEffect::Error {
            text: PreferencesError::NotSaved.to_string(),
        });
        assert_eq!(
            worker.answer(Request::SetStayConnected(true)),
            [said, told(Some(false))]
        );
    }

    /// The database may have been written by a device that offered it.
    #[test]
    fn where_it_is_not_offered_nothing_asks_for_the_service() {
        let replica = Replica::new();
        android(&replica).answer(Request::SetStayConnected(true));
        let mut worker = replica.worker(Clock::WALL);
        assert_eq!(worker.answer(Request::Booted), []);
        assert_eq!(worker.answer(Request::OnScreen(true)), []);
        assert_eq!(worker.answer(Request::SetStayConnected(true)), [told(None)]);
    }
}

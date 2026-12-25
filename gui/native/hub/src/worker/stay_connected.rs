//! The background service behind Stay connected (D21): what the preferences
//! ask of it, as the signal Dart carries out. What holds the link is
//! Kotlin's report that it runs, never the preference.

use skywave_pages::preferences::ServiceAsk;

use super::{Out, Shared};
use crate::signals::BackgroundServiceShown;

/// What the preferences ask of the service after a boot and on coming back on
/// screen ([`Preferences::service_on_wake`]). Starting a running service
/// starts nothing, but Kotlin reports `running` again, which a fresh head
/// needs.
///
/// [`Preferences::service_on_wake`]: skywave_pages::preferences::Preferences::service_on_wake
pub(crate) fn ask(shared: &Shared) -> Vec<Out> {
    shared
        .preferences
        .service_on_wake()
        .map(service)
        .into_iter()
        .collect()
}

/// `ask` as the signal Dart carries out.
pub(crate) fn service(ask: ServiceAsk) -> Out {
    Out::BackgroundService(ask.into())
}

impl From<ServiceAsk> for BackgroundServiceShown {
    fn from(ask: ServiceAsk) -> Self {
        let run = match ask {
            ServiceAsk::Run => true,
            ServiceAsk::Stop => false,
        };
        Self { run }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::tests::Replica;
    use super::super::{Request, WallClock, Worker};
    use super::*;
    use crate::signals::SettingsIntent;

    /// A worker on a device with the background service, with Settings open.
    fn android(replica: &Replica) -> Worker {
        opened(replica.worker_with(WallClock::WALL, true))
    }

    fn opened(mut worker: Worker) -> Worker {
        let open = SettingsIntent::Open { epoch: 0, visit: 1 };
        worker.answer(Request::Settings(open));
        worker
    }

    /// Answers a boot with what is not `Booted`.
    fn booted(worker: &mut Worker) -> Vec<Out> {
        let mut outs = worker.answer(Request::Booted);
        outs.retain(|out| !matches!(out, Out::Booted(_)));
        outs
    }

    /// Switches it on Settings, and answers with what is not the page's.
    fn switch(worker: &mut Worker, on: bool) -> Vec<Out> {
        let intent = SettingsIntent::SetStayConnected { on };
        let mut outs = worker.answer(Request::Settings(intent));
        outs.retain(|out| !matches!(out, Out::Settings(_)));
        outs
    }

    #[test]
    fn switching_it_asks_for_the_service_to_follow_and_is_kept() {
        let replica = Replica::new();
        assert_eq!(
            switch(&mut android(&replica), true),
            [service(ServiceAsk::Run)]
        );
        // The next worker finds it stored.
        let mut worker = android(&replica);
        assert_eq!(booted(&mut worker), [service(ServiceAsk::Run)]);
        assert_eq!(switch(&mut worker, false), [service(ServiceAsk::Stop)]);
    }

    #[test]
    fn while_on_a_boot_and_coming_on_screen_ask_for_the_service_again() {
        let replica = Replica::new();
        let mut worker = android(&replica);
        assert_eq!(booted(&mut worker), []);
        switch(&mut worker, true);
        assert_eq!(booted(&mut worker), [service(ServiceAsk::Run)]);
        assert_eq!(worker.answer(Request::OnScreen(false)), []);
        assert_eq!(
            worker.answer(Request::OnScreen(true)),
            [service(ServiceAsk::Run)]
        );

        switch(&mut worker, false);
        assert_eq!(booted(&mut worker), []);
        assert_eq!(worker.answer(Request::OnScreen(true)), []);
    }

    #[test]
    fn a_choice_that_cannot_be_saved_leaves_the_service() {
        let replica = Replica::new();
        let mut worker = android(&replica);
        replica.core.db().refuse_writes().unwrap();
        assert_eq!(switch(&mut worker, true), []);
        assert_eq!(booted(&mut worker), []);
    }

    /// The database may have been written by a device that offered it.
    #[test]
    fn where_it_is_not_offered_nothing_asks_for_the_service() {
        let replica = Replica::new();
        switch(&mut android(&replica), true);
        let mut worker = opened(replica.worker(WallClock::WALL));
        assert_eq!(booted(&mut worker), []);
        assert_eq!(worker.answer(Request::OnScreen(true)), []);
        assert_eq!(switch(&mut worker, true), []);
    }
}

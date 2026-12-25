//! `Booted`, with the page the app starts on (C6).

use skywave_pages::pages::start::{StartPage, start_page};
use skywave_replica::Core;

use super::Out;
use crate::signals::{Booted, StartPageView};

/// Tells Dart the core is open, and which page it starts on.
pub(crate) fn booted(core: &Core) -> Out {
    Out::Booted(Booted {
        start: start_page(core).into(),
    })
}

impl From<StartPage> for StartPageView {
    fn from(page: StartPage) -> StartPageView {
        match page {
            StartPage::Pairing => StartPageView::Pairing,
            StartPage::SessionList => StartPageView::SessionList,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::tests::{Replica, Synced};
    use super::super::{Request, WallClock};
    use super::*;

    fn start(outs: &[Out]) -> StartPageView {
        match outs.first() {
            Some(Out::Booted(booted)) => booted.start,
            other => panic!("not booted first: {other:?}"),
        }
    }

    #[test]
    fn a_boot_starts_a_device_never_paired_on_pairing_and_a_paired_one_on_the_list() {
        let replica = Replica::new();
        let unpaired = replica.worker(WallClock::WALL).answer(Request::Booted);
        assert_eq!(start(&unpaired), StartPageView::Pairing);

        let mut synced = Synced::new();
        let paired = synced.worker.answer(Request::Booted);
        assert_eq!(start(&paired), StartPageView::SessionList);
    }
}

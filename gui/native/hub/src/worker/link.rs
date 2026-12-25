//! The link page's mapping: intents to calls of its controller, and its
//! screen to [`LinkShown`].

use skywave_pages::pages::link::{
    ApprovalsBell, LinkBanner, LinkModules, LinkPage, LinkPageError, LinkScreen,
    LinkState as PageState, RepairNotice,
};

use super::forward::PageIntent;
use super::{Clock, Out, Shared};
use crate::signals::{
    ApprovalsElsewhereView, LinkBannerView, LinkIntent, LinkShown, LinkState, RepairNoticeView,
    count,
};

impl PageIntent for LinkIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            LinkIntent::Open { epoch, .. } => Some(*epoch),
            LinkIntent::Close { .. }
            | LinkIntent::Retry
            | LinkIntent::ResetReplica
            | LinkIntent::DismissLogin { .. }
            | LinkIntent::DismissRepair { .. } => None,
        }
    }
}

/// Answers one link intent with the page's screen, or its failure. Nothing
/// while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut LinkPage,
    intent: LinkIntent,
    clock: Clock,
) -> Vec<Out> {
    if let LinkIntent::Close { visit } = intent {
        page.close(visit);
        return Vec::new();
    }
    let screen = clock.run(|now| match intent {
        LinkIntent::Open { epoch: _, visit } => Ok(Some(page.open(visit, &shared.core, now))),
        LinkIntent::Close { .. } => Ok(None),
        LinkIntent::Retry => page.retry(modules(shared), now),
        LinkIntent::ResetReplica => page.reset_replica(modules(shared), now),
        LinkIntent::DismissLogin { warning } => Ok(page.dismiss_login(warning, &shared.core, now)),
        LinkIntent::DismissRepair { title } => Ok(page.dismiss_repair(&title, &shared.core, now)),
    });
    answer(screen).into_iter().collect()
}

/// The link screen if the replica's change, or the time passed, changed it.
/// `None` while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut LinkPage, clock: Clock) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    let core = &shared.core;
    answer(clock.run(|now| Ok::<_, LinkPageError>(page.synced(core, now))))
}

fn modules(shared: &mut Shared) -> LinkModules<'_> {
    LinkModules {
        core: &mut shared.core,
    }
}

fn answer(screen: Result<Option<LinkScreen>, String>) -> Option<Out> {
    let shown = match screen {
        Ok(screen) => shown(screen?),
        Err(message) => LinkShown::Failed { message },
    };
    Some(Out::Link(shown))
}

fn shown(screen: LinkScreen) -> LinkShown {
    LinkShown::Link {
        state: screen.state.into(),
        status_label: screen.status,
        connection_label: screen.connection,
        can_retry: screen.can_retry,
        banner: screen.banner.map(banner_view),
        elsewhere: screen.elsewhere.map(elsewhere_view),
        repair: screen.repair.map(repair_view),
    }
}

fn repair_view(notice: RepairNotice) -> RepairNoticeView {
    RepairNoticeView {
        title: notice.title.to_owned(),
        body: notice.body.to_owned(),
        can_retry: notice.can_retry,
    }
}

fn banner_view(banner: LinkBanner) -> LinkBannerView {
    LinkBannerView {
        stopped_label: banner.stopped,
        logged_out_label: banner.logged_out,
        login_label: banner.login,
        can_retry: banner.can_retry,
        can_reset_replica: banner.can_reset,
    }
}

fn elsewhere_view(bell: ApprovalsBell) -> ApprovalsElsewhereView {
    ApprovalsElsewhereView {
        count: count(bell.count),
        label: bell.label,
        next_session_id: bell.next.0.to_string(),
    }
}

impl From<PageState> for LinkState {
    fn from(state: PageState) -> LinkState {
        match state {
            PageState::Unpaired => LinkState::Unpaired,
            PageState::Connecting => LinkState::Connecting,
            PageState::Online => LinkState::Online,
            PageState::CatchingUp => LinkState::CatchingUp,
            PageState::Reconnecting => LinkState::Reconnecting,
            PageState::RepairNeeded => LinkState::RepairNeeded,
            PageState::ProtocolMismatch => LinkState::ProtocolMismatch,
            PageState::HistoryLost => LinkState::HistoryLost,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::{TimeDelta, Utc};
    use skywave_proto::HelloResponse;
    use skywave_replica::{
        Action, LinkRejection, LinkReport, OwnerRequest, PairedLink, Request as CoreRequest, Seq,
    };

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked, next_request};
    use super::*;

    const OPEN: LinkIntent = LinkIntent::Open { epoch: 0, visit: 1 };

    /// The agent's login expires in two days.
    const WARNING: &str = "agent login expires in 2 days · log in again on the server";

    /// An online worker whose server's agent login expires soon, by the test
    /// clock, which counts from 1970.
    fn expiring() -> Synced {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Devices(HelloResponse {
            login_expires: Some(chrono::DateTime::UNIX_EPOCH + TimeDelta::hours(47)),
            ..hello()
        }));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        synced.requests.try_iter().for_each(drop);
        synced
    }

    fn link(synced: &mut Synced, intent: LinkIntent) -> Vec<Out> {
        synced.worker.answer(Request::Link(intent))
    }

    fn lost() -> Request {
        linked(LinkReport::Shown(PairedLink::Rejected(
            LinkRejection::HistoryLost {
                have: Seq(9),
                server: Seq(4),
            },
        )))
    }

    #[test]
    fn opening_shows_the_link_whole_and_a_dismissed_warning_goes() {
        let mut synced = expiring();
        let online = |banner| LinkShown::Link {
            state: LinkState::Online,
            status_label: None,
            connection_label: "Connected · 5 ms".into(),
            can_retry: false,
            banner,
            elsewhere: None,
            repair: None,
        };
        let warned = online(Some(LinkBannerView {
            stopped_label: None,
            logged_out_label: None,
            login_label: Some(WARNING.into()),
            can_retry: false,
            can_reset_replica: false,
        }));
        assert_eq!(link(&mut synced, OPEN), [Out::Link(warned)]);

        let dismiss = LinkIntent::DismissLogin {
            warning: WARNING.into(),
        };
        assert_eq!(link(&mut synced, dismiss), [Out::Link(online(None))]);
    }

    #[test]
    fn it_follows_what_sync_and_a_change_beside_it_bring_and_nothing_else() {
        let mut synced = expiring();
        link(&mut synced, OPEN);
        let outs = synced.worker.answer(lost());
        assert!(
            matches!(
                &outs[..],
                [Out::Link(LinkShown::Link {
                    state: LinkState::HistoryLost,
                    ..
                })]
            ),
            "{outs:?}"
        );
        assert_eq!(synced.worker.answer(next_request()), []);

        // Beside the worker, as a test can: found at its next request.
        synced.replica.core.dispatch(Action::ResetReplica).unwrap();
        let outs = synced.worker.answer(next_request());
        assert!(
            matches!(
                &outs[..],
                [Out::Link(LinkShown::Link {
                    state: LinkState::Connecting,
                    ..
                })]
            ),
            "{outs:?}"
        );
        assert_eq!(
            synced
                .worker
                .answer(Request::Owner(OwnerRequest::OutboxChanged)),
            []
        );
    }

    #[test]
    fn the_re_pair_notice_goes_out_until_it_is_dismissed() {
        let mut synced = expiring();
        link(&mut synced, OPEN);
        let repair = |outs: Vec<Out>| match <[Out; 1]>::try_from(outs) {
            Ok([Out::Link(LinkShown::Link { repair, .. })]) => repair,
            other => panic!("expected the link, got {other:?}"),
        };
        let revoked = linked(LinkReport::Shown(PairedLink::Rejected(
            LinkRejection::Revoked,
        )));
        let notice = repair(synced.worker.answer(revoked)).unwrap();
        assert_eq!(notice.title, "This device was revoked.");
        assert!(!notice.can_retry);

        let dismiss = LinkIntent::DismissRepair {
            title: notice.title,
        };
        assert_eq!(repair(link(&mut synced, dismiss)), None);
    }

    #[test]
    fn a_retry_reaches_the_engine() {
        let mut synced = expiring();
        link(&mut synced, OPEN);
        synced
            .worker
            .answer(linked(LinkReport::Shown(PairedLink::Reconnecting {
                attempt: 1,
                retry_at: Utc::now(),
                offline_since: Utc::now(),
                reason: skywave_replica::LinkFailure::Unreachable,
            })));
        synced.requests.try_iter().for_each(drop);
        assert_eq!(link(&mut synced, LinkIntent::Retry).len(), 1);
        assert!(
            synced
                .requests
                .try_iter()
                .any(|request| matches!(request, CoreRequest::RetryNow))
        );
    }

    /// The lifecycle's retry, with no page open: the app came back on screen
    /// while the background service held the link.
    #[test]
    fn the_apps_retry_reaches_the_engine_with_no_page_open() {
        let mut synced = expiring();
        synced
            .worker
            .answer(linked(LinkReport::Shown(PairedLink::Reconnecting {
                attempt: 1,
                retry_at: Utc::now(),
                offline_since: Utc::now(),
                reason: skywave_replica::LinkFailure::Unreachable,
            })));
        synced.requests.try_iter().for_each(drop);
        assert_eq!(synced.worker.answer(Request::RetryNow), []);
        assert!(
            synced
                .requests
                .try_iter()
                .any(|request| matches!(request, CoreRequest::RetryNow))
        );
    }

    #[test]
    fn a_refused_reset_goes_out_as_failed() {
        let mut synced = expiring();
        link(&mut synced, OPEN);
        synced.worker.answer(lost());
        synced.replica.core.db().refuse_writes().unwrap();
        let outs = link(&mut synced, LinkIntent::ResetReplica);
        assert!(
            matches!(&outs[..], [Out::Link(LinkShown::Failed { .. })]),
            "{outs:?}"
        );
    }

    #[test]
    fn a_closed_page_answers_nothing() {
        let mut synced = expiring();
        link(&mut synced, OPEN);
        assert_eq!(link(&mut synced, LinkIntent::Close { visit: 1 }), []);
        assert_eq!(synced.worker.answer(lost()), []);
        assert_eq!(link(&mut synced, LinkIntent::Retry), []);
    }
}

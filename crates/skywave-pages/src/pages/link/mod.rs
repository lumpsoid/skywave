//! The link page: the banner over every page and what each app bar says of
//! the link, the approvals waiting in other sessions, the agent's login, and
//! the notice that only pairing again brings the link back.
//! Its widget lives as long as the app.
//!
//! Everything it shows is read from the replica for every screen; its own
//! state is only what the user dismissed.

mod wording;

use chrono::{DateTime, Utc};
use skywave_present::{link::repair_notice, login};
use skywave_replica::{Action, Core, Link, LinkFacts, LinkRejection, SessionId};

/// What the link page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkScreen {
    pub state: LinkState,
    /// The app bar's line while the link is on its way back; `None` while
    /// there is nothing to say or the banner says it.
    pub status: Option<String>,
    /// The link for Settings, always said. Carries the round trip while
    /// online, so it changes on every ping.
    pub connection: String,
    /// A retry would do something now.
    pub can_retry: bool,
    /// What the user must act on; `None` for nothing.
    pub banner: Option<LinkBanner>,
    /// `None` while no approval waits outside the open session.
    pub elsewhere: Option<ApprovalsBell>,
    /// Over the whole app; `None` once dismissed, until the link stops again.
    pub repair: Option<RepairNotice>,
}

/// The link's state, for its colour and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    /// Never paired: no server to connect to.
    Unpaired,
    Connecting,
    Online,
    /// Pulling events; the local replica shows meanwhile.
    CatchingUp,
    /// Down, waiting to try again; a retry skips the wait.
    Reconnecting,
    /// Only pairing again, or a fix on the server, brings the link back.
    RepairNeeded,
    /// Client and server speak different protocol versions.
    ProtocolMismatch,
    /// The server's log lost events this device holds; sync stopped until the
    /// user resets the replica.
    HistoryLost,
}

/// The banner. At least one line is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkBanner {
    /// Why the link stopped until the user acts.
    pub stopped: Option<String>,
    /// The server's agent is not logged in. Can't be dismissed: nothing works
    /// until it is.
    pub logged_out: Option<String>,
    /// The agent's login expires soon, or has. `None` once dismissed, until
    /// its words change (the next day), and while the agent is logged out.
    pub login: Option<String>,
    /// The banner offers a retry.
    pub can_retry: bool,
    /// The banner offers to replace this device's copy with the server's log.
    pub can_reset: bool,
}

/// The approvals waiting outside the open session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalsBell {
    pub count: usize,
    pub label: String,
    /// The session of the next one to answer.
    pub next: SessionId,
}

/// Only pairing again, or a fix on the server, brings the link back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepairNotice {
    /// A sentence: `This device was revoked.`
    pub title: &'static str,
    /// What happened and what to do.
    pub body: &'static str,
    /// The notice offers a retry: a fix on the server may do.
    pub can_retry: bool,
}

/// Why an intent on the link page failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkPageError {
    #[error("The link was not retried: this device could not read its own data. Try again.")]
    NotRetried,
    #[error(
        "The local data was not reset: this device could not write it. Free some space, then \
         try again."
    )]
    NotReset,
}

/// The shared modules a link operation uses, lent for one call.
pub struct LinkModules<'a> {
    pub core: &'a mut Core,
}

/// The link page.
#[derive(Debug, Default)]
pub struct LinkPage {
    /// The login warning the user dismissed, as it was worded. Kept over a
    /// close: a new window is no new warning.
    dismissed: Option<String>,
    /// The user went on without pairing again. Holds until the link has no
    /// notice any more, and over a close.
    repair_dismissed: bool,
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open {
        /// The `Open` that showed the page; only its own `Close` ends it.
        visit: u32,
        /// The last screen answered with.
        shown: Box<LinkScreen>,
    },
}

impl LinkPage {
    /// Opens the page for `visit`.
    pub fn open(&mut self, visit: u32, core: &Core, now: i64) -> LinkScreen {
        self.follow(core);
        let shown = self.look(core, now);
        self.state = State::Open {
            visit,
            shown: Box::new(shown.clone()),
        };
        shown
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open { visit: open, .. } if *open == visit) {
            self.state = State::Closed;
        }
    }

    /// Whether the page is open. A closed page answers nothing, so a caller
    /// that must read the time first asks this before it does: a clock that
    /// can't be read then fails no closed page.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open { .. })
    }

    /// Tries the link again now. One that has nothing to retry stays as it
    /// is. `None` while closed.
    pub fn retry(
        &mut self,
        modules: LinkModules<'_>,
        now: i64,
    ) -> Result<Option<LinkScreen>, LinkPageError> {
        if !self.is_open() {
            return Ok(None);
        }
        modules.core.dispatch(Action::RetryNow).map_err(|error| {
            tracing::warn!(%error, "cannot retry the link");
            LinkPageError::NotRetried
        })?;
        Ok(self.answer(modules.core, now))
    }

    /// Replaces this device's copy of the log, and what is queued, with the
    /// server's. Changes nothing unless the server lost history. `None` while
    /// closed.
    pub fn reset_replica(
        &mut self,
        modules: LinkModules<'_>,
        now: i64,
    ) -> Result<Option<LinkScreen>, LinkPageError> {
        if !self.is_open() {
            return Ok(None);
        }
        modules
            .core
            .dispatch(Action::ResetReplica)
            .map_err(|error| {
                tracing::warn!(%error, "cannot reset the replica");
                LinkPageError::NotReset
            })?;
        Ok(self.answer(modules.core, now))
    }

    /// Hides the login warning worded `warning` until its words change. One
    /// the screen no longer shows changes nothing. `None` while closed.
    pub fn dismiss_login(&mut self, warning: String, core: &Core, now: i64) -> Option<LinkScreen> {
        let State::Open { shown, .. } = &self.state else {
            return None;
        };
        let on_screen = shown.banner.as_ref().and_then(|b| b.login.as_ref());
        if on_screen == Some(&warning) {
            self.dismissed = Some(warning);
        }
        self.answer(core, now)
    }

    /// Hides the re-pair notice titled `title` until the link stops anew. One
    /// the screen no longer shows changes nothing. `None` while closed.
    pub fn dismiss_repair(&mut self, title: &str, core: &Core, now: i64) -> Option<LinkScreen> {
        let State::Open { shown, .. } = &self.state else {
            return None;
        };
        if shown.repair.is_some_and(|notice| notice.title == title) {
            self.repair_dismissed = true;
        }
        self.answer(core, now)
    }

    /// The screen after the replica changed or time passed; `None` while
    /// closed, and when it is the one already shown: most changes to the
    /// replica are not the link's.
    pub fn synced(&mut self, core: &Core, now: i64) -> Option<LinkScreen> {
        self.follow(core);
        let next = self.look(core, now);
        match &mut self.state {
            State::Open { shown, .. } if **shown != next => {
                **shown = next.clone();
                Some(next)
            }
            State::Open { .. } | State::Closed => None,
        }
    }

    /// The screen as it stands, taken as shown; `None` while closed.
    fn answer(&mut self, core: &Core, now: i64) -> Option<LinkScreen> {
        self.follow(core);
        let next = self.look(core, now);
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        **shown = next.clone();
        Some(next)
    }

    /// Follows the link: a dismissed re-pair notice is forgotten once the
    /// link has none, so the next stop shows its own.
    fn follow(&mut self, core: &Core) {
        self.repair_dismissed &= repair(&core.link_facts().link).is_some();
    }

    /// The screen for the link as it is now. Changes nothing.
    fn look(&self, core: &Core, now: i64) -> LinkScreen {
        let mut next = screen(
            &core.link_facts(),
            self.dismissed.as_deref(),
            DateTime::from_timestamp(now, 0),
        );
        if self.repair_dismissed {
            next.repair = None;
        }
        next
    }
}

/// The screen for `facts` at `now`, with the login warning worded `dismissed`
/// left out. A `now` no date can say has no login warning.
fn screen(facts: &LinkFacts, dismissed: Option<&str>, now: Option<DateTime<Utc>>) -> LinkScreen {
    let link = &facts.link;
    LinkScreen {
        state: state(link),
        status: wording::status(link, facts.queued),
        connection: wording::connection(link),
        can_retry: link.can_retry(),
        banner: banner(facts, dismissed, now),
        elsewhere: facts.elsewhere.map(|elsewhere| ApprovalsBell {
            count: elsewhere.count,
            label: wording::elsewhere(elsewhere.count),
            next: elsewhere.next,
        }),
        repair: repair(link),
    }
}

fn repair(link: &Link) -> Option<RepairNotice> {
    let Link::Rejected(rejection) = link else {
        return None;
    };
    let notice = repair_notice(*rejection)?;
    Some(RepairNotice {
        title: notice.title,
        body: notice.body,
        can_retry: rejection.can_retry(),
    })
}

fn banner(
    facts: &LinkFacts,
    dismissed: Option<&str>,
    now: Option<DateTime<Utc>>,
) -> Option<LinkBanner> {
    let stopped = wording::stopped(&facts.link, facts.queued);
    let logged_out = facts
        .logged_out
        .then(|| login::logged_out_warning(facts.login_offered));
    // A logged-out agent's expiry is moot: the logged-out warning says all
    // there is to do.
    let login = now
        .filter(|_| !facts.logged_out)
        .and_then(|now| login::expiry_warning_for(facts.login_expires, now, facts.login_offered))
        .filter(|warning| Some(warning.as_str()) != dismissed);
    if stopped.is_none() && logged_out.is_none() && login.is_none() {
        return None;
    }
    Some(LinkBanner {
        can_retry: stopped.is_some() && facts.link.can_retry(),
        can_reset: matches!(
            facts.link,
            Link::Rejected(LinkRejection::HistoryLost { .. })
        ),
        stopped,
        logged_out,
        login,
    })
}

fn state(link: &Link) -> LinkState {
    match link {
        Link::Unpaired => LinkState::Unpaired,
        Link::Connecting => LinkState::Connecting,
        Link::Online { .. } => LinkState::Online,
        Link::CatchingUp { .. } => LinkState::CatchingUp,
        Link::Reconnecting { .. } => LinkState::Reconnecting,
        Link::Rejected(
            LinkRejection::Revoked
            | LinkRejection::ServerChanged
            | LinkRejection::NameMismatch
            | LinkRejection::BadIdentity,
        ) => LinkState::RepairNeeded,
        Link::Rejected(LinkRejection::ProtocolMismatch { .. }) => LinkState::ProtocolMismatch,
        Link::Rejected(LinkRejection::HistoryLost { .. }) => LinkState::HistoryLost,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::TimeDelta;
    use skywave_proto::{ApprovalId, ContextId, Event, EventBatch, EventKind};
    use skywave_replica::{
        DeviceId, LinkFailure, PairedCredentials, PairedLink, Request, Seam, Seq,
    };

    use super::*;

    const NOW: i64 = 1_700_000_000;
    const ONLINE: PairedLink = PairedLink::Online { latency_ms: 5 };
    const LOST: PairedLink = PairedLink::Rejected(LinkRejection::HistoryLost {
        have: Seq(9),
        server: Seq(4),
    });

    fn at(now: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(now, 0).unwrap()
    }

    /// A paired, online core with no engine, and the page over it.
    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        page: LinkPage,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            let seam = core.seam();
            let credentials = PairedCredentials {
                device_id: DeviceId::new(),
                device_key_pem: "KEY".into(),
                device_cert_pem: "CERT".into(),
                ca_cert_pem: "CA".into(),
            };
            seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
                .unwrap();
            seam.set_link(ONLINE);
            while seam.next_request().is_some() {}
            Fixture {
                _dir: dir,
                core,
                seam,
                page: LinkPage::default(),
            }
        }

        fn open(&mut self) -> LinkScreen {
            self.page.open(1, &self.core, NOW)
        }

        fn synced(&mut self) -> Option<LinkScreen> {
            self.page.synced(&self.core, NOW)
        }

        fn retry(&mut self) -> Result<Option<LinkScreen>, LinkPageError> {
            self.page.retry(
                LinkModules {
                    core: &mut self.core,
                },
                NOW,
            )
        }

        fn reset(&mut self) -> Result<Option<LinkScreen>, LinkPageError> {
            self.page.reset_replica(
                LinkModules {
                    core: &mut self.core,
                },
                NOW,
            )
        }

        fn dismiss_repair(&mut self, title: &str) -> Option<LinkScreen> {
            self.page.dismiss_repair(title, &self.core, NOW)
        }

        fn reject(&self, rejection: LinkRejection) {
            self.seam.set_link(PairedLink::Rejected(rejection));
        }

        fn go_offline(&self) {
            self.seam.set_link(PairedLink::Reconnecting {
                attempt: 1,
                retry_at: at(NOW + 1),
                offline_since: at(NOW),
                reason: LinkFailure::Unreachable,
            });
        }

        /// A new session with `approval` waiting.
        fn session_waiting(&self, approval: ApprovalId) -> SessionId {
            let id = SessionId::new();
            let kinds = [
                EventKind::SessionCreated {
                    workdir: "/srv/app".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
                EventKind::ApprovalRequested {
                    id: approval,
                    call: None,
                    tool: "Bash".into(),
                    summary: "ls".into(),
                    input: None,
                    suggestions: Vec::new(),
                    shell: None,
                },
            ];
            let events = kinds
                .into_iter()
                .map(|kind| Event {
                    session_id: id,
                    at: Utc::now(),
                    command_id: None,
                    context: ContextId::first_of(id),
                    kind,
                })
                .collect();
            let from = Seq(self.seam.cursor().unwrap().0 + 1);
            self.seam
                .apply_events(&EventBatch { from, events })
                .unwrap();
            id
        }
    }

    /// Facts of an online link with nothing else to say.
    fn quiet() -> LinkFacts {
        LinkFacts {
            link: Link::Online { latency_ms: 12 },
            queued: 0,
            elsewhere: None,
            login_expires: None,
            login_offered: false,
            logged_out: false,
        }
    }

    /// Facts of an agent whose login expires in `days` from [`NOW`].
    fn expiring(days: i64) -> LinkFacts {
        LinkFacts {
            login_expires: Some(at(NOW) + TimeDelta::days(days)),
            ..quiet()
        }
    }

    fn banner_at_now(facts: &LinkFacts, dismissed: Option<&str>) -> Option<LinkBanner> {
        screen(facts, dismissed, Some(at(NOW))).banner
    }

    #[test]
    fn every_state_offers_what_it_can() {
        let rejected = |rejection| LinkFacts {
            link: Link::Rejected(rejection),
            ..quiet()
        };
        let lost = LinkRejection::HistoryLost {
            have: Seq(9),
            server: Seq(4),
        };
        let mismatch = LinkRejection::ProtocolMismatch {
            client: 3,
            server: 4,
        };
        // (rejection, state, retry, reset): a fix on the server may clear a
        // mismatch or a changed certificate, not a revoke or a damaged file.
        for (rejection, state, retry, reset) in [
            (
                LinkRejection::Revoked,
                LinkState::RepairNeeded,
                false,
                false,
            ),
            (
                LinkRejection::ServerChanged,
                LinkState::RepairNeeded,
                true,
                false,
            ),
            (
                LinkRejection::BadIdentity,
                LinkState::RepairNeeded,
                false,
                false,
            ),
            (mismatch, LinkState::ProtocolMismatch, true, false),
            (lost, LinkState::HistoryLost, false, true),
        ] {
            let screen = screen(&rejected(rejection), None, None);
            assert_eq!(screen.state, state, "{rejection:?}");
            assert_eq!(screen.can_retry, retry, "{rejection:?}");
            let banner = screen.banner.unwrap();
            assert!(banner.stopped.is_some(), "{rejection:?}");
            assert_eq!(banner.can_retry, retry, "{rejection:?}");
            assert_eq!(banner.can_reset, reset, "{rejection:?}");
            let offered = screen.repair.map(|notice| notice.can_retry);
            let expected = (state == LinkState::RepairNeeded).then_some(retry);
            assert_eq!(offered, expected, "{rejection:?}");
        }
    }

    #[test]
    fn the_login_warning_shows_near_its_expiry_even_online() {
        let banner = banner_at_now(&expiring(2), None).unwrap();
        assert_eq!(banner.stopped, None, "the link has nothing to say");
        assert_eq!(
            banner.login.as_deref(),
            Some("agent login expires in 2 days · log in again on the server")
        );
        let offered = LinkFacts {
            login_offered: true,
            ..expiring(2)
        };
        assert_eq!(
            banner_at_now(&offered, None).unwrap().login.as_deref(),
            Some("agent login expires in 2 days · log in again from settings")
        );
        assert_eq!(banner_at_now(&expiring(4), None), None);
        assert_eq!(banner_at_now(&quiet(), None), None);
    }

    #[test]
    fn a_logged_out_agent_is_warned_of_without_its_expiry() {
        let facts = LinkFacts {
            login_offered: true,
            logged_out: true,
            ..expiring(2)
        };
        let banner = banner_at_now(&facts, None).unwrap();
        assert_eq!(banner.login, None);
        assert_eq!(
            banner.logged_out.as_deref(),
            Some("agent not logged in · log in from settings")
        );
    }

    #[test]
    fn a_dismissed_warning_stays_away_until_its_words_change() {
        let shown = banner_at_now(&expiring(2), None).unwrap().login.unwrap();
        assert_eq!(banner_at_now(&expiring(2), Some(&shown)), None);
        let next_day = banner_at_now(&expiring(1), Some(&shown)).unwrap();
        assert_eq!(
            next_day.login.as_deref(),
            Some("agent login expires in 1 day · log in again on the server")
        );
    }

    #[test]
    fn only_a_change_of_its_own_is_shown_again() {
        let mut f = Fixture::new();
        assert_eq!(f.open().state, LinkState::Online);
        assert_eq!(f.synced(), None, "nothing changed");

        f.go_offline();
        let offline = f.synced().unwrap();
        assert_eq!(
            offline.status.as_deref(),
            Some("Offline · server unreachable")
        );
        assert_eq!(offline.banner, None);
        assert_eq!(f.synced(), None);
        // Offline for hours: the retry coming due changes no word.
        let later = f.page.synced(&f.core, NOW + 3 * 3_600);
        assert_eq!(later, None);
    }

    #[test]
    fn a_retry_reaches_the_engine_only_when_there_is_one() {
        let mut f = Fixture::new();
        f.open();
        assert_eq!(f.retry().unwrap().unwrap().state, LinkState::Online);
        assert!(f.seam.next_request().is_none());

        f.go_offline();
        assert!(f.retry().unwrap().unwrap().can_retry);
        assert!(matches!(f.seam.next_request(), Some(Request::RetryNow)));
    }

    #[test]
    fn a_reset_applies_only_to_lost_history() {
        let mut f = Fixture::new();
        f.session_waiting(ApprovalId::new());
        let before = f.open();
        assert_eq!(f.reset(), Ok(Some(before)), "the server lost nothing");

        f.seam.set_link(LOST);
        f.core.db().refuse_writes().unwrap();
        assert_eq!(f.reset(), Err(LinkPageError::NotReset));
        assert_eq!(f.synced().unwrap().state, LinkState::HistoryLost);
        f.core
            .db()
            .lock()
            .pragma_update(None, "query_only", false)
            .unwrap();

        let screen = f.reset().unwrap().unwrap();
        assert_eq!(screen.state, LinkState::Connecting);
        assert_eq!(screen.elsewhere, None, "the sessions went");
    }

    #[test]
    fn the_bell_names_the_next_session_outside_the_open_one() {
        let mut f = Fixture::new();
        assert_eq!(f.open().elsewhere, None);
        let mut approvals = [ApprovalId::new(), ApprovalId::new()];
        approvals.sort();
        let [first, second] = approvals.map(|approval| f.session_waiting(approval));
        let bell = f.synced().unwrap().elsewhere.unwrap();
        assert_eq!((bell.count, bell.next), (2, first));

        f.core.dispatch(Action::OpenSession(first)).unwrap();
        let bell = f.synced().unwrap().elsewhere.unwrap();
        assert_eq!((bell.count, bell.next), (1, second));
        assert_eq!(bell.label, "1 approval elsewhere");
    }

    #[test]
    fn a_dismissal_of_a_warning_not_on_screen_changes_nothing() {
        let mut f = Fixture::new();
        let before = f.open();
        let screen = f.page.dismiss_login("yesterday's".into(), &f.core, NOW);
        assert_eq!(screen, Some(before));
        assert_eq!(f.page.dismissed, None);
    }

    #[test]
    fn a_dismissed_re_pair_notice_stays_away_until_the_link_stops_anew() {
        let mut f = Fixture::new();
        assert_eq!(f.open().repair, None);
        f.reject(LinkRejection::ServerChanged);
        let notice = f.synced().unwrap().repair.unwrap();
        assert_eq!(notice.title, "The server's identity changed.");
        assert!(notice.can_retry);

        let kept = f.dismiss_repair("This device was revoked.").unwrap();
        assert_eq!(kept.repair, Some(notice), "not the one on screen");
        let dismissed = f.dismiss_repair(notice.title).unwrap();
        assert_eq!(dismissed.repair, None);
        assert_eq!(dismissed.state, LinkState::RepairNeeded);

        f.reject(LinkRejection::BadIdentity);
        assert_eq!(f.synced().unwrap().repair, None, "the link never came back");
        f.seam.set_link(PairedLink::Connecting);
        f.synced().unwrap();
        f.reject(LinkRejection::BadIdentity);
        let notice = f.synced().unwrap().repair.unwrap();
        assert_eq!(notice.title, "This device's identity is damaged.");
        assert!(!notice.can_retry);
    }

    #[test]
    fn closed_it_answers_nothing_and_an_old_close_leaves_it_open() {
        let mut f = Fixture::new();
        f.open();
        f.page.open(2, &f.core, NOW);
        f.page.close(1);
        assert!(f.page.is_open());
        f.page.close(2);

        f.go_offline();
        assert_eq!(f.synced(), None);
        assert_eq!(f.retry(), Ok(None));
        assert_eq!(f.reset(), Ok(None));
        assert_eq!(f.page.dismiss_login("x".into(), &f.core, NOW), None);
        assert_eq!(f.dismiss_repair("x"), None);
        assert!(f.seam.next_request().is_none());
    }
}

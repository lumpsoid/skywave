//! The link for every screen: core's [`Link`] with the queue and the
//! approvals elsewhere, as [`LinkUpdate`]. Nothing in it counts down: the
//! link can stay down for hours, so it says only what is static.

use chrono::{DateTime, Utc};
use skywave_present::{link, login};
use skywave_replica::{Link, LinkFailure, LinkRejection};

use crate::signals::{LinkState, LinkUpdate};

/// The agent's login as the server's last `hello` said it, for the
/// banner's login warnings ([`skywave_replica::ViewState`]'s fields).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgentLogin {
    /// As `ViewState::login_expires`.
    pub expires: Option<DateTime<Utc>>,
    /// As `ViewState::agent_login_offered`: the warnings say to log in
    /// from settings rather than on the server.
    pub offered: bool,
    /// As `ViewState::agent_logged_out`.
    pub logged_out: bool,
}

/// The banner for `link` at `wall_ms` (ms since the Unix epoch): the
/// login warning runs from it to `login.expires`.
pub fn update(
    link: &Link,
    queued: usize,
    elsewhere: usize,
    login: AgentLogin,
    wall_ms: i64,
) -> LinkUpdate {
    let queued_part = match queued {
        0 => String::new(),
        n => format!(" · {n} queued"),
    };
    let (state, label, status_label) = match link {
        Link::Unpaired => (LinkState::Unpaired, String::new(), None),
        Link::Connecting => (
            LinkState::Connecting,
            String::new(),
            Some(format!("Connecting…{queued_part}")),
        ),
        // Nothing to say while online. No latency: it changes on every
        // ping and buys no action; Settings shows it. No queue either: a
        // send queues for a moment on every message, and its row says so.
        Link::Online { .. } => (LinkState::Online, String::new(), None),
        Link::CatchingUp { have, server } => (
            LinkState::CatchingUp,
            String::new(),
            Some(format!("Syncing · {}/{}{queued_part}", have.0, server.0)),
        ),
        // No retry countdown: it would tick for as long as the link is
        // down. No queue either: the session page's Now strip counts the
        // session's own, and a global count beside it would disagree.
        Link::Reconnecting { reason, .. } => (
            LinkState::Reconnecting,
            String::new(),
            Some(offline_label(*reason)),
        ),
        Link::Rejected(
            rejection @ (LinkRejection::Revoked
            | LinkRejection::ServerChanged
            | LinkRejection::NameMismatch
            | LinkRejection::BadIdentity),
        ) => (
            LinkState::RepairNeeded,
            format!(
                "{} · re-pair to reconnect{queued_part}",
                repair_short(*rejection)
            ),
            None,
        ),
        Link::Rejected(LinkRejection::ProtocolMismatch { client, server }) => (
            LinkState::ProtocolMismatch,
            format!(
                "protocol mismatch · client v{client}, server v{server} · update, then retry{queued_part}"
            ),
            None,
        ),
        Link::Rejected(LinkRejection::HistoryLost { have, server }) => (
            LinkState::HistoryLost,
            format!(
                "server lost history (had {}, server at {}) · sync stopped{queued_part}",
                have.0, server.0
            ),
            None,
        ),
    };
    LinkUpdate {
        state,
        label,
        status_label,
        connection_label: connection_label(link),
        can_retry_now: can_retry_now(link),
        rejected: matches!(link, Link::Rejected(_)),
        can_reset_replica: matches!(link, Link::Rejected(LinkRejection::HistoryLost { .. })),
        queued: count(queued),
        approvals_elsewhere: count(elsewhere),
        elsewhere_label: match elsewhere {
            0 => None,
            1 => Some("1 approval elsewhere".to_owned()),
            n => Some(format!("{n} approvals elsewhere")),
        },
        logged_out_label: login
            .logged_out
            .then(|| login::logged_out_warning(login.offered)),
        // A logged-out agent's expiry is moot: the logged-out warning says
        // all there is to do.
        login_label: DateTime::from_timestamp_millis(wall_ms)
            .filter(|_| !login.logged_out)
            .and_then(|now| login::expiry_warning_for(login.expires, now, login.offered)),
    }
}

/// `RetryNow` would do something for `link`: skip the wait while
/// reconnecting, or ask the server again after a rejection a server-side
/// fix may clear.
pub fn can_retry_now(link: &Link) -> bool {
    match link {
        Link::Reconnecting { .. } => true,
        Link::Rejected(rejection) => rejection.can_retry(),
        _ => false,
    }
}

/// The link while down, for the app bar and Settings alike:
/// `Offline · server unreachable`.
pub fn offline_label(reason: LinkFailure) -> String {
    format!("Offline · {}", link::failure(reason))
}

/// The link as Settings says it, with the round trip while online.
fn connection_label(link: &Link) -> String {
    match link {
        Link::Unpaired => "Not paired".to_owned(),
        Link::Connecting => "Connecting…".to_owned(),
        Link::Online { latency_ms } => format!("Connected · {latency_ms} ms"),
        Link::CatchingUp { have, server } => format!("Syncing · {}/{}", have.0, server.0),
        Link::Reconnecting { reason, .. } => offline_label(*reason),
        Link::Rejected(
            rejection @ (LinkRejection::Revoked
            | LinkRejection::ServerChanged
            | LinkRejection::NameMismatch
            | LinkRejection::BadIdentity),
        ) => sentence_case(repair_short(*rejection)),
        Link::Rejected(LinkRejection::ProtocolMismatch { client, server }) => {
            format!("Protocol mismatch · client v{client}, server v{server}")
        }
        Link::Rejected(LinkRejection::HistoryLost { .. }) => "Server lost history".to_owned(),
    }
}

/// The re-pair reason as the banner says it: `server identity changed`.
fn repair_short(rejection: LinkRejection) -> &'static str {
    link::repair_notice(rejection).map_or("", |notice| notice.short)
}

/// `text` with its first letter upper case, for Settings.
fn sentence_case(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A count as the contract carries it.
pub fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::{TimeZone, Utc};
    use skywave_replica::Seq;

    use super::*;

    #[test]
    fn every_link_state_reads() {
        let at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let now = at.timestamp_millis() - 6_500;
        let reconnecting = Link::Reconnecting {
            attempt: 3,
            retry_at: at,
            offline_since: at,
            reason: skywave_replica::LinkFailure::Unreachable,
        };
        let repair = |what: &str| (format!("{what} · re-pair to reconnect · 2 queued"), None);
        let cases = [
            (Link::Unpaired, (String::new(), None)),
            (
                Link::Connecting,
                (String::new(), Some("Connecting… · 2 queued")),
            ),
            (Link::Online { latency_ms: 12 }, (String::new(), None)),
            (
                Link::CatchingUp {
                    have: Seq(4),
                    server: Seq(9),
                },
                (String::new(), Some("Syncing · 4/9 · 2 queued")),
            ),
            (
                reconnecting.clone(),
                (String::new(), Some("Offline · server unreachable")),
            ),
            (
                Link::Rejected(LinkRejection::Revoked),
                repair("device revoked"),
            ),
            (
                Link::Rejected(LinkRejection::ServerChanged),
                repair("server identity changed"),
            ),
            (
                Link::Rejected(LinkRejection::NameMismatch),
                repair("server name mismatch"),
            ),
            (
                Link::Rejected(LinkRejection::BadIdentity),
                repair("device identity unusable"),
            ),
            (
                Link::Rejected(LinkRejection::HistoryLost {
                    have: Seq(9),
                    server: Seq(4),
                }),
                (
                    "server lost history (had 9, server at 4) · sync stopped · 2 queued".to_owned(),
                    None,
                ),
            ),
        ];
        for (link, (label, status)) in cases {
            let banner = update(&link, 2, 0, AgentLogin::default(), now);
            assert_eq!(banner.label, label, "{link:?}");
            assert_eq!(banner.status_label.as_deref(), status, "{link:?}");
            let lost = matches!(link, Link::Rejected(LinkRejection::HistoryLost { .. }));
            assert_eq!(banner.can_reset_replica, lost, "{link:?}");
            let repair = matches!(link, Link::Rejected(r) if r.needs_repair());
            assert_eq!(banner.state == LinkState::RepairNeeded, repair, "{link:?}");
        }
        let online = update(
            &Link::Online { latency_ms: 12 },
            0,
            1,
            AgentLogin::default(),
            now,
        );
        assert_eq!(
            (online.label.as_str(), online.status_label),
            ("", None),
            "approvals elsewhere are not the link's to say"
        );
        let banner = update(&reconnecting, 0, 1, AgentLogin::default(), now);
        assert_eq!(banner.connection_label, "Offline · server unreachable");
        assert!(banner.can_retry_now);
        assert_eq!(
            banner.elsewhere_label.as_deref(),
            Some("1 approval elsewhere")
        );
    }

    /// Offline for hours, nothing on the banner ticks: the retry coming
    /// due, or long past, changes no word.
    #[test]
    fn offline_says_nothing_that_counts_down() {
        let at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let reconnecting = Link::Reconnecting {
            attempt: 3,
            retry_at: at,
            offline_since: at,
            reason: skywave_replica::LinkFailure::Unreachable,
        };
        let at_ms = at.timestamp_millis();
        let banners: Vec<LinkUpdate> = [at_ms - 29_500, at_ms - 6_500, at_ms, at_ms + 3_600_000]
            .into_iter()
            .map(|wall_ms| update(&reconnecting, 2, 0, AgentLogin::default(), wall_ms))
            .collect();
        for banner in &banners {
            assert_eq!(banner, &banners[0]);
        }
        assert_eq!(
            banners[0].status_label.as_deref(),
            Some("Offline · server unreachable")
        );
    }

    #[test]
    fn settings_says_the_link_with_its_latency_while_online() {
        let cases = [
            (Link::Unpaired, "Not paired"),
            (Link::Connecting, "Connecting…"),
            (Link::Online { latency_ms: 12 }, "Connected · 12 ms"),
            (
                Link::CatchingUp {
                    have: Seq(4),
                    server: Seq(9),
                },
                "Syncing · 4/9",
            ),
            (Link::Rejected(LinkRejection::Revoked), "Device revoked"),
            (
                Link::Rejected(LinkRejection::ServerChanged),
                "Server identity changed",
            ),
            (
                Link::Rejected(LinkRejection::BadIdentity),
                "Device identity unusable",
            ),
            (
                Link::Rejected(LinkRejection::ProtocolMismatch {
                    client: 3,
                    server: 4,
                }),
                "Protocol mismatch · client v3, server v4",
            ),
        ];
        for (link, label) in cases {
            // A server-side fix may clear a mismatch or a changed
            // certificate; nothing on the server mends a revoke or a
            // damaged identity file.
            let retry = matches!(
                link,
                Link::Rejected(
                    LinkRejection::ProtocolMismatch { .. } | LinkRejection::ServerChanged
                )
            );
            assert_eq!(
                update(&link, 0, 0, AgentLogin::default(), 0).can_retry_now,
                retry,
                "{link:?}"
            );
            // Said whatever is queued, and even while the banner hides.
            assert_eq!(
                update(&link, 0, 0, AgentLogin::default(), 0).connection_label,
                label,
                "{link:?}"
            );
            assert_eq!(
                update(&link, 2, 1, AgentLogin::default(), 0).connection_label,
                label,
                "{link:?}"
            );
        }
    }

    #[test]
    fn the_login_warning_shows_within_three_days_of_its_expiry_whatever_the_link() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let online = Link::Online { latency_ms: 12 };
        let in_days = |days| AgentLogin {
            expires: Some(now + chrono::TimeDelta::days(days)),
            ..AgentLogin::default()
        };
        let banner = update(&online, 0, 0, in_days(2), now.timestamp_millis());
        assert_eq!(banner.label, "", "the link has nothing to say");
        assert_eq!(
            banner.login_label.as_deref(),
            Some("agent login expires in 2 days · log in again on the server")
        );
        let offered = AgentLogin {
            offered: true,
            ..in_days(2)
        };
        assert_eq!(
            update(&online, 0, 0, offered, now.timestamp_millis())
                .login_label
                .as_deref(),
            Some("agent login expires in 2 days · log in again from settings")
        );
        let later = update(&online, 0, 0, in_days(4), now.timestamp_millis());
        assert_eq!(later.login_label, None);
        assert_eq!(
            update(&online, 0, 0, AgentLogin::default(), 0).login_label,
            None
        );
    }

    #[test]
    fn the_logged_out_warning_shows_whatever_the_link_even_online() {
        let online = Link::Online { latency_ms: 12 };
        let login = |offered, logged_out| AgentLogin {
            expires: None,
            offered,
            logged_out,
        };
        let banner = update(&online, 0, 0, login(true, true), 0);
        assert_eq!(banner.label, "", "the link has nothing to say");
        assert_eq!(
            banner.logged_out_label.as_deref(),
            Some("agent not logged in · log in from settings")
        );
        assert_eq!(
            update(&Link::Connecting, 0, 0, login(false, true), 0)
                .logged_out_label
                .as_deref(),
            Some("agent not logged in · log in on the server")
        );
        assert_eq!(
            update(&online, 0, 0, login(true, false), 0).logged_out_label,
            None
        );
    }

    #[test]
    fn no_expiry_warning_while_logged_out() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let online = Link::Online { latency_ms: 12 };
        let expiring = |logged_out| AgentLogin {
            expires: Some(now + chrono::TimeDelta::days(2)),
            offered: true,
            logged_out,
        };
        let banner = update(&online, 0, 0, expiring(true), now.timestamp_millis());
        assert_eq!(banner.login_label, None);
        assert_eq!(
            banner.logged_out_label.as_deref(),
            Some("agent not logged in · log in from settings")
        );
        assert_eq!(
            update(&online, 0, 0, expiring(false), now.timestamp_millis())
                .login_label
                .as_deref(),
            Some("agent login expires in 2 days · log in again from settings"),
            "the same expiry warns while logged in"
        );
    }
}

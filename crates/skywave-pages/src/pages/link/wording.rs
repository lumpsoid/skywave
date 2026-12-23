//! What the link page says, in words.

use skywave_present::link::repair_notice;
use skywave_replica::{Link, LinkRejection};

use crate::link::offline_label;

/// The app bar's status line while the link is on its way: `Connecting…`,
/// `Syncing · 4/9 · 2 queued`, `Offline · server unreachable`. `None` while
/// there is nothing to say (online, unpaired) or the banner says it.
///
/// Online it says no latency, which changes on every ping and buys no action,
/// and no queue: a send queues for a moment on every message, and its row says
/// so. Offline it says no queue either: the session page counts the session's
/// own, and a global count beside it would disagree.
pub(super) fn status(link: &Link, queued: usize) -> Option<String> {
    match link {
        Link::Unpaired | Link::Online { .. } | Link::Rejected(_) => None,
        Link::Connecting => Some(format!("Connecting…{}", queued_part(queued))),
        Link::CatchingUp { have, server } => Some(format!(
            "Syncing · {}/{}{}",
            have.0,
            server.0,
            queued_part(queued)
        )),
        Link::Reconnecting { reason, .. } => Some(offline_label(*reason)),
    }
}

/// The banner's line for a link that stopped until the user acts; `None` for
/// any other.
pub(super) fn stopped(link: &Link, queued: usize) -> Option<String> {
    let Link::Rejected(rejection) = link else {
        return None;
    };
    let why = match *rejection {
        LinkRejection::Revoked
        | LinkRejection::ServerChanged
        | LinkRejection::NameMismatch
        | LinkRejection::BadIdentity => {
            format!("{} · re-pair to reconnect", repair_short(*rejection))
        }
        LinkRejection::ProtocolMismatch { client, server } => {
            format!("protocol mismatch · client v{client}, server v{server} · update, then retry")
        }
        LinkRejection::HistoryLost { have, server } => format!(
            "server lost history (had {}, server at {}) · sync stopped",
            have.0, server.0
        ),
    };
    Some(why + &queued_part(queued))
}

/// The link as Settings says it, always, with the round trip while online.
pub(super) fn connection(link: &Link) -> String {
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

/// `1 approval elsewhere`, `3 approvals elsewhere`.
pub(super) fn elsewhere(count: usize) -> String {
    match count {
        1 => "1 approval elsewhere".to_owned(),
        n => format!("{n} approvals elsewhere"),
    }
}

fn queued_part(queued: usize) -> String {
    match queued {
        0 => String::new(),
        n => format!(" · {n} queued"),
    }
}

/// The re-pair reason: `server identity changed`.
fn repair_short(rejection: LinkRejection) -> &'static str {
    repair_notice(rejection).map_or("", |notice| notice.short)
}

/// `text` with its first letter upper case.
fn sentence_case(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::{TimeZone, Utc};
    use skywave_replica::{LinkFailure, Seq};

    use super::*;

    fn reconnecting() -> Link {
        let at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        Link::Reconnecting {
            attempt: 3,
            retry_at: at,
            offline_since: at,
            reason: LinkFailure::Unreachable,
        }
    }

    const CATCHING_UP: Link = Link::CatchingUp {
        have: Seq(4),
        server: Seq(9),
    };

    const LOST: Link = Link::Rejected(LinkRejection::HistoryLost {
        have: Seq(9),
        server: Seq(4),
    });

    const MISMATCH: Link = Link::Rejected(LinkRejection::ProtocolMismatch {
        client: 3,
        server: 4,
    });

    #[test]
    fn a_link_on_its_way_has_a_status_line_and_one_that_stopped_a_banner() {
        let cases = [
            (Link::Unpaired, None, None),
            (Link::Connecting, Some("Connecting… · 2 queued"), None),
            (Link::Online { latency_ms: 12 }, None, None),
            (CATCHING_UP, Some("Syncing · 4/9 · 2 queued"), None),
            (reconnecting(), Some("Offline · server unreachable"), None),
            (
                Link::Rejected(LinkRejection::Revoked),
                None,
                Some("device revoked · re-pair to reconnect · 2 queued"),
            ),
            (
                Link::Rejected(LinkRejection::ServerChanged),
                None,
                Some("server identity changed · re-pair to reconnect · 2 queued"),
            ),
            (
                Link::Rejected(LinkRejection::NameMismatch),
                None,
                Some("server name mismatch · re-pair to reconnect · 2 queued"),
            ),
            (
                Link::Rejected(LinkRejection::BadIdentity),
                None,
                Some("device identity unusable · re-pair to reconnect · 2 queued"),
            ),
            (
                MISMATCH,
                None,
                Some("protocol mismatch · client v3, server v4 · update, then retry · 2 queued"),
            ),
            (
                LOST,
                None,
                Some("server lost history (had 9, server at 4) · sync stopped · 2 queued"),
            ),
        ];
        for (link, line, banner) in cases {
            assert_eq!(status(&link, 2).as_deref(), line, "{link:?}");
            assert_eq!(stopped(&link, 2).as_deref(), banner, "{link:?}");
        }
        assert_eq!(status(&Link::Connecting, 0).as_deref(), Some("Connecting…"));
    }

    #[test]
    fn settings_says_the_link_with_its_latency_while_online() {
        let cases = [
            (Link::Unpaired, "Not paired"),
            (Link::Connecting, "Connecting…"),
            (Link::Online { latency_ms: 12 }, "Connected · 12 ms"),
            (CATCHING_UP, "Syncing · 4/9"),
            (reconnecting(), "Offline · server unreachable"),
            (Link::Rejected(LinkRejection::Revoked), "Device revoked"),
            (
                Link::Rejected(LinkRejection::ServerChanged),
                "Server identity changed",
            ),
            (
                Link::Rejected(LinkRejection::BadIdentity),
                "Device identity unusable",
            ),
            (MISMATCH, "Protocol mismatch · client v3, server v4"),
            (LOST, "Server lost history"),
        ];
        for (link, label) in cases {
            assert_eq!(connection(&link), label, "{link:?}");
        }
    }

    #[test]
    fn approvals_elsewhere_are_counted() {
        assert_eq!(elsewhere(1), "1 approval elsewhere");
        assert_eq!(elsewhere(3), "3 approvals elsewhere");
    }
}

//! The one list of cross-page links (`ARCH-CORE-HEAD.md` C8): when a request
//! on one page changes what another shows, it is here and nowhere else.

use skywave_replica::SyncReport;

use crate::signals::WorktreesIntent;

#[cfg(test)]
use super::probe::{self, ProbeIntent};
use super::{Clock, Out, Pages, Request, Shared, link, pairing, worktrees};

/// The pages a request changes besides its own, one field each.
#[derive(Debug, Default)]
pub(crate) struct Followers {
    link: bool,
    pairing: bool,
    worktrees: bool,
    #[cfg(test)]
    echo: bool,
}

/// The pages `request` changes besides its own. No `_` arm: a new request
/// says here what it moves.
///
/// - The app coming back on screen may be days later: the link page's login
///   warning counts them.
/// - What the head dispatches changes the link page: a queued command, the
///   open session, whose approvals are not elsewhere. The worktrees page shows
///   nothing the head changes while it is open.
/// - The link page's reset empties the replica, and its retry can move the
///   link; the worktrees page is told by the reports that follow.
/// - An attempt to pair shows on the pairing page alone. What it comes to is
///   sync's to bring.
/// - The worktrees page's removal is queued, which the link page counts. The
///   session list shows it too, but is still in the head and gets it with the
///   next snapshot.
pub(crate) fn followers(request: &Request) -> Followers {
    match request {
        Request::Sync(report) => synced(report),
        Request::OnScreen(_)
        | Request::ReplicaChanged
        | Request::Worktrees(WorktreesIntent::RemoveWorktree { .. }) => Followers {
            link: true,
            ..Followers::default()
        },
        Request::Worktrees(
            WorktreesIntent::Open { .. } | WorktreesIntent::Close { .. } | WorktreesIntent::Refresh,
        )
        | Request::Link(_)
        | Request::Pairing(_)
        | Request::Stop => Followers::default(),
        // The echo page shows the tally an add raises.
        #[cfg(test)]
        Request::Probe(ProbeIntent::Add) => Followers {
            echo: true,
            ..Followers::default()
        },
        #[cfg(test)]
        Request::Probe(ProbeIntent::Open { .. } | ProbeIntent::Close | ProbeIntent::Panic)
        | Request::Echo(_) => Followers::default(),
    }
}

/// The pages what sync brings changes. The worktrees page shows the sessions
/// in each worktree and where a removal stands: the log, a command's result,
/// a queued command and a new pairing change them. The link page shows the
/// link, how much is queued, the approvals waiting, and the agent's login, which
/// a page's answer can change too: a login from this device. The pairing page
/// shows how an attempt to pair ended, and nothing else sync brings.
fn synced(report: &SyncReport) -> Followers {
    match report {
        SyncReport::Link { .. } | SyncReport::OutboxChanged => Followers {
            link: true,
            worktrees: true,
            ..Followers::default()
        },
        SyncReport::Pairing(_) => Followers {
            link: true,
            pairing: true,
            worktrees: true,
            #[cfg(test)]
            echo: false,
        },
        // Otherwise an answer goes to the page that asked.
        SyncReport::Answer { .. } => Followers {
            link: true,
            ..Followers::default()
        },
        SyncReport::LinkStopped { .. }
        | SyncReport::ReclaimDeviceSpace { .. }
        | SyncReport::Blob { .. }
        | SyncReport::BlobQueue(_) => Followers::default(),
    }
}

/// The screens of `followers`, as they stand. A closed page has none.
pub(crate) fn refresh(
    followers: Followers,
    shared: &Shared,
    pages: &mut Pages,
    clock: Clock,
) -> Vec<Out> {
    let mut outs = Vec::new();
    if followers.link {
        outs.extend(link::refresh(shared, &mut pages.link, clock));
    }
    if followers.pairing {
        outs.extend(pairing::refresh(shared, &mut pages.pairing));
    }
    if followers.worktrees {
        outs.extend(worktrees::refresh(shared, &mut pages.worktrees));
    }
    #[cfg(test)]
    if followers.echo {
        outs.extend(probe::refresh_echo(shared, &mut pages.echo));
    }
    outs
}

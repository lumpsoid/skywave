//! The one list of cross-page links (`ARCH-CORE-HEAD.md` C8): when a request
//! on one page changes what another shows, it is here and nowhere else.

use skywave_replica::SyncReport;

#[cfg(test)]
use super::probe::{self, ProbeIntent};
use super::{Out, Pages, Request, Shared, worktrees};

/// The pages a request changes besides its own, one field each.
#[derive(Debug, Default)]
pub(crate) struct Followers {
    worktrees: bool,
    #[cfg(test)]
    echo: bool,
}

/// The pages `request` changes besides its own. The app coming or going and
/// the hub closing change none. The worktrees page's removal shows on the
/// session list, which is still in the head and gets it with the next
/// snapshot. No `_` arm: a new request says here what it moves.
pub(crate) fn followers(request: &Request) -> Followers {
    match request {
        Request::Sync(report) => synced(report),
        Request::OnScreen(_) | Request::Stop | Request::Worktrees(_) => Followers::default(),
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
/// a queued command and a new pairing change them.
fn synced(report: &SyncReport) -> Followers {
    match report {
        SyncReport::Link { .. } | SyncReport::OutboxChanged | SyncReport::Pairing(_) => Followers {
            worktrees: true,
            #[cfg(test)]
            echo: false,
        },
        // An answer goes to the page that asked.
        SyncReport::LinkStopped { .. }
        | SyncReport::Answer { .. }
        | SyncReport::ReclaimDeviceSpace { .. }
        | SyncReport::Blob { .. }
        | SyncReport::BlobQueue(_) => Followers::default(),
    }
}

/// The screens of `followers`, as they stand. A closed page has none.
pub(crate) fn refresh(followers: Followers, shared: &Shared, pages: &mut Pages) -> Vec<Out> {
    let mut outs = Vec::new();
    if followers.worktrees {
        outs.extend(worktrees::refresh(shared, &mut pages.worktrees));
    }
    #[cfg(test)]
    if followers.echo {
        outs.extend(probe::refresh_echo(shared, &mut pages.echo));
    }
    outs
}

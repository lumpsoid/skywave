//! The one list of cross-page links (`ARCH-CORE-HEAD.md` C8): when a request
//! on one page changes what another shows, it is here and nowhere else.

#[cfg(test)]
use super::probe::{self, ProbeIntent};
use super::{Out, Pages, Request, Shared};

/// The pages a request changes besides its own, one field each.
#[derive(Debug, Default)]
pub(crate) struct Followers {
    #[cfg(test)]
    echo: bool,
}

/// The pages `request` changes besides its own. The app coming or going and
/// the hub closing change none. What sync brings changes no page that moved:
/// those still in the head get it with the next snapshot. No `_` arm: a new request says here what it
/// moves.
pub(crate) fn followers(request: &Request) -> Followers {
    match request {
        Request::OnScreen(_) | Request::Sync(_) | Request::Stop => Followers::default(),
        // The echo page shows the tally an add raises.
        #[cfg(test)]
        Request::Probe(ProbeIntent::Add) => Followers { echo: true },
        #[cfg(test)]
        Request::Probe(ProbeIntent::Open { .. } | ProbeIntent::Close | ProbeIntent::Panic)
        | Request::Echo(_) => Followers::default(),
    }
}

/// The screens of `followers`, as they stand. A closed page has none.
#[cfg_attr(
    not(test),
    expect(
        unused_variables,
        unused_mut,
        reason = "no page that moved follows another yet"
    )
)]
pub(crate) fn refresh(followers: Followers, shared: &Shared, pages: &mut Pages) -> Vec<Out> {
    let mut outs = Vec::new();
    #[cfg(test)]
    if followers.echo {
        outs.extend(probe::refresh_echo(shared, &mut pages.echo));
    }
    outs
}

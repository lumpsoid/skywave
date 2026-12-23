//! The link to the server, as more than one page says it: its own page (the
//! banner and every app bar) and the session page.

use skywave_present::link::failure;
use skywave_replica::{Link, LinkFailure};

/// The link while down: `Offline · server unreachable`. No countdown to the
/// next try: the link can stay down for hours, and nothing on screen may tick
/// meanwhile.
pub fn offline_label(reason: LinkFailure) -> String {
    format!("Offline · {}", failure(reason))
}

/// Whether [`Action::RetryNow`](skywave_replica::Action::RetryNow) would do
/// something for `link`: skip the wait while reconnecting, or ask the server
/// again after a rejection a fix on its side may clear.
pub fn can_retry(link: &Link) -> bool {
    match link {
        Link::Reconnecting { .. } => true,
        Link::Rejected(rejection) => rejection.can_retry(),
        Link::Unpaired | Link::Connecting | Link::Online { .. } | Link::CatchingUp { .. } => false,
    }
}

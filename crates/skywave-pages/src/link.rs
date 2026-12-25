//! The link to the server, as more than one page says it: its own page (the
//! banner and every app bar) and the session page.

use skywave_present::link::failure;
use skywave_replica::LinkFailure;

/// The link while down: `Offline · server unreachable`. No countdown to the
/// next try: the link can stay down for hours, and nothing on screen may tick
/// meanwhile.
pub fn offline_label(reason: LinkFailure) -> String {
    format!("Offline · {}", failure(reason))
}

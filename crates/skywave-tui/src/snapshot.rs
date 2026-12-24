//! What the TUI renders from the core, read whole each time
//! [`Core::changes`] moved.

use chrono::{DateTime, Utc};
use skywave_replica::{Attention, Core, Link, Screen};

/// The core as the TUI last read it: the replica's screen and what every
/// screen shows beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The link banner's data.
    pub link: Link,
    /// Own commands not yet settled ("offline · N queued").
    pub queued: usize,
    /// Approvals waiting for an answer, and the alerts counted for them.
    pub attention: Attention,
    /// The screen the replica's navigation shows.
    pub screen: Screen,
    /// [`Action::Back`](skywave_replica::Action::Back) goes somewhere from
    /// `screen`; when false, Esc does nothing there.
    pub can_go_back: bool,
    /// When the agent's login on the server expires, as the server's last
    /// `hello` said.
    pub login_expires: Option<DateTime<Utc>>,
}

impl Snapshot {
    /// Reads what the TUI shows from `core`, as of now.
    pub fn read(core: &Core) -> Snapshot {
        let facts = core.link_facts();
        Snapshot {
            link: facts.link,
            queued: facts.queued,
            attention: core.attention(),
            screen: core.screen(),
            can_go_back: core.can_go_back(),
            login_expires: facts.login_expires,
        }
    }
}

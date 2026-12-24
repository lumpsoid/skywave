use chrono::{DateTime, Utc};
use skywave_proto::SessionId;

use crate::view::Link;

/// What the replica knows that is said on every page: the link, what waits
/// to go out, the approvals waiting elsewhere, and the agent's login as the
/// server's last `hello` said it.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkFacts {
    pub link: Link,
    /// Own commands persisted locally and not yet settled: neither answered
    /// by the server nor given up on as undeliverable ("offline · N queued").
    pub queued: usize,
    /// `None` while no approval waits outside the open session.
    pub elsewhere: Option<ApprovalsElsewhere>,
    /// As [`ServerFacts::login_expires`](crate::ServerFacts::login_expires).
    pub login_expires: Option<DateTime<Utc>>,
    /// As [`ServerFacts::agent_login_offered`](crate::ServerFacts::agent_login_offered).
    pub login_offered: bool,
    /// As [`ServerFacts::agent_logged_out`](crate::ServerFacts::agent_logged_out).
    pub logged_out: bool,
}

/// The approvals this device can answer outside the open session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalsElsewhere {
    /// How many, at least one.
    pub count: usize,
    /// The session of the next one: after the open session's own, oldest
    /// first, then from the oldest again.
    pub next: SessionId,
}

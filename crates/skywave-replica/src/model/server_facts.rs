use chrono::{DateTime, Utc};
use skywave_proto::HelloResponse;

/// What the server's `hello` says of itself, kept so it shows offline too.
/// One unit, stored as one row: each `hello` replaces all of it, and
/// clearing the replica drops all of it, so nothing one server said
/// survives pairing with another. The default is what is assumed before
/// any `hello`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServerFacts {
    /// Whether the server runs shell commands.
    pub shell_enabled: bool,
    /// Whether the server drives screens (`[screen] enabled`).
    pub screen_enabled: bool,
    /// Whether the server allows bypass mode.
    pub bypass_allowed: bool,
    /// When the agent's login expires; `None` when none was reported.
    pub login_expires: Option<DateTime<Utc>>,
    /// Whether a device may log the server's agent in.
    pub agent_login_offered: bool,
    /// Whether the server's agent is logged out.
    pub agent_logged_out: bool,
    /// Whether the server transcribes recordings (`[transcribe]`).
    pub transcribe_offered: bool,
}

impl ServerFacts {
    /// What `hello` says.
    pub fn of(hello: &HelloResponse) -> Self {
        ServerFacts {
            shell_enabled: hello.shell,
            screen_enabled: hello.screen,
            bypass_allowed: hello.bypass,
            login_expires: hello.login_expires,
            agent_login_offered: hello.agent_login_offered,
            agent_logged_out: hello.agent_logged_out,
            transcribe_offered: hello.transcribe,
        }
    }

    /// A login from this device ended `LoggedIn`, expiring at `expires`:
    /// what a `hello` would say now.
    pub fn logged_in(&mut self, expires: Option<DateTime<Utc>>) {
        self.agent_logged_out = false;
        self.login_expires = expires;
    }
}

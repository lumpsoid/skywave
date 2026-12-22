use skywave_proto::PermissionMode;

use super::{BlobPolicy, ServerFacts};

/// User settings kept in the replica. The server addresses are not among
/// them: they belong to the pairing ([`Pairing`](crate::Pairing)).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Settings {
    pub blob_policy: BlobPolicy,
    /// The permission mode this device's new sessions start in; `None`: the
    /// agent's own (D67).
    pub default_mode: Option<PermissionMode>,
    /// Whether this device's new sessions start with the safety check on
    /// (D67).
    pub default_safety_check: bool,
    /// What the server's last `hello` said of itself
    /// ([`Store::set_server_facts`](crate::Store::set_server_facts)); the default until one did, and again
    /// once the replica is cleared.
    pub server: ServerFacts,
}

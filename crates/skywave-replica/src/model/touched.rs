use std::collections::HashSet;

use skywave_proto::SessionId;

/// Whose views a change of the replica may have moved (D73).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Touched {
    /// No view shows anything else, so it is no change to count.
    Nothing,
    /// Any view may show something else.
    Everything,
    /// Of the views of one session, only these sessions' may. Views of more
    /// than one session (the lists, usage, the bell) may too.
    Sessions(HashSet<SessionId>),
}

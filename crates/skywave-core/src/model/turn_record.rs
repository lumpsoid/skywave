use chrono::{DateTime, Utc};
use skywave_proto::{Seq, SessionId, TurnUsage};

/// One turn's usage as its `TurnUsage` event logged it: what the usage
/// screen totals across sessions. The store keeps these beside the log, so
/// totals need no replay.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnRecord {
    /// Seq of the `TurnUsage` event.
    pub seq: Seq,
    pub session_id: SessionId,
    /// When the server logged it.
    pub at: DateTime<Utc>,
    pub usage: TurnUsage,
}

use serde::{Deserialize, Serialize};
use skywave_proto::TurnUsage;

/// How full a context is: what its next request will read, of what it can
/// hold before the agent compacts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextFill {
    pub tokens: u64,
    /// The context's limit when the agent reported one, capped at the
    /// turn's model window, else that window; `None` when the agent said
    /// neither.
    pub window: Option<u64>,
}

impl ContextFill {
    /// The fill `turn` reported, if any, measured against `limit`, the
    /// context's last reported limit. A model switched to a smaller window
    /// caps a limit reported before the switch.
    pub(super) fn of(turn: &TurnUsage, limit: Option<u64>) -> Option<ContextFill> {
        let window = match (limit, turn.context_window) {
            (Some(limit), Some(window)) => Some(limit.min(window)),
            (limit, window) => limit.or(window),
        };
        Some(ContextFill {
            tokens: turn.context_tokens?,
            window,
        })
    }
}

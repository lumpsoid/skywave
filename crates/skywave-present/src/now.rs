//! What the agent's last turn took, for a head's Now strip while it rests.

use skywave_replica::SessionUsage;

use crate::format::{dollars, tokens, turn_time};

/// What the session's last turn took, short, while the agent rests: its
/// length, how full the context is, and what the session cost so far:
/// `2m 41s · 41k ctx · $0.82`. A figure the agent did not report is left
/// out; `None` when it reported none of them.
pub fn resting_usage(usage: &SessionUsage) -> Option<String> {
    let fields: Vec<String> = [
        usage.last_turn.duration_ms.map(turn_time),
        usage
            .context
            .map(|fill| format!("{} ctx", tokens(fill.tokens))),
        usage.total.cost_usd.map(dollars),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!fields.is_empty()).then(|| fields.join(" · "))
}

#[cfg(test)]
mod tests {
    use skywave_replica::{ContextFill, TurnUsage};

    use super::*;

    #[test]
    fn resting_usage_says_the_turn_the_context_and_the_cost() {
        let usage = SessionUsage {
            last_turn: TurnUsage {
                duration_ms: Some(161_000),
                cost_usd: Some(0.05),
                ..TurnUsage::default()
            },
            total: TurnUsage {
                cost_usd: Some(0.82),
                ..TurnUsage::default()
            },
            context: Some(ContextFill {
                tokens: 41_000,
                window: Some(200_000),
            }),
            fills: Default::default(),
            limits: Default::default(),
        };
        assert_eq!(
            resting_usage(&usage).as_deref(),
            Some("2m 41s · 41k ctx · $0.82")
        );
        let nothing = SessionUsage {
            last_turn: TurnUsage::default(),
            total: TurnUsage::default(),
            context: None,
            fills: Default::default(),
            limits: Default::default(),
        };
        assert_eq!(resting_usage(&nothing), None);
    }
}

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use skywave_proto::{ContextId, TurnUsage};

use super::ContextFill;

/// What a session's turns took: the newest turn's figures and the sums over
/// every turn that reported any. Agent-agnostic (D3); folded from
/// `TurnUsage` events, which hold per-turn figures, so this only adds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionUsage {
    /// The newest turn that reported usage, as reported.
    pub last_turn: TurnUsage,
    /// Each figure summed over the turns that reported it; `None` while no
    /// turn has. `model` is the newest one named. The context figures are
    /// never summed and stay `None` here.
    pub total: TurnUsage,
    /// How full the current context is, as of the newest turn's end that
    /// reported a fill (D46). `None` (unknown) in a context no turn has
    /// reported a fill for, and after a turn that compacted it, until a turn
    /// reports one.
    #[serde(default)]
    pub context: Option<ContextFill>,
    /// Each context's last known fill, by the turns stamped with it: what
    /// `context` shows again once the session switches back to one.
    #[serde(default)]
    pub fills: BTreeMap<ContextId, ContextFill>,
    /// Each context's limit, as its newest `ContextLimitChanged` gave it:
    /// where its agent compacts. Kept across turns and compactions, since
    /// the agent reports it only when it changes.
    #[serde(default)]
    pub limits: BTreeMap<ContextId, u64>,
}

impl SessionUsage {
    /// Usage after a first `turn`, which ran in `context`.
    pub fn new(context: ContextId, turn: &TurnUsage) -> Self {
        let mut usage = SessionUsage {
            last_turn: turn.clone(),
            total: TurnUsage {
                context_tokens: None,
                context_window: None,
                context_compacted: false,
                ..turn.clone()
            },
            context: None,
            fills: BTreeMap::new(),
            limits: BTreeMap::new(),
        };
        usage.note_fill(context, turn);
        usage
    }

    /// Folds in the next `turn`, which ran in `context`.
    pub fn add(&mut self, context: ContextId, turn: &TurnUsage) {
        fn sum<T: std::ops::Add<Output = T> + Copy>(
            total: Option<T>,
            turn: Option<T>,
        ) -> Option<T> {
            match (total, turn) {
                (Some(total), Some(turn)) => Some(total + turn),
                (total, turn) => total.or(turn),
            }
        }
        self.last_turn = turn.clone();
        self.note_fill(context, turn);
        let total = &mut self.total;
        total.duration_ms = sum(total.duration_ms, turn.duration_ms);
        total.tokens_in = sum(total.tokens_in, turn.tokens_in);
        total.tokens_out = sum(total.tokens_out, turn.tokens_out);
        total.cost_usd = sum(total.cost_usd, turn.cost_usd);
        if turn.model.is_some() {
            total.model.clone_from(&turn.model);
        }
    }

    /// The agent reported `limit` for `context`: its known fill, and the
    /// fills of its turns to come, are measured against it.
    pub fn set_limit(&mut self, context: ContextId, current: ContextId, limit: u64) {
        self.limits.insert(context, limit);
        if let Some(fill) = self.fills.get_mut(&context) {
            fill.window = Some(limit);
            if context == current {
                self.context = Some(*fill);
            }
        }
    }

    /// The session made `context` current: its last known fill, if any.
    pub fn switch_to(&mut self, context: ContextId) {
        self.context = self.fills.get(&context).copied();
    }

    /// Applies the fill of a turn that ran in `context`. A reported fill is
    /// the context's last known one. A turn that compacted the context
    /// reports none and leaves it unknown; any other keeps the last known.
    fn note_fill(&mut self, context: ContextId, turn: &TurnUsage) {
        let limit = self.limits.get(&context).copied();
        if let Some(fill) = ContextFill::of(turn, limit) {
            self.fills.insert(context, fill);
            self.context = Some(fill);
        } else if turn.context_compacted {
            self.fills.remove(&context);
            self.context = None;
        }
    }
}

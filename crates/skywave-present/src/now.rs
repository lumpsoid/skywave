//! What the agent does right now, for a head's Now strip: the step it is
//! on, and what its last turn took while it rests. Read off the timeline
//! by log position, never guessed from time.

use skywave_replica::{Entry, SessionUsage, TimelineItem};

use crate::format::{dollars, tokens, turn_time};
use crate::text::clean_line;

/// A step of the agent's: a tool call, or a message it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The agent's own tool name (`Bash`); `None` for a message.
    pub tool: Option<String>,
    /// The call's title (its argument: a command, a path), or the
    /// message's first line.
    pub text: String,
}

/// The step the agent shown in `timeline` is on: its newest tool call or
/// message since the turn began, whichever the log holds last. Between
/// steps (the agent thinking) it stays the newest one. `None` before the
/// turn's first step: a message sent, an interrupt, a stop or a new
/// context ends what came before.
///
/// `timeline` is one agent's, as [`SessionView::timeline`] holds it: the
/// main agent's, or the subagent's whose view it is.
///
/// [`SessionView::timeline`]: skywave_replica::SessionView::timeline
pub fn current_step(timeline: &[TimelineItem]) -> Option<Step> {
    for item in timeline.iter().rev() {
        let entry = match item {
            TimelineItem::Logged { entry, .. } => entry,
            // This device's message on its way starts the next turn.
            TimelineItem::Pending { .. } => return None,
            TimelineItem::Change { .. } => continue,
        };
        match entry {
            Entry::Tool(view) => {
                return Some(Step {
                    tool: Some(clean_line(&view.name)),
                    text: clean_line(&view.title),
                });
            }
            Entry::ToolCall { name, summary, .. } => {
                return Some(Step {
                    tool: Some(clean_line(name)),
                    text: clean_line(summary),
                });
            }
            Entry::AgentMessage { text, .. } => {
                // A message of blank lines is no step: look further back.
                if let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
                    return Some(Step {
                        tool: None,
                        text: clean_line(line),
                    });
                }
            }
            // Where a turn begins or the agent's work ended.
            Entry::UserMessage { .. }
            | Entry::Interrupted
            | Entry::Stopped
            | Entry::ContextStarted { .. }
            | Entry::ContextSwitched { .. }
            | Entry::ContextMoved { .. }
            | Entry::MovedFrom { .. }
            | Entry::Adopted { .. }
            | Entry::Created { .. }
            | Entry::Imported { .. }
            | Entry::ImportFinished { .. } => return None,
            // Part of a step already counted, or about the session.
            Entry::ToolResult { .. }
            | Entry::Approval { .. }
            | Entry::Renamed { .. }
            | Entry::Archived { .. }
            | Entry::WorktreeRemoved { .. }
            | Entry::FileWritten { .. }
            | Entry::AgentErrored { .. }
            | Entry::AgentVersionUnconfirmed { .. }
            | Entry::Compaction(_)
            | Entry::TurnUsage(_)
            | Entry::AgentSetting { .. } => {}
        }
    }
    None
}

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
    use chrono::Utc;
    use skywave_replica::{
        CallId, CommandId, ContextFill, ContextId, DeviceId, DeviceRef, Seq, ToolKind, ToolOutcome,
        ToolView, TurnUsage,
    };

    use super::*;

    fn logged(entry: Entry) -> TimelineItem {
        TimelineItem::Logged {
            seq: Seq(1),
            at: Utc::now(),
            context: ContextId::new(),
            parent: None,
            entry,
        }
    }

    fn tool(name: &str, title: &str) -> TimelineItem {
        logged(Entry::Tool(Box::new(ToolView {
            call: CallId::new(),
            name: name.into(),
            kind: ToolKind::Shell,
            title: title.into(),
            detail: None,
            body: None,
            input: None,
            approval: None,
            safety_check: None,
            safety_feedback: None,
            shell: None,
            outcome: ToolOutcome::NoResult,
            subagent: None,
        })))
    }

    fn message(text: &str) -> TimelineItem {
        logged(Entry::AgentMessage {
            text: text.into(),
            full: None,
        })
    }

    fn sent() -> TimelineItem {
        logged(Entry::UserMessage {
            command_id: CommandId::new(),
            text: "go".into(),
            images: Vec::new(),
            from: DeviceRef {
                id: DeviceId::new(),
                name: None,
                me: true,
            },
            outgoing: None,
            delivery: None,
        })
    }

    #[test]
    fn the_step_is_the_newest_call_or_message_of_the_turn() {
        let step = current_step(&[sent(), message("Looking"), tool("Bash", "cargo test")]);
        assert_eq!(
            step,
            Some(Step {
                tool: Some("Bash".into()),
                text: "cargo test".into(),
            })
        );
        // A message after the call is the step now, by its first line.
        let step = current_step(&[sent(), tool("Bash", "ls"), message("\nFound it\nmore")]);
        assert_eq!(
            step,
            Some(Step {
                tool: None,
                text: "Found it".into(),
            })
        );
    }

    #[test]
    fn a_new_turn_has_no_step_until_its_first() {
        assert_eq!(current_step(&[tool("Bash", "ls"), sent()]), None);
        assert_eq!(
            current_step(&[tool("Bash", "ls"), logged(Entry::Interrupted)]),
            None
        );
        assert_eq!(current_step(&[]), None);
        // A blank message is no step; the call before it is.
        assert_eq!(
            current_step(&[sent(), tool("Read", "a.rs"), message("  \n")]).and_then(|s| s.tool),
            Some("Read".into())
        );
    }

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

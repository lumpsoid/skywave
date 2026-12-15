//! Step folding: the agent's finished tool calls between two messages fold
//! into one summary row, `read link.rs, searched ProtocolMismatch · 2 steps`,
//! so the conversation reads without hiding what was done in between. A
//! running step, and one an approval waits on, never folds: it follows the
//! folded row.
//!
//! Pure: a head keeps which runs the user unfolded and lays its rows out
//! from [`runs`].

use skywave_core::{
    ApprovalStatus, Entry, ImportedEntry, Seq, TimelineItem, ToolKind, ToolOutcome, ToolView,
};

use crate::text::clean_line;

/// The most step summaries a folded row lists before `…`.
const SUMMARIES_MAX: usize = 4;
/// The longest a step's summary gets before it is cut with `…`.
const SUMMARY_CHARS: usize = 40;

/// A run of consecutive steps that holds at least one finished step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The run's first step: names the run while items arrive after it.
    pub key: Seq,
    /// The timeline index of the run's first step.
    pub start: usize,
    /// The timeline index just past the run's last step.
    pub end: usize,
    /// The timeline indices of the finished steps, which fold.
    pub done: Vec<usize>,
    /// The timeline indices of the running or waiting steps, which keep
    /// their own rows after the folded one.
    pub live: Vec<usize>,
    /// What the finished steps did, joined: `read link.rs, searched ProtocolMismatch`.
    pub summary: String,
}

impl Run {
    /// Whether the item at timeline index `index` folds into this run.
    pub fn folds(&self, index: usize) -> bool {
        self.done.binary_search(&index).is_ok()
    }

    /// `2 steps`, beside a folded run's summary.
    pub fn count_label(&self) -> String {
        steps(self.done.len())
    }

    /// `Hide 2 steps`, above an unfolded run's steps.
    pub fn hide_label(&self) -> String {
        format!("Hide {}", steps(self.done.len()))
    }
}

/// Every run of `timeline` that has a finished step, in order.
pub fn runs(timeline: &[TimelineItem]) -> Vec<Run> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < timeline.len() {
        let Some(key) = step_seq(&timeline[index]) else {
            index += 1;
            continue;
        };
        let start = index;
        while index < timeline.len() && step_seq(&timeline[index]).is_some() {
            index += 1;
        }
        let (done, live): (Vec<usize>, Vec<usize>) =
            (start..index).partition(|&i| finished(&timeline[i]));
        if done.is_empty() {
            continue;
        }
        let summary = summary(done.iter().filter_map(|&i| step_summary(&timeline[i])));
        out.push(Run {
            key,
            start,
            end: index,
            done,
            live,
            summary,
        });
    }
    out
}

/// The seq of `item` when it is a step: a tool call or result, the agent's
/// own or imported.
fn step_seq(item: &TimelineItem) -> Option<Seq> {
    let TimelineItem::Logged { seq, entry, .. } = item else {
        return None;
    };
    matches!(
        entry,
        Entry::Tool(_)
            | Entry::ToolCall { .. }
            | Entry::ToolResult { .. }
            | Entry::Imported {
                entry: ImportedEntry::Tool(_) | ImportedEntry::ToolResult { .. },
                ..
            }
    )
    .then_some(*seq)
}

/// Whether `item` is a step that is over: not running (nor the subagent it
/// started), and no approval waits on it.
fn finished(item: &TimelineItem) -> bool {
    if step_seq(item).is_none() {
        return false;
    }
    match item {
        TimelineItem::Logged {
            entry: Entry::Tool(view),
            ..
        } => {
            let pending = view
                .approval
                .as_ref()
                .is_some_and(|a| matches!(a.status, ApprovalStatus::Pending));
            let running = matches!(view.outcome, ToolOutcome::Running { .. })
                || view.subagent.as_ref().is_some_and(|s| s.live);
            !pending && !running
        }
        _ => true,
    }
}

/// What one finished step did, in a few words: `read link.rs`; `None` for a
/// result, which its call already says.
fn step_summary(item: &TimelineItem) -> Option<String> {
    let TimelineItem::Logged { entry, .. } = item else {
        return None;
    };
    let line = match entry {
        Entry::Tool(view)
        | Entry::Imported {
            entry: ImportedEntry::Tool(view),
            ..
        } => tool_summary(view),
        Entry::ToolCall { name, .. } => format!("used {name}"),
        _ => return None,
    };
    Some(cut(&clean_line(&line), SUMMARY_CHARS))
}

fn tool_summary(view: &ToolView) -> String {
    let title = clean_line(&view.title);
    let file = || title.rsplit('/').next().unwrap_or(&title).to_owned();
    match view.kind {
        ToolKind::FileRead => format!("read {}", file()),
        ToolKind::FileEdit => format!("edited {}", file()),
        ToolKind::FileWrite => format!("wrote {}", file()),
        ToolKind::Shell => format!("ran {}", title.strip_prefix("$ ").unwrap_or(&title)),
        ToolKind::Search => format!("searched {title}"),
        ToolKind::Fetch => format!("fetched {title}"),
        ToolKind::Subagent => format!("subagent {title}"),
        ToolKind::Other => format!("used {}", view.name),
    }
}

/// The summaries joined by `, `, a repeat of the one before left out, at
/// most [`SUMMARIES_MAX`] of them and then `…`.
fn summary(items: impl Iterator<Item = String>) -> String {
    let mut shown: Vec<String> = Vec::new();
    let mut more = false;
    for item in items {
        if shown.last() == Some(&item) {
            continue;
        }
        if shown.len() == SUMMARIES_MAX {
            more = true;
            break;
        }
        shown.push(item);
    }
    let mut out = shown.join(", ");
    if more {
        out.push_str(", …");
    }
    out
}

/// `1 step`, `3 steps`.
fn steps(n: usize) -> String {
    if n == 1 {
        "1 step".to_owned()
    } else {
        format!("{n} steps")
    }
}

/// The first `max` characters of `text`, with `…` when it is longer.
fn cut(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use skywave_core::{ApprovalId, CallId, ToolApproval};

    use super::*;
    use crate::policy::tests::{logged, message};

    enum State {
        Done,
        Running,
        Waiting,
    }

    fn tool(seq: u64, kind: ToolKind, title: &str, state: State) -> TimelineItem {
        let outcome = match state {
            State::Done => ToolOutcome::NoResult,
            State::Running | State::Waiting => ToolOutcome::Running {
                since: chrono::Utc::now(),
            },
        };
        logged(
            seq,
            Entry::Tool(Box::new(ToolView {
                call: CallId::new(),
                name: "Tool".into(),
                kind,
                title: title.into(),
                detail: None,
                body: None,
                input: None,
                approval: matches!(state, State::Waiting).then(|| ToolApproval {
                    id: ApprovalId::new(),
                    question: false,
                    status: ApprovalStatus::Pending,
                    answer: None,
                    input: None,
                }),
                safety_check: None,
                safety_feedback: None,
                shell: None,
                outcome,
                subagent: None,
            })),
        )
    }

    fn agent(seq: u64) -> TimelineItem {
        logged(
            seq,
            Entry::AgentMessage {
                text: "ok".into(),
                full: None,
            },
        )
    }

    #[test]
    fn finished_steps_between_messages_fold_and_live_ones_do_not() {
        let timeline = vec![
            message(1, "go"),
            tool(
                2,
                ToolKind::FileRead,
                "crates/core/src/link.rs",
                State::Done,
            ),
            tool(3, ToolKind::Search, "ProtocolMismatch", State::Done),
            agent(4),
            tool(5, ToolKind::FileEdit, "src/link.rs", State::Done),
            tool(6, ToolKind::Shell, "$ cargo test", State::Running),
            tool(7, ToolKind::Shell, "$ git push", State::Waiting),
            agent(8),
            tool(9, ToolKind::Shell, "$ make", State::Running),
        ];
        let runs = runs(&timeline);
        assert_eq!(runs.len(), 2, "a run with nothing finished does not fold");
        assert_eq!(runs[0].key, Seq(2));
        assert_eq!((runs[0].start, runs[0].end), (1, 3));
        assert_eq!(runs[0].done, [1, 2]);
        assert_eq!(runs[0].summary, "read link.rs, searched ProtocolMismatch");
        assert_eq!(runs[0].count_label(), "2 steps");
        assert_eq!(runs[1].key, Seq(5));
        assert_eq!((runs[1].start, runs[1].end), (4, 7));
        assert_eq!(runs[1].done, [4]);
        assert_eq!(runs[1].live, [5, 6]);
        assert!(runs[1].folds(4));
        assert!(!runs[1].folds(5) && !runs[1].folds(6));
        assert_eq!(runs[1].summary, "edited link.rs");
        assert_eq!(runs[1].count_label(), "1 step");
        assert_eq!(runs[1].hide_label(), "Hide 1 step");
    }

    #[test]
    fn a_long_run_lists_a_few_summaries_once_each() {
        let mut timeline = vec![message(1, "go")];
        for seq in 2..12 {
            timeline.push(tool(
                seq,
                ToolKind::FileRead,
                &format!("f{}", seq / 2),
                State::Done,
            ));
        }
        let runs = runs(&timeline);
        assert_eq!(runs[0].summary, "read f1, read f2, read f3, read f4, …");
        assert_eq!(runs[0].count_label(), "10 steps");
    }
}

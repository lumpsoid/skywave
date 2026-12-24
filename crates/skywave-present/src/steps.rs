//! Step folding: the agent's tool calls between two messages fold into one
//! summary row, `read link.rs, searched ProtocolMismatch · 2 steps`, so the
//! conversation reads without hiding what was done in between.
//!
//! A run folds from its first step to its last, running and waiting steps
//! included: the row exists while steps come and go, so a fast chain of
//! calls never grows and shrinks the list. The folded row names the live
//! step last and carries its state ([`Run::live`]); the Now strip and the
//! ask strip show the step itself. Only a live subagent keeps its own row:
//! it runs long and opens on its own.
//!
//! Pure: a head keeps which runs the user unfolded and lays its rows out
//! from [`runs`].

use skywave_replica::{
    ApprovalStatus, Entry, ImportedEntry, Seq, TimelineItem, ToolKind, ToolOutcome, ToolView,
};

use crate::text::clean_line;

/// The most step summaries a folded row lists before `…`.
const SUMMARIES_MAX: usize = 4;
/// The longest a step's summary gets before it is cut with `…`.
const SUMMARY_CHARS: usize = 40;

/// A run of consecutive steps that holds at least one step that folds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The run's first step: names the run while items arrive after it.
    pub key: Seq,
    /// The timeline index of the run's first step.
    pub start: usize,
    /// The timeline index just past the run's last step.
    pub end: usize,
    /// The timeline indices of the steps that fold: every step of the run
    /// but a live subagent's.
    pub folded: Vec<usize>,
    /// The timeline indices of the live subagents' calls, which keep their
    /// own rows after the folded one.
    pub apart: Vec<usize>,
    /// What the folded steps did, the finished ones first and then the live
    /// ones: `read link.rs, searched ProtocolMismatch`.
    pub summary: String,
    /// How the folded steps' live part stands: `None` once every folded
    /// step finished.
    pub live: Option<Live>,
}

/// A folded step that is not over. Ordered by what holds a run up most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Live {
    /// An approval waits on it.
    Waiting,
    /// It runs.
    Running,
}

impl Run {
    /// Whether the item at timeline index `index` folds into this run.
    pub fn folds(&self, index: usize) -> bool {
        self.folded.binary_search(&index).is_ok()
    }

    /// `2 steps`, beside a folded run's summary.
    pub fn count_label(&self) -> String {
        steps(self.folded.len())
    }

    /// `Hide 2 steps`, above an unfolded run's steps.
    pub fn hide_label(&self) -> String {
        format!("Hide {}", steps(self.folded.len()))
    }
}

/// Every run of `timeline` that has a step that folds, in order.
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
        let (folded, apart): (Vec<usize>, Vec<usize>) =
            (start..index).partition(|&i| !live_subagent(&timeline[i]));
        if folded.is_empty() {
            continue;
        }
        let (done, live): (Vec<usize>, Vec<usize>) = folded
            .iter()
            .partition(|&&i| live_step(&timeline[i]).is_none());
        let summaries = |steps: &[usize]| -> Vec<String> {
            steps
                .iter()
                .filter_map(|&i| step_summary(&timeline[i]))
                .collect()
        };
        let summary = summary(summaries(&done), summaries(&live));
        // Waiting on a person outranks running: the row shows what holds
        // the run up.
        let live = live.iter().filter_map(|&i| live_step(&timeline[i])).min();
        out.push(Run {
            key,
            start,
            end: index,
            folded,
            apart,
            summary,
            live,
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

/// The tool call of `item`, when it is the agent's own.
fn own_tool(item: &TimelineItem) -> Option<&ToolView> {
    match item {
        TimelineItem::Logged {
            entry: Entry::Tool(view),
            ..
        } => Some(view),
        _ => None,
    }
}

/// Whether `item` starts a subagent that is still at work: its row stays
/// apart, as it runs long and opens on its own.
fn live_subagent(item: &TimelineItem) -> bool {
    own_tool(item).is_some_and(|view| view.subagent.as_ref().is_some_and(|s| s.live))
}

/// How `item` stands when it is a step that is not over: an approval waits
/// on it, or it runs. `None` once it is over.
fn live_step(item: &TimelineItem) -> Option<Live> {
    let view = own_tool(item)?;
    if view
        .approval
        .as_ref()
        .is_some_and(|a| matches!(a.status, ApprovalStatus::Pending))
    {
        Some(Live::Waiting)
    } else if matches!(view.outcome, ToolOutcome::Running { .. }) {
        Some(Live::Running)
    } else {
        None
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

/// The summaries of the finished steps `done`, then of the live ones `live`,
/// joined by `, ` with a repeat of the one before left out. Of `done`, at
/// most [`SUMMARIES_MAX`] show and then `…`; `live` always shows, last.
fn summary(done: Vec<String>, live: Vec<String>) -> String {
    let mut shown: Vec<String> = Vec::new();
    let mut more = false;
    for item in done {
        if shown.last() == Some(&item) {
            continue;
        }
        if shown.len() == SUMMARIES_MAX {
            more = true;
            break;
        }
        shown.push(item);
    }
    if more {
        shown.push("…".to_owned());
    }
    for item in live {
        if shown.last() != Some(&item) {
            shown.push(item);
        }
    }
    shown.join(", ")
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
    use skywave_replica::{ApprovalId, CallId, SubagentStatus, ToolApproval};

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

    fn subagent(seq: u64, live: bool) -> TimelineItem {
        let mut item = tool(
            seq,
            ToolKind::Subagent,
            "explore",
            if live { State::Running } else { State::Done },
        );
        if let TimelineItem::Logged {
            entry: Entry::Tool(view),
            ..
        } = &mut item
        {
            view.subagent = Some(SubagentStatus {
                task: None,
                live,
                steps: 0,
                last: None,
                usage: None,
            });
        }
        item
    }

    #[test]
    fn every_step_between_messages_folds_live_ones_named_last() {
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
            tool(5, ToolKind::Shell, "$ cargo test", State::Running),
            tool(6, ToolKind::Shell, "$ git push", State::Waiting),
            tool(7, ToolKind::FileEdit, "src/link.rs", State::Done),
        ];
        let runs = runs(&timeline);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].key, Seq(2));
        assert_eq!((runs[0].start, runs[0].end), (1, 3));
        assert_eq!(runs[0].folded, [1, 2]);
        assert_eq!(runs[0].summary, "read link.rs, searched ProtocolMismatch");
        assert_eq!(runs[0].count_label(), "2 steps");
        assert_eq!(runs[0].live, None);
        assert_eq!(runs[1].key, Seq(5));
        assert_eq!((runs[1].start, runs[1].end), (4, 7));
        assert_eq!(runs[1].folded, [4, 5, 6]);
        assert!(runs[1].apart.is_empty());
        assert!(runs[1].folds(4) && runs[1].folds(5));
        assert_eq!(
            runs[1].summary, "edited link.rs, ran cargo test, ran git push",
            "the live steps last"
        );
        assert_eq!(
            runs[1].live,
            Some(Live::Waiting),
            "the approval holds it up"
        );
        assert_eq!(runs[1].count_label(), "3 steps");
        assert_eq!(runs[1].hide_label(), "Hide 3 steps");
    }

    #[test]
    fn a_run_whose_only_step_runs_folds_it() {
        let runs = runs(&[
            message(1, "go"),
            tool(2, ToolKind::Shell, "$ cargo test", State::Running),
        ]);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].key, Seq(2));
        assert_eq!(runs[0].folded, [1]);
        assert_eq!(runs[0].summary, "ran cargo test");
        assert_eq!(runs[0].count_label(), "1 step");
        assert_eq!(runs[0].live, Some(Live::Running));
    }

    #[test]
    fn a_live_subagent_keeps_its_row() {
        let timeline = vec![
            message(1, "go"),
            tool(2, ToolKind::FileRead, "a.txt", State::Done),
            subagent(3, true),
            agent(4),
            subagent(5, true),
            agent(6),
            subagent(7, false),
        ];
        let runs = runs(&timeline);
        assert_eq!(runs.len(), 2, "a live subagent alone is no run");
        assert_eq!(runs[0].folded, [1]);
        assert_eq!(runs[0].apart, [2]);
        assert_eq!(runs[0].live, None);
        assert_eq!(runs[1].folded, [6], "a finished subagent folds");
        assert_eq!(runs[1].summary, "subagent explore");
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

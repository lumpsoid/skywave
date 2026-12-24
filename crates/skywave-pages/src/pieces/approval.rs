//! An approval prompt in words, as the session page's Now strip and the
//! approvals page both show it: one builder, so the two say the same and
//! offer the same answers.

use skywave_present::approval::{always_label, answer_label, full_input_label, rule_text};
use skywave_present::format::approval_origin;
use skywave_present::policy::unanswered;
use skywave_present::sections::{
    LineStyle, Section, approval_lost, asked_note, content_lines, line_style, more_note, sections,
    tool_sections,
};
use skywave_present::text::clean_line;
use skywave_replica::{
    ApprovalId, ApprovalPrompt, ApprovalStatus, BodyFormat, Entry, RuleSuggestion, Seq,
    TimelineItem, ToolView,
};

use super::{BlobFacts, OutgoingView};

/// Most lines of what a call will do that an approval shows.
const PREVIEW_LINES: usize = 10;

/// A tool call to approve or deny.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalAsk {
    pub approval: ApprovalId,
    /// `from subagent: Explore`, with `· open it to see the call` where the view
    /// does not show the call; `None` for the main agent's.
    pub from: Option<String>,
    /// The timeline's item of the call, where the view shows it.
    pub call: Option<Seq>,
    pub tool: String,
    pub title: String,
    pub detail: Option<String>,
    /// What the call will do, a few lines of it.
    pub preview: Option<Preview>,
    /// The whole input's name, when there is no preview: `full input 4.0 KiB`.
    pub input_label: Option<String>,
    /// `approval input: differs from the call's · 4.0 KiB`: the call, once
    /// revealed, shows that input.
    pub asked_label: Option<String>,
    /// The server could not keep some of what the user decides on.
    pub lost: Option<&'static str>,
    /// This device may answer (again).
    pub can_answer: bool,
    /// The lasting rules to approve with, by index; empty unless `can_answer`.
    pub rules: Vec<String>,
    /// How approving always goes; `None` without `rules`.
    pub always: Option<AlwaysAllow>,
    /// The simple commands of a shell call, each to trust from its first word on
    /// (D61); empty unless `can_answer`.
    pub commands: Vec<Vec<String>>,
    pub answer: Option<GivenAnswer>,
}

/// How an approval is approved always, with one of its lasting rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlwaysAllow {
    /// With the one rule offered, `rules[0]`: `Always allow <rule> (<scope>)`.
    One { label: String },
    /// With the one of `rules` the user picks first: `Always allow…`.
    Pick { label: String },
}

impl AlwaysAllow {
    /// What the offer says.
    pub fn label(&self) -> &str {
        match self {
            AlwaysAllow::One { label } | AlwaysAllow::Pick { label } => label,
        }
    }

    /// The offer of `offered`, the rules the user may approve with.
    fn of(offered: &[RuleSuggestion]) -> Option<AlwaysAllow> {
        let label = always_label(offered)?;
        Some(match offered {
            [_] => AlwaysAllow::One { label },
            _ => AlwaysAllow::Pick { label },
        })
    }
}

/// The first lines of a call's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub format: BodyFormat,
    /// A file's lines: shown with their numbers, from 1.
    pub numbered: bool,
    pub lines: Vec<PreviewLine>,
    /// What `lines` leave out: `… +12 lines`.
    pub note: Option<String>,
    /// The whole content, when the event did not hold all of it.
    pub blob: Option<BlobFacts>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewLine {
    pub text: String,
    pub style: LineStyle,
}

/// An answer of this device's, in words and how it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenAnswer {
    pub label: String,
    pub outgoing: OutgoingView,
}

impl GivenAnswer {
    /// `answer` with its `label`; `None` before this device gave one.
    pub(crate) fn of(
        label: Option<String>,
        answer: Option<&skywave_replica::Answer>,
    ) -> Option<GivenAnswer> {
        Some(GivenAnswer {
            label: label?,
            outgoing: OutgoingView::of(&answer?.outgoing),
        })
    }
}

impl ApprovalAsk {
    /// `prompt` in words, beside `item`, the timeline's item of its call where
    /// the view shows it. Rules and commands are offered only while this
    /// device may answer. Tools, summaries and rules are the server's text.
    pub fn of(prompt: &ApprovalPrompt, item: Option<&TimelineItem>) -> ApprovalAsk {
        // What an approval with no call in view stands for.
        let standalone = Entry::Approval {
            id: prompt.id,
            tool: prompt.tool.clone(),
            summary: prompt.summary.clone(),
            input: prompt.input.clone(),
            status: ApprovalStatus::Pending,
            answer: None,
        };
        let (tool, title, detail, sections) = match item.and_then(tool) {
            Some(call) => (
                &call.name,
                &call.title,
                call.detail.as_deref(),
                tool_sections(call),
            ),
            None => (&prompt.tool, &prompt.summary, None, sections(&standalone)),
        };
        let shown = sections.iter().find(|section| !section.hidden);
        let input = sections
            .iter()
            .filter(|section| !section.asked)
            .find_map(Section::blob);
        let can_answer = unanswered(prompt);
        let offered = if can_answer {
            prompt.suggestions.as_slice()
        } else {
            &[]
        };
        ApprovalAsk {
            approval: prompt.id,
            from: prompt
                .from
                .as_deref()
                .map(|from| clean_line(&approval_origin(from, item.is_some()))),
            call: item.and_then(seq),
            tool: clean_line(tool),
            title: clean_line(title),
            detail: detail.map(clean_line),
            preview: shown.map(preview),
            input_label: input.filter(|_| shown.is_none()).map(full_input_label),
            asked_label: asked_note(&sections),
            lost: approval_lost(prompt, &sections),
            can_answer,
            rules: offered.iter().map(rule_text).collect(),
            always: AlwaysAllow::of(offered),
            commands: prompt
                .shell
                .as_deref()
                .filter(|_| can_answer)
                .map(skywave_safety::simple_commands)
                .unwrap_or_default(),
            answer: GivenAnswer::of(answer_label(prompt), prompt.answer.as_ref()),
        }
    }
}

fn preview(section: &Section) -> Preview {
    let all = content_lines(section.text);
    let lines: Vec<PreviewLine> = all
        .iter()
        .take(PREVIEW_LINES)
        .map(|line| {
            let text = clean_line(line);
            PreviewLine {
                style: line_style(section, &text),
                text,
            }
        })
        .collect();
    Preview {
        format: section.format,
        numbered: section.numbered,
        note: more_note(section, all.len(), lines.len()),
        lines,
        blob: section.blob().map(BlobFacts::of),
    }
}

/// The tool call `item` is, if it is one.
fn tool(item: &TimelineItem) -> Option<&ToolView> {
    let TimelineItem::Logged {
        entry: Entry::Tool(tool),
        ..
    } = item
    else {
        return None;
    };
    Some(tool)
}

/// The timeline's item `item` is logged as, if it is.
pub(crate) fn seq(item: &TimelineItem) -> Option<Seq> {
    match item {
        TimelineItem::Logged { seq, .. } => Some(*seq),
        TimelineItem::Pending { .. } | TimelineItem::Change { .. } => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_present::sections::INPUT_LOST;
    use skywave_replica::{
        Answer, BlobId, BlobState, BlobView, BodyView, CallId, ContextId, Decision, FailReason,
        FullView, Outgoing, RuleScope, RuleSuggestion, ToolApproval, ToolKind, ToolOutcome,
    };

    use super::*;

    fn asks(tool: &str, summary: &str) -> ApprovalPrompt {
        ApprovalPrompt {
            id: ApprovalId::new(),
            call: None,
            from: None,
            tool: tool.into(),
            summary: summary.into(),
            input: None,
            suggestions: Vec::new(),
            shell: None,
            answer: None,
        }
    }

    /// An input the server kept, 2 KiB of it.
    fn kept() -> FullView {
        FullView::Blob(BlobView {
            id: BlobId::new(),
            state: BlobState::NotDownloaded { size: 2048 },
            change: None,
            pending: None,
        })
    }

    /// The running call `prompt` waits on.
    fn call_of(prompt: &ApprovalPrompt, kind: ToolKind) -> ToolView {
        ToolView {
            call: CallId::new(),
            name: prompt.tool.clone(),
            kind,
            title: prompt.summary.clone(),
            detail: None,
            body: None,
            input: None,
            approval: None,
            safety_check: None,
            safety_feedback: None,
            shell: None,
            outcome: ToolOutcome::Running {
                since: chrono::Utc::now(),
            },
            subagent: None,
        }
    }

    fn logged(call: ToolView) -> TimelineItem {
        TimelineItem::Logged {
            parent: None,
            seq: Seq(1),
            at: chrono::Utc::now(),
            context: ContextId::new(),
            entry: Entry::Tool(Box::new(call)),
        }
    }

    fn rule(label: &str, scope: RuleScope) -> RuleSuggestion {
        RuleSuggestion {
            label: label.into(),
            scope,
        }
    }

    #[test]
    fn an_approval_whose_input_was_lost_says_so_up_front() {
        let mut prompt = asks("write", "a.txt");
        prompt.input = Some(FullView::Lost);
        let ask = ApprovalAsk::of(&prompt, None);
        assert_eq!(ask.lost, Some(INPUT_LOST));
        assert_eq!(ask.input_label, None, "no blob to offer");

        // Control: a kept input is offered and nothing is said.
        prompt.input = Some(kept());
        let ask = ApprovalAsk::of(&prompt, None);
        assert_eq!(ask.lost, None);
        assert_eq!(ask.input_label.as_deref(), Some("full input 2.0 KiB"));
    }

    #[test]
    fn approving_always_names_the_one_rule_or_that_there_are_several() {
        let label = |suggestions| {
            let mut prompt = asks("Bash", "git push");
            prompt.suggestions = suggestions;
            ApprovalAsk::of(&prompt, None).always
        };
        let Some(AlwaysAllow::One { label: one }) =
            label(vec![rule("Bash(git push:*)", RuleScope::Project)])
        else {
            panic!("one rule approves with it");
        };
        assert!(one.starts_with("Always allow Bash(git push:*) ("), "{one}");
        let several = label(vec![
            rule("Bash(git push:*)", RuleScope::Project),
            rule("Bash(*)", RuleScope::Session),
        ]);
        let pick = AlwaysAllow::Pick {
            label: "Always allow…".into(),
        };
        assert_eq!(several, Some(pick));
        assert_eq!(label(Vec::new()), None);
    }

    /// Rules and commands are offered while this device may answer: before
    /// it did, and again after a refusal that leaves the approval open; not
    /// while its answer stands.
    #[test]
    fn rules_and_commands_are_offered_only_while_it_may_be_answered() {
        let mut prompt = asks("Bash", "$ git status");
        prompt.suggestions = vec![rule("Bash(git:*)", RuleScope::Project)];
        prompt.shell = Some("git status".into());
        let answered = |retryable| Answer {
            decision: Decision::Approve,
            rule: None,
            outgoing: Outgoing::Failed(FailReason::Undeliverable),
            delivery: None,
            retryable,
        };
        let offers = |prompt: &ApprovalPrompt| {
            let ask = ApprovalAsk::of(prompt, None);
            (
                ask.can_answer,
                ask.rules.len(),
                ask.commands.len(),
                ask.always.is_some(),
            )
        };
        assert_eq!(offers(&prompt), (true, 1, 1, true), "not answered");
        prompt.answer = Some(answered(true));
        assert_eq!(offers(&prompt), (true, 1, 1, true), "open to another");
        prompt.answer = Some(answered(false));
        assert_eq!(offers(&prompt), (false, 0, 0, false), "answered");
    }

    /// The call shows, but the request's own input (other than the call's) is
    /// what was lost; and a call whose body was kept but whose input was lost
    /// warns too.
    #[test]
    fn an_approval_of_a_call_warns_of_its_own_lost_input() {
        let lost = |call_input: FullView, asked: Option<FullView>| {
            let mut prompt = asks("Edit", "src/lib.rs");
            let mut call = call_of(&prompt, ToolKind::FileEdit);
            call.body = Some(BodyView {
                format: BodyFormat::Diff,
                preview: "-a\n+b".into(),
                lines: 400,
                full: Some(kept()),
            });
            call.input = Some(call_input);
            prompt.call = Some(call.call);
            prompt.input = asked;
            let ask = ApprovalAsk::of(&prompt, Some(&logged(call)));
            assert_eq!(ask.call, Some(Seq(1)));
            assert!(ask.preview.is_some(), "the call shows");
            ask.lost
        };
        assert_eq!(lost(kept(), Some(FullView::Lost)), Some(INPUT_LOST));
        assert_eq!(lost(FullView::Lost, None), Some(INPUT_LOST));
        // Control: all kept, nothing said.
        assert_eq!(lost(kept(), Some(kept())), None);
    }

    #[test]
    fn an_approval_names_its_own_input_when_it_differs_from_the_calls() {
        let ask = |asked: Option<FullView>| {
            let mut prompt = asks("Bash", "$ make");
            let mut call = call_of(&prompt, ToolKind::Shell);
            call.approval = Some(ToolApproval {
                id: prompt.id,
                question: false,
                status: ApprovalStatus::Pending,
                answer: None,
                input: asked.clone(),
            });
            prompt.call = Some(call.call);
            prompt.input = asked;
            ApprovalAsk::of(&prompt, Some(&logged(call)))
        };
        let differs = ask(Some(kept()));
        assert_eq!(
            differs.asked_label.as_deref(),
            Some("approval input: differs from the call's · 2.0 KiB")
        );
        assert_eq!(differs.input_label, None, "not the call's own whole input");
        // Control: nothing asked beyond the call, nothing named.
        assert_eq!(ask(None).asked_label, None);
    }

    #[test]
    fn a_subagents_approval_says_whose_it_is_and_offers_its_commands() {
        let mut prompt = asks("Bash", "$ git status");
        prompt.from = Some("Explore sync".into());
        prompt.shell = Some("git status".into());
        let ask = ApprovalAsk::of(&prompt, None);
        assert_eq!(
            ask.from.as_deref(),
            Some("from subagent: Explore sync · open it to see the call")
        );
        assert_eq!(ask.commands, [["git", "status"]]);

        // In the subagent's own view the call shows.
        let call = call_of(&prompt, ToolKind::Shell);
        let ask = ApprovalAsk::of(&prompt, Some(&logged(call)));
        assert_eq!(ask.from.as_deref(), Some("from subagent: Explore sync"));

        // Control: an approval of no shell command offers none.
        prompt.shell = None;
        assert_eq!(
            ApprovalAsk::of(&prompt, None).commands,
            Vec::<Vec<String>>::new()
        );
    }
}

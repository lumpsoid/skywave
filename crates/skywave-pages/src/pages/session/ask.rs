//! What the agent waits on the user for, an approval or a question, in the
//! words the Now strip shows, and what the user has picked for a question.

use skywave_present::approval::{answer_label, full_input_label, rule_text};
use skywave_present::format::approval_origin;
use skywave_present::policy::{question_unanswered, unanswered};
use skywave_present::question::{QuestionDraft, reply_label};
use skywave_present::sections::{
    LineStyle, Section, approval_lost, asked_note, content_lines, line_style, more_note, sections,
    tool_sections,
};
use skywave_present::text::{clean, clean_line};
use skywave_replica::{
    ApprovalId, ApprovalPrompt, ApprovalStatus, BodyFormat, Entry, Question, QuestionAnswer,
    QuestionPrompt, Seq, SessionAskView, TimelineItem, ToolView,
};

use crate::pieces::{BlobFacts, OutgoingView};

/// Most lines of what a call will do that an approval shows.
const PREVIEW_LINES: usize = 10;

/// What the agent waits on the user for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Approval(Box<ApprovalAsk>),
    Question(Box<QuestionAsk>),
}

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
    /// What approves always: `Always allow <rule> (<scope>)`, or `Always allow…`
    /// with several to pick from; `None` without `rules`.
    pub always_label: Option<String>,
    /// The simple commands of a shell call, each to trust from its first word on
    /// (D61); empty unless `can_answer`.
    pub commands: Vec<Vec<String>>,
    pub answer: Option<GivenAnswer>,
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

/// Questions to answer together, or to decline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionAsk {
    pub question: ApprovalId,
    /// `from subagent: Explore`; `None` for the main agent's.
    pub from: Option<String>,
    /// The timeline's item of the call that asks, where the view shows it.
    pub call: Option<Seq>,
    /// At least one.
    pub parts: Vec<QuestionPart>,
    /// One question that takes one option: picking it answers.
    pub one_tap: bool,
    /// This device may answer (again).
    pub can_answer: bool,
    /// Every question has an answer, so they can be sent.
    pub can_send: bool,
    pub answer: Option<GivenAnswer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionPart {
    /// Short, one line; may be empty.
    pub header: String,
    pub text: String,
    pub options: Vec<QuestionChoice>,
    /// Any number of options, and words of the user's own besides; otherwise one
    /// of either.
    pub multi_select: bool,
    pub own: OwnAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionChoice {
    pub label: String,
    /// May be empty.
    pub description: String,
    /// Several lines shown as written, such as a mockup.
    pub preview: Option<String>,
    pub picked: bool,
}

/// The field for an answer in the user's own words. It is the user's until `rev`
/// changes: picking an option where only one answer goes empties it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnAnswer {
    pub text: String,
    pub rev: u32,
}

/// An answer of this device's, in words and how it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenAnswer {
    pub label: String,
    pub outgoing: OutgoingView,
}

/// What the user has picked and written so far for one question.
#[derive(Debug)]
pub(super) struct Picks {
    draft: QuestionDraft,
    /// Of each part's own answer ([`OwnAnswer::rev`]).
    revs: Vec<u32>,
}

impl Picks {
    pub(super) fn new(prompt: &QuestionPrompt) -> Picks {
        Picks {
            draft: QuestionDraft::new(prompt),
            revs: vec![0; prompt.questions.len()],
        }
    }

    pub(super) fn are_for(&self, question: ApprovalId) -> bool {
        self.draft.id() == question
    }

    /// Picks `option` of question `part`, or takes the pick back, as `on` says.
    /// One already so, or not offered, changes nothing; nor does taking back the
    /// pick of a question that takes one.
    pub(super) fn pick(&mut self, questions: &[Question], part: usize, option: usize, on: bool) {
        let single = questions.get(part).is_some_and(|q| !q.multi_select);
        if picked(self.draft.answer(part), option) == on || (single && !on) {
            return;
        }
        let wrote = self.has_words(part);
        self.draft.toggle(questions, part, option);
        if wrote
            && !self.has_words(part)
            && let Some(rev) = self.revs.get_mut(part)
        {
            *rev += 1;
        }
    }

    /// Takes `text` as the user's own answer to question `part`. One written in
    /// a field emptied since (`rev`) changes nothing.
    pub(super) fn write(&mut self, questions: &[Question], part: usize, rev: u32, text: &str) {
        if self.revs.get(part) == Some(&rev) {
            self.draft.write(questions, part, text);
        }
    }

    /// The answers to send, once every question has one.
    pub(super) fn answers(&self, questions: &[Question]) -> Option<Vec<QuestionAnswer>> {
        self.draft.answers(questions)
    }

    fn has_words(&self, part: usize) -> bool {
        self.draft.answer(part).is_some_and(|a| a.other.is_some())
    }
}

fn picked(answer: Option<&QuestionAnswer>, option: usize) -> bool {
    answer.is_some_and(|a| a.picked.iter().any(|&at| usize::from(at) == option))
}

/// One question that takes one option.
pub(super) fn one_tap(questions: &[Question]) -> bool {
    matches!(questions, [question] if !question.multi_select)
}

/// The answer that picks `option` alone of a question that [`one_tap`] answers;
/// `None` for one not offered.
pub(super) fn tapped(prompt: &QuestionPrompt, option: usize) -> Option<Vec<QuestionAnswer>> {
    let mut picks = Picks::new(prompt);
    picks.pick(&prompt.questions, 0, option, true);
    picks.answers(&prompt.questions)
}

/// `view` in words, with the `picks` made for it, if any.
pub(super) fn ask(view: &SessionAskView, picks: Option<&Picks>) -> Ask {
    match view {
        SessionAskView::Approval { prompt, item } => {
            Ask::Approval(Box::new(approval(prompt, item.as_ref())))
        }
        SessionAskView::Question { prompt, item } => {
            let picks = picks.filter(|picks| picks.are_for(prompt.id));
            Ask::Question(Box::new(question(prompt, item.as_ref(), picks)))
        }
    }
}

/// Tools, summaries and rules are the server's text.
pub(super) fn approval(prompt: &ApprovalPrompt, item: Option<&TimelineItem>) -> ApprovalAsk {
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
        always_label: match offered {
            [] => None,
            [rule] => Some(format!("Always allow {}", rule_text(rule))),
            _ => Some("Always allow…".to_owned()),
        },
        commands: prompt
            .shell
            .as_deref()
            .filter(|_| can_answer)
            .map(skywave_safety::simple_commands)
            .unwrap_or_default(),
        answer: given(answer_label(prompt), prompt.answer.as_ref()),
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

/// Questions and options are the agent's text.
fn question(
    prompt: &QuestionPrompt,
    item: Option<&TimelineItem>,
    picks: Option<&Picks>,
) -> QuestionAsk {
    let can_answer = question_unanswered(prompt);
    let part = |(at, question): (usize, &Question)| {
        let answer = picks.and_then(|picks| picks.draft.answer(at));
        QuestionPart {
            header: clean_line(&question.header),
            text: clean(&question.text),
            options: question
                .options
                .iter()
                .enumerate()
                .map(|(option, choice)| QuestionChoice {
                    label: clean_line(&choice.label),
                    description: clean(&choice.description),
                    preview: choice.preview.as_deref().map(clean),
                    picked: picked(answer, option),
                })
                .collect(),
            multi_select: question.multi_select,
            own: OwnAnswer {
                text: answer.and_then(|a| a.other.clone()).unwrap_or_default(),
                rev: picks
                    .and_then(|picks| picks.revs.get(at).copied())
                    .unwrap_or_default(),
            },
        }
    };
    QuestionAsk {
        question: prompt.id,
        from: prompt
            .from
            .as_deref()
            .map(|from| clean_line(&format!("from subagent: {from}"))),
        call: item.and_then(seq),
        parts: prompt.questions.iter().enumerate().map(part).collect(),
        one_tap: one_tap(&prompt.questions),
        can_answer,
        can_send: can_answer
            && picks.is_some_and(|picks| picks.answers(&prompt.questions).is_some()),
        answer: given(reply_label(prompt), prompt.answer.as_ref()),
    }
}

fn given(label: Option<String>, answer: Option<&skywave_replica::Answer>) -> Option<GivenAnswer> {
    Some(GivenAnswer {
        label: label?,
        outgoing: OutgoingView::of(&answer?.outgoing),
    })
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

fn seq(item: &TimelineItem) -> Option<Seq> {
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
        BlobId, BlobState, BlobView, BodyView, CallId, ContextId, FullView, QuestionOption,
        RuleScope, RuleSuggestion, ToolApproval, ToolKind, ToolOutcome,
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

    #[test]
    fn an_approval_whose_input_was_lost_says_so_up_front() {
        let mut prompt = asks("write", "a.txt");
        prompt.input = Some(FullView::Lost);
        let ask = approval(&prompt, None);
        assert_eq!(ask.lost, Some(INPUT_LOST));
        assert_eq!(ask.input_label, None, "no blob to offer");

        // Control: a kept input is offered and nothing is said.
        prompt.input = Some(kept());
        let ask = approval(&prompt, None);
        assert_eq!(ask.lost, None);
        assert_eq!(ask.input_label.as_deref(), Some("full input 2.0 KiB"));
    }

    #[test]
    fn approving_always_names_the_one_rule_or_that_there_are_several() {
        let rule = |label: &str, scope| RuleSuggestion {
            label: label.into(),
            scope,
        };
        let label = |suggestions| {
            let mut prompt = asks("Bash", "git push");
            prompt.suggestions = suggestions;
            approval(&prompt, None).always_label
        };
        let one = label(vec![rule("Bash(git push:*)", RuleScope::Project)]).unwrap();
        assert!(one.starts_with("Always allow Bash(git push:*) ("), "{one}");
        let several = label(vec![
            rule("Bash(git push:*)", RuleScope::Project),
            rule("Bash(*)", RuleScope::Session),
        ]);
        assert_eq!(several.as_deref(), Some("Always allow…"));
        assert_eq!(label(Vec::new()), None);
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
            let ask = approval(&prompt, Some(&logged(call)));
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
            approval(&prompt, Some(&logged(call)))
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
        let ask = approval(&prompt, None);
        assert_eq!(
            ask.from.as_deref(),
            Some("from subagent: Explore sync · open it to see the call")
        );
        assert_eq!(ask.commands, [["git", "status"]]);

        // In the subagent's own view the call shows.
        let call = call_of(&prompt, ToolKind::Shell);
        let ask = approval(&prompt, Some(&logged(call)));
        assert_eq!(ask.from.as_deref(), Some("from subagent: Explore sync"));

        // Control: an approval of no shell command offers none.
        prompt.shell = None;
        assert_eq!(approval(&prompt, None).commands, Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_question_shows_its_options_as_asked() {
        let option = |label: &str, preview: Option<&str>| QuestionOption {
            label: label.into(),
            description: format!("{label} bread"),
            preview: preview.map(str::to_owned),
        };
        let prompt = QuestionPrompt {
            id: ApprovalId::new(),
            call: None,
            from: Some("Explore".into()),
            questions: vec![Question {
                header: "Bread".into(),
                text: "Which bread?".into(),
                options: vec![option("Rye", None), option("Spelt", Some("| LOAF |"))],
                multi_select: false,
            }],
            answer: None,
            answers: Vec::new(),
        };
        let ask = question(&prompt, None, None);
        assert_eq!(ask.from.as_deref(), Some("from subagent: Explore"));
        assert_eq!((ask.call, ask.answer), (None, None));
        let part = &ask.parts[0];
        assert_eq!((&*part.header, &*part.text), ("Bread", "Which bread?"));
        let choice = |label: &str, preview: Option<&str>| QuestionChoice {
            label: label.into(),
            description: format!("{label} bread"),
            preview: preview.map(str::to_owned),
            picked: false,
        };
        assert_eq!(
            part.options,
            [choice("Rye", None), choice("Spelt", Some("| LOAF |"))]
        );
    }
}

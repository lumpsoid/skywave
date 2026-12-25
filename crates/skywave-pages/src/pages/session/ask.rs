//! What the agent waits on the user for, an approval or a question, in the
//! words the Now strip shows, and what the user has picked for a question.

use skywave_present::policy::question_unanswered;
use skywave_present::question::{QuestionDraft, reply_label};
use skywave_present::text::{clean, clean_line};
use skywave_replica::{
    ApprovalId, Question, QuestionAnswer, QuestionPrompt, Seq, SessionAskView, TimelineItem,
};

use crate::pieces::{ApprovalAsk, GivenAnswer, seq};

/// What the agent waits on the user for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Approval(Box<ApprovalAsk>),
    Question(Box<QuestionAsk>),
}

/// Questions to answer together, or to decline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionAsk {
    pub question: ApprovalId,
    /// `from subagent: Explore`; `None` for the main agent's.
    pub from: Option<String>,
    /// The timeline's item of the call that asks, where the view shows it.
    pub call: Option<Seq>,
    /// What heads the questions: the text of the one asked, else `Questions`.
    pub title: String,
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
    /// `text` shows with the part: the title does not say it already.
    pub show_text: bool,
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
            Ask::Approval(Box::new(ApprovalAsk::of(prompt, item.as_ref())))
        }
        SessionAskView::Question { prompt, item } => {
            let picks = picks.filter(|picks| picks.are_for(prompt.id));
            Ask::Question(Box::new(question(prompt, item.as_ref(), picks)))
        }
    }
}

/// Questions and options are the agent's text.
fn question(
    prompt: &QuestionPrompt,
    item: Option<&TimelineItem>,
    picks: Option<&Picks>,
) -> QuestionAsk {
    let can_answer = question_unanswered(prompt);
    let one = prompt.questions.len() == 1;
    let part = |(at, question): (usize, &Question)| {
        let answer = picks.and_then(|picks| picks.draft.answer(at));
        QuestionPart {
            header: clean_line(&question.header),
            text: clean(&question.text),
            show_text: !one,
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
        title: match prompt.questions.as_slice() {
            [question] => clean(&question.text),
            _ => "Questions".to_owned(),
        },
        parts: prompt.questions.iter().enumerate().map(part).collect(),
        one_tap: one_tap(&prompt.questions),
        can_answer,
        can_send: can_answer
            && picks.is_some_and(|picks| picks.answers(&prompt.questions).is_some()),
        answer: GivenAnswer::of(reply_label(prompt), prompt.answer.as_ref()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::QuestionOption;

    use super::*;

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
        assert_eq!(ask.title, "Which bread?");
        assert!(!part.show_text, "the title says it");
    }

    #[test]
    fn several_questions_are_headed_questions_and_each_shows_its_text() {
        let asked = |text: &str| Question {
            header: String::new(),
            text: text.into(),
            options: Vec::new(),
            multi_select: true,
        };
        let prompt = QuestionPrompt {
            id: ApprovalId::new(),
            call: None,
            from: None,
            questions: vec![asked("Which bread?"), asked("Which cheese?")],
            answer: None,
            answers: Vec::new(),
        };
        let ask = question(&prompt, None, None);
        assert_eq!(ask.title, "Questions");
        assert!(ask.parts.iter().all(|part| part.show_text));
    }
}

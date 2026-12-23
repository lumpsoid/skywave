//! The approvals page: every approval this device can answer, from every
//! session, oldest first, answered in place (D63). A question is listed, and
//! answered in its session.

use skywave_present::approval::{always_label, answer_label, full_input_label, rule_text};
use skywave_present::format::approval_origin;
use skywave_present::sections::approval_lost;
use skywave_present::text::clean_line;
use skywave_replica::{
    Action, ApprovalId, ApprovalPrompt, Asks, Core, Decision, FullView, Outgoing, SessionId,
    WaitingApproval,
};

/// Most lines of what a call will do that a prompt shows.
const PREVIEW_LINES: usize = 10;

/// What the page shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalsScreen {
    /// Oldest first; empty when nothing waits for the user.
    pub items: Vec<Item>,
}

/// One approval or question, and the session that waits on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub session: SessionId,
    pub session_title: String,
    pub approval: ApprovalId,
    pub ask: Ask,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Answered here.
    Here(Box<Prompt>),
    /// Answered in its session, as `note` says.
    InSession { note: &'static str },
}

/// A tool call to approve or deny.
#[derive(Debug, Clone, PartialEq)]
pub struct Prompt {
    /// `from subagent: Explore · open it to see the call`; `None` for the main
    /// agent's.
    pub from: Option<String>,
    pub tool: String,
    pub title: String,
    /// The rest of what the call will do, a few lines of it.
    pub preview: Vec<String>,
    /// What `preview` leaves out: `… +12 lines`.
    pub preview_note: Option<String>,
    /// The whole input's name, when there is no preview.
    pub input_label: Option<String>,
    /// The server could not keep some of what the user decides on.
    pub lost: Option<&'static str>,
    /// The lasting rules to approve with, by index.
    pub rules: Vec<String>,
    /// What approving always would grant.
    pub always_label: Option<String>,
    /// The simple commands of a shell call, each to trust from its first word
    /// on (D61).
    pub commands: Vec<Vec<String>>,
    /// This device's answer, refused in a way that leaves it open to another.
    pub answer: Option<GivenAnswer>,
}

/// An answer of this device's, in words and how it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct GivenAnswer {
    pub label: String,
    pub outgoing: Outgoing,
}

/// Why an answer was not given.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApprovalsPageError {
    #[error("Your answer to “{session}” could not be saved on this device. Answer it again.")]
    NotSaved { session: String },
}

/// The shared modules an approvals operation uses, lent for one call.
#[derive(Clone, Copy)]
pub struct ApprovalsModules<'a> {
    pub core: &'a Core,
}

/// The approvals page.
#[derive(Debug, Default)]
pub struct ApprovalsPage {
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open {
        /// The `Open` that showed the page; only its own `Close` ends it.
        visit: u32,
        /// The last screen given.
        shown: ApprovalsScreen,
    },
}

/// The screen, or why the intent failed; `None` while the page is closed.
pub type Answer = Result<Option<ApprovalsScreen>, ApprovalsPageError>;

impl ApprovalsPage {
    /// Opens the page for `visit`.
    pub fn open(&mut self, visit: u32, modules: ApprovalsModules<'_>) -> ApprovalsScreen {
        let shown = look(modules);
        self.state = State::Open {
            visit,
            shown: shown.clone(),
        };
        shown
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open { visit: open, .. } if *open == visit) {
            self.state = State::Closed;
        }
    }

    /// Queues the answer to `approval`, stored before this returns; `rule`
    /// grants that offered rule with an approval. One no longer waiting (a
    /// second tap, another device's answer), a question approved or a rule not
    /// offered changes nothing.
    pub fn resolve(
        &mut self,
        approval: ApprovalId,
        decision: Decision,
        rule: Option<u8>,
        modules: ApprovalsModules<'_>,
    ) -> Answer {
        self.run(approval, modules, |_, prompt| {
            let offered = rule.is_none_or(|rule| {
                decision == Decision::Approve && usize::from(rule) < prompt.rules.len()
            });
            let answer = Action::ResolveApproval {
                id: approval,
                decision,
                rule,
            };
            if offered { vec![answer] } else { Vec::new() }
        })
    }

    /// Queues the trust in each of `rules`, then the approval, which a rule
    /// alone would leave waiting. Each rule is the first words of a command
    /// `approval` offers; if one is not, or there is none, nothing changes, as
    /// for an approval no longer waiting.
    pub fn trust_and_approve(
        &mut self,
        approval: ApprovalId,
        rules: Vec<Vec<String>>,
        modules: ApprovalsModules<'_>,
    ) -> Answer {
        self.run(approval, modules, |session_id, prompt| {
            let offered = |rule: &Vec<String>| {
                !rule.is_empty() && prompt.commands.iter().any(|words| words.starts_with(rule))
            };
            if rules.is_empty() || !rules.iter().all(offered) {
                return Vec::new();
            }
            let trust = rules.into_iter().map(|words| Action::SetSafetyRule {
                session_id,
                words,
                on: true,
            });
            let approve = Action::ResolveApproval {
                id: approval,
                decision: Decision::Approve,
                rule: None,
            };
            trust.chain([approve]).collect()
        })
    }

    /// The screen after the replica changed; `None` while closed, and when it
    /// is the one already shown.
    pub fn synced(&mut self, modules: ApprovalsModules<'_>) -> Option<ApprovalsScreen> {
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        let next = look(modules);
        (*shown != next).then(|| {
            shown.clone_from(&next);
            next
        })
    }

    /// Dispatches what `actions` makes of the prompt of `approval`, if it still
    /// waits here, and shows what follows.
    fn run(
        &mut self,
        approval: ApprovalId,
        modules: ApprovalsModules<'_>,
        actions: impl FnOnce(SessionId, &Prompt) -> Vec<Action>,
    ) -> Answer {
        let State::Open { shown, .. } = &mut self.state else {
            return Ok(None);
        };
        // As it waits now: another device may have answered since.
        let items = look(modules).items;
        if let Some((item, prompt)) = items.iter().find_map(|item| match &item.ask {
            Ask::Here(prompt) if item.approval == approval => Some((item, prompt)),
            _ => None,
        }) {
            for action in actions(item.session, prompt) {
                modules.core.dispatch(action).map_err(|error| {
                    tracing::warn!(approval = %approval.0, %error, "approval not answered");
                    ApprovalsPageError::NotSaved {
                        session: item.session_title.clone(),
                    }
                })?;
            }
        }
        *shown = look(modules);
        Ok(Some(shown.clone()))
    }
}

fn look(modules: ApprovalsModules<'_>) -> ApprovalsScreen {
    ApprovalsScreen {
        items: modules.core.approvals().items.iter().map(item).collect(),
    }
}

fn item(waiting: &WaitingApproval) -> Item {
    Item {
        session: waiting.session_id,
        session_title: clean_line(&waiting.session_title),
        approval: waiting.id,
        ask: match &waiting.asks {
            Asks::Approval(asked) => Ask::Here(Box::new(prompt(asked))),
            Asks::Question => Ask::InSession {
                note: "a question · answer it in its session",
            },
            Asks::Unknown => Ask::InSession {
                note: "open its session to see it",
            },
        },
    }
}

/// Tools, summaries and rules are the server's text.
fn prompt(asked: &ApprovalPrompt) -> Prompt {
    let rest: Vec<&str> = asked.summary.lines().skip(1).collect();
    let more = rest.len().saturating_sub(PREVIEW_LINES);
    Prompt {
        from: asked
            .from
            .as_deref()
            .map(|from| clean_line(&approval_origin(from, false))),
        tool: clean_line(&asked.tool),
        title: clean_line(&asked.summary),
        input_label: match &asked.input {
            Some(FullView::Blob(blob)) if rest.is_empty() => Some(full_input_label(blob)),
            _ => None,
        },
        preview: rest
            .into_iter()
            .take(PREVIEW_LINES)
            .map(clean_line)
            .collect(),
        preview_note: (more > 0)
            .then(|| format!("… +{more} {}", if more == 1 { "line" } else { "lines" })),
        lost: approval_lost(asked, &[]),
        rules: asked.suggestions.iter().map(rule_text).collect(),
        always_label: always_label(&asked.suggestions),
        commands: asked
            .shell
            .as_deref()
            .map(skywave_safety::simple_commands)
            .unwrap_or_default(),
        answer: asked.answer.as_ref().and_then(|answer| {
            Some(GivenAnswer {
                label: answer_label(asked)?,
                outgoing: answer.outgoing,
            })
        }),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

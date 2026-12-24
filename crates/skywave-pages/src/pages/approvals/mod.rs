//! The approvals page: every approval this device can answer, from every
//! session, oldest first, answered in place (D63). A question is listed, and
//! answered in its session.

use skywave_present::approval::{resolution, trust_and_approve};
use skywave_present::text::clean_line;
use skywave_replica::{Action, ApprovalId, Asks, Core, Decision, SessionId, WaitingApproval};

use crate::pieces::{ApprovalAsk, LinkNotOpened};

/// What the page shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalsScreen {
    /// Oldest first; empty when nothing waits for the user.
    pub items: Vec<Item>,
    /// What the page says when `items` is empty; `None` otherwise.
    pub empty_label: Option<&'static str>,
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
    /// Answered here, as the session page's Now strip would show it.
    Here(Box<ApprovalAsk>),
    /// Answered in its session, as `note` says.
    InSession { note: &'static str },
}

/// Why an answer was not given.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApprovalsPageError {
    #[error("Your answer to “{session}” could not be saved on this device. Answer it again.")]
    NotSaved { session: String },
    #[error(transparent)]
    LinkNotOpened(#[from] LinkNotOpened),
}

/// The shared modules an approvals operation writes, lent for one call.
pub struct ApprovalsModules<'a> {
    pub core: &'a mut Core,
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
    pub fn open(&mut self, visit: u32, core: &Core) -> ApprovalsScreen {
        let shown = look(core);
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
    /// grants that offered rule with an approval. One no longer waiting or
    /// answered here already (a second tap, another device's answer), a question approved or a rule not
    /// offered changes nothing.
    pub fn resolve(
        &mut self,
        approval: ApprovalId,
        decision: Decision,
        rule: Option<u8>,
        modules: ApprovalsModules<'_>,
    ) -> Answer {
        self.run(approval, modules, |_, prompt| {
            resolution(approval, decision, rule, prompt.rules.len())
        })
    }

    /// Queues the trust in each of `rules` and the approval, which a rule
    /// alone would leave waiting, in one write: a refused one stores none.
    /// Each rule is the first words of a command
    /// `approval` offers; if one is not, or there is none, nothing changes, as
    /// for an approval no longer waiting.
    pub fn trust_and_approve(
        &mut self,
        approval: ApprovalId,
        rules: Vec<Vec<String>>,
        modules: ApprovalsModules<'_>,
    ) -> Answer {
        self.run(approval, modules, |session_id, prompt| {
            trust_and_approve(session_id, approval, &prompt.commands, rules)
        })
    }

    /// The head could not open a link in a prompt, for the system's
    /// `reason` (`None`: no app opens it): answers with why. Changes
    /// nothing; `None` while closed.
    pub fn link_not_opened(&self, reason: Option<String>) -> Answer {
        match self.state {
            State::Open { .. } => Err(LinkNotOpened::of(reason).into()),
            State::Closed => Ok(None),
        }
    }

    /// The screen after the replica changed; `None` while closed, and when it
    /// is the one already shown.
    pub fn synced(&mut self, core: &Core) -> Option<ApprovalsScreen> {
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        let next = look(core);
        (*shown != next).then(|| {
            shown.clone_from(&next);
            next
        })
    }

    /// Dispatches what `action` makes of the prompt of `approval`, if it still
    /// waits here, and shows what follows.
    fn run(
        &mut self,
        approval: ApprovalId,
        modules: ApprovalsModules<'_>,
        action: impl FnOnce(SessionId, &ApprovalAsk) -> Option<Action>,
    ) -> Answer {
        let State::Open { shown, .. } = &mut self.state else {
            return Ok(None);
        };
        // As it waits now: another device may have answered since.
        let items = look(modules.core).items;
        let waiting = items.iter().find_map(|item| match &item.ask {
            Ask::Here(prompt) if item.approval == approval && prompt.can_answer => {
                Some((item, prompt))
            }
            Ask::Here(_) | Ask::InSession { .. } => None,
        });
        let answer = waiting.and_then(|(item, prompt)| Some((item, action(item.session, prompt)?)));
        if let Some((item, action)) = answer {
            modules.core.dispatch(action).map_err(|error| {
                tracing::warn!(approval = %approval.0, %error, "approval not answered");
                ApprovalsPageError::NotSaved {
                    session: item.session_title.clone(),
                }
            })?;
        }
        *shown = look(modules.core);
        Ok(Some(shown.clone()))
    }
}

fn look(core: &Core) -> ApprovalsScreen {
    let items: Vec<Item> = core.approvals().items.iter().map(item).collect();
    ApprovalsScreen {
        empty_label: items.is_empty().then_some("Nothing waits for you"),
        items,
    }
}

fn item(waiting: &WaitingApproval) -> Item {
    Item {
        session: waiting.session_id,
        session_title: clean_line(&waiting.session_title),
        approval: waiting.id,
        ask: match &waiting.asks {
            Asks::Approval(asked) => Ask::Here(Box::new(ApprovalAsk::of(asked, None))),
            Asks::Question => Ask::InSession {
                note: "a question · answer it in its session",
            },
            Asks::Unknown => Ask::InSession {
                note: "open its session to see it",
            },
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

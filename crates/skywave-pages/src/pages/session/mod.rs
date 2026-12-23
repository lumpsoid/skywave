//! The session page. So far how the session's agent is set, with the switches
//! of it; the rest of the page is still the head's.

mod settings;

use skywave_replica::{Action, AgentView, Core, Effort, PermissionMode, SessionId};

pub use settings::{AgentSettings, EffortOption, ModeOption, ModelOption, SafetyCheck};
use settings::{agent_settings, safety_check, switches_effort, switches_mode, switches_model};

/// What the page shows of its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionScreen {
    pub session: SessionId,
    pub agent: AgentSettings,
    pub safety_check: SafetyCheck,
}

/// Why an intent was not carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SessionPageError {
    #[error("The switch could not be saved on this device. Make it again.")]
    NotSaved,
}

/// The shared modules a session operation uses, lent for one call.
#[derive(Clone, Copy)]
pub struct SessionModules<'a> {
    pub core: &'a Core,
}

/// The session page. A session and its subagents' views share it: the one on
/// top opens it.
#[derive(Debug, Default)]
pub struct SessionPage {
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open {
        /// The `Open` that showed the page; only its own `Close` ends it.
        visit: u32,
        session: SessionId,
        /// The last screen given; `None` while the replica does not hold the
        /// session.
        shown: Box<Option<SessionScreen>>,
    },
}

/// The screen, or why the intent failed; `None` while the page is closed or
/// the replica does not hold its session.
pub type Answer = Result<Option<SessionScreen>, SessionPageError>;

impl SessionPage {
    /// Opens the page for `visit` on `session`, in place of the session it was
    /// open on. `None` while the replica does not hold `session`: the screen
    /// comes once it does.
    pub fn open(
        &mut self,
        visit: u32,
        session: SessionId,
        modules: SessionModules<'_>,
    ) -> Option<SessionScreen> {
        let shown = look(session, modules);
        self.state = State::Open {
            visit,
            session,
            shown: Box::new(shown.clone()),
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

    /// Queues the switch of `session`'s agent to `mode`, stored before this
    /// returns. The mode it runs in takes back a switch still waiting. One not
    /// offered, or already in effect or waited for (a second tap), changes
    /// nothing, as for a session the page is not open on.
    pub fn set_mode(
        &mut self,
        session: SessionId,
        mode: PermissionMode,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.switch(session, modules, |agent| {
            switches_mode(agent, mode).then_some(Action::SetPermissionMode {
                session_id: session,
                mode,
            })
        })
    }

    /// As [`SessionPage::set_mode`], for the model: an offered one's id, or any
    /// name typed in, for the agent to settle. A blank name changes nothing.
    pub fn set_model(
        &mut self,
        session: SessionId,
        model: &str,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.switch(session, modules, |agent| {
            let model = skywave_proto::normalise_model(model)?;
            switches_model(agent, &model).then_some(Action::SetModel {
                session_id: session,
                model,
            })
        })
    }

    /// As [`SessionPage::set_mode`], for the effort.
    pub fn set_effort(
        &mut self,
        session: SessionId,
        effort: Effort,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.switch(session, modules, |agent| {
            switches_effort(agent, effort).then_some(Action::SetEffort {
                session_id: session,
                effort,
            })
        })
    }

    /// Queues the switch of `session`'s safety check, stored before this
    /// returns. One the check already is, or waits to be (a second tap),
    /// changes nothing, as for a session the page is not open on.
    pub fn set_safety_check(
        &mut self,
        session: SessionId,
        on: bool,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.run(session, modules, || {
            let settings = modules.core.session_settings(session)?;
            (safety_check(&settings).turn_on == on).then_some(Action::SetSafetyCheck {
                session_id: session,
                on,
            })
        })
    }

    /// The screen after the replica changed; `None` while closed, and when it
    /// is the one already shown.
    pub fn synced(&mut self, modules: SessionModules<'_>) -> Option<SessionScreen> {
        let State::Open { session, shown, .. } = &mut self.state else {
            return None;
        };
        let next = look(*session, modules);
        if **shown == next {
            return None;
        }
        **shown = next.clone();
        next
    }

    /// [`SessionPage::run`] with what `action` makes of the agent as it is set
    /// now.
    fn switch(
        &mut self,
        session: SessionId,
        modules: SessionModules<'_>,
        action: impl FnOnce(&AgentView) -> Option<Action>,
    ) -> Answer {
        self.run(session, modules, || {
            action(&modules.core.session_settings(session)?.agent)
        })
    }

    /// Dispatches `action`, if there is one and the page is open on `session`,
    /// and shows what follows.
    fn run(
        &mut self,
        session: SessionId,
        modules: SessionModules<'_>,
        action: impl FnOnce() -> Option<Action>,
    ) -> Answer {
        let State::Open {
            session: open,
            shown,
            ..
        } = &mut self.state
        else {
            return Ok(None);
        };
        if *open == session
            && let Some(action) = action()
        {
            modules.core.dispatch(action).map_err(|error| {
                tracing::warn!(session = %session.0, %error, "session setting not switched");
                SessionPageError::NotSaved
            })?;
        }
        **shown = look(*open, modules);
        Ok((**shown).clone())
    }
}

fn look(session: SessionId, modules: SessionModules<'_>) -> Option<SessionScreen> {
    let settings = modules.core.session_settings(session)?;
    Some(SessionScreen {
        session,
        agent: agent_settings(&settings.agent),
        safety_check: safety_check(&settings),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

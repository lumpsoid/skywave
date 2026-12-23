//! The session page. So far its header, the session panel, the Now strip and how
//! the session's agent is set, with what the user can do in each; the rest of the
//! page is still the head's.

mod frame;
mod now;
mod settings;

use skywave_present::text::clean_line;
use skywave_replica::{
    Action, AgentView, Core, Effort, PermissionMode, SessionFrameView, SessionId, TaskId,
};

pub use frame::{BackgroundWork, Frame, Loop, RenameNote, StopHeadings, Task};
use frame::{background_work, frame};
pub use now::{Background, Now, NowState, Offline, Step, Stop, StopTarget};
use now::{can_interrupt, now};
pub use settings::{AgentSettings, EffortOption, ModeOption, ModelOption, SafetyCheck};
use settings::{agent_settings, safety_check, switches_effort, switches_mode, switches_model};

/// What the page shows of its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionScreen {
    pub session: SessionId,
    pub frame: Frame,
    pub work: BackgroundWork,
    pub now: Now,
    pub agent: AgentSettings,
    pub safety_check: SafetyCheck,
}

/// Why an intent was not carried out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionPageError {
    #[error("The switch could not be saved on this device. Make it again.")]
    NotSaved,
    /// Quotes what the user typed, which the page no longer shows.
    #[error(
        "“{title}” keeps its name: this device could not save the new one, “{name}”. Rename it \
         again."
    )]
    NotRenamed { title: String, name: String },
    #[error("“{title}” was not archived: this device could not save the change. Try again.")]
    NotArchived { title: String },
    #[error("“{title}” stays archived: this device could not save the change. Try again.")]
    NotUnarchived { title: String },
    #[error("No session was started in {workdir}: this device could not save it. Try again.")]
    NotCreated { workdir: String },
    #[error("The agent was not stopped: this device could not save the stop. Try again.")]
    AgentNotStopped,
    #[error("“{task}” was not stopped: this device could not save the stop. Try again.")]
    TaskNotStopped { task: String },
    #[error("The turn was not stopped: this device could not save the stop. Try again.")]
    TurnNotStopped,
    #[error("The link was not retried: this device could not read its own data. Try again.")]
    LinkNotRetried,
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
            let action = Action::SetSafetyCheck {
                session_id: session,
                on,
            };
            (safety_check(&settings).turn_on == on).then_some((action, SessionPageError::NotSaved))
        })
    }

    /// Queues renaming `session` to `name`, stored before this returns; a blank
    /// one restores the default title. Changes nothing for a session the page
    /// is not open on.
    pub fn rename(
        &mut self,
        session: SessionId,
        name: &str,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.change(session, modules, |frame| {
            let action = Action::RenameSession {
                session_id: session,
                name: name.to_owned(),
            };
            let failure = SessionPageError::NotRenamed {
                title: clean_line(&frame.title),
                name: clean_line(name),
            };
            Some((action, failure))
        })
    }

    /// Queues archiving `session`, or bringing it back, stored before this
    /// returns. One that already is where the tap wants it changes nothing, as
    /// for a session the page is not open on.
    pub fn set_archived(
        &mut self,
        session: SessionId,
        archived: bool,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.change(session, modules, |frame| {
            let action = Action::SetSessionArchived {
                session_id: session,
                archived,
            };
            let title = clean_line(&frame.title);
            let failure = if archived {
                SessionPageError::NotArchived { title }
            } else {
                SessionPageError::NotUnarchived { title }
            };
            (frame.archived != archived).then_some((action, failure))
        })
    }

    /// Queues a new session in `session`'s workdir, which the replica then
    /// opens. One with no workdir changes nothing, and so does a second tap:
    /// the new session is open by then.
    pub fn create_like(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.change(session, modules, |frame| {
            let workdir = clean_line(frame.workdir.as_deref()?);
            let failure = SessionPageError::NotCreated { workdir };
            Some((Action::CreateSessionLike(session), failure))
        })
    }

    /// Queues stopping `session`'s agent, stored before this returns. One
    /// already stopped, or whose stop is on its way (a second tap), changes
    /// nothing, as for a session the page is not open on.
    pub fn stop_agent(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.change(session, modules, |view| {
            let action = Action::StopSession {
                session_id: session,
            };
            frame(view, false)
                .can_stop
                .then_some((action, SessionPageError::AgentNotStopped))
        })
    }

    /// Queues stopping `task`, one of `session`'s background tasks, stored
    /// before this returns. One that ended, or whose stop is on its way (a
    /// second tap), changes nothing, as for a session the page is not open on.
    pub fn stop_task(
        &mut self,
        session: SessionId,
        task: &TaskId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.change(session, modules, |view| {
            let work = background_work(view);
            let row = work.tasks.into_iter().find(|row| row.id == *task)?;
            let action = Action::StopTask {
                session_id: session,
                task: row.id,
            };
            let failure = SessionPageError::TaskNotStopped { task: row.title };
            row.can_stop.then_some((action, failure))
        })
    }

    /// Queues interrupting the turn of `session`'s agent, stored before this
    /// returns. An agent with no turn, or an interrupt on its way (a second
    /// tap), changes nothing, as for a session the page is not open on.
    pub fn interrupt(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.run(session, modules, || {
            let action = Action::Interrupt {
                session_id: session,
            };
            can_interrupt(&modules.core.session_now(session)?)
                .then_some((action, SessionPageError::TurnNotStopped))
        })
    }

    /// Tries the link again now. One with nothing to retry stays as it is, and
    /// so it does for a session the page is not open on.
    pub fn retry_link(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.run(session, modules, || {
            Some((Action::RetryNow, SessionPageError::LinkNotRetried))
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
            let action = action(&modules.core.session_settings(session)?.agent)?;
            Some((action, SessionPageError::NotSaved))
        })
    }

    /// [`SessionPage::run`] with what `action` makes of the session's frame as
    /// it is now.
    fn change(
        &mut self,
        session: SessionId,
        modules: SessionModules<'_>,
        action: impl FnOnce(&SessionFrameView) -> Option<(Action, SessionPageError)>,
    ) -> Answer {
        self.run(session, modules, || {
            action(&modules.core.session_frame(session)?)
        })
    }

    /// Dispatches `action`, if there is one and the page is open on `session`,
    /// and shows what follows. The error beside it is what a refused write
    /// answers.
    fn run(
        &mut self,
        session: SessionId,
        modules: SessionModules<'_>,
        action: impl FnOnce() -> Option<(Action, SessionPageError)>,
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
            && let Some((action, failure)) = action()
        {
            modules.core.dispatch(action).map_err(|error| {
                tracing::warn!(session = %session.0, %error, "session not changed");
                failure
            })?;
        }
        **shown = look(*open, modules);
        Ok((**shown).clone())
    }
}

fn look(session: SessionId, modules: SessionModules<'_>) -> Option<SessionScreen> {
    let settings = modules.core.session_settings(session)?;
    let view = modules.core.session_frame(session)?;
    Some(SessionScreen {
        session,
        frame: frame(&view, settings.agent.model.is_none()),
        work: background_work(&view),
        now: now(
            &modules.core.session_now(session)?,
            &view,
            &modules.core.link_facts().link,
        ),
        agent: agent_settings(&settings.agent),
        safety_check: safety_check(&settings),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

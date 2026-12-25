//! The prompt that recreates a session whose create was refused: the fields
//! the create asked for, for the user to fix and send again. Unlike the
//! session list's prompt for a new session, nothing completes its workdir.

use skywave_present::text::clean_line;
use skywave_replica::{Action, Core, Outgoing, PendingSession, SessionId};

use crate::prompt_fields::{PromptField, PromptFields};

use super::{Answer, SessionModules, SessionPage, SessionPageError, State};

/// What a refused blank workdir says under its field.
const NO_WORKDIR: &str = "Enter a directory on the server.";

/// The keys under the workdir, which nothing completes.
const KEYS: &str = "Enter create";

/// What the prompt shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recreate {
    pub workdir: String,
    /// Changes when the page wrote into the fields; an edit names it.
    pub rev: u32,
    /// Why Recreate refused the workdir, until it is edited.
    pub workdir_problem: Option<String>,
    /// The id of the outside conversation to continue; blank for none.
    pub conversation: String,
    /// The branch of the worktree to run in; blank for none.
    pub worktree: String,
    /// The line under the workdir: the keys that apply.
    pub status_line: String,
}

/// The prompt's operations. Each answers with the screen, `None` while the
/// page is closed, and changes nothing unless the page is open on `session`.
impl SessionPage {
    /// Opens the prompt that recreates `session`, filled with what its refused
    /// create asked for. Changes nothing unless the create was refused; an
    /// open prompt stays as it is (a second tap).
    pub fn start_recreate(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        let refused = refused_create(session, modules.core);
        if let State::Open {
            session: open,
            recreate,
            ..
        } = &mut self.state
            && *open == session
            && recreate.is_none()
            && let Some(pending) = refused
        {
            self.prompt_revs += 1;
            *recreate = Some(PromptFields::filled(
                self.prompt_revs,
                &pending.workdir,
                pending.conversation.as_deref().unwrap_or_default(),
                pending.worktree.as_deref().unwrap_or_default(),
            ));
        }
        Ok(self.current(modules.core))
    }

    /// Takes `text` as the user typed it into the prompt's `field`, filled at
    /// `rev`. An edit of an older fill changes nothing.
    pub fn edit_recreate(
        &mut self,
        session: SessionId,
        field: PromptField,
        rev: u32,
        text: &str,
        modules: SessionModules<'_>,
    ) -> Answer {
        if let Some(prompt) = self.recreate_on(session) {
            prompt.edit(field, rev, text);
        }
        Ok(self.current(modules.core))
    }

    /// Queues the create again with what the prompt holds, stored before this
    /// returns, and closes the prompt. A blank workdir keeps the prompt, which
    /// says so, and so does a create that could not be saved.
    pub fn accept_recreate(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        if let Some(prompt) = self.recreate_on(session)
            && let Some(fields) = prompt.accept()
        {
            let named = clean_line(fields.workdir.trim());
            let action = Action::RecreateSession {
                session_id: session,
                workdir: fields.workdir,
                conversation: Some(fields.conversation),
                worktree: Some(fields.worktree),
            };
            if let Err(error) = modules.core.dispatch(action) {
                tracing::warn!(session = %session.0, %error, "session not recreated");
                return Err(SessionPageError::NotCreated { workdir: named });
            }
            self.close_recreate();
        }
        Ok(self.current(modules.core))
    }

    /// Closes the prompt; nothing is sent.
    pub fn cancel_recreate(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        if self.recreate_on(session).is_some() {
            self.close_recreate();
        }
        Ok(self.current(modules.core))
    }

    /// The open prompt, while the page is open on `session`.
    fn recreate_on(&mut self, session: SessionId) -> Option<&mut PromptFields> {
        match &mut self.state {
            State::Open {
                session: open,
                recreate,
                ..
            } if *open == session => recreate.as_mut(),
            State::Open { .. } | State::Closed { .. } => None,
        }
    }

    fn close_recreate(&mut self) {
        if let State::Open { recreate, .. } = &mut self.state {
            *recreate = None;
        }
    }
}

/// What the prompt shows of `fields`.
pub(super) fn recreate_screen(fields: &PromptFields) -> Recreate {
    Recreate {
        workdir: fields.workdir().to_owned(),
        rev: fields.rev(),
        workdir_problem: fields.refused_blank().then(|| NO_WORKDIR.to_owned()),
        conversation: fields.conversation().to_owned(),
        worktree: fields.worktree().to_owned(),
        status_line: KEYS.to_owned(),
    }
}

/// `session`'s create, if the server refused it.
fn refused_create(session: SessionId, core: &Core) -> Option<PendingSession> {
    core.session_timeline(session)?
        .creating
        .filter(|pending| matches!(pending.outgoing, Outgoing::Failed(_)))
}

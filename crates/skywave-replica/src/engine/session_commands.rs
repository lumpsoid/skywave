//! The outbox's commands of one session, and of every session in one pass
//! (D73).

use std::collections::{HashMap, HashSet};

use skywave_proto::{CommandKind, SessionId};

use crate::model::OutboxEntry;

/// The session a command names, if it names one. An answer names its
/// approval only; its session is pending that approval meanwhile.
pub(crate) fn command_session(kind: &CommandKind) -> Option<SessionId> {
    match kind {
        CommandKind::SendMessage { session_id, .. }
        | CommandKind::Interrupt { session_id }
        | CommandKind::StopSession { session_id }
        | CommandKind::RenameSession { session_id, .. }
        | CommandKind::SetSessionArchived { session_id, .. }
        | CommandKind::DeleteSession { session_id }
        | CommandKind::RemoveWorktree { session_id }
        | CommandKind::SetPermissionMode { session_id, .. }
        | CommandKind::SetModel { session_id, .. }
        | CommandKind::SetEffort { session_id, .. }
        | CommandKind::SetSafetyCheck { session_id, .. }
        | CommandKind::SetSafetyRule { session_id, .. }
        | CommandKind::SafetyCheckFeedback { session_id, .. }
        | CommandKind::ClearContext { session_id, .. }
        | CommandKind::SwitchContext { session_id, .. }
        | CommandKind::MoveContext { session_id, .. }
        | CommandKind::StopTask { session_id, .. }
        | CommandKind::RunShell { session_id, .. }
        | CommandKind::StopShell { session_id, .. }
        | CommandKind::Screen { session_id, .. } => Some(*session_id),
        CommandKind::CreateSession { .. }
        | CommandKind::ResolveApproval { .. }
        | CommandKind::AnswerQuestion { .. }
        | CommandKind::DeleteBlob { .. }
        | CommandKind::CropBlob { .. } => None,
    }
}

/// The commands of `outbox` that name session `id`, in outbox order. It reads
/// the whole outbox: a view of many sessions takes [`CommandsBySession`].
pub(crate) fn commands_of(outbox: &[OutboxEntry], id: SessionId) -> Vec<&OutboxEntry> {
    outbox
        .iter()
        .filter(|entry| command_session(&entry.command.kind) == Some(id))
        .collect()
}

/// Every session's commands, as [`commands_of`] gives them, from one pass over
/// the outbox. The outbox keeps answered commands until their session goes, so
/// a list that reads it once per row costs sessions times outbox.
pub(crate) struct CommandsBySession<'a>(HashMap<SessionId, Vec<&'a OutboxEntry>>);

impl<'a> CommandsBySession<'a> {
    pub(crate) fn new(outbox: &'a [OutboxEntry]) -> Self {
        Self::keeping(outbox, |_| true)
    }

    /// The commands of `sessions` alone: any other has none here. For a few
    /// sessions, as most batches name, it keeps next to nothing.
    pub(crate) fn only(outbox: &'a [OutboxEntry], sessions: &HashSet<SessionId>) -> Self {
        Self::keeping(outbox, |id| sessions.contains(&id))
    }

    fn keeping(outbox: &'a [OutboxEntry], keep: impl Fn(SessionId) -> bool) -> Self {
        let mut sessions: HashMap<SessionId, Vec<&OutboxEntry>> = HashMap::new();
        for entry in outbox {
            if let Some(id) = command_session(&entry.command.kind).filter(|id| keep(*id)) {
                sessions.entry(id).or_default().push(entry);
            }
        }
        Self(sessions)
    }

    /// Session `id`'s commands, in outbox order.
    pub(crate) fn of(&self, id: SessionId) -> &[&'a OutboxEntry] {
        self.0.get(&id).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use skywave_proto::{ApprovalId, Command, CommandId, Decision};

    use super::*;
    use crate::model::OutboxStatus;

    fn queued(kind: CommandKind) -> OutboxEntry {
        OutboxEntry {
            command: Command {
                id: CommandId::new(),
                kind,
            },
            status: OutboxStatus::Queued,
            tries: 0,
            first_sent_at: None,
            answered_at: None,
            files: Vec::new(),
        }
    }

    #[test]
    fn a_session_gets_its_own_commands_in_outbox_order() {
        let (one, other, quiet) = (SessionId::new(), SessionId::new(), SessionId::new());
        let rename = |session_id, name: &str| {
            queued(CommandKind::RenameSession {
                session_id,
                name: Some(name.into()),
            })
        };
        let outbox = [
            rename(one, "first"),
            rename(other, "elsewhere"),
            queued(CommandKind::ResolveApproval {
                id: ApprovalId::new(),
                decision: Decision::Approve,
                rule: None,
            }),
            queued(CommandKind::SetSessionArchived {
                session_id: one,
                archived: true,
            }),
            rename(one, "second"),
        ];

        let sessions = CommandsBySession::new(&outbox);

        assert_eq!(sessions.of(one), [&outbox[0], &outbox[3], &outbox[4]]);
        assert_eq!(sessions.of(other), [&outbox[1]]);
        assert!(sessions.of(quiet).is_empty());
        for id in [one, other, quiet] {
            assert_eq!(sessions.of(id), commands_of(&outbox, id));
        }

        let only = CommandsBySession::only(&outbox, &HashSet::from([one, quiet]));
        assert_eq!(only.of(one), sessions.of(one));
        assert!(only.of(other).is_empty(), "not one of those asked for");
        assert!(only.of(quiet).is_empty());
    }
}

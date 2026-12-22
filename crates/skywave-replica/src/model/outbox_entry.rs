use chrono::{DateTime, Utc};
use skywave_proto::{Command, CommandKind, CommandResult};

use super::{OutboxFile, OutboxStatus};

/// One command in the outbox. The full [`Command`] is kept so a resend uses
/// the same [`CommandId`](skywave_proto::CommandId) (D7).
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxEntry {
    pub command: Command,
    pub status: OutboxStatus,
    /// How often the command was claimed for sending. 0 proves it never
    /// reached the server: a claim is durable before the request leaves.
    pub tries: u32,
    /// When the first claim was made.
    pub first_sent_at: Option<DateTime<Utc>>,
    /// When the server's answer, or its refusal of the request, was recorded.
    pub answered_at: Option<DateTime<Utc>>,
    /// Non-image files the sender writes into the workdir root before
    /// posting, in order.
    pub files: Vec<OutboxFile>,
}

impl OutboxEntry {
    /// Whether the user may take the command back
    /// ([`Store::withdraw`](crate::Store::withdraw)): a message, shell run, screen action, session creation, context move,
    /// blob delete or crop, or safety rule change the server has not
    /// answered, or refused; a context clear or switch, or a mode, model or
    /// effort switch, only once refused or undeliverable, since messages
    /// queued after one on its way were written for what it changes.
    ///
    /// One already sent may have reached the server, and withdrawing cannot
    /// stop it there; it only stops the resends, so a command whose request
    /// keeps failing no longer holds back every later one. If the server took
    /// it, its event shows it in the log like any other, and its answer, if
    /// one still comes, settles nothing.
    pub fn discardable(&self) -> bool {
        let kind = matches!(
            self.command.kind,
            CommandKind::SendMessage { .. }
                | CommandKind::RunShell { .. }
                | CommandKind::Screen { .. }
                | CommandKind::CreateSession { .. }
                | CommandKind::MoveContext { .. }
                | CommandKind::DeleteBlob { .. }
                | CommandKind::CropBlob { .. }
                | CommandKind::SetSafetyRule { .. }
        );
        let switch = matches!(
            self.command.kind,
            CommandKind::ClearContext { .. }
                | CommandKind::SwitchContext { .. }
                | CommandKind::SetPermissionMode { .. }
                | CommandKind::SetModel { .. }
                | CommandKind::SetEffort { .. }
        );
        let failed = matches!(
            &self.status,
            OutboxStatus::Done(CommandResult::Rejected { .. })
                | OutboxStatus::Undeliverable
                | OutboxStatus::AttachmentRefused(_)
        );
        (kind
            && match &self.status {
                OutboxStatus::Done(result) => matches!(result, CommandResult::Rejected { .. }),
                OutboxStatus::Undeliverable | OutboxStatus::AttachmentRefused(_) => true,
                OutboxStatus::Queued | OutboxStatus::Sending => true,
            })
            || (switch && failed)
    }
}

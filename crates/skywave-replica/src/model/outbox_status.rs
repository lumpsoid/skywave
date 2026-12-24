use skywave_proto::CommandResult;

use super::AttachmentRefusal;

/// Delivery state of a queued command.
#[derive(Debug, Clone, PartialEq)]
pub enum OutboxStatus {
    /// Persisted locally, not yet handed to the transport.
    Queued,
    /// Handed to the transport, no result yet.
    Sending,
    /// The server's answer; final.
    Done(CommandResult),
    /// The server refused the request without an answer
    /// ([`TransportError::refuses_command`](crate::TransportError::refuses_command)),
    /// or the log shows it never applied after an unreadable reply or
    /// [`MAX_SERVER_ERRORS`](crate::MAX_SERVER_ERRORS) server errors;
    /// final, never sent again.
    Undeliverable,
    /// The message was never posted: its image or file could not be staged
    /// ([`AttachmentRefusal`]). Final, never sent again.
    AttachmentRefused(AttachmentRefusal),
}

impl OutboxStatus {
    /// Whether the command has its final outcome: the server's answer, or
    /// given up on as [`Undeliverable`](OutboxStatus::Undeliverable) or
    /// [`AttachmentRefused`](OutboxStatus::AttachmentRefused). Only
    /// an unsettled command (the outbox's `result IS NULL`) is still sent,
    /// claimed ([`Store::claim_send`](crate::Store::claim_send)) or settled ([`Store::record_result`](crate::Store::record_result),
    /// [`Store::record_undeliverable`](crate::Store::record_undeliverable), [`Store::record_attachment_refused`](crate::Store::record_attachment_refused)).
    pub fn is_settled(&self) -> bool {
        match self {
            OutboxStatus::Queued | OutboxStatus::Sending => false,
            OutboxStatus::Done(_) | OutboxStatus::Undeliverable => true,
            OutboxStatus::AttachmentRefused(_) => true,
        }
    }
}

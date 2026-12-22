//! What a failed send means for the command at the head of the outbox: send
//! it again, give up on it, or let the log settle it (D7).
//!
//! The sender posts one command at a time and asks [`Resends::after`] what to
//! do when no answer came back. Commands behind it wait, so nothing here may
//! hold the head back for ever while the server is up.

use std::time::Duration;

use skywave_proto::{CommandId, Seq};

use crate::engine::backoff::Backoff;
use crate::transport::TransportError;

/// How many server errors (5xx answers,
/// [`TransportError::is_server_error`]) in a row the outbox takes for the
/// command at its head before it stops resending it and settles it from
/// the log: accepted if the log holds its event, else undeliverable. Until
/// then each resend waits [`Backoff::delay`] for the count so far, on the
/// same connection, so the pull goes on meanwhile.
pub const MAX_SERVER_ERRORS: u32 = 5;

/// What to do about a command whose send failed.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    /// The server refused it for good: it is undeliverable, and the outbox
    /// moves on.
    GiveUp,
    /// The server may have taken it: the log settles it ([`log_says`]).
    AskLog,
    /// Send it again, with the same id, after this long.
    Resend(Duration),
    /// The error is about the link, not the command: the connection ends.
    EndConnection,
}

/// The failed sends in a row of the command at the head of the outbox, in
/// memory only, so a restart starts them over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resends {
    /// Kept across connections, so one that drops for another reason does
    /// not start the count to [`MAX_SERVER_ERRORS`] over.
    server_errors: HeadCount,
    /// For their backoff; each connection starts it over.
    failed_requests: HeadCount,
}

impl Resends {
    /// A new connection is up.
    pub fn connected(&mut self) {
        self.failed_requests = HeadCount::default();
    }

    /// What to do about command `id`, whose send (or the uploads before it)
    /// failed with `error`. `unit` is the random value of a resend's wait
    /// ([`Backoff::delay`]).
    ///
    /// - A refusal (4xx) is final: resending it would only hold back every
    ///   later command.
    /// - An unreadable reply is an answer, so the command's event, if it
    ///   logged one, is on its way; resending at once would most likely bring
    ///   back the same reply before the pull can apply it.
    /// - A server error is an answer too, but not about the command: it is
    ///   sent again, up to [`MAX_SERVER_ERRORS`] in a row.
    /// - A request that failed on its own ([`TransportError::failed_request`])
    ///   is no answer and no sign the link is down, as the pull has a
    ///   connection of its own: it is sent again as often as it takes.
    pub fn after(
        &mut self,
        id: CommandId,
        error: &TransportError,
        backoff: &Backoff,
        unit: f64,
    ) -> AfterFailure {
        if error.refuses_command() {
            return AfterFailure::GiveUp;
        }
        if matches!(error, TransportError::Decode(_)) {
            return AfterFailure::AskLog;
        }
        if error.is_server_error() {
            let count = self.server_errors.note(id);
            return if count < MAX_SERVER_ERRORS {
                AfterFailure::Resend(backoff.delay(count, unit))
            } else {
                AfterFailure::AskLog
            };
        }
        if error.failed_request() {
            let count = self.failed_requests.note(id);
            return AfterFailure::Resend(backoff.delay(count, unit));
        }
        AfterFailure::EndConnection
    }
}

/// A count of failures of the command at the head of the outbox.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct HeadCount {
    id: Option<CommandId>,
    count: u32,
}

impl HeadCount {
    /// Counts one more failure for `id` and returns the count. A
    /// different command starts over: only the head of the outbox is sent.
    fn note(&mut self, id: CommandId) -> u32 {
        if self.id != Some(id) {
            self.id = Some(id);
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
        self.count
    }
}

/// What the log says of a command whose reply was unreadable.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogSays {
    /// It is settled already, or gone from the outbox.
    Settled,
    /// The replica has not applied the log far enough to tell.
    NotYet,
    /// The server never logged it, so never applied it: it is undeliverable.
    NeverLogged,
}

/// What the log says of a command, given whether it is still `pending`, the
/// replica's `cursor`, and the server's log `head` read after the unreadable
/// reply. An accepted command logs its event before the server replies, and
/// that event settles it, so one still pending with the log applied through
/// `head` was never logged.
///
/// `pending` and `cursor` must be read together: a batch applied in between
/// would make an accepted command look never logged.
pub fn log_says(pending: bool, cursor: Seq, head: Seq) -> LogSays {
    if !pending {
        LogSays::Settled
    } else if cursor < head {
        LogSays::NotYet
    } else {
        LogSays::NeverLogged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKOFF: Backoff = Backoff {
        base: Duration::from_secs(1),
        cap: Duration::from_secs(8),
    };

    fn after(resends: &mut Resends, id: CommandId, error: TransportError) -> AfterFailure {
        resends.after(id, &error, &BACKOFF, 1.0)
    }

    fn resend(secs: u64) -> AfterFailure {
        AfterFailure::Resend(Duration::from_secs(secs))
    }

    #[test]
    fn a_refusal_gives_up_and_an_unreadable_reply_asks_the_log() {
        let resends = &mut Resends::default();
        let id = CommandId::new();
        assert_eq!(
            after(resends, id, TransportError::BadStatus(400)),
            AfterFailure::GiveUp
        );
        assert_eq!(
            after(resends, id, TransportError::Decode("garbage".into())),
            AfterFailure::AskLog
        );
    }

    #[test]
    fn server_errors_resend_up_to_the_limit_then_ask_the_log() {
        let resends = &mut Resends::default();
        let id = CommandId::new();
        let seen: Vec<AfterFailure> = (0..MAX_SERVER_ERRORS)
            .map(|_| after(resends, id, TransportError::BadStatus(503)))
            .collect();
        assert_eq!(
            seen,
            [
                resend(1),
                resend(2),
                resend(4),
                resend(8),
                AfterFailure::AskLog
            ]
        );
    }

    #[test]
    fn a_failed_request_resends_as_often_as_it_takes() {
        let resends = &mut Resends::default();
        let id = CommandId::new();
        for _ in 0..MAX_SERVER_ERRORS * 2 {
            let _ = after(resends, id, TransportError::Timeout);
        }
        assert_eq!(after(resends, id, TransportError::Timeout), resend(8));
    }

    #[test]
    fn a_new_connection_keeps_the_server_errors_only() {
        let resends = &mut Resends::default();
        let id = CommandId::new();
        for error in [TransportError::BadStatus(500), TransportError::Timeout] {
            assert_eq!(after(resends, id, error), resend(1));
        }
        resends.connected();
        assert_eq!(
            after(resends, id, TransportError::BadStatus(500)),
            resend(2)
        );
        assert_eq!(after(resends, id, TransportError::Timeout), resend(1));
    }

    #[test]
    fn another_command_starts_the_counts_over() {
        let resends = &mut Resends::default();
        let first = CommandId::new();
        for _ in 0..3 {
            let _ = after(resends, first, TransportError::BadStatus(500));
        }
        assert_eq!(
            after(resends, CommandId::new(), TransportError::BadStatus(500)),
            resend(1)
        );
    }

    #[test]
    fn an_error_about_the_link_ends_the_connection() {
        for error in [
            TransportError::Revoked,
            TransportError::RunChanged,
            TransportError::NotFound,
            TransportError::Unreachable("down".into()),
        ] {
            assert_eq!(
                after(&mut Resends::default(), CommandId::new(), error.clone()),
                AfterFailure::EndConnection,
                "{error:?}"
            );
        }
    }

    #[test]
    fn a_command_is_never_logged_only_once_the_log_is_applied_past_its_reply() {
        assert_eq!(log_says(true, Seq(4), Seq(5)), LogSays::NotYet);
        assert_eq!(log_says(true, Seq(5), Seq(5)), LogSays::NeverLogged);
        assert_eq!(log_says(false, Seq(4), Seq(5)), LogSays::Settled);
        assert_eq!(log_says(false, Seq(6), Seq(5)), LogSays::Settled);
    }
}

//! Which command of the outbox goes to the sync engine, and when
//! ([`HandOver`]); and what a failed send means for it: send it again, give
//! up on it, or let the log settle it (D7).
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
pub enum SendAfterFailure {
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
    ) -> SendAfterFailure {
        if error.refuses_command() {
            return SendAfterFailure::GiveUp;
        }
        if matches!(error, TransportError::Decode(_)) {
            return SendAfterFailure::AskLog;
        }
        if error.is_server_error() {
            let count = self.server_errors.note(id);
            return if count < MAX_SERVER_ERRORS {
                SendAfterFailure::Resend(backoff.delay(count, unit))
            } else {
                SendAfterFailure::AskLog
            };
        }
        if error.failed_request() {
            let count = self.failed_requests.note(id);
            return SendAfterFailure::Resend(backoff.delay(count, unit));
        }
        SendAfterFailure::EndConnection
    }

    /// How long to wait before sending command `id` again, staging from the
    /// start, after an upload before its request gave up
    /// ([`Uploaded::GaveUp`](crate::engine::upload::Uploaded::GaveUp)). Like
    /// a request that failed on its own, it is no answer about the command:
    /// it is sent again as often as it takes, with the same backoff.
    pub fn upload_gave_up(&mut self, id: CommandId, backoff: &Backoff, unit: f64) -> Duration {
        let count = self.failed_requests.note(id);
        backoff.delay(count, unit)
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
pub(crate) enum LogSays {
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
pub(crate) fn log_says(pending: bool, cursor: Seq, head: Seq) -> LogSays {
    if !pending {
        LogSays::Settled
    } else if cursor < head {
        LogSays::NotYet
    } else {
        LogSays::NeverLogged
    }
}

/// What the replica's owner does next about the outbox.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Claim this command on disk, then hand it to the engine and say so
    /// ([`HandOver::handed_over`]). If it can't be claimed, read the outbox
    /// again and ask again.
    Send(CommandId),
    /// Tell the engine that the command it has is no longer pending. Asked
    /// for once per command.
    TakeBack(CommandId),
    /// Ask the log ([`log_says`]) about this command, whose reply was lost,
    /// with the server's log `head` read after it. Once it is settled, say so
    /// ([`HandOver::done`]); until then, wait.
    AskLog { id: CommandId, head: Seq },
    /// Nothing to do until the outbox changes or the engine reports.
    Wait,
}

/// The one command the engine has, for the time of one connection. The next
/// is handed over only once the engine is done with it, so commands reach the
/// server one at a time, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HandOver(Held);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Held {
    /// The engine has no command.
    #[default]
    Nothing,
    /// The engine is sending it.
    Sending(CommandId),
    /// It was taken back; the engine is not done with it yet.
    LettingGo(CommandId),
    /// Its reply was lost: the log settles it.
    AskingLog { id: CommandId, head: Seq },
}

impl HandOver {
    /// What to do now, with the unsettled commands `pending`, oldest first.
    pub(crate) fn next(&mut self, pending: &[CommandId]) -> Step {
        match self.0 {
            Held::Nothing => pending.first().map_or(Step::Wait, |id| Step::Send(*id)),
            Held::Sending(id) if !pending.contains(&id) => {
                self.0 = Held::LettingGo(id);
                Step::TakeBack(id)
            }
            Held::Sending(_) | Held::LettingGo(_) => Step::Wait,
            Held::AskingLog { id, head } => Step::AskLog { id, head },
        }
    }

    /// The engine was handed `id`, claimed.
    pub(crate) fn handed_over(&mut self, id: CommandId) {
        self.0 = Held::Sending(id);
    }

    /// The engine, or the log, is done with `id`. One still pending goes out
    /// again. Changes nothing for a command other than the one held.
    pub(crate) fn done(&mut self, id: CommandId) {
        if self.held() == Some(id) {
            self.0 = Held::Nothing;
        }
    }

    /// The engine is done with `id`, whose reply was lost; `head` is the
    /// server's log head read after it. Changes nothing for a command other
    /// than the one held.
    pub(crate) fn reply_lost(&mut self, id: CommandId, head: Seq) {
        if self.held() == Some(id) {
            self.0 = Held::AskingLog { id, head };
        }
    }

    fn held(&self) -> Option<CommandId> {
        match self.0 {
            Held::Nothing => None,
            Held::Sending(id) | Held::LettingGo(id) | Held::AskingLog { id, .. } => Some(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand-over whose engine has the first of two commands.
    fn sending() -> (HandOver, CommandId, CommandId) {
        let (first, second) = (CommandId::new(), CommandId::new());
        let mut hand_over = HandOver::default();
        assert_eq!(hand_over.next(&[first, second]), Step::Send(first));
        hand_over.handed_over(first);
        (hand_over, first, second)
    }

    #[test]
    fn commands_go_one_at_a_time_oldest_first() {
        let (mut hand_over, first, second) = sending();
        assert_eq!(hand_over.next(&[first, second]), Step::Wait);
        hand_over.done(first);
        assert_eq!(hand_over.next(&[second]), Step::Send(second));
        hand_over.handed_over(second);
        hand_over.done(second);
        assert_eq!(hand_over.next(&[]), Step::Wait);
    }

    #[test]
    fn a_command_that_could_not_be_claimed_leaves_nothing_held() {
        let (gone, next) = (CommandId::new(), CommandId::new());
        let mut hand_over = HandOver::default();
        assert_eq!(hand_over.next(&[gone, next]), Step::Send(gone));
        assert_eq!(hand_over.next(&[next]), Step::Send(next));
    }

    #[test]
    fn an_unsent_command_goes_out_again() {
        let (mut hand_over, first, second) = sending();
        hand_over.done(first);
        assert_eq!(hand_over.next(&[first, second]), Step::Send(first));
    }

    #[test]
    fn a_command_taken_back_holds_the_next_until_the_engine_lets_go() {
        let (mut hand_over, first, second) = sending();
        assert_eq!(hand_over.next(&[second]), Step::TakeBack(first));
        assert_eq!(hand_over.next(&[second]), Step::Wait, "asked once");
        hand_over.done(first);
        assert_eq!(hand_over.next(&[second]), Step::Send(second));
    }

    #[test]
    fn a_lost_reply_asks_the_log_until_it_settles() {
        let (mut hand_over, first, second) = sending();
        let ask = Step::AskLog {
            id: first,
            head: Seq(5),
        };
        hand_over.reply_lost(first, Seq(5));
        assert_eq!(hand_over.next(&[first, second]), ask);
        assert_eq!(hand_over.next(&[first, second]), ask, "not settled yet");
        hand_over.done(first);
        assert_eq!(hand_over.next(&[second]), Step::Send(second));
    }

    #[test]
    fn a_report_about_another_command_changes_nothing() {
        let (mut hand_over, first, second) = sending();
        let before = hand_over.clone();
        hand_over.done(second);
        hand_over.reply_lost(second, Seq(5));
        assert_eq!(hand_over, before);
        assert_eq!(hand_over.next(&[first, second]), Step::Wait);
    }

    const BACKOFF: Backoff = Backoff {
        base: Duration::from_secs(1),
        cap: Duration::from_secs(8),
    };

    fn after(resends: &mut Resends, id: CommandId, error: TransportError) -> SendAfterFailure {
        resends.after(id, &error, &BACKOFF, 1.0)
    }

    fn resend(secs: u64) -> SendAfterFailure {
        SendAfterFailure::Resend(Duration::from_secs(secs))
    }

    #[test]
    fn a_refusal_gives_up_and_an_unreadable_reply_asks_the_log() {
        let resends = &mut Resends::default();
        let id = CommandId::new();
        assert_eq!(
            after(resends, id, TransportError::BadStatus(400)),
            SendAfterFailure::GiveUp
        );
        assert_eq!(
            after(resends, id, TransportError::Decode("garbage".into())),
            SendAfterFailure::AskLog
        );
    }

    #[test]
    fn server_errors_resend_up_to_the_limit_then_ask_the_log() {
        let resends = &mut Resends::default();
        let id = CommandId::new();
        let seen: Vec<SendAfterFailure> = (0..MAX_SERVER_ERRORS)
            .map(|_| after(resends, id, TransportError::BadStatus(503)))
            .collect();
        assert_eq!(
            seen,
            [
                resend(1),
                resend(2),
                resend(4),
                resend(8),
                SendAfterFailure::AskLog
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
    fn an_upload_that_gave_up_resends_as_a_failed_request_does() {
        let resends = &mut Resends::default();
        let id = CommandId::new();
        let gave_up = |resends: &mut Resends| resends.upload_gave_up(id, &BACKOFF, 1.0);
        assert_eq!(gave_up(resends), Duration::from_secs(1));
        assert_eq!(after(resends, id, TransportError::Timeout), resend(2));
        assert_eq!(gave_up(resends), Duration::from_secs(4));
        assert_eq!(
            after(resends, id, TransportError::BadStatus(500)),
            resend(1),
            "no server error"
        );
        resends.connected();
        assert_eq!(gave_up(resends), Duration::from_secs(1));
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
                SendAfterFailure::EndConnection,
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

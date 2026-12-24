//! When the link to the server connects again after a connection ended, and
//! when it stops for good (D7).
//!
//! The sync engine reports how each connection ended ([`LinkEnded`]) and carries
//! out what [`Reconnect::after`] answers: wait, then connect again, or stop.
//!
//! The bookkeeping resets on definitive signals only, when a connection
//! ends. The attempt count resets if the connection made *progress*: a pull
//! returned (with or without events) or the server settled a command.
//! `hello` alone is not progress, so a server that answers `hello` and then
//! always fails keeps backing off, while a connection cut during every
//! long-poll still delivers one command per connection at the base delay.
//! `offline_since` resets once `hello` succeeded, as the link showed online
//! from there: the next failure starts a new offline stretch, whatever the
//! attempt count.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use skywave_proto::Seq;

use crate::engine::backoff::Backoff;
use crate::transport::TransportError;
use crate::view::{LinkFailure, LinkRejection, PairedLink};

/// Longest the link sleeps in a reconnect wait before it looks at the wall
/// clock again. The monotonic clock stops while a device sleeps (Android's
/// deep sleep), so after waking the attempt comes at most this long after
/// the `retry_at` the view shows. Only waits longer than this tick more
/// than once, and only while the device is awake.
pub const WALL_CHECK: Duration = Duration::from_secs(5);

/// Why a connection ended.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// The replica could not be read or written, and why; retried like a
    /// link failure.
    #[error("{0}")]
    Replica(String),
    /// `hello` said the log lost events the replica holds.
    #[error("the server's log lost events this device holds (seen {have:?}, head {server:?})")]
    HistoryLost { have: Seq, server: Seq },
}

impl LinkError {
    /// Stop with a rejection, or retry and show why. The error's kind alone
    /// decides, never a count or a timeout.
    fn verdict(&self) -> Result<LinkFailure, LinkRejection> {
        match self {
            LinkError::Transport(error) => error.link_verdict(),
            LinkError::Replica(_) => Ok(LinkFailure::Storage),
            LinkError::HistoryLost { have, server } => Err(LinkRejection::HistoryLost {
                have: *have,
                server: *server,
            }),
        }
    }
}

/// How a connection ended and how far it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkEnded {
    pub error: LinkError,
    /// `hello` succeeded, so the link showed `Online` or `CatchingUp`.
    pub up: bool,
    /// A pull returned or the server settled a command.
    pub progressed: bool,
}

impl From<LinkError> for LinkEnded {
    /// A connection that ended before `hello` succeeded.
    fn from(error: LinkError) -> LinkEnded {
        LinkEnded {
            error,
            up: false,
            progressed: false,
        }
    }
}

/// What the link does after a connection ended.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkNext {
    /// Connect again once the wait is over.
    Wait(LinkWait),
    /// Stop until the user acts: no retry can succeed.
    Stop(LinkRejection),
}

/// The bookkeeping of one link across its connections (module docs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reconnect {
    attempt: u32,
    offline_since: Option<DateTime<Utc>>,
}

impl Reconnect {
    /// What to do after a connection `ended`, seen at the wall time `now`.
    /// `unit` is the random value of the wait ([`Backoff::delay`]).
    pub fn after(
        &mut self,
        ended: &LinkEnded,
        now: DateTime<Utc>,
        backoff: &Backoff,
        unit: f64,
    ) -> LinkNext {
        if ended.up {
            self.offline_since = None;
        }
        if ended.progressed {
            self.attempt = 0;
        }
        let reason = match ended.error.verdict() {
            Ok(reason) => reason,
            Err(rejection) => return LinkNext::Stop(rejection),
        };
        self.attempt = self.attempt.saturating_add(1);
        LinkNext::Wait(LinkWait {
            attempt: self.attempt,
            offline_since: *self.offline_since.get_or_insert(now),
            reason,
            failed_at: now,
            delay: backoff.delay(self.attempt, unit),
        })
    }
}

/// A reconnect wait: `delay` after a failure at the wall time `failed_at`.
///
/// It is over once either clock says the delay has passed: the monotonic one
/// survives wall-clock changes, the wall one keeps counting while the device
/// sleeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkWait {
    attempt: u32,
    offline_since: DateTime<Utc>,
    reason: LinkFailure,
    failed_at: DateTime<Utc>,
    delay: Duration,
}

impl LinkWait {
    /// What the link shows during the wait: the same value every time, until
    /// [`LinkWait::retry_now`] moves its deadline.
    pub fn link(&self) -> PairedLink {
        PairedLink::Reconnecting {
            attempt: self.attempt,
            retry_at: self.failed_at + TimeDelta::from_std(self.delay).unwrap_or(TimeDelta::MAX),
            offline_since: self.offline_since,
            reason: self.reason,
        }
    }

    /// The user wants to stop waiting: cuts the delay down to
    /// [`Backoff::RETRY_NOW_MIN`] after the failure, and never makes it
    /// longer.
    pub fn retry_now(&mut self) {
        self.delay = self.delay.min(Backoff::RETRY_NOW_MIN);
    }

    /// How long to sleep before asking again, at most [`WALL_CHECK`]; `None`
    /// once the wait is over. `waited` is how long the monotonic clock says
    /// it has lasted, `now` the wall time.
    pub fn sleep(&self, waited: Duration, now: DateTime<Utc>) -> Option<Duration> {
        let wall = (now - self.failed_at).to_std().unwrap_or_default();
        let left = self.delay.saturating_sub(waited.max(wall));
        (!left.is_zero()).then(|| left.min(WALL_CHECK))
    }
}

/// What a connected link shows with the log applied through `cursor`, when
/// the server's head is known to be at least `head`.
pub fn synced_link(cursor: Seq, head: Seq, latency_ms: u32) -> PairedLink {
    if cursor < head {
        PairedLink::CatchingUp {
            have: cursor,
            server: head,
        }
    } else {
        PairedLink::Online { latency_ms }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKOFF: Backoff = Backoff {
        base: Duration::from_secs(1),
        cap: Duration::from_secs(8),
    };

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::UNIX_EPOCH + TimeDelta::seconds(secs)
    }

    fn unreachable() -> LinkEnded {
        LinkError::from(TransportError::Unreachable("down".into())).into()
    }

    fn dropped(up: bool, progressed: bool) -> LinkEnded {
        LinkEnded {
            error: TransportError::Io("dropped".into()).into(),
            up,
            progressed,
        }
    }

    /// The wait after `ended` at `now`, at the full delay.
    fn wait(link: &mut Reconnect, ended: &LinkEnded, now: DateTime<Utc>) -> LinkWait {
        match link.after(ended, now, &BACKOFF, 1.0) {
            LinkNext::Wait(wait) => wait,
            LinkNext::Stop(rejection) => panic!("stopped: {rejection:?}"),
        }
    }

    #[test]
    fn failures_in_a_row_wait_longer_and_keep_the_offline_stretch() {
        let mut link = Reconnect::default();
        let shown: Vec<PairedLink> = [0, 10, 20]
            .map(|secs| wait(&mut link, &unreachable(), at(secs)).link())
            .into();
        let reconnecting = |attempt, retry_at| PairedLink::Reconnecting {
            attempt,
            retry_at: at(retry_at),
            offline_since: at(0),
            reason: LinkFailure::Unreachable,
        };
        assert_eq!(
            shown,
            [reconnecting(1, 1), reconnecting(2, 12), reconnecting(3, 24)]
        );
    }

    #[test]
    fn progress_starts_the_attempts_over_and_hello_the_offline_stretch() {
        let mut link = Reconnect::default();
        let _ = wait(&mut link, &unreachable(), at(0));
        let _ = wait(&mut link, &unreachable(), at(10));

        let hello_only = wait(&mut link, &dropped(true, false), at(20));
        assert_eq!((hello_only.attempt, hello_only.offline_since), (3, at(20)));

        let progressed = wait(&mut link, &dropped(true, true), at(30));
        assert_eq!((progressed.attempt, progressed.offline_since), (1, at(30)));
        assert_eq!(progressed.reason, LinkFailure::ConnectionLost);
    }

    #[test]
    fn a_refused_device_or_a_lost_log_stops_the_link() {
        let stop = |error: LinkError| {
            Reconnect::default().after(&LinkEnded::from(error), at(0), &BACKOFF, 1.0)
        };
        assert_eq!(
            stop(TransportError::Revoked.into()),
            LinkNext::Stop(LinkRejection::Revoked)
        );
        assert_eq!(
            stop(LinkError::HistoryLost {
                have: Seq(9),
                server: Seq(4)
            }),
            LinkNext::Stop(LinkRejection::HistoryLost {
                have: Seq(9),
                server: Seq(4)
            })
        );
    }

    #[test]
    fn a_replica_failure_is_retried() {
        let ended = LinkEnded::from(LinkError::Replica("disk I/O error".into()));
        let wait = wait(&mut Reconnect::default(), &ended, at(0));
        assert_eq!(wait.reason, LinkFailure::Storage);
    }

    /// A wait of 8 s from `at(0)`.
    fn eight_seconds() -> LinkWait {
        LinkWait {
            attempt: 4,
            offline_since: at(0),
            reason: LinkFailure::TimedOut,
            failed_at: at(0),
            delay: Duration::from_secs(8),
        }
    }

    #[test]
    fn a_wait_looks_at_the_clock_every_wall_check_until_it_is_over() {
        let wait = eight_seconds();
        let sleep = |secs| wait.sleep(Duration::from_secs(secs), at(secs as i64));
        assert_eq!(sleep(0), Some(WALL_CHECK));
        assert_eq!(sleep(5), Some(Duration::from_secs(3)));
        assert_eq!(sleep(8), None);
    }

    #[test]
    fn a_wait_ends_when_either_clock_says_so() {
        let wait = eight_seconds();
        // The device slept: only the wall clock moved.
        assert_eq!(wait.sleep(Duration::ZERO, at(9)), None);
        // The wall clock was set back.
        assert_eq!(wait.sleep(Duration::from_secs(8), at(-100)), None);
        assert_eq!(
            wait.sleep(Duration::from_secs(6), at(-100)),
            Some(Duration::from_secs(2))
        );
    }

    #[test]
    fn retry_now_moves_the_deadline_but_not_the_bookkeeping() {
        let mut wait = eight_seconds();
        wait.retry_now();
        assert_eq!(
            wait.link(),
            PairedLink::Reconnecting {
                attempt: 4,
                retry_at: at(1),
                offline_since: at(0),
                reason: LinkFailure::TimedOut,
            }
        );
        assert_eq!(wait.sleep(Duration::from_secs(1), at(1)), None);

        // A delay already shorter than the floor stays.
        let mut short = LinkWait {
            delay: Duration::from_millis(300),
            ..eight_seconds()
        };
        short.retry_now();
        assert_eq!(short.delay, Duration::from_millis(300));
    }

    #[test]
    fn a_link_behind_the_head_is_catching_up() {
        assert_eq!(
            synced_link(Seq(3), Seq(5), 20),
            PairedLink::CatchingUp {
                have: Seq(3),
                server: Seq(5)
            }
        );
        assert_eq!(
            synced_link(Seq(5), Seq(5), 20),
            PairedLink::Online { latency_ms: 20 }
        );
    }
}

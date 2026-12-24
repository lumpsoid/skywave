//! Reconnect delays (D7): exponential backoff with jitter, never above
//! [`Backoff::MAX`].

use std::time::Duration;

/// How long the sync engine waits before reconnect attempt `n`: the base
/// doubles per attempt up to the cap, and jitter takes up to half of it
/// away, so devices that lost the link together do not return together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// The delay before the first retry, before jitter.
    pub base: Duration,
    /// The largest delay; values above [`Backoff::MAX`] count as `MAX`.
    pub cap: Duration,
}

impl Backoff {
    /// The ceiling for any reconnect delay (architecture.md "Client core").
    pub const MAX: Duration = Duration::from_secs(30);

    /// The shortest wait a manual retry (`RetryNow`) may cut a delay down
    /// to, counted from the failure: a held retry key reconnects about once
    /// a second, not once per key repeat.
    pub const RETRY_NOW_MIN: Duration = Duration::from_secs(1);

    /// The delay before reconnect attempt `attempt` (1 for the first
    /// retry): `min(cap, base · 2^(attempt-1))`, scaled by a jitter factor
    /// in `[0.5, 1]` made from `unit`, a random value in `[0, 1]` the caller
    /// draws: 0 gives half the delay, 1 the full delay.
    pub fn delay(&self, attempt: u32, unit: f64) -> Duration {
        let cap = self.cap.min(Backoff::MAX);
        let doublings = attempt.saturating_sub(1).min(31);
        let full = self.base.saturating_mul(1 << doublings).min(cap);
        let unit = unit.clamp(0.0, 1.0);
        full.mul_f64(0.5 + 0.5 * unit)
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff {
            base: Duration::from_millis(500),
            cap: Backoff::MAX,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_per_attempt_up_to_the_cap() {
        let backoff = Backoff::default();
        let delays: Vec<u128> = (1..=9).map(|n| backoff.delay(n, 1.0).as_millis()).collect();
        assert_eq!(
            delays,
            [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]
        );
        assert_eq!(backoff.delay(u32::MAX, 1.0), Backoff::MAX);
        assert_eq!(backoff.delay(0, 1.0), Duration::from_millis(500));
    }

    #[test]
    fn jitter_takes_at_most_half() {
        let backoff = Backoff::default();
        assert_eq!(backoff.delay(3, 0.0), Duration::from_millis(1000));
        assert_eq!(backoff.delay(3, 0.5), Duration::from_millis(1500));
        // Out-of-range values are clamped.
        assert_eq!(backoff.delay(3, 7.0), Duration::from_millis(2000));
        assert_eq!(backoff.delay(3, -1.0), Duration::from_millis(1000));
    }

    #[test]
    fn cap_never_exceeds_the_spec_ceiling() {
        let wide = Backoff {
            base: Duration::from_secs(10),
            cap: Duration::from_secs(600),
        };
        assert_eq!(wide.delay(10, 1.0), Backoff::MAX);
        let narrow = Backoff {
            cap: Duration::from_secs(3),
            ..wide
        };
        assert_eq!(narrow.delay(10, 1.0), Duration::from_secs(3));
    }
}

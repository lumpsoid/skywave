//! The randomness of reconnect delays, drawn at the edge so that
//! [`Backoff`](skywave_replica::Backoff) stays a pure rule.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;

/// Where the sync engine draws the random value of a
/// [`Backoff::delay`](skywave_replica::Backoff::delay): values in `[0, 1]`. Injectable
/// so tests see exact delays.
#[derive(Clone)]
pub struct Jitter(Arc<dyn Fn() -> f64 + Send + Sync>);

impl Jitter {
    /// Uniformly random.
    pub fn random() -> Jitter {
        Jitter::new(random_unit)
    }

    /// Always `unit`: 0 gives half the delay, 1 the full delay.
    pub fn fixed(unit: f64) -> Jitter {
        Jitter::new(move || unit)
    }

    pub fn new(sample: impl Fn() -> f64 + Send + Sync + 'static) -> Jitter {
        Jitter(Arc::new(sample))
    }

    pub(crate) fn sample(&self) -> f64 {
        (self.0)()
    }
}

impl fmt::Debug for Jitter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Jitter")
    }
}

/// A random value in `[0, 1)` from std's per-process random hash keys;
/// plenty for spreading reconnects.
fn random_unit() -> f64 {
    let bits = RandomState::new().build_hasher().finish() >> 11;
    bits as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_jitter_stays_in_range() {
        let jitter = Jitter::random();
        for _ in 0..1000 {
            let unit = jitter.sample();
            assert!((0.0..=1.0).contains(&unit), "{unit}");
        }
    }
}

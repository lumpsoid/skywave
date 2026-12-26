//! How often the pages that show a download's progress look again (perf-19).

use std::time::{Duration, Instant};

use skywave_replica::ChangedSince;

/// The least time between two looks for progress alone, across every
/// download. The downloader writes each running download's count every
/// `PROGRESS_EVERY` (250 ms), for resume; a label needs less, and a look at a long session
/// holds the worker for ~120 ms on the slowest phone (perf-07).
pub(crate) const SHOWN_EVERY: Duration = Duration::from_secs(1);

/// When the pages that show a download's progress look again: with every
/// other change at once, for progress alone at most once a
/// [`SHOWN_EVERY`], and a count left waiting when its time comes
/// ([`ProgressFloor::next_wake`]), so a download that stalls or ends shows
/// its last count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProgressFloor {
    /// Nothing waits. The pages last looked at `looked`, if ever.
    Clear { looked: Option<Instant> },
    /// A count moved that the pages have not shown: it shows at `due`.
    Waiting { due: Instant },
}

impl Default for ProgressFloor {
    fn default() -> ProgressFloor {
        ProgressFloor::Clear { looked: None }
    }
}

impl ProgressFloor {
    /// Whether the pages that show progress look again for it after a
    /// request at `now` that changed the replica as `since` says. A change of
    /// more has every page look, which shows what waited.
    pub(crate) fn after(&mut self, since: ChangedSince, now: Instant) -> bool {
        let looks = match (since, *self) {
            (ChangedSince::More, _) => {
                *self = ProgressFloor::Clear { looked: Some(now) };
                return false;
            }
            (_, ProgressFloor::Waiting { due }) => due <= now,
            (ChangedSince::Nothing, ProgressFloor::Clear { .. }) => false,
            (ChangedSince::OnlyProgress, ProgressFloor::Clear { looked }) => {
                match looked.map(|at| at + SHOWN_EVERY) {
                    Some(due) if now < due => {
                        *self = ProgressFloor::Waiting { due };
                        false
                    }
                    _ => true,
                }
            }
        };
        if looks {
            *self = ProgressFloor::Clear { looked: Some(now) };
        }
        looks
    }

    /// When a count left waiting is due; `None` while none waits.
    pub(crate) fn next_wake(self) -> Option<Instant> {
        match self {
            ProgressFloor::Clear { .. } => None,
            ProgressFloor::Waiting { due } => Some(due),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Duration = Duration::from_millis(500);

    #[test]
    fn the_first_count_shows_at_once_and_the_next_waits_out_the_floor() {
        let start = Instant::now();
        let mut floor = ProgressFloor::default();
        assert!(floor.after(ChangedSince::OnlyProgress, start));
        assert_eq!(floor.next_wake(), None);

        assert!(!floor.after(ChangedSince::OnlyProgress, start + HALF));
        let due = start + SHOWN_EVERY;
        assert_eq!(floor.next_wake(), Some(due));
        assert!(!floor.after(ChangedSince::OnlyProgress, due - HALF / 2));
        assert!(!floor.after(ChangedSince::Nothing, due - HALF / 4));

        // The wake, or any request, at the time it is due.
        assert!(floor.after(ChangedSince::Nothing, due));
        assert_eq!(floor.next_wake(), None);
        assert!(!floor.after(ChangedSince::Nothing, due + HALF));
    }

    #[test]
    fn a_count_after_a_quiet_floor_shows_at_once() {
        let start = Instant::now();
        let mut floor = ProgressFloor::default();
        floor.after(ChangedSince::OnlyProgress, start);
        assert!(floor.after(ChangedSince::OnlyProgress, start + SHOWN_EVERY));
        assert!(floor.after(ChangedSince::OnlyProgress, start + 5 * SHOWN_EVERY));
    }

    /// Every page looks at another change: what waited shows with it, and
    /// the floor counts from then.
    #[test]
    fn another_change_shows_what_waited() {
        let start = Instant::now();
        let mut floor = ProgressFloor::default();
        floor.after(ChangedSince::OnlyProgress, start);
        floor.after(ChangedSince::OnlyProgress, start + HALF);
        assert!(!floor.after(ChangedSince::More, start + HALF));
        assert_eq!(floor.next_wake(), None, "nothing waits");

        let early = start + SHOWN_EVERY;
        assert!(!floor.after(ChangedSince::OnlyProgress, early));
        assert_eq!(floor.next_wake(), Some(start + HALF + SHOWN_EVERY));
    }
}

/// How many changes the core has made since it opened, and how many of them
/// only moved a running download's count of bytes ([`Core::change_count`]).
/// Read twice, the two counts say what changed between the reads.
///
/// [`Core::change_count`]: crate::Core::change_count
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeCount {
    /// Every change: [`Core::changes`](crate::Core::changes).
    all: u64,
    /// The changes among `all` that wrote a blob still downloading into the
    /// same file ([`BlobStatus::only_progress_to`]).
    ///
    /// [`BlobStatus::only_progress_to`]: super::BlobStatus::only_progress_to
    progress: u64,
}

/// What the changes between two reads of a [`ChangeCount`] came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangedSince {
    /// None.
    Nothing,
    /// Each one only moved a running download's count of bytes: what any
    /// view shows is the same but for that count.
    OnlyProgress,
    /// At least one changed something else.
    More,
}

impl ChangeCount {
    pub(crate) fn new(all: u64, progress: u64) -> ChangeCount {
        ChangeCount { all, progress }
    }

    /// The number of the last change it counts.
    pub(crate) fn all(self) -> u64 {
        self.all
    }

    /// What the changes made since `before`, an earlier read of the same
    /// core, came to.
    pub fn since(self, before: ChangeCount) -> ChangedSince {
        let all = self.all.wrapping_sub(before.all);
        let progress = self.progress.wrapping_sub(before.progress);
        if all == 0 {
            ChangedSince::Nothing
        } else if all == progress {
            ChangedSince::OnlyProgress
        } else {
            ChangedSince::More
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_that_all_moved_progress_are_only_progress() {
        let before = ChangeCount::new(5, 2);
        assert_eq!(before.since(before), ChangedSince::Nothing);
        let three_counts = ChangeCount::new(8, 5);
        assert_eq!(three_counts.since(before), ChangedSince::OnlyProgress);
    }

    #[test]
    fn one_other_change_among_them_is_more() {
        let before = ChangeCount::new(5, 2);
        assert_eq!(ChangeCount::new(8, 4).since(before), ChangedSince::More);
        assert_eq!(ChangeCount::new(6, 2).since(before), ChangedSince::More);
    }
}

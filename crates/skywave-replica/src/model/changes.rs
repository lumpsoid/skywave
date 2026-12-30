use std::collections::HashMap;

use skywave_proto::SessionId;

use super::{ChangeCount, Touched};

/// The core's count of its changes since it opened, and which of them last
/// touched each session.
#[derive(Debug, Default)]
pub(crate) struct Changes {
    /// Every change, which numbers them: the last one's number. One that
    /// touched nothing ([`Touched::Nothing`]) is not counted.
    all: u64,
    /// Those that only moved a running download's count of bytes.
    progress: u64,
    /// The last change that touched everything.
    everything: u64,
    /// The last change that touched each session, of those since
    /// `everything`: an older one says nothing more. So a session that goes,
    /// which touches everything, leaves no entry behind.
    sessions: HashMap<SessionId, u64>,
}

impl Changes {
    /// Counts a change that touched `touched`.
    pub(crate) fn count(&mut self, touched: Touched) {
        if touched == Touched::Nothing {
            return;
        }
        self.all += 1;
        match touched {
            Touched::Nothing => {}
            Touched::Everything => {
                self.everything = self.all;
                self.sessions.clear();
            }
            Touched::Sessions(sessions) => {
                let touched = sessions.into_iter().map(|id| (id, self.all));
                self.sessions.extend(touched);
            }
        }
    }

    /// The change about to be counted only moves a running download's count.
    pub(crate) fn only_progress(&mut self) {
        self.progress += 1;
    }

    /// The counts as of now.
    pub(crate) fn read(&self) -> ChangeCount {
        ChangeCount::new(self.all, self.progress)
    }

    /// Whether a change after `before` was read touched session `id`.
    pub(crate) fn touched_since(&self, id: SessionId, before: ChangeCount) -> bool {
        let last = self.sessions.get(&id).copied().unwrap_or(self.everything);
        last > before.all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only(id: SessionId) -> Touched {
        Touched::Sessions([id].into())
    }

    #[test]
    fn a_change_of_one_session_touches_no_other() {
        let (one, other) = (SessionId::new(), SessionId::new());
        let mut changes = Changes::default();
        let before = changes.read();
        changes.count(only(one));
        assert!(changes.touched_since(one, before));
        assert!(!changes.touched_since(other, before));

        let seen = changes.read();
        assert!(!changes.touched_since(one, seen), "seen already");
        changes.count(only(other));
        assert!(!changes.touched_since(one, seen));
        assert!(changes.touched_since(one, before), "not seen since before");
    }

    #[test]
    fn a_change_of_everything_touches_every_session_and_keeps_none() {
        let (one, other) = (SessionId::new(), SessionId::new());
        let mut changes = Changes::default();
        changes.count(only(one));
        let seen = changes.read();
        changes.count(Touched::Everything);
        assert!(changes.touched_since(one, seen));
        assert!(changes.touched_since(other, seen));
        assert!(changes.sessions.is_empty(), "the map stays bounded");

        let seen = changes.read();
        changes.count(only(other));
        assert!(!changes.touched_since(one, seen));
    }
}

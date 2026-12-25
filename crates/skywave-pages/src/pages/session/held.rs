//! What the page holds of one session besides the replica's and the
//! composer: its timeline, shell runs, app screen and reading, all of one
//! session, kept and replaced together.

use skywave_replica::SessionId;

use super::app_screen::ScreenPicks;
use super::reading::Reading;
use super::shell::ShellRuns;
use super::timeline::Timeline;

/// What the page holds of the session it was last open on: kept over a close,
/// a cover and the views of that session, replaced when it opens on another.
#[derive(Debug)]
pub(super) struct Held {
    session: SessionId,
    pub(super) timeline: Timeline,
    pub(super) shell: ShellRuns,
    pub(super) screen: ScreenPicks,
    pub(super) reading: Reading,
}

impl Held {
    /// The session it is of.
    pub(super) fn session(&self) -> SessionId {
        self.session
    }
}

/// What `slot` holds of `session`, in place of another session's, whose app
/// screen field's revision it carries on, so a send typed at the old one fits
/// no new field.
pub(super) fn held_of(slot: &mut Option<Held>, session: SessionId) -> &mut Held {
    let text_rev = match slot.take() {
        Some(kept) if kept.session == session => return slot.insert(kept),
        Some(other) => other.screen.text_rev() + 1,
        None => 1,
    };
    slot.insert(Held {
        session,
        timeline: Timeline::new(),
        shell: ShellRuns::new(),
        screen: ScreenPicks::new(text_rev),
        reading: Reading::new(session),
    })
}

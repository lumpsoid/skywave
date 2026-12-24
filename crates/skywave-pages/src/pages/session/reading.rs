//! What the user has read of the session the page shows: the read mark,
//! throttled by present's [`ReadMarker`] while the newest row of the
//! session's own Chat view is on screen, and forced when the page leaves the
//! session or the app goes away.

use std::time::Instant;

use skywave_present::policy::ReadMarker;
use skywave_replica::{CallId, SessionId};

use super::{SessionModules, SessionPage, SessionScreen, Shown, State, ViewKind};

/// How far the session the page was last open on is read, and whether the
/// head shows its newest row. Kept over a close and a cover, so the throttle
/// holds; another session's takes its place when the page opens on it.
#[derive(Debug)]
pub(super) struct Reading {
    session: SessionId,
    marker: ReadMarker,
    /// The newest row of the session's own timeline is on screen, as the head
    /// said last.
    following: bool,
}

impl Reading {
    /// `session`'s, its newest row not said to be on screen yet.
    pub(super) fn new(session: SessionId) -> Reading {
        Reading {
            session,
            marker: ReadMarker::new(session),
            following: false,
        }
    }

    pub(super) fn session(&self) -> SessionId {
        self.session
    }
}

impl SessionPage {
    /// Takes what the head says of the timeline of `session`: whether its
    /// newest row is on screen. A subagent's view (`subagent`) says nothing of
    /// the session's own news, and a session the page was not last open on (a
    /// late intent) changes nothing. Marks nothing itself:
    /// [`SessionPage::mark_due`] does.
    pub fn set_following(&mut self, session: SessionId, subagent: Option<CallId>, following: bool) {
        if subagent.is_some() {
            return;
        }
        if let Some(reading) = self
            .reading
            .as_mut()
            .filter(|reading| reading.session == session)
        {
            reading.following = following;
        }
    }

    /// Marks the session the page shows read through its newest event, while
    /// the newest row of its own Chat view is on screen: at once for its first
    /// mark, else at most once per present's `READ_MARK_EVERY` by `now`. True
    /// once a mark is dispatched; a mark the core refuses is logged.
    pub fn mark_due(&mut self, now: Instant, modules: SessionModules<'_>) -> bool {
        self.mark_read(now, false, modules)
    }

    /// [`SessionPage::mark_due`], unthrottled with `force`: the page leaves the
    /// session, or the app goes away.
    pub(super) fn mark_read(
        &mut self,
        now: Instant,
        force: bool,
        modules: SessionModules<'_>,
    ) -> bool {
        let Some((session, on_screen)) = self.read_view() else {
            return false;
        };
        let Some(last_seq) = modules.core.session_last_seq(session) else {
            return false;
        };
        let Some(reading) = &mut self.reading else {
            return false;
        };
        let Some(action) = reading.marker.mark(now, last_seq, on_screen, force) else {
            return false;
        };
        if let Err(error) = modules.core.dispatch(action) {
            tracing::warn!(%error, "the session not marked read");
            return false;
        }
        true
    }

    /// When [`SessionPage::mark_due`] has a mark to make: `now` for a first
    /// one; `None` while there is nothing to mark.
    pub(super) fn read_wake(&self, now: Instant, modules: SessionModules<'_>) -> Option<Instant> {
        let (session, on_screen) = self.read_view()?;
        let last_seq = modules.core.session_last_seq(session)?;
        self.reading
            .as_ref()?
            .marker
            .next_wake(now, last_seq, on_screen)
    }

    /// The session the page is open on, while it reads it, and whether the
    /// newest row of its own Chat view is on screen: the last screen given
    /// shows that view, and the head says its newest row is in sight.
    fn read_view(&self) -> Option<(SessionId, bool)> {
        let State::Open { session, shown, .. } = &self.state else {
            return None;
        };
        let reading = self
            .reading
            .as_ref()
            .filter(|reading| reading.session == *session)?;
        let chat = matches!(
            &**shown,
            Some(SessionScreen {
                shown: Shown::Session {
                    view: ViewKind::Chat,
                    ..
                },
                ..
            })
        );
        Some((*session, reading.following && chat))
    }
}

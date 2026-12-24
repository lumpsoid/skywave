//! The head: core's latest snapshot plus what the GUI head keeps itself
//! (present's policies, what was sent to Dart), driven the way the TUI drives them. Snapshots, intents, dispatch
//! results and wake-ups go in; signals for Dart and actions for the
//! dispatcher come out, in order. No rinf and no clock here: the loop in
//! `run` sends what comes out, and time comes in as a [`Clock`].

use std::time::Instant;

use skywave_pages::preferences::{NotificationSwitches, Preferences};
use skywave_present::policy::{AlertWatcher, IdleWatcher, ReadMarker, ShellAlertWatcher};
use skywave_replica::{Action, Screen, SessionId, SessionView, ViewState};

use crate::dispatcher::{Dispatched, Tag};
#[cfg(test)]
use crate::lifecycle::Target;
use crate::lifecycle::{Awake, Call, Moved};
use crate::notify::{Kind, NotificationIds};
use crate::signals::{GuiIntent, NotifyKind, PlatformEffect, ScreenUpdate};

use crate::{intents, screen};

/// The time a step happens at, monotonic, for the policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub now: Instant,
}

impl Clock {
    /// Now.
    pub fn read() -> Clock {
        Clock {
            now: Instant::now(),
        }
    }

    /// `d` later.
    #[cfg(test)]
    pub fn after(self, d: std::time::Duration) -> Clock {
        Clock { now: self.now + d }
    }
}

/// Something a step asks for, in the order it must happen.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Screen(ScreenUpdate),
    Effect(PlatformEffect),
    /// Hand `action` to the dispatcher with `tag`.
    Dispatch(Tag, Action),
    /// Pause the engine's network loops (`SyncEngine::suspend`).
    Suspend,
    /// Start them again (`Core::resume`).
    Resume,
}

/// The open session's head-side state.
#[derive(Debug)]
struct SessionHead {
    id: SessionId,
    marker: ReadMarker,
    /// The newest row is on screen (Dart says so).
    following: bool,
}

impl SessionHead {
    fn new(view: &SessionView) -> SessionHead {
        SessionHead {
            id: view.id,
            marker: ReadMarker::new(view.id),
            following: false,
        }
    }

    /// The newest row of the main view is on screen: a subagent's view
    /// says nothing of the main view's news, and a page over the session
    /// hides it, so nothing is read there.
    fn following(&self, view: &SessionView) -> bool {
        self.following && view.subagent.is_none() && !view.covered
    }
}

/// What Dart was sent last, so only changes go out.
#[derive(Debug, Default)]
struct Sent {
    screen: Option<ScreenUpdate>,
}

/// The preferences the head reads, as the worker last told it. Goes with the
/// alerts it posts, which read them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadPreferences {
    /// Which alerts become system notifications.
    pub notifications: NotificationSwitches,
}

impl HeadPreferences {
    pub fn of(preferences: &Preferences) -> HeadPreferences {
        HeadPreferences {
            notifications: preferences.notifications(),
        }
    }
}

impl Default for HeadPreferences {
    fn default() -> HeadPreferences {
        HeadPreferences {
            notifications: NotificationSwitches::ON,
        }
    }
}

/// The GUI head's state. See the module docs.
#[derive(Debug, Default)]
pub struct Head {
    view: Option<ViewState>,
    alerts: Option<AlertWatcher>,
    /// From 0, not from the first snapshot: a run that finished in a
    /// catch-up before it is still news.
    shell_alerts: ShellAlertWatcher,
    /// From 0, like `shell_alerts`.
    idle_alerts: IdleWatcher,
    /// Each session's system notification ids.
    notifications: NotificationIds,
    next_tag: Tag,
    session: Option<SessionHead>,
    sent: Sent,
    /// Who holds the link: whether the core runs.
    awake: Awake,
    preferences: HeadPreferences,
}

impl Head {
    /// A head that starts with `awake`'s holders rather than on screen:
    /// the one a hub failure off screen restarts, while the service still
    /// runs and Dart reports no move.
    pub fn holding(preferences: HeadPreferences, awake: Awake) -> Head {
        Head {
            preferences,
            awake,
            ..Head::default()
        }
    }

    /// A head for `target` rather than the one built for.
    #[cfg(test)]
    pub(crate) fn with_target(target: Target) -> Head {
        Head::holding(HeadPreferences::default(), Awake::new(target))
    }

    pub(crate) fn awake(&self) -> &Awake {
        &self.awake
    }

    /// The worker stored a preference.
    pub fn on_preferences(&mut self, preferences: HeadPreferences) {
        self.preferences = preferences;
    }

    /// A snapshot from the core.
    pub fn on_view(&mut self, view: ViewState, clock: Clock) -> Vec<Out> {
        let mut out = Vec::new();
        match &mut self.alerts {
            // The first snapshot's approvals need no alert.
            None => self.alerts = Some(AlertWatcher::new(&view.attention)),
            Some(alerts) => {
                let update = alerts.observe(&view.attention);
                for session in update.cleared {
                    out.push(Out::Effect(PlatformEffect::Dismiss {
                        id: self.notifications.id(session, Kind::Approval),
                    }));
                }
                // An alert whose approvals were all answered by the same
                // snapshot names no session: nothing is left to show.
                if let Some((alert, session)) = update
                    .alert
                    .and_then(|alert| alert.session_id.map(|s| (alert, s)))
                    && self.preferences.notifications.all
                    && self.preferences.notifications.approvals
                {
                    out.push(Out::Effect(PlatformEffect::Notify {
                        id: self.notifications.id(session, Kind::Approval),
                        body: alert.notice(),
                        title: alert.title.unwrap_or_default(),
                        session_id: Some(session.0.to_string()),
                        kind: NotifyKind::Approval,
                    }));
                }
            }
        }
        if let Some(notice) = self.shell_alerts.observe(&view.attention)
            && let Some(last) = &view.attention.last_shell
            && self.preferences.notifications.all
            && self.preferences.notifications.shell
        {
            out.push(Out::Effect(PlatformEffect::Notify {
                id: self.notifications.id(last.session_id, Kind::Shell),
                body: notice.notice(),
                title: notice.title,
                session_id: Some(last.session_id.0.to_string()),
                kind: NotifyKind::Shell,
            }));
        }
        let update = self.idle_alerts.observe(&view.attention);
        for session in update.cleared {
            out.push(Out::Effect(PlatformEffect::Dismiss {
                id: self.notifications.id(session, Kind::Idle),
            }));
        }
        for notice in update
            .notices
            .into_iter()
            .filter(|_| self.preferences.notifications.all && self.preferences.notifications.idle)
        {
            out.push(Out::Effect(PlatformEffect::Notify {
                id: self.notifications.id(notice.session_id, Kind::Idle),
                body: notice.notice(),
                title: notice.title,
                session_id: Some(notice.session_id.0.to_string()),
                kind: NotifyKind::Idle,
            }));
        }
        self.view = Some(view);
        self.follow_session();
        self.after(clock, &mut out);
        out
    }

    /// A GUI intent.
    pub fn on_intent(&mut self, intent: GuiIntent, clock: Clock) -> Vec<Out> {
        let mut out = Vec::new();
        if let Err(text) = self.intent(intent, clock, &mut out) {
            out.push(Out::Effect(PlatformEffect::Error { text }));
        }
        self.after(clock, &mut out);
        out
    }

    /// The result of a dispatched action.
    pub fn on_dispatched(&mut self, done: Dispatched, clock: Clock) -> Vec<Out> {
        let mut out = Vec::new();
        if let Err(err) = done.result {
            out.push(Out::Effect(PlatformEffect::Error {
                text: err.to_string(),
            }));
        }
        self.after(clock, &mut out);
        out
    }

    /// The wake-up [`Head::next_wake`] asked for (or any other).
    pub fn on_wake(&mut self, clock: Clock) -> Vec<Out> {
        let mut out = Vec::new();
        self.after(clock, &mut out);
        out
    }

    /// The hub is stopping: what must reach the core before it closes, the
    /// open session's unsaved draft and read mark, both forced. Only
    /// dispatches: Dart may be gone already.
    pub fn on_stop(&mut self, clock: Clock) -> Vec<Out> {
        let mut out = Vec::new();
        self.moved(Moved::Closed, clock, &mut out);
        out
    }

    /// When something is due without input: a read mark. `None`: nothing is.
    /// Never the link while offline, nor a shell run's label: nothing about
    /// either counts.
    pub fn next_wake(&self, clock: Clock) -> Option<Instant> {
        self.view.as_ref()?;
        let open = open_session(&self.view)?;
        let session = self.session.as_ref()?;
        session
            .marker
            .next_wake(clock.now, open.last_seq, session.following(open))
    }

    fn intent(
        &mut self,
        intent: GuiIntent,
        clock: Clock,
        out: &mut Vec<Out>,
    ) -> Result<(), String> {
        match intent {
            GuiIntent::AppReady => {
                self.sent = Sent::default();
            }
            GuiIntent::Act { action } => {
                let action = intents::action(action)?;
                self.dispatch_user(action, clock, out);
            }
            GuiIntent::FollowingChanged { following } => {
                if let Some(session) = &mut self.session {
                    session.following = following;
                }
            }
            GuiIntent::OpenHit { session_id, .. } => {
                let session = intents::id("session", &session_id)?;
                self.dispatch_user(Action::OpenSession(session), clock, out);
            }
            GuiIntent::AppBackgrounded => self.moved(Moved::Backgrounded, clock, out),
            GuiIntent::AppForegrounded => self.moved(Moved::Foregrounded, clock, out),
            GuiIntent::BackgroundService { running } => {
                let calls = self.awake.service(running);
                self.call(calls, clock, out);
            }
            // The hub task's, which keeps it from every head.
            GuiIntent::HubFailedSeen { .. } => {}
        }
        Ok(())
    }

    /// Dispatches a user's `action`: leaving the session marks what was seen
    /// read first. The session page saves its own draft.
    fn dispatch_user(&mut self, action: Action, clock: Clock, out: &mut Vec<Out>) -> Tag {
        if ReadMarker::marks_before(&action) {
            self.mark_read(clock, true, out);
        }
        self.dispatch(action, out)
    }

    /// The app left or came back to the screen: what that does to the core
    /// is [`Awake::moved`]'s to say.
    fn moved(&mut self, moved: Moved, clock: Clock, out: &mut Vec<Out>) {
        let calls = self.awake.moved(moved);
        self.call(calls, clock, out);
    }

    /// Makes `calls` in order, so the read mark is queued on the dispatcher
    /// before the suspend.
    fn call(&mut self, calls: Vec<Call>, clock: Clock, out: &mut Vec<Out>) {
        for call in calls {
            match call {
                Call::MarkRead => self.mark_read(clock, true, out),
                Call::Suspend => out.push(Out::Suspend),
                Call::Resume => out.push(Out::Resume),
                Call::Dispatch(action) => {
                    self.dispatch(action, out);
                }
            }
        }
    }

    fn dispatch(&mut self, action: Action, out: &mut Vec<Out>) -> Tag {
        self.next_tag += 1;
        let tag = self.next_tag;
        out.push(Out::Dispatch(tag, action));
        tag
    }

    /// Marks the open session read when [`ReadMarker::mark`] says so.
    fn mark_read(&mut self, clock: Clock, force: bool, out: &mut Vec<Out>) {
        let Some((view, session)) = open_session(&self.view).zip(self.session.as_mut()) else {
            return;
        };
        if let Some(action) =
            session
                .marker
                .mark(clock.now, view.last_seq, session.following(view), force)
        {
            self.dispatch(action, out);
        }
    }

    /// The end of every step: what is due unforced, then what changed for
    /// Dart.
    fn after(&mut self, clock: Clock, out: &mut Vec<Out>) {
        self.mark_read(clock, false, out);
        self.publish(out);
    }

    /// Sends Dart what changed since it was last sent.
    fn publish(&mut self, out: &mut Vec<Out>) {
        let Some(view) = &self.view else {
            return;
        };
        let shown = screen::update(view);
        if self.sent.screen.as_ref() != Some(&shown) {
            self.sent.screen = Some(shown.clone());
            out.push(Out::Screen(shown));
        }
    }

    /// A fresh session head when another session opens; none off a session.
    /// Another view of the same session (a subagent's, or back to the main
    /// view) keeps its head.
    fn follow_session(&mut self) {
        match open_session(&self.view) {
            Some(view) if self.session.as_ref().is_none_or(|s| s.id != view.id) => {
                self.session = Some(SessionHead::new(view));
            }
            Some(_) => {}
            None => self.session = None,
        }
    }
}

/// The open session in `view`, if a session is the screen.
fn open_session(view: &Option<ViewState>) -> Option<&SessionView> {
    match &view.as_ref()?.screen {
        Screen::Session(session) => Some(session),
        _ => None,
    }
}

#[cfg(test)]
#[path = "head_tests.rs"]
mod tests;

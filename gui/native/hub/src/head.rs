//! The head: core's latest snapshot plus what the GUI head keeps itself
//! (present's policies, the open prompt, what was sent to Dart), driven the way the TUI drives them. Snapshots, intents, dispatch
//! results and wake-ups go in; signals for Dart and actions for the
//! dispatcher come out, in order. No rinf and no clock here: the loop in
//! `run` sends what comes out, and time comes in as a [`Clock`].

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use skywave_pages::preferences::{NotificationSwitches, Preferences};
use skywave_present::app_screen::{self as present, Input};
use skywave_present::policy::{
    AlertWatcher, ExpandFetch, IdleWatcher, Jump, ReadMarker, ShellAlertWatcher, TimelineSearch,
    shell_stop,
};
use skywave_present::sections::{ItemKey, call_content, find, main_content, sections, wanted_blob};
use skywave_present::steps;
use skywave_replica::searched_text;
use skywave_replica::{
    Action, BlobState, BlobView, CallId, CommandId, ComposerMode, Entry, Outgoing, Screen, Seq,
    SessionId, SessionView, TimelineItem, ViewState,
};

use crate::chat::parse_steps_key;
use crate::clip::{COPY_MAX, Copied, copy, copy_output};
use crate::dispatcher::{Dispatched, Tag};
use crate::item_row::{BlobHeads, Rows, RuleCandidates, parse_key};
#[cfg(test)]
use crate::lifecycle::Target;
use crate::lifecycle::{Awake, Call, Moved};
use crate::notify::{Kind, NotificationIds};
use crate::screen::{RecreateUi, Ui};
use crate::signals::{
    AppScreenTextResult, AppScreenUpdate, CopyWhat, CreatePromptIntent, GuiIntent, NotifyKind,
    PlatformEffect, ScreenUpdate, SearchUpdate, ShellRunRow, ShellUpdate, TimelineRow,
    TimelineUpdate,
};

use crate::{app_screen, chat, intents, item_row, screen, search, shell};

/// How often running clocks on screen (a tool's elapsed time, how long a
/// message has waited) are brought up to date.
pub const TICK: Duration = Duration::from_secs(1);

/// The time a step happens at: monotonic for the policies, wall-clock
/// (ms since the Unix epoch) for the labels counting against core's
/// wall-clock times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub now: Instant,
    pub wall_ms: i64,
}

impl Clock {
    /// Now.
    pub fn read() -> Clock {
        let wall_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        Clock {
            now: Instant::now(),
            wall_ms,
        }
    }

    /// `d` later.
    #[cfg(test)]
    pub fn after(self, d: Duration) -> Clock {
        Clock {
            now: self.now + d,
            wall_ms: self
                .wall_ms
                .saturating_add(i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
        }
    }
}

/// Something a step asks for, in the order it must happen.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a few at a time, each sent at once; boxing gains nothing"
)]
pub enum Out {
    Screen(ScreenUpdate),
    Timeline(TimelineUpdate),
    Shell(ShellUpdate),
    /// The open session's app screen, whole, when it changed (D65).
    AppScreen(AppScreenUpdate),
    Search(SearchUpdate),
    Effect(PlatformEffect),
    /// Hand `action` to the dispatcher with `tag`.
    Dispatch(Tag, Action),
    /// Pause the engine's network loops (`SyncEngine::suspend`).
    Suspend,
    /// Start them again (`Core::resume`).
    Resume,
}

/// A search hit the user opened (`GuiIntent::OpenHit`), to show in its session.
#[derive(Debug)]
struct Reveal {
    session: SessionId,
    seq: Seq,
    query: String,
    /// The session has been on screen since: leaving it forgets the hit.
    shown: bool,
}

/// What a dispatched action was for, so its result reaches its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// Typed text of the app screen, by the GUI's number for it.
    ScreenText(u32),
    /// The prompt that recreates this refused session.
    Recreate(SessionId),
    /// Anything else; only a failure matters.
    Plain,
}

/// The open session's head-side state.
#[derive(Debug)]
struct SessionHead {
    id: SessionId,
    marker: ReadMarker,
    /// The newest row is on screen (Dart says so).
    following: bool,
    /// The `Agent` call of the subagent shown; `None` in the main view.
    subagent: Option<CallId>,
    /// Items whose content shows whole; only logged items expand.
    expanded: HashSet<Seq>,
    /// What the expanded items download.
    fetch: ExpandFetch,
    /// The runs of steps whose finished steps show, by their first step;
    /// every other run's fold into one row. In memory, as `expanded` is.
    unfolded: HashSet<Seq>,
    search: Option<TimelineSearch>,
    heads: BlobHeads,
    /// The safety rule candidates of each shell call, parsed once.
    candidates: RuleCandidates,
    /// The shell runs whose rows carry their whole output.
    shell_expanded: HashSet<CommandId>,
    outputs: shell::Outputs,
    /// The device the app screen shows, as the user picked it; `None` for
    /// the default device.
    app_screen_device: Option<String>,
}

impl SessionHead {
    fn new(view: &SessionView) -> SessionHead {
        SessionHead {
            id: view.id,
            marker: ReadMarker::new(view.id),
            following: false,
            subagent: view.subagent.as_ref().map(|s| s.call),
            expanded: HashSet::new(),
            fetch: ExpandFetch::new(),
            unfolded: HashSet::new(),
            search: None,
            heads: BlobHeads::default(),
            candidates: RuleCandidates::default(),
            shell_expanded: HashSet::new(),
            outputs: shell::Outputs::default(),
            app_screen_device: None,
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
    /// The session the rows are of, the subagent whose view they are
    /// (`None` for the main view), and the rows.
    timeline: Option<(Option<SessionId>, Option<CallId>, Vec<TimelineRow>)>,
    /// The session the shell runs are of, and the runs.
    shell: Option<(Option<SessionId>, Vec<ShellRunRow>)>,
    /// The app screen last sent, whole.
    app_screen: Option<AppScreenUpdate>,
    search: Option<SearchUpdate>,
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
    pending: HashMap<Tag, Purpose>,
    /// Bumped for every value the hub writes into a Dart field.
    revs: u32,
    /// The answer to the newest typed text of the app screen; `None` while it
    /// waits. Kept here, not in a session's head: the GUI's number for a send
    /// is unique while the app runs, so an answer is never mistaken for
    /// another send's.
    app_screen_text: Option<AppScreenTextResult>,
    /// The number of the newest typed text; only its answer is kept.
    app_screen_text_seq: Option<u32>,
    recreate: Option<RecreateUi>,
    /// The search hit opened last, until its session shows it.
    reveal: Option<Reveal>,
    session: Option<SessionHead>,
    /// The core's data dir, where the attachments are stored; set by `run`
    /// once the core is open.
    data_dir: PathBuf,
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

    /// Where the core keeps its data, under which the attachments are stored.
    pub fn set_data_dir(&mut self, dir: PathBuf) {
        self.data_dir = dir;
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
        // A prompt goes with its screen.
        if let Some(recreate) = &self.recreate {
            let fits =
                matches!(&view.screen, Screen::Session(session) if session.id == recreate.session);
            if !fits {
                self.recreate = None;
            }
        }
        let old_match = open_session(&self.view)
            .zip(self.session.as_ref())
            .and_then(|(view, session)| find(&view.timeline, session.search.as_ref()?.current?));
        self.view = Some(view);
        self.follow_session();
        if let (Some(view), Some(session)) = (open_session(&self.view), &mut self.session)
            && let Some(search) = &mut session.search
        {
            search.refresh(&view.timeline, old_match, searched_text);
        }
        self.reveal_hit();
        self.fetch_expanded(clock, &mut out);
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
        let purpose = self.pending.remove(&done.tag).unwrap_or(Purpose::Plain);
        match purpose {
            Purpose::ScreenText(seq) => {
                // Only the newest send's answer counts; an older one's
                // result arriving late must not replace it.
                if self.app_screen_text_seq == Some(seq) {
                    self.app_screen_text = Some(AppScreenTextResult {
                        seq,
                        queued: done.result.is_ok(),
                    });
                }
            }
            Purpose::Recreate(session) => {
                if done.result.is_ok()
                    && self.recreate.as_ref().is_some_and(|r| r.session == session)
                {
                    self.recreate = None;
                }
            }
            Purpose::Plain => {}
        }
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

    /// When something is due without input: a read mark, a running clock on
    /// screen. `None`: nothing is. Never
    /// the link while offline: nothing about it counts down.
    pub fn next_wake(&self, clock: Clock) -> Option<Instant> {
        self.view.as_ref()?;
        let open = open_session(&self.view);
        let session = self.session.as_ref();
        [
            session
                .zip(open)
                .and_then(|(s, v)| s.marker.next_wake(clock.now, v.last_seq, s.following(v))),
            open.filter(|v| item_row::live(v) || shell::live(v))
                .map(|_| clock.now + TICK),
        ]
        .into_iter()
        .flatten()
        .min()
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
                if matches!(action, Action::OpenSession(_)) {
                    // Asked for since the hit, if one is still to show.
                    self.reveal = None;
                }
                self.dispatch_user(action, Purpose::Plain, clock, out);
            }
            GuiIntent::StopShell { session_id } => {
                let action = open_session(&self.view)
                    .filter(|view| view.id.0.to_string() == session_id)
                    .and_then(shell_stop);
                if let Some(action) = action {
                    self.dispatch_user(action, Purpose::Plain, clock, out);
                }
            }
            GuiIntent::StopShellRun { session_id, run_id } => {
                let run = intents::id("run", &run_id)?;
                let action = open_session(&self.view)
                    .filter(|view| view.id.0.to_string() == session_id)
                    .and_then(|view| shell::run_stop(view, run));
                if let Some(action) = action {
                    self.dispatch_user(action, Purpose::Plain, clock, out);
                }
            }
            GuiIntent::ExpandShellRun { session_id, run_id } => {
                let run: CommandId = intents::id("run", &run_id)?;
                let Some(view) = open_session(&self.view) else {
                    return Ok(());
                };
                let fetch = shell::output_fetch(view, run);
                let Some(session) = self.open_head(&session_id) else {
                    return Ok(());
                };
                session.shell_expanded.insert(run);
                if let Some(fetch) = fetch {
                    self.dispatch_user(fetch, Purpose::Plain, clock, out);
                }
            }
            GuiIntent::CollapseShellRun { session_id, run_id } => {
                let run: CommandId = intents::id("run", &run_id)?;
                if let Some(session) = self.open_head(&session_id) {
                    session.shell_expanded.remove(&run);
                }
            }
            GuiIntent::CopyShellOutput { session_id, run_id } => {
                let run: CommandId = intents::id("run", &run_id)?;
                let copied = open_session(&self.view)
                    .filter(|view| view.id.0.to_string() == session_id)
                    .and_then(|view| view.shell.runs.iter().find(|r| r.run == run))
                    .map(|run| copy_output(run, COPY_MAX));
                if let Some(copied) = copied {
                    self.copied(copied, clock, out)?;
                }
            }
            GuiIntent::AppScreenDevices { session_id } => {
                if self.open_head(&session_id).is_none() {
                    return Ok(());
                }
                let Some(view) = open_session(&self.view) else {
                    return Ok(());
                };
                let action = present::devices(view);
                self.dispatch_user(action, Purpose::Plain, clock, out);
            }
            GuiIntent::AppScreenSelect { session_id, serial } => {
                let Some(session) = self.open_head(&session_id) else {
                    return Ok(());
                };
                session.app_screen_device = Some(serial.clone());
                let Some(view) = open_session(&self.view) else {
                    return Ok(());
                };
                let action = present::capture(view, &serial);
                self.dispatch_user(action, Purpose::Plain, clock, out);
            }
            GuiIntent::AppScreenCapture { session_id } => {
                let Some(session) = self.open_head(&session_id) else {
                    return Ok(());
                };
                let selected = session.app_screen_device.clone();
                let Some(view) = open_session(&self.view) else {
                    return Ok(());
                };
                let Some(device) = app_screen::shown_device(view, selected.as_deref()) else {
                    return Ok(());
                };
                let action = present::capture(view, &device);
                self.dispatch_user(action, Purpose::Plain, clock, out);
            }
            GuiIntent::AppScreenTap {
                session_id,
                capture_id,
                x,
                y,
            } => {
                let input = Input::Tap { x, y };
                self.app_screen_input(&session_id, &capture_id, input, Purpose::Plain, clock, out)?;
            }
            GuiIntent::AppScreenSwipe {
                session_id,
                capture_id,
                from_x,
                from_y,
                to_x,
                to_y,
            } => {
                let input = Input::Swipe {
                    from_x,
                    from_y,
                    to_x,
                    to_y,
                };
                self.app_screen_input(&session_id, &capture_id, input, Purpose::Plain, clock, out)?;
            }
            GuiIntent::AppScreenText {
                session_id,
                capture_id,
                text,
                seq,
            } => {
                let input = Input::Text(text);
                let purpose = Purpose::ScreenText(seq);
                // A new send waits for its own answer; an older one's no
                // longer counts.
                self.app_screen_text_seq = Some(seq);
                self.app_screen_text = None;
                let dispatched =
                    self.app_screen_input(&session_id, &capture_id, input, purpose, clock, out);
                // Not queued: the GUI may send the same text again.
                if !matches!(dispatched, Ok(true)) {
                    self.app_screen_text = Some(AppScreenTextResult { seq, queued: false });
                }
                dispatched?;
            }
            GuiIntent::AppScreenKey {
                session_id,
                capture_id,
                key,
            } => {
                let input = Input::Key(app_screen::key(key));
                self.app_screen_input(&session_id, &capture_id, input, Purpose::Plain, clock, out)?;
            }
            GuiIntent::AppScreenDismiss {
                session_id,
                request_id,
            } => {
                let request: CommandId = intents::id("request", &request_id)?;
                if self.open_head(&session_id).is_none() {
                    return Ok(());
                }
                let discardable = open_session(&self.view).is_some_and(|view| {
                    view.app_screen
                        .requests
                        .iter()
                        .any(|r| r.request == request && r.discardable)
                });
                if discardable {
                    self.dispatch_user(Action::Discard(request), Purpose::Plain, clock, out);
                }
            }
            GuiIntent::SaveSnippet { key, name } => {
                let key = parse_key(&key)?;
                let text = open_session(&self.view)
                    .and_then(|view| prompt(&view.timeline[find(&view.timeline, key)?]))
                    .map(str::to_owned);
                if let Some(text) = text {
                    self.save_snippet(name, text, ComposerMode::Agent, clock, out);
                }
            }
            GuiIntent::SaveShellCommand { command, name } => {
                self.save_snippet(name, command, ComposerMode::Shell, clock, out);
            }
            GuiIntent::UnfoldSteps { key } => {
                let seq = parse_steps_key(&key)?;
                if let Some(session) = &mut self.session {
                    session.unfolded.insert(seq);
                }
            }
            GuiIntent::FoldSteps { key } => {
                let seq = parse_steps_key(&key)?;
                if let Some(session) = &mut self.session {
                    session.unfolded.remove(&seq);
                }
            }
            GuiIntent::ShowCall { key } => {
                let item = parse_key(&key)?;
                let run = open_session(&self.view).and_then(|view| {
                    let index = find(&view.timeline, item)?;
                    steps::runs(&view.timeline)
                        .into_iter()
                        .find(|run| run.folds(index))
                });
                let Some(session) = &mut self.session else {
                    return Ok(());
                };
                if let Some(run) = run {
                    session.unfolded.insert(run.key);
                }
                // Expanding again would ask for its blobs again.
                if !logged(item).is_some_and(|seq| session.expanded.contains(&seq)) {
                    self.intent(GuiIntent::ExpandItem { key }, clock, out)?;
                }
            }
            GuiIntent::FollowingChanged { following } => {
                if let Some(session) = &mut self.session {
                    session.following = following;
                }
            }
            GuiIntent::ExpandItem { key } => {
                let Some(seq) = logged(parse_key(&key)?) else {
                    return Ok(());
                };
                let Some(entry) = self.entry(seq) else {
                    return Ok(());
                };
                if sections(entry).is_empty() {
                    return Ok(());
                }
                let entry = entry.clone();
                let Some(session) = &mut self.session else {
                    return Ok(());
                };
                session.expanded.insert(seq);
                // Expanding again asks again: the first blob here, the
                // item's others through `fetch_expanded`.
                if let Some(fetch) = session.fetch.expand(&entry) {
                    self.dispatch_user(fetch, Purpose::Plain, clock, out);
                }
                self.fetch_expanded(clock, out);
            }
            GuiIntent::CollapseItem { key } => {
                if let (Some(seq), Some(session)) = (logged(parse_key(&key)?), &mut self.session) {
                    session.expanded.remove(&seq);
                }
            }
            GuiIntent::DownloadItem { key } => {
                let fetch = logged(parse_key(&key)?)
                    .and_then(|seq| self.entry(seq))
                    .and_then(wanted_blob)
                    .map(|b| Action::DownloadBlob(b.id));
                if let Some(fetch) = fetch {
                    self.dispatch_user(fetch, Purpose::Plain, clock, out);
                }
            }
            GuiIntent::OpenFull { blob_id } => {
                let id = intents::id("blob", &blob_id)?;
                // A shell run's output shows in the app (`ExpandShellRun`).
                let state = open_session(&self.view).and_then(|view| {
                    view.timeline.iter().find_map(|item| match item {
                        TimelineItem::Logged { entry, .. } => sections(entry)
                            .into_iter()
                            .filter_map(|s| s.blob())
                            .chain(message_image_blobs(entry))
                            .find(|b| b.id == id)
                            .map(|b| b.state.clone()),
                        TimelineItem::Pending { .. } | TimelineItem::Change { .. } => None,
                    })
                });
                out.push(Out::Effect(match state {
                    Some(BlobState::Available { path }) => PlatformEffect::OpenFile {
                        path: path.display().to_string(),
                    },
                    _ => PlatformEffect::Notice {
                        text: "not downloaded yet".to_owned(),
                    },
                }));
            }
            GuiIntent::Copy { key, what } => {
                let key = parse_key(&key)?;
                let content = open_session(&self.view).and_then(|view| {
                    let item = &view.timeline[find(&view.timeline, key)?];
                    match what {
                        CopyWhat::Main => main_content(item),
                        CopyWhat::Call => call_content(item),
                    }
                });
                if let Some(content) = content {
                    self.copied(copy(content, COPY_MAX), clock, out)?;
                }
            }
            GuiIntent::SearchStep { older, from_key } => {
                let from = from_key.as_deref().map(parse_key).transpose()?;
                let Some((view, session)) = open_session(&self.view).zip(self.session.as_mut())
                else {
                    return Ok(());
                };
                let Some(search) = &mut session.search else {
                    return Ok(());
                };
                let from = from
                    .and_then(|key| find(&view.timeline, key))
                    .unwrap_or(view.timeline.len().saturating_sub(1));
                search.wrapped = false;
                if let Some(jump) = search.jump(&view.timeline, older, from) {
                    show_match(view, &jump, &mut session.expanded, &mut session.unfolded);
                }
            }
            GuiIntent::SearchClose => {
                if let Some(session) = &mut self.session {
                    session.search = None;
                }
            }
            GuiIntent::OpenHit {
                session_id,
                at,
                query,
            } => {
                let session = intents::id("session", &session_id)?;
                let at = at.as_deref().map(parse_key).transpose()?;
                self.reveal = at.and_then(logged).map(|seq| Reveal {
                    session,
                    seq,
                    query,
                    shown: false,
                });
                self.dispatch_user(Action::OpenSession(session), Purpose::Plain, clock, out);
                // The core may be on that session already, and then sends no
                // new snapshot.
                self.reveal_hit();
                self.fetch_expanded(clock, out);
            }
            GuiIntent::RecreateOpen => {
                let refused = match self.view.as_ref().map(|v| &v.screen) {
                    Some(Screen::Session(session)) => session
                        .creating
                        .as_ref()
                        .filter(|pending| matches!(pending.outgoing, Outgoing::Failed(_)))
                        .cloned(),
                    _ => None,
                };
                if let Some(pending) = refused {
                    self.revs += 1;
                    self.recreate = Some(RecreateUi {
                        session: pending.session_id,
                        rev: self.revs,
                        workdir: pending.workdir,
                        conversation: pending.conversation.unwrap_or_default(),
                        worktree: pending.worktree.unwrap_or_default(),
                    });
                }
            }
            GuiIntent::Recreate { intent } => self.recreate(intent, clock, out),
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

    /// Carries out what a copy came to: the clipboard and a notice, or the
    /// download it needs first; an unreadable file is the error returned.
    fn copied(&mut self, copied: Copied, clock: Clock, out: &mut Vec<Out>) -> Result<(), String> {
        match copied {
            Copied::Text { text, notice } => {
                out.push(Out::Effect(PlatformEffect::CopyToClipboard { text }));
                out.push(Out::Effect(PlatformEffect::Notice { text: notice }));
            }
            Copied::Fetch { fetch, notice } => {
                if let Some(id) = fetch {
                    self.dispatch_user(Action::DownloadBlob(id), Purpose::Plain, clock, out);
                }
                out.push(Out::Effect(PlatformEffect::Notice { text: notice }));
            }
            Copied::Refused(text) => out.push(Out::Effect(PlatformEffect::Notice { text })),
            Copied::Failed(text) => return Err(text),
        }
        Ok(())
    }

    /// Dispatches a user's `action`: leaving the session marks what was seen
    /// read first. The session page saves its own draft.
    fn dispatch_user(
        &mut self,
        action: Action,
        purpose: Purpose,
        clock: Clock,
        out: &mut Vec<Out>,
    ) -> Tag {
        if ReadMarker::marks_before(&action) {
            self.mark_read(clock, true, out);
        }
        self.dispatch(action, purpose, out)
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
                    self.dispatch(action, Purpose::Plain, out);
                }
            }
        }
    }

    fn dispatch(&mut self, action: Action, purpose: Purpose, out: &mut Vec<Out>) -> Tag {
        self.next_tag += 1;
        let tag = self.next_tag;
        self.pending.insert(tag, purpose);
        out.push(Out::Dispatch(tag, action));
        tag
    }

    /// Keeps `text` as a snippet named `name` and says so; blank text is
    /// the core's to refuse, and not worth a word.
    fn save_snippet(
        &mut self,
        name: String,
        text: String,
        kind: ComposerMode,
        clock: Clock,
        out: &mut Vec<Out>,
    ) {
        if text.trim().is_empty() {
            return;
        }
        self.dispatch_user(
            Action::SaveSnippet { name, text, kind },
            Purpose::Plain,
            clock,
            out,
        );
        out.push(Out::Effect(PlatformEffect::Notice {
            text: match kind {
                ComposerMode::Agent => "saved as a snippet",
                ComposerMode::Shell => "saved as a command",
            }
            .to_owned(),
        }));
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
            self.dispatch(action, Purpose::Plain, out);
        }
    }

    /// Marks the query of the search hit opened last in its session, and jumps
    /// to its item, once the session shows its whole main timeline: until the
    /// core has opened it, a snapshot of it may still show a subagent, or one
    /// context only. The hit is forgotten once its session is left.
    fn reveal_hit(&mut self) {
        let Some(reveal) = &mut self.reveal else {
            return;
        };
        let open = open_session(&self.view).zip(self.session.as_mut());
        let Some((view, session)) = open.filter(|(view, _)| view.id == reveal.session) else {
            // A snapshot of the screen before says nothing yet.
            if reveal.shown {
                self.reveal = None;
            }
            return;
        };
        reveal.shown = true;
        if view.timeline.is_empty() || view.subagent.is_some() || view.viewing.is_some() {
            return;
        }
        let mut search = TimelineSearch::new();
        search.edit(
            &view.timeline,
            |text| text.clone_from(&reveal.query),
            searched_text,
        );
        if let Some(index) = find(&view.timeline, ItemKey::Logged(reveal.seq))
            && let Some(jump) = search.jump(&view.timeline, None, index)
        {
            show_match(view, &jump, &mut session.expanded, &mut session.unfolded);
        }
        session.search = Some(search);
        self.reveal = None;
    }

    /// Downloads what the expanded items need and was not asked for yet
    /// ([`ExpandFetch`]), including what arrived while an item was open.
    fn fetch_expanded(&mut self, clock: Clock, out: &mut Vec<Out>) {
        let Some((view, session)) = open_session(&self.view).zip(self.session.as_mut()) else {
            return;
        };
        for fetch in session.fetch.due(&view.timeline, &session.expanded) {
            self.dispatch_user(fetch, Purpose::Plain, clock, out);
        }
    }

    /// The end of every step: what is due unforced, then what changed for
    /// Dart.
    fn after(&mut self, clock: Clock, out: &mut Vec<Out>) {
        self.mark_read(clock, false, out);
        self.publish(clock, true, out);
    }

    /// Sends Dart what changed since it was last sent; the timeline and the
    /// search only if `rows` may have changed.
    fn publish(&mut self, clock: Clock, rows: bool, out: &mut Vec<Out>) {
        let Some(view) = &self.view else {
            return;
        };
        let open = open_session(&self.view);
        let ui = Ui {
            recreate: self.recreate.as_ref(),
        };
        let shown = screen::update(view, ui);
        if self.sent.screen.as_ref() != Some(&shown) {
            self.sent.screen = Some(shown.clone());
            out.push(Out::Screen(shown));
        }
        if !rows {
            return;
        }

        let (id, call, rows) = match (open, &mut self.session) {
            (Some(view), Some(session)) => (
                Some(view.id),
                view.subagent.as_ref().map(|s| s.call),
                chat::rows(
                    view,
                    &session.expanded,
                    &session.unfolded,
                    &mut session.heads,
                    &mut session.candidates,
                    &self.data_dir,
                    clock.wall_ms,
                ),
            ),
            _ => (None, None, Rows::default()),
        };
        // Another view's rows are another list: a snapshot, not a diff.
        let updates = match &self.sent.timeline {
            Some((sent_id, sent_call, old)) if (*sent_id, *sent_call) == (id, call) => {
                item_row::diff(old, &rows)
            }
            _ => None,
        };
        match updates {
            Some(updates) => out.extend(updates.into_iter().map(Out::Timeline)),
            None => out.push(Out::Timeline(TimelineUpdate::Snapshot {
                session_id: id.map(|id| id.0.to_string()),
                items: rows.rows.clone(),
            })),
        }
        let found = match (open, self.session.as_ref().and_then(|s| s.search.as_ref())) {
            (Some(view), Some(search)) => search::update(search, view, &rows.rows),
            _ => search::closed(),
        };
        self.sent.timeline = Some((id, call, rows.rows));
        if self.sent.search.as_ref() != Some(&found) {
            self.sent.search = Some(found.clone());
            out.push(Out::Search(found));
        }

        // The runs are the session's whichever view of it shows.
        let runs = match (open, &mut self.session) {
            (Some(view), Some(session)) => shell::rows(
                view,
                &session.shell_expanded,
                &mut session.outputs,
                clock.wall_ms,
            ),
            _ => Vec::new(),
        };
        let updates = match &self.sent.shell {
            Some((sent_id, old)) if *sent_id == id => shell::diff(old, &runs),
            _ => None,
        };
        match updates {
            Some(updates) => out.extend(updates.into_iter().map(Out::Shell)),
            None => out.push(Out::Shell(ShellUpdate::Snapshot {
                session_id: id.map(|id| id.0.to_string()),
                runs: runs.clone(),
            })),
        }
        self.sent.shell = Some((id, runs));

        // The app screen goes out whole, when it changed; a head with no
        // session open sends the empty screen.
        let mut app = match (open, &self.session) {
            (Some(view), Some(session)) => {
                app_screen::update(Some(view), session.app_screen_device.as_deref())
            }
            _ => app_screen::update(None, None),
        };
        app.text_result = self.app_screen_text;
        if self.sent.app_screen.as_ref() != Some(&app) {
            self.sent.app_screen = Some(app.clone());
            out.push(Out::AppScreen(app));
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
            Some(view) => {
                if let Some(session) = &mut self.session {
                    session.subagent = view.subagent.as_ref().map(|s| s.call);
                }
            }
            None => self.session = None,
        }
    }

    /// The open session's head, if `session_id` names it.
    fn open_head(&mut self, session_id: &str) -> Option<&mut SessionHead> {
        self.session
            .as_mut()
            .filter(|s| s.id.0.to_string() == session_id)
    }

    /// An input to the app screen's device of the open session, aimed at
    /// `capture_id`, with `purpose` for its result. An aim that is no longer
    /// the device's latest capture is said so; blank text types nothing.
    /// Returns whether it dispatched.
    fn app_screen_input(
        &mut self,
        session_id: &str,
        capture_id: &str,
        input: Input,
        purpose: Purpose,
        clock: Clock,
        out: &mut Vec<Out>,
    ) -> Result<bool, String> {
        let aim: CommandId = intents::id("capture", capture_id)?;
        let Some(session) = self.open_head(session_id) else {
            return Ok(false);
        };
        let selected = session.app_screen_device.clone();
        let blank = matches!(&input, Input::Text(text) if text.trim().is_empty());
        let Some(view) = open_session(&self.view) else {
            return Ok(false);
        };
        let Some(device) = app_screen::shown_device(view, selected.as_deref()) else {
            return Ok(false);
        };
        match present::input(view, &device, aim, input) {
            Some(action) => {
                self.dispatch_user(action, purpose, clock, out);
                Ok(true)
            }
            None if blank => Ok(false),
            None => {
                let text = match view.app_screen.latest(&device) {
                    None => Some("capture the screen first"),
                    Some(latest) if latest.capture != aim => {
                        Some("the screen changed; aim again on the new capture")
                    }
                    Some(_) => None,
                };
                if let Some(text) = text {
                    out.push(Out::Effect(PlatformEffect::Notice {
                        text: text.to_owned(),
                    }));
                }
                Ok(false)
            }
        }
    }

    /// The open session's logged entry at `seq`.
    fn entry(&self, seq: Seq) -> Option<&Entry> {
        open_session(&self.view)?
            .timeline
            .iter()
            .find_map(|item| match item {
                TimelineItem::Logged { seq: s, entry, .. } if *s == seq => Some(entry),
                _ => None,
            })
    }

    /// What the user did in the prompt that recreates a refused session. It
    /// completes nothing, so it has no row to move to or enter. An edit of an
    /// older fill changes nothing.
    fn recreate(&mut self, intent: CreatePromptIntent, clock: Clock, out: &mut Vec<Out>) {
        let Some(recreate) = &mut self.recreate else {
            return;
        };
        let line = |text: String| text.chars().filter(|c| !c.is_control()).collect();
        match intent {
            CreatePromptIntent::WorkdirTyped { rev, workdir } if rev == recreate.rev => {
                recreate.workdir = line(workdir);
            }
            CreatePromptIntent::ConversationTyped { rev, conversation } if rev == recreate.rev => {
                recreate.conversation = line(conversation);
            }
            CreatePromptIntent::WorktreeTyped { rev, worktree } if rev == recreate.rev => {
                recreate.worktree = line(worktree);
            }
            CreatePromptIntent::WorkdirTyped { .. }
            | CreatePromptIntent::ConversationTyped { .. }
            | CreatePromptIntent::WorktreeTyped { .. }
            | CreatePromptIntent::Complete
            | CreatePromptIntent::Move { .. }
            | CreatePromptIntent::Enter { .. } => {}
            CreatePromptIntent::Accept => {
                // Blank or unacceptable paths are refused by the core or the
                // server, not here.
                let session_id = recreate.session;
                let action = Action::RecreateSession {
                    session_id,
                    workdir: recreate.workdir.clone(),
                    conversation: Some(recreate.conversation.clone()),
                    worktree: Some(recreate.worktree.clone()),
                };
                self.dispatch_user(action, Purpose::Recreate(session_id), clock, out);
            }
            CreatePromptIntent::Cancel => self.recreate = None,
        }
    }
}

/// The blobs of a logged user message's images; none for any other entry.
fn message_image_blobs(entry: &Entry) -> Vec<&BlobView> {
    match entry {
        Entry::UserMessage { images, .. } => images
            .iter()
            .filter_map(|image| image.content.blob())
            .collect(),
        _ => Vec::new(),
    }
}

/// The open session in `view`, if a session is the screen.
fn open_session(view: &Option<ViewState>) -> Option<&SessionView> {
    match &view.as_ref()?.screen {
        Screen::Session(session) => Some(session),
        _ => None,
    }
}

/// A message the user wrote, logged or still on its way.
fn prompt(item: &TimelineItem) -> Option<&str> {
    match item {
        TimelineItem::Pending { text, .. }
        | TimelineItem::Logged {
            entry: Entry::UserMessage { text, .. },
            ..
        } => Some(text),
        TimelineItem::Logged { .. } | TimelineItem::Change { .. } => None,
    }
}

/// Shows the match a search jumped to: its item expanded when the match
/// shows only expanded, and the run it folds into unfolded.
fn show_match(
    view: &SessionView,
    jump: &Jump,
    expanded: &mut HashSet<Seq>,
    unfolded: &mut HashSet<Seq>,
) {
    if let Some(seq) = jump.expand {
        expanded.insert(seq);
    }
    if let Some(run) = steps::runs(&view.timeline)
        .into_iter()
        .find(|run| run.folds(jump.index))
    {
        unfolded.insert(run.key);
    }
}

/// The seq of a logged item's key; pending messages do not expand.
fn logged(key: ItemKey) -> Option<Seq> {
    match key {
        ItemKey::Logged(seq) => Some(seq),
        ItemKey::Pending(_) => None,
    }
}

#[cfg(test)]
#[path = "head_tests.rs"]
mod tests;

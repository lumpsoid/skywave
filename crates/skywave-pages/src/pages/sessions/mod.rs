//! The session list: the active, the archived or all sessions, those this
//! device is still creating, what the menu of a row does, and the prompt for
//! a new session over the active list.
//!
//! The lists are read from the replica for every screen. Every change is a
//! command stored on this device before the operation returns.
//!
//! - [`new_session`]: the prompt, and the picker of outside conversations
//!   over it: their state and their operations on the page.

mod new_session;
mod rows;
mod wording;

use std::collections::HashSet;
use std::fmt;

use chrono::{DateTime, Local, TimeZone, Utc};
use skywave_present::text::clean_line;
use skywave_replica::{Action, CommandId, Core, ListKind, SessionId, SessionRow, WorktreeSession};

use crate::preferences::{Preferences, PreferencesError};
use new_session::Prompt;

pub use new_session::{
    Directories, Directory, NewSession, OutsideConversation, OutsideConversations,
};
pub use rows::{Creating, DeleteOffer, Group, Note, Row, RowState};

/// What the session list shows.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionsScreen {
    pub list: ListKind,
    /// Back shows the active list first ([`SessionsPage::back`]).
    pub can_go_back: bool,
    /// Laid out as one plain list, not by project.
    pub plain: bool,
    /// Most recently active first.
    pub rows: Vec<Row>,
    /// The same rows by project, for a list laid out by project.
    pub groups: Vec<Group>,
    /// Oldest first; only on the active list, as a new session is active.
    pub creating: Vec<Creating>,
    /// What an empty list says; `None` when it has rows.
    pub empty: Option<String>,
    /// A new session can be started from here.
    pub can_create: bool,
    /// Rows say which of them are archived: only a list that mixes them.
    pub marks_archived: bool,
    /// The prompt for a new session, while it is open over the active list.
    pub new_session: Option<NewSession>,
    /// The session the page's last create made, for the head to open: once,
    /// as each create makes another. Until the page's next `Open`.
    pub opened: Option<SessionId>,
    /// The id a row's New session here gives the session it starts: the
    /// intent sends it back, so a second tap of this screen starts none.
    /// Another once one is started.
    pub next_session: SessionId,
}

/// Where a session is deleted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteFrom {
    ThisDevice,
    /// The server and every device.
    Everywhere,
}

/// Why an intent on the session list failed: the device could not store the
/// change, so nothing was sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionsPageError {
    #[error("“{title}” was not archived: this device could not save the change. Try again.")]
    NotArchived { title: String },
    #[error("“{title}” stays archived: this device could not save the change. Try again.")]
    NotUnarchived { title: String },
    /// Quotes what the user typed, which the page no longer shows.
    #[error(
        "“{title}” keeps its name: this device could not save the new one, “{name}”. Rename it \
         again."
    )]
    NotRenamed { title: String, name: String },
    #[error("“{title}” was not deleted: this device could not save the change. Try again.")]
    NotDeleted { title: String },
    #[error(
        "The worktree of “{title}” stays: this device could not save its removal. Try removing it \
         again."
    )]
    WorktreeNotRemoved { title: String },
    #[error("No session was started in {workdir}: this device could not save it. Try again.")]
    NotCreated { workdir: String },
    #[error("The refused session in {workdir} stays listed: this device could not remove it.")]
    NotDismissed { workdir: String },
    #[error(transparent)]
    Preferences(#[from] PreferencesError),
}

/// The shared modules a session list operation writes, lent for one call.
pub struct SessionsModules<'a> {
    pub core: &'a mut Core,
    pub preferences: &'a mut Preferences,
}

/// The session list page.
#[derive(Debug)]
pub struct SessionsPage<Tz = Local> {
    /// Dates the rows: the device's own zone, or a test's.
    zone: Tz,
    state: State,
    counters: Counters,
    /// The list shown, kept while the page is closed: it opens on the one
    /// it showed last.
    list: ListKind,
    /// The id the next New session here gives its session, offered in every
    /// screen; replaced once a create took it.
    next_session: SessionId,
}

/// The latest numbers handed out, kept over a closed prompt and never used
/// twice: what still comes for an earlier prompt fits no later one.
#[derive(Debug, Default)]
struct Counters {
    /// Of what the page itself wrote into the prompt's fields.
    rev: u32,
    /// Of the listings asked of the server.
    req: u64,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open(Opened),
    Covered(Covered),
}

#[derive(Debug)]
struct Opened {
    /// The `Open` that showed the page; only its own `Close` ends it.
    visit: u32,
    /// The open prompt for a new session; only over the active list.
    prompt: Option<Box<Prompt>>,
    /// The screen last answered with.
    shown: Box<SessionsScreen>,
    /// The session the last create made, once the replica holds it.
    opened: Option<SessionId>,
}

/// What stays of an open page while another of the head's covers it.
#[derive(Debug)]
struct Covered {
    /// The `Open` that showed the page: the next one of the same visit
    /// uncovers it.
    visit: u32,
    /// The prompt that was open, with what was typed in it.
    prompt: Option<Box<Prompt>>,
}

type Answer = Result<Option<SessionsScreen>, SessionsPageError>;

impl<Tz: TimeZone> SessionsPage<Tz>
where
    Tz::Offset: fmt::Display,
{
    /// A closed page whose first New session here gives its session
    /// `next_session`, and whose rows are dated in `zone`.
    pub fn new(next_session: SessionId, zone: Tz) -> Self {
        Self {
            zone,
            state: State::Closed,
            counters: Counters::default(),
            list: ListKind::Active,
            next_session,
        }
    }

    /// Opens the page for `visit` on the list it showed last, the active one
    /// at first. A visit that was covered gets back the prompt it had open.
    pub fn open(
        &mut self,
        visit: u32,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> SessionsScreen {
        let prompt = match std::mem::take(&mut self.state) {
            State::Covered(covered) if covered.visit == visit => covered.prompt,
            State::Covered(_) | State::Open(_) | State::Closed => None,
        };
        let screen = screen(
            core,
            preferences,
            self.list,
            prompt.as_deref(),
            None,
            self.next_session,
            now,
            &self.zone,
        );
        self.state = State::Open(Opened {
            visit,
            prompt,
            shown: Box::new(screen.clone()),
            opened: None,
        });
        screen
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close`
    /// that comes after the next `Open` changes nothing.
    pub fn close(&mut self, visit: u32) {
        let ends = match &self.state {
            State::Open(opened) => opened.visit == visit,
            State::Covered(covered) => covered.visit == visit,
            State::Closed => false,
        };
        if ends {
            self.state = State::Closed;
        }
    }

    /// Covers the page if `visit` is the one it was opened for: until its next
    /// [`SessionsPage::open`] it answers as a closed one, but its open prompt
    /// stays and still takes what the server lists for it. A cover that comes
    /// after the next `Open` changes nothing.
    pub fn cover(&mut self, visit: u32) {
        self.state = match std::mem::take(&mut self.state) {
            State::Open(opened) if opened.visit == visit => State::Covered(Covered {
                visit,
                prompt: opened.prompt,
            }),
            state => state,
        };
    }

    /// Whether the page is open and not covered. Else it answers nothing, so a
    /// caller that must read the time first asks this before it does: a clock
    /// that can't be read then fails no such page.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// Shows `list` instead; the prompt for a new session goes with the active
    /// one. `None` while closed.
    pub fn show(
        &mut self,
        list: ListKind,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let State::Open(opened) = &mut self.state {
            self.list = list;
            if list != ListKind::Active {
                opened.prompt = None;
            }
        }
        self.answer(core, preferences, now)
    }

    /// Goes back to the active list from another; on the active one, changes
    /// nothing (the screen's `can_go_back` is false there). `None` while
    /// closed.
    pub fn back(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        self.show(ListKind::Active, core, preferences, now)
    }

    /// Lays every list out plain, or by project, stored on this device before
    /// this returns. `None` while closed, and then nothing changes.
    pub fn set_plain(&mut self, plain: bool, modules: SessionsModules<'_>, now: i64) -> Answer {
        if self.is_open() {
            modules.preferences.set_plain_list(plain)?;
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Queues archiving `session`, or bringing it back. One that already is
    /// where the tap wants it changes nothing. `None` while closed.
    pub fn set_archived(
        &mut self,
        session: SessionId,
        archived: bool,
        modules: SessionsModules<'_>,
        now: i64,
    ) -> Answer {
        if let Some(row) = self.find(session, modules.core)
            && row.archived != archived
        {
            let action = Action::SetSessionArchived {
                session_id: session,
                archived,
            };
            save(modules.core, action, || {
                let title = clean_line(&row.title);
                if archived {
                    SessionsPageError::NotArchived { title }
                } else {
                    SessionsPageError::NotUnarchived { title }
                }
            })?;
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Queues renaming `session` to `name`; a blank one restores the default
    /// title. A session that is gone changes nothing. `None` while closed.
    pub fn rename(
        &mut self,
        session: SessionId,
        name: String,
        modules: SessionsModules<'_>,
        now: i64,
    ) -> Answer {
        if let Some(row) = self.find(session, modules.core) {
            let action = Action::RenameSession {
                session_id: session,
                name: name.clone(),
            };
            save(modules.core, action, || SessionsPageError::NotRenamed {
                title: clean_line(&row.title),
                name: clean_line(&name),
            })?;
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Deletes `session` from this device, or queues deleting it everywhere.
    /// One that can't be deleted there, or not any more, changes nothing.
    /// `None` while closed.
    pub fn delete(
        &mut self,
        session: SessionId,
        from: DeleteFrom,
        modules: SessionsModules<'_>,
        now: i64,
    ) -> Answer {
        if let Some(row) = self.find(session, modules.core) {
            let (offered, action) = match from {
                DeleteFrom::ThisDevice => (
                    row.deletable,
                    Action::DeleteSessionsLocally {
                        session_ids: vec![session],
                    },
                ),
                DeleteFrom::Everywhere => (
                    row.deletable_everywhere,
                    Action::DeleteSessionEverywhere {
                        session_id: session,
                    },
                ),
            };
            if offered {
                save(modules.core, action, || SessionsPageError::NotDeleted {
                    title: clean_line(&row.title),
                })?;
            }
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Queues the removal of `session`'s worktree. One its row does not offer
    /// to remove (none, gone, or its removal on its way) changes nothing.
    /// `None` while closed.
    pub fn remove_worktree(
        &mut self,
        session: SessionId,
        modules: SessionsModules<'_>,
        now: i64,
    ) -> Answer {
        if self.is_open()
            && let Some(found) = modules
                .core
                .worktree_sessions()
                .into_iter()
                .find(|s| s.id == session)
            && found.removable()
        {
            let action = Action::RemoveWorktree {
                session_id: session,
            };
            save(modules.core, action, || {
                SessionsPageError::WorktreeNotRemoved {
                    title: clean_line(&found.title),
                }
            })?;
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Queues `new`, a new session in `session`'s directory, which the screen
    /// names in `opened` for the head to open, and offers `fresh` as its
    /// `next_session`. `new` is the `next_session` of the screen the user
    /// tapped: a second tap of that screen, or one with no directory, changes
    /// nothing. `None` while closed.
    pub fn create_like(
        &mut self,
        session: SessionId,
        new: SessionId,
        fresh: SessionId,
        modules: SessionsModules<'_>,
        now: i64,
    ) -> Answer {
        if new == self.next_session
            && let Some(row) = self.find(session, modules.core)
            && let Some(workdir) = row.workdir
        {
            let action = Action::CreateSessionLike {
                from: session,
                session_id: new,
            };
            save(modules.core, action, || SessionsPageError::NotCreated {
                workdir: clean_line(&workdir),
            })?;
            self.next_session = fresh;
            self.made(new, modules.core);
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Takes the refused creation `command` off the list. One the screen does
    /// not offer to dismiss changes nothing. `None` while closed.
    pub fn dismiss(
        &mut self,
        command: CommandId,
        modules: SessionsModules<'_>,
        now: i64,
    ) -> Answer {
        if self.is_open()
            && let Some(refused) = rows::creating(&modules.core.sessions(ListKind::Active))
                .into_iter()
                .find(|creating| creating.command == command && creating.dismissable)
        {
            save(modules.core, Action::Discard(command), || {
                SessionsPageError::NotDismissed {
                    workdir: refused.workdir,
                }
            })?;
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Follows the replica's change: an open prompt, paired again, lists its
    /// directories anew and keeps its highlight on a row that can be taken.
    /// So does a covered page's. Nothing while closed.
    pub fn follow(&mut self, core: &Core) {
        if let Some((prompt, counters)) = self.prompt() {
            prompt.follow(core, counters);
        }
    }

    /// The screen after the replica changed or time passed, as
    /// [`SessionsPage::follow`] left the page. `None` while closed or covered,
    /// and when it is the one already shown: a working agent changes the replica all
    /// the time, and its row seldom. Asks for nothing.
    pub fn synced(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        let screen = screen(
            core,
            preferences,
            self.list,
            opened.prompt.as_deref(),
            opened.opened,
            self.next_session,
            now,
            &self.zone,
        );
        if screen == *opened.shown {
            return None;
        }
        *opened.shown = screen.clone();
        Some(screen)
    }

    /// The screen as it stands, taken as shown; `None` while closed or
    /// covered.
    fn answer(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        let screen = screen(
            core,
            preferences,
            self.list,
            opened.prompt.as_deref(),
            opened.opened,
            self.next_session,
            now,
            &self.zone,
        );
        *opened.shown = screen.clone();
        Some(screen)
    }

    /// Names `new` as the session to open, if the replica holds it now: a
    /// create it refused (a device no longer paired, an id it has) makes none.
    fn made(&mut self, new: SessionId, core: &Core) {
        if let State::Open(opened) = &mut self.state
            && core.session_frame(new).is_some()
        {
            opened.opened = Some(new);
        }
    }

    /// `session` on whichever list it is now: another device may have moved it
    /// since the tap. `None` while closed.
    fn find(&self, session: SessionId, core: &Core) -> Option<SessionRow> {
        if !self.is_open() {
            return None;
        }
        core.sessions(ListKind::All)
            .sessions
            .into_iter()
            .find(|row| row.id == session)
    }
}

/// Applies `action`, which stores what it changes; `failure` names what a
/// refused write left undone.
fn save(
    core: &mut Core,
    action: Action,
    failure: impl FnOnce() -> SessionsPageError,
) -> Result<(), SessionsPageError> {
    core.dispatch(action).map_err(|error| {
        tracing::warn!(%error, "cannot save a change made on the session list");
        failure()
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "the page's parts a screen is built of, each borrowed apart"
)]
fn screen<Tz: TimeZone>(
    core: &Core,
    preferences: &Preferences,
    list: ListKind,
    prompt: Option<&Prompt>,
    opened: Option<SessionId>,
    next_session: SessionId,
    now: i64,
    zone: &Tz,
) -> SessionsScreen
where
    Tz::Offset: fmt::Display,
{
    let view = core.sessions(list);
    let removable: HashSet<SessionId> = core
        .worktree_sessions()
        .into_iter()
        .filter(WorktreeSession::removable)
        .map(|session| session.id)
        .collect();
    let now = DateTime::<Utc>::from_timestamp(now, 0).unwrap_or_default();
    SessionsScreen {
        list,
        can_go_back: list != ListKind::Active,
        rows: view
            .sessions
            .iter()
            .map(|row| rows::row(row, removable.contains(&row.id), now, zone))
            .collect(),
        plain: preferences.plain_list(),
        groups: rows::groups(&view.sessions),
        creating: rows::creating(&view),
        empty: wording::empty(&view),
        can_create: list == ListKind::Active,
        marks_archived: list == ListKind::All,
        new_session: prompt.map(|prompt| prompt.view(core, now)),
        opened,
        next_session,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{
        CommandKind, CommandResult, ContextId, Event, EventBatch, EventKind, ImportOutcome,
        RejectReason, Worktree,
    };
    use skywave_replica::{DeviceId, PairedCredentials, PairedLink, Seam, Seq};

    use super::*;

    /// The page as tests build it: dates in UTC, whatever the machine's zone.
    type SessionsPage = super::SessionsPage<Utc>;

    pub(super) fn credentials(device_id: DeviceId) -> PairedCredentials {
        PairedCredentials {
            device_id,
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: "CA".into(),
        }
    }

    /// A paired, online core with no engine, and the page over it.
    pub(super) struct Fixture {
        _dir: tempfile::TempDir,
        pub(super) core: Core,
        pub(super) seam: Seam,
        preferences: Preferences,
        me: DeviceId,
        page: SessionsPage,
        /// The time of the next logged event, and of what the page is asked.
        pub(super) now: i64,
    }

    impl Fixture {
        pub(super) fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            let seam = core.seam();
            let me = DeviceId::new();
            seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials(me))
                .unwrap();
            seam.set_link(PairedLink::Online { latency_ms: 5 });
            Fixture {
                preferences: Preferences::open(core.db(), dir.path(), false),
                _dir: dir,
                core,
                seam,
                me,
                page: SessionsPage::new(SessionId::new(), Utc),
                now: 1_800_000_000,
            }
        }

        fn log(&mut self, session_id: SessionId, kind: EventKind) {
            self.now += 1;
            let event = Event {
                session_id,
                at: DateTime::from_timestamp(self.now, 0).unwrap(),
                command_id: None,
                context: ContextId::first_of(session_id),
                kind,
            };
            self.seam
                .apply_events(&EventBatch {
                    from: Seq(self.seam.cursor().unwrap().0 + 1),
                    events: vec![event],
                })
                .unwrap();
        }

        /// A session in `workdir`, in a worktree of `/srv/app` on `branch`.
        pub(super) fn session(&mut self, workdir: &str, branch: Option<&str>) -> SessionId {
            let id = SessionId::new();
            let created = EventKind::SessionCreated {
                workdir: workdir.into(),
                context_name: "start".into(),
                from: None,
                worktree: branch.map(|branch| Worktree {
                    repo: "/srv/app".into(),
                    branch: branch.into(),
                }),
            };
            self.log(id, created);
            id
        }

        fn archive(&mut self, session: SessionId) {
            let by = self.me;
            self.log(session, EventKind::SessionArchived { archived: true, by });
        }

        /// Opens the page and shows `list` on it.
        pub(super) fn open(&mut self, list: ListKind) -> SessionsScreen {
            let screen = self.page.open(1, &self.core, &self.preferences, self.now);
            if list == screen.list {
                return screen;
            }
            self.page
                .show(list, &self.core, &self.preferences, self.now)
                .unwrap()
        }

        /// What the worker does after the replica changed: the page follows
        /// the change, then answers with its screen if that changed.
        pub(super) fn synced(&mut self) -> Option<SessionsScreen> {
            self.page.follow(&self.core);
            self.page.synced(&self.core, &self.preferences, self.now)
        }

        /// What `operation`, which only reads, answers.
        pub(super) fn reads<T>(
            &mut self,
            operation: impl FnOnce(&mut SessionsPage, &Core, &Preferences, i64) -> T,
        ) -> T {
            operation(&mut self.page, &self.core, &self.preferences, self.now)
        }

        /// What `operation` of the page answers.
        pub(super) fn does(
            &mut self,
            operation: impl FnOnce(&mut SessionsPage, SessionsModules<'_>, i64) -> Answer,
        ) -> Answer {
            operation(
                &mut self.page,
                SessionsModules {
                    core: &mut self.core,
                    preferences: &mut self.preferences,
                },
                self.now,
            )
        }

        /// The commands waiting to be sent, oldest first.
        pub(super) fn queued(&self) -> Vec<CommandKind> {
            let outbox = self.seam.pending_outbox().unwrap();
            outbox.into_iter().map(|e| e.command.kind).collect()
        }

        /// The server refuses the oldest command on its way.
        fn refuse_command(&self) {
            let id = self.seam.pending_outbox().unwrap()[0].command.id;
            self.seam.command_sending(id).unwrap();
            let refused = CommandResult::Rejected {
                reason: RejectReason::ShellRunning,
            };
            self.seam.command_result(id, &refused).unwrap();
        }
    }

    fn ids(screen: &SessionsScreen) -> Vec<SessionId> {
        screen.rows.iter().map(|row| row.id).collect()
    }

    #[test]
    fn each_list_shows_its_sessions_and_only_the_mixed_one_marks_them() {
        let mut f = Fixture::new();
        let old = f.session("/srv/old", None);
        let live = f.session("/srv/live", None);
        f.archive(old);

        let active = f.open(ListKind::Active);
        assert_eq!(ids(&active), [live]);
        assert!(active.can_create && !active.marks_archived);

        let show = |list| {
            move |page: &mut SessionsPage, core: &Core, prefs: &Preferences, now| {
                page.show(list, core, prefs, now).unwrap()
            }
        };
        let archived = f.reads(show(ListKind::Archived));
        assert_eq!(ids(&archived), [old]);
        assert!(!archived.can_create && !archived.marks_archived);

        let all = f.reads(show(ListKind::All));
        assert_eq!(all.rows.len(), 2);
        assert!(!all.can_create && all.marks_archived);
        assert!(all.rows.iter().all(|row| row.archived == (row.id == old)));
    }

    #[test]
    fn the_page_opens_on_the_list_it_showed_last_and_back_shows_the_active_one() {
        let mut f = Fixture::new();
        assert!(!f.open(ListKind::Active).can_go_back);
        assert!(f.open(ListKind::Archived).can_go_back);

        f.page.close(1);
        let reopened = f.reads(|page, core, prefs, now| page.open(2, core, prefs, now));
        assert_eq!(reopened.list, ListKind::Archived);

        let back = f.reads(|page, core, prefs, now| page.back(core, prefs, now));
        let back = back.unwrap();
        assert_eq!((back.list, back.can_go_back), (ListKind::Active, false));
    }

    #[test]
    fn an_empty_list_says_why() {
        let mut f = Fixture::new();
        let says = |f: &mut Fixture, list| f.open(list).empty.unwrap();
        assert_eq!(
            says(&mut f, ListKind::Active),
            "No sessions yet. Start one."
        );
        assert_eq!(says(&mut f, ListKind::Archived), "No archived sessions.");
        assert_eq!(says(&mut f, ListKind::All), "No sessions yet.");
        let only = f.session("/srv/app", None);
        assert_eq!(f.open(ListKind::Active).empty, None);
        f.archive(only);
        assert_eq!(says(&mut f, ListKind::Active), "No active sessions.");
    }

    #[test]
    fn rows_are_in_recency_order_and_their_groups_by_repo() {
        let mut f = Fixture::new();
        let c = f.session("/srv/app", None);
        let b = f.session("/srv/other", None);
        let a = f.session("/srv/app.worktrees/feat-x", Some("feat-x"));
        let screen = f.open(ListKind::Active);
        assert_eq!(ids(&screen), [a, b, c]);
        let group = |key: &str, name: &str, rows: &[usize]| Group {
            key: key.into(),
            name: name.into(),
            rows: rows.to_vec(),
        };
        assert_eq!(
            screen.groups,
            [
                group("/srv/app", "app", &[0, 2]),
                group("/srv/other", "other", &[1]),
            ]
        );
        assert_eq!(screen.rows[0].branch.as_deref(), Some("feat-x"));
        assert_eq!(screen.rows[0].workdir_name.as_deref(), Some("feat-x"));
    }

    #[test]
    fn a_row_says_that_its_history_is_importing_until_it_is_there() {
        let mut f = Fixture::new();
        let id = SessionId::new();
        f.log(
            id,
            EventKind::SessionCreated {
                workdir: "/srv/app".into(),
                context_name: "start".into(),
                from: Some(skywave_proto::SessionOrigin::Agent {
                    conversation: "3f2a".into(),
                }),
                worktree: None,
            },
        );
        let importing = f.open(ListKind::Active).rows[0].importing.clone();
        assert_eq!(importing.as_deref(), Some("importing history…"));
        let outcome = ImportOutcome::Unavailable;
        f.log(id, EventKind::ImportFinished { outcome });
        assert_eq!(f.synced().unwrap().rows[0].importing, None);
    }

    #[test]
    fn archiving_is_queued_once_and_moves_the_row() {
        let mut f = Fixture::new();
        let id = f.session("/srv/app", None);
        f.open(ListKind::Active);
        let screen = f.does(|page, m, now| page.set_archived(id, true, m, now));
        assert_eq!(ids(&screen.unwrap().unwrap()), []);
        // A second tap, on the row as it was.
        f.does(|page, m, now| page.set_archived(id, true, m, now))
            .unwrap();
        assert_eq!(f.queued().len(), 1);
        f.does(|page, m, now| page.set_archived(id, false, m, now))
            .unwrap();
        assert_eq!(ids(&f.open(ListKind::Active)), [id]);
    }

    #[test]
    fn a_rename_shows_at_once_and_says_when_it_was_refused() {
        let mut f = Fixture::new();
        let id = f.session("/srv/app", None);
        assert_eq!(f.open(ListKind::Active).rows[0].rename_initial, "");
        let screen = f
            .does(|page, m, now| page.rename(id, "Flaky test".into(), m, now))
            .unwrap()
            .unwrap();
        let row = &screen.rows[0];
        assert_eq!(
            (&*row.title, &*row.rename_initial),
            ("Flaky test", "Flaky test")
        );
        let queued = Note {
            label: "queued".into(),
            failed: false,
        };
        assert_eq!(row.rename, Some(queued));
        assert_eq!(row.rename_spoken.as_deref(), Some("rename queued"));

        f.refuse_command();
        let row = f.synced().unwrap().rows[0].clone();
        let refused = row.rename.unwrap();
        assert!(refused.failed);
        assert!(refused.label.starts_with("rename failed: "), "{refused:?}");
        assert_eq!(row.rename_spoken, Some(refused.label));
    }

    #[test]
    fn a_session_is_deleted_only_where_its_row_offers_it() {
        let mut f = Fixture::new();
        let id = f.session("/srv/app.worktrees/x", Some("x"));
        let live = f.open(ListKind::Active).rows[0].clone();
        assert_eq!(live.delete, DeleteOffer::None);
        let delete = |f: &mut Fixture, from| {
            f.does(|page, m, now| page.delete(id, from, m, now))
                .unwrap()
                .unwrap()
        };
        assert_eq!(ids(&delete(&mut f, DeleteFrom::ThisDevice)), [id]);

        f.archive(id);
        let row = f.open(ListKind::Archived).rows[0].clone();
        // Its worktree is on disk, so the server would refuse.
        assert_eq!(row.delete, DeleteOffer::Offered { everywhere: false });
        assert_eq!(ids(&delete(&mut f, DeleteFrom::Everywhere)), [id]);
        assert_eq!(f.queued(), []);

        let by = f.me;
        f.log(id, EventKind::WorktreeRemoved { by });
        assert_eq!(
            f.synced().unwrap().rows[0].delete,
            DeleteOffer::Offered { everywhere: true }
        );
        delete(&mut f, DeleteFrom::Everywhere);
        assert_eq!(f.queued(), [CommandKind::DeleteSession { session_id: id }]);
        // Now something waits for it.
        let row = f.open(ListKind::All).rows[0].clone();
        let DeleteOffer::Blocked { reason } = row.delete else {
            panic!("{:?}", row.delete);
        };
        assert!(reason.starts_with("cannot delete "), "{reason}");
    }

    #[test]
    fn deleting_from_this_device_takes_the_row_away_and_sends_nothing() {
        let mut f = Fixture::new();
        let id = f.session("/srv/app", None);
        f.archive(id);
        f.open(ListKind::Archived);
        let screen = f.does(|page, m, now| page.delete(id, DeleteFrom::ThisDevice, m, now));
        assert_eq!(ids(&screen.unwrap().unwrap()), []);
        assert_eq!(f.queued(), []);
    }

    #[test]
    fn a_worktree_is_removable_archived_or_not_and_its_removal_queued_once() {
        let mut f = Fixture::new();
        let plain = f.session("/srv/app", None);
        let id = f.session("/srv/app.worktrees/x", Some("x"));
        let removable = |screen: SessionsScreen| {
            let row = screen.rows.into_iter().find(|row| row.id == id).unwrap();
            (row.removable, row.worktree_removed)
        };
        assert_eq!(removable(f.open(ListKind::Active)), (true, false));
        f.archive(id);
        assert_eq!(removable(f.open(ListKind::Archived)), (true, false));

        let mut shown = None;
        for session in [plain, id, id] {
            shown = f
                .does(|page, m, now| page.remove_worktree(session, m, now))
                .unwrap();
        }
        assert_eq!(f.queued(), [CommandKind::RemoveWorktree { session_id: id }]);
        // While its removal is on its way, the row offers none: a tap would
        // change nothing.
        assert_eq!(removable(shown.unwrap()), (false, false));

        let by = f.me;
        f.log(id, EventKind::WorktreeRemoved { by });
        assert_eq!(removable(f.synced().unwrap()), (false, true));
    }

    #[test]
    fn a_new_session_like_another_is_created_once_and_can_be_dismissed_once_refused() {
        let mut f = Fixture::new();
        let id = f.session("/srv/app", None);
        // Two taps of one screen send its id twice; the second creates none.
        let new = f.open(ListKind::Active).next_session;
        let mut offered = Vec::new();
        for _ in 0..2 {
            let fresh = SessionId::new();
            let shown = f.does(|page, m, now| page.create_like(id, new, fresh, m, now));
            let shown = shown.unwrap().unwrap();
            assert_eq!(shown.opened, Some(new));
            offered.push((fresh, shown.next_session));
        }
        let [(first_fresh, first), (_, second)] = offered[..] else {
            panic!("two answers");
        };
        assert_eq!(first, first_fresh, "the next tap starts another");
        assert_eq!(second, first, "the late tap took none");
        let creating = f.open(ListKind::Active).creating;
        let [waiting] = &creating[..] else {
            panic!("one creation: {creating:?}");
        };
        assert_eq!(waiting.workdir, "/srv/app");
        assert_eq!(waiting.note.label, "waits for the server");
        assert!(!waiting.dismissable && !waiting.note.failed);
        let command = waiting.command;
        // Not offered yet.
        f.does(|page, m, now| page.dismiss(command, m, now))
            .unwrap();
        assert_eq!(f.queued().len(), 1);

        f.refuse_command();
        let refused = f.synced().unwrap().creating[0].clone();
        assert!(refused.dismissable && refused.note.failed);
        let screen = f.does(|page, m, now| page.dismiss(command, m, now));
        assert_eq!(screen.unwrap().unwrap().creating, []);
    }

    #[test]
    fn a_change_the_device_cannot_save_fails_and_leaves_the_list() {
        let mut f = Fixture::new();
        let id = f.session("/srv/app", None);
        let before = f.open(ListKind::Active);
        let title = before.rows[0].title.clone();
        f.core.db().refuse_writes().unwrap();

        let renamed = f.does(|page, m, now| page.rename(id, "New".into(), m, now));
        let error = renamed.unwrap_err();
        assert_eq!(
            error,
            SessionsPageError::NotRenamed {
                title: title.clone(),
                name: "New".into()
            }
        );
        assert!(error.to_string().contains("“New”"), "{error}");
        let archived = f.does(|page, m, now| page.set_archived(id, true, m, now));
        assert_eq!(archived, Err(SessionsPageError::NotArchived { title }));
        assert_eq!(f.synced(), None, "the list shows what the disk holds");
    }

    #[test]
    fn only_a_changed_screen_is_shown_again() {
        let mut f = Fixture::new();
        f.session("/srv/app", None);
        assert_eq!(f.open(ListKind::Active).rows[0].last_activity, "just now");
        assert_eq!(f.synced(), None);
        f.now += 5 * 60;
        assert_eq!(f.synced().unwrap().rows[0].last_activity, "5 min ago");
        assert_eq!(f.synced(), None);
    }

    #[test]
    fn a_closed_page_answers_nothing_and_a_late_close_changes_nothing() {
        let mut f = Fixture::new();
        let id = f.session("/srv/app", None);
        f.open(ListKind::Active);
        f.page.close(2);
        assert!(f.page.is_open());
        f.page.close(1);
        assert_eq!(f.synced(), None);
        let archived = f.does(|page, m, now| page.set_archived(id, true, m, now));
        assert_eq!(archived, Ok(None));
        assert_eq!(f.queued(), []);
    }

    #[test]
    fn a_covered_page_answers_nothing_and_is_fresh_once_opened_again() {
        let mut f = Fixture::new();
        let old = f.session("/srv/app", None);
        f.open(ListKind::Active);
        f.page.cover(2);
        assert!(f.page.is_open(), "another visit's cover");

        f.page.cover(1);
        assert!(!f.page.is_open());
        let new = f.session("/srv/app", None);
        assert_eq!(f.synced(), None);
        let archived = f.does(|page, m, now| page.set_archived(old, true, m, now));
        assert_eq!(archived, Ok(None));
        assert_eq!(f.queued(), []);

        let back = f.reads(|page, core, prefs, now| page.open(1, core, prefs, now));
        assert_eq!(ids(&back), [new, old]);
        assert_eq!(f.synced(), None);
    }

    #[test]
    fn the_layout_is_kept_for_every_list_and_the_next_opening() {
        let mut f = Fixture::new();
        assert!(!f.open(ListKind::Active).plain);
        let plain = f
            .does(|page, m, now| page.set_plain(true, m, now))
            .unwrap()
            .unwrap();
        assert!(plain.plain);
        assert!(f.open(ListKind::Archived).plain);
    }

    #[test]
    fn a_layout_that_cannot_be_saved_fails_and_stays_as_it_was() {
        let mut f = Fixture::new();
        f.open(ListKind::Active);
        f.core.db().refuse_writes().unwrap();
        assert_eq!(
            f.does(|page, m, now| page.set_plain(true, m, now)),
            Err(SessionsPageError::Preferences(PreferencesError::NotSaved))
        );
        assert!(!f.preferences.plain_list());
    }

    #[test]
    fn closed_the_layout_does_not_change() {
        let mut f = Fixture::new();
        assert_eq!(
            f.does(|page, m, now| page.set_plain(true, m, now)),
            Ok(None)
        );
        assert!(!f.preferences.plain_list());
    }
}

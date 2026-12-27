//! The prompt for a new session: a directory on the server, completed as it
//! is typed, and optionally a conversation from outside Skywave to continue and
//! a branch to run in a worktree of. Over it, the picker of the conversations
//! the server's agent keeps.
//!
//! The fields are the user's. The page writes into them only when the user
//! takes a completion, and then hands out a new `rev`: an edit made on an
//! older one was typed into a text that is gone.

use std::fmt;

use chrono::{DateTime, TimeZone, Utc};
use skywave_present::format::{
    conversation_detail, conversation_link, conversation_title, conversations_empty,
    conversations_status,
};
use skywave_present::policy::{WorkdirPicker, choosable};
use skywave_present::text::clean_line;
use skywave_proto::{ConversationsResult, DirsResult};
use skywave_replica::{
    Action, CandidateSource, Completer, Completion, CompletionStatus, ConversationItem,
    ConversationPicker, Conversations, ConversationsStatus, Core, DeviceId, ListKind, SessionId,
    TransportError,
};

use crate::preferences::Preferences;
use crate::prompt_fields::{PromptField, PromptFields};

use super::{
    Answer, Counters, SessionsModules, SessionsPage, SessionsPageError, SessionsScreen, State,
    save, wording,
};

/// What the prompt for a new session shows.
#[derive(Debug, Clone, PartialEq)]
pub struct NewSession {
    pub workdir: String,
    /// Changes when the page wrote into the fields; an edit names it.
    pub rev: u32,
    /// Why Create refused the workdir, until it is edited.
    pub workdir_problem: Option<String>,
    /// The id of the outside conversation to continue; blank for none.
    pub conversation: String,
    /// The branch of the worktree to run in; blank for none.
    pub worktree: String,
    /// `None` while nothing completes the workdir.
    pub directories: Option<Directories>,
    /// The line under the workdir: the completion's status, else the keys
    /// that apply to the highlight.
    pub status_line: String,
    /// The picker, while it is open over the prompt.
    pub conversations: Option<OutsideConversations>,
}

/// The directories that complete the workdir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directories {
    pub rows: Vec<Directory>,
    /// The row Enter takes; without one, Enter creates the session.
    pub highlighted: Option<usize>,
    /// The rows are for an earlier input, while a new directory is listed:
    /// none can be taken.
    pub stale: bool,
    pub loading: bool,
    /// Why there may be more than is shown; the prompt's `status_line`
    /// says it.
    pub status: Option<String>,
    /// What a completion without rows says.
    pub empty: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directory {
    /// Names the row; not cleaned for showing.
    pub path: String,
    pub label: String,
    /// A session ran there; not listed by the server just now.
    pub recent: bool,
}

/// The conversations the server's agent keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideConversations {
    /// Newest first.
    pub rows: Vec<OutsideConversation>,
    /// `listing…`, `only the newest are listed`; `None` otherwise.
    pub status: Option<String>,
    /// What a picker without rows says.
    pub empty: Option<String>,
    /// `empty` says why the server could not list.
    pub unavailable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideConversation {
    /// The agent's own id for it.
    pub id: String,
    pub title: String,
    pub detail: String,
    /// Where Skywave has it already.
    pub link: Option<String>,
    /// The session running it now, to open instead.
    pub session: Option<SessionId>,
}

/// The open prompt.
#[derive(Debug)]
pub(super) struct Prompt {
    fields: PromptFields,
    /// The highlight among the choosable candidates. The actions it answers
    /// with are for a head whose core completes; here the prompt does.
    picker: WorkdirPicker,
    completer: Completer,
    conversations: Conversations,
    /// This device as the listings' server knows it; pairing again makes it
    /// another, maybe of another server.
    device: Option<DeviceId>,
}

/// The prompt's operations. Each answers with the screen, `None` while the
/// page is closed, and changes nothing while the prompt is.
impl<Tz: TimeZone> SessionsPage<Tz>
where
    Tz::Offset: fmt::Display,
{
    /// Opens a blank prompt and lists what completes it. Only over the active
    /// list; an open prompt stays as it is.
    pub fn start_new(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let State::Open(opened) = &mut self.state
            && self.list == ListKind::Active
            && opened.prompt.is_none()
        {
            let prompt = Prompt::open(core, &mut self.counters);
            opened.prompt = Some(Box::new(prompt));
        }
        self.answer(core, preferences, now)
    }

    /// Takes the workdir as the user typed it into the field filled at `rev`,
    /// and completes it. An edit of an older fill changes nothing.
    pub fn workdir_typed(
        &mut self,
        rev: u32,
        text: &str,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, counters)) = self.prompt()
            && prompt.fields.edit(PromptField::Workdir, rev, text)
        {
            prompt.picker.unhighlight();
            prompt.complete(core, counters);
        }
        self.answer(core, preferences, now)
    }

    /// Takes the conversation's id as typed, as
    /// [`workdir_typed`](Self::workdir_typed).
    pub fn conversation_typed(
        &mut self,
        rev: u32,
        text: &str,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, _)) = self.prompt() {
            prompt.fields.edit(PromptField::Conversation, rev, text);
        }
        self.answer(core, preferences, now)
    }

    /// Takes the worktree's branch as typed, as
    /// [`workdir_typed`](Self::workdir_typed).
    pub fn worktree_typed(
        &mut self,
        rev: u32,
        text: &str,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, _)) = self.prompt() {
            prompt.fields.edit(PromptField::Worktree, rev, text);
        }
        self.answer(core, preferences, now)
    }

    /// Goes into the highlighted directory; without one, fills in what every
    /// directory shown has in common, or lists again.
    pub fn complete_workdir(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, counters)) = self.prompt() {
            let completion = core.completion(&prompt.completer);
            let (next, _) = prompt
                .picker
                .complete(prompt.fields.workdir(), completion.as_ref());
            match next {
                Some(next) => prompt.fill(next, core, counters),
                None => prompt.complete(core, counters),
            }
        }
        self.answer(core, preferences, now)
    }

    /// Moves the highlight a row up or down: down from none is the first row,
    /// up from the first is none.
    pub fn move_highlight(
        &mut self,
        up: bool,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, _)) = self.prompt() {
            if up {
                prompt.picker.up();
            } else {
                let completion = core.completion(&prompt.completer);
                prompt
                    .picker
                    .down(prompt.fields.workdir(), completion.as_ref());
            }
        }
        self.answer(core, preferences, now)
    }

    /// Goes into the directory `path`. One that is not offered for the
    /// workdir as it is now changes nothing.
    pub fn enter_directory(
        &mut self,
        path: &str,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, counters)) = self.prompt() {
            let completion = core.completion(&prompt.completer);
            let workdir = prompt.fields.workdir();
            let at = choosable(workdir, completion.as_ref())
                .iter()
                .position(|candidate| candidate.path == path);
            let entered = at.and_then(|at| prompt.picker.pick(at, workdir, completion.as_ref()));
            if let Some((next, _)) = entered {
                prompt.fill(next, core, counters);
            }
        }
        self.answer(core, preferences, now)
    }

    /// Goes into the highlighted directory; without one, queues the session
    /// `new` and closes the prompt, and the screen names `new` in `opened`.
    /// A blank workdir keeps the prompt, which says so, and so does a session
    /// that could not be saved.
    pub fn accept(&mut self, new: SessionId, modules: SessionsModules<'_>, now: i64) -> Answer {
        if let State::Open(opened) = &mut self.state
            && let Some(prompt) = &mut opened.prompt
        {
            let completion = modules.core.completion(&prompt.completer);
            let entered = prompt
                .picker
                .choose(prompt.fields.workdir(), completion.as_ref());
            if let Some((next, _)) = entered {
                prompt.fill(next, modules.core, &mut self.counters);
            } else if let Some(fields) = prompt.fields.accept() {
                create(
                    modules.core,
                    new,
                    fields.workdir,
                    Some(fields.conversation),
                    Some(fields.worktree),
                )?;
                opened.prompt = None;
                self.made(new, modules.core);
            }
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Takes the highlight away; without one, closes the prompt.
    pub fn cancel_new(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let State::Open(opened) = &mut self.state
            && let Some(prompt) = &mut opened.prompt
            && !prompt.picker.unhighlight()
        {
            opened.prompt = None;
        }
        self.answer(core, preferences, now)
    }

    /// Closes the prompt and the picker over it.
    pub fn close_new(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let State::Open(opened) = &mut self.state {
            opened.prompt = None;
        }
        self.answer(core, preferences, now)
    }

    /// Opens the picker over the prompt and asks for its list; an open one is
    /// asked for again. Offline it says so, and nothing is asked.
    pub fn list_conversations(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, counters)) = self.prompt() {
            let online = core.online();
            if let Some(ask) = prompt.conversations.list(online, &mut counters.req) {
                core.request(ask);
            }
        }
        self.answer(core, preferences, now)
    }

    /// Closes the picker; the prompt stays.
    pub fn close_conversations(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, _)) = self.prompt() {
            prompt.conversations.end();
        }
        self.answer(core, preferences, now)
    }

    /// Queues `new`, a session that continues the listed conversation `id` in
    /// its own workdir, and closes the prompt, as [`accept`](Self::accept).
    /// One no longer listed changes nothing.
    pub fn continue_conversation(
        &mut self,
        id: &str,
        new: SessionId,
        modules: SessionsModules<'_>,
        now: i64,
    ) -> Answer {
        if let State::Open(opened) = &mut self.state
            && let Some(prompt) = &opened.prompt
            && let Some(picker) = modules.core.conversation_picker(&prompt.conversations)
            && let Some(item) = picker.items.into_iter().find(|item| item.id == id)
        {
            create(modules.core, new, item.workdir, Some(item.id), None)?;
            opened.prompt = None;
            self.made(new, modules.core);
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// Takes the server's answer to the listing `req` of a directory. One the
    /// prompt no longer waits for changes nothing.
    pub fn directories_listed(
        &mut self,
        req: u64,
        result: Result<DirsResult, TransportError>,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, _)) = self.prompt() {
            prompt.completer.listed(req, result);
            prompt.settle(core);
        }
        self.answer(core, preferences, now)
    }

    /// Takes the server's answer to the listing `req` of its agent's
    /// conversations, as [`directories_listed`](Self::directories_listed).
    pub fn conversations_listed(
        &mut self,
        req: u64,
        result: Result<ConversationsResult, TransportError>,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        if let Some((prompt, _)) = self.prompt() {
            prompt.conversations.listed(req, result);
        }
        self.answer(core, preferences, now)
    }

    /// The open prompt, under a covering page too, with what numbers its asks
    /// and fills.
    pub(super) fn prompt(&mut self) -> Option<(&mut Prompt, &mut Counters)> {
        let prompt = match &mut self.state {
            State::Open(opened) => &mut opened.prompt,
            State::Covered(covered) => &mut covered.prompt,
            State::Closed => return None,
        };
        Some((prompt.as_deref_mut()?, &mut self.counters))
    }
}

impl Prompt {
    fn open(core: &Core, counters: &mut Counters) -> Prompt {
        let mut prompt = Prompt {
            fields: PromptFields::filled(0, "", "", ""),
            picker: WorkdirPicker::new(),
            completer: Completer::default(),
            conversations: Conversations::default(),
            device: device(core),
        };
        prompt.fill(String::new(), core, counters);
        prompt
    }

    /// Writes `workdir` into the field and completes it.
    fn fill(&mut self, workdir: String, core: &Core, counters: &mut Counters) {
        counters.rev += 1;
        self.fields.fill_workdir(counters.rev, workdir);
        self.complete(core, counters);
    }

    /// Completes the workdir as it is, asking the server where it must.
    fn complete(&mut self, core: &Core, counters: &mut Counters) {
        let input = self.fields.workdir().to_owned();
        let ask = self
            .completer
            .complete(input, core.online(), &mut counters.req);
        if let Some(ask) = ask {
            core.request(ask);
        }
        self.settle(core);
    }

    /// Keeps the highlight on a row that can be taken.
    fn settle(&mut self, core: &Core) {
        let completion = core.completion(&self.completer);
        self.picker
            .settle(self.fields.workdir(), completion.as_ref());
    }

    /// Follows the replica's change: paired again, maybe with another server,
    /// the directories are asked for anew and the picker closes; the
    /// highlight stays on a row that can be taken.
    pub(super) fn follow(&mut self, core: &Core, counters: &mut Counters) {
        let device = device(core);
        if device != self.device {
            self.device = device;
            self.conversations.end();
            self.completer.end();
            self.complete(core, counters);
        }
        self.settle(core);
    }

    pub(super) fn view(&self, core: &Core, now: DateTime<Utc>) -> NewSession {
        let directories = core
            .completion(&self.completer)
            .map(|completion| self.directories(completion, core));
        let status_line = match &directories {
            Some(Directories {
                status: Some(status),
                ..
            }) => status.clone(),
            Some(Directories {
                highlighted: Some(_),
                ..
            }) => wording::KEYS_ON_HIGHLIGHT.to_owned(),
            Some(_) | None => wording::KEYS_TO_CHOOSE.to_owned(),
        };
        NewSession {
            workdir: self.fields.workdir().to_owned(),
            rev: self.fields.rev(),
            workdir_problem: (self.fields.refused_blank()).then(|| wording::NO_WORKDIR.to_owned()),
            conversation: self.fields.conversation().to_owned(),
            worktree: self.fields.worktree().to_owned(),
            directories,
            status_line,
            conversations: core
                .conversation_picker(&self.conversations)
                .map(|picker| outside_conversations(&picker, core, now)),
        }
    }

    fn directories(&self, completion: Completion, core: &Core) -> Directories {
        let loading = completion.status == CompletionStatus::Loading;
        let status = wording::directories_status(completion.status, &core.link_facts().link);
        let empty = completion.candidates.is_empty() && !loading;
        Directories {
            highlighted: self.picker.highlighted(),
            stale: completion.input != self.fields.workdir(),
            loading,
            status: status.map(str::to_owned),
            empty: empty.then(|| "no matching directories".to_owned()),
            rows: completion
                .candidates
                .into_iter()
                .map(|candidate| Directory {
                    label: wording::directory_label(&completion.input, &candidate),
                    recent: candidate.source == CandidateSource::Recent,
                    path: candidate.path,
                })
                .collect(),
        }
    }
}

/// Queues the session `new`.
fn create(
    core: &mut Core,
    new: SessionId,
    workdir: String,
    conversation: Option<String>,
    worktree: Option<String>,
) -> Result<(), SessionsPageError> {
    let named = clean_line(workdir.trim());
    let action = Action::CreateSession {
        session_id: new,
        workdir,
        conversation,
        worktree,
    };
    save(core, action, || SessionsPageError::NotCreated {
        workdir: named,
    })
}

fn device(core: &Core) -> Option<DeviceId> {
    core.pairing().paired.map(|paired| paired.device_id)
}

fn outside_conversations(
    picker: &ConversationPicker,
    core: &Core,
    now: DateTime<Utc>,
) -> OutsideConversations {
    let sessions = core.sessions(ListKind::All).sessions;
    let title = |id: SessionId| {
        let row = sessions.iter().find(|row| row.id == id)?;
        Some(row.title.clone())
    };
    let row = |item: &ConversationItem| OutsideConversation {
        id: item.id.clone(),
        title: clean_line(conversation_title(item)),
        detail: clean_line(&conversation_detail(item, now)),
        link: conversation_link(item, title).map(|link| clean_line(&link)),
        session: item.session,
    };
    OutsideConversations {
        rows: picker.items.iter().map(row).collect(),
        status: conversations_status(&picker.status).map(str::to_owned),
        empty: conversations_empty(picker).map(|text| clean_line(&text)),
        unavailable: matches!(picker.status, ConversationsStatus::Unavailable(_)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{CommandKind, OutsideConversation as Outside};
    use skywave_replica::{LinkFailure, PairedLink, Request};

    use super::super::tests::{Fixture, credentials};
    use super::*;

    /// The page as tests build it: dates in UTC, whatever the machine's zone.
    type SessionsPage = super::SessionsPage<Utc>;

    impl Fixture {
        /// The prompt after `operation`.
        fn prompt(
            &mut self,
            operation: impl FnOnce(
                &mut SessionsPage,
                &Core,
                &Preferences,
                i64,
            ) -> Option<SessionsScreen>,
        ) -> Option<NewSession> {
            let answer = self.reads(operation);
            answer.expect("the page is open").new_session
        }

        /// The prompt, opened over the active list.
        fn prompted(&mut self) -> NewSession {
            self.open(ListKind::Active);
            self.prompt(SessionsPage::start_new).unwrap()
        }

        /// The prompt after its workdir was typed over what it holds.
        fn types(&mut self, workdir: &str) -> NewSession {
            let rev = self.shown().rev;
            self.prompt(|page, core, prefs, now| page.workdir_typed(rev, workdir, core, prefs, now))
                .unwrap()
        }

        /// The prompt as it stands.
        fn shown(&mut self) -> NewSession {
            self.prompt(SessionsPage::answer).unwrap()
        }

        fn accepts(&mut self) -> Option<NewSession> {
            self.accepts_as(SessionId::new()).new_session
        }

        /// The screen after Accept, which creates `new` if it creates one.
        fn accepts_as(&mut self, new: SessionId) -> SessionsScreen {
            let answer = self.does(|page, modules, now| page.accept(new, modules, now));
            answer.unwrap().unwrap()
        }

        /// The newest listing asked for: its id and directory.
        fn asked_dir(&self) -> Option<(u64, String)> {
            let asked = std::iter::from_fn(|| self.seam.next_request());
            asked
                .filter_map(|request| match request {
                    Request::ListDirs { req, dir } => Some((req, dir)),
                    _ => None,
                })
                .last()
        }

        /// The prompt after the server listed `names` in the directory last
        /// asked for.
        fn lists(&mut self, names: &[&str]) -> NewSession {
            let (req, dir) = self.asked_dir().expect("a directory is asked for");
            let result = Ok(DirsResult::Listed {
                dir,
                names: names.iter().map(|&name| name.to_owned()).collect(),
                truncated: false,
            });
            self.prompt(|page, core, prefs, now| {
                page.directories_listed(req, result, core, prefs, now)
            })
            .unwrap()
        }

        fn asked_conversations(&self) -> Option<u64> {
            let asked = std::iter::from_fn(|| self.seam.next_request());
            asked
                .filter_map(|request| match request {
                    Request::ListConversations { req } => Some(req),
                    _ => None,
                })
                .last()
        }

        /// The picker after the server answered the listing `req`.
        fn lists_conversations(
            &mut self,
            req: u64,
            conversations: Vec<Outside>,
        ) -> Option<OutsideConversations> {
            let result = Ok(ConversationsResult::Listed {
                conversations,
                truncated: true,
            });
            self.prompt(|page, core, prefs, now| {
                page.conversations_listed(req, result, core, prefs, now)
            })?
            .conversations
        }
    }

    fn paths(prompt: &NewSession) -> Vec<&str> {
        let directories = prompt.directories.as_ref().unwrap();
        directories.rows.iter().map(|d| d.path.as_str()).collect()
    }

    fn highlighted(prompt: &NewSession) -> Option<usize> {
        prompt.directories.as_ref().unwrap().highlighted
    }

    fn down(
        page: &mut SessionsPage,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SessionsScreen> {
        page.move_highlight(false, core, preferences, now)
    }

    fn outside(id: &str, session: Option<SessionId>) -> Outside {
        Outside {
            id: id.into(),
            workdir: "/home/me/personal/skywave".into(),
            title: Some(format!("title of {id}")),
            first_prompt: Some("fix the build".into()),
            last_active: DateTime::from_timestamp(1_790_000_000, 0).unwrap(),
            messages: 42,
            session,
        }
    }

    #[test]
    fn it_opens_blank_over_the_active_list_with_the_recent_workdirs() {
        let mut f = Fixture::new();
        f.session("/srv/app", None);
        let prompt = f.prompted();
        assert_eq!(
            (&*prompt.workdir, &*prompt.conversation, &*prompt.worktree),
            ("", "", "")
        );
        assert_eq!(paths(&prompt), ["/srv/app"]);
        let directories = prompt.directories.clone().unwrap();
        assert!(directories.rows[0].recent && directories.loading);
        assert_eq!(directories.rows[0].label, "/srv/app", "its whole path");
        assert_eq!(directories.highlighted, None);
        assert_eq!(f.asked_dir().unwrap().1, "", "the roots are asked for");

        f.types("/srv/");
        let again = f.prompt(SessionsPage::start_new).unwrap();
        assert_eq!(again.workdir, "/srv/", "an open one stays as it is");

        f.open(ListKind::Archived);
        assert_eq!(f.prompt(SessionsPage::start_new), None);
    }

    #[test]
    fn it_goes_with_the_active_list() {
        let mut f = Fixture::new();
        f.prompted();
        let shown = f.prompt(|page, core, prefs, now| page.show(ListKind::All, core, prefs, now));
        assert_eq!(shown, None);
        let shown =
            f.prompt(|page, core, prefs, now| page.show(ListKind::Active, core, prefs, now));
        assert_eq!(shown, None);
    }

    #[test]
    fn it_stays_under_a_covering_page_and_takes_its_listing_there() {
        let mut f = Fixture::new();
        f.prompted();
        f.types("/srv/");
        let (req, dir) = f.asked_dir().unwrap();
        f.reads(|page, _, _, _| page.cover(1));
        let result = Ok(DirsResult::Listed {
            dir,
            names: vec!["web".into()],
            truncated: false,
        });
        let answer = f
            .reads(|page, core, prefs, now| page.directories_listed(req, result, core, prefs, now));
        assert_eq!(answer, None, "nothing is sent to a covered page");

        let back = f.open(ListKind::Active).new_session.unwrap();
        assert_eq!(back.workdir, "/srv/");
        assert_eq!(paths(&back), ["/srv/web"]);
    }

    #[test]
    fn it_goes_with_the_covered_page_it_was_open_on() {
        let mut f = Fixture::new();
        f.prompted();
        f.reads(|page, _, _, _| page.cover(1));
        let another = f.reads(|page, core, prefs, now| page.open(2, core, prefs, now));
        assert_eq!(another.new_session, None, "another page's visit");

        f.prompt(SessionsPage::start_new).unwrap();
        f.reads(|page, _, _, _| {
            page.cover(2);
            page.close(2);
        });
        let closed = f.reads(|page, core, prefs, now| page.open(2, core, prefs, now));
        assert_eq!(closed.new_session, None);
    }

    #[test]
    fn create_sends_the_three_fields_once() {
        let mut f = Fixture::new();
        let rev = f.prompted().rev;
        f.types("/srv/app");
        f.prompt(|page, core, prefs, now| {
            page.conversation_typed(rev, " abc-1\n", core, prefs, now)
        });
        f.prompt(|page, core, prefs, now| {
            page.worktree_typed(rev, " feat/x\u{7}", core, prefs, now)
        });
        let new = SessionId::new();
        let created = f.accepts_as(new);
        assert_eq!(created.new_session, None, "the prompt closes");
        assert_eq!(created.opened, Some(new), "named for the head to open");
        let late = f.accepts_as(SessionId::new());
        assert_eq!(late.new_session, None, "a second tap finds it closed");
        assert_eq!(late.opened, Some(new), "and creates none");

        let queued = f.queued();
        let [
            CommandKind::CreateSession {
                session_id,
                workdir,
                conversation,
                worktree,
                ..
            },
        ] = &queued[..]
        else {
            panic!("expected one session, got {queued:?}");
        };
        assert_eq!((*session_id, workdir.as_str()), (new, "/srv/app"));
        assert_eq!(conversation.as_deref(), Some("abc-1"));
        assert_eq!(worktree.as_deref(), Some("feat/x"));
    }

    #[test]
    fn a_blank_workdir_is_refused_under_its_field_until_it_is_edited() {
        let mut f = Fixture::new();
        f.prompted();
        f.types("  ");
        let refused = f.accepts().expect("the prompt stays");
        assert_eq!(
            refused.workdir_problem.as_deref(),
            Some(wording::NO_WORKDIR)
        );
        assert!(f.queued().is_empty());
        assert_eq!(f.types("/").workdir_problem, None);
    }

    #[test]
    fn a_session_that_cannot_be_saved_fails_and_keeps_the_prompt() {
        let mut f = Fixture::new();
        f.prompted();
        f.types("/srv/app");
        f.core.db().refuse_writes().unwrap();
        let failed = f.does(|page, modules, now| page.accept(SessionId::new(), modules, now));
        let workdir = "/srv/app".to_owned();
        assert_eq!(failed, Err(SessionsPageError::NotCreated { workdir }));
        assert_eq!(f.shown().workdir, "/srv/app");
        let shown = f.reads(SessionsPage::answer);
        assert_eq!(shown.unwrap().opened, None, "nothing to open");
    }

    #[test]
    fn a_highlighted_directory_is_entered_before_a_session_is_created() {
        let mut f = Fixture::new();
        f.prompted();
        f.types("/srv/");
        let listed = f.lists(&["api", "web"]);
        assert_eq!(paths(&listed), ["/srv/api", "/srv/web"]);
        assert_eq!(listed.directories.unwrap().rows[0].label, "api");

        assert_eq!(highlighted(&f.prompt(down).unwrap()), Some(0));
        let entered = f.accepts().expect("the prompt stays");
        assert_eq!(entered.workdir, "/srv/api/");
        assert!(entered.rev > listed.rev, "the field is written");
        assert_eq!(highlighted(&entered), None);
        assert!(f.queued().is_empty());
        assert_eq!(f.asked_dir().unwrap().1, "/srv/api/");

        assert_eq!(f.accepts(), None);
        assert_eq!(f.queued().len(), 1);
    }

    #[test]
    fn an_edit_of_an_older_fill_changes_nothing() {
        let mut f = Fixture::new();
        f.prompted();
        let old = f.types("/srv/").rev;
        f.lists(&["api"]);
        let filled = f.prompt(SessionsPage::complete_workdir).unwrap();
        assert_eq!(filled.workdir, "/srv/api/");
        let late =
            f.prompt(|page, core, prefs, now| page.workdir_typed(old, "/srv/a", core, prefs, now));
        assert_eq!(late.unwrap().workdir, "/srv/api/");
        let late =
            f.prompt(|page, core, prefs, now| page.conversation_typed(old, "x", core, prefs, now));
        assert_eq!(late.unwrap().conversation, "");
    }

    #[test]
    fn a_listing_never_rewrites_the_workdir() {
        let mut f = Fixture::new();
        f.prompted();
        let typed = f.types("/nope/");
        let listed = f.lists(&["x"]);
        assert_eq!(paths(&listed), ["/nope/x"]);
        assert_eq!((listed.workdir, listed.rev), (typed.workdir, typed.rev));
    }

    #[test]
    fn a_directory_is_entered_only_while_it_is_offered() {
        let mut f = Fixture::new();
        f.prompted();
        f.types("/srv/");
        f.lists(&["api", "web"]);
        // Another directory loads: the rows are those of the last one.
        let loading = f.types("/srv/api/");
        let directories = loading.directories.as_ref().unwrap();
        assert!(directories.stale && directories.loading);
        assert_eq!(paths(&loading), ["/srv/api", "/srv/web"]);
        let enter = |f: &mut Fixture, path: &str| {
            f.prompt(|page, core, prefs, now| page.enter_directory(path, core, prefs, now))
                .unwrap()
        };
        assert_eq!(enter(&mut f, "/srv/web"), loading);

        let listed = f.lists(&["v1"]);
        assert!(!listed.directories.unwrap().stale);
        assert_eq!(enter(&mut f, "/srv/api/v1").workdir, "/srv/api/v1/");
    }

    #[test]
    fn a_late_answer_fits_no_later_prompt() {
        let mut f = Fixture::new();
        f.prompted();
        let (old, _) = f.asked_dir().unwrap();
        f.prompt(SessionsPage::close_new);
        let opened = f.prompt(SessionsPage::start_new).unwrap();
        let result = Ok(DirsResult::Roots {
            roots: vec!["/old".into()],
        });
        let late = f.prompt(|page, core, prefs, now| {
            page.directories_listed(old, result, core, prefs, now)
        });
        assert_eq!(late, Some(opened));
    }

    #[test]
    fn cancel_takes_the_highlight_away_and_then_closes() {
        let mut f = Fixture::new();
        f.session("/srv/app", None);
        f.prompted();
        // The line under the workdir says the completion's status, else the
        // keys of the highlight.
        let keys = |prompt: &NewSession, keys: &str| {
            let status = prompt.directories.as_ref().unwrap().status.clone();
            assert_eq!(prompt.status_line, status.unwrap_or_else(|| keys.into()));
        };
        let down = f.prompt(down).unwrap();
        assert_eq!(highlighted(&down), Some(0));
        keys(&down, wording::KEYS_ON_HIGHLIGHT);
        let kept = f.prompt(SessionsPage::cancel_new).unwrap();
        assert_eq!(highlighted(&kept), None);
        keys(&kept, wording::KEYS_TO_CHOOSE);
        assert_eq!(f.prompt(SessionsPage::cancel_new), None);
        assert_eq!(f.prompt(SessionsPage::cancel_new), None);
    }

    #[test]
    fn the_picker_lists_outside_conversations_and_continues_one() {
        let mut f = Fixture::new();
        let session = f.session("/srv/app", None);
        f.prompted();
        let loading = f.prompt(SessionsPage::list_conversations).unwrap();
        let loading = loading.conversations.unwrap();
        assert_eq!(loading.status.as_deref(), Some("listing…"));
        assert!(loading.empty.is_some() && !loading.unavailable);

        let req = f.asked_conversations().unwrap();
        let listed = vec![outside("aaa", Some(session)), outside("bbb", None)];
        assert_eq!(
            f.lists_conversations(req + 1, listed.clone()),
            Some(loading)
        );
        let picker = f.lists_conversations(req, listed).unwrap();
        assert_eq!(picker.status.as_deref(), Some("only the newest are listed"));
        assert_eq!(picker.empty, None);
        let [running, free] = &picker.rows[..] else {
            panic!("expected two rows, got {:?}", picker.rows);
        };
        assert_eq!(running.title, "title of aaa");
        assert!(running.detail.starts_with("…/personal/skywave · "));
        assert_eq!(running.session, Some(session));
        assert!(running.link.is_some());
        assert_eq!((free.session, free.link.as_deref()), (None, None));

        let new = SessionId::new();
        let gone =
            f.does(|page, modules, now| page.continue_conversation("gone", new, modules, now));
        let gone = gone.unwrap().unwrap();
        assert!(gone.new_session.is_some());
        assert_eq!(gone.opened, None);
        assert!(f.queued().is_empty());
        let taken =
            f.does(|page, modules, now| page.continue_conversation("bbb", new, modules, now));
        let taken = taken.unwrap().unwrap();
        assert_eq!(taken.new_session, None);
        assert_eq!(taken.opened, Some(new));
        let queued = f.queued();
        assert!(
            matches!(
                &queued[..],
                [CommandKind::CreateSession { workdir, conversation: Some(id), worktree: None, .. }]
                    if workdir == "/home/me/personal/skywave" && id == "bbb"
            ),
            "{queued:?}"
        );
    }

    #[test]
    fn closing_the_picker_keeps_the_prompt() {
        let mut f = Fixture::new();
        f.prompted();
        f.types("/srv/");
        f.prompt(SessionsPage::list_conversations);
        let req = f.asked_conversations().unwrap();
        let closed = f.prompt(SessionsPage::close_conversations).unwrap();
        assert_eq!((closed.conversations, &*closed.workdir), (None, "/srv/"));
        assert_eq!(f.lists_conversations(req, Vec::new()), None, "too late");
    }

    #[test]
    fn offline_only_recent_workdirs_complete_and_the_picker_says_why() {
        let mut f = Fixture::new();
        f.session("/srv/app", None);
        let now = DateTime::from_timestamp(f.now, 0).unwrap();
        f.seam.set_link(PairedLink::Reconnecting {
            attempt: 1,
            retry_at: now,
            offline_since: now,
            reason: LinkFailure::Unreachable,
        });
        let prompt = f.prompted();
        assert_eq!(paths(&prompt), ["/srv/app"]);
        let status = prompt.directories.unwrap().status;
        assert_eq!(status.as_deref(), Some("offline · recent only"));
        let picker = f.prompt(SessionsPage::list_conversations).unwrap();
        let picker = picker.conversations.unwrap();
        assert!(picker.unavailable && picker.empty.is_some());
        assert_eq!(f.asked_conversations(), None);
    }

    #[test]
    fn pairing_again_lists_anew_and_keeps_what_was_typed() {
        let mut f = Fixture::new();
        f.prompted();
        f.types("/srv/");
        f.lists(&["api"]);
        f.prompt(SessionsPage::list_conversations);
        f.seam
            .pairing_succeeded(&"other:7443".parse().unwrap(), credentials(DeviceId::new()))
            .unwrap();
        f.seam.set_link(PairedLink::Online { latency_ms: 5 });
        let prompt = f.synced().unwrap().new_session.unwrap();
        assert_eq!(prompt.workdir, "/srv/");
        assert_eq!(prompt.conversations, None);
        assert!(paths(&prompt).is_empty(), "{prompt:?}");
    }

    #[test]
    fn a_synced_screen_asks_for_nothing_and_the_follow_asks() {
        let mut f = Fixture::new();
        f.prompted();
        f.types("/srv/");
        f.lists(&["api"]);
        f.seam
            .pairing_succeeded(&"other:7443".parse().unwrap(), credentials(DeviceId::new()))
            .unwrap();
        f.seam.set_link(PairedLink::Online { latency_ms: 5 });
        let _ = f.reads(SessionsPage::synced);
        assert_eq!(f.asked_dir(), None);
        f.reads(|page, core, _, _| page.follow(core));
        assert!(
            f.asked_dir().is_some(),
            "the directories are asked for anew"
        );
    }
}

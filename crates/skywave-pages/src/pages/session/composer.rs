//! The composer: the text of the session's next message or shell command as
//! this device writes it, and all that writes into it: typing, an earlier
//! message or command recalled, the shell history picker, a snippet and a
//! transcript. Its draft is saved once the typing has paused for
//! [`DRAFT_SAVE_AFTER`](skywave_present::policy::DRAFT_SAVE_AFTER), at once
//! while the app is away, and before anything that leaves it.

use std::path::PathBuf;
use std::time::Instant;

use skywave_present::format::shell_prompt;
use skywave_present::policy::{DraftSaver, PromptHistory, Recall, message_refusal, search_history};
use skywave_present::text::clean_line;
use skywave_replica::{
    Action, ComposerMode, Core, RunWhen, SessionComposerView, SessionId, Snippet, SnippetId,
    TranscriptionState,
};

use super::{Answer, SessionModules, SessionPage, SessionPageError, SessionScreen, State};

/// The most rows the shell history picker shows, newest first.
const HISTORY_SEARCH_ROWS: usize = 100;

/// What the composer shows. Its field is the user's while they type; it takes
/// `text` and `cursor` only when `rev` changes: the page opened, the core
/// rewrote the draft, something was recalled or put in, or a sent message
/// cleared it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerScreen {
    /// What it writes: a message to the agent, or a shell command. Its text is
    /// that mode's draft.
    pub mode: ComposerMode,
    pub text: String,
    /// In `char`s.
    pub cursor: usize,
    pub rev: u32,
    /// While browsing earlier messages or commands: `2 of 5`, 1 the newest.
    pub history_label: Option<String>,
    /// The shell history picker, while open.
    pub history_search: Option<HistorySearch>,
    /// `to the main agent` in a subagent's view, which takes no message of its
    /// own.
    pub to_label: Option<&'static str>,
    /// In shell mode, the prompt at the start of the field.
    pub prompt: Option<ShellPrompt>,
    /// Whether the microphone shows (D69).
    pub microphone: Microphone,
    /// The session's recording on its way to text; `None` without one, and
    /// once its words are in `text`.
    pub transcription: Option<Transcription>,
    /// This device's snippets of the mode's kind, the most recently used or
    /// saved first.
    pub snippets: Vec<SnippetRow>,
    /// What is written can be kept as a snippet: it is not blank.
    pub can_save_snippet: bool,
    /// Send does something: there is something to send, and nothing it must
    /// wait for.
    pub can_send: bool,
    /// Why what is written can't be sent yet, when that is worth a word.
    pub send_note: Option<String>,
    /// The draft could not be saved on this device; it is tried again.
    pub unsaved_note: Option<&'static str>,
}

/// Whether the composer's microphone shows (D69). A recording runs on the
/// head, which alone knows whether one is under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Microphone {
    /// Not offered: shell mode, or a server that does not transcribe.
    Off,
    /// A recording may start.
    Offered,
    /// A recording of this session is on its way to text: none starts, and
    /// the microphone shows only to stop one the head is still recording.
    Busy,
}

/// What the user typed: the field's whole text and the cursor, in the field
/// filled at `rev` ([`ComposerScreen::rev`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftEdit {
    pub rev: u32,
    pub text: String,
    /// In `char`s.
    pub cursor: usize,
}

/// The shell history picker: every session's commands the text matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistorySearch {
    /// Row 0 is the newest; at most [`HISTORY_SEARCH_ROWS`].
    pub rows: Vec<HistoryRow>,
    /// `None` when there are no rows.
    pub selected: Option<usize>,
    /// `matching/total`, e.g. `3/120`.
    pub count_label: String,
    /// Shown instead of rows: `No shell commands yet`, `No match`.
    pub empty_label: Option<&'static str>,
}

/// One command the picker shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    pub command: String,
    /// The `char` indices of the command the text matched, ascending.
    pub matched: Vec<usize>,
}

/// The shell prompt in its parts, shown in order: `work [if ok ✓] $`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellPrompt {
    /// The last part of the session's cwd: `work`; `None` before any is known.
    pub cwd: Option<String>,
    /// The condition chip's label: `if ok ✓`, `if failed ✗`; `None` for
    /// always. It resets after each run sent.
    pub when_label: Option<&'static str>,
    /// What closes the prompt: `$`.
    pub sigil: &'static str,
}

/// A recording being transcribed, or one that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcription {
    /// Why it failed, to try again or give up; `None` while under way.
    pub failure: Option<String>,
}

/// A saved snippet, as the composer's picker lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetRow {
    pub id: SnippetId,
    /// Its name, or else its text's first line.
    pub label: String,
    /// Its text's first line under a name; `None` without one.
    pub detail: Option<String>,
    /// Its name and whole text as saved, for the editor.
    pub name: Option<String>,
    pub text: String,
}

/// The composer of one session, as the user writes it.
#[derive(Debug)]
pub(super) struct Composer {
    session: SessionId,
    /// The core's mode when the composer was filled.
    mode: ComposerMode,
    text: String,
    /// In `char`s.
    cursor: usize,
    rev: u32,
    /// The condition the shell command being written runs on, saved with the
    /// shell draft; back to always after each run sent.
    when: RunWhen,
    saver: DraftSaver,
    /// Earlier messages, or in shell mode commands, being recalled.
    history: PromptHistory<(String, usize)>,
    /// The shell history picker's selected row, while it is open.
    history_search: Option<usize>,
    /// The ready transcript the core holds was put in, and its end
    /// dispatched: it is not put in twice while that is on its way.
    transcript_taken: bool,
    /// The last save failed; the saver tries again.
    unsaved: bool,
}

impl Composer {
    /// `session`'s composer filled with the core's draft under `rev`.
    fn load(session: SessionId, view: &SessionComposerView, rev: u32) -> Composer {
        let (text, cursor, when) = filled(view);
        Composer {
            session,
            mode: view.mode,
            text,
            cursor,
            rev,
            when,
            saver: DraftSaver::at(session, view.draft_rev),
            history: PromptHistory::new(),
            history_search: None,
            transcript_taken: false,
            unsaved: false,
        }
    }

    /// The composer still shows the core's draft as it is in `view`: the same
    /// mode, and no rewrite since.
    fn follows(&self, session: SessionId, view: &SessionComposerView) -> bool {
        self.session == session
            && self.mode == view.mode
            && self.saver.draft_rev() == view.draft_rev
    }

    fn shell(&self) -> bool {
        self.mode == ComposerMode::Shell
    }

    /// Sets the field to `text` with the cursor `cursor` chars in, under `rev`:
    /// an edit of the composer's own.
    fn put(&mut self, text: String, cursor: usize, rev: u32, now: Instant) {
        self.text = text;
        self.cursor = cursor;
        self.rev = rev;
        self.saver.edited(now);
    }

    /// The save of the draft as it stands, when [`DraftSaver::save`] says so.
    fn save(&mut self, now: Instant, force: bool, core: &mut Core) {
        let when = match self.mode {
            ComposerMode::Agent => RunWhen::Always,
            ComposerMode::Shell => self.when,
        };
        let Some(action) = self
            .saver
            .save(now, force, self.mode, &self.text, self.cursor, when)
        else {
            return;
        };
        match core.dispatch(action) {
            Ok(()) => self.unsaved = false,
            Err(error) => {
                tracing::warn!(session = %self.session.0, %error, "draft not saved");
                self.saver.failed(now);
                self.unsaved = true;
            }
        }
    }

    /// The message or shell run the text makes, if it can go now.
    fn sending(&self, attachments: Sendable) -> Option<Action> {
        if self.shell() {
            return (!self.text.trim().is_empty()).then(|| Action::RunShell {
                session_id: self.session,
                command: self.text.clone(),
                when: self.when,
            });
        }
        send_refusal(&self.text, attachments)
            .is_none()
            .then(|| Action::SendMessage {
                session_id: self.session,
                text: self.text.clone(),
            })
    }

    /// What is written can be kept as a snippet: it is not blank.
    fn savable(&self) -> bool {
        !self.text.trim().is_empty()
    }

    fn screen(&self, view: &SessionComposerView, attachments: Sendable) -> ComposerScreen {
        let shell = self.shell();
        let refusal = if shell {
            self.text.trim().is_empty().then_some(Refusal::Nothing)
        } else {
            send_refusal(&self.text, attachments)
        };
        let transcription = match &view.transcription {
            Some(TranscriptionState::Transcribing) => Some(Transcription { failure: None }),
            Some(TranscriptionState::Failed(reason)) => Some(Transcription {
                failure: Some(reason.clone()),
            }),
            Some(TranscriptionState::Ready(_)) | None => None,
        };
        ComposerScreen {
            mode: self.mode,
            text: self.text.clone(),
            cursor: self.cursor,
            rev: self.rev,
            history_label: self
                .history
                .position()
                .map(|(at, of)| format!("{at} of {of}")),
            history_search: self
                .history_search
                .filter(|_| shell)
                .map(|selected| history_search(&view.shell_history, &self.text, selected)),
            to_label: view.subagent.then_some("to the main agent"),
            prompt: shell.then(|| {
                let prompt = shell_prompt(view.cwd.as_deref(), self.when);
                ShellPrompt {
                    cwd: prompt.cwd.map(clean_line),
                    when_label: prompt.marker,
                    sigil: prompt.sigil,
                }
            }),
            microphone: if shell || !view.transcribe_offered {
                Microphone::Off
            } else if transcription.is_some() {
                Microphone::Busy
            } else {
                Microphone::Offered
            },
            transcription,
            snippets: view.snippets.iter().map(snippet_row).collect(),
            can_save_snippet: self.savable(),
            can_send: refusal.is_none(),
            send_note: refusal.and_then(Refusal::note),
            unsaved_note: self
                .unsaved
                .then_some("This draft could not be saved on this device. It is tried again."),
        }
    }
}

/// What the message carries besides its text, as far as sending goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sendable {
    /// It has an image or a file.
    pub(super) any: bool,
    /// How many are still being prepared.
    pub(super) preparing: usize,
}

/// Why a message can't be sent now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Refusal {
    /// No text, no image, no file.
    Nothing,
    /// An attachment is still being prepared: it would go without it.
    Preparing,
    /// Over the server's limit, in words.
    TooLong(String),
}

impl Refusal {
    fn note(self) -> Option<String> {
        match self {
            Refusal::Nothing => None,
            Refusal::Preparing => {
                Some("The message can be sent once its attachments are ready.".to_owned())
            }
            Refusal::TooLong(why) => Some(format!("This message can't be sent: {why}.")),
        }
    }
}

/// Why `text`, with `attachments`, can't be sent now; `None` when it can. Too
/// long, the server would refuse it, so it stays here to cut down.
fn send_refusal(text: &str, attachments: Sendable) -> Option<Refusal> {
    if attachments.preparing > 0 {
        Some(Refusal::Preparing)
    } else if text.trim().is_empty() && !attachments.any {
        Some(Refusal::Nothing)
    } else {
        message_refusal(text).map(Refusal::TooLong)
    }
}

/// The text, cursor and condition of the core's draft in `view`.
fn filled(view: &SessionComposerView) -> (String, usize, RunWhen) {
    match &view.draft {
        Some(draft) => (draft.text.clone(), draft.cursor, draft.when),
        None => (String::new(), 0, RunWhen::Always),
    }
}

/// `text` with `words` put in at `cursor` (in `char`s), a space on either side
/// where they would touch other words, and the cursor after them.
fn insert_spoken(text: &str, cursor: usize, words: &str) -> (String, usize) {
    let at = byte_at(text, cursor);
    let (before, after) = text.split_at(at);
    let lead = if before.is_empty() || before.ends_with(char::is_whitespace) {
        ""
    } else {
        " "
    };
    let trail = if after.is_empty() || after.starts_with(char::is_whitespace) {
        ""
    } else {
        " "
    };
    let cursor = before.chars().count() + lead.chars().count() + words.chars().count();
    (format!("{before}{lead}{words}{trail}{after}"), cursor)
}

/// `text` with `inserted` put in at `cursor` (in `char`s; one past the end is
/// the end), and the cursor after it.
fn insert(text: &str, cursor: usize, inserted: &str) -> (String, usize) {
    let cursor = cursor.min(text.chars().count());
    let mut text = text.to_owned();
    text.insert_str(byte_at(&text, cursor), inserted);
    (text, cursor + inserted.chars().count())
}

/// The byte offset of char `cursor` of `text`; its end past the last.
fn byte_at(text: &str, cursor: usize) -> usize {
    text.char_indices()
        .nth(cursor)
        .map_or(text.len(), |(at, _)| at)
}

/// The condition after `when` in the chip's cycle: always → if ok → if failed
/// → always.
fn next_when(when: RunWhen) -> RunWhen {
    match when {
        RunWhen::Always => RunWhen::OnSuccess,
        RunWhen::OnSuccess => RunWhen::OnFailure,
        RunWhen::OnFailure => RunWhen::Always,
    }
}

/// The picker as shown for `query` over `commands` (newest first), with
/// `selected` highlighted, clamped to the rows shown.
fn history_search(commands: &[String], query: &str, selected: usize) -> HistorySearch {
    let matches = search_history(commands, query, usize::MAX);
    let matching = matches.len();
    let rows: Vec<HistoryRow> = matches
        .into_iter()
        .take(HISTORY_SEARCH_ROWS)
        .map(|found| HistoryRow {
            command: found.command.to_owned(),
            matched: found.matched,
        })
        .collect();
    let empty_label = if commands.is_empty() {
        Some("No shell commands yet")
    } else if rows.is_empty() {
        Some("No match")
    } else {
        None
    };
    HistorySearch {
        selected: rows.len().checked_sub(1).map(|last| selected.min(last)),
        rows,
        count_label: format!("{matching}/{}", commands.len()),
        empty_label,
    }
}

/// How many rows the picker shows for `query` over `commands`.
fn history_rows(commands: &[String], query: &str) -> usize {
    search_history(commands, query, HISTORY_SEARCH_ROWS).len()
}

fn snippet_row(snippet: &Snippet) -> SnippetRow {
    let first = clean_line(snippet.text.trim_start());
    SnippetRow {
        id: snippet.id,
        label: snippet
            .name
            .as_deref()
            .map_or_else(|| first.clone(), clean_line),
        detail: snippet.name.is_some().then_some(first),
        name: snippet.name.clone(),
        text: snippet.text.clone(),
    }
}

impl SessionPage {
    /// Takes what the user typed: `edit`'s text and cursor, in the field filled
    /// at its `rev`. An edit of an older `rev` changes nothing, so a
    /// late keystroke can't overwrite what the page put in since. Saved once
    /// the typing pauses, or at once while the app is `away`. The screen only
    /// when what it shows changed beyond the field, as the send button lit.
    pub fn edit_draft(
        &mut self,
        session: SessionId,
        edit: DraftEdit,
        away: bool,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Option<SessionScreen> {
        let DraftEdit { rev, text, cursor } = edit;
        self.follow_composer(now, modules.core);
        let composer = self.open_composer(session, modules.core)?;
        if composer.rev != rev {
            return None;
        }
        if composer.text != text {
            composer.text = text;
            composer.cursor = cursor;
            composer.saver.edited(now);
            composer.history.end();
            // The picker's query changed: back to its newest match.
            if composer.history_search.is_some() {
                composer.history_search = Some(0);
            }
        } else if composer.cursor != cursor {
            // A caret move is not an edit: it keeps browsing.
            composer.cursor = cursor;
            composer.saver.edited(now);
        }
        if away {
            composer.save(now, true, modules.core);
        }
        self.composer_changed(session, modules.core)
    }

    /// Sends the message, or runs the shell command, written in the field
    /// filled at `rev`, stored before this returns, and empties the field. A
    /// message waits for its attachments being prepared, and one too long
    /// stays to cut down. A second tap, on a field emptied since, sends
    /// nothing, as for a session the page is not open on.
    pub fn send(
        &mut self,
        session: SessionId,
        rev: u32,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let sendable = self.sendable(session, modules.core);
        let action = self
            .open_composer(session, modules.core)
            .filter(|composer| composer.rev == rev)
            .and_then(|composer| composer.sending(sendable));
        if let Some(action) = action {
            if let Err(error) = modules.core.dispatch(action) {
                tracing::warn!(session = %session.0, %error, "message not sent");
                return Err(SessionPageError::NotSent);
            }
            // The enqueue dropped the core's draft.
            self.revs += 1;
            let rev = self.revs;
            if let Some(composer) = self.composer.as_mut() {
                composer.text.clear();
                composer.cursor = 0;
                composer.rev = rev;
                composer.when = RunWhen::Always;
                composer.saver = DraftSaver::at(session, composer.saver.draft_rev());
                composer.history.end();
                composer.history_search = None;
            }
            self.preparations.clear_refusals(session);
        }
        self.run(session, modules.core, |_| None)
    }

    /// Shows the next older (`older`) or newer earlier message, or in shell
    /// mode command; newer than the newest is what was being written. What
    /// shows is the draft, saved as typed text is. Past either end nothing
    /// changes.
    pub fn recall(
        &mut self,
        session: SessionId,
        older: bool,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let next_rev = self.revs + 1;
        if let Some(composer) = self.open_composer(session, modules.core) {
            let stash = (composer.text.clone(), composer.cursor);
            let mode = composer.mode;
            let next = if older {
                let list = std::cell::OnceCell::new();
                composer
                    .history
                    .older(
                        || {
                            list.get_or_init(|| modules.core.session_recalls(session, mode))
                                .iter()
                                .map(String::as_str)
                                .collect()
                        },
                        || stash,
                    )
                    .map(|shown| (shown.to_owned(), shown.chars().count()))
            } else {
                composer.history.newer().map(|recall| match recall {
                    Recall::Prompt(shown) => (shown.to_owned(), shown.chars().count()),
                    Recall::Stash(stash) => stash,
                })
            };
            if let Some((text, cursor)) = next {
                composer.put(text, cursor, next_rev, now);
                self.revs = next_rev;
            }
        }
        self.run(session, modules.core, |_| None)
    }

    /// Opens the shell history picker on its newest match. Only in shell mode.
    pub fn open_history_search(
        &mut self,
        session: SessionId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        if let Some(composer) = self
            .open_composer(session, modules.core)
            .filter(|composer| composer.shell())
        {
            composer.history.end();
            composer.history_search = Some(0);
        }
        self.run(session, modules.core, |_| None)
    }

    /// Moves the open picker's selection a row down the matches (`older`) or
    /// up, clamped at both ends.
    pub fn move_history_search(
        &mut self,
        session: SessionId,
        older: bool,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let commands = modules.core.session_composer(session);
        if let Some(composer) = self.open_composer(session, modules.core)
            && let Some(selected) = composer.history_search
            && let Some(view) = commands
        {
            let rows = history_rows(&view.shell_history, &composer.text);
            composer.history_search = Some(if older {
                (selected + 1).min(rows.saturating_sub(1))
            } else {
                selected.saturating_sub(1)
            });
        }
        self.run(session, modules.core, |_| None)
    }

    /// Puts row `row` of the open picker (its selected row for `None`) into
    /// the field, without running it, and closes the picker. A row with no
    /// command only closes it; a closed picker changes nothing.
    pub fn accept_history_search(
        &mut self,
        session: SessionId,
        row: Option<usize>,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let next_rev = self.revs + 1;
        let commands = modules.core.session_composer(session);
        if let Some(composer) = self.open_composer(session, modules.core)
            && let Some(selected) = composer.history_search.take()
            && let Some(view) = commands
        {
            let command = search_history(&view.shell_history, &composer.text, HISTORY_SEARCH_ROWS)
                .get(row.unwrap_or(selected))
                .map(|found| found.command.to_owned());
            if let Some(command) = command {
                let cursor = command.chars().count();
                composer.put(command, cursor, next_rev, now);
                self.revs = next_rev;
            }
        }
        self.run(session, modules.core, |_| None)
    }

    /// Closes the shell history picker.
    pub fn close_history_search(
        &mut self,
        session: SessionId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        if let Some(composer) = self.open_composer(session, modules.core) {
            composer.history_search = None;
        }
        self.run(session, modules.core, |_| None)
    }

    /// Steps the condition the shell command being written runs on: always →
    /// if ok → if failed → always. Saved with the draft, blank or not. Only in
    /// shell mode.
    pub fn cycle_condition(
        &mut self,
        session: SessionId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        if let Some(composer) = self
            .open_composer(session, modules.core)
            .filter(|composer| composer.shell())
        {
            composer.when = next_when(composer.when);
            composer.saver.edited(now);
        }
        self.run(session, modules.core, |_| None)
    }

    /// Puts snippet `snippet` in at the cursor, and marks it used; both are
    /// stored before this returns. One that is gone changes nothing.
    pub fn insert_snippet(
        &mut self,
        session: SessionId,
        snippet: SnippetId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let next_rev = self.revs + 1;
        let found = self.snippet(session, snippet, modules.core);
        let mut used = false;
        if let Some(composer) = self.open_composer(session, modules.core)
            && let Some(found) = found
        {
            let (text, cursor) = insert(&composer.text, composer.cursor, &found.text);
            composer.put(text, cursor, next_rev, now);
            composer.history.end();
            // Saved first: marking it used keeps the text in too.
            composer.save(now, true, modules.core);
            self.revs = next_rev;
            used = true;
        }
        self.run(session, modules.core, |_| {
            used.then_some((Action::UseSnippet(snippet), SessionPageError::NotSaved))
        })
    }

    /// Runs the saved shell command `snippet` as it is, always, and marks it
    /// used, both stored before this returns; the command being written stays.
    /// Only in shell mode; one that is gone changes nothing.
    pub fn run_snippet(
        &mut self,
        session: SessionId,
        snippet: SnippetId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let found = self
            .snippet(session, snippet, modules.core)
            .filter(|_| self.composer_mode(session, modules.core) == Some(ComposerMode::Shell));
        let answer = self.run_all(session, modules.core, |_| {
            let found = found?;
            let run = Action::RunShell {
                session_id: session,
                command: found.text,
                when: RunWhen::Always,
            };
            Some((
                vec![run, Action::UseSnippet(snippet)],
                SessionPageError::NotSent,
            ))
        });
        // The enqueue dropped the core's shell draft, which the field still
        // shows: it is unsaved again.
        if let Some(composer) = self.open_composer(session, modules.core) {
            composer.saver.edited(now);
            composer.save(now, true, modules.core);
        }
        answer
    }

    /// Keeps what is written as a snippet named `name` (a blank one is named by
    /// its first line), stored before this returns. Blank text changes nothing.
    pub fn save_as_snippet(
        &mut self,
        session: SessionId,
        name: String,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let saved = self
            .open_composer(session, modules.core)
            .filter(|composer| composer.savable())
            .map(|composer| Action::SaveSnippet {
                name,
                text: composer.text.clone(),
                kind: composer.mode,
            });
        self.run(session, modules.core, |_| {
            saved.map(|action| (action, SessionPageError::SnippetNotSaved))
        })
    }

    /// Gives snippet `snippet` the name `name` (blank for none) and the text
    /// `text`, stored before this returns. One the composer no longer lists
    /// changes nothing.
    pub fn edit_snippet(
        &mut self,
        session: SessionId,
        snippet: SnippetId,
        name: String,
        text: String,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let found = self.snippet(session, snippet, modules.core);
        self.run(session, modules.core, |_| {
            found?;
            let edit = Action::EditSnippet {
                id: snippet,
                name,
                text,
            };
            Some((edit, SessionPageError::SnippetNotEdited))
        })
    }

    /// Deletes snippet `snippet`, stored before this returns. One the composer
    /// no longer lists changes nothing.
    pub fn delete_snippet(
        &mut self,
        session: SessionId,
        snippet: SnippetId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let found = self.snippet(session, snippet, modules.core);
        self.run(session, modules.core, |_| {
            found?;
            Some((
                Action::DeleteSnippet(snippet),
                SessionPageError::SnippetNotDeleted,
            ))
        })
    }

    /// Sends the recording at `recording` to be transcribed, stored before this
    /// returns; its words come into the field where the cursor is once ready.
    /// For a session the page is not open on, the recording is thrown away.
    pub fn transcribe(
        &mut self,
        session: SessionId,
        recording: PathBuf,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        if !self.is_open_on(session) {
            if let Err(error) = std::fs::remove_file(&recording) {
                tracing::warn!(%error, "a recording could not be removed");
            }
            return self.run(session, modules.core, |_| None);
        }
        self.run(session, modules.core, |_| {
            let action = Action::Transcribe {
                session_id: session,
                recording,
            };
            Some((action, SessionPageError::NotTranscribed))
        })
    }

    /// Tries a failed transcription again, stored before this returns.
    pub fn retry_transcription(
        &mut self,
        session: SessionId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        self.run(session, modules.core, |core| {
            let failed = matches!(
                core.session_composer(session)?.transcription,
                Some(TranscriptionState::Failed(_))
            );
            let action = Action::RetryTranscription {
                session_id: session,
            };
            failed.then_some((action, SessionPageError::NotTranscribed))
        })
    }

    /// Gives a transcription up, and its recording, stored before this returns.
    pub fn end_transcription(
        &mut self,
        session: SessionId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        self.run(session, modules.core, |core| {
            core.session_composer(session)?.transcription?;
            let action = Action::EndTranscription {
                session_id: session,
            };
            Some((action, SessionPageError::NotSaved))
        })
    }

    /// Saves the draft whose typing paused long enough by `now`, whether or not
    /// the page is open.
    pub fn save_due(&mut self, now: Instant, modules: SessionModules<'_>) {
        if let Some(composer) = &mut self.composer {
            composer.save(now, false, modules.core);
        }
    }

    /// Saves the draft at once: the page leaves it, the app goes away, or the
    /// hub stops.
    pub(super) fn save_now(&mut self, now: Instant, core: &mut Core) {
        if let Some(composer) = &mut self.composer {
            composer.save(now, true, core);
        }
    }

    /// When [`SessionPage::save_due`] has a draft to save; `None` while none
    /// waits.
    pub(super) fn draft_wake(&self) -> Option<Instant> {
        self.composer.as_ref()?.saver.next_wake()
    }

    /// Makes the composer the open session's, as the core holds it now: the
    /// draft of another session, or of the mode the core left, is saved first;
    /// a draft the core rewrote is taken as it is; a transcript that is ready
    /// goes in at the cursor, saved before its end is dispatched. Unsaved typing
    /// stays when nothing changed.
    pub(super) fn follow_composer(&mut self, now: Instant, core: &mut Core) {
        let State::Open { session, .. } = &self.state else {
            return;
        };
        let session = *session;
        let Some(view) = core.session_composer(session) else {
            return;
        };
        if !self
            .composer
            .as_ref()
            .is_some_and(|composer| composer.follows(session, &view))
        {
            if let Some(old) = &mut self.composer
                && (old.session != session || old.mode != view.mode)
            {
                // What was typed is the old session's, or the old mode's.
                old.save(now, true, core);
            }
            let kept = self
                .composer
                .take()
                .filter(|old| old.session == session && old.mode == view.mode);
            self.revs += 1;
            let mut composer = Composer::load(session, &view, self.revs);
            if let Some(kept) = kept {
                // The same composer, its draft rewritten: browsing ends.
                composer.transcript_taken = kept.transcript_taken;
            }
            self.composer = Some(composer);
        }
        let next_rev = self.revs + 1;
        let Some(composer) = self.composer.as_mut() else {
            return;
        };
        match &view.transcription {
            Some(TranscriptionState::Ready(words))
                if composer.mode == ComposerMode::Agent && !composer.transcript_taken =>
            {
                let (text, cursor) = insert_spoken(&composer.text, composer.cursor, words);
                composer.put(text, cursor, next_rev, now);
                composer.history.end();
                composer.transcript_taken = true;
                self.revs = next_rev;
                composer.save(now, true, core);
                let end = Action::EndTranscription {
                    session_id: session,
                };
                if let Err(error) = core.dispatch(end) {
                    // The words are in; the core offers them again.
                    tracing::warn!(session = %session.0, %error, "transcription not ended");
                }
            }
            Some(TranscriptionState::Ready(_)) => {}
            Some(TranscriptionState::Transcribing | TranscriptionState::Failed(_)) | None => {
                composer.transcript_taken = false;
            }
        }
    }

    /// Gives the field a new `rev`, so a view of the session built anew takes
    /// what the composer holds.
    pub(super) fn refill_composer(&mut self, session: SessionId) {
        let next_rev = self.revs + 1;
        if let Some(composer) = self
            .composer
            .as_mut()
            .filter(|composer| composer.session == session)
        {
            composer.rev = next_rev;
            self.revs = next_rev;
        }
    }

    /// The composer, while the page is open on `session` and the composer
    /// follows the core's draft of it.
    fn open_composer(&mut self, session: SessionId, core: &Core) -> Option<&mut Composer> {
        if !self.is_open_on(session) {
            return None;
        }
        let view = core.session_composer(session)?;
        self.composer
            .as_mut()
            .filter(|composer| composer.follows(session, &view))
    }

    /// The mode of `session`'s composer, while the page is open on it.
    fn composer_mode(&self, session: SessionId, core: &Core) -> Option<ComposerMode> {
        self.is_open_on(session)
            .then(|| core.session_composer(session))
            .flatten()
            .map(|view| view.mode)
    }

    /// Snippet `snippet` of the composer's kind, while the page is open on
    /// `session`.
    fn snippet(&self, session: SessionId, snippet: SnippetId, core: &Core) -> Option<Snippet> {
        if !self.is_open_on(session) {
            return None;
        }
        core.session_composer(session)?
            .snippets
            .into_iter()
            .find(|found| found.id == snippet)
    }

    /// The composer's part of the last screen made anew, the rest kept; the
    /// screen only when it changed beyond the field's text and cursor, which
    /// are the user's while they type.
    fn composer_changed(&mut self, session: SessionId, core: &Core) -> Option<SessionScreen> {
        let sendable = self.sendable(session, core);
        let view = core.session_composer(session)?;
        let composer = composer_screen(
            session,
            self.composer.as_ref(),
            self.revs + 1,
            &view,
            sendable,
        );
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        let screen = (**shown).as_mut()?;
        let typed = ComposerScreen {
            text: screen.composer.text.clone(),
            cursor: screen.composer.cursor,
            ..composer.clone()
        };
        let changed = typed != screen.composer;
        screen.composer = composer;
        changed.then(|| screen.clone())
    }

    /// What `session`'s next message carries besides its text.
    fn sendable(&self, session: SessionId, core: &Core) -> Sendable {
        let held = core.draft_attachments(session).unwrap_or_default();
        Sendable {
            any: !held.images.is_empty() || !held.files.is_empty(),
            preparing: self.preparations.count(session),
        }
    }
}

/// The composer as `session`'s screen shows it: `composer` while it follows
/// the core's draft, else the core's draft as the next follow takes it, under
/// `next_rev`.
pub(super) fn composer_screen(
    session: SessionId,
    composer: Option<&Composer>,
    next_rev: u32,
    view: &SessionComposerView,
    attachments: Sendable,
) -> ComposerScreen {
    match composer.filter(|composer| composer.follows(session, view)) {
        Some(composer) => composer.screen(view, attachments),
        None => Composer::load(session, view, next_rev).screen(view, attachments),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_words_are_spaced_from_their_neighbours() {
        assert_eq!(insert_spoken("", 0, "hi"), ("hi".into(), 2));
        assert_eq!(insert_spoken("ab", 1, "x"), ("a x b".into(), 3));
        assert_eq!(insert_spoken("a ", 2, "x"), ("a x".into(), 3));
        assert_eq!(insert_spoken("é", 1, "x"), ("é x".into(), 3));
    }

    #[test]
    fn a_snippet_goes_in_at_the_cursor_counted_in_chars() {
        assert_eq!(insert("éa", 1, "XY"), ("éXYa".into(), 3));
        assert_eq!(insert("a", 9, "b"), ("ab".into(), 2));
    }

    #[test]
    fn a_message_waits_for_its_attachments_and_a_long_one_is_refused() {
        let none = Sendable {
            any: false,
            preparing: 0,
        };
        assert_eq!(send_refusal("  ", none), Some(Refusal::Nothing));
        assert_eq!(send_refusal("hi", none), None);
        let image = Sendable { any: true, ..none };
        assert_eq!(send_refusal("", image), None, "an image alone is a message");
        let preparing = Sendable {
            preparing: 1,
            ..none
        };
        assert_eq!(send_refusal("hi", preparing), Some(Refusal::Preparing));
        let long = "x".repeat(skywave_proto::limits::MESSAGE_MAX_BYTES + 1);
        assert!(matches!(
            send_refusal(&long, none),
            Some(Refusal::TooLong(_))
        ));
    }

    #[test]
    fn the_picker_clamps_its_selection_and_says_when_nothing_matches() {
        let commands = vec!["git status".to_owned(), "ls".to_owned()];
        let found = history_search(&commands, "gs", 5);
        assert_eq!(found.rows.len(), 1);
        assert_eq!(found.selected, Some(0));
        assert_eq!(found.count_label, "1/2");
        assert_eq!(found.rows[0].matched, [0, 4]);
        assert_eq!(
            history_search(&commands, "zz", 0).empty_label,
            Some("No match")
        );
        assert_eq!(
            history_search(&[], "", 0).empty_label,
            Some("No shell commands yet")
        );
    }
}

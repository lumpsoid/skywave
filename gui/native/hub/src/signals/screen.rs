use rinf::{RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::search::Utf16Range;
use super::session_list::CreatePrompt;

/// The screen to show, with everything on it but the timeline (its own
/// signal) and the banner. Sent whole whenever it changes; Dart replaces
/// it, and the navigator follows `screen` (D18).
#[derive(Debug, Clone, PartialEq, Serialize, RustSignal)]
pub struct ScreenUpdate {
    pub screen: ScreenView,
    /// `Back` goes somewhere; when false, system back leaves the app.
    pub can_go_back: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, SignalPiece)]
#[expect(
    clippy::large_enum_variant,
    reason = "one screen at a time, sent whole; boxing gains nothing"
)]
pub enum ScreenView {
    /// Never paired: Dart shows the pairing page, which has its own channel.
    Unpaired,
    /// The session list, which has its own channel.
    SessionList,
    Session {
        session: SessionScreen,
    },
}

/// The open session, but its timeline and what the session page's own channel
/// holds (`SessionShown`).
#[derive(Debug, Clone, PartialEq, Serialize, SignalPiece)]
pub struct SessionScreen {
    pub session_id: String,
    /// `new context queued`, `new context failed: <why>`, while on its way.
    pub clear_label: Option<String>,
    /// `switch queued`, `switch failed: <why>`, while on its way.
    pub switch_label: Option<String>,
    /// Offer "New context"; false in a context with no message yet.
    pub can_clear: bool,
    /// The contexts the picker lists, in order.
    pub contexts: Vec<ContextRow>,
    /// The context messages go to.
    pub context_id: String,
    /// The context the timeline is filtered to; `None` for the whole session.
    pub viewing_id: Option<String>,
    /// `Viewing start — messages go to velvet walrus`; `None` while the
    /// whole session or the current context shows.
    pub viewing_hint: Option<String>,
    /// The subagent whose own steps the timeline shows; `None` in the main
    /// view.
    pub subagent: Option<SubagentHeaderView>,
    pub composer: ComposerView,
    /// This device's snippets for the composer's picker, the most recently
    /// used or saved first.
    pub snippets: Vec<SnippetView>,
    /// The create prompt, while recreating this refused session.
    pub create: Option<CreatePrompt>,
    /// What the page's body shows (`ShowView` switches it); always `Chat`
    /// in a subagent's view.
    pub view: SessionViewKind,
    /// The tabs under the header, in order: Chat, then Shell while the
    /// server runs shell commands (or shell mode is on), then Screen where
    /// it drives screens. None in a subagent's view.
    pub tabs: Vec<ViewTab>,
}

/// One of the session page's views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum SessionViewKind {
    /// The timeline, with the agent composer.
    Chat,
    /// This session's shell runs, with the shell composer.
    Shell,
    /// The app screen the server drives.
    Screen,
}

/// A tab of the session page: `Chat`, `Shell`, `Screen`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ViewTab {
    pub kind: SessionViewKind,
    pub label: String,
}

/// The subagent a session view shows, for its header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SubagentHeaderView {
    /// Its `Agent` call: which subagent this is.
    pub call: String,
    /// As its call's title.
    pub title: String,
    /// Where it is: the session, then the subagents it runs under,
    /// outermost first: `work › outer`.
    pub trail: String,
    /// `running · 14 steps · Write src/sync.rs`, `finished · 14 steps`.
    pub status_label: String,
    /// Still at work.
    pub live: bool,
    /// The task to stop with `SessionIntent::StopTask` while it runs as one; `None` for
    /// a finished subagent and for a foreground one, which has no task
    /// (Interrupt ends it with the turn).
    pub task_id: Option<String>,
}

/// One context in the picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ContextRow {
    pub context_id: String,
    /// `velvet walrus · fix the flaky test`, or the name alone.
    pub label: String,
    /// Messages go here.
    pub current: bool,
    /// `queued`, `sending`, ...: this device's clear or switch making it
    /// current, while on its way.
    pub outgoing_label: Option<String>,
    /// The session it was moved to, when it was.
    pub moved_to_session_id: Option<String>,
    /// `moved → “fix the flaky test”`; `None` for one not moved.
    pub moved_label: Option<String>,
    /// Offer "Move to new session".
    pub can_move: bool,
    /// Why it cannot move; `None` while it can, or once moved.
    pub move_refusal: Option<String>,
    /// The command to discard to drop this device's refused or untried move
    /// of it.
    pub discard_move: Option<String>,
}

/// A saved prompt, as the composer's picker lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SnippetView {
    pub snippet_id: String,
    /// Its name, or else its text's first line.
    pub label: String,
    /// Its text's first line under a name; `None` without one.
    pub detail: Option<String>,
    /// Its name and whole text as saved, for the editor.
    pub name: Option<String>,
    pub text: String,
}

/// The composer. Dart's text field is the user's while typing (reported
/// with `DraftEdited`); it takes `text` and `cursor_utf16` only when
/// `rev` changes: the session opened, the core rewrote the draft, a prompt
/// was recalled, or a sent message cleared it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ComposerView {
    pub text: String,
    pub cursor_utf16: u32,
    pub rev: u32,
    /// While browsing earlier prompts: `2 of 5`, 1 the newest.
    pub history_label: Option<String>,
    /// The shell history picker, while open: every session's commands the
    /// text matches, the newest first.
    pub history_search: Option<HistorySearchView>,
    /// `to the main agent` in a subagent's view, which takes no message
    /// of its own.
    pub to_label: Option<String>,
    /// What the composer writes: a message to the agent, or a shell
    /// command (the Shell tab, `ShowView`). Its text is that mode's draft.
    pub mode: ComposerModeView,
    /// In shell mode, the prompt at the start of the field.
    pub prompt: Option<ShellPromptView>,
    /// The images of the agent draft, in the order they were attached; none
    /// in shell mode.
    pub images: Vec<ComposerImage>,
    /// The non-image files of the agent draft, in the order attached; none
    /// in shell mode.
    pub files: Vec<ComposerFile>,
    /// Images and files picked or pasted and still being prepared: a message
    /// waits for them.
    pub preparing: u32,
    /// The microphone may show (D69): agent mode, and the server transcribes
    /// recordings. Dart adds its own platform check.
    pub microphone: bool,
    /// The session's recording on its way to text; `None` without one, and
    /// once its words are in `text`.
    pub transcription: Option<ComposerTranscription>,
}

/// A recording of the composer's session being transcribed, or failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ComposerTranscription {
    /// Why it failed, for the person to try again (`RetryTranscription`) or
    /// give up (`EndTranscription`); `None` while it is under way.
    pub failure: Option<String>,
}

/// The shell history picker, as shown above the composer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct HistorySearchView {
    /// Row 0 is the newest; at most a hundred.
    pub rows: Vec<HistoryRowView>,
    /// None when there are no rows.
    pub selected: Option<u32>,
    /// `matching/total`, e.g. `3/120`.
    pub count_label: String,
    /// Shown instead of rows: "No shell commands yet" when the history is
    /// empty, "No match" when nothing matches.
    pub empty_label: Option<String>,
}

/// One command the picker shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct HistoryRowView {
    pub command: String,
    /// The chars the query matched, in UTF-16 code units.
    pub matched: Vec<Utf16Range>,
}

/// An image of the composer's draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ComposerImage {
    /// The image's sha256, 64 hex digits; it names the image to detach.
    pub sha256: String,
    /// The prepared image's file on this device, for a thumbnail.
    pub path: String,
    /// `812 B`, `1.2 MiB`.
    pub size_label: String,
}

/// A non-image file of the composer's draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ComposerFile {
    /// The name it is written as in the workdir root; it names the file to
    /// detach.
    pub name: String,
    /// `812 B`, `1.2 MiB`.
    pub size_label: String,
    /// The file carries a replacement: the user agreed to write over a file
    /// of this name in the workdir.
    pub replaces: bool,
}

/// The shell prompt in its parts, shown in order: `work [if ok ✓] $`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ShellPromptView {
    /// The last part of the session's cwd: `work`; `None` before any is
    /// known.
    pub cwd: Option<String>,
    /// The condition chip's label: `if ok ✓`, `if failed ✗`; `None` for
    /// always. `CycleCondition` steps it; it resets after each run sent.
    pub when_label: Option<String>,
    /// What closes the prompt: `$`.
    pub sigil: String,
}

/// What a session's composer writes on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum ComposerModeView {
    Agent,
    Shell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum AgentState {
    Idle,
    /// Its create is on its way: the server has not made it yet.
    Creating,
    Working,
    AwaitingApproval,
    Errored,
    Stopped,
}

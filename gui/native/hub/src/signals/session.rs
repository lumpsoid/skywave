use std::fmt;

use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::approvals::DecisionView;
use super::crop::BlobTargetView;
use super::screen::AgentState;
use super::search::{SearchHit, Utf16Range};
use super::session_info::InfoFieldView;
use super::session_list::{CreatePrompt, CreatePromptIntent, NoteView};
use super::timeline::{BlobFacts, OutgoingView, SectionView, TimelineRow};

/// A session-page intent from Dart, answered with a [`SessionShown`] while the
/// page is open and its session is on this device.
///
/// An intent names its session, and changes nothing if the page is not open on
/// it, or if it asks for what is already so or waited for. The current mode,
/// model or effort takes back a switch still waiting.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum SessionIntent {
    /// The page is on top, on `session_id`, in place of any other session it
    /// was open on. `epoch` is the last `HubFailed::epoch` Dart saw (0 before
    /// any). `visit` tells this opening from every other of this run of the
    /// app. With a `hit`, a search page hit opens in its timeline: the
    /// matches of its query marked, and its item current and shown once the
    /// timeline holds it. With a `subagent`, an `Agent` call (a row's `opens`,
    /// a task's `call`), the page is that subagent's and shows its own steps;
    /// messages still go to the main agent.
    Open {
        epoch: u32,
        visit: u32,
        session_id: String,
        subagent: Option<String>,
        hit: Option<SessionHit>,
    },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close {
        visit: u32,
    },
    SetMode {
        session_id: String,
        mode: PermissionModeView,
    },
    /// `model` is an offered model's id, or any name typed in.
    SetModel {
        session_id: String,
        model: String,
    },
    SetEffort {
        session_id: String,
        effort: EffortView,
    },
    /// `on` is the switch's `turn_on`.
    SetSafetyCheck {
        session_id: String,
        on: bool,
    },
    /// A blank `name` restores the default title.
    Rename {
        session_id: String,
        name: String,
    },
    SetArchived {
        session_id: String,
        archived: bool,
    },
    /// Start a session in the same workdir; Rust opens it. `new_session_id`
    /// is the frame's `next_session_id`, so a second tap starts none.
    CreateLike {
        session_id: String,
        new_session_id: String,
    },
    /// Open the prompt that recreates the session, whose create was refused
    /// (the `Creating` row's Recreate).
    StartRecreate {
        session_id: String,
    },
    /// What the user did in that prompt. Nothing completes its workdir, so
    /// `Complete`, `Move` and `Enter` change nothing.
    Recreate {
        session_id: String,
        intent: CreatePromptIntent,
    },
    /// Stop the agent; a message starts it again.
    StopAgent {
        session_id: String,
    },
    /// End one of the background tasks, the agent otherwise running on.
    StopTask {
        session_id: String,
        task_id: String,
    },
    /// Start a new, empty context: messages go to it from then on.
    NewContext {
        session_id: String,
    },
    /// Make `context_id` the context messages go to; the agent resumes its
    /// conversation.
    SwitchContext {
        session_id: String,
        context_id: String,
    },
    /// Continue `context_id` as a session of its own; here it stays as it was.
    MoveContext {
        session_id: String,
        context_id: String,
    },
    /// Drop this device's move of `context_id` that the server refused or never
    /// saw.
    DiscardMove {
        session_id: String,
        context_id: String,
    },
    /// Show only `context_id`'s part of the timeline; `None`, or the current
    /// context, shows the whole session. Where messages go stays.
    ViewContext {
        session_id: String,
        context_id: Option<String>,
    },
    /// Show `view`, a tab. Chat and Shell set what the composer writes; the mode
    /// left keeps its text as a draft.
    ShowView {
        session_id: String,
        view: SessionViewKind,
    },
    /// End the agent's turn; the agent runs on.
    Interrupt {
        session_id: String,
    },
    /// Try the link again now, from the Now strip.
    RetryLink {
        session_id: String,
    },
    /// Answer the approval `approval_id`; `rule` grants the offered rule of that
    /// index with it. A denial declines a question.
    Resolve {
        session_id: String,
        approval_id: String,
        decision: DecisionView,
        rule: Option<u32>,
    },
    /// Trust each of `rules`, the first words of a command the approval offers,
    /// then approve it.
    TrustAndApprove {
        session_id: String,
        approval_id: String,
        rules: Vec<Vec<String>>,
    },
    /// Pick `option` of the question's part `part`, or take the pick back, as
    /// `on` says. Where `one_tap` is set, the pick is the answer.
    Pick {
        session_id: String,
        question_id: String,
        part: u32,
        option: u32,
        on: bool,
    },
    /// The user's own words for part `part`, on each edit; `rev` is that of the
    /// `OwnAnswerView` the field was filled from.
    WriteAnswer {
        session_id: String,
        question_id: String,
        part: u32,
        rev: u32,
        text: String,
    },
    /// Send what is picked and written, once `can_send`.
    SendAnswers {
        session_id: String,
        question_id: String,
    },
    /// Attach the files at `paths` (the picker's or a drop's) to the next message.
    /// An image, by its content, goes as one; any other file is written into the
    /// workdir under its name when the message is sent. Each is prepared first.
    AttachFiles {
        session_id: String,
        paths: Vec<String>,
    },
    /// Attach the image a paste or a keyboard insert carried.
    AttachImageBytes {
        session_id: String,
        image: PastedImage,
    },
    /// Take the image `sha256` (a `ComposerImage`'s) off the next message.
    DetachImage {
        session_id: String,
        sha256: String,
    },
    /// Take the file called `name` off the next message.
    DetachFile {
        session_id: String,
        name: String,
    },
    /// The composer's text or cursor changed (every keystroke), in the field
    /// filled at `rev` (`ComposerScreenView::rev`): an edit of an older one
    /// changes nothing. `cursor_utf16` is in UTF-16 code units.
    DraftEdited {
        session_id: String,
        rev: u32,
        text: String,
        cursor_utf16: u32,
    },
    /// Send what the field filled at `rev` holds: a message in agent mode, a
    /// shell command on the condition shown in shell mode. Once sent the field
    /// is emptied under a new `rev`, so a second tap sends nothing.
    Send {
        session_id: String,
        rev: u32,
    },
    /// Recall the next older (`older`) or newer earlier message into the
    /// composer; in shell mode, the earlier shell commands.
    Recall {
        session_id: String,
        older: bool,
    },
    /// Open the shell history picker (Ctrl-R); the composer's text is its query.
    OpenHistorySearch {
        session_id: String,
    },
    /// Move the picker's selection: `older` to the next row, else the previous.
    MoveHistorySearch {
        session_id: String,
        older: bool,
    },
    /// Put a row's command into the composer, without running it, and close the
    /// picker: `row` a tapped one, `None` the selected one.
    AcceptHistorySearch {
        session_id: String,
        row: Option<u32>,
    },
    /// Close the picker, keeping the text as typed.
    CloseHistorySearch {
        session_id: String,
    },
    /// Step the shell command's condition: always → if ok → if failed → always.
    CycleCondition {
        session_id: String,
    },
    /// Put a snippet's text into the composer at its cursor; the snippet lists
    /// first.
    InsertSnippet {
        session_id: String,
        snippet_id: String,
    },
    /// Run a saved shell command as it is, on no condition; the composer keeps
    /// what it holds.
    RunSnippet {
        session_id: String,
        snippet_id: String,
    },
    /// Keep what the composer holds as a snippet named `name` (blank: named by
    /// its first line); in shell mode as a saved shell command.
    SaveAsSnippet {
        session_id: String,
        name: String,
    },
    /// Give a snippet the composer lists `name` (blank for none) and `text`;
    /// one no longer listed changes nothing.
    EditSnippet {
        session_id: String,
        snippet_id: String,
        name: String,
        text: String,
    },
    /// Delete a snippet the composer lists; one no longer listed changes
    /// nothing.
    DeleteSnippet {
        session_id: String,
        snippet_id: String,
    },
    /// Transcribe the recording at `path`, a file Dart recorded and hands over:
    /// the core removes it once its transcription ends (D69). Its words come
    /// into the field where the cursor is.
    Transcribe {
        session_id: String,
        path: String,
    },
    /// Try the session's failed transcription again.
    RetryTranscription {
        session_id: String,
    },
    /// Give up on the session's transcription: one under way stops, and the
    /// recording goes.
    EndTranscription {
        session_id: String,
    },
    /// Show the row `key` names whole, downloading what it needs first; again
    /// retries a failed download. A row with nothing more to show, or one on
    /// its way, changes nothing.
    ExpandItem {
        session_id: String,
        key: String,
    },
    /// Show the row `key` names collapsed again.
    CollapseItem {
        session_id: String,
        key: String,
    },
    /// Show the finished steps the `Steps` row `key` folds, each as its own
    /// row under it, or fold them into it again, as `unfold` says.
    UnfoldSteps {
        session_id: String,
        key: String,
        unfold: bool,
    },
    /// Jump to the search's next `older` (else newer) match, round the ends,
    /// and show it, expanded or unfolded as it needs. No search open changes
    /// nothing.
    StepSearch {
        session_id: String,
        older: bool,
    },
    /// Close the search through the timeline.
    CloseSearch {
        session_id: String,
    },
    /// Download what the row `key` names needs to show whole, as `ExpandItem`
    /// would, and leave it collapsed. A row with nothing more to show, or one
    /// on its way, changes nothing.
    DownloadItem {
        session_id: String,
        key: String,
    },
    /// Download the blob of a row's section or image, or of the preview of the
    /// call to approve (a `BlobFacts`'s `blob_id`, a `RowImage`'s). One the
    /// screen offers no download of changes nothing.
    DownloadBlob {
        session_id: String,
        blob_id: String,
    },
    /// Delete a row's output (its `blob_target`'s `blob_id`) from the server
    /// and every device. Sent only once its `delete_question` was confirmed.
    DeleteBlob {
        session_id: String,
        blob_id: String,
    },
    /// Take back what a row has on its way (its `offers.take_back`'s
    /// `command_id`, or its `blob_target`'s `discard_id`), or dismiss it once
    /// refused.
    Discard {
        session_id: String,
        command_id: String,
    },
    /// Send the row's refused message (`command_id`, while
    /// `can_resend_replacing`) again, replacing the files found in the
    /// workdir; the head asks the user first.
    ResendReplacing {
        session_id: String,
        command_id: String,
    },
    /// Tell the server the safety check judged the shell call of a row's
    /// `feedback.call` wrong, as the row's `feedback.judgment` says, with an
    /// optional note.
    SafetyCheckFeedback {
        session_id: String,
        call: String,
        note: Option<String>,
    },
    /// Trust shell commands starting with `words` (one of a row's
    /// `rule_candidates`) in every session.
    TrustCommand {
        session_id: String,
        words: Vec<String>,
    },
    /// Take the row's message on its way (the `command_id` of its
    /// `offers.take_back`, a `TakeBack::Message`) back into the composer,
    /// before what is written there.
    EditQueued {
        session_id: String,
        command_id: String,
    },
    /// Keep the text of the message the row `key` names (one whose
    /// `offers.snippet` is set) as a snippet named `name`, blank for none.
    SaveSnippet {
        session_id: String,
        key: String,
        name: String,
    },
    /// Copy the content of the row `key` names (`what` as its `offers.copy`
    /// or `offers.copy_call` allow): the answer's `row_effect` says what to
    /// put on the clipboard, or why nothing was copied.
    Copy {
        session_id: String,
        key: String,
        what: CopyWhat,
    },
    /// Open the whole file of `blob_id`, a row's section's or image's: the
    /// answer's `row_effect` names the file, or says it is not downloaded yet.
    OpenFull {
        session_id: String,
        blob_id: String,
    },
    /// Show in chat the call the ask waits on (its `call_key`): its run of
    /// steps unfolds and it expands, and the answer's `row_effect` names the
    /// row to scroll to.
    ShowCall {
        session_id: String,
        key: String,
    },
    /// The shell's stop key: stops the running run, else takes back or stops
    /// the newest waiting one; nothing when nothing runs or waits.
    StopShell {
        session_id: String,
    },
    /// A run's own stop (`run_id`, a `ShellRunView`'s `key`, while `can_stop`):
    /// this device's run the server never saw is taken back, any other stopped.
    StopShellRun {
        session_id: String,
        run_id: String,
    },
    /// Show a run's whole output in its row (`whole`), downloading it first;
    /// again retries a failed download.
    ExpandShellRun {
        session_id: String,
        run_id: String,
    },
    /// Show a run with its tail only again.
    CollapseShellRun {
        session_id: String,
        run_id: String,
    },
    /// Copy a run's whole output: the answer's `row_effect`, keyed
    /// `r:<run_id>`, says what to put on the clipboard, or why nothing was
    /// copied (an output not downloaded yet is asked for).
    CopyShellOutput {
        session_id: String,
        run_id: String,
    },
    /// Keep a run's command as a saved shell command named `name`, blank for
    /// none.
    SaveShellCommand {
        session_id: String,
        run_id: String,
        name: String,
    },
    /// Ask again which devices are attached, while the app screen shows.
    ListScreenDevices {
        session_id: String,
    },
    /// Show the device `serial`, one the app screen lists, and ask for its
    /// capture; it shows once that is saved.
    PickScreenDevice {
        session_id: String,
        serial: String,
    },
    /// Capture the shown device's screen again.
    CaptureScreen {
        session_id: String,
    },
    /// A tap at `x`, `y` of the capture `capture_id` (the app screen's), in its
    /// pixels. One aimed at a capture already replaced changes nothing.
    TapScreen {
        session_id: String,
        capture_id: String,
        x: u32,
        y: u32,
    },
    /// A swipe of the capture `capture_id`, in its pixels, as `TapScreen`.
    SwipeScreen {
        session_id: String,
        capture_id: String,
        from_x: u32,
        from_y: u32,
        to_x: u32,
        to_y: u32,
    },
    /// A hardware key pressed on the capture `capture_id`'s screen, as
    /// `TapScreen`.
    PressScreenKey {
        session_id: String,
        capture_id: String,
        key: AppScreenKeyView,
    },
    /// The field's `text`, filled at `rev` (the app screen's `text_rev`), typed
    /// on the capture `capture_id`'s screen. Once it is queued `text_rev`
    /// changes and the field empties; a send of an older `rev` (a second press)
    /// and blank text change nothing.
    TypeOnScreen {
        session_id: String,
        capture_id: String,
        rev: u32,
        text: String,
    },
    /// A page of Dart's covers the page of `visit`: it ends as by `Close`,
    /// but what it showed (the app screen) shows again at its next `Open`.
    /// One that comes after the next `Open` changes nothing.
    Cover {
        visit: u32,
    },
    /// Whether the newest row of the timeline of `session_id` is on screen:
    /// what reaches the session while it is counts as read. `subagent` names
    /// the `Agent` call of a subagent's page, whose timeline says nothing of
    /// the session's own.
    Following {
        session_id: String,
        subagent: Option<String>,
        following: bool,
    },
}

/// A search page hit to open a session at.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, SignalPiece)]
pub struct SessionHit {
    /// The item's key on the timeline (`SearchHitRow::at`).
    pub at: String,
    /// The query whose matches are marked.
    pub query: String,
}

/// An image as pasted. `Debug` prints its size: a picture can be megabytes.
#[derive(Clone, PartialEq, Eq, Deserialize, SignalPiece)]
pub struct PastedImage {
    pub bytes: Vec<u8>,
}

impl fmt::Debug for PastedImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PastedImage({} bytes)", self.bytes.len())
    }
}

/// What the session page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum SessionShown {
    Page {
        session_id: String,
        /// The header, and what the session panel says of the session and
        /// offers to do to it.
        frame: Box<SessionFrameView>,
        /// Which view of the session this is: the page of another one leaves it.
        shown: Box<ShownView>,
        /// The session's contexts, and which of them the timeline shows.
        contexts: Box<ContextsView>,
        /// The strip above the composer: what the agent does right now.
        now: Box<NowStrip>,
        /// What the agent waits on the user for: the strip shows it instead.
        ask: Option<AskView>,
        /// What the next message carries besides its text.
        attachments: Box<AttachmentsView>,
        /// The text of the next message or shell command, and what writes into it.
        composer: Box<ComposerScreenView>,
        /// What the agent runs outside a turn.
        work: Box<BackgroundWorkView>,
        /// The agent's mode, model and effort, and what switches them.
        agent: Box<AgentSettingsView>,
        /// Skywave's safety check: its switch and what a tap on it asks for.
        safety_check: Box<SafetyCheckView>,
        /// The Chat tab's rows, oldest first. A row is named by its `key`,
        /// never its place: rows reorder.
        rows: Vec<TimelineRow>,
        /// The search through the rows, while one is open.
        search: Option<Box<TimelineSearchView>>,
        /// The Shell tab's runs, oldest first, whichever view shows. A run is
        /// named by its `key`.
        shell: Vec<ShellRunView>,
        /// The app screen, while it is the view shown; `None` on any other.
        app_screen: Option<Box<ScreenPaneView>>,
        /// What the user's last `Copy`, `OpenFull`, `ShowCall` or
        /// `CopyShellOutput` came to, until their next intent on the page.
        row_effect: Option<Box<RowEffectView>>,
        /// The prompt that recreates the session, while it is open: the server
        /// refused its create. It has no `popup`.
        recreate: Option<Box<CreatePrompt>>,
        /// A session the page's intent made (New session here, a moved
        /// context once its new session is in the replica): open it, once, as
        /// each names another. `None` again after the page's next `Open`.
        opened_id: Option<String>,
    },
    /// This device no longer holds the session (removed from it, deleted
    /// everywhere, or gone in a reset): its pages close.
    Gone { session_id: String },
    /// The page keeps what it showed and shows `message` until the user's next
    /// intent.
    Failed { message: String },
}

/// One shell run as the Shell tab shows it; every label is final, and the tail
/// is cut already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ShellRunView {
    /// The run's id: what its intents name it by (`run_id`), and what
    /// `Discard` and `EditQueued` take as their `command_id`.
    pub key: String,
    /// As written, with its line breaks; tabs as spaces, other control
    /// characters dropped.
    pub command: String,
    /// The condition it runs on: `if ok ✓`, `if failed ✗`; `None` for one
    /// that always runs.
    pub when_label: Option<String>,
    pub state: ShellRunKind,
    /// How it stands: `queued 14:02:11`, `failed: …`, `running since
    /// 14:02:11`, `exit 1 · 3.2s`, `skipped: previous failed`, with ` ·
    /// stopping` once a stop is on its way. Never ticks.
    pub state_label: String,
    /// `by <device>` for another device's run; `None` for this device's.
    pub by_label: Option<String>,
    /// The last lines of the output's tail (running) or preview (finished),
    /// ANSI stripped; empty before any output.
    pub tail: String,
    /// What `tail` leaves out: `… 12 earlier lines`; `None` when it shows all.
    pub tail_note: Option<String>,
    /// The whole output, once finished, when the preview does not hold it:
    /// `DownloadBlob` fetches it.
    pub output: Option<BlobFacts>,
    /// What became of a whole output the server no longer keeps: `Deleted by
    /// laptop`; the preview is then all there is.
    pub output_note: Option<String>,
    /// The output blob and what may be done to it: delete (`DeleteBlob`),
    /// crop, or this device's own pending delete or crop of it (`Discard`).
    pub target: Option<BlobTargetView>,
    /// Its whole output shows, until `CollapseShellRun`.
    pub expanded: bool,
    /// While `expanded`: the whole output, ANSI stripped; of a huge one, its
    /// newest 512 KiB. `None` until it is here, or when it can't be read
    /// (`whole_note` says why).
    pub whole: Option<String>,
    /// What `whole` leaves out and why, e.g. `… 1200 earlier lines not shown`.
    pub whole_note: Option<String>,
    /// `Discard` and `EditQueued` take it back.
    pub discardable: bool,
    /// `StopShellRun` does something: it is waiting or running, no stop is on
    /// its way, and it was not refused.
    pub can_stop: bool,
}

/// The app screen (D65) while it is the session page's view: the devices, the
/// shown device's latest capture and its newest requests, every label final.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ScreenPaneView {
    /// The devices the server last listed.
    pub devices: Vec<ScreenDeviceView>,
    /// The device shown, by serial: the one the user picked, else the first
    /// ready one.
    pub device: Option<String>,
    /// Its latest capture, the one inputs aim at.
    pub capture: Option<ScreenCaptureView>,
    /// The shown device's newest requests and the device listings, oldest
    /// first, as many as the page shows.
    pub requests: Vec<ScreenRequestView>,
    /// The revision of the field text is typed in: `TypeOnScreen` names it, and
    /// the field empties when it changes.
    pub text_rev: u32,
}

/// One attached device, as the device picker shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ScreenDeviceView {
    pub serial: String,
    /// Its model and serial, or the serial alone.
    pub label: String,
    /// Ready to capture.
    pub ready: bool,
}

/// A device's latest capture, as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ScreenCaptureView {
    /// The id inputs aim at (`capture_id`).
    pub capture_id: String,
    /// The image file once on this device.
    pub path: Option<String>,
    /// The image's size in pixels; inputs give coordinates in these.
    pub width: u32,
    pub height: u32,
    /// Shown while `path` is `None`: `loading 40%`, `capture deleted`.
    pub note: Option<String>,
}

/// One request of the device's, as the request list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ScreenRequestView {
    /// The request's id: what `Discard` takes as its `command_id`.
    pub key: String,
    /// What it asks, in words: `tap 10,20`, `capture`.
    pub label: String,
    /// How it stands: `waiting to send`, `done`, `failed: …`.
    pub state_label: String,
    /// Still waiting for the server.
    pub waiting: bool,
    /// The screen moved on since the capture it aimed at.
    pub stale: bool,
    /// The server refused it for good.
    pub refused: bool,
    /// `Discard` dismisses it.
    pub discardable: bool,
}

/// A hardware key the app screen offers (`PressScreenKey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum AppScreenKeyView {
    Back,
    Home,
    Recents,
    Enter,
    Delete,
}

/// Where a run is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum ShellRunKind {
    /// This device's run not in the log yet.
    Pending,
    /// This device's run refused, or undeliverable: it will never run.
    Refused,
    /// Logged, waiting for its turn.
    Queued,
    Running,
    /// Exited 0.
    Succeeded,
    /// Exited otherwise, killed, lost, or could not start.
    Failed,
    /// A stop ended it.
    Stopped,
    /// Its condition did not match; it never started.
    Skipped,
}

/// What a row action asks of Dart once. Dart carries out each `number` once and
/// counts anew after each `Open`: a screen sent again carries the same number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct RowEffectView {
    pub number: u32,
    /// The row it was asked on: where its note shows, or where to scroll. A
    /// timeline row's key, or `r:<command id>` for a shell run's copy.
    pub key: String,
    pub kind: RowEffectKind,
}

/// What Dart does for a [`RowEffectView`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum RowEffectKind {
    /// Put `text` on the clipboard, and say `note` (`copied 4.0 KiB`).
    Copy { text: String, note: String },
    /// Open the file at `path` with the system's handler.
    Open { path: String },
    /// Scroll to the row, which now shows.
    Reveal,
    /// Nothing to do but say `note`: not downloaded yet, too large to copy.
    Note { note: String },
}

/// The search through the timeline, while one is open: how it stands and where
/// its query matches in the rows. The query is edited on the search page; here
/// it only shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct TimelineSearchView {
    pub query: String,
    /// `3 of 17`, `17 matches`, `no matches`.
    pub count_label: String,
    /// The last step went round an end of the timeline; said until the next
    /// step.
    pub wrapped: bool,
    /// What the search could not look through: `3 outputs not downloaded`.
    pub partial_label: Option<String>,
    /// The row of the current match.
    pub current_key: Option<String>,
    /// For a current match inside a downloaded blob: the line of the blob's
    /// content it is on, from 0.
    pub current_line: Option<u32>,
    /// Where the query matches, per matching row; a match in a folded step
    /// has no row.
    pub hits: Vec<SearchHit>,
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

/// The composer. Dart's text field is the user's while typing (reported with
/// `DraftEdited`); it takes `text` and `cursor_utf16` only when `rev` changes:
/// the page opened, the core rewrote the draft, something was recalled or put
/// in, or a sent message emptied it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ComposerScreenView {
    /// What it writes: a message to the agent, or a shell command (the Shell
    /// tab). Its text is that mode's draft.
    pub mode: ComposerModeView,
    pub text: String,
    /// In UTF-16 code units.
    pub cursor_utf16: u32,
    pub rev: u32,
    /// While browsing earlier messages or commands: `2 of 5`, 1 the newest.
    pub history_label: Option<String>,
    /// The shell history picker, while open: every session's commands the
    /// text matches, the newest first.
    pub history_search: Option<HistorySearchView>,
    /// `to the main agent` in a subagent's view, which takes no message of its
    /// own.
    pub to_label: Option<String>,
    /// In shell mode, the prompt at the start of the field.
    pub prompt: Option<ShellPromptView>,
    /// The microphone may show (D69): agent mode, and the server transcribes
    /// recordings. Dart adds its own platform check.
    pub microphone: bool,
    /// The session's recording on its way to text; `None` without one, and
    /// once its words are in `text`.
    pub transcription: Option<ComposerTranscription>,
    /// This device's snippets of the mode's kind, for the picker, the most
    /// recently used or saved first.
    pub snippets: Vec<SnippetView>,
    /// `Send` does something: there is something to send, and nothing it must
    /// wait for.
    pub can_send: bool,
    /// Why what is written can't be sent yet, when that is worth a word.
    pub send_note: Option<String>,
    /// The draft could not be saved on this device; it is tried again.
    pub unsaved_note: Option<String>,
}

/// The attachments of the message being written; none in shell mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct AttachmentsView {
    /// In the order they were attached.
    pub images: Vec<ComposerImage>,
    /// Likewise.
    pub files: Vec<ComposerFile>,
    /// Images and files still being prepared: a message waits for them.
    pub preparing: u32,
    /// Why what was picked or pasted last was not attached, a sentence each.
    pub refusals: Vec<String>,
}

/// An image of the message being written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ComposerImage {
    /// 64 hex digits; it names the image to detach.
    pub sha256: String,
    /// The prepared image's file on this device, for a thumbnail.
    pub path: String,
    /// `812 B`, `1.2 MiB`.
    pub size_label: String,
}

/// A file of the message being written that is no image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ComposerFile {
    /// What it is written as in the workdir root; it names the file to detach.
    pub name: String,
    /// `812 B`, `1.2 MiB`.
    pub size_label: String,
    /// It is written over a file of this name in the workdir, as the user agreed.
    pub replaces: bool,
}

/// What the page's body is of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum ShownView {
    /// The session itself, by one of its tabs.
    Session {
        view: SessionViewKind,
        /// Under the header, in order: Chat, then Shell while the server runs
        /// shell commands (or shell mode is on), then Screen where it drives
        /// screens.
        tabs: Vec<ViewTab>,
    },
    /// A subagent's own steps: its timeline, with no tabs.
    Subagent { subagent: SubagentHeaderView },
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

/// The session's name and place, with what the panel offers to do to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SessionFrameView {
    pub title: String,
    /// What the rename field starts with: the name, or empty for a default
    /// title.
    pub rename_initial: String,
    /// This device's rename on its way, or why it failed; `None` once settled.
    pub rename: Option<NoteView>,
    pub workdir: Option<String>,
    /// The workdir's last component, `skywave`, for a narrow header.
    pub workdir_name: Option<String>,
    pub archived: bool,
    /// `archived · a message brings it back`, while archived.
    pub archived_label: Option<String>,
    /// `CreateLike` can start a session.
    pub can_create_here: bool,
    /// The id `CreateLike` starts its session with, sent back as its
    /// `new_session_id`. Another once one is started.
    pub next_session_id: String,
    /// `StopAgent` has an agent to stop, and no stop is on its way.
    pub can_stop: bool,
    /// Why there is nothing to stop, or `stop queued`, `stop failed: <why>`.
    pub stop_label: Option<String>,
    /// What the turns took, one figure a row: `Last turn` `12.4s · $0.04`,
    /// `Turn tokens`, `Context` (`unknown` while unknown), `Session cost`,
    /// then `Model` until the agent names its model.
    pub usage: Vec<InfoFieldView>,
    /// The lasting rules granted here, `label (scope)`.
    pub rules: Vec<String>,
    /// `2 rules`; `None` for none.
    pub rules_label: Option<String>,
}

/// The contexts of the session, and what may be done to each. No rows until
/// the session is loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ContextsView {
    /// In log order.
    pub rows: Vec<ContextRow>,
    /// The one messages go to, as its row names it.
    pub current_label: Option<String>,
    /// `NewContext` can start one.
    pub can_start: bool,
    /// What starting one does, why there is nothing to start, or how this
    /// device's stands: `new context queued`, `new context failed: <why>`.
    pub start_label: String,
    /// `switch queued`, `switch failed: <why>`, while on its way.
    pub switch_label: Option<String>,
    /// `Viewing start — messages go to velvet walrus`; `None` while the whole
    /// session or the current context shows.
    pub viewing_hint: Option<String>,
}

/// One context in the picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ContextRow {
    pub context_id: String,
    /// `velvet walrus · fix the flaky test`, or the name alone.
    pub label: String,
    /// Messages go here.
    pub current: bool,
    /// `queued`, `sending`, ...: this device's change of it on its way.
    pub outgoing_label: Option<String>,
    /// `SwitchContext` can make it the current one.
    pub can_switch: bool,
    /// `ViewContext` would change what the timeline shows.
    pub can_view: bool,
    /// Whether `MoveContext` can move it, or why not, or where it went.
    pub movement: ContextMoveView,
    /// `DiscardMove` has a move to drop.
    pub can_discard_move: bool,
}

/// Where a context stands on moving to a new session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum ContextMoveView {
    /// `MoveContext` can move it. `warning` says what moving it does to the
    /// agent's work; `None` when nothing is lost.
    Offered { warning: Option<String> },
    /// It can't move: `reason` says why.
    Refused { reason: String },
    /// It was moved to session `session_id`, which it opens; `label` says so:
    /// `moved → “fix the flaky test”`.
    Moved { session_id: String, label: String },
}

/// The Now strip above the composer, one row: the state icon, the step,
/// the background count and Stop. Static: nothing in it moves or counts,
/// and the state has no label but its icon's tooltip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct NowStrip {
    /// For the state icon: the session's agent, or in a subagent's view
    /// the subagent (working while it runs, idle once finished).
    pub state: AgentState,
    /// The state in words, for the icon's tooltip: `agent idle`, `agent
    /// error: <message>`, `running · 3 steps · ls`.
    pub state_label: String,
    /// What the agent (or the subagent shown) is on while it works: its
    /// newest tool call or message this turn; `None` at rest and before
    /// the turn's first step.
    pub step: Option<NowStep>,
    /// At rest in the main view, what the last turn took:
    /// `2m 41s · 41k ctx · $0.82`; `None` otherwise.
    pub usage_label: Option<String>,
    /// The agent's background tasks, while it has any; a tap opens the
    /// background work, where they are listed.
    pub background: Option<NowBackground>,
    /// Stop, while there is something to stop.
    pub stop: Option<NowStop>,
    /// `Interrupt` has a turn to end, and none is on its way. Also in the view
    /// of a subagent whose `stop` ends its task.
    pub can_interrupt: bool,
    /// `Stop failed: <why>`, while this device's interrupt failed and the
    /// agent still works.
    pub interrupt_refusal: Option<String>,
    /// While the link is down and retrying, the strip shows this instead
    /// of the agent's row (an approval or a question still wins: an answer
    /// queues like a message). `None` in every other link state.
    pub offline: Option<NowOffline>,
}

/// The Now strip while the link is down: the offline icon, this session's
/// queued messages and Retry. Nothing in it counts down: offline can last
/// hours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct NowOffline {
    /// The link in words, for the icon's tooltip: `Offline · server
    /// unreachable`.
    pub label: String,
    /// `2 queued`: this device's messages in this view waiting for the link,
    /// those sent and not answered before it dropped included; `None` for
    /// none.
    pub queued_label: Option<String>,
    /// `RetryLink` does something.
    pub can_retry: bool,
}

/// A step the Now strip shows: `Bash` `cargo test -p skywave-replica`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct NowStep {
    /// The agent's own tool name, shown muted; `None` for a message.
    pub tool: Option<String>,
    /// The call's argument (shown in mono after a tool), or the message's
    /// first line.
    pub text: String,
}

/// The Now strip's background count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct NowBackground {
    pub count: u32,
    /// Its tooltip: `2 background tasks · 1 loop`.
    pub label: String,
}

/// The Now strip's Stop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct NowStop {
    pub target: StopTarget,
    /// Its tooltip: `Stop`, `Stop subagent`, `Stopping…`, `Stop failed:
    /// <why>`.
    pub label: String,
    /// This device's stop is on its way: off until it lands.
    pub busy: bool,
    /// This device's stop failed and the work goes on; `label` says why.
    pub refused: bool,
}

/// What the Now strip's Stop stops.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum StopTarget {
    /// The agent's turn: `SessionIntent::Interrupt`.
    Interrupt,
    /// The background task running the subagent shown:
    /// `SessionIntent::StopTask`, after the confirmation
    /// `StopHeadings::stop_task` heads.
    Task { task_id: String },
}

/// What the agent waits on the user for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum AskView {
    Approval { approval: Box<SessionApprovalView> },
    Question { question: Box<SessionQuestionView> },
}

/// A tool call to approve or deny.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SessionApprovalView {
    pub approval_id: String,
    /// `from subagent: Explore`, with `· open it to see the call` where the
    /// view does not show the call; `None` for the main agent's.
    pub from: Option<String>,
    /// The timeline row of the call (to reveal and expand it).
    pub call_key: Option<String>,
    pub tool: String,
    pub title: String,
    pub detail: Option<String>,
    /// What the call will do, a few lines of it; its note says what is left
    /// out.
    pub preview: Option<SectionView>,
    /// The whole input's name, when there is no preview: `full input 4.0 KiB`.
    pub input_label: Option<String>,
    /// `approval input: differs from the call's · 4.0 KiB`: the call, once
    /// revealed, shows that input.
    pub asked_label: Option<String>,
    /// The server could not keep some of what the user decides on.
    pub lost: Option<String>,
    /// This device may answer (again).
    pub can_answer: bool,
    /// The lasting rules to approve with, by index; empty unless `can_answer`.
    pub rules: Vec<String>,
    /// What approves always: `Always allow <rule> (<scope>)`, or `Always
    /// allow…` with several to pick from; `None` without `rules`.
    pub always_label: Option<String>,
    /// The simple commands of a shell call, each to trust from its first word
    /// on (D61); empty unless `can_answer`.
    pub commands: Vec<Vec<String>>,
    pub answer: Option<GivenAnswerView>,
}

/// Questions to answer together, or to decline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SessionQuestionView {
    pub question_id: String,
    /// `from subagent: Explore`; `None` for the main agent's.
    pub from: Option<String>,
    /// The timeline row of the call that asks (to reveal it).
    pub call_key: Option<String>,
    /// At least one.
    pub parts: Vec<QuestionPartView>,
    /// One question that takes one option: picking it answers.
    pub one_tap: bool,
    /// This device may answer (again).
    pub can_answer: bool,
    /// Every part has an answer: `SendAnswers` sends them.
    pub can_send: bool,
    pub answer: Option<GivenAnswerView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct QuestionPartView {
    /// Short, one line; may be empty.
    pub header: String,
    pub text: String,
    pub options: Vec<QuestionChoiceView>,
    /// Any number of options, and words of the user's own besides; otherwise
    /// one of either.
    pub multi_select: bool,
    pub own: OwnAnswerView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct QuestionChoiceView {
    pub label: String,
    /// May be empty.
    pub description: String,
    /// Several lines shown as written (monospace), such as a mockup.
    pub preview: Option<String>,
    pub picked: bool,
}

/// The field for an answer in the user's own words. It is the user's while
/// typing, and takes `text` only when `rev` changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct OwnAnswerView {
    pub text: String,
    pub rev: u32,
}

/// This device's answer: `you approved · queued 14:02:11`, `you answered: Rye
/// · sent`, and how it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct GivenAnswerView {
    pub label: String,
    pub outgoing: OutgoingView,
}

/// What the agent runs outside a turn, and what stopping it does to that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct BackgroundWorkView {
    /// `2 background tasks · 1 loop`; `None` while there is nothing to say.
    pub label: Option<String>,
    /// A task under the one that started it.
    pub tasks: Vec<TaskRow>,
    /// Information only: Skywave cannot end a loop.
    pub loops: Vec<LoopRow>,
    /// Beneath the loops; `None` without any.
    pub loops_note: Option<String>,
    /// For the list when it has no rows.
    pub empty_label: String,
    /// What stopping the agent does to its work; `None` when nothing is lost,
    /// and no confirmation is needed.
    pub stop_warning: Option<String>,
    pub stop_headings: StopHeadings,
}

/// The questions the stop confirmations ask, one per action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct StopHeadings {
    pub stop_agent: String,
    pub new_context: String,
    pub switch_context: String,
    /// Stopping the shown subagent's task.
    pub stop_task: String,
}

/// One background task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct TaskRow {
    /// What `SessionIntent::StopTask` sends back.
    pub task_id: String,
    /// Levels under the task that started it; 0 for a top task.
    pub depth: u32,
    /// `shell`, `subagent`, `task`.
    pub kind_label: String,
    pub title: String,
    /// `watcher` for an ambient task; `None` otherwise.
    pub ambient_label: Option<String>,
    /// `queued`, `sending`, `failed: <why>`: this device's stop of it.
    pub stop_label: Option<String>,
    /// No stop of this device's is on its way.
    pub can_stop: bool,
    /// The `Agent` call of the subagent it runs, whose page opens; `None` for
    /// any other task.
    pub call: Option<String>,
}

/// One loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct LoopRow {
    /// When it fires, as the agent said.
    pub when: String,
    /// `repeats`, `once`.
    pub repeat_label: String,
    pub prompt: String,
    /// `saved in this folder`, when known to outlive the agent.
    pub saved_label: Option<String>,
}

/// The session agent's permission mode, model and reasoning effort: the
/// composer's pill and the agent settings sheet's pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct AgentSettingsView {
    /// `ask`, `ask → plan` while a switch waits for the agent, `mode
    /// unknown` until it says (`unknown → plan` once one is asked for).
    pub mode_label: String,
    /// `Sonnet`, `Sonnet → Opus`, `model unknown` until the agent names
    /// one (`unknown → Opus` once one is asked for).
    pub model_label: String,
    /// `effort high`, `high → max` while a switch waits for the agent,
    /// `no effort` for a model that takes none, `effort unknown` until the
    /// agent says (`unknown → max` once one is asked for).
    pub effort_label: String,
    /// The composer's settings pill: mode, model and effort, `ask · Sonnet
    /// · high` (each worded as above, the effort alone and left out when
    /// the model takes none or it is unknown).
    pub pill_label: String,
    /// The pill on a narrow window: model and effort, `Sonnet · high`.
    pub pill_short: String,
    /// The model as the agent names it, for the picker's name field.
    pub model_name: Option<String>,
    /// `bypass refused: <why>`, `plan failed: <why>`: the newest refusal
    /// of a mode, until the next switch.
    pub mode_refusal: Option<String>,
    /// Likewise for a model.
    pub model_refusal: Option<String>,
    /// Likewise for an effort.
    pub effort_refusal: Option<String>,
    /// The modes to offer, from the most asking to the least: bypass only
    /// where the server allows it (`skywave_present::format::offered_modes`).
    pub modes: Vec<ModeOption>,
    /// The models the agents offer; empty until one has, when only a name
    /// typed in switches.
    pub models: Vec<ModelOption>,
    /// The efforts the running model takes, least to most; empty when it
    /// takes none.
    pub efforts: Vec<EffortOption>,
}

/// The session's safety check switch: on or off, and this device's switch
/// while it waits for the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SafetyCheckView {
    /// `safety check off`, `safety check off → on` while this device's
    /// switch waits.
    pub label: String,
    /// What a tap asks for: the opposite of the switch as it will be once
    /// a waiting switch lands (so a tap while `off → on` asks for off).
    pub turn_on: bool,
    /// The switch is on (or this device's waiting switch turns it on).
    pub on: bool,
    /// A switch of this device's is still waiting.
    pub pending: bool,
    /// `safety check on failed: <why>` until the next switch.
    pub refusal: Option<String>,
}

/// A mode the picker lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ModeOption {
    pub mode: PermissionModeView,
    /// `accept edits`.
    pub label: String,
    /// `file edits run without asking`.
    pub detail: String,
    /// It lets every tool run unasked.
    pub unasked: bool,
    /// Ask once more before switching to it.
    pub needs_confirmation: bool,
    /// The agent runs in it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

/// A model the picker lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ModelOption {
    /// What `SessionIntent::SetModel` sends back.
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
    /// The agent runs it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

/// An effort the picker lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct EffortOption {
    pub effort: EffortView,
    /// `extra high`.
    pub label: String,
    /// The agent runs at it.
    pub current: bool,
    /// A switch to it waits for the agent.
    pub pending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum EffortView {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum PermissionModeView {
    Ask,
    AcceptEdits,
    Plan,
    Auto,
    DontAsk,
    Bypass,
}

/// What of a row [`SessionIntent::Copy`] copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum CopyWhat {
    /// A message's text; a call's output, file or diff.
    Main,
    /// A shell call's command without the `$ ` prompt; another call's
    /// title and detail.
    Call,
}

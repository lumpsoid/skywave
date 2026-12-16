use std::fmt;

use rinf::{DartSignal, SignalPiece};
use serde::Deserialize;

use super::app_screen::AppScreenKeyView;
use super::crop::{BlobUseView, LineSpanView};
use super::screen::{
    EffortView, PermissionModeView, SessionViewKind, StorageGroupingView, UsageGroupingView,
    UsageSpanView,
};
use super::timeline::SafetyJudgmentView;
use super::workdir::WorkdirPaneKind;

/// Everything the GUI tells the hub after boot, in one type: rinf orders
/// signals only within a type, and the order matters (an edit before the
/// `Back` that saves it, a typed query before the step through it).
///
/// Ids and keys are strings as the hub sent them; one that does not parse
/// is answered with `PlatformEffect::Error`, never acted on.
#[derive(Debug, Clone, PartialEq, Deserialize, DartSignal)]
pub enum GuiIntent {
    /// The holders are subscribed: resend the banner, the screen, a
    /// timeline snapshot and the search.
    AppReady,
    /// A plain core action.
    Act {
        action: ActionIntent,
    },
    /// The composer's text or cursor changed (every keystroke). Saved as
    /// the draft once typing pauses, or before leaving.
    DraftEdited {
        session_id: String,
        text: String,
        cursor_utf16: u32,
    },
    /// Send the composer's text: a message in agent mode, a shell command
    /// on the condition shown in shell mode (blank runs nothing). It
    /// clears once the core took it, and the condition goes back to
    /// always; if the core refuses, it stays, and nothing is resent.
    ComposerSubmit {
        session_id: String,
    },
    /// Recall the next older or newer earlier prompt into the composer;
    /// in shell mode, the earlier shell commands.
    HistoryOlder,
    HistoryNewer,
    /// Opens the shell history picker (Ctrl-R); the composer text is its query.
    HistorySearchOpen,
    /// Moves the picker's selection: `older` to the next row, else the previous.
    HistorySearchMove {
        older: bool,
    },
    /// Puts the selected command into the composer, without running it.
    HistorySearchAccept,
    /// Puts row `index`'s command into the composer (a tap).
    HistorySearchPick {
        index: u32,
    },
    /// Closes the picker, keeping the text as typed.
    HistorySearchClose,
    /// Step the shell command's condition: always → if ok → if failed →
    /// always. Kept with the shell draft.
    CycleCondition {
        session_id: String,
    },
    /// The shell composer's stop: stops the running run, else takes back
    /// or stops the newest waiting one; nothing when nothing runs or
    /// waits.
    StopShell {
        session_id: String,
    },
    /// One run's own stop (`run_id`, a row's key): this device's run the
    /// server never saw is taken back, any other stopped.
    StopShellRun {
        session_id: String,
        run_id: String,
    },
    /// Show a run's whole output in its row (`whole`), downloading its
    /// output blob if needed; `CollapseShellRun` stops sending it.
    ExpandShellRun {
        session_id: String,
        run_id: String,
    },
    CollapseShellRun {
        session_id: String,
        run_id: String,
    },
    /// Copy a run's whole output, ANSI stripped: its downloaded blob, else
    /// the run's own text (all of it when it has no blob, a running run's
    /// tail so far); a blob not here is downloaded first and the notice
    /// says to copy again.
    CopyShellOutput {
        session_id: String,
        run_id: String,
    },
    /// Show one of the open session's views (its tab). Chat and Shell set
    /// the composer's mode, whose text stays as that mode's draft; Shell
    /// only while the server runs shell commands. Screen only where it
    /// drives screens, and it lists the devices unless they are listed or
    /// being listed.
    ShowView {
        session_id: String,
        view: SessionViewKind,
    },
    /// List the attached devices again.
    AppScreenDevices {
        session_id: String,
    },
    /// Show the device `serial`: its latest capture is asked for.
    AppScreenSelect {
        session_id: String,
        serial: String,
    },
    /// Capture the shown device's screen again.
    AppScreenCapture {
        session_id: String,
    },
    /// A tap at `x`, `y` of the capture `capture_id` (the update's), in its
    /// pixels.
    AppScreenTap {
        session_id: String,
        capture_id: String,
        x: u32,
        y: u32,
    },
    /// A swipe of the capture `capture_id`, in its pixels.
    AppScreenSwipe {
        session_id: String,
        capture_id: String,
        from_x: u32,
        from_y: u32,
        to_x: u32,
        to_y: u32,
    },
    /// Text typed into the capture `capture_id`'s screen; blank types nothing.
    AppScreenText {
        session_id: String,
        capture_id: String,
        text: String,
        /// The GUI's number for this send; the hub's answer
        /// (`AppScreenUpdate::text_result`) carries it.
        seq: u32,
    },
    /// A hardware key pressed on the capture `capture_id`'s screen.
    AppScreenKey {
        session_id: String,
        capture_id: String,
        key: AppScreenKeyView,
    },
    /// Dismiss the open session's app screen request `request_id`, when it
    /// is refused or stale and the core can take it back.
    AppScreenDismiss {
        session_id: String,
        request_id: String,
    },
    /// Run a shell snippet's text as a command at once, on no condition;
    /// the composer keeps what it holds.
    RunSnippet {
        session_id: String,
        snippet_id: String,
    },
    /// Keep a message's text (a `UserMessage` or `PendingMessage` row's)
    /// as a snippet named `name`, blank for none.
    SaveSnippet {
        key: String,
        name: String,
    },
    /// Keep the composer's text as a snippet, as `SaveSnippet`; in shell
    /// mode as a saved shell command.
    SaveComposerSnippet {
        session_id: String,
        name: String,
    },
    /// Keep `command` (a shell run's, as it was sent) as a saved shell
    /// command named `name`, blank for none.
    SaveShellCommand {
        command: String,
        name: String,
    },
    /// Put a snippet's text into the composer at its cursor, to edit or
    /// send; the snippet lists first.
    InsertSnippet {
        session_id: String,
        snippet_id: String,
    },
    /// Attach the file at `path` (the picker's or a drop's) to the session's
    /// agent draft. An image (by content) is prepared as one; any other file
    /// is copied and written into the workdir root as its file name when the
    /// message is sent. The hub prepares it off the dispatch path and answers
    /// a refusal as a notice; a session not open is ignored.
    AttachFile {
        session_id: String,
        path: String,
    },
    /// Attach image bytes (a paste's or a keyboard insert's), as
    /// `AttachFile`. `mime` is what the platform said; the hub sniffs
    /// the bytes itself.
    AttachImageBytes {
        session_id: String,
        bytes: Vec<u8>,
        mime: String,
    },
    /// Transcribe the recording at `path`, a file Dart recorded and hands
    /// over: the core removes it once its transcription ends (D69). The
    /// words go into the composer at the cursor when they come. For a
    /// session not open the file is only removed.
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
    /// Take the image with `sha256` (64 hex digits) off the session's agent
    /// draft.
    DetachImage {
        session_id: String,
        sha256: String,
    },
    /// Take the file called `name` off the session's agent draft.
    DetachFile {
        session_id: String,
        name: String,
    },
    /// Show the finished steps a `Steps` row folds, each as its own row
    /// under it; or fold them into it again.
    UnfoldSteps {
        key: String,
    },
    FoldSteps {
        key: String,
    },
    /// Show in chat: give the call an ask waits on its own row, expanded
    /// when it has more to show. The run of steps it folds into unfolds and
    /// stays unfolded, as if the user had opened it.
    ShowCall {
        key: String,
    },
    /// Whether the newest timeline row is on screen; what reaches the
    /// session while it is counts as read.
    FollowingChanged {
        following: bool,
    },
    /// Show a row's content whole (downloading its blob if needed), or
    /// collapse it again.
    ExpandItem {
        key: String,
    },
    CollapseItem {
        key: String,
    },
    /// Download the blob behind a row's content, as `ExpandItem` would.
    DownloadItem {
        key: String,
    },
    /// Open a downloaded blob's whole file (a section's `blob`, or the
    /// workdir diff or file shown), past the display cap.
    OpenFull {
        blob_id: String,
    },
    /// Open the workdir file at `path` of the session shown as the workdir
    /// screen, as it is now: it is downloaded afresh, then opened with the
    /// system's handler for its name (`PlatformEffect::OpenFileAs`). Leaving
    /// that screen first drops the open.
    OpenWorkdirFile {
        session_id: String,
        path: String,
    },
    /// Copy a row's content: `Main` its text, output or file; `Call` the
    /// command or call itself.
    Copy {
        key: String,
        what: CopyWhat,
    },
    /// Jump to the next older (`Some(true)`) or newer match, round the
    /// ends; `None` jumps to the nearest at or above `from_key` (the
    /// newest visible row; the end when `None`).
    SearchStep {
        older: Option<bool>,
        from_key: Option<String>,
    },
    SearchClose,
    /// The search page's query; searched once typing pauses.
    GlobalSearchTyped {
        query: String,
    },
    /// Open the search page's hit `key`: its session, at the item, the matches
    /// marked.
    GlobalSearchOpen {
        key: String,
    },
    /// Open the new-session prompt.
    CreateOpen,
    /// Open the new-session prompt filled from the refused create of the
    /// session on screen.
    RecreateOpen,
    /// The workdir input changed.
    CompletionTyped {
        input: String,
    },
    /// The outside conversation id field changed.
    CreateConversationTyped {
        conversation: String,
    },
    /// The new-worktree branch field changed.
    CreateWorktreeTyped {
        worktree: String,
    },
    /// Tab: open the highlighted row, else fill or list again.
    CompletionComplete,
    /// Move the highlight: ↓ from none highlights the first row, ↑ from
    /// the first returns to none.
    CompletionMove {
        up: bool,
    },
    /// Enter: open the highlighted row, else create the session.
    CompletionAccept,
    /// Esc: unselect, else close the prompt.
    CompletionCancel,
    /// A tap on a row: open the candidate at `index` (of the popup's
    /// `candidates`). One not choosable (stale, or out of range) is ignored.
    CompletionPick {
        index: u32,
    },
    /// Open the picker of the server agent's conversations, or list them
    /// again while it is open. Only over the active list.
    ConversationsOpen,
    /// Continue the listed conversation `conversation_id` in a new session
    /// in its workdir; the new-session prompt closes once the core took
    /// it, as on `CompletionAccept`. One no longer listed is ignored. To
    /// open the session already running it instead, `OpenSession` its
    /// `session_id`.
    ConversationPick {
        conversation_id: String,
    },
    /// Close the conversation picker; the new-session prompt stays.
    ConversationsClose,
    /// Open the rename prompt for a session.
    RenameOpen {
        session_id: String,
    },
    /// Rename to `name` (blank restores the default title); the prompt
    /// closes once the core took it.
    RenameSubmit {
        name: String,
    },
    RenameCancel,
    /// The pairing form was submitted. A field holding a pairing URI fills
    /// the form instead.
    PairSubmit {
        address: String,
        code: String,
        fingerprint: String,
    },
    /// Text was pasted into the pairing form: a pairing URI fills it, a
    /// malformed one is reported; anything else is left to the field.
    PairPasted {
        text: String,
    },
    /// A QR code was scanned on the pairing screen: a pairing URI fills the
    /// form; anything else is reported, as no field asked for it.
    PairScanned {
        text: String,
    },
    /// Browse local data behind the re-pair notice.
    RepairDismiss,
    /// What the usage screen totals: the days and the grouping. Kept
    /// while away from it.
    UsageShow {
        span: UsageSpanView,
        grouping: UsageGroupingView,
    },
    /// Which list the storage screen shows. Kept while away from it.
    StorageShow {
        grouping: StorageGroupingView,
    },
    /// The crop page's lines `from .. from + count` (0 the first) are
    /// wanted: answered with a `CropLinesUpdate`, and again whenever they
    /// or the selection change, until another window is asked for. At
    /// most [`CROP_WINDOW_MAX`](crate::crop::CROP_WINDOW_MAX) lines.
    CropLines {
        from: u32,
        count: u32,
    },
    /// Toggle the crop page's lines `first ..= last` (0 the first, in
    /// either order): taken out of the selection when it keeps them all,
    /// else added. A tap is one line; shift or a long press a range.
    CropToggle {
        first: u32,
        last: u32,
    },
    /// The app went off screen (hidden or paused). Reported, not decided:
    /// the hub knows what that means on this platform.
    AppBackgrounded,
    /// The app is on screen again (shown or resumed).
    AppForegrounded,
    /// Kotlin's definitive report on the background service: `running`
    /// once `startForeground` succeeded, not once the service stopped or
    /// the system refused it. Reported, not decided, like the two above.
    BackgroundService {
        running: bool,
    },
    /// The user switched Settings → Stay connected. Only offered on
    /// Android (`ScreenView::Settings::stay_connected`); ignored elsewhere.
    SetStayConnected {
        on: bool,
    },
    /// The user switched the session list between plain (`on`) and grouped
    /// by project.
    SetPlainList {
        on: bool,
    },
    /// The user changed Settings → Notifications: the whole set, saved on
    /// this device.
    SetNotifications {
        all: bool,
        approvals: bool,
        idle: bool,
        shell: bool,
    },
    /// Dart got `HubFailed` with this `epoch`: every intent sent before
    /// this one was for the head that failed. Sent once per `HubFailed`,
    /// before anything else; never reaches a head.
    HubFailedSeen {
        epoch: u32,
    },
}

/// A core action the GUI asks for directly.
#[derive(Debug, Clone, PartialEq, Deserialize, SignalPiece)]
pub enum ActionIntent {
    /// Take back a discardable message, shell run or session creation, or
    /// dismiss a refused one.
    Discard {
        command_id: String,
    },
    /// Take a discardable message back into the draft; a shell run into
    /// the shell draft, with its condition.
    EditQueued {
        command_id: String,
    },
    /// Answer an approval; `rule` grants that suggestion (by index) with an
    /// approval.
    ResolveApproval {
        approval_id: String,
        decision: DecisionView,
        rule: Option<u32>,
    },
    /// Answer a question, one answer per question in order; the core
    /// drops answers that do not fit.
    AnswerQuestion {
        approval_id: String,
        answers: Vec<QuestionAnswerView>,
    },
    Interrupt {
        session_id: String,
    },
    StopSession {
        session_id: String,
    },
    /// End one of the session's background tasks, the agent otherwise
    /// running on.
    StopTask {
        session_id: String,
        task_id: String,
    },
    /// Start a session in the session's workdir, from its page or the
    /// session list, and open it once the server logged it.
    CreateSessionLike {
        session_id: String,
    },
    /// Clear the session's agent context: a fresh conversation in the same
    /// workdir, in a new context.
    ClearContext {
        session_id: String,
    },
    /// Make `context_id` (one the session lists) the context messages go
    /// to; the agent resumes its conversation.
    SwitchContext {
        session_id: String,
        context_id: String,
    },
    /// Continue `context_id` (one the session lists as movable) as a new
    /// session of its own; here it stays as it was.
    MoveContext {
        session_id: String,
        context_id: String,
    },
    /// Show only `context_id`'s part of the timeline; `None` shows the
    /// whole session. Messages still go to the current context.
    ViewContext {
        session_id: String,
        context_id: Option<String>,
    },
    /// Show the steps of the subagent the call `call` (a row's `opens`, a
    /// task's `call`) starts; `None` shows the main view. Messages still
    /// go to the main agent.
    ViewSubagent {
        session_id: String,
        call: Option<String>,
    },
    /// Switch the session's agent to `mode`, starting it if need be.
    SetPermissionMode {
        session_id: String,
        mode: PermissionModeView,
    },
    /// Turn the session's safety check on or off.
    SetSafetyCheck {
        session_id: String,
        on: bool,
    },
    /// Tell the server the safety check judged shell call `call` (a row's
    /// `feedback.call`) wrong, with an optional note.
    SafetyCheckFeedback {
        session_id: String,
        call: String,
        judgment: SafetyJudgmentView,
        note: Option<String>,
    },
    /// Trust shell commands starting with `words` (a program, then literal
    /// leading words; a row's `rule_candidates`) in every session, or stop
    /// (`on: false`).
    SetSafetyRule {
        session_id: String,
        words: Vec<String>,
        on: bool,
    },
    /// Switch the session's agent to `model`: an offered model's `id`, or
    /// a name typed in. Blank does nothing.
    SetModel {
        session_id: String,
        model: String,
    },
    /// Switch the session's agent to reasoning effort `effort`, starting
    /// it if need be.
    SetEffort {
        session_id: String,
        effort: EffortView,
    },
    SetSessionArchived {
        session_id: String,
        archived: bool,
    },
    DeleteSessionLocally {
        session_id: String,
    },
    /// Delete the session on the server and every device; irreversible.
    /// Only for a row that is `deletable_everywhere`.
    DeleteSessionEverywhere {
        session_id: String,
    },
    /// Give a snippet `name` (blank for none) and `text`.
    EditSnippet {
        snippet_id: String,
        name: String,
        text: String,
    },
    DeleteSnippet {
        snippet_id: String,
    },
    OpenSession {
        session_id: String,
    },
    /// Open the search page, over `session_id`'s session only, or every session.
    OpenSearch {
        session_id: Option<String>,
    },
    /// The session's workdir screen, at its changes; it reads them.
    OpenWorkdir {
        session_id: String,
    },
    /// The session's info page; it asks for the usage limits if none are
    /// stored.
    OpenSessionInfo {
        session_id: String,
    },
    /// A pane of the workdir screen: `path` names the diff's file, the
    /// directory or the file (ignored for `Changes` and `Commits`);
    /// `untracked` tells a diff's two entries for one path apart.
    ShowWorkdir {
        pane: WorkdirPaneKind,
        path: String,
        untracked: bool,
    },
    /// Read the workdir pane shown again.
    RefreshWorkdir,
    OpenNextApproval,
    DownloadBlob {
        blob_id: String,
    },
    /// Ask the server for a file of the session's workdir, and download its
    /// content: the file's state is the screen's `downloads`.
    DownloadWorkdirFile {
        session_id: String,
        path: String,
    },
    /// Push the device file `source` into the session's workdir at `path`.
    /// `replace` is the sha256 (64 hex digits) of the file there, from the
    /// row's `existing_sha256`, once the user chose to replace it.
    PushWorkdirFile {
        session_id: String,
        source: String,
        path: String,
        replace: Option<String>,
    },
    /// Stop asking for or downloading the workdir file at `path`: its row's
    /// `can_cancel` says when this applies.
    CancelWorkdirDownload {
        session_id: String,
        path: String,
    },
    /// Stop the push of the device file to the workdir at `path`: its row's
    /// `can_cancel` says when this applies.
    CancelWorkdirPush {
        session_id: String,
        path: String,
    },
    /// Delete a blob (a target's `blob_id`) from the server and every
    /// device. Sent only once its `delete_question` was confirmed.
    DeleteBlob {
        blob_id: String,
    },
    /// Crop a blob to the lines `keep` names. Sent only once the crop
    /// page's `confirmation` was confirmed; the page then closes.
    CropBlob {
        blob_id: String,
        keep: Vec<LineSpanView>,
    },
    /// Open the crop page on a target that offers it, with its fields.
    OpenCrop {
        blob_id: String,
        session_id: String,
        holds: BlobUseView,
        title: String,
    },
    /// The crop page's selection, as a preset's `keep`; normalised before
    /// the core keeps it.
    SetCropKeep {
        keep: Vec<LineSpanView>,
    },
    SetBlobPolicy {
        policy: BlobPolicyChoice,
    },
    /// The permission mode this device's new sessions start in; `None`: the agent's own.
    SetDefaultMode {
        mode: Option<PermissionModeView>,
    },
    /// Whether this device's new sessions start with the safety check on.
    SetDefaultSafetyCheck {
        on: bool,
    },
    RetryNow,
    /// Ask the server for its storage report again (the storage screen).
    RefreshStorage,
    /// Compact the server's database (the storage screen).
    ReclaimServerSpace,
    /// Compact this device's database (the storage screen).
    ReclaimDeviceSpace,
    /// Ask the agent for its usage limits again (the usage limits page).
    RefreshUsageLimits,
    /// After the server lost history ([`LinkState::HistoryLost`](crate::signals::LinkState)),
    /// start the replica over from its log; ignored otherwise.
    ResetReplica,
    /// Reach the paired server at `address` (`host:port`) from now on,
    /// without re-pairing; the one it replaces joins the other addresses.
    /// One that does not parse is answered with `PlatformEffect::Error`.
    SetServerAddress {
        address: String,
    },
    /// Drop one of the server's other addresses from the settings.
    ForgetServerAddress {
        address: String,
    },
    Navigate {
        route: RouteView,
    },
    Back,
    // New variants go last: Dart encodes a variant by its index.
    /// Log the server's agent in from this device (the settings screen's
    /// login, while it `can_start`).
    StartAgentLogin,
    /// Send the code the login page showed, as pasted; the core trims and
    /// checks it.
    FinishAgentLogin {
        code: PastedCode,
    },
    /// Send the unanswered code again (`can_retry`).
    RetryAgentLogin,
    /// Forget this device's login, the code included.
    DismissAgentLogin,
    /// Remove the session's git worktree and delete its branch
    /// (`removable`); archived or not.
    RemoveWorktree {
        session_id: String,
    },
    /// Ask the server for its worktree list again, on the worktrees screen.
    RefreshWorktrees,
    /// Send again a message refused because a file it writes is already in
    /// the workdir, replacing that file; the GUI asks the user first.
    ResendReplacing {
        command_id: String,
    },
}

/// A login code as pasted. A secret: `Debug` prints `<redacted>`, so an
/// intent logged whole (`run.rs` logs a dropped one) does not leak it.
#[derive(Clone, PartialEq, Eq, Deserialize, SignalPiece)]
pub struct PastedCode {
    pub text: String,
}

impl fmt::Debug for PastedCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PastedCode(<redacted>)")
    }
}

/// One question's answer: the options picked, by index, and text of the
/// user's own (`None`, or not blank). Not `other`: the generated Dart
/// `==` names its argument so.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, SignalPiece)]
pub struct QuestionAnswerView {
    pub picked: Vec<u32>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum DecisionView {
    Approve,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum BlobPolicyChoice {
    Eager,
    OnDemand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum RouteView {
    SessionList,
    ArchivedSessions,
    AllSessions,
    Settings,
    ServerAddresses,
    Pairing,
    Usage,
    Storage,
    Worktrees,
    UsageLimits,
    Approvals,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum CopyWhat {
    /// A message's text; a call's output, file or diff.
    Main,
    /// A shell call's command without the `$ ` prompt; another call's
    /// title and detail.
    Call,
}

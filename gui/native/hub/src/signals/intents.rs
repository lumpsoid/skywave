use rinf::{DartSignal, SignalPiece};
use serde::Deserialize;

use super::app_screen::AppScreenKeyView;
use super::session_list::CreatePromptIntent;

/// Everything the GUI tells the hub after boot, in one type: rinf orders
/// signals only within a type, and the order matters (the app going off
/// screen before it comes back).
///
/// Ids and keys are strings as the hub sent them; one that does not parse
/// is answered with `PlatformEffect::Error`, never acted on.
#[derive(Debug, Clone, PartialEq, Deserialize, DartSignal)]
pub enum GuiIntent {
    /// The holders are subscribed: resend the screen, the shell runs and
    /// the app screen.
    AppReady,
    /// A plain core action.
    Act {
        action: ActionIntent,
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
    /// Keep `command` (a shell run's, as it was sent) as a saved shell
    /// command named `name`, blank for none.
    SaveShellCommand {
        command: String,
        name: String,
    },
    /// Whether the newest timeline row is on screen; what reaches the
    /// session while it is counts as read.
    FollowingChanged {
        following: bool,
    },
    /// Open the session of a hit of the search page. The hit itself (`at`,
    /// `query`) reaches the session page by its `Open` (D72); the hub reads
    /// only `session_id`, and the intent goes once a session is a route of
    /// Dart's.
    OpenHit {
        session_id: String,
        at: Option<String>,
        query: String,
    },
    /// Open the new-session prompt filled from the refused create of the
    /// session on screen.
    RecreateOpen,
    /// What the user did in that prompt.
    Recreate {
        intent: CreatePromptIntent,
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
    DownloadBlob {
        blob_id: String,
    },
    /// Delete a blob (a target's `blob_id`) from the server and every
    /// device. Sent only once its `delete_question` was confirmed.
    DeleteBlob {
        blob_id: String,
    },
    Back,
    // New variants go last: Dart encodes a variant by its index.
    /// The session a page of Dart's now lies over, so the user does not see
    /// it; `None` once none does.
    CoverSession {
        session_id: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum DecisionView {
    Approve,
    Deny,
}

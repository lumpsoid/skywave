use rinf::{DartSignal, SignalPiece};
use serde::Deserialize;

use super::session_list::CreatePromptIntent;

/// Everything the GUI tells the hub after boot, in one type: rinf orders
/// signals only within a type, and the order matters (the app going off
/// screen before it comes back).
///
/// Ids and keys are strings as the hub sent them; one that does not parse
/// is answered with `PlatformEffect::Error`, never acted on.
#[derive(Debug, Clone, PartialEq, Deserialize, DartSignal)]
pub enum GuiIntent {
    /// The holders are subscribed: resend the screen.
    AppReady,
    /// A plain core action.
    Act { action: ActionIntent },
    /// Whether the newest timeline row is on screen; what reaches the
    /// session while it is counts as read.
    FollowingChanged { following: bool },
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
    Recreate { intent: CreatePromptIntent },
    /// The app went off screen (hidden or paused). Reported, not decided:
    /// the hub knows what that means on this platform.
    AppBackgrounded,
    /// The app is on screen again (shown or resumed).
    AppForegrounded,
    /// Kotlin's definitive report on the background service: `running`
    /// once `startForeground` succeeded, not once the service stopped or
    /// the system refused it. Reported, not decided, like the two above.
    BackgroundService { running: bool },
    /// Dart got `HubFailed` with this `epoch`: every intent sent before
    /// this one was for the head that failed. Sent once per `HubFailed`,
    /// before anything else; never reaches a head.
    HubFailedSeen { epoch: u32 },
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

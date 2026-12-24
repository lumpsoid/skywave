use rinf::{DartSignal, SignalPiece};
use serde::Deserialize;

/// What the GUI tells the hub after boot but for the pages' channels and
/// the app's moves (`LifecycleIntent`), in one type: rinf orders signals
/// only within a type.
///
/// Ids and keys are strings as the hub sent them; one that does not parse
/// is logged, never acted on.
#[derive(Debug, Clone, PartialEq, Deserialize, DartSignal)]
pub enum GuiIntent {
    /// The holders are subscribed: resend the screen.
    AppReady,
    /// A plain core action.
    Act { action: ActionIntent },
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum DecisionView {
    Approve,
    Deny,
}

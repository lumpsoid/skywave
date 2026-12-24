use rinf::{RustSignal, SignalPiece};
use serde::Serialize;

/// A system notification to post or take down, the one signal of no page
/// (D72). Dart performs it and keeps nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum AlertShown {
    /// Show notification `id`, replacing one with the same id: one per
    /// session and kind, for three alerts (an approval needed, `approval
    /// needed · <title>`; a long shell run of this device's finished, e.g.
    /// `make test · exit 1 · <title>`; an agent gone idle, `agent idle ·
    /// <title>`). `title` is the session's, sanitised (may be empty); `body`
    /// the line to show; `session_id` the session to open on a tap. Also the
    /// app saying it stopped off screen (`alerts::stopped`, no session).
    Post {
        id: i32,
        title: String,
        body: String,
        session_id: Option<String>,
        /// Which alert it is; Dart picks the Android channel by it.
        kind: NotifyKind,
    },
    /// Take down notification `id` if it is up: its session no longer
    /// waits on an approval, or its idle session works again, or the
    /// session is gone.
    Dismiss { id: i32 },
}

/// Which system notification an `AlertShown::Post` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum NotifyKind {
    /// An approval is waiting: needs the user now.
    Approval,
    /// A long shell run of this device's finished.
    Shell,
    /// An agent went idle.
    Idle,
    /// The hub stopped off screen.
    Stopped,
}

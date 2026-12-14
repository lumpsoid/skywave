use rinf::{RustSignal, SignalPiece};
use serde::Serialize;

/// Something for Dart to do once: a command, not state. Dart performs it
/// and keeps nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum PlatformEffect {
    /// A system notification, one per session and kind (showing it again
    /// replaces it), for three things: an approval needed, `approval needed ·
    /// <title>`; a long shell run of this device's finished, e.g. `make test ·
    /// exit 1 · <title>`; an agent gone idle, `agent idle · <title>`. `id` is
    /// the notification's; `title` is the session's, sanitised (may be
    /// empty); `body` the line to show; `session_id` the session to open on a
    /// tap. Also the hub saying it stopped off screen (`notify::STOPPED`, no
    /// session).
    Notify {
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
    /// Put `text` on the clipboard.
    CopyToClipboard { text: String },
    /// Open the file at `path` with the system's viewer.
    OpenFile { path: String },
    /// Open the file at `path` as a file named `name` would open: with the
    /// system's handler for that name (an `.html` in the browser). `path`
    /// is a blob, which has no extension.
    OpenFileAs { path: String, name: String },
    /// A passing note, e.g. `copied 4.0 KiB`, `downloading 1.2 MiB · copy
    /// again when it is here`.
    Notice { text: String },
    /// Something failed: a dispatch the core refused, a malformed pairing
    /// URI, an unreadable file.
    Error { text: String },
    /// Start (`run`) or stop the Android stay-connected service. Asked,
    /// not assumed: Kotlin reports the outcome back as
    /// `GuiIntent::BackgroundService`, and only that report holds the link.
    BackgroundService { run: bool },
}

/// Which system notification a `PlatformEffect::Notify` is.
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

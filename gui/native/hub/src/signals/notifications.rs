use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

/// A notifications-page intent from Dart, answered with a
/// [`NotificationsShown`] while the page is open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum NotificationsIntent {
    /// The page is on screen. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this
    /// run of the app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Turn one switch, leaving the others. A kind changes nothing while
    /// `kinds_enabled` is false.
    Turn {
        which: NotificationSwitchView,
        on: bool,
    },
}

/// One switch of the notifications page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum NotificationSwitchView {
    All,
    Approvals,
    Idle,
    Shell,
}

/// What the notifications page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum NotificationsShown {
    /// Which alerts become system notifications on this device.
    Switches {
        /// Every notification; off stops all of them.
        all: bool,
        /// A session needs an approval.
        approvals: bool,
        /// A session's agent went from working to idle.
        idle: bool,
        /// A long shell run of this device's finished.
        shell: bool,
        /// The kinds can be switched; if not, they keep their values.
        kinds_enabled: bool,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

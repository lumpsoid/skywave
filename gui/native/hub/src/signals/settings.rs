use std::fmt;

use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::session::PermissionModeView;

/// A settings-page intent from Dart, answered with a [`SettingsShown`] while
/// the page is open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum SettingsIntent {
    /// The page is on screen. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this
    /// run of the app.
    Open {
        epoch: u32,
        visit: u32,
    },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing. A login goes on.
    Close {
        visit: u32,
    },
    /// The mode new sessions start in; `None`: the agent's own.
    SetDefaultMode {
        mode: Option<PermissionModeView>,
    },
    /// Whether new sessions start with the safety check on.
    SetSafetyCheck {
        on: bool,
    },
    /// When tool details download.
    SetBlobPolicy {
        policy: BlobPolicyView,
    },
    /// Stop trusting the command `words`, one the screen says `can_remove`.
    StopTrusting {
        words: Vec<String>,
    },
    /// Take the change `refused` names off the list.
    DismissChange {
        command_id: String,
    },
    SetStayConnected {
        on: bool,
    },
    /// Log the server's agent in from this device, while `can_start`.
    StartLogin,
    /// Send the code the login page showed, as pasted, while `can_finish`.
    FinishLogin {
        code: PastedCode,
    },
    /// Send the unanswered code again, while `can_retry`.
    RetryLogin,
    /// Forget the login, its code included.
    DismissLogin,
    /// Dart could not open the login's `url`, for the system's `reason`
    /// (`None`: no app opens it): answered with `Failed` and why. Sent only
    /// on a failure.
    LoginNotOpened {
        reason: Option<String>,
    },
}

/// A login code as pasted. A secret: `Debug` prints `<redacted>`, so an
/// intent logged whole does not leak it.
#[derive(Clone, PartialEq, Eq, Deserialize, SignalPiece)]
pub struct PastedCode {
    pub text: String,
}

impl fmt::Debug for PastedCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PastedCode(<redacted>)")
    }
}

/// When tool details download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum BlobPolicyView {
    /// With the session.
    Eager,
    /// Once opened.
    OnDemand,
}

/// What the settings page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
#[expect(
    clippy::large_enum_variant,
    reason = "one screen at a time, sent whole; boxing gains nothing"
)]
pub enum SettingsShown {
    Settings {
        /// The modes a new session can start in. The agent's own is not one
        /// of them: it is `default_mode: None`.
        modes: Vec<DefaultModeView>,
        default_mode: Option<PermissionModeView>,
        default_mode_label: String,
        /// New sessions start with the safety check on.
        safety_check: bool,
        rules: Vec<TrustedCommandView>,
        /// Above `rules`: how to trust a command while there is none, else
        /// what they do.
        rules_note: String,
        /// `On`, `Off` or `Some off`.
        notifications_label: String,
        /// `None` where it is not offered: everywhere but Android.
        stay_connected: Option<bool>,
        /// Named by `labels.dart`.
        blob_policy: BlobPolicyView,
        /// The address, or `not paired`.
        server: String,
        /// Under the address, on the tile that opens the others; `None` while
        /// unpaired.
        server_addresses: Option<String>,
        /// This device's id, or `not paired`.
        device: String,
        fingerprint: Option<String>,
        /// When the agent's login expires; `None` while unpaired.
        login_expiry: Option<String>,
        /// `None` while unpaired.
        login: Option<LoginPanelView>,
        /// The app's, with its commit.
        version: String,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

/// A mode new sessions can start in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct DefaultModeView {
    pub mode: PermissionModeView,
    pub label: String,
    pub detail: String,
    /// It lets every tool run unasked: ask once more first.
    pub needs_confirmation: bool,
    pub current: bool,
}

/// A command the safety check trusts, or a change to one on its way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct TrustedCommandView {
    /// What tells it from the others: two can share a label.
    pub words: Vec<String>,
    pub label: String,
    pub can_remove: bool,
    /// Where this device's change to it stands.
    pub pending: Option<String>,
    /// The refused change's command id, for `DismissChange`.
    pub refused: Option<String>,
}

/// Logging the server's agent in from this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct LoginPanelView {
    /// The server lets a device log its agent in: the button is there.
    pub offered: bool,
    pub start_label: String,
    pub state: LoginFlowState,
    /// The page to log in at, to open or copy.
    pub url: Option<String>,
    /// Where the login stands; empty with nothing to say.
    pub lines: Vec<String>,
    pub can_start: bool,
    pub can_finish: bool,
    pub can_retry: bool,
    pub can_dismiss: bool,
}

/// Where this device's login of the server's agent stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum LoginFlowState {
    /// None started, or the last one dismissed.
    Idle,
    /// Asked the server to start one.
    Starting,
    /// Open at `url`: waiting for the pasted code.
    Open,
    /// The pasted code is on its way.
    Finishing,
    /// The pasted code got no answer; `RetryLogin` sends it again.
    NoAnswer,
    /// The agent is logged in.
    LoggedIn,
    /// The login ended without logging in; `lines` say why.
    Failed,
}

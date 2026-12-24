use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

/// A link-page intent from Dart, answered with a [`LinkShown`] while the page
/// is open. The page is the banner and every app bar's link; it is open for
/// as long as the app shows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum LinkIntent {
    /// The page is on screen. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this run
    /// of the app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Try the link again now; ignored when there is nothing to retry.
    Retry,
    /// Replace this device's copy, and queued sends, with the server's log;
    /// ignored unless the server lost history. Ask the user first.
    ResetReplica,
    /// Hide the banner's login warning, worded `warning`, until its words
    /// change.
    DismissLogin { warning: String },
    /// Browse local data behind the re-pair notice titled `title`: hides it
    /// until the link stops anew.
    DismissRepair { title: String },
}

/// What the link page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
#[expect(
    clippy::large_enum_variant,
    reason = "one screen at a time, sent whole; boxing gains nothing"
)]
pub enum LinkShown {
    /// The link as every page shows it, sent whole whenever it changes.
    Link {
        state: LinkState,
        /// The app bar's status line while the link is on its way back:
        /// `Connecting…`, `Syncing · 4/9 · 2 queued`, `Offline · server
        /// unreachable`. `None` otherwise.
        status_label: Option<String>,
        /// The link for Settings, always said: `Connected · 12 ms`, `Not
        /// paired`. Changes on every ping: only the tile showing it should
        /// rebuild.
        connection_label: String,
        /// `Retry` would do something.
        can_retry: bool,
        /// What the user must act on; `None` hides the banner.
        banner: Option<LinkBannerView>,
        /// `None` while no approval waits outside the open session.
        elsewhere: Option<ApprovalsElsewhereView>,
        /// The link stopped for a reason only pairing again fixes: covers
        /// every page but pairing. `None` once dismissed.
        repair: Option<RepairNoticeView>,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

/// The banner over every page; at least one of its lines is there. They are
/// shown in this order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct LinkBannerView {
    /// The link stopped until the user acts: `device revoked · re-pair to
    /// reconnect · 2 queued`.
    pub stopped_label: Option<String>,
    /// `agent not logged in · log in from settings`.
    pub logged_out_label: Option<String>,
    /// `agent login expires in 2 days · log in again on the server`.
    /// `DismissLogin` hides it.
    pub login_label: Option<String>,
    /// Offers `Retry`.
    pub can_retry: bool,
    /// Offers `ResetReplica`.
    pub can_reset_replica: bool,
}

/// The full-screen re-pair notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct RepairNoticeView {
    /// A sentence: `This device was revoked.`
    pub title: String,
    /// What happened and what to do.
    pub body: String,
    /// Offers `Retry`: a fix on the server may clear it.
    pub can_retry: bool,
}

/// The approvals waiting outside the open session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ApprovalsElsewhereView {
    pub count: u32,
    /// `1 approval elsewhere`, `3 approvals elsewhere`.
    pub label: String,
    /// The session of the next one, for Ctrl+G to open.
    pub next_session_id: String,
}

/// The link's state, for its colour and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum LinkState {
    /// Never paired: no server to connect to.
    Unpaired,
    Connecting,
    Online,
    /// Pulling events; the local replica shows meanwhile.
    CatchingUp,
    /// Down, waiting to try again; `Retry` skips the wait.
    Reconnecting,
    /// Only pairing again, or a fix on the server, brings the link back: this
    /// device was revoked, the server's CA or names changed, or this device's
    /// identity is damaged.
    /// [`LinkShown::Link::repair`] says which, until dismissed.
    RepairNeeded,
    /// Client and server speak different protocol versions.
    ProtocolMismatch,
    /// The server's log lost events this device holds; sync stopped until the
    /// user resets the replica.
    HistoryLost,
}

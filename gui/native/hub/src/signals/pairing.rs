use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

/// A pairing-page intent from Dart, answered with a [`PairingShown`] while
/// the page is open. Holds a one-time code: never log one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum PairingIntent {
    /// The page is on screen. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this run
    /// of the app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing. An attempt goes on.
    Close { visit: u32 },
    /// Pair with what the fields hold, as typed. `rev` is that of the
    /// [`PairingFilledView`] the fields last took: a form filled anew since
    /// is not paired with. A field holding a pairing link fills the form
    /// instead.
    Submit {
        rev: u32,
        address: String,
        code: String,
        fingerprint: String,
    },
    /// `text` was pasted into `field`: a pairing link fills the form, a
    /// malformed one is refused under the field; anything else is the field's.
    Pasted {
        field: PairingFieldView,
        text: String,
    },
    /// A QR code was scanned: a pairing link fills the form; anything else
    /// fails, as no field asked for it.
    Scanned { text: String },
}

/// A field of the pairing form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, SignalPiece)]
pub enum PairingFieldView {
    Address,
    Code,
    Fingerprint,
}

/// What the pairing page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
#[expect(
    clippy::large_enum_variant,
    reason = "one screen at a time, sent whole; boxing gains nothing"
)]
pub enum PairingShown {
    Form {
        /// The pairing this one replaces; `None` before the first.
        paired: Option<PairedWithView>,
        filled: PairingFilledView,
        problems: PairingProblemsView,
        attempt: PairingAttemptView,
    },
    /// The device paired: the page is done, and closed on Rust's side.
    Paired,
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

/// The pairing in place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct PairedWithView {
    /// This device's id on the server.
    pub device: String,
    pub server: String,
}

/// What Rust last put in the fields. Dart overwrites its fields only when
/// `rev` changes (a pairing link filled them, a re-pair starts from the
/// address); otherwise they are the user's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct PairingFilledView {
    pub address: String,
    pub code: String,
    pub fingerprint: String,
    pub rev: u32,
}

/// Why each field was refused, to say under it; `None` for one that was not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct PairingProblemsView {
    pub address: Option<String>,
    pub code: Option<String>,
    pub fingerprint: Option<String>,
}

/// Where the last attempt to pair stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum PairingAttemptView {
    /// None to speak of.
    None,
    /// `Pairing with host:7443…`: the form waits for it.
    InProgress { label: String },
    /// `Pairing with host:7443 failed: <reason>.`
    Failed { label: String },
}

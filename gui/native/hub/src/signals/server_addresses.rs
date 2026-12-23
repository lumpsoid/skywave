use rinf::{DartSignal, RustSignal};
use serde::{Deserialize, Serialize};

/// A server-addresses-page intent from Dart, answered with a
/// [`ServerAddressesShown`] while the page is open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum ServerAddressesIntent {
    /// The page is on screen. `epoch` is the last `HubFailed::epoch` Dart saw
    /// (0 before any). `visit` tells this opening from every other of this run
    /// of the app.
    Open { epoch: u32, visit: u32 },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing.
    Close { visit: u32 },
    /// Reach the server at the address in the field, as typed. `field_rev` is
    /// that of the screen the user saw: a second tap, after the field was
    /// emptied, changes nothing.
    Connect { field_rev: u32, address: String },
    /// Reach the server at one of the listed `others`.
    Switch { address: String },
    /// Drop one of the listed `others`; the screen then offers it back.
    Forget { address: String },
    /// Put back the address the screen says was `forgotten`.
    UndoForget { address: String },
}

/// What the server addresses page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum ServerAddressesShown {
    Addresses {
        /// The address in use.
        current: String,
        /// The others, in the order they were left.
        others: Vec<String>,
        /// Why the typed address was refused, to say under the field.
        problem: Option<String>,
        /// Dart empties the field when this changes while the page is open:
        /// the typed address was taken. Otherwise the text is the user's.
        field_rev: u32,
        /// The address forgotten last, which can be put back.
        forgotten: Option<String>,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed { message: String },
}

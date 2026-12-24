//! What the pairing page says, in words.

use skywave_present::text::clean_line;
use skywave_replica::{PairError, PairingStatus};

use super::{Attempt, PairingField};
use crate::text::{ADDRESS_MISSING, sentence};

/// Where the last attempt stands, by what the replica holds of it.
pub(super) fn attempt(status: &PairingStatus) -> Attempt {
    match status {
        PairingStatus::Idle => Attempt::None,
        PairingStatus::InProgress { address } => Attempt::InProgress {
            label: format!("Pairing with {}…", clean_line(&address.to_string())),
        },
        PairingStatus::Failed { address, reason } => Attempt::Failed {
            label: format!(
                "Pairing with {} failed: {}.",
                clean_line(address),
                clean_line(reason)
            ),
        },
    }
}

/// Why `field` was refused, under it.
pub(super) fn refused(error: &PairError) -> String {
    sentence(error)
}

/// What an empty `field` asks for.
pub(super) fn missing(field: PairingField) -> String {
    match field {
        PairingField::Address => ADDRESS_MISSING,
        PairingField::Code => "Enter the code `skywaved pair` printed.",
        PairingField::Fingerprint => "Enter the fingerprint `skywaved pair` printed.",
    }
    .to_owned()
}

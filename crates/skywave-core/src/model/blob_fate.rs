use serde::{Deserialize, Serialize};
use skywave_proto::{BlobRef, DeviceId, LineSpan};

/// What the server did to a blob's content, as its `BlobDeleted` or
/// `BlobCropped` says. Every replica keeps it by the blob it names, so an
/// event's `BlobRef` resolves through it to what is left: nothing, or the
/// cropped blob (which may have a fate of its own: a crop of a crop).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlobFate {
    Deleted {
        by: DeviceId,
    },
    Cropped {
        /// The blob holding what was kept.
        into: BlobRef,
        /// The line spans kept, as the command sent them.
        kept: Vec<LineSpan>,
        /// The line count of the cropped blob.
        lines: u32,
        by: DeviceId,
    },
}

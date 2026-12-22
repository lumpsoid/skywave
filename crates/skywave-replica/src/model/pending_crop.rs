use skywave_proto::BlobId;

/// A server crop this device makes itself from the bytes it holds: `from`
/// (the cropped blob, `Available` here or itself a pending crop's `into`)
/// keeps its row until the device made `into` from it. Not stored on its
/// own: a `Cropped` fate whose blob still has a row is one
/// ([`Store::pending_crops`](crate::Store::pending_crops)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingCrop {
    pub into: BlobId,
    pub from: BlobId,
}

use skywave_proto::{BlobId, ContentHash};

use super::BlobStatus;

/// A blob the replica knows of, registered when an event or a stored
/// workdir answer ([`Store::put_workdir`](crate::Store::put_workdir)) references it.
#[derive(Debug, Clone, PartialEq)]
pub struct BlobRecord {
    pub id: BlobId,
    pub size: u64,
    /// What the content must hash to before it is available.
    pub sha256: ContentHash,
    pub status: BlobStatus,
    /// A stored workdir answer names it: it downloads only when asked for,
    /// whatever the [`BlobPolicy`](super::BlobPolicy).
    pub workdir: bool,
}

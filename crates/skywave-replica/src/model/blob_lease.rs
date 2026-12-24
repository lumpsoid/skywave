/// Which registration of a blob a download writes for. The replica's owner
/// hands it out with the blob's record, and every write of the download
/// carries it: once the blob was purged the write is refused, even if its id
/// is registered again meanwhile. Opaque to everyone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobLease(pub(crate) u64);

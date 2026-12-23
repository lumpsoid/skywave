/// Why the replica did not take what a blob's download reports, or could not
/// say what it asks.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlobRefusal {
    /// The blob left the replica since the download read it (its session was
    /// deleted from this device, no workdir answer names it any more, the
    /// server deleted or cropped it, or the device paired with another
    /// server), even if its id is registered again since.
    #[error("the blob is no longer in the replica")]
    Gone,
    #[error("this device's disk is full")]
    DiskFull,
    #[error("{0}")]
    Failed(String),
}

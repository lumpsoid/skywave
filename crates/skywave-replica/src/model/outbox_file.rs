use skywave_proto::ContentHash;

use super::AttachedFile;

/// A non-image file a queued message carries.
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxFile {
    pub file: AttachedFile,
    /// The hash of the file the sender found at `file.name`, when it found
    /// one.
    pub existing: Option<ContentHash>,
}

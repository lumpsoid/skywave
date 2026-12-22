use skywave_proto::ContentHash;

/// A non-image file a draft or a queued message carries; its copy is at
/// [`attachment_path`](crate::attachment::attachment_path). The sender writes it into the workdir root as `name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachedFile {
    pub sha256: ContentHash,
    pub name: String,
    pub size: u64,
    /// The hash of the file at `name` the user agreed to replace.
    pub replace: Option<ContentHash>,
}

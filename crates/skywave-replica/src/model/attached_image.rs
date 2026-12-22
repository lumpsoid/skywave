use skywave_proto::{ContentHash, ImageType};

/// An image in a draft: what the store and the model keep of a prepared
/// image; its bytes are the file at [`attachment_path`](crate::attachment::attachment_path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachedImage {
    pub sha256: ContentHash,
    pub media_type: ImageType,
    pub size: u64,
    pub width: u32,
    pub height: u32,
}

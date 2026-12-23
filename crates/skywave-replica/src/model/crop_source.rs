use std::path::PathBuf;

use skywave_proto::LineSpan;

/// The bytes this device makes a [`PendingCrop`](super::PendingCrop) from.
#[derive(Debug, Clone, PartialEq)]
pub struct CropSource {
    /// The complete file of the cropped blob.
    pub path: PathBuf,
    /// The line spans the server kept.
    pub kept: Vec<LineSpan>,
}

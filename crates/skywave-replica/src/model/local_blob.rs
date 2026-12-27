use skywave_proto::{BlobId, BlobRef};

use super::{BlobRecord, BlobStatus};

/// Where a blob stands on this device: its [`BlobRecord`] without the hash,
/// which only a download needs.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalBlob {
    pub id: BlobId,
    pub size: u64,
    pub status: BlobStatus,
    /// As [`BlobRecord::workdir`].
    pub workdir: bool,
}

impl LocalBlob {
    /// `blob` as an event (or, with `workdir`, a stored workdir answer)
    /// registers it: not downloaded.
    pub(crate) fn registered(blob: &BlobRef, workdir: bool) -> LocalBlob {
        LocalBlob {
            id: blob.id,
            size: blob.size,
            status: BlobStatus::NotDownloaded,
            workdir,
        }
    }
}

impl From<BlobRecord> for LocalBlob {
    fn from(record: BlobRecord) -> LocalBlob {
        LocalBlob {
            id: record.id,
            size: record.size,
            status: record.status,
            workdir: record.workdir,
        }
    }
}

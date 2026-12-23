use std::path::PathBuf;

/// Local state of one blob.
#[derive(Debug, Clone, PartialEq)]
pub enum BlobStatus {
    NotDownloaded,
    /// Not downloaded: the download was given up for `reason`. It stays
    /// so, across restarts and whatever the [`BlobPolicy`](super::BlobPolicy), until it is
    /// asked for again.
    Failed {
        reason: String,
    },
    /// `got` bytes of the content are in the partial file at `path`.
    Downloading {
        got: u64,
        path: PathBuf,
    },
    /// Not downloaded, nor downloading: a download nobody asked for,
    /// stopped when the policy went back to `OnDemand`. The `got` bytes it
    /// paid for stay in the partial file at `path`, so asking for the blob
    /// (or `Eager`) resumes from them; a restart under `OnDemand` leaves
    /// it (`skywave-sync`'s downloader, "What gets downloaded"). Stored as
    /// `not_downloaded` with `got` and `path` set, which no other status
    /// writes, so the `blobs` CHECK and the schema stay.
    Stopped {
        got: u64,
        path: PathBuf,
    },
    /// Complete content is at `path`.
    Available {
        path: PathBuf,
    },
}

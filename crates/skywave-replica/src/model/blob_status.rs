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

impl BlobStatus {
    /// Whether going from this status to `next` only moves a running
    /// download's count of bytes: both are `Downloading` into the same file.
    /// Every other change shows as another kind of status.
    pub(crate) fn only_progress_to(&self, next: &BlobStatus) -> bool {
        matches!(
            (self, next),
            (BlobStatus::Downloading { path: was, .. }, BlobStatus::Downloading { path, .. })
                if was == path
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn downloading(got: u64, path: &str) -> BlobStatus {
        BlobStatus::Downloading {
            got,
            path: path.into(),
        }
    }

    #[test]
    fn only_a_download_that_goes_on_into_its_file_moves_only_progress() {
        let running = downloading(1, "/a.part");
        assert!(running.only_progress_to(&downloading(2, "/a.part")));
        assert!(!running.only_progress_to(&downloading(2, "/b.part")));
        let others = [
            BlobStatus::NotDownloaded,
            BlobStatus::Failed {
                reason: "gone".into(),
            },
            BlobStatus::Stopped {
                got: 1,
                path: "/a.part".into(),
            },
            BlobStatus::Available { path: "/a".into() },
        ];
        for other in others {
            assert!(!running.only_progress_to(&other), "{other:?}");
            assert!(!other.only_progress_to(&running), "{other:?}");
        }
    }
}

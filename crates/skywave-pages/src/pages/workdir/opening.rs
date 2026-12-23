//! A workdir file the user asked to open: it is downloaded afresh, and opens
//! once the answer to that ask is on the device.

use std::path::PathBuf;

use skywave_present::text::clean_line;
use skywave_replica::{BlobState, WorkdirDownload, WorkdirFetch};

use super::OpenFile;

/// Only an answer to an ask made at or after the tap counts, told by
/// [`WorkdirDownload::asked`], never by timing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wish {
    path: String,
    /// The download's `asked` when the user tapped.
    seen: u64,
    /// An ask was in flight when the user tapped: its answer is newer than
    /// what was shown, so it counts though `asked` stays.
    in_flight: bool,
}

/// What the downloads mean for a [`Wish`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Step {
    /// The answer, or its content, is not on the device yet.
    Wait,
    /// Open the file at `path`; `stale` is why it could not be read again when
    /// it is the copy downloaded before.
    Open {
        path: PathBuf,
        stale: Option<String>,
    },
    /// The download cannot give a file: its row says why.
    Drop,
}

impl Wish {
    /// The wish to open `path`, with `downloads` as they were at the tap.
    pub(super) fn new(path: String, downloads: &[WorkdirDownload]) -> Wish {
        let download = downloads.iter().find(|d| d.path == path);
        Wish {
            seen: download.map_or(0, |d| d.asked),
            in_flight: download.is_some_and(|d| d.fetch == WorkdirFetch::Loading),
            path,
        }
    }

    pub(super) fn is_for(&self, path: &str) -> bool {
        self.path == path
    }

    pub(super) fn step(&self, downloads: &[WorkdirDownload]) -> Step {
        let Some(download) = downloads.iter().find(|d| d.path == self.path) else {
            return Step::Wait;
        };
        let answered = download.asked > self.seen
            || (self.in_flight && download.fetch != WorkdirFetch::Loading);
        if !answered {
            return Step::Wait;
        }
        match (&download.fetch, download.blob.as_ref().map(|b| &b.state)) {
            (WorkdirFetch::Loading, _) => Step::Wait,
            (WorkdirFetch::Idle, Some(BlobState::Available { path })) => Step::Open {
                path: path.clone(),
                stale: None,
            },
            // Off the link, the copy downloaded before beats nothing.
            (WorkdirFetch::Failed(reason), Some(BlobState::Available { path })) => Step::Open {
                path: path.clone(),
                stale: Some(reason.clone()),
            },
            (
                WorkdirFetch::Idle,
                Some(
                    BlobState::NotDownloaded { .. }
                    | BlobState::Requested { .. }
                    | BlobState::Downloading { .. },
                ),
            ) => Step::Wait,
            // Too large, not a file, or the read or its content failed.
            (WorkdirFetch::Idle, Some(BlobState::Failed { .. }) | None)
            | (WorkdirFetch::Failed(_), _) => Step::Drop,
        }
    }

    /// The wish come true, as the file `number` the page opens.
    pub(super) fn opened(&self, number: u32, path: PathBuf, stale: Option<String>) -> OpenFile {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        OpenFile {
            number,
            path,
            name: name.to_owned(),
            stale: stale.map(|reason| {
                clean_line(&format!(
                    "Could not read {} again ({reason}): opened the copy on this device.",
                    self.path
                ))
            }),
        }
    }
}

//! The blob files of a data directory: `blobs/<id>` once complete,
//! `<id>.part` while downloading, `<id>.own` while a device's own image is
//! made. The downloader (`skywave-sync`) writes the first two.
//!
//! **Startup sweep.** A purge commits the rows first and removes the files
//! after, so a crash in between leaves files no row owns. On startup,
//! before the downloader runs, [`Seam::engine_start`](crate::Seam::engine_start) removes them
//! ([`sweep_blob_files`]), from the rows it reads anyway: a row owns its
//! complete file when `Available`, its `.part` when `Downloading` or
//! `Stopped`. A `.part` beside a `NotDownloaded` or `Failed` row goes too:
//! no recorded progress points into it, so a try would truncate it.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::engine::search::{BlobText, SEARCH_HEAD_BYTES};
use crate::model::{BlobStatus, LocalBlob};
use crate::view::{BlobId, BlobState, BlobView};

/// Where a data directory keeps blob files.
pub fn blob_dir(data_dir: &Path) -> PathBuf {
    std::path::absolute(data_dir)
        .unwrap_or_else(|_| data_dir.to_owned())
        .join("blobs")
}

/// The head of a downloaded blob's file, as heads show and search it: its
/// first `max` bytes as text (invalid UTF-8 replaced), and the file's size.
/// One bounded reader, so a huge blob never gets read whole.
pub fn read_head(path: &Path, max: u64) -> std::io::Result<(String, u64)> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut head = Vec::new();
    file.take(max).read_to_end(&mut head)?;
    Ok((String::from_utf8_lossy(&head).into_owned(), size))
}

/// A downloaded blob's head as a search reads it, at most [`SEARCH_HEAD_BYTES`];
/// `None` if it is not downloaded or its file cannot be read.
pub fn searched_text(blob: &BlobView) -> Option<BlobText> {
    let BlobState::Available { path } = &blob.state else {
        return None;
    };
    let (text, size) = read_head(path, SEARCH_HEAD_BYTES).ok()?;
    Some(BlobText {
        text: text.into(),
        cut: size > SEARCH_HEAD_BYTES,
    })
}

/// Where the bytes a download of `id` got so far are, in the blob directory
/// `dir`.
pub fn part_path(dir: &Path, id: BlobId) -> PathBuf {
    dir.join(format!("{}.part", id.0))
}

/// Removes a blob's files, complete and partial, from `data_dir`; a file
/// already gone is no error.
pub fn remove_blob_files(data_dir: &Path, id: BlobId) {
    let dir = blob_dir(data_dir);
    for path in [dir.join(id.0.to_string()), part_path(&dir, id)] {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(?id, %error, "cannot remove a blob file"),
        }
    }
}

/// Removes every blob file, complete and partial, from `data_dir`; a
/// directory already gone is no error.
pub(crate) fn remove_all_blob_files(data_dir: &Path) {
    match std::fs::remove_dir_all(blob_dir(data_dir)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, "cannot remove the blob files"),
    }
}

/// A file name in the blob directory, as the downloader and local crops
/// write them: `<id>` or `<id>.part`, the id hyphenated as `Display` gives
/// it. Anything else is not ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlobFile {
    Complete(BlobId),
    Part(BlobId),
    /// A device's own image being made, `<id>.own`; only a crash leaves one
    /// behind (`apply_events` renames or removes it within the batch).
    Own(BlobId),
}

impl BlobFile {
    fn parse(name: &str) -> Option<BlobFile> {
        let (stem, kind): (&str, fn(BlobId) -> BlobFile) =
            if let Some(stem) = name.strip_suffix(".part") {
                (stem, BlobFile::Part)
            } else if let Some(stem) = name.strip_suffix(".own") {
                (stem, BlobFile::Own)
            } else {
                (name, BlobFile::Complete)
            };
        let id = uuid::Uuid::try_parse(stem).ok()?;
        // Only the exact spelling we write: `try_parse` also takes the
        // simple, braced and URN forms, and upper case.
        if id.to_string() != stem {
            return None;
        }
        Some(kind(BlobId(id)))
    }

    /// Whether a row in `status` owns this file: an `Available` blob its
    /// complete file, a `Downloading` or `Stopped` one its `.part`, which
    /// holds the recorded progress. `NotDownloaded` and `Failed` own none:
    /// a try for them starts from zero and truncates any `.part`, so one
    /// left beside them (a disk-full pause before the first report, a crash
    /// before a failure's delete) holds nothing anybody resumes from. A
    /// complete file whose row is not `Available` (a crash between the
    /// rename and the report) is fetched again over. A `.own` file is owned
    /// by no row: the sweep always removes it.
    fn owned_by(self, status: &BlobStatus) -> bool {
        matches!(
            (self, status),
            (BlobFile::Complete(_), BlobStatus::Available { .. })
                | (
                    BlobFile::Part(_),
                    BlobStatus::Downloading { .. } | BlobStatus::Stopped { .. }
                )
        )
    }
}

/// Removes every file in `data_dir`'s blob directory that no row in
/// `blobs` (at least the replica's [`local`](crate::Store::local_blobs) ones,
/// event and workdir blobs alike) owns
/// ([`BlobFile::owned_by`]): what a crash between a purge's commit and its
/// file removal leaves, as the server's `BlobStore::sweep` does on its
/// side. Returns how many went. Startup only, before the downloader runs:
/// a download or a crop in flight writes exactly such files. A purge
/// meanwhile only removes files, and a row registered meanwhile has none.
/// A name that is not a blob file's, or a directory, is left alone and
/// logged.
pub(crate) fn sweep_blob_files(data_dir: &Path, blobs: &[LocalBlob]) -> usize {
    let dir = blob_dir(data_dir);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return 0,
        Err(error) => {
            tracing::warn!(%error, "cannot list the blob files; none swept");
            return 0;
        }
    };
    let statuses: std::collections::HashMap<BlobId, &BlobStatus> =
        blobs.iter().map(|b| (b.id, &b.status)).collect();
    let mut removed = 0;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(%error, "cannot list the blob files; sweep cut short");
                break;
            }
        };
        let path = entry.path();
        let file = entry.file_name().to_str().and_then(BlobFile::parse);
        let Some(file) = file.filter(|_| entry.file_type().is_ok_and(|t| t.is_file())) else {
            tracing::info!(path = %path.display(), "not a blob file; left alone");
            continue;
        };
        let id = match file {
            BlobFile::Complete(id) | BlobFile::Part(id) | BlobFile::Own(id) => id,
        };
        if statuses
            .get(&id)
            .is_some_and(|status| file.owned_by(status))
        {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                tracing::debug!(path = %path.display(), "removed a blob file no row owns");
                removed += 1;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "cannot remove a blob file")
            }
        }
    }
    if removed > 0 {
        tracing::info!(removed, "swept blob files no row owns");
    }
    removed
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use chrono::Utc;
    use skywave_proto::{
        BlobId as ProtoBlobId, BlobRef, ContentHash, Event, EventBatch, EventKind, Full, Seq,
        SessionId, ToolResult,
    };

    use super::*;
    use crate::Core;
    use crate::model::BlobPolicy;

    #[test]
    fn a_search_reads_a_blob_up_to_its_head() {
        let blob = |state| BlobView {
            id: BlobId::new(),
            state,
            change: None,
            pending: None,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob");
        std::fs::write(&path, "x".repeat(SEARCH_HEAD_BYTES as usize + 1)).unwrap();
        let text = searched_text(&blob(BlobState::Available { path: path.clone() })).unwrap();
        assert_eq!(
            (text.text.len() as u64, text.cut),
            (SEARCH_HEAD_BYTES, true)
        );
        std::fs::write(&path, "short").unwrap();
        let text = searched_text(&blob(BlobState::Available { path })).unwrap();
        assert_eq!((&*text.text, text.cut), ("short", false));
        let gone = dir.path().join("gone");
        assert_eq!(
            searched_text(&blob(BlobState::Available { path: gone })),
            None
        );
        assert_eq!(
            searched_text(&blob(BlobState::NotDownloaded { size: 5 })),
            None
        );
    }

    #[test]
    fn read_head_reads_at_most_max_bytes_lossily() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob");
        std::fs::write(&path, b"ab\xffcdef").unwrap();
        assert_eq!(read_head(&path, 4).unwrap(), ("ab\u{fffd}c".to_owned(), 7));
        assert_eq!(
            read_head(&path, 100).unwrap(),
            ("ab\u{fffd}cdef".to_owned(), 7)
        );
        assert!(read_head(&dir.path().join("gone"), 4).is_err());
    }

    /// Changes on many threads hand their requests to the engine in the
    /// order they were made, so a purge's `BlobsPurged` can never land
    /// after the `DownloadBlob` of a later change re-registering the id.
    #[test]
    fn requests_reach_the_engine_in_the_order_of_their_changes() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let requests = core.seam().take_requests().unwrap();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let core = core.clone();
                std::thread::spawn(move || {
                    for _ in 0..2000 {
                        core.shared
                            .update::<(), Infallible>(|state, requests| {
                                requests.push(crate::Request::ListDirs {
                                    req: state.changes.read().all(),
                                    dir: String::new(),
                                });
                                Ok(())
                            })
                            .unwrap_or_else(|never| match never {});
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let order: Vec<u64> = requests
            .try_iter()
            .map(|request| match request {
                crate::Request::ListDirs { req, .. } => req,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(order.len(), 16_000);
        assert!(order.windows(2).all(|w| w[0] < w[1]), "out of change order");
    }

    #[test]
    fn restore_under_eager_queues_no_workdir_blob_but_resumes_one() {
        use crate::store::Store;
        use crate::workdir::{WorkdirAnswer, WorkdirAsk};
        use skywave_proto::{ChangeSet, ChangedFile, DiffBody, FileBody, FileChange, FileResult};

        let dir = tempfile::tempdir().unwrap();
        let session_id = SessionId::new();
        let event_blob = BlobRef {
            id: ProtoBlobId::new(),
            size: 3,
            sha256: ContentHash::of(b""),
        };
        let file_blob = BlobRef {
            id: ProtoBlobId::new(),
            size: 4,
            sha256: ContentHash::of(b""),
        };
        let diff_blob = BlobRef {
            id: ProtoBlobId::new(),
            size: 5,
            sha256: ContentHash::of(b""),
        };
        {
            let mut store = Store::open(dir.path()).unwrap();
            let event = |kind: EventKind| Event {
                session_id,
                at: Utc::now(),
                command_id: None,
                context: skywave_proto::ContextId::first_of(session_id),
                kind,
            };
            store
                .apply_batch(
                    &EventBatch {
                        from: Seq(1),
                        events: vec![
                            event(EventKind::SessionCreated {
                                workdir: "/srv".into(),
                                context_name: "start".into(),
                                from: None,
                                worktree: None,
                            }),
                            event(EventKind::ToolResult(ToolResult {
                                call: None,
                                is_error: false,
                                status: None,
                                preview: "big".into(),
                                lines: 1,
                                output: Some(Full::Blob(event_blob.clone())),
                            })),
                        ],
                    },
                    Utc::now(),
                )
                .unwrap();
            let file = FileResult::File {
                at: Utc::now(),
                path: "a.txt".into(),
                size: 4,
                content: FileBody::Blob(file_blob.clone()),
            };
            let ask = WorkdirAsk::File {
                session: session_id,
                path: "a.txt".into(),
            };
            assert!(
                store
                    .put_workdir(&ask, &WorkdirAnswer::File(file))
                    .unwrap()
                    .is_some()
            );
            let changes = skywave_proto::ChangesResult::Changes(ChangeSet {
                at: Utc::now(),
                branch: None,
                head: None,
                files: vec![ChangedFile {
                    path: "b.txt".into(),
                    from: None,
                    change: FileChange::Modified,
                    added: Some(1),
                    removed: Some(0),
                    diff: DiffBody::Blob(diff_blob.clone()),
                }],
                total: 1,
            });
            let ask = WorkdirAsk::Changes {
                session: session_id,
            };
            store
                .put_workdir(&ask, &WorkdirAnswer::Changes(changes))
                .unwrap();
            // The user opened the diff and the app stopped mid-download.
            store
                .set_blob_status(
                    diff_blob.id,
                    &BlobStatus::Downloading {
                        got: 1,
                        path: "/x.part".into(),
                    },
                )
                .unwrap();
            store.set_blob_policy(BlobPolicy::Eager).unwrap();
        }
        let core = Core::open_detached(dir.path()).unwrap();
        assert_eq!(
            core.seam().engine_start().downloads.waiting(),
            [(diff_blob.id, true), (event_blob.id, false)]
        );
    }

    /// Startup removes the blob files no row owns, by the row's status,
    /// workdir blobs included, and leaves names that are no blob file's.
    #[test]
    fn restore_sweeps_the_blob_files_no_row_owns() {
        use crate::store::Store;
        use crate::workdir::{WorkdirAnswer, WorkdirAsk};
        use skywave_proto::{FileBody, FileResult};

        let dir = tempfile::tempdir().unwrap();
        let blobs = blob_dir(dir.path());
        let session_id = SessionId::new();
        let blob = |size| BlobRef {
            id: ProtoBlobId::new(),
            size,
            sha256: ContentHash::of(b""),
        };
        let [available, downloading, stopped, failed, not_downloaded] = [1, 2, 3, 4, 5].map(blob);
        let workdir = blob(6);
        let orphan = blob(7);
        let done = |b: &BlobRef| blobs.join(b.id.0.to_string());
        let part = |b: &BlobRef| part_path(&blobs, b.id);
        {
            let mut store = Store::open(dir.path()).unwrap();
            let event = |kind: EventKind| Event {
                session_id,
                at: Utc::now(),
                command_id: None,
                context: skywave_proto::ContextId::first_of(session_id),
                kind,
            };
            let mut events = vec![event(EventKind::SessionCreated {
                workdir: "/srv".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            })];
            for b in [&available, &downloading, &stopped, &failed, &not_downloaded] {
                events.push(event(EventKind::ToolResult(ToolResult {
                    call: None,
                    is_error: false,
                    status: None,
                    preview: "big".into(),
                    lines: 1,
                    output: Some(Full::Blob(b.clone())),
                })));
            }
            store
                .apply_batch(
                    &EventBatch {
                        from: Seq(1),
                        events,
                    },
                    Utc::now(),
                )
                .unwrap();
            let file = FileResult::File {
                at: Utc::now(),
                path: "a.txt".into(),
                size: 6,
                content: FileBody::Blob(workdir.clone()),
            };
            let ask = WorkdirAsk::File {
                session: session_id,
                path: "a.txt".into(),
            };
            store
                .put_workdir(&ask, &WorkdirAnswer::File(file))
                .unwrap()
                .unwrap();
            for (b, status) in [
                (
                    &available,
                    BlobStatus::Available {
                        path: done(&available),
                    },
                ),
                (
                    &downloading,
                    BlobStatus::Downloading {
                        got: 1,
                        path: part(&downloading),
                    },
                ),
                (
                    &stopped,
                    BlobStatus::Stopped {
                        got: 1,
                        path: part(&stopped),
                    },
                ),
                (
                    &failed,
                    BlobStatus::Failed {
                        reason: "gone".into(),
                    },
                ),
                (
                    &workdir,
                    BlobStatus::Available {
                        path: done(&workdir),
                    },
                ),
            ] {
                store.set_blob_status(b.id, &status).unwrap();
            }
        }
        std::fs::create_dir_all(&blobs).unwrap();
        let every = [
            &available,
            &downloading,
            &stopped,
            &failed,
            &not_downloaded,
            &workdir,
            &orphan,
        ];
        for b in every {
            std::fs::write(done(b), b"x").unwrap();
            std::fs::write(part(b), b"x").unwrap();
        }
        let others = [
            blobs.join("notes.txt"),
            blobs.join(orphan.id.0.to_string().to_uppercase()),
            blobs.join(orphan.id.0.simple().to_string()),
            blobs.join(format!("{}.part.tmp", orphan.id.0)),
        ];
        for path in &others {
            std::fs::write(path, b"x").unwrap();
        }
        // A directory under a blob's name is no blob file either.
        let subdir = blobs.join(ProtoBlobId::new().0.to_string());
        std::fs::create_dir(&subdir).unwrap();

        let core = Core::open_detached(dir.path()).unwrap();
        let _ = core.seam().engine_start();

        let kept = |path: &PathBuf| path.exists();
        let expect = [
            (done(&available), true),
            (part(&available), false),
            (done(&downloading), false),
            (part(&downloading), true),
            (done(&stopped), false),
            (part(&stopped), true),
            (done(&failed), false),
            (part(&failed), false),
            (done(&not_downloaded), false),
            (part(&not_downloaded), false),
            (done(&workdir), true),
            (part(&workdir), false),
            (done(&orphan), false),
            (part(&orphan), false),
        ];
        for (path, want) in &expect {
            assert_eq!(kept(path), *want, "{}", path.display());
        }
        for path in &others {
            assert!(kept(path), "{} is no blob file", path.display());
        }
        assert!(subdir.is_dir());
        // The statuses the sweep read are untouched.
        assert!(matches!(
            core.seam().blob(stopped.id).unwrap().unwrap().status,
            BlobStatus::Stopped { got: 1, .. }
        ));
    }

    #[test]
    fn a_missing_blob_directory_sweeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(sweep_blob_files(dir.path(), &[]), 0);
        assert!(!blob_dir(dir.path()).exists());
    }

    /// A crash while `apply_events` makes its own image leaves `<id>.own`;
    /// no row owns it, even an `Available` blob's, whose complete file stays.
    #[test]
    fn sweep_removes_a_leftover_own_image_file() {
        let dir = tempfile::tempdir().unwrap();
        let blobs = blob_dir(dir.path());
        std::fs::create_dir_all(&blobs).unwrap();
        let id = BlobId::new();
        let own = blobs.join(format!("{}.own", id.0));
        let complete = blobs.join(id.0.to_string());
        std::fs::write(&own, b"own").unwrap();
        std::fs::write(&complete, b"done").unwrap();
        let record = LocalBlob {
            id,
            size: 4,
            status: BlobStatus::Available {
                path: complete.clone(),
            },
            workdir: false,
        };
        assert_eq!(sweep_blob_files(dir.path(), &[record]), 1);
        assert!(!own.exists());
        assert!(complete.exists());
    }
}

//! What a row's Copy, or a shell run's, puts on the clipboard: present's copy
//! target, read from the blob's file when it is one, never just its preview, at most
//! [`COPY_MAX`] bytes. A blob not here yet is downloaded first, and copied on
//! the next try.

use std::fs::File;
use std::path::Path;

use skywave_present::clip::{ClipError, file_clip, output_clip};
use skywave_present::format::bytes;
use skywave_present::output::{WholeOutput, whole_output};
use skywave_present::sections::Content;
use skywave_replica::{BlobId, BlobState, ShellRun};

use super::SessionPageError;

/// Most bytes put on the clipboard; a copy past it is refused, naming the
/// file, rather than cut. A file is read no further, so the worker never
/// reads a big one.
const COPY_MAX: usize = 1024 * 1024;

/// What of a row a Copy takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyTarget {
    /// A message's text; a call's output, file or diff.
    Main,
    /// A shell call's command without the `$ ` prompt; another call's title
    /// and detail.
    Call,
}

/// What a copy came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Copied {
    /// Put `text` on the clipboard; `note` says how much.
    Text { text: String, note: String },
    /// Nothing copied, for the reason `note` gives; `fetch` is the download to
    /// ask for first, unless it is on its way already.
    Not { note: String, fetch: Option<BlobId> },
}

/// Copies `content`, at most [`COPY_MAX`] bytes of it. A file that can't be
/// read fails.
pub(super) fn copy(content: Content) -> Result<Copied, SessionPageError> {
    copy_at_most(content, COPY_MAX)
}

/// Copies `run`'s whole output ([`whole_output`]), at most [`COPY_MAX`] bytes
/// of it: its blob ANSI stripped once downloaded, else the run's own text,
/// stripped already. A copy of only part of it says so
/// ([`WholeOutput::copy_note`]). A file that can't be read fails.
pub(super) fn copy_output(run: &ShellRun) -> Result<Copied, SessionPageError> {
    let whole = whole_output(run);
    match &whole {
        WholeOutput::Here(text) | WholeOutput::Partial { text, .. } => {
            let copied = copy_at_most(Content::Text((*text).to_owned()), COPY_MAX)?;
            Ok(match (copied, whole.copy_note()) {
                (Copied::Text { text, note }, Some(part)) => Copied::Text {
                    text,
                    note: format!("{note} · {part}"),
                },
                (copied, _) => copied,
            })
        }
        WholeOutput::Blob(blob) => match &blob.state {
            BlobState::Available { path } => read_file(path, COPY_MAX, |file, size| {
                output_clip(file, size, COPY_MAX)
            }),
            BlobState::NotDownloaded { .. }
            | BlobState::Requested { .. }
            | BlobState::Downloading { .. }
            | BlobState::Failed { .. } => copy_at_most(
                Content::Blob {
                    blob: (*blob).clone(),
                    strip: None,
                },
                COPY_MAX,
            ),
        },
    }
}

fn copy_at_most(content: Content, max: usize) -> Result<Copied, SessionPageError> {
    let (blob, strip) = match content {
        Content::Text(text) if text.len() > max => {
            return Ok(refused(too_large(text.len() as u64, max, None)));
        }
        Content::Text(text) => return Ok(text_copied(text)),
        Content::Blob { blob, strip } => (blob, strip),
    };
    let (size, fetch) = match blob.state {
        BlobState::Available { path } => return copy_file(&path, strip, max),
        BlobState::NotDownloaded { size } | BlobState::Failed { size, .. } => (size, Some(blob.id)),
        BlobState::Requested { size } | BlobState::Downloading { size, .. } => (size, None),
    };
    Ok(Copied::Not {
        note: format!("downloading {} · copy again when it is here", bytes(size)),
        fetch,
    })
}

fn copy_file(path: &Path, strip: Option<&str>, max: usize) -> Result<Copied, SessionPageError> {
    read_file(path, max, |file, size| {
        file_clip(file, size, strip, max).map(|read| String::from_utf8_lossy(&read).into_owned())
    })
}

/// Copies what `read` makes of the file at `path` (present's `clip` rules,
/// given the file and its size), or says why not. A file that can't be read
/// fails.
fn read_file(
    path: &Path,
    max: usize,
    read: impl FnOnce(File, u64) -> Result<String, ClipError>,
) -> Result<Copied, SessionPageError> {
    let failed = |error: std::io::Error| {
        tracing::warn!(path = %path.display(), %error, "copy: file not read");
        SessionPageError::NotCopied {
            path: path.display().to_string(),
            reason: error.to_string(),
        }
    };
    let file = File::open(path).map_err(failed)?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    match read(file, size) {
        Ok(text) => Ok(text_copied(text)),
        Err(ClipError::TooLarge { size }) => Ok(refused(too_large(size, max, Some(path)))),
        Err(ClipError::Read(error)) => Err(failed(error)),
    }
}

fn text_copied(text: String) -> Copied {
    Copied::Text {
        note: format!("copied {}", bytes(text.len() as u64)),
        text,
    }
}

fn refused(note: String) -> Copied {
    Copied::Not { note, fetch: None }
}

fn too_large(size: u64, max: usize, file: Option<&Path>) -> String {
    let file = file.map_or_else(String::new, |path| format!(" · file: {}", path.display()));
    format!(
        "too large to copy ({} > {}){file}",
        bytes(size),
        bytes(max as u64)
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::BlobView;

    use super::*;

    #[test]
    fn a_file_is_copied_without_its_prompt_and_capped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob");
        std::fs::write(&path, "$ cargo test").unwrap();
        let blob = |state| Content::Blob {
            blob: BlobView {
                id: BlobId::new(),
                state,
                change: None,
                pending: None,
            },
            strip: Some("$ "),
        };
        let here = || blob(BlobState::Available { path: path.clone() });
        assert_eq!(
            copy_at_most(here(), 100).unwrap(),
            Copied::Text {
                text: "cargo test".into(),
                note: "copied 10 B".into(),
            }
        );
        assert!(matches!(
            copy_at_most(here(), 4).unwrap(),
            Copied::Not { note, fetch: None } if note.contains("file:")
        ));
        assert!(matches!(
            copy_at_most(blob(BlobState::NotDownloaded { size: 9 }), 100).unwrap(),
            Copied::Not { fetch: Some(_), .. }
        ));
        assert!(matches!(
            copy_at_most(blob(BlobState::Requested { size: 9 }), 100).unwrap(),
            Copied::Not { fetch: None, .. }
        ));
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(
            copy_at_most(here(), 100),
            Err(SessionPageError::NotCopied { .. })
        ));
    }
}

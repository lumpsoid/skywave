//! The text of the diff or file the page shows.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use skywave_present::format::bytes;
use skywave_present::text::clean_line;
use skywave_present::workdir::{DiffLine, diff_lines};
use skywave_replica::{BlobId, BlobState, WorkdirBody, WorkdirView, read_head};

use super::screen::shown_blob;

/// Most of a diff or file the page shows. Lower than the TUI's 4 MiB: its lines
/// cross to Dart, which decodes them on its UI isolate. Past it, "Open" shows
/// the whole file.
const SHOW_BYTES: u64 = 1024 * 1024;
/// Most lines of a diff or file the page shows, for the same reason.
const SHOW_LINES: usize = 20_000;

/// The head of a diff or file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub lines: Vec<Line>,
    /// `cut short: 1.0 MiB of 3.2 MiB shown`, when there is more.
    pub cut: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// What a diff's line is, told from the whole diff; `None` in a file.
    pub kind: Option<DiffLine>,
    pub text: String,
}

/// The text of the blob on screen, read once: it can be a megabyte, and a
/// downloaded blob's file does not change.
#[derive(Debug, Default)]
pub(super) struct ShownText {
    read: Option<Read>,
}

#[derive(Debug)]
struct Read {
    id: BlobId,
    path: PathBuf,
    text: Result<Arc<Text>, String>,
}

impl ShownText {
    /// The text of the blob `view` shows, or why its file could not be read;
    /// `None` on a list pane, and before the blob is here.
    pub(super) fn of(&mut self, view: &WorkdirView) -> Option<Result<Arc<Text>, String>> {
        let blob = shown_blob(view)?;
        let BlobState::Available { path } = &blob.state else {
            return None;
        };
        if let Some(read) = &self.read
            && read.id == blob.id
            && read.path == *path
        {
            return Some(read.text.clone());
        }
        let diff = matches!(view.body, WorkdirBody::Diff { .. });
        let text = read(path, diff).map(Arc::new);
        self.read = Some(Read {
            id: blob.id,
            path: path.clone(),
            text: text.clone(),
        });
        Some(text)
    }
}

fn read(path: &Path, diff: bool) -> Result<Text, String> {
    let (text, size) = read_head(path, SHOW_BYTES)
        .map_err(|error| clean_line(&format!("cannot read {}: {error}", path.display())))?;
    let line = |kind, text: &str| Line {
        kind,
        text: clean_line(text),
    };
    let mut lines: Vec<Line> = if diff {
        diff_lines(&text)
            .take(SHOW_LINES + 1)
            .map(|(kind, text)| line(Some(kind), text))
            .collect()
    } else {
        text.lines()
            .take(SHOW_LINES + 1)
            .map(|text| line(None, text))
            .collect()
    };
    let more_lines = lines.len() > SHOW_LINES;
    lines.truncate(SHOW_LINES);
    let cut = (more_lines || size > SHOW_BYTES).then(|| {
        let shown = if more_lines {
            format!("{SHOW_LINES} lines")
        } else {
            bytes(SHOW_BYTES)
        };
        format!("cut short: {shown} of {} shown", bytes(size))
    });
    Ok(Text { lines, cut })
}

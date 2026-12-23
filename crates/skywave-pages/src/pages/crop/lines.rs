//! The window of an output's lines on screen, read from its file.

use std::ops::Range;
use std::path::{Path, PathBuf};

use skywave_present::output::output_text;
use skywave_present::text::clean;
use skywave_replica::LineIndex;

/// Most lines of one window; a larger ask is cut to it.
pub(super) const WINDOW_MAX: u32 = 1000;

/// The lines last asked for. The file is indexed once, which reads it whole,
/// and each window is read once.
#[derive(Debug, Default)]
pub(super) struct ShownLines {
    asked: Option<Range<u32>>,
    index: Option<(PathBuf, Result<LineIndex, String>)>,
    read: Option<Read>,
}

/// Lines `window` of the file, cleaned.
#[derive(Debug)]
pub(super) struct Read {
    pub(super) window: Range<u32>,
    pub(super) text: Result<Vec<String>, String>,
}

impl ShownLines {
    /// Asks for lines `from .. from + count`.
    pub(super) fn ask(&mut self, from: u32, count: u32) {
        self.asked = Some(from..from.saturating_add(count.min(WINDOW_MAX)));
    }

    /// The window asked for of the file at `path`, cut to its `lines` lines;
    /// `None` until one is asked for.
    pub(super) fn of(&mut self, path: &Path, lines: u32) -> Option<&Read> {
        let asked = self.asked.clone()?;
        let window = asked.start.min(lines)..asked.end.min(lines);
        if self.index.as_ref().is_none_or(|(of, _)| of != path) {
            let index = LineIndex::open(path).map_err(|error| error.to_string());
            self.index = Some((path.to_owned(), index));
            self.read = None;
        }
        let (_, index) = self.index.as_ref()?;
        if self.read.as_ref().is_none_or(|read| read.window != window) {
            let text = match index {
                Ok(index) => read(index, &window),
                Err(error) => Err(error.clone()),
            };
            self.read = Some(Read { window, text });
        }
        self.read.as_ref()
    }
}

/// Each line is stripped by itself: an OSC string can swallow a `\n`.
fn read(index: &LineIndex, window: &Range<u32>) -> Result<Vec<String>, String> {
    let lines = index
        .lines(u64::from(window.start)..u64::from(window.end))
        .map_err(|error| error.to_string())?;
    Ok(lines
        .iter()
        .map(|bytes| clean(&output_text(bytes, false)))
        .collect())
}

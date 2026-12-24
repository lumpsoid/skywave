//! The window of an output's lines on screen. It is read off the worker, one
//! read at a time: a line can be the whole output.

use std::ops::Range;

use skywave_present::text::clean;

/// Most lines of one window; a larger ask is cut to it.
const WINDOW_MAX: u32 = 1000;

/// The lines last asked for, and those last read: they stay on screen until
/// the next ones are here.
#[derive(Debug, Default)]
pub(super) struct ShownLines {
    asked: Option<Range<u32>>,
    /// The read on its way, by its request's id.
    reading: Option<(u64, Range<u32>)>,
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

    /// The window to read next, of a file of `lines` lines, for request `req`:
    /// the one asked for, unless it is read already or a read is on its way.
    pub(super) fn start_read(&mut self, req: u64, lines: u32) -> Option<Range<u32>> {
        let asked = self.asked.as_ref()?;
        let window = asked.start.min(lines)..asked.end.min(lines);
        if self.reading.is_some() || self.read.as_ref().is_some_and(|read| read.window == window) {
            return None;
        }
        self.reading = Some((req, window.clone()));
        Some(window)
    }

    /// Takes the answer to request `req`; one to another request changes
    /// nothing.
    pub(super) fn take(&mut self, req: u64, text: Result<Vec<String>, String>) {
        if let Some((_, window)) = self.reading.take_if(|(reading, _)| *reading == req) {
            let text = text.map(|lines| lines.iter().map(|line| clean(line)).collect());
            self.read = Some(Read { window, text });
        }
    }

    /// Drops what was read and the read on its way, keeping what was asked for.
    pub(super) fn forget(&mut self) {
        self.reading = None;
        self.read = None;
    }

    pub(super) fn read(&self) -> Option<&Read> {
        self.read.as_ref()
    }
}

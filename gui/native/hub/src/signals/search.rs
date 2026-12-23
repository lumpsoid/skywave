use std::ops::Range;

use rinf::SignalPiece;
use serde::Serialize;

/// Where the query matches in one timeline row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SearchHit {
    pub key: String,
    /// In the row's `text`.
    pub text: Vec<Utf16Range>,
    /// In its tool facts' `title`.
    pub title: Vec<Utf16Range>,
    /// In its tool facts' `detail`.
    pub detail: Vec<Utf16Range>,
    /// In its sections' lines.
    pub lines: Vec<LineHit>,
}

/// Matches in one section line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct LineHit {
    pub section: u32,
    pub line: u32,
    pub ranges: Vec<Utf16Range>,
}

/// `start..end` in UTF-16 code units, as Dart strings index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub struct Utf16Range {
    pub start: u32,
    pub end: u32,
}

impl From<Range<u64>> for Utf16Range {
    /// `range`, in UTF-16 code units; past `u32::MAX` is `u32::MAX`.
    fn from(range: Range<u64>) -> Self {
        let unit = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        Self {
            start: unit(range.start),
            end: unit(range.end),
        }
    }
}

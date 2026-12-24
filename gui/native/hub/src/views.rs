//! The signal twins of what several pages' screens show alike: a command's
//! way to the server, a blob's download and what may be done to it
//! ([`skywave_pages::pieces`]), a section's format and a line's style.

use skywave_pages::pieces;
use skywave_present::sections::LineStyle as PresentLineStyle;
use skywave_replica::BodyFormat;

use crate::signals::{
    BlobFacts, BlobStateKind, BlobTargetView, LineStyle, OutgoingState, OutgoingView, SectionFormat,
};

/// How a section's lines read, for Dart.
pub fn format_view(format: BodyFormat) -> SectionFormat {
    match format {
        BodyFormat::Text => SectionFormat::Text,
        BodyFormat::Diff => SectionFormat::Diff,
    }
}

/// A line's colour, for Dart.
pub fn line_style_view(style: PresentLineStyle) -> LineStyle {
    match style {
        PresentLineStyle::Plain => LineStyle::Plain,
        PresentLineStyle::Added => LineStyle::Added,
        PresentLineStyle::Removed => LineStyle::Removed,
        PresentLineStyle::FileHeader => LineStyle::FileHeader,
        PresentLineStyle::Hunk => LineStyle::Hunk,
        PresentLineStyle::Error => LineStyle::Error,
    }
}

impl From<pieces::OutgoingView> for OutgoingView {
    fn from(outgoing: pieces::OutgoingView) -> Self {
        Self {
            state: outgoing.state.into(),
            label: outgoing.label,
        }
    }
}

impl From<pieces::OutgoingState> for OutgoingState {
    fn from(state: pieces::OutgoingState) -> Self {
        match state {
            pieces::OutgoingState::Queued => Self::Queued,
            pieces::OutgoingState::Sending => Self::Sending,
            pieces::OutgoingState::Accepted => Self::Accepted,
            pieces::OutgoingState::Failed => Self::Failed,
        }
    }
}

impl From<pieces::BlobFacts> for BlobFacts {
    fn from(blob: pieces::BlobFacts) -> Self {
        Self {
            blob_id: blob.blob_id.0.to_string(),
            state: blob.state.into(),
            label: blob.label,
            can_download: blob.can_download,
        }
    }
}

impl From<pieces::BlobStateKind> for BlobStateKind {
    fn from(state: pieces::BlobStateKind) -> Self {
        match state {
            pieces::BlobStateKind::NotDownloaded => Self::NotDownloaded,
            pieces::BlobStateKind::Requested => Self::Requested,
            pieces::BlobStateKind::Downloading => Self::Downloading,
            pieces::BlobStateKind::Paused => Self::Paused,
            pieces::BlobStateKind::Failed => Self::Failed,
            pieces::BlobStateKind::Available => Self::Available,
        }
    }
}

impl From<pieces::BlobTargetView> for BlobTargetView {
    fn from(target: pieces::BlobTargetView) -> Self {
        Self {
            blob_id: target.blob_id.0.to_string(),
            can_crop: target.can_crop,
            delete_question: target.delete_question,
            pending_note: target.pending_note,
            discard_id: target.discard_id.map(|id| id.0.to_string()),
            title: target.title,
        }
    }
}

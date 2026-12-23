//! Replica and present values as the signal pieces several pages' mappings
//! share: a command's way to the server, a blob's download, a section's
//! format and a line's style.

use skywave_present::format::{download_state, outgoing_label};
use skywave_present::sections::{LineStyle as PresentLineStyle, change_note};
use skywave_replica::{BlobState, BlobView, BodyFormat, Outgoing};

use crate::signals::{
    BlobFacts, BlobStateKind, LineStyle, OutgoingState, OutgoingView, SectionFormat,
};

/// Where `outgoing` stands, and its label.
pub fn outgoing_view(outgoing: &Outgoing) -> OutgoingView {
    OutgoingView {
        state: match outgoing {
            Outgoing::Queued => OutgoingState::Queued,
            Outgoing::Sending => OutgoingState::Sending,
            Outgoing::Accepted(_) => OutgoingState::Accepted,
            Outgoing::Failed(_) => OutgoingState::Failed,
        },
        label: outgoing_label(outgoing),
    }
}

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

/// A section's blob with where its download stands ([`download_state`]):
/// `not downloaded · 4.0 KiB`, `downloading · 1.0 KiB of 4.0 KiB (25%)`.
pub fn blob_facts(blob: &BlobView) -> BlobFacts {
    let state = match &blob.state {
        BlobState::NotDownloaded { .. } => BlobStateKind::NotDownloaded,
        BlobState::Requested { .. } => BlobStateKind::Requested,
        BlobState::Downloading {
            paused: Some(_), ..
        } => BlobStateKind::Paused,
        BlobState::Downloading { paused: None, .. } => BlobStateKind::Downloading,
        BlobState::Failed { .. } => BlobStateKind::Failed,
        BlobState::Available { .. } => BlobStateKind::Available,
    };
    let label = download_state(&blob.state);
    // What the server did to it is said beside where it stands.
    let label = match change_note(blob) {
        Some(note) => format!("{label} · {note}"),
        None => label,
    };
    BlobFacts {
        blob_id: blob.id.0.to_string(),
        state,
        label,
        can_download: matches!(
            blob.state,
            BlobState::NotDownloaded { .. } | BlobState::Failed { .. }
        ),
    }
}

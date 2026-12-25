//! The signal twins of what several pages' screens show alike: a command's
//! way to the server, a blob's download and what may be done to it, an
//! approval prompt ([`skywave_pages::pieces`]), a section's format, a line's
//! style and a timeline item's key. The agent's settings and an approval's
//! answer convert by a `From` each way, so a new variant on either side
//! fails to compile until its twin has it.

use skywave_pages::pieces;
use skywave_present::sections::{ItemKey, LineStyle as PresentLineStyle};
use skywave_replica::{BodyFormat, Decision, Effort, PermissionMode};

use crate::signals::{
    AlwaysAllowView, AlwaysRule, ApprovalPromptView, BlobFacts, BlobStateKind, BlobTargetView,
    DecisionView, EffortView, GivenAnswerView, LineStyle, OutgoingState, OutgoingView,
    PermissionModeView, SectionFormat, SectionLine, SectionView,
};

/// An item's key as the contract carries it: `s:<seq>` or `p:<command id>`.
/// The session page's rows, its approval prompt and the search page's hits
/// name their item by it.
pub(crate) fn key_string(key: ItemKey) -> String {
    match key {
        ItemKey::Logged(seq) => format!("s:{}", seq.0),
        ItemKey::Pending(id) => format!("p:{}", id.0),
    }
}

/// How a section's lines read, for Dart.
pub(crate) fn format_view(format: BodyFormat) -> SectionFormat {
    match format {
        BodyFormat::Text => SectionFormat::Text,
        BodyFormat::Diff => SectionFormat::Diff,
    }
}

/// A line's colour, for Dart.
pub(crate) fn line_style_view(style: PresentLineStyle) -> LineStyle {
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

impl From<pieces::ApprovalAsk> for ApprovalPromptView {
    fn from(ask: pieces::ApprovalAsk) -> Self {
        Self {
            approval_id: ask.approval.0.to_string(),
            from: ask.from,
            call_key: ask.call.map(|seq| key_string(ItemKey::Logged(seq))),
            tool: ask.tool,
            title: ask.title,
            detail: ask.detail,
            preview: ask.preview.map(Into::into),
            input_label: ask.input_label,
            asked_label: ask.asked_label,
            lost: ask.lost.map(str::to_owned),
            can_answer: ask.can_answer,
            rules: ask.rules,
            always: ask.always.map(Into::into),
            commands: ask.commands,
            answer: ask.answer.map(Into::into),
        }
    }
}

impl From<pieces::AlwaysAllow> for AlwaysAllowView {
    fn from(always: pieces::AlwaysAllow) -> Self {
        let (label, rule) = match always {
            pieces::AlwaysAllow::One { label } => (label, AlwaysRule::One),
            pieces::AlwaysAllow::Pick { label } => (label, AlwaysRule::Pick),
        };
        Self { label, rule }
    }
}

/// A preview as the timeline's sections are shown.
impl From<pieces::Preview> for SectionView {
    fn from(preview: pieces::Preview) -> Self {
        Self {
            format: format_view(preview.format),
            numbered: preview.numbered,
            first_line: 1,
            input: false,
            label: None,
            lines: preview
                .lines
                .into_iter()
                .map(|line| SectionLine {
                    text: line.text,
                    style: line_style_view(line.style),
                })
                .collect(),
            markdown: Vec::new(),
            note: preview.note,
            blob: preview.blob.map(Into::into),
            cut_short: false,
        }
    }
}

impl From<pieces::GivenAnswer> for GivenAnswerView {
    fn from(answer: pieces::GivenAnswer) -> Self {
        Self {
            label: answer.label,
            outgoing: answer.outgoing.into(),
        }
    }
}

impl From<Decision> for DecisionView {
    fn from(decision: Decision) -> Self {
        match decision {
            Decision::Approve => Self::Approve,
            Decision::Deny => Self::Deny,
        }
    }
}

impl From<DecisionView> for Decision {
    fn from(decision: DecisionView) -> Self {
        match decision {
            DecisionView::Approve => Self::Approve,
            DecisionView::Deny => Self::Deny,
        }
    }
}

impl From<PermissionMode> for PermissionModeView {
    fn from(mode: PermissionMode) -> Self {
        match mode {
            PermissionMode::Ask => Self::Ask,
            PermissionMode::AcceptEdits => Self::AcceptEdits,
            PermissionMode::Plan => Self::Plan,
            PermissionMode::Auto => Self::Auto,
            PermissionMode::DontAsk => Self::DontAsk,
            PermissionMode::Bypass => Self::Bypass,
        }
    }
}

impl From<PermissionModeView> for PermissionMode {
    fn from(mode: PermissionModeView) -> Self {
        match mode {
            PermissionModeView::Ask => Self::Ask,
            PermissionModeView::AcceptEdits => Self::AcceptEdits,
            PermissionModeView::Plan => Self::Plan,
            PermissionModeView::Auto => Self::Auto,
            PermissionModeView::DontAsk => Self::DontAsk,
            PermissionModeView::Bypass => Self::Bypass,
        }
    }
}

impl From<Effort> for EffortView {
    fn from(effort: Effort) -> Self {
        match effort {
            Effort::Low => Self::Low,
            Effort::Medium => Self::Medium,
            Effort::High => Self::High,
            Effort::XHigh => Self::XHigh,
            Effort::Max => Self::Max,
        }
    }
}

impl From<EffortView> for Effort {
    fn from(effort: EffortView) -> Self {
        match effort {
            EffortView::Low => Self::Low,
            EffortView::Medium => Self::Medium,
            EffortView::High => Self::High,
            EffortView::XHigh => Self::XHigh,
            EffortView::Max => Self::Max,
        }
    }
}

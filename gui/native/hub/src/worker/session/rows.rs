//! The Chat tab's rows of the session page's screen, the search through them
//! and the Shell tab's runs, mapped to their signal twins, and a row key Dart
//! sends back read into what the page names.

use skywave_pages::pages::session as page;
use skywave_present::sections::ItemKey;
use skywave_replica::Seq;

use crate::signals::{
    BlobFacts, BlobStateKind, BlobTargetView, LineHit, LineStyle, MarkdownAlign, MarkdownBlock,
    MarkdownCell, MarkdownKind, MarkdownRow, MarkdownSpan, OutgoingState, OutgoingView,
    RowEffectKind, RowEffectView, RowFile, RowImage, RowKind, RowOffers, SafetyFeedbackFacts,
    SafetyJudgmentView, SearchHit, SectionFormat, SectionLine, SectionView, ShellRunKind,
    ShellRunView, TakeBack, TimelineRow, TimelineSearchView, ToolFacts, ToolKindView, ToolState,
    Utf16Range, count,
};

/// The key a creating session's first row goes by.
const CREATING: &str = "creating";

/// `key` as the contract carries it: `s:<seq>`, `p:<command id>`, `g:<seq>`
/// for a run of steps, `creating`, `r:<command id>` for a shell run.
fn key_view(key: page::RowKey) -> String {
    match key {
        page::RowKey::Item(item) => key_string(item),
        page::RowKey::Steps(run) => format!("g:{}", run.0),
        page::RowKey::Creating => CREATING.to_owned(),
        page::RowKey::ShellRun(run) => format!("r:{}", run.0),
    }
}

/// An item's key as the contract carries it: `s:<seq>` or `p:<command id>`.
/// The search page's hits name their item by it too.
pub(in crate::worker) fn key_string(key: ItemKey) -> String {
    match key {
        ItemKey::Logged(seq) => format!("s:{}", seq.0),
        ItemKey::Pending(id) => format!("p:{}", id.0),
    }
}

/// The logged item a row key Dart sent names; `None` for one on its way,
/// which has nothing to expand.
pub(super) fn logged_item(key: &str) -> Result<Option<Seq>, String> {
    Ok(match item(key)? {
        ItemKey::Logged(seq) => Some(seq),
        ItemKey::Pending(_) => None,
    })
}

/// The timeline item a row key Dart sent names, logged or on its way, or
/// why it names none.
pub(super) fn item(key: &str) -> Result<ItemKey, String> {
    let bad = || format!("not a timeline key: {key:?}");
    match key.split_once(':') {
        Some(("s", seq)) => seq
            .parse()
            .map(|seq| ItemKey::Logged(Seq(seq)))
            .map_err(|_| bad()),
        Some(("p", id)) => id.parse().map(ItemKey::Pending).map_err(|_| bad()),
        _ => Err(bad()),
    }
}

/// The run of steps a `Steps` row's key names, or why it names none.
pub(super) fn steps_run(key: &str) -> Result<Seq, String> {
    key.strip_prefix("g:")
        .and_then(|seq| seq.parse().ok())
        .map(Seq)
        .ok_or_else(|| format!("not a steps key: {key:?}"))
}

impl From<page::TimelineRow> for TimelineRow {
    fn from(row: page::TimelineRow) -> Self {
        Self {
            key: key_view(row.key),
            kind: row.kind.into(),
            author: row.author,
            own: row.own,
            text: row.text,
            markdown: into_all(row.markdown),
            readable: row.readable,
            reader_section: row.reader_section,
            mark: row.mark,
            time_label: row.time_label,
            at_ms: row.at_ms,
            turn_start: row.turn_start,
            unread_rule: row.unread_rule,
            selectable: row.selectable,
            expandable: row.expandable,
            expanded: row.expanded,
            outgoing: row.outgoing.map(Into::into),
            delivery_label: row.delivery_label,
            offers: row.offers.into(),
            command_id: row.command_id.map(|id| id.0.to_string()),
            tool: row.tool.map(Into::into),
            sections: into_all(row.sections),
            blob_target: row.blob_target.map(Into::into),
            images: into_all(row.images),
            files: into_all(row.files),
            can_resend_replacing: row.can_resend_replacing,
            steps_label: row.steps_label,
            steps_state: row.steps_state.map(Into::into),
        }
    }
}

impl From<page::RowOffers> for RowOffers {
    fn from(offers: page::RowOffers) -> Self {
        Self {
            copy: offers.copy,
            copy_call: offers.copy_call,
            snippet: offers.snippet,
            take_back: offers.take_back.map(|take_back| match take_back {
                page::TakeBack::Message(command) => TakeBack::Message {
                    command_id: command.0.to_string(),
                },
                page::TakeBack::Dismiss(command) => TakeBack::Dismiss {
                    command_id: command.0.to_string(),
                },
            }),
            recreate: offers.recreate,
        }
    }
}

impl From<page::RowEffect> for RowEffectView {
    fn from(effect: page::RowEffect) -> Self {
        Self {
            number: effect.number,
            key: key_view(effect.key),
            kind: match effect.kind {
                page::RowEffectKind::Copy { text, note } => RowEffectKind::Copy { text, note },
                page::RowEffectKind::Open { path } => RowEffectKind::Open {
                    path: path.display().to_string(),
                },
                page::RowEffectKind::Reveal => RowEffectKind::Reveal,
                page::RowEffectKind::Note(note) => RowEffectKind::Note { note },
            },
        }
    }
}

impl From<page::TimelineSearchScreen> for TimelineSearchView {
    fn from(search: page::TimelineSearchScreen) -> Self {
        Self {
            query: search.query,
            count_label: search.count_label,
            wrapped: search.wrapped,
            partial_label: search.partial_label,
            current_key: search.current.map(key_view),
            current_line: search.current_line.map(count),
            hits: into_all(search.hits),
        }
    }
}

impl From<page::RowMarks> for SearchHit {
    fn from(marks: page::RowMarks) -> Self {
        Self {
            key: key_view(marks.key),
            text: ranges(marks.text),
            title: ranges(marks.title),
            detail: ranges(marks.detail),
            lines: into_all(marks.lines),
        }
    }
}

impl From<page::LineMarks> for LineHit {
    fn from(marks: page::LineMarks) -> Self {
        Self {
            section: count(marks.section),
            line: count(marks.line),
            ranges: ranges(marks.ranges),
        }
    }
}

fn ranges(ranges: Vec<std::ops::Range<u64>>) -> Vec<Utf16Range> {
    into_all(ranges)
}

fn into_all<T, U: From<T>>(items: Vec<T>) -> Vec<U> {
    items.into_iter().map(Into::into).collect()
}

impl From<page::RowKind> for RowKind {
    fn from(kind: page::RowKind) -> Self {
        match kind {
            page::RowKind::UserMessage => Self::UserMessage,
            page::RowKind::PendingMessage => Self::PendingMessage,
            page::RowKind::AgentMessage => Self::AgentMessage,
            page::RowKind::Tool => Self::Tool,
            page::RowKind::ToolCall => Self::ToolCall,
            page::RowKind::ToolResult => Self::ToolResult,
            page::RowKind::Approval => Self::Approval,
            page::RowKind::Interrupted => Self::Interrupted,
            page::RowKind::Stopped => Self::Stopped,
            page::RowKind::Renamed => Self::Renamed,
            page::RowKind::Created => Self::Created,
            page::RowKind::Creating => Self::Creating,
            page::RowKind::Archived => Self::Archived,
            page::RowKind::ContextDivider => Self::ContextDivider,
            page::RowKind::AgentError => Self::AgentError,
            page::RowKind::TurnUsage => Self::TurnUsage,
            page::RowKind::AgentSetting => Self::AgentSetting,
            page::RowKind::SettingRefused => Self::SettingRefused,
            page::RowKind::AgentVersion => Self::AgentVersion,
            page::RowKind::ImportedUserMessage => Self::ImportedUserMessage,
            page::RowKind::ImportedAgentMessage => Self::ImportedAgentMessage,
            page::RowKind::ImportedTool => Self::ImportedTool,
            page::RowKind::Steps => Self::Steps,
        }
    }
}

impl From<page::RowFile> for RowFile {
    fn from(file: page::RowFile) -> Self {
        Self {
            name: file.name,
            size_label: file.size_label,
            found: file.found,
        }
    }
}

impl From<page::RowImage> for RowImage {
    fn from(image: page::RowImage) -> Self {
        Self {
            blob_id: image.blob_id.map(|id| id.0.to_string()),
            path: image.path.map(|path| path.display().to_string()),
            label: image.label,
            can_download: image.can_download,
        }
    }
}

impl From<page::OutgoingView> for OutgoingView {
    fn from(outgoing: page::OutgoingView) -> Self {
        Self {
            state: outgoing.state.into(),
            label: outgoing.label,
        }
    }
}

impl From<page::OutgoingState> for OutgoingState {
    fn from(state: page::OutgoingState) -> Self {
        match state {
            page::OutgoingState::Queued => Self::Queued,
            page::OutgoingState::Sending => Self::Sending,
            page::OutgoingState::Accepted => Self::Accepted,
            page::OutgoingState::Failed => Self::Failed,
        }
    }
}

impl From<page::ToolFacts> for ToolFacts {
    fn from(tool: page::ToolFacts) -> Self {
        Self {
            kind: tool.kind.into(),
            name: tool.name,
            title: tool.title,
            detail: tool.detail,
            state: tool.state.into(),
            state_label: tool.state_label,
            aside: tool.aside,
            opens: tool.opens.map(|call| call.0.to_string()),
            status: tool.status,
            feedback: tool.feedback.map(Into::into),
            rule_candidates: tool.rule_candidates,
        }
    }
}

impl From<page::SafetyFeedbackFacts> for SafetyFeedbackFacts {
    fn from(feedback: page::SafetyFeedbackFacts) -> Self {
        Self {
            call: feedback.call.0.to_string(),
            judgment: feedback.judgment.into(),
        }
    }
}

impl From<page::SafetyJudgmentView> for SafetyJudgmentView {
    fn from(judgment: page::SafetyJudgmentView) -> Self {
        match judgment {
            page::SafetyJudgmentView::ShouldApprove => Self::ShouldApprove,
            page::SafetyJudgmentView::ShouldAsk => Self::ShouldAsk,
        }
    }
}

impl From<page::ToolKindView> for ToolKindView {
    fn from(kind: page::ToolKindView) -> Self {
        match kind {
            page::ToolKindView::FileWrite => Self::FileWrite,
            page::ToolKindView::FileEdit => Self::FileEdit,
            page::ToolKindView::FileRead => Self::FileRead,
            page::ToolKindView::Shell => Self::Shell,
            page::ToolKindView::Search => Self::Search,
            page::ToolKindView::Fetch => Self::Fetch,
            page::ToolKindView::Subagent => Self::Subagent,
            page::ToolKindView::Other => Self::Other,
        }
    }
}

impl From<page::ToolState> for ToolState {
    fn from(state: page::ToolState) -> Self {
        match state {
            page::ToolState::Plain => Self::Plain,
            page::ToolState::NeedsApproval => Self::NeedsApproval,
            page::ToolState::Running => Self::Running,
            page::ToolState::Done => Self::Done,
            page::ToolState::Failed => Self::Failed,
            page::ToolState::Denied => Self::Denied,
            page::ToolState::Cancelled => Self::Cancelled,
            page::ToolState::NoResult => Self::NoResult,
        }
    }
}

impl From<page::SectionView> for SectionView {
    fn from(section: page::SectionView) -> Self {
        Self {
            format: section.format.into(),
            numbered: section.numbered,
            first_line: section.first_line,
            input: section.input,
            label: section.label,
            lines: into_all(section.lines),
            markdown: into_all(section.markdown),
            note: section.note,
            blob: section.blob.map(Into::into),
            cut_short: section.cut_short,
        }
    }
}

impl From<page::SectionFormat> for SectionFormat {
    fn from(format: page::SectionFormat) -> Self {
        match format {
            page::SectionFormat::Text => Self::Text,
            page::SectionFormat::Diff => Self::Diff,
        }
    }
}

impl From<page::SectionLine> for SectionLine {
    fn from(line: page::SectionLine) -> Self {
        Self {
            text: line.text,
            style: line.style.into(),
        }
    }
}

impl From<page::LineStyle> for LineStyle {
    fn from(style: page::LineStyle) -> Self {
        match style {
            page::LineStyle::Plain => Self::Plain,
            page::LineStyle::Added => Self::Added,
            page::LineStyle::Removed => Self::Removed,
            page::LineStyle::FileHeader => Self::FileHeader,
            page::LineStyle::Hunk => Self::Hunk,
            page::LineStyle::Error => Self::Error,
        }
    }
}

impl From<page::MarkdownBlock> for MarkdownBlock {
    fn from(block: page::MarkdownBlock) -> Self {
        Self {
            kind: block.kind.into(),
            depth: block.depth,
            quote: block.quote,
            marker: block.marker,
        }
    }
}

impl From<page::MarkdownKind> for MarkdownKind {
    fn from(kind: page::MarkdownKind) -> Self {
        match kind {
            page::MarkdownKind::Paragraph { spans } => Self::Paragraph {
                spans: into_all(spans),
            },
            page::MarkdownKind::Heading { level, spans } => Self::Heading {
                level,
                spans: into_all(spans),
            },
            page::MarkdownKind::Code { lang, text } => Self::Code { lang, text },
            page::MarkdownKind::Rule => Self::Rule,
            page::MarkdownKind::Table { align, head, rows } => Self::Table {
                align: into_all(align),
                head: into_all(head),
                rows: into_all(rows),
            },
        }
    }
}

impl From<page::MarkdownAlign> for MarkdownAlign {
    fn from(align: page::MarkdownAlign) -> Self {
        match align {
            page::MarkdownAlign::Left => Self::Left,
            page::MarkdownAlign::Center => Self::Center,
            page::MarkdownAlign::Right => Self::Right,
        }
    }
}

impl From<page::MarkdownRow> for MarkdownRow {
    fn from(row: page::MarkdownRow) -> Self {
        Self {
            cells: into_all(row.cells),
        }
    }
}

impl From<page::MarkdownCell> for MarkdownCell {
    fn from(cell: page::MarkdownCell) -> Self {
        Self {
            spans: into_all(cell.spans),
        }
    }
}

impl From<page::MarkdownSpan> for MarkdownSpan {
    fn from(span: page::MarkdownSpan) -> Self {
        Self {
            text: span.text,
            bold: span.bold,
            italic: span.italic,
            code: span.code,
            strike: span.strike,
            link: span.link,
        }
    }
}

impl From<page::BlobFacts> for BlobFacts {
    fn from(blob: page::BlobFacts) -> Self {
        Self {
            blob_id: blob.blob_id.0.to_string(),
            state: blob.state.into(),
            label: blob.label,
            can_download: blob.can_download,
        }
    }
}

impl From<page::BlobStateKind> for BlobStateKind {
    fn from(state: page::BlobStateKind) -> Self {
        match state {
            page::BlobStateKind::NotDownloaded => Self::NotDownloaded,
            page::BlobStateKind::Requested => Self::Requested,
            page::BlobStateKind::Downloading => Self::Downloading,
            page::BlobStateKind::Paused => Self::Paused,
            page::BlobStateKind::Failed => Self::Failed,
            page::BlobStateKind::Available => Self::Available,
        }
    }
}

impl From<page::BlobTargetView> for BlobTargetView {
    fn from(target: page::BlobTargetView) -> Self {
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

impl From<page::ShellRunRow> for ShellRunView {
    fn from(run: page::ShellRunRow) -> Self {
        Self {
            key: run.key.0.to_string(),
            command: run.command,
            when_label: run.when_label,
            state: run.state.into(),
            state_label: run.state_label,
            by_label: run.by_label,
            tail: run.tail,
            tail_note: run.tail_note,
            output: run.output.map(Into::into),
            output_note: run.output_note,
            target: run.target.map(Into::into),
            expanded: run.expanded,
            whole: run.whole,
            whole_note: run.whole_note,
            discardable: run.discardable,
            can_stop: run.can_stop,
        }
    }
}

impl From<page::ShellRunKind> for ShellRunKind {
    fn from(kind: page::ShellRunKind) -> Self {
        match kind {
            page::ShellRunKind::Pending => Self::Pending,
            page::ShellRunKind::Refused => Self::Refused,
            page::ShellRunKind::Queued => Self::Queued,
            page::ShellRunKind::Running => Self::Running,
            page::ShellRunKind::Succeeded => Self::Succeeded,
            page::ShellRunKind::Failed => Self::Failed,
            page::ShellRunKind::Stopped => Self::Stopped,
            page::ShellRunKind::Skipped => Self::Skipped,
        }
    }
}

#[cfg(test)]
mod tests {
    use skywave_replica::CommandId;

    use super::*;

    #[test]
    fn keys_round_trip_and_bad_ones_are_errors() {
        let pending = ItemKey::Pending(CommandId::new());
        for key in [ItemKey::Logged(Seq(42)), pending] {
            assert_eq!(item(&key_string(key)), Ok(key));
        }
        for bad in ["", "s:", "s:x", "p:nope", "q:1", "42"] {
            assert!(item(bad).is_err(), "{bad}");
        }
        assert_eq!(
            steps_run(&key_view(page::RowKey::Steps(Seq(7)))),
            Ok(Seq(7))
        );
        for bad in ["g:", "g:x", "s:7"] {
            assert!(steps_run(bad).is_err(), "{bad}");
        }
    }
}

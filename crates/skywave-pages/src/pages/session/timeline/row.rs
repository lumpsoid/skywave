//! A timeline item as a [`TimelineRow`] on its own: what every list of rows
//! shares. The list orders the rows and sets what depends on a row's
//! neighbours. Every label is worded here, from present's sections and
//! formatters, as the TUI words it without its key hints.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::{DateTime, Utc};
use skywave_present::blob_actions::{
    BlobAction, BlobTarget, delete_confirmation, entry_target, pending_note,
};
use skywave_present::format::{
    IMPORTED_MARK, adopted_line, agent_setting_line, agent_version_line, answer_words, asked_by,
    bytes, change_state_label, compaction_line, context_moved_line, context_started_line,
    context_switched_line, decision_label, delivery_label, dollars, download_state, fail_reason,
    import_finished_line, moved_from_line, outgoing_label, pending_change_line,
    safety_approval_label, session_created_line, subagent_status, took_label, turn_time,
};
use skywave_present::markdown as md;
use skywave_present::sections::{
    ItemKey, LineStyle as PresentLineStyle, PREVIEW_LINES, Section, change_note, content_lines,
    delivery, line_style, more_note, sections, selectable, unseen_blob,
};
use skywave_present::text::{clean_line, clean_text};
use skywave_replica::attachment::attachment_path;
use skywave_replica::model::{AttachedImage, OutboxFile};
use skywave_replica::{
    Answer, ApprovalStatus, AttachmentRefusal, BlobId, BlobState, BlobView, BodyFormat, CallId,
    Decision, DeviceRef, Entry, FailReason, FullView, ImportedEntry, MessageImage, Outgoing,
    PendingChange, PendingSession, QUESTION_TOOL, RuleSuggestion, SafetyJudgment, Seq, SessionId,
    TimelineItem, ToolKind, ToolOutcome, ToolView, read_head,
};

use super::model::{
    BlobFacts, BlobStateKind, BlobTargetView, LineStyle, MarkdownAlign, MarkdownBlock,
    MarkdownCell, MarkdownKind, MarkdownRow, MarkdownSpan, OutgoingState, OutgoingView, RowFile,
    RowImage, RowKey, RowKind, RowOffers, SafetyFeedbackFacts, SafetyJudgmentView, SectionFormat,
    SectionLine, SectionView, TakeBack, TimelineRow, ToolFacts, ToolKindView, ToolState,
};

/// Most of a blob an expanded section shows.
pub(super) const SHOW_BYTES: u64 = 64 * 1024;
/// Most lines of a blob an expanded section shows.
pub(super) const SHOW_LINES: usize = 400;

/// What expanded sections showed of downloaded blobs, by blob, so a file
/// is read once and not on every snapshot. A downloaded blob's file does
/// not change.
#[derive(Debug, Default)]
pub(super) struct BlobHeads {
    read: HashMap<BlobId, Result<Head, String>>,
}

/// The head of a blob's file, as an expanded section shows it.
#[derive(Debug, Clone)]
struct Head {
    lines: Vec<String>,
    /// More lines, or more bytes, than shown.
    cut: Option<String>,
}

impl BlobHeads {
    fn get(&mut self, id: BlobId, path: &Path) -> Result<Head, String> {
        self.read.entry(id).or_insert_with(|| read(path)).clone()
    }
}

/// Each shell call's rule candidates, by call, so its command is parsed once
/// and not on every snapshot: rows are mapped on every publish, and parsing
/// spawns a thread.
#[derive(Debug, Default)]
pub(super) struct RuleCandidates {
    by_call: HashMap<CallId, Vec<Vec<String>>>,
}

impl RuleCandidates {
    /// The literal words of each simple command in `command`, the shell
    /// command of call `call`.
    fn get(&mut self, call: CallId, command: &str) -> Vec<Vec<String>> {
        self.by_call
            .entry(call)
            .or_insert_with(|| skywave_safety::simple_commands(command))
            .clone()
    }
}

fn read(path: &Path) -> Result<Head, String> {
    let (text, size) = read_head(path, SHOW_BYTES)
        .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    Ok(shown_head(&text, size))
}

/// What an expanded section shows of whole content kept inline: the same
/// head and cut as a downloaded blob's.
fn inline_head(whole: &str) -> Head {
    let mut end = whole.len().min(SHOW_BYTES as usize);
    while !whole.is_char_boundary(end) {
        end -= 1;
    }
    shown_head(&whole[..end], whole.len() as u64)
}

/// The head shown of `text`, the first bytes of content `size` long.
fn shown_head(text: &str, size: u64) -> Head {
    let all = content_lines(text);
    let cut = (all.len() > SHOW_LINES || size > SHOW_BYTES).then(|| {
        let shown = if all.len() > SHOW_LINES {
            format!("{SHOW_LINES} lines")
        } else {
            bytes(SHOW_BYTES)
        };
        format!("cut short: {shown} of {} shown", bytes(size))
    });
    Head {
        lines: all.into_iter().take(SHOW_LINES).map(clean_line).collect(),
        cut,
    }
}

/// Whether `item` is expanded: its seq is in `expanded`.
pub(super) fn is_expanded(item: &TimelineItem, expanded: &HashSet<Seq>) -> bool {
    matches!(ItemKey::of(item), ItemKey::Logged(seq) if expanded.contains(&seq))
}

/// When `item` was logged, for its time label; `None` for one on its way.
/// Imported history goes by when the agent recorded it.
pub(super) fn logged_at(item: &TimelineItem) -> Option<DateTime<Utc>> {
    match item {
        TimelineItem::Logged {
            entry: Entry::Imported { at, .. },
            ..
        }
        | TimelineItem::Logged { at, .. } => Some(*at),
        TimelineItem::Pending { .. } | TimelineItem::Change { .. } => None,
    }
}

/// A creating session's first row: how its create stands. Its key is
/// fixed: the session has no logged items yet, so no other key can clash.
pub(super) fn creating_row(pending: &PendingSession) -> TimelineRow {
    let workdir = clean_line(&pending.workdir);
    let text = match pending.outgoing {
        Outgoing::Queued | Outgoing::Sending => format!("Creating session · {workdir}"),
        Outgoing::Accepted(_) => format!("Created, syncing… · {workdir}"),
        Outgoing::Failed(reason) => format!("Session not created · {}", fail_reason(reason)),
    };
    TimelineRow {
        key: RowKey::Creating,
        kind: RowKind::Creating,
        author: None,
        own: false,
        text,
        markdown: Vec::new(),
        readable: false,
        reader_section: None,
        mark: None,
        time_label: None,
        at_ms: None,
        turn_start: false,
        unread_rule: false,
        selectable: false,
        expandable: false,
        expanded: false,
        outgoing: Some(outgoing_view(&pending.outgoing)),
        delivery_label: None,
        offers: RowOffers {
            take_back: pending
                .discardable
                .then_some(TakeBack::Dismiss(pending.command_id)),
            recreate: matches!(pending.outgoing, Outgoing::Failed(_)),
            ..RowOffers::default()
        },
        command_id: Some(pending.command_id),
        tool: None,
        sections: Vec::new(),
        blob_target: None,
        images: Vec::new(),
        files: Vec::new(),
        can_resend_replacing: false,
        steps_label: None,
        steps_state: None,
    }
}

/// One item of `session`, `expanded` or not, without the facts that
/// depend on its neighbours (time label, separators): the list that
/// places it sets those.
pub(super) fn row(
    item: &TimelineItem,
    session: SessionId,
    expanded: bool,
    heads: &mut BlobHeads,
    candidates: &mut RuleCandidates,
    data_dir: &Path,
) -> TimelineRow {
    let key = ItemKey::of(item);
    let mut row = TimelineRow {
        key: RowKey::Item(key),
        kind: RowKind::PendingMessage,
        author: None,
        own: false,
        text: String::new(),
        markdown: Vec::new(),
        readable: false,
        reader_section: None,
        mark: None,
        time_label: None,
        at_ms: None,
        turn_start: false,
        unread_rule: false,
        selectable: selectable(item).is_some(),
        expandable: false,
        expanded: false,
        outgoing: None,
        delivery_label: delivery(item).map(|(o, d)| delivery_label(&d, &o)),
        offers: RowOffers::default(),
        command_id: None,
        tool: None,
        sections: Vec::new(),
        blob_target: None,
        images: Vec::new(),
        files: Vec::new(),
        can_resend_replacing: false,
        steps_label: None,
        steps_state: None,
    };
    let (at, entry) = match item {
        TimelineItem::Pending {
            command_id,
            text,
            images,
            files,
            outgoing,
            discardable,
            ..
        } => {
            row.command_id = Some(*command_id);
            row.author = Some("you".to_owned());
            row.own = true;
            row.text = clean_text(text);
            row.outgoing = Some(outgoing_view(outgoing));
            row.offers = RowOffers {
                copy: row.selectable,
                snippet: true,
                take_back: discardable.then_some(TakeBack::Message(*command_id)),
                ..RowOffers::default()
            };
            row.images = images
                .iter()
                .map(|image| pending_image(image, data_dir))
                .collect();
            row.files = files.iter().map(pending_file).collect();
            row.can_resend_replacing = matches!(
                outgoing,
                Outgoing::Failed(FailReason::AttachmentRefused(AttachmentRefusal::FileExists))
            ) && files.iter().any(|file| file.existing.is_some());
            return row;
        }
        TimelineItem::Logged {
            entry: entry @ Entry::Imported { at, .. },
            ..
        }
        | TimelineItem::Logged { at, entry, .. } => (at, entry),
        TimelineItem::Change {
            command_id,
            change,
            outgoing,
            discardable,
        } => {
            let kind = match change {
                PendingChange::NewContext { .. } | PendingChange::SwitchContext { .. } => {
                    RowKind::ContextDivider
                }
                PendingChange::Setting(_) => RowKind::AgentSetting,
            };
            set(&mut row, kind, clean_line(&pending_change_line(change)));
            row.own = true;
            row.command_id = Some(*command_id);
            // Selectable once it can be dismissed, but with nothing to copy.
            row.offers.take_back = discardable.then_some(TakeBack::Dismiss(*command_id));
            row.outgoing = Some(match outgoing {
                Some(outgoing) => outgoing_view(outgoing),
                None => OutgoingView {
                    state: OutgoingState::Sending,
                    label: change_state_label(None),
                },
            });
            return row;
        }
    };
    row.at_ms = Some(at.timestamp_millis());
    match entry {
        Entry::UserMessage {
            text,
            images,
            from,
            outgoing,
            ..
        } => {
            set(&mut row, RowKind::UserMessage, clean_text(text));
            row.own = from.me;
            row.author = Some(if from.me {
                "you".to_owned()
            } else {
                clean_line(&from.label())
            });
            row.outgoing = outgoing.as_ref().map(outgoing_view);
            row.images = images.iter().map(logged_image).collect();
        }
        Entry::AgentMessage { text, .. } => {
            set(&mut row, RowKind::AgentMessage, clean_text(text));
            let blocks = md::blocks(text);
            row.readable = md::readable(text, &blocks);
            row.markdown = markdown_blocks(blocks);
            row.author = Some("agent".to_owned());
        }
        Entry::AgentErrored { message } => {
            set(&mut row, RowKind::AgentError, clean_text(message));
            row.author = Some("agent error".to_owned());
        }
        Entry::AgentVersionUnconfirmed { version, confirmed } => set(
            &mut row,
            RowKind::AgentVersion,
            clean_line(&agent_version_line(version, confirmed)),
        ),
        Entry::Interrupted => set(
            &mut row,
            RowKind::Interrupted,
            "interrupted · the agent stopped its turn".to_owned(),
        ),
        Entry::Stopped => set(
            &mut row,
            RowKind::Stopped,
            "stopped · the agent was shut down, a message restarts it".to_owned(),
        ),
        Entry::Compaction(outcome) => set(
            &mut row,
            RowKind::ContextDivider,
            clean_line(&compaction_line(outcome)),
        ),
        Entry::ContextStarted { name, by } => set(
            &mut row,
            RowKind::ContextDivider,
            clean_line(&context_started_line(name, by)),
        ),
        Entry::ContextSwitched { name, by } => set(
            &mut row,
            RowKind::ContextDivider,
            clean_line(&context_switched_line(name, by)),
        ),
        Entry::ContextMoved { name, to, by } => set(
            &mut row,
            RowKind::ContextDivider,
            clean_line(&context_moved_line(name, to, by)),
        ),
        Entry::MovedFrom { from, name } => set(
            &mut row,
            RowKind::ContextDivider,
            clean_line(&moved_from_line(name, from)),
        ),
        Entry::Adopted { conversation } => set(
            &mut row,
            RowKind::ContextDivider,
            clean_line(&adopted_line(conversation)),
        ),
        Entry::Created { workdir } => set(
            &mut row,
            RowKind::Created,
            clean_line(&session_created_line(workdir)),
        ),
        Entry::Imported { entry: item, .. } => {
            row.mark = Some(IMPORTED_MARK.to_owned());
            match item {
                ImportedEntry::UserMessage { text, .. } => {
                    set(&mut row, RowKind::ImportedUserMessage, clean_text(text));
                    row.author = Some("you".to_owned());
                }
                ImportedEntry::AgentMessage { text, .. } => {
                    set(&mut row, RowKind::ImportedAgentMessage, clean_text(text));
                    let blocks = md::blocks(text);
                    row.readable = md::readable(text, &blocks);
                    row.markdown = markdown_blocks(blocks);
                    row.author = Some("agent".to_owned());
                }
                ImportedEntry::Tool(view) => {
                    row.kind = RowKind::ImportedTool;
                    row.tool = Some(tool_facts(view, candidates, expanded, entry));
                }
                ImportedEntry::ToolResult { .. } => {
                    row.kind = RowKind::ImportedTool;
                    row.tool = Some(plain_facts("result", "", expanded, entry));
                }
            }
        }
        Entry::ImportFinished { outcome } => set(
            &mut row,
            RowKind::ContextDivider,
            clean_line(&import_finished_line(outcome)),
        ),
        Entry::Renamed { name, by } => set(
            &mut row,
            RowKind::Renamed,
            match name {
                Some(name) => format!("renamed to “{}” by {}", clean_line(name), who(by)),
                None => format!("default title restored by {}", who(by)),
            },
        ),
        Entry::Archived { archived, by } => set(
            &mut row,
            RowKind::Archived,
            if *archived {
                format!("archived by {}", who(by))
            } else {
                format!("brought back from the archive by {}", who(by))
            },
        ),
        Entry::WorktreeRemoved { by } => set(
            &mut row,
            RowKind::Archived,
            format!("worktree removed by {}", who(by)),
        ),
        Entry::FileWritten {
            path, replaced, by, ..
        } => set(
            &mut row,
            RowKind::Archived,
            format!(
                "{} {} by {}",
                clean_line(path),
                if *replaced { "replaced" } else { "written" },
                who(by)
            ),
        ),
        Entry::AgentSetting {
            setting,
            by,
            refused,
        } => {
            let mut text = agent_setting_line(setting, refused.as_deref());
            if let Some(by) = asked_by(by.as_ref()) {
                text = format!("{text} {by}");
            }
            let kind = match refused {
                Some(_) => RowKind::SettingRefused,
                None => RowKind::AgentSetting,
            };
            set(&mut row, kind, clean_line(&text));
        }
        Entry::TurnUsage(usage) => {
            let mut text = "turn".to_owned();
            if let Some(ms) = usage.duration_ms {
                text.push_str(&format!(" · {}", turn_time(ms)));
            }
            if let Some(cost) = usage.cost_usd {
                text.push_str(&format!(" · {}", dollars(cost)));
            }
            set(&mut row, RowKind::TurnUsage, text);
        }
        Entry::Tool(view) => {
            row.kind = RowKind::Tool;
            row.tool = Some(tool_facts(view, candidates, expanded, entry));
        }
        Entry::ToolCall { name, summary, .. } => {
            row.kind = RowKind::ToolCall;
            row.tool = Some(plain_facts(name, summary, expanded, entry));
        }
        Entry::ToolResult { .. } => {
            row.kind = RowKind::ToolResult;
            row.tool = Some(plain_facts("result", "", expanded, entry));
        }
        Entry::Approval {
            tool,
            summary,
            status,
            answer,
            ..
        } => {
            row.kind = RowKind::Approval;
            let (state, mut label) = approval_state(status);
            if tool == QUESTION_TOOL && *status == ApprovalStatus::Pending {
                label = "needs an answer".to_owned();
            }
            if let Some(note) = unapplied(status, answer.as_ref()) {
                label = format!("{label} · {note}");
            }
            row.tool = Some(ToolFacts {
                state,
                state_label: label,
                ..plain_facts(tool, summary, expanded, entry)
            });
        }
    }
    let all = sections(entry);
    row.expandable = !all.is_empty();
    row.expanded = expanded && row.expandable;
    row.sections = all
        .iter()
        .filter(|s| row.expanded || !s.hidden)
        .filter_map(|s| section_view(s, row.expanded, heads))
        .collect();
    row.reader_section = row
        .sections
        .iter()
        .position(|section| !section.markdown.is_empty())
        .filter(|_| row.readable)
        .and_then(|at| u32::try_from(at).ok());
    row.blob_target = entry_target(entry, session).as_ref().map(target_view);
    row.offers = RowOffers {
        copy: row.selectable,
        copy_call: row.selectable && row.tool.is_some(),
        snippet: row.kind == RowKind::UserMessage,
        ..RowOffers::default()
    };
    row
}

fn set(row: &mut TimelineRow, kind: RowKind, text: String) {
    row.kind = kind;
    row.text = text;
}

/// A queued message's image: its own file, on this device.
fn pending_image(image: &AttachedImage, data_dir: &Path) -> RowImage {
    RowImage {
        blob_id: None,
        path: Some(attachment_path(data_dir, image.sha256)),
        label: bytes(image.size),
        can_download: false,
    }
}

/// A queued message's non-image file: its name and size, and whether the
/// sender found another file at that name.
fn pending_file(file: &OutboxFile) -> RowFile {
    RowFile {
        name: file.file.name.clone(),
        size_label: bytes(file.file.size),
        found: file.existing.is_some(),
    }
}

/// A logged message's image as its content stands. An image is a blob or
/// deleted; inline or lost content is not expected for one, and reads as
/// unavailable.
fn logged_image(image: &MessageImage) -> RowImage {
    match &image.content {
        FullView::Blob(blob) => {
            let facts = blob_facts(blob);
            RowImage {
                blob_id: Some(facts.blob_id),
                path: match &blob.state {
                    BlobState::Available { path } => Some(path.clone()),
                    BlobState::NotDownloaded { .. }
                    | BlobState::Requested { .. }
                    | BlobState::Downloading { .. }
                    | BlobState::Failed { .. } => None,
                },
                label: facts.label,
                can_download: facts.can_download,
            }
        }
        FullView::Deleted { .. } => RowImage {
            blob_id: None,
            path: None,
            label: "image deleted".to_owned(),
            can_download: false,
        },
        FullView::Inline(_) | FullView::Lost => RowImage {
            blob_id: None,
            path: None,
            label: "image unavailable".to_owned(),
            can_download: false,
        },
    }
}

/// A grouped call's head line.
fn tool_facts(
    view: &ToolView,
    candidates: &mut RuleCandidates,
    expanded: bool,
    entry: &Entry,
) -> ToolFacts {
    let (state, mut label) = tool_state(view);
    if let Some(note) = view
        .approval
        .as_ref()
        .and_then(|a| unapplied(&a.status, a.answer.as_ref()))
    {
        label = format!("{label} · {note}");
    }
    let feedback = view.safety_feedback.as_ref().map(|f| SafetyFeedbackFacts {
        call: view.call,
        judgment: safety_judgment_view(f.judgment),
    });
    if let Some(facts) = &feedback
        && let Some(sent) = view.safety_feedback.as_ref().and_then(|f| f.sent.as_ref())
    {
        label = format!("{label} · feedback: {}", feedback_words(facts.judgment));
        if let Some(outgoing) = &sent.outgoing {
            label = format!("{label} · {}", outgoing_label(outgoing));
        }
    }
    let (state, status) = match subagent_state(view) {
        Some((state, status)) => (state, Some(status)),
        None => (state, None),
    };
    let rule_candidates = match &view.shell {
        Some(command) => candidates.get(view.call, command),
        None => Vec::new(),
    };
    ToolFacts {
        kind: tool_kind(view.kind),
        name: clean_line(&view.name),
        title: clean_line(&view.title),
        detail: view.detail.as_deref().map(clean_line),
        state,
        state_label: label,
        aside: (!expanded).then(|| unseen_blob(entry)).flatten(),
        opens: view.subagent.as_ref().map(|_| view.call),
        status,
        feedback,
        rule_candidates,
    }
}

/// The safety check's judgment as the head sends it.
fn safety_judgment_view(judgment: SafetyJudgment) -> SafetyJudgmentView {
    match judgment {
        SafetyJudgment::ShouldApprove => SafetyJudgmentView::ShouldApprove,
        SafetyJudgment::ShouldAsk => SafetyJudgmentView::ShouldAsk,
    }
}

/// The words a sent feedback's row says it sent.
fn feedback_words(judgment: SafetyJudgmentView) -> &'static str {
    match judgment {
        SafetyJudgmentView::ShouldApprove => "should have been approved",
        SafetyJudgmentView::ShouldAsk => "should have asked",
    }
}

/// How the subagent a call starts stands, where that says more than the
/// call: its own state, not the launch's, as a background subagent's call
/// is done long before it ends. Not while its approval is pending or the
/// call failed: those the call says.
fn subagent_state(view: &ToolView) -> Option<(ToolState, String)> {
    let status = view.subagent.as_ref()?;
    let pending = matches!(
        view.approval.as_ref().map(|a| &a.status),
        Some(ApprovalStatus::Pending)
    );
    let shows = matches!(
        view.outcome,
        ToolOutcome::Running { .. }
            | ToolOutcome::Done {
                is_error: false,
                ..
            }
    );
    (shows && !pending).then(|| {
        let state = if status.live {
            ToolState::Running
        } else {
            ToolState::Done
        };
        (state, clean_line(&subagent_status(status)))
    })
}

/// A legacy call or result: its name and the first line of its summary.
fn plain_facts(name: &str, summary: &str, expanded: bool, entry: &Entry) -> ToolFacts {
    ToolFacts {
        kind: ToolKindView::Other,
        name: clean_line(name),
        title: clean_line(summary),
        detail: None,
        state: ToolState::Plain,
        state_label: String::new(),
        aside: (!expanded).then(|| unseen_blob(entry)).flatten(),
        opens: None,
        status: None,
        feedback: None,
        rule_candidates: Vec::new(),
    }
}

pub(super) fn tool_kind(kind: ToolKind) -> ToolKindView {
    match kind {
        ToolKind::FileWrite => ToolKindView::FileWrite,
        ToolKind::FileEdit => ToolKindView::FileEdit,
        ToolKind::FileRead => ToolKindView::FileRead,
        ToolKind::Shell => ToolKindView::Shell,
        ToolKind::Search => ToolKindView::Search,
        ToolKind::Fetch => ToolKindView::Fetch,
        ToolKind::Subagent => ToolKindView::Subagent,
        ToolKind::Other => ToolKindView::Other,
    }
}

/// How a grouped call stands. A denial or cancellation is said once, by
/// the outcome.
fn tool_state(view: &ToolView) -> (ToolState, String) {
    let approval = view.approval.as_ref().map(|a| &a.status);
    let answered = match approval {
        Some(ApprovalStatus::Resolved { decision, by, rule }) => {
            Some(resolved_label(*decision, by, rule.as_ref()))
        }
        Some(ApprovalStatus::Answered { by }) => Some(format!("answered {}", where_(by))),
        Some(ApprovalStatus::Cancelled { .. }) => Some("approval cancelled".to_owned()),
        Some(ApprovalStatus::Pending) | None => None,
    };
    // Skywave's own check approved it, when no human did: the same words'
    // place as a human's answer, and a human's answer wins if both are set.
    let answered = answered.or_else(|| {
        view.safety_check
            .as_deref()
            .map(|reason| safety_approval_label(&clean_line(reason)))
    });
    let asks = view.approval.as_ref().is_some_and(|a| a.question);
    match &view.outcome {
        ToolOutcome::Running { .. } if approval == Some(&ApprovalStatus::Pending) => {
            let words = if asks {
                "needs an answer"
            } else {
                "needs approval"
            };
            (ToolState::NeedsApproval, words.to_owned())
        }
        ToolOutcome::Running { since } => {
            // No running count: how long is read off the clock.
            let parts: Vec<String> = answered
                .into_iter()
                .chain([format!("running since {}", since.format("%H:%M:%S"))])
                .collect();
            (ToolState::Running, parts.join(" · "))
        }
        ToolOutcome::Done {
            is_error,
            status,
            took,
            ..
        } => {
            let status = status
                .clone()
                .or_else(|| is_error.then(|| "error".to_owned()));
            let parts: Vec<String> = status
                .into_iter()
                .chain(answered)
                .chain([took_label(*took)])
                .collect();
            let state = if *is_error {
                ToolState::Failed
            } else {
                ToolState::Done
            };
            (state, parts.join(" · "))
        }
        ToolOutcome::Denied { by } => (
            ToolState::Denied,
            format!("{} {}", decision_label(Decision::Deny), where_(by)),
        ),
        ToolOutcome::Cancelled { reason } => (
            ToolState::Cancelled,
            format!("cancelled: {}", clean_line(reason)),
        ),
        ToolOutcome::NoResult => {
            let parts: Vec<String> = answered
                .into_iter()
                .chain(["no result".to_owned()])
                .collect();
            (ToolState::NoResult, parts.join(" · "))
        }
    }
}

/// A standalone approval's state.
fn approval_state(status: &ApprovalStatus) -> (ToolState, String) {
    match status {
        ApprovalStatus::Pending => (ToolState::NeedsApproval, "needs approval".to_owned()),
        ApprovalStatus::Resolved { decision, by, rule } => (
            match decision {
                Decision::Approve => ToolState::Done,
                Decision::Deny => ToolState::Denied,
            },
            resolved_label(*decision, by, rule.as_ref()),
        ),
        ApprovalStatus::Answered { by } => (ToolState::Done, format!("answered {}", where_(by))),
        ApprovalStatus::Cancelled { reason } => (
            ToolState::Cancelled,
            format!("cancelled: {}", clean_line(reason)),
        ),
    }
}

/// This device's answer to a settled approval, when it did not apply:
/// `you approved · not applied: the approval was cancelled first`.
fn unapplied(status: &ApprovalStatus, answer: Option<&Answer>) -> Option<String> {
    let answer = answer?;
    match (status, answer.outgoing) {
        (
            ApprovalStatus::Resolved { .. }
            | ApprovalStatus::Answered { .. }
            | ApprovalStatus::Cancelled { .. },
            Outgoing::Failed(reason),
        ) => Some(format!(
            "you {} · not applied: {}",
            answer_words(answer.decision, answer.rule.as_ref()),
            fail_reason(reason)
        )),
        (_, Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_))
        | (ApprovalStatus::Pending, Outgoing::Failed(_)) => None,
    }
}

/// `approved always on <device> · <rule>`.
fn resolved_label(decision: Decision, by: &DeviceRef, rule: Option<&RuleSuggestion>) -> String {
    let words = answer_words(decision, rule);
    let rule = rule.map_or_else(String::new, |rule| {
        format!(" · {}", clean_line(&rule.label))
    });
    format!("{words} {}{rule}", where_(by))
}

/// Who answered: `here`, or `on <device>`.
fn where_(by: &DeviceRef) -> String {
    if by.me {
        "here".to_owned()
    } else {
        format!("on {}", clean_line(&by.label()))
    }
}

/// Who did something: `you`, or the other device.
fn who(by: &DeviceRef) -> String {
    if by.me {
        "you".to_owned()
    } else {
        clean_line(&by.label())
    }
}

pub(super) fn outgoing_view(outgoing: &Outgoing) -> OutgoingView {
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

/// One section as shown: collapsed, its preview's head and what more
/// there is; expanded, all of it (the blob's head once here). `None` for
/// a collapsed section with nothing to show.
fn section_view(section: &Section, expanded: bool, heads: &mut BlobHeads) -> Option<SectionView> {
    let preview = content_lines(section.text);
    let mut note = None;
    let mut cut_short = false;
    let lines: Vec<String> = if expanded {
        match section.blob().map(|blob| (blob.id, &blob.state)) {
            Some((id, BlobState::Available { path })) => match heads.get(id, path) {
                Ok(head) => {
                    cut_short = head.cut.is_some();
                    note = head.cut;
                    head.lines
                }
                Err(err) => {
                    note = Some(err);
                    preview.into_iter().map(clean_line).collect()
                }
            },
            // Where its download stands is the blob's label.
            Some(_) => preview.into_iter().map(clean_line).collect(),
            None => match section.inline() {
                Some(whole) => {
                    let head = inline_head(whole);
                    cut_short = head.cut.is_some();
                    note = head.cut;
                    head.lines
                }
                None => {
                    note = section.note().map(Cow::into_owned);
                    preview.into_iter().map(clean_line).collect()
                }
            },
        }
    } else {
        if preview.is_empty() && !section.message {
            // Nothing worth a line, e.g. a write's output beside its status.
            // A long message's whole still says where it stands, under the
            // head the message shows.
            return None;
        }
        let shown: Vec<String> = preview
            .iter()
            .take(PREVIEW_LINES)
            .map(|l| clean_line(l))
            .collect();
        note = match (
            more_note(section, preview.len(), shown.len()),
            section.note(),
        ) {
            (Some(more), Some(lost)) => Some(format!("{more} · {lost}")),
            (None, Some(lost)) => Some(format!("… {lost}")),
            (more, None) => more,
        };
        shown
    };
    let whole = (expanded && section.message).then(|| markdown(&lines.join("\n")));
    let mut view = view_of(section, lines, note, cut_short);
    view.markdown = whole.unwrap_or_default();
    Some(view)
}

/// How a section's lines read, for Dart.
pub(super) fn format_view(format: BodyFormat) -> SectionFormat {
    match format {
        BodyFormat::Text => SectionFormat::Text,
        BodyFormat::Diff => SectionFormat::Diff,
    }
}

/// A line's colour, for Dart.
pub(super) fn line_style_view(style: PresentLineStyle) -> LineStyle {
    match style {
        PresentLineStyle::Plain => LineStyle::Plain,
        PresentLineStyle::Added => LineStyle::Added,
        PresentLineStyle::Removed => LineStyle::Removed,
        PresentLineStyle::FileHeader => LineStyle::FileHeader,
        PresentLineStyle::Hunk => LineStyle::Hunk,
        PresentLineStyle::Error => LineStyle::Error,
    }
}

fn view_of(
    section: &Section,
    lines: Vec<String>,
    note: Option<String>,
    cut_short: bool,
) -> SectionView {
    SectionView {
        format: format_view(section.format),
        numbered: section.numbered,
        first_line: 1,
        input: section.input,
        label: section.label().map(str::to_owned),
        lines: lines
            .into_iter()
            .map(|text| SectionLine {
                style: line_style_view(line_style(section, &text)),
                text,
            })
            .collect(),
        markdown: Vec::new(),
        note,
        blob: section.blob().map(blob_facts),
        cut_short,
    }
}

/// An agent message's `text` as the GUI's markdown blocks.
fn markdown(text: &str) -> Vec<MarkdownBlock> {
    markdown_blocks(md::blocks(text))
}

/// `blocks`, parsed from a message, as the GUI's markdown blocks.
fn markdown_blocks(blocks: Vec<md::Block>) -> Vec<MarkdownBlock> {
    let spans = |spans: Vec<md::Span>| spans.into_iter().map(span).collect();
    blocks
        .into_iter()
        .map(|block| MarkdownBlock {
            kind: match block.kind {
                md::BlockKind::Paragraph(s) => MarkdownKind::Paragraph { spans: spans(s) },
                md::BlockKind::Heading { level, spans: s } => MarkdownKind::Heading {
                    level,
                    spans: spans(s),
                },
                md::BlockKind::Code { lang, text } => MarkdownKind::Code { lang, text },
                md::BlockKind::Rule => MarkdownKind::Rule,
                md::BlockKind::Table { align, head, rows } => {
                    let cells = |cells: Vec<Vec<md::Span>>| {
                        cells
                            .into_iter()
                            .map(|s| MarkdownCell { spans: spans(s) })
                            .collect()
                    };
                    MarkdownKind::Table {
                        align: align
                            .into_iter()
                            .map(|a| match a {
                                md::Align::Left => MarkdownAlign::Left,
                                md::Align::Center => MarkdownAlign::Center,
                                md::Align::Right => MarkdownAlign::Right,
                            })
                            .collect(),
                        head: cells(head),
                        rows: rows
                            .into_iter()
                            .map(|row| MarkdownRow { cells: cells(row) })
                            .collect(),
                    }
                }
            },
            depth: block.depth,
            quote: block.quote,
            marker: block.marker,
        })
        .collect()
}

fn span(span: md::Span) -> MarkdownSpan {
    MarkdownSpan {
        text: span.text,
        bold: span.style.bold,
        italic: span.style.italic,
        code: span.style.code,
        strike: span.style.strike,
        link: span.link,
    }
}

/// A section's blob with where its download stands ([`download_state`]):
/// `not downloaded · 4.0 KiB`, `downloading · 1.0 KiB of 4.0 KiB (25%)`.
pub(in crate::pages::session) fn blob_facts(blob: &BlobView) -> BlobFacts {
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
        blob_id: blob.id,
        state,
        label,
        can_download: can_download(&blob.state),
    }
}

/// A download would fetch a blob in `state`: not downloaded, or failed.
pub(in crate::pages::session) fn can_download(state: &BlobState) -> bool {
    matches!(
        state,
        BlobState::NotDownloaded { .. } | BlobState::Failed { .. }
    )
}

/// `target` as a row offers it.
pub(in crate::pages::session) fn target_view(target: &BlobTarget) -> BlobTargetView {
    let offered = |action| target.offers.contains(&action);
    BlobTargetView {
        blob_id: target.blob,
        can_crop: offered(BlobAction::Crop),
        delete_question: offered(BlobAction::Delete).then(|| delete_confirmation(target.holds)),
        pending_note: target.pending.as_ref().map(pending_note),
        discard_id: target.pending.filter(|p| p.discardable).map(|p| p.command),
        title: clean_line(&target.title),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(in crate::pages::session) mod tests {
    use chrono::{TimeZone, Utc};
    use skywave_present::sections::CONTENT_LOST;
    use skywave_replica::model::AttachedFile;
    use skywave_replica::{
        AgentSetting, CommandId, ContentHash, ContextId, DeviceId, FullView, ImageType, Pause,
        PermissionMode, SessionId,
    };

    use skywave_replica::SessionTimelineView;

    use super::*;

    pub(in crate::pages::session) fn session(timeline: Vec<TimelineItem>) -> SessionTimelineView {
        SessionTimelineView {
            timeline,
            creating: None,
            unread_from: None,
        }
    }

    pub(in crate::pages::session) fn agent(seq: u64, minute: u32, text: &str) -> TimelineItem {
        TimelineItem::Logged {
            parent: None,
            seq: Seq(seq),
            at: Utc.with_ymd_and_hms(2026, 10, 31, 12, minute, 0).unwrap(),
            context: ContextId::new(),
            entry: Entry::AgentMessage {
                text: text.into(),
                full: None,
            },
        }
    }

    fn pending(id: CommandId, text: &str) -> TimelineItem {
        TimelineItem::Pending {
            command_id: id,
            context: ContextId::new(),
            text: text.into(),
            images: Vec::new(),
            files: Vec::new(),
            outgoing: Outgoing::Queued,
            discardable: true,
            delivery: None,
        }
    }

    pub(in crate::pages::session) fn logged_message(
        seq: u64,
        id: CommandId,
        text: &str,
    ) -> TimelineItem {
        TimelineItem::Logged {
            parent: None,
            seq: Seq(seq),
            at: Utc.with_ymd_and_hms(2026, 10, 31, 12, 5, 0).unwrap(),
            context: ContextId::new(),
            entry: Entry::UserMessage {
                command_id: id,
                text: text.into(),
                images: Vec::new(),
                from: DeviceRef {
                    id: DeviceId::new(),
                    name: None,
                    me: true,
                },
                outgoing: Some(Outgoing::Accepted(Seq(seq))),
                delivery: None,
            },
        }
    }

    /// Each item of `view`'s timeline as its row on its own, in order,
    /// with no list's placement.
    fn rows(
        view: &SessionTimelineView,
        expanded: &HashSet<Seq>,
        heads: &mut BlobHeads,
        candidates: &mut RuleCandidates,
        data_dir: &Path,
    ) -> Vec<TimelineRow> {
        let session = SessionId::new();
        view.timeline
            .iter()
            .map(|item| {
                let open = is_expanded(item, expanded);
                row(item, session, open, heads, candidates, data_dir)
            })
            .collect()
    }

    fn rows_of(timeline: Vec<TimelineItem>) -> Vec<TimelineRow> {
        rows(
            &session(timeline),
            &HashSet::new(),
            &mut BlobHeads::default(),
            &mut RuleCandidates::default(),
            Path::new("/data"),
        )
    }

    #[test]
    fn a_pending_message_carries_the_command_id_discard_takes() {
        let id = CommandId::new();
        let pending = rows_of(vec![pending(id, "hi")]);
        assert_eq!(pending[0].command_id, Some(id));
        assert_eq!(pending[0].offers.take_back, Some(TakeBack::Message(id)));
        let logged = rows_of(vec![logged_message(2, id, "hi")]);
        assert_eq!(logged[0].command_id, None);
        // Logged, it can no longer be taken back; it still copies and saves.
        let offers = RowOffers {
            copy: true,
            snippet: true,
            ..RowOffers::default()
        };
        assert_eq!(logged[0].offers, offers);
    }

    #[test]
    fn a_setting_change_is_a_note_and_a_refusal_a_warning() {
        let logged = |seq, setting, by, refused: Option<&str>| TimelineItem::Logged {
            parent: None,
            seq: Seq(seq),
            at: Utc.with_ymd_and_hms(2026, 10, 31, 12, 0, 0).unwrap(),
            context: ContextId::new(),
            entry: Entry::AgentSetting {
                setting,
                by,
                refused: refused.map(str::to_owned),
            },
        };
        let laptop = DeviceRef {
            id: DeviceId::new(),
            name: Some("laptop".into()),
            me: false,
        };
        let rows = rows_of(vec![
            logged(1, AgentSetting::Mode(PermissionMode::Plan), None, None),
            logged(
                2,
                AgentSetting::Model("big".into()),
                Some(laptop),
                Some("no model named"),
            ),
        ]);
        let got: Vec<_> = rows.iter().map(|r| (r.kind, r.text.as_str())).collect();
        assert_eq!(
            got,
            [
                (RowKind::AgentSetting, "mode → plan"),
                (
                    RowKind::SettingRefused,
                    "model big refused: no model named by laptop"
                ),
            ]
        );
    }

    #[test]
    fn a_switch_on_its_way_is_its_divider_or_setting_row_with_a_state() {
        let (clear, mode) = (CommandId::new(), CommandId::new());
        let rows = rows_of(vec![
            TimelineItem::Change {
                command_id: clear,
                change: PendingChange::NewContext {
                    name: "velvet walrus".into(),
                },
                outgoing: Some(Outgoing::Sending),
                discardable: false,
            },
            TimelineItem::Change {
                command_id: mode,
                change: PendingChange::Setting(AgentSetting::Mode(PermissionMode::Plan)),
                outgoing: None,
                discardable: false,
            },
        ]);
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.key,
                    r.kind,
                    r.text.as_str(),
                    r.outgoing.as_ref().map(|o| (o.state, o.label.as_str())),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    RowKey::Item(ItemKey::Pending(clear)),
                    RowKind::ContextDivider,
                    "New context · velvet walrus",
                    Some((OutgoingState::Sending, "sending")),
                ),
                (
                    RowKey::Item(ItemKey::Pending(mode)),
                    RowKind::AgentSetting,
                    "mode → plan",
                    Some((OutgoingState::Sending, "waiting for the agent")),
                ),
            ]
        );
        for (row, id) in rows.iter().zip([clear, mode]) {
            assert!(row.own, "{:?}", row.key);
            assert_eq!(row.offers, RowOffers::default(), "{:?}", row.key);
            assert_eq!(row.command_id, Some(id), "{:?}", row.key);
        }
    }

    #[test]
    fn a_failed_switch_row_can_be_discarded() {
        let clear = CommandId::new();
        let rows = rows_of(vec![TimelineItem::Change {
            command_id: clear,
            change: PendingChange::NewContext {
                name: "velvet walrus".into(),
            },
            outgoing: Some(Outgoing::Failed(FailReason::Undeliverable)),
            discardable: true,
        }]);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        // Dismissed, never edited; and nothing to copy.
        let offers = RowOffers {
            take_back: Some(TakeBack::Dismiss(clear)),
            ..RowOffers::default()
        };
        assert_eq!(row.offers, offers, "{:?}", row.key);
        assert_eq!(row.command_id, Some(clear), "{:?}", row.key);
    }

    /// The input an approval asked about, other than its call's, shows
    /// labelled once the call is expanded, and not before.
    #[test]
    fn an_approvals_own_input_shows_labelled_when_expanded() {
        let asked = FullView::Blob(BlobView {
            id: BlobId::new(),
            state: BlobState::NotDownloaded { size: 2048 },
            change: None,
            pending: None,
        });
        let view = session(vec![TimelineItem::Logged {
            parent: None,
            seq: Seq(1),
            at: Utc.with_ymd_and_hms(2026, 10, 31, 12, 0, 0).unwrap(),
            context: ContextId::new(),
            entry: Entry::Tool(Box::new(ToolView {
                call: skywave_replica::CallId::new(),
                name: "Bash".into(),
                kind: skywave_replica::ToolKind::Shell,
                title: "$ make".into(),
                detail: None,
                body: None,
                input: None,
                approval: Some(skywave_replica::ToolApproval {
                    id: skywave_replica::ApprovalId::new(),
                    question: false,
                    status: skywave_replica::ApprovalStatus::Pending,
                    answer: None,
                    input: Some(asked),
                }),
                safety_check: None,
                safety_feedback: None,
                shell: None,
                outcome: ToolOutcome::Running { since: Utc::now() },
                subagent: None,
            })),
        }]);
        let labels = |expanded: &HashSet<Seq>| {
            let rows = rows(
                &view,
                expanded,
                &mut BlobHeads::default(),
                &mut RuleCandidates::default(),
                Path::new("/data"),
            );
            rows[0]
                .sections
                .iter()
                .map(|s| (s.label.clone(), s.blob.is_some()))
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(&HashSet::new()), []);
        assert_eq!(
            labels(&HashSet::from([Seq(1)])),
            [(
                Some("approval input: differs from the call's".to_owned()),
                true
            )]
        );
    }

    #[test]
    fn a_note_says_what_is_left_out_and_the_label_where_the_blob_stands() {
        let blob = |state| BlobView {
            id: BlobId::new(),
            state,
            change: None,
            pending: None,
        };
        let text = (1..=10).map(|i| format!("line {i}\n")).collect::<String>();
        let shown = |state, expanded| {
            let blob = FullView::Blob(blob(state));
            let section = Section {
                text: &text,
                lines: Some(40),
                format: BodyFormat::Text,
                numbered: false,
                error: false,
                full: Some(&blob),
                hidden: false,
                input: false,
                message: false,
                asked: false,
            };
            let view = section_view(&section, expanded, &mut BlobHeads::default()).unwrap();
            (view.note, view.blob.unwrap().label)
        };
        let size = 70 * 1024;
        assert_eq!(
            shown(BlobState::NotDownloaded { size }, false),
            (
                Some("… +32 lines".to_owned()),
                "not downloaded · 70.0 KiB".to_owned()
            )
        );
        for (state, label) in [
            (
                BlobState::NotDownloaded { size },
                "not downloaded · 70.0 KiB",
            ),
            (
                BlobState::Requested { size },
                "requested · waiting for a slot · 70.0 KiB",
            ),
            (
                BlobState::Downloading {
                    got: size / 2,
                    size,
                    paused: Some(Pause::Offline),
                },
                "downloading · 35.0 KiB of 70.0 KiB (50%) · paused, offline",
            ),
            (
                BlobState::Downloading {
                    got: size / 2,
                    size,
                    paused: Some(Pause::DiskFull),
                },
                "downloading · 35.0 KiB of 70.0 KiB (50%) · paused, device disk full",
            ),
            (
                BlobState::Failed {
                    size,
                    reason: "gone".into(),
                },
                "download failed: gone · 70.0 KiB",
            ),
        ] {
            assert_eq!(shown(state, true), (None, label.to_owned()));
        }
    }

    #[test]
    fn an_agent_message_comes_as_markdown_and_others_do_not() {
        let id = CommandId::new();
        let rows = rows_of(vec![
            agent(1, 0, "**Done**: see `a.rs`"),
            logged_message(2, id, "**not** markdown"),
        ]);
        let span = |text: &str, bold, code| MarkdownSpan {
            text: text.to_owned(),
            bold,
            italic: false,
            code,
            strike: false,
            link: None,
        };
        assert_eq!(
            rows[0].markdown,
            [MarkdownBlock {
                kind: MarkdownKind::Paragraph {
                    spans: vec![
                        span("Done", true, false),
                        span(": see ", false, false),
                        span("a.rs", false, true),
                    ]
                },
                depth: 0,
                quote: 0,
                marker: None,
            }]
        );
        // The raw text stays, for a copy and for a search's marks.
        assert_eq!(rows[0].text, "**Done**: see `a.rs`");
        assert_eq!(rows[1].markdown, []);
    }

    #[test]
    fn a_structured_agent_message_is_readable_and_others_are_not() {
        let id = CommandId::new();
        let rows = rows_of(vec![
            agent(1, 0, "plain"),
            agent(2, 0, "# Plan\n\nstep"),
            logged_message(3, id, "# not an agent's"),
        ]);
        assert_eq!(
            rows.iter().map(|r| r.readable).collect::<Vec<_>>(),
            [false, true, false]
        );
    }

    #[test]
    fn the_reader_shows_a_long_messages_whole_section_once_expanded() {
        let long = |seq| TimelineItem::Logged {
            parent: None,
            seq: Seq(seq),
            at: Utc.with_ymd_and_hms(2026, 10, 31, 12, 0, 0).unwrap(),
            context: ContextId::new(),
            entry: Entry::AgentMessage {
                text: "# Plan\n\nstep".into(),
                full: Some(FullView::Inline("# Plan\n\nstep\n\nmore".to_owned())),
            },
        };
        let shown = |expanded: &[u64]| {
            rows(
                &session(vec![long(1), agent(2, 0, "# Short\n\nplan")]),
                &expanded.iter().map(|&seq| Seq(seq)).collect(),
                &mut BlobHeads::default(),
                &mut RuleCandidates::default(),
                Path::new("/data"),
            )
            .iter()
            .map(|row| row.reader_section)
            .collect::<Vec<_>>()
        };

        assert_eq!(shown(&[]), [None, None], "only the head is here");
        assert_eq!(shown(&[1, 2]), [Some(0), None]);
    }

    #[test]
    fn a_long_messages_whole_is_markdown_only_when_expanded() {
        let whole = FullView::Inline("# Title\n\nbody".to_owned());
        let section = Section {
            text: "",
            lines: None,
            format: BodyFormat::Text,
            numbered: false,
            error: false,
            full: Some(&whole),
            hidden: false,
            input: false,
            message: true,
            asked: false,
        };
        let expanded = section_view(&section, true, &mut BlobHeads::default()).unwrap();
        assert_eq!(
            expanded
                .markdown
                .iter()
                .map(|b| &b.kind)
                .collect::<Vec<_>>(),
            [
                &MarkdownKind::Heading {
                    level: 1,
                    spans: vec![MarkdownSpan {
                        text: "Title".to_owned(),
                        bold: false,
                        italic: false,
                        code: false,
                        strike: false,
                        link: None,
                    }]
                },
                &MarkdownKind::Paragraph {
                    spans: vec![MarkdownSpan {
                        text: "body".to_owned(),
                        bold: false,
                        italic: false,
                        code: false,
                        strike: false,
                        link: None,
                    }]
                },
            ]
        );
        let collapsed = section_view(&section, false, &mut BlobHeads::default()).unwrap();
        assert_eq!(collapsed.markdown, []);
    }

    #[test]
    fn a_section_the_server_could_not_keep_says_so_and_has_no_blob() {
        let text = (1..=10).map(|i| format!("line {i}\n")).collect::<String>();
        let lost = FullView::Lost;
        let section = |full| Section {
            text: &text,
            lines: Some(40),
            format: BodyFormat::Text,
            numbered: false,
            error: false,
            full,
            hidden: false,
            input: false,
            message: false,
            asked: false,
        };
        let view = |full, expanded| {
            section_view(&section(full), expanded, &mut BlobHeads::default()).unwrap()
        };
        let collapsed = view(Some(&lost), false);
        assert_eq!(
            collapsed.note.as_deref(),
            Some(format!("… +32 lines · {CONTENT_LOST}").as_str())
        );
        assert_eq!(collapsed.blob, None);
        assert_eq!(view(Some(&lost), true).note.as_deref(), Some(CONTENT_LOST));
        // Control: a preview that holds it all says nothing of the kind.
        assert_eq!(view(None, true).note, None);
    }

    /// A logged message carrying `images`.
    fn logged_images(images: Vec<MessageImage>) -> TimelineItem {
        TimelineItem::Logged {
            parent: None,
            seq: Seq(2),
            at: Utc.with_ymd_and_hms(2026, 10, 31, 12, 5, 0).unwrap(),
            context: ContextId::new(),
            entry: Entry::UserMessage {
                command_id: CommandId::new(),
                text: "look".into(),
                images,
                from: DeviceRef {
                    id: DeviceId::new(),
                    name: None,
                    me: true,
                },
                outgoing: None,
                delivery: None,
            },
        }
    }

    #[test]
    fn a_queued_message_image_is_its_own_file_on_this_device() {
        let sha256 = ContentHash::of(b"png");
        let item = TimelineItem::Pending {
            command_id: CommandId::new(),
            context: ContextId::new(),
            text: "look".into(),
            images: vec![AttachedImage {
                sha256,
                media_type: ImageType::Png,
                size: 348_160,
                width: 1,
                height: 1,
            }],
            files: Vec::new(),
            outgoing: Outgoing::Queued,
            discardable: true,
            delivery: None,
        };
        let rows = rows(
            &session(vec![item]),
            &HashSet::new(),
            &mut BlobHeads::default(),
            &mut RuleCandidates::default(),
            Path::new("/data"),
        );
        assert_eq!(
            rows[0].images,
            [RowImage {
                blob_id: None,
                path: Some(attachment_path(Path::new("/data"), sha256)),
                label: bytes(348_160),
                can_download: false,
            }]
        );
    }

    /// A queued message of `files`, in `outgoing` state.
    fn queued_files(files: Vec<OutboxFile>, outgoing: Outgoing) -> TimelineItem {
        TimelineItem::Pending {
            command_id: CommandId::new(),
            context: ContextId::new(),
            text: "files".into(),
            images: Vec::new(),
            files,
            outgoing,
            discardable: true,
            delivery: None,
        }
    }

    /// A file of a queued message called `name` of `size` bytes, with the
    /// sender's `existing` file at that name when it found one.
    fn file_named(name: &str, size: u64, existing: Option<ContentHash>) -> OutboxFile {
        OutboxFile {
            file: AttachedFile {
                sha256: ContentHash::of(name.as_bytes()),
                name: name.into(),
                size,
                replace: None,
            },
            existing,
        }
    }

    #[test]
    fn a_queued_message_lists_its_files() {
        let item = queued_files(
            vec![
                file_named("notes.pdf", 2_048, None),
                file_named("data.csv", 512, None),
            ],
            Outgoing::Queued,
        );
        let row = rows_of(vec![item]).remove(0);
        assert_eq!(
            row.files,
            [
                RowFile {
                    name: "notes.pdf".into(),
                    size_label: bytes(2_048),
                    found: false,
                },
                RowFile {
                    name: "data.csv".into(),
                    size_label: bytes(512),
                    found: false,
                },
            ]
        );
        assert!(!row.can_resend_replacing);
    }

    #[test]
    fn a_message_refused_for_a_found_file_can_be_resent_replacing() {
        let file_exists =
            Outgoing::Failed(FailReason::AttachmentRefused(AttachmentRefusal::FileExists));
        let old = ContentHash::of(b"old");
        let found = rows_of(vec![queued_files(
            vec![file_named("notes.pdf", 4_096, Some(old))],
            file_exists,
        )])
        .remove(0);
        assert!(found.files[0].found);
        assert!(found.can_resend_replacing);

        // Control: the same refusal, with nothing found at the name.
        let nothing_found = rows_of(vec![queued_files(
            vec![file_named("notes.pdf", 4_096, None)],
            Outgoing::Failed(FailReason::AttachmentRefused(AttachmentRefusal::FileExists)),
        )])
        .remove(0);
        assert!(!nothing_found.files[0].found);
        assert!(!nothing_found.can_resend_replacing);

        // Control: a file found, but refused for another reason.
        let missing = rows_of(vec![queued_files(
            vec![file_named("notes.pdf", 4_096, Some(old))],
            Outgoing::Failed(FailReason::AttachmentRefused(AttachmentRefusal::Missing)),
        )])
        .remove(0);
        assert!(missing.files[0].found);
        assert!(!missing.can_resend_replacing);
    }

    #[test]
    fn a_logged_message_image_shows_its_blob_as_it_stands() {
        let id = BlobId::new();
        let blob = |state| BlobView {
            id,
            state,
            change: None,
            pending: None,
        };
        let not_downloaded = blob(BlobState::NotDownloaded { size: 70 * 1024 });
        let facts = blob_facts(&not_downloaded);
        let rows = rows_of(vec![logged_images(vec![
            MessageImage {
                media_type: ImageType::Png,
                content: FullView::Blob(not_downloaded),
            },
            MessageImage {
                media_type: ImageType::Png,
                content: FullView::Blob(blob(BlobState::Available {
                    path: std::path::PathBuf::from("/data/image"),
                })),
            },
            MessageImage {
                media_type: ImageType::Png,
                content: FullView::Deleted {
                    by: DeviceRef {
                        id: DeviceId::new(),
                        name: Some("laptop".into()),
                        me: false,
                    },
                },
            },
        ])]);
        let blob_id = Some(id);
        assert_eq!(rows[0].images[0].label, facts.label);
        assert_eq!(
            rows[0].images,
            [
                RowImage {
                    blob_id,
                    path: None,
                    label: "not downloaded · 70.0 KiB".to_owned(),
                    can_download: true,
                },
                RowImage {
                    blob_id,
                    path: Some("/data/image".into()),
                    label: "downloaded".to_owned(),
                    can_download: false,
                },
                RowImage {
                    blob_id: None,
                    path: None,
                    label: "image deleted".to_owned(),
                    can_download: false,
                },
            ]
        );
        // Control: a message with no images has none.
        assert_eq!(
            rows_of(vec![logged_message(3, CommandId::new(), "hi")])[0].images,
            []
        );
    }
}

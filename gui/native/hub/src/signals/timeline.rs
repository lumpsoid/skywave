use rinf::{RustSignal, SignalPiece};
use serde::Serialize;

use super::Utf16Range;
use super::crop::BlobTargetView;

/// The session page's rows and their search, apart from its
/// [`SessionShown`](super::SessionShown) so an event sends only the rows it
/// changed (D72). Sent before the `SessionShown` of the same answer, on the
/// one port Rust posts to, so it comes first.
///
/// Each names the view it is of, as the page's `shown` does: the session's
/// own (`subagent` `None`), or a subagent's by its `Agent` call. A page takes
/// only its own view's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum TimelineShown {
    /// Every row of the view, oldest first, in place of what the page
    /// holds: the first after each `Open`. A row is named by its `key`,
    /// never its place: rows reorder.
    Reset {
        session_id: String,
        subagent: Option<String>,
        rev: u32,
        rows: Vec<TimelineRow>,
        /// The search through the rows, while one is open.
        search: Option<Box<TimelineSearchView>>,
    },
    /// The rows of `base`, changed by `splices` in order, are those of
    /// `rev`. A page on top of its view that holds another `base` lost an
    /// update: it sends `Open` again, which answers with a `Reset`.
    Patch {
        session_id: String,
        subagent: Option<String>,
        base: u32,
        rev: u32,
        splices: Vec<RowSplice>,
        search: SearchChange,
    },
}

/// The rows from `at` on, `removed` of them, replaced by `inserted`.
/// Positions count in the list as the splices before it in the same patch
/// left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct RowSplice {
    pub at: u32,
    pub removed: u32,
    pub inserted: Vec<TimelineRow>,
}

/// The search as a patch gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum SearchChange {
    /// As the page holds it.
    Same,
    /// No search is open any more.
    Closed,
    /// In place of what the page holds.
    Open { search: Box<TimelineSearchView> },
}

/// One timeline item as the GUI shows it; every label is final.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct TimelineRow {
    /// `s:<seq>` for an event of the log, `p:<command id>` for one of this
    /// device's messages not logged yet, `g:<seq>` for a run of steps,
    /// `creating` for a creating session's first row.
    pub key: String,
    pub kind: RowKind,
    /// Who wrote it: `you`, `agent`, another device's name; `None` for
    /// lines that are not messages.
    pub author: Option<String>,
    /// This device wrote it.
    pub own: bool,
    /// A message's text (line breaks kept), or the line a notice reads
    /// (`interrupted · the agent stopped its turn`, `turn · 12.4s ·
    /// $0.04`). Empty for tool items: see `tool`.
    pub text: String,
    /// An agent message's `text` as markdown blocks; empty for every other
    /// row. Drawn in place of `text` unless a search marks matches in it.
    pub markdown: Vec<MarkdownBlock>,
    /// An agent message worth opening in the reader (present's
    /// `markdown::readable`); false for every other row.
    pub readable: bool,
    /// For a readable row, the section that holds the whole message once
    /// it is expanded and its content is here: the reader shows that
    /// section's `markdown` in place of the row's. `None` while only the
    /// head is here, and for every other row.
    pub reader_section: Option<u32>,
    /// What the row is marked with beside its author or name: `imported`
    /// on the imported kinds; `None` for every other.
    pub mark: Option<String>,
    /// `14:02` (UTC), only where the minute differs from the last time
    /// shown above; `None` otherwise and for pending messages.
    pub time_label: Option<String>,
    /// When the server logged it, ms since the Unix epoch; for imported
    /// history when the agent recorded it. `None` while pending.
    pub at_ms: Option<i64>,
    /// A separator goes above: a new turn starts here.
    pub turn_start: bool,
    /// The "new" rule goes above: the unread part starts here. Never
    /// together with `turn_start`.
    pub unread_rule: bool,
    /// The item is one the TUI can select (messages, tool items, a switch on
    /// its way): it takes a tap and has a menu.
    pub selectable: bool,
    /// `ExpandItem` would show more (only logged items with sections).
    pub expandable: bool,
    pub expanded: bool,
    /// Delivery state of this device's message, or of its context or setting
    /// switch on its way.
    pub outgoing: Option<OutgoingView>,
    /// How this device's message went out: `queued 14:02:11 · sending,
    /// try 3`.
    pub delivery_label: Option<String>,
    /// What its menu and buttons offer to do to it.
    pub offers: RowOffers,
    /// This device's pending message's command id, or its create's or
    /// switch's on its way; `None` for logged rows.
    pub command_id: Option<String>,
    /// What a tool item (or a legacy call, result or approval) did.
    pub tool: Option<ToolFacts>,
    /// The content shown beneath the title, as it shows now (collapsed or
    /// expanded); empty for most messages.
    pub sections: Vec<SectionView>,
    /// A tool call's output kept as a blob, and what may be done to it:
    /// its menu goes beside the section whose `blob` is `blob_id`.
    pub blob_target: Option<BlobTargetView>,
    /// A message's images in the order attached: a queued message's, or a
    /// logged message's; empty for every other row.
    pub images: Vec<RowImage>,
    /// A queued message's non-image files, in order; empty for every other
    /// row.
    pub files: Vec<RowFile>,
    /// The message was refused because a file it writes is already in the
    /// workdir with other content: `ResendReplacing` sends it again, replacing
    /// that file.
    pub can_resend_replacing: bool,
    /// A folded `Steps` row's count: `2 steps`; `None` for every other row.
    pub steps_label: Option<String>,
    /// A folded `Steps` row whose run is not over: `NeedsApproval` while an
    /// approval waits on one of its steps, else `Running`; shown in place of
    /// the chevron. `None` once every step finished, and for every other row.
    pub steps_state: Option<ToolState>,
}

/// What a row's menu and buttons offer, besides what its other fields carry
/// (`readable`, `tool`'s feedback and rule candidates, `blob_target`,
/// `can_resend_replacing`). Rust refuses an intent no row on
/// the screen offers, so Dart shows these and decides nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct RowOffers {
    /// `Copy` with `CopyWhat::Main` takes its content, which this names;
    /// `None` when there is nothing to copy.
    pub copy: Option<CopyOffer>,
    /// `Copy` with `CopyWhat::Call` takes a tool row's call.
    pub copy_call: bool,
    /// `SaveSnippet` keeps a message's text as a snippet.
    pub snippet: bool,
    /// What this device has on its way under the row, and how it is taken
    /// back; `None` when nothing is, or it can no longer be.
    pub take_back: Option<TakeBack>,
    /// `StartRecreate` reopens the prompt of a create the server refused.
    pub recreate: bool,
    /// What a tap on the row does, folding or unfolding it; `None` when it
    /// has nothing more to show.
    pub fold: Option<RowFold>,
}

/// What a row's `Copy` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum CopyOffer {
    /// A message's text.
    Text,
    /// A tool's output.
    Output,
}

/// How a tap folds or unfolds a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum RowFold {
    /// `ExpandItem` shows the item whole; `DownloadItem` fetches what that
    /// needs and leaves it collapsed.
    Expand,
    /// `CollapseItem` shows the item collapsed again.
    Collapse,
    /// `UnfoldSteps` with `unfold` shows the run's steps each in its own row.
    UnfoldSteps,
    /// `UnfoldSteps` without `unfold` folds them into the run's row again.
    FoldSteps,
}

/// How a row takes back what this device has on its way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum TakeBack {
    /// Its message: `EditQueued` puts it back into the composer, `Discard`
    /// drops it.
    Message { command_id: String },
    /// Its create or switch: `Discard` dismisses it.
    Dismiss { command_id: String },
}

/// A non-image file on a queued message's row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct RowFile {
    /// The name it is written as in the workdir root.
    pub name: String,
    /// `812 B`, `1.2 MiB`.
    pub size_label: String,
    /// The sender found another file at that name in the workdir.
    pub found: bool,
}

/// An image on a message's row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct RowImage {
    /// The image's blob, for `OpenFull`; none for a queued message's image
    /// or a deleted one.
    pub blob_id: Option<String>,
    /// The file to show, when it is on this device: an available blob, or
    /// a queued message's own file.
    pub path: Option<String>,
    /// What a placeholder says, e.g. `340.0 KiB` or `image deleted`.
    pub label: String,
    /// Its download would fetch it: not downloaded, or failed.
    pub can_download: bool,
}

/// What kind of item a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum RowKind {
    /// A logged message from any device.
    UserMessage,
    /// This device's message, not logged yet.
    PendingMessage,
    AgentMessage,
    /// A tool call with its approval and result folded in.
    Tool,
    /// A call, result or approval of a log without call ids.
    ToolCall,
    ToolResult,
    Approval,
    Interrupted,
    Stopped,
    Renamed,
    /// A fresh session's first row: where it was created.
    Created,
    /// A creating session's first row: how its create stands.
    Creating,
    Archived,
    /// A context was cleared or an earlier one made current again: what
    /// follows went to that context.
    /// With `outgoing` set, this device's clear or switch on its way.
    ContextDivider,
    AgentError,
    TurnUsage,
    /// The agent switched its mode or model.
    /// With `outgoing` set, this device's switch on its way.
    AgentSetting,
    /// The agent refused a switch and kept what it had: a warning.
    SettingRefused,
    /// The agent runs a version the server was not checked against: a
    /// warning.
    AgentVersion,
    /// History of an adopted conversation, from before it came to
    /// Skywave: a record, shown apart from the session's own items and
    /// marked with `mark`. A user message of it.
    ImportedUserMessage,
    /// An agent message of imported history.
    ImportedAgentMessage,
    /// A tool call of imported history with its result folded in, or a
    /// result whose call was not imported (`tool.name` `result`). Never
    /// running and never gated.
    ImportedTool,
    /// The steps of a run of tool calls between two messages, from its
    /// first step on, so the run keeps one row while its steps come and go.
    /// Folded (`expanded` false), `text` is what they did, the live ones
    /// last (`read link.rs, searched ProtocolMismatch`), `steps_label` how
    /// many and `steps_state` whether one is not over, and the steps have no
    /// rows; `UnfoldSteps` shows them. Unfolded, `text` is `Hide 2 steps` and
    /// the steps follow in order as their own rows; `FoldSteps` folds them.
    /// A live subagent's call always has its row, after the run's.
    Steps,
}

/// A command's delivery state with its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct OutgoingView {
    pub state: OutgoingState,
    /// `queued`, `sending`, `accepted`, `failed: <why>`.
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum OutgoingState {
    Queued,
    Sending,
    Accepted,
    Failed,
}

/// A tool item's head line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct ToolFacts {
    pub kind: ToolKindView,
    /// The agent's own tool name, for display only.
    pub name: String,
    /// The first line of what it acts on: a path, a command.
    pub title: String,
    /// The first line of its detail, if any.
    pub detail: Option<String>,
    pub state: ToolState,
    /// How it stands: `needs approval`, `running 12s`, `exit 1 · 0.4s`,
    /// `approved on phone · 2.1s`, `denied here`; empty for a legacy
    /// call or result. Ticks while running.
    pub state_label: String,
    /// While collapsed, the state of a blob no visible section shows:
    /// `input 4.2 KiB`, `output 1.0 MiB · requested`.
    pub aside: Option<String>,
    /// The call whose subagent's page opens: set only for a call that
    /// starts a subagent whose steps are known.
    pub opens: Option<String>,
    /// How the subagent it starts stands: `running · 14 steps · Write
    /// src/sync.rs`, `finished · 14 steps`. Shown instead of
    /// `state_label`, which then says how the launch itself went; `None`
    /// for any other call, and while its approval is pending or it failed.
    pub status: Option<String>,
    /// Feedback on the safety check this row can send: set only for a
    /// shell call that asked a person or that the safety check approved.
    pub feedback: Option<SafetyFeedbackFacts>,
    /// The literal words of each simple command in this shell call, for a
    /// person to trust as a safety rule (`SessionIntent::TrustCommand`);
    /// empty when the call named no shell command or none is literal.
    pub rule_candidates: Vec<Vec<String>>,
}

/// Feedback on the safety check a shell call's row can send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SafetyFeedbackFacts {
    /// The call to send it on, for `SessionIntent::SafetyCheckFeedback`.
    pub call: String,
    /// The judgment the row sends; fixed by how the call was approved.
    pub judgment: SafetyJudgmentView,
}

/// How the safety check judged a shell call wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum SafetyJudgmentView {
    /// It asked a person, but the check should have approved it.
    ShouldApprove,
    /// The check approved it, but it should have asked.
    ShouldAsk,
}

/// Which kind of tool, for its icon. Never its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum ToolKindView {
    FileWrite,
    FileEdit,
    FileRead,
    Shell,
    Search,
    Fetch,
    Subagent,
    Other,
}

/// A tool item's state, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum ToolState {
    /// No state: a legacy call or result.
    Plain,
    NeedsApproval,
    Running,
    /// Done, or a standalone approval approved.
    Done,
    Failed,
    Denied,
    Cancelled,
    NoResult,
}

/// Content under an item's title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SectionView {
    pub format: SectionFormat,
    /// File content: show `first_line + i` before each line.
    pub numbered: bool,
    pub first_line: u32,
    /// The call's whole input rather than what it did.
    pub input: bool,
    /// Shown above the lines: what the section is, when its place does not
    /// say (the input an approval asked about, differing from the call's).
    pub label: Option<String>,
    pub lines: Vec<SectionLine>,
    /// The whole of a long agent message, expanded, as markdown blocks:
    /// drawn in place of `lines` unless a search marks matches in them.
    /// Empty for every other section.
    pub markdown: Vec<MarkdownBlock>,
    /// What the lines leave out: `… +12 lines` collapsed, `cut short: 400
    /// lines of 1.2 MiB shown` expanded. Never the blob's state: that is
    /// [`BlobFacts::label`], shown beside it.
    pub note: Option<String>,
    /// The whole content's blob, if the lines are not all of it.
    pub blob: Option<BlobFacts>,
    /// Expanded, the blob was shown only up to the display cap (64 KiB or
    /// 400 lines); `OpenFull` opens the whole file.
    pub cut_short: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum SectionFormat {
    Text,
    Diff,
}

/// One content line with its colour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct SectionLine {
    pub text: String,
    pub style: LineStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum LineStyle {
    Plain,
    /// A diff's `+` line.
    Added,
    /// A diff's `-` line.
    Removed,
    /// A diff's `+++`/`---` line.
    FileHeader,
    /// A diff's `@@` line.
    Hunk,
    /// What a failed tool said.
    Error,
}

/// One block of a message as markdown (present's `markdown::Block`): a
/// list item's or a quote's content sits `depth` lists and `quote` quotes
/// deep, the first block of an item carrying its `marker`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct MarkdownBlock {
    pub kind: MarkdownKind,
    pub depth: u8,
    pub quote: u8,
    /// `•`, `3.`, `☐` or `☑`.
    pub marker: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum MarkdownKind {
    Paragraph {
        spans: Vec<MarkdownSpan>,
    },
    /// `level` 1 to 6.
    Heading {
        level: u8,
        spans: Vec<MarkdownSpan>,
    },
    /// `text`'s lines joined by `\n`; `lang` from the fence, for its label.
    Code {
        lang: Option<String>,
        text: String,
    },
    Rule,
    /// One `align` per column; a row may have fewer cells.
    Table {
        align: Vec<MarkdownAlign>,
        head: Vec<MarkdownCell>,
        rows: Vec<MarkdownRow>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum MarkdownAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct MarkdownRow {
    pub cells: Vec<MarkdownCell>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct MarkdownCell {
    pub spans: Vec<MarkdownSpan>,
}

/// A run of text in one style; `text` may hold `\n`, a hard line break.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct MarkdownSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    /// Inline code.
    pub code: bool,
    pub strike: bool,
    /// A web or mail link the GUI may open, after showing where it goes.
    pub link: Option<String>,
}

/// A blob behind a section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct BlobFacts {
    /// For `DownloadBlob`.
    pub blob_id: String,
    pub state: BlobStateKind,
    /// Where its download stands: `not downloaded · 4.0 KiB`,
    /// `downloading · 1.0 KiB of 4.0 KiB (25%)`, `downloaded`.
    pub label: String,
    /// `DownloadBlob` would fetch it: not downloaded, or failed.
    pub can_download: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum BlobStateKind {
    NotDownloaded,
    Requested,
    Downloading,
    Paused,
    Failed,
    Available,
}

/// Where the timeline search's query matches in one row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct TimelineHit {
    pub key: String,
    /// In the row's `text`.
    pub text: Vec<Utf16Range>,
    /// In its tool facts' `title`.
    pub title: Vec<Utf16Range>,
    /// In its tool facts' `detail`.
    pub detail: Vec<Utf16Range>,
    /// In its sections' lines.
    pub lines: Vec<TimelineLineHit>,
}

/// Where the timeline search's query matches in one section line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct TimelineLineHit {
    pub section: u32,
    pub line: u32,
    pub ranges: Vec<Utf16Range>,
}

/// The search through the timeline, while one is open: how it stands and where
/// its query matches in the rows. The query is edited on the search page; here
/// it only shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct TimelineSearchView {
    pub query: String,
    /// `3 of 17`, `17 matches`, `no matches`.
    pub count_label: String,
    /// The last step went round an end of the timeline; said until the next
    /// step.
    pub wrapped: bool,
    /// What the search could not look through: `3 outputs not downloaded`.
    pub partial_label: Option<String>,
    /// The row of the current match.
    pub current_key: Option<String>,
    /// For a current match inside a downloaded blob: the line of the blob's
    /// content it is on, from 0.
    pub current_line: Option<u32>,
    /// Where the query matches, per matching row; a match in a folded step
    /// has no row.
    pub hits: Vec<TimelineHit>,
}

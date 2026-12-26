//! Finding text in an open session's timeline: which items a search matches
//! and where in a text. Heads keep the query and which match is current;
//! the rules are here so every head matches alike.
//!
//! What the view holds is searched: messages (pending and imported ones too), errors,
//! tool names, titles, details, statuses, the bounded previews and the
//! whole outputs that came inline in their events. So is
//! the content of the blobs behind the timeline that are already
//! downloaded, as far as the caller reads them
//! ([`searched_text`](crate::searched_text)); a search
//! never downloads one, and says how many it could not search. A timeline
//! narrowed to one context is searched as shown.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use chrono::{DateTime, Utc};

use crate::view::{
    AgentSetting, BlobId, BlobState, BlobView, Effort, Entry, FullView, ImportedEntry, Seq,
    SessionId, TimelineItem, ToolOutcome, ToolView,
};

/// Most of a downloaded blob a search reads: the head of a longer one.
pub const SEARCH_HEAD_BYTES: u64 = 1024 * 1024;

/// What is searched for. Smart case: case is ignored unless the query has
/// an upper-case letter. An empty query matches nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    text: String,
    /// The query lower-cased, when case is ignored.
    folded: Option<Vec<char>>,
}

impl Query {
    pub fn new(text: &str) -> Query {
        let folded = (!text.chars().any(char::is_uppercase))
            .then(|| text.chars().flat_map(char::to_lowercase).collect());
        Query {
            text: text.to_owned(),
            folded,
        }
    }

    /// The query as typed.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Case is ignored: the query has no upper-case letter.
    pub fn ignores_case(&self) -> bool {
        self.folded.is_some()
    }

    /// Where the query occurs in `text`, as byte ranges on char boundaries,
    /// left to right and not overlapping.
    pub fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        if self.text.is_empty() {
            return Vec::new();
        }
        match &self.folded {
            None => text
                .match_indices(self.text.as_str())
                .map(|(at, found)| at..at + found.len())
                .collect(),
            // Case is ignored, so an ASCII query is its own lower case.
            Some(_)
                if self.text.is_ascii() && !FOLDS_TO_ASCII.iter().any(|&c| text.contains(c)) =>
            {
                ascii_folded_ranges(text, self.text.as_bytes())
            }
            Some(needle) => folded_ranges(text, needle),
        }
    }

    pub fn matches(&self, text: &str) -> bool {
        !self.ranges(text).is_empty()
    }

    /// The first line of `text` (0 the first, lines split at `\n`) the
    /// query matches in. Line by line, so a long text is not folded whole.
    pub fn first_line(&self, text: &str) -> Option<usize> {
        if self.text.is_empty() {
            return None;
        }
        if self.folded.is_none() {
            let at = text.find(self.text.as_str())?;
            return Some(text[..at].bytes().filter(|&b| b == b'\n').count());
        }
        text.split('\n').position(|line| self.matches(line))
    }
}

/// The non-ASCII chars whose lower case holds an ASCII char. Every other
/// non-ASCII char lower-cases to non-ASCII chars only, so in a text without
/// these an ASCII needle matches the folded text exactly where it matches
/// the bytes ignoring ASCII case. A test checks the list against every char.
const FOLDS_TO_ASCII: [char; 2] = ['\u{130}', '\u{212A}'];

/// Where `needle` (lower-case ASCII) occurs in `text`, ignoring ASCII case:
/// [`folded_ranges`] without a char list, for a text without
/// [`FOLDS_TO_ASCII`]. An ASCII byte is never part of a longer char, so every
/// match lies on char boundaries.
fn ascii_folded_ranges(text: &str, needle: &[u8]) -> Vec<Range<usize>> {
    let Some((&first, rest)) = needle.split_first() else {
        return Vec::new();
    };
    let hay = text.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    // Only where the first byte matches, in either case, is the rest compared.
    while let Some(skip) = memchr::memchr2(first, first.to_ascii_uppercase(), &hay[from..]) {
        let at = from + skip;
        let end = at + needle.len();
        if end > hay.len() {
            break;
        }
        if hay[at + 1..end].eq_ignore_ascii_case(rest) {
            out.push(at..end);
            from = end;
        } else {
            from = at + 1;
        }
    }
    out
}

/// Where `needle` (lower case) occurs in `text` lower-cased. A char may
/// lower-case to several, so each one keeps the byte range of the char it
/// came from and a match covers whole chars of `text`.
fn folded_ranges(text: &str, needle: &[char]) -> Vec<Range<usize>> {
    let folded: Vec<(char, Range<usize>)> = text
        .char_indices()
        .flat_map(|(at, c)| {
            let end = at + c.len_utf8();
            c.to_lowercase().map(move |lower| (lower, at..end))
        })
        .collect();
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut i = 0;
    while i + needle.len() <= folded.len() {
        let window = &folded[i..i + needle.len()];
        if !window.iter().map(|(c, _)| *c).eq(needle.iter().copied()) {
            i += 1;
            continue;
        }
        let end = window[window.len() - 1].1.end;
        out.push(window[0].1.start..end);
        i += needle.len();
        // The rest of a char the match ended inside of.
        while folded.get(i).is_some_and(|(_, from)| from.start < end) {
            i += 1;
        }
    }
    out
}

/// A downloaded blob's text as a search reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobText {
    /// The head of the content; how much of it a head reads is its own.
    pub text: Arc<str>,
    /// The content goes on past `text`: only its head was searched.
    pub cut: bool,
}

/// A line of a blob's content where a query matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobLine {
    pub id: BlobId,
    /// 0 the first line, lines split at `\n`.
    pub line: usize,
}

/// A timeline item a query matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineHit {
    /// The item's timeline index.
    pub index: usize,
    /// The first match in the content of the item's downloaded blobs, in
    /// [`entry_blobs`] order; `None` if it matches only in what the view holds.
    pub blob: Option<BlobLine>,
}

/// What a search found, and how much content it could not search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineFound {
    /// The matching items, oldest first.
    pub hits: Vec<TimelineHit>,
    /// Blobs behind the timeline that are not downloaded (any state short
    /// of [`BlobState::Available`]), so their content was not searched.
    pub not_downloaded: usize,
    /// Downloaded blobs searched only in their head ([`BlobText::cut`]).
    pub cut: usize,
}

/// The timeline items `query` matches, oldest first. `blob_text` gives a
/// downloaded blob's text: it is called only for blobs that are
/// [`BlobState::Available`], and a blob it gives nothing for (its file
/// cannot be read) is skipped.
pub fn find_in_timeline(
    timeline: &[TimelineItem],
    query: &Query,
    blob_text: &mut dyn FnMut(&BlobView) -> Option<BlobText>,
) -> TimelineFound {
    let mut scan = TimelineScan::default();
    // No head read reaches `usize::MAX` bytes, so the scan runs to the end.
    let _: ScanStep = scan.advance(timeline, query, usize::MAX, blob_text);
    scan.found
}

/// Most bytes of downloaded heads one step of a search over sessions reads
/// before it leaves the rest of the session to the next step. Sized for the
/// slowest match, a query folded char by char (about 39 ms a MiB on the
/// OnePlus 6): a step past this reads one more item's heads at most.
pub const SEARCH_STEP_HEAD_BYTES: usize = 2 * SEARCH_HEAD_BYTES as usize;

/// [`find_in_timeline`] taken a few items at a time: each
/// [`advance`](TimelineScan::advance) goes on from the item the last one
/// stopped before, so the items it finds, and their order, are the same.
#[derive(Debug, Default)]
pub(crate) struct TimelineScan {
    /// The index of the next item to look through.
    next: usize,
    found: TimelineFound,
}

/// What a [`TimelineScan::advance`] left to do.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanStep {
    /// Items are left: advance again.
    More,
    Done,
}

impl TimelineScan {
    /// Looks through `timeline`'s items from where the last call stopped,
    /// until none is left or the downloaded heads it read reach `head_bytes`.
    /// An item is looked through whole, so a call reads at most one item's
    /// heads past `head_bytes`. Call it with the same `timeline` and `query`
    /// each time.
    pub(crate) fn advance(
        &mut self,
        timeline: &[TimelineItem],
        query: &Query,
        head_bytes: usize,
        blob_text: &mut dyn FnMut(&BlobView) -> Option<BlobText>,
    ) -> ScanStep {
        if query.is_empty() {
            return ScanStep::Done;
        }
        let mut read = 0;
        while let Some(item) = timeline.get(self.next) {
            if read >= head_bytes {
                return ScanStep::More;
            }
            read += find_in_item(self.next, item, query, blob_text, &mut self.found);
            self.next += 1;
        }
        ScanStep::Done
    }

    /// What the scan found in the items it looked through.
    pub(crate) fn found(&self) -> &TimelineFound {
        &self.found
    }
}

/// Looks `item`, at `index`, through for `query`, adding it to `found` if it
/// matches. Returns the bytes of downloaded heads it read.
fn find_in_item(
    index: usize,
    item: &TimelineItem,
    query: &Query,
    blob_text: &mut dyn FnMut(&BlobView) -> Option<BlobText>,
    found: &mut TimelineFound,
) -> usize {
    let mut read = 0;
    let mut blob = None;
    if let TimelineItem::Logged { entry, .. } = item {
        for view in entry_blobs(entry) {
            if !matches!(view.state, BlobState::Available { .. }) {
                found.not_downloaded += 1;
                continue;
            }
            let Some(text) = blob_text(view) else {
                continue;
            };
            read += text.text.len();
            found.cut += usize::from(text.cut);
            if blob.is_none() {
                blob = query
                    .first_line(&text.text)
                    .map(|line| BlobLine { id: view.id, line });
            }
        }
    }
    if blob.is_some() || texts(item).into_iter().any(|text| query.matches(text)) {
        found.hits.push(TimelineHit { index, blob });
    }
    read
}

/// The blobs whose content an entry shows, in the order it shows them: a
/// call's body and output, its whole input only when it has neither nor
/// an inline output (the input is then all there is to see), and its
/// approval's own input when that differs from the call's; a long
/// message's whole text.
pub fn entry_blobs(entry: &Entry) -> Vec<&BlobView> {
    match entry {
        Entry::AgentMessage { full, .. }
        | Entry::Imported {
            entry:
                ImportedEntry::UserMessage { full, .. } | ImportedEntry::AgentMessage { full, .. },
            ..
        } => full.as_ref().and_then(FullView::blob).into_iter().collect(),
        Entry::Tool(view)
        | Entry::Imported {
            entry: ImportedEntry::Tool(view),
            ..
        } => tool_blobs(view),
        Entry::ToolCall { input, .. } | Entry::Approval { input, .. } => input
            .as_ref()
            .and_then(FullView::blob)
            .into_iter()
            .collect(),
        Entry::ToolResult { output, .. }
        | Entry::Imported {
            entry: ImportedEntry::ToolResult { output, .. },
            ..
        } => output
            .as_ref()
            .and_then(FullView::blob)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

fn tool_blobs(view: &ToolView) -> Vec<&BlobView> {
    let mut out: Vec<&BlobView> = Vec::new();
    out.extend(
        view.body
            .as_ref()
            .and_then(|body| body.full.as_ref()?.blob()),
    );
    let mut inline = false;
    if let ToolOutcome::Done {
        output: Some(output),
        ..
    } = &view.outcome
    {
        out.extend(output.blob());
        inline = output.inline().is_some();
    }
    // As `skywave_present::sections` offers it: not beside an inline output.
    if out.is_empty() && !inline {
        out.extend(view.input.as_ref().and_then(FullView::blob));
    }
    // What the approval asked, when it differs from the call's input.
    out.extend(view.approval_input().and_then(FullView::blob));
    out
}

fn tool_texts(view: &ToolView) -> Vec<&str> {
    let mut out = vec![view.name.as_str(), view.title.as_str()];
    out.extend(view.detail.as_deref());
    out.extend(view.body.as_ref().map(|body| body.preview.as_str()));
    if let ToolOutcome::Done {
        status,
        preview,
        output,
        ..
    } = &view.outcome
    {
        out.extend(status.as_deref());
        out.push(preview);
        out.extend(output.as_ref().and_then(FullView::inline));
    }
    out
}

/// A lone result's summary, and its whole output when that is inline.
fn result_texts<'a>(summary: &'a str, output: &'a Option<FullView>) -> Vec<&'a str> {
    let mut out = vec![summary];
    out.extend(output.as_ref().and_then(FullView::inline));
    out
}

/// The texts of an item a search looks through.
fn texts(item: &TimelineItem) -> Vec<&str> {
    let entry = match item {
        TimelineItem::Pending { text, .. } => return vec![text],
        TimelineItem::Change { .. } => return Vec::new(),
        TimelineItem::Logged { entry, .. } => entry,
    };
    match entry {
        Entry::UserMessage { text, .. } | Entry::AgentMessage { text, .. } => vec![text],
        Entry::AgentErrored { message } => vec![message],
        Entry::AgentVersionUnconfirmed { version, .. } => vec![version],
        Entry::Tool(view) => tool_texts(view),
        Entry::Imported { entry, .. } => match entry {
            ImportedEntry::UserMessage { text, .. } | ImportedEntry::AgentMessage { text, .. } => {
                vec![text]
            }
            ImportedEntry::Tool(view) => tool_texts(view),
            ImportedEntry::ToolResult { summary, output } => result_texts(summary, output),
        },
        Entry::ToolCall { name, summary, .. } => vec![name, summary],
        Entry::ToolResult { summary, output } => result_texts(summary, output),
        Entry::Approval { tool, summary, .. } => vec![tool, summary],
        Entry::Renamed { name, .. } => name.as_deref().into_iter().collect(),
        Entry::FileWritten { path, .. } => vec![path],
        Entry::ContextStarted { name, .. }
        | Entry::ContextSwitched { name, .. }
        | Entry::ContextMoved { name, .. }
        | Entry::MovedFrom { name, .. } => vec![name],
        Entry::Adopted { conversation } => vec![conversation],
        Entry::AgentSetting {
            setting, refused, ..
        } => {
            let mut out: Vec<&str> = match setting {
                AgentSetting::Model(model) => vec![model],
                // The wire names, as the agent spells them.
                AgentSetting::Effort(effort) => match effort {
                    None => vec!["none"],
                    Some(Effort::Low) => vec!["low"],
                    Some(Effort::Medium) => vec!["medium"],
                    Some(Effort::High) => vec!["high"],
                    Some(Effort::XHigh) => vec!["xhigh"],
                    Some(Effort::Max) => vec!["max"],
                },
                AgentSetting::Mode(_) => Vec::new(),
            };
            out.extend(refused.as_deref());
            out
        }
        Entry::Interrupted
        | Entry::Stopped
        | Entry::Archived { .. }
        | Entry::WorktreeRemoved { .. }
        | Entry::TurnUsage(_)
        | Entry::Compaction(_)
        | Entry::ImportFinished { .. }
        | Entry::Created { .. } => Vec::new(),
    }
}

/// Most item hits a [`SessionsFound`] holds.
pub const SEARCH_HITS_MAX: usize = 200;

/// Longest matching line an [`ItemHit`] keeps whole; a longer one is cut
/// round its first match.
const LINE_MAX_BYTES: usize = 2048;

/// What kind of item a search hit is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitKind {
    UserMessage,
    AgentMessage,
    Tool { name: String },
    Other,
}

impl HitKind {
    /// The kind of item `entry` is.
    pub fn of(entry: &Entry) -> HitKind {
        match entry {
            Entry::UserMessage { .. }
            | Entry::Imported {
                entry: ImportedEntry::UserMessage { .. },
                ..
            } => HitKind::UserMessage,
            Entry::AgentMessage { .. }
            | Entry::Imported {
                entry: ImportedEntry::AgentMessage { .. },
                ..
            } => HitKind::AgentMessage,
            Entry::Tool(view)
            | Entry::Imported {
                entry: ImportedEntry::Tool(view),
                ..
            } => HitKind::Tool {
                name: view.name.clone(),
            },
            Entry::ToolCall { name, .. } => HitKind::Tool { name: name.clone() },
            Entry::Approval { tool, .. } => HitKind::Tool { name: tool.clone() },
            _ => HitKind::Other,
        }
    }
}

/// One matching timeline item.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemHit {
    pub seq: Seq,
    pub at: DateTime<Utc>,
    pub kind: HitKind,
    /// The first matching line, uncleaned; a long one cut round its first
    /// match, `…` marking the cuts.
    pub line: String,
    /// The line is from a downloaded output, not the item's own text.
    pub output: bool,
}

/// A hit in one session: an item, or (`item: None`) the session's name or workdir.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionHit {
    pub session: SessionId,
    pub title: String,
    pub workdir: Option<String>,
    pub last_activity: DateTime<Utc>,
    pub item: Option<ItemHit>,
}

/// What a search over sessions found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionsFound {
    /// Session hits first, then item hits newest first.
    pub hits: Vec<SessionHit>,
    /// The search stopped at [`SEARCH_HITS_MAX`] item hits: more may match.
    pub more: bool,
    pub not_downloaded: usize,
    pub cut: usize,
}

/// `item` as a hit for `query`, given the hit `find` made of it and the
/// blob texts it read: the first of the item's own texts that matches, else
/// the blob line. `None` for an item that is not `Logged`.
pub(crate) fn item_hit(
    item: &TimelineItem,
    hit: &TimelineHit,
    query: &Query,
    blobs: &HashMap<BlobId, BlobText>,
) -> Option<ItemHit> {
    let TimelineItem::Logged { seq, at, entry, .. } = item else {
        return None;
    };
    let (line, output) = match texts(item).into_iter().find(|text| query.matches(text)) {
        Some(text) => {
            let line = query.first_line(text).unwrap_or(0);
            (text.split('\n').nth(line).unwrap_or_default(), false)
        }
        None => {
            let blob = hit.blob?;
            let text = blobs.get(&blob.id)?;
            (
                text.text.split('\n').nth(blob.line).unwrap_or_default(),
                true,
            )
        }
    };
    Some(ItemHit {
        seq: *seq,
        at: *at,
        kind: HitKind::of(entry),
        line: cut_round_match(line, query),
        output,
    })
}

/// `line` whole if it is at most [`LINE_MAX_BYTES`] long, else the window of
/// it round `query`'s first match there, with `…` where it was cut.
fn cut_round_match(line: &str, query: &Query) -> String {
    if line.len() <= LINE_MAX_BYTES {
        return line.to_owned();
    }
    let matched = query.ranges(line).first().map_or(0, |range| range.start);
    // Context kept before the match.
    let mut start = matched.saturating_sub(512);
    while !line.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (start + LINE_MAX_BYTES).min(line.len());
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.push_str(&line[start..end]);
    if end < line.len() {
        out.push('…');
    }
    out
}

/// A session a search over sessions looks through.
#[derive(Debug, Clone)]
pub(crate) struct SearchTarget {
    pub id: SessionId,
    pub title: String,
    /// `title` is a name the user gave, not the session's first prompt.
    pub named: bool,
    pub workdir: Option<String>,
    pub last_activity: DateTime<Utc>,
}

impl SearchTarget {
    /// A hit in this session: `item`, or the session itself for `None`.
    fn hit(&self, item: Option<ItemHit>) -> SessionHit {
        SessionHit {
            session: self.id,
            title: self.title.clone(),
            workdir: self.workdir.clone(),
            last_activity: self.last_activity,
            item,
        }
    }
}

/// What a search over sessions has found so far, taken one session at a
/// time: the sessions whose name or workdir matches, in the order they came,
/// and at most [`SEARCH_HITS_MAX`] item hits.
#[derive(Debug, Default)]
pub(crate) struct Gathering {
    sessions: Vec<SessionHit>,
    items: Vec<SessionHit>,
    more: bool,
    not_downloaded: usize,
    cut: usize,
}

impl Gathering {
    /// Takes `target`'s own hit when `query` matches the name the user gave
    /// it or its workdir. Returns whether its items are still wanted: once
    /// [`SEARCH_HITS_MAX`] item hits are in they are not, and more may match.
    pub(crate) fn take_session(&mut self, target: &SearchTarget, query: &Query) -> bool {
        let workdir_matches = target
            .workdir
            .as_deref()
            .is_some_and(|workdir| query.matches(workdir));
        // An unnamed session's title is its first prompt, already an item hit.
        if (target.named && query.matches(&target.title)) || workdir_matches {
            self.sessions.push(target.hit(None));
        }
        if self.items.len() >= SEARCH_HITS_MAX {
            self.more = true;
            return false;
        }
        true
    }

    /// Takes the items of `target`'s `timeline` that `found` holds, newest
    /// first, so the cap keeps each session's newest; `texts` are the blob
    /// texts `find` read. Counts the content it could not search.
    pub(crate) fn take_items(
        &mut self,
        target: &SearchTarget,
        timeline: &[TimelineItem],
        found: &TimelineFound,
        query: &Query,
        texts: &HashMap<BlobId, BlobText>,
    ) {
        self.not_downloaded += found.not_downloaded;
        self.cut += found.cut;
        for hit in found.hits.iter().rev() {
            if self.items.len() >= SEARCH_HITS_MAX {
                self.more = true;
                return;
            }
            let item = timeline
                .get(hit.index)
                .and_then(|item| item_hit(item, hit, query, texts));
            if let Some(item) = item {
                self.items.push(target.hit(Some(item)));
            }
        }
    }

    /// What was found: session hits first, then item hits newest first.
    pub(crate) fn finish(self) -> SessionsFound {
        let Gathering {
            mut sessions,
            mut items,
            more,
            not_downloaded,
            cut,
        } = self;
        items.sort_by_key(|hit| std::cmp::Reverse(hit.item.as_ref().map(|item| item.at)));
        sessions.extend(items);
        SessionsFound {
            hits: sessions,
            more,
            not_downloaded,
            cut,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use chrono::DateTime;

    use super::*;
    use crate::view::{
        BodyFormat, BodyView, CallId, CommandId, ContextId, DeviceId, DeviceRef, Outgoing, Seq,
        ToolApproval, ToolKind, ToolView,
    };

    /// The matching items' indices, no blob downloaded.
    fn indices(timeline: &[TimelineItem], query: &Query) -> Vec<usize> {
        find_in_timeline(timeline, query, &mut |_| panic!("nothing is downloaded"))
            .hits
            .iter()
            .map(|hit| hit.index)
            .collect()
    }

    fn logged(entry: Entry) -> TimelineItem {
        TimelineItem::Logged {
            parent: None,
            seq: Seq(1),
            at: DateTime::UNIX_EPOCH,
            context: ContextId::first_of(crate::view::SessionId::new()),
            entry,
        }
    }

    fn tool(outcome: ToolOutcome) -> ToolView {
        ToolView {
            subagent: None,
            call: CallId::new(),
            name: "Bash".into(),
            kind: ToolKind::Shell,
            title: "$ cargo test".into(),
            detail: Some("in crates/core".into()),
            body: Some(BodyView {
                format: BodyFormat::Text,
                preview: "cargo test --workspace".into(),
                lines: 1,
                full: None,
            }),
            input: None,
            approval: None,
            safety_check: None,
            safety_feedback: None,
            shell: None,
            outcome,
        }
    }

    fn done(status: &str, preview: &str) -> ToolOutcome {
        ToolOutcome::Done {
            is_error: true,
            status: Some(status.into()),
            preview: preview.into(),
            lines: 1,
            output: None,
            took: Duration::from_secs(1),
        }
    }

    #[test]
    fn case_is_ignored_unless_the_query_has_an_upper_case_letter() {
        let lower = Query::new("error");
        assert!(lower.ignores_case());
        assert_eq!(lower.ranges("Error, ERROR, error"), [0..5, 7..12, 14..19]);
        let upper = Query::new("Error");
        assert!(!upper.ignores_case());
        let ranges = upper.ranges("Error, ERROR, error");
        assert_eq!((ranges.len(), &ranges[0]), (1, &(0..5)));
    }

    #[test]
    fn an_empty_query_matches_nothing() {
        let query = Query::new("");
        assert!(query.ranges("anything").is_empty());
        assert!(
            indices(
                &[logged(Entry::AgentMessage {
                    text: "x".into(),
                    full: None,
                })],
                &query
            )
            .is_empty()
        );
    }

    #[test]
    fn ranges_are_byte_ranges_on_char_boundaries() {
        let text = "naïve Ünïcode, ÜNÏCODE";
        let ranges = Query::new("ünï").ranges(text);
        assert_eq!(ranges.len(), 2);
        for range in &ranges {
            assert_eq!(text[range.clone()].to_lowercase(), "ünï");
        }
        // A char that lower-cases to two is matched whole.
        let text = "aİb";
        let ranges = Query::new("i\u{307}b").ranges(text);
        assert_eq!((ranges.len(), &ranges[0]), (1, &(1..text.len())));
        assert_eq!(Query::new("i").ranges(text).len(), 1);
        // Matches do not overlap.
        assert_eq!(Query::new("aa").ranges("aaaa"), [0..2, 2..4]);
    }

    #[test]
    fn only_the_listed_non_ascii_chars_fold_to_ascii() {
        let folding: Vec<char> = (0..=u32::from(char::MAX))
            .filter_map(char::from_u32)
            .filter(|c| !c.is_ascii() && c.to_lowercase().any(|lower| lower.is_ascii()))
            .collect();
        assert_eq!(folding, FOLDS_TO_ASCII);
    }

    #[test]
    fn an_ascii_query_finds_what_folding_every_char_finds() {
        let texts = [
            "Error, ERROR, error",
            "naïve error ✓ ÉRROR erRor…",
            "aaaa",
            "\u{212A}elvin and kelvin",
            "\u{130}nfo, info",
            "",
            "e",
        ];
        for query in ["error", "aa", "kelvin", "i", "info", "e", "rr"] {
            let needle: Vec<char> = query.chars().collect();
            for text in texts {
                assert_eq!(
                    Query::new(query).ranges(text),
                    folded_ranges(text, &needle),
                    "{query:?} in {text:?}"
                );
            }
        }
        let kelvin = Query::new("kelvin").ranges("\u{212A}elvin");
        assert_eq!((kelvin.len(), &kelvin[0]), (1, &(0..8)));
    }

    #[test]
    fn every_field_is_searched() {
        let commands = CommandId::new();
        let timeline = vec![
            logged(Entry::UserMessage {
                command_id: commands,
                text: "find the user".into(),
                images: Vec::new(),
                from: DeviceRef {
                    id: DeviceId::new(),
                    name: None,
                    me: false,
                },
                outgoing: None,
                delivery: None,
            }),
            logged(Entry::AgentMessage {
                text: "an agent reply".into(),
                full: None,
            }),
            logged(Entry::AgentErrored {
                message: "rate limited".into(),
            }),
            logged(Entry::Tool(Box::new(tool(done("exit 101", "test failed"))))),
            logged(Entry::ToolCall {
                name: "Grep".into(),
                summary: "pattern TODO".into(),
                input: None,
            }),
            logged(Entry::ToolResult {
                summary: "3 files".into(),
                output: None,
            }),
            logged(Entry::Approval {
                id: crate::view::ApprovalId::new(),
                tool: "Write".into(),
                summary: "notes.md".into(),
                input: None,
                status: crate::view::ApprovalStatus::Pending,
                answer: None,
            }),
            logged(Entry::Interrupted),
            TimelineItem::Pending {
                command_id: CommandId::new(),
                context: ContextId::new(),
                text: "queued question".into(),
                images: Vec::new(),
                files: Vec::new(),
                outgoing: Outgoing::Queued,
                discardable: true,
                delivery: None,
            },
        ];
        let hit = |q: &str| indices(&timeline, &Query::new(q));
        assert_eq!(hit("user"), [0]);
        assert_eq!(hit("reply"), [1]);
        assert_eq!(hit("rate limited"), [2]);
        // Tool name, title, detail, body, status and output preview.
        for q in [
            "bash",
            "$ cargo",
            "crates/core",
            "--workspace",
            "exit 101",
            "failed",
        ] {
            assert_eq!(hit(q), [3], "{q}");
        }
        assert_eq!(hit("grep"), [4]);
        assert_eq!(hit("todo"), [4]);
        assert_eq!(hit("3 files"), [5]);
        assert_eq!(hit("notes.md"), [6]);
        assert_eq!(hit("interrupted"), Vec::<usize>::new());
        assert_eq!(hit("queued"), [8]);
        assert_eq!(hit("e"), [0, 1, 2, 3, 4, 5, 6, 8]);
    }

    #[test]
    fn an_adopted_entry_is_found_by_its_conversation_id() {
        let timeline = vec![
            logged(Entry::Adopted {
                conversation: "3f2a-91bc".into(),
            }),
            logged(Entry::Adopted {
                conversation: "7c00-aaaa".into(),
            }),
        ];
        let hit = |q: &str| indices(&timeline, &Query::new(q));
        assert_eq!(hit("91bc"), [0]);
        assert_eq!(hit("aaaa"), [1]);
        assert!(hit("zzzz").is_empty());
    }

    #[test]
    fn a_written_file_is_found_by_its_path() {
        let timeline = vec![
            logged(Entry::FileWritten {
                path: "docs/a.txt".into(),
                size: 1,
                replaced: false,
                by: DeviceRef {
                    id: DeviceId::new(),
                    name: None,
                    me: false,
                },
            }),
            // Control: an item without the path.
            logged(Entry::Renamed {
                name: Some("notes".into()),
                by: DeviceRef {
                    id: DeviceId::new(),
                    name: None,
                    me: false,
                },
            }),
        ];
        assert_eq!(indices(&timeline, &Query::new("docs/a.txt")), [0]);
        assert!(indices(&timeline, &Query::new("zzzz")).is_empty());
    }

    #[test]
    fn an_effort_entry_is_found_by_its_level() {
        let timeline = vec![
            logged(Entry::AgentSetting {
                setting: AgentSetting::Effort(Some(Effort::XHigh)),
                by: None,
                refused: None,
            }),
            logged(Entry::AgentSetting {
                setting: AgentSetting::Effort(Some(Effort::Low)),
                by: None,
                refused: Some("kept medium".into()),
            }),
        ];
        let hit = |q: &str| indices(&timeline, &Query::new(q));
        assert_eq!(hit("xhigh"), [0]);
        assert_eq!(hit("low"), [1]);
        assert_eq!(hit("kept"), [1]);
        assert!(hit("max").is_empty());
    }

    #[test]
    fn a_running_call_is_found_by_its_title() {
        let timeline = vec![logged(Entry::Tool(Box::new(tool(ToolOutcome::Running {
            since: DateTime::UNIX_EPOCH,
        }))))];
        assert_eq!(indices(&timeline, &Query::new("cargo test")), [0]);
        assert!(indices(&timeline, &Query::new("exit")).is_empty());
    }

    fn blob(state: BlobState) -> BlobView {
        BlobView {
            id: BlobId::new(),
            state,
            change: None,
            pending: None,
        }
    }

    fn result(output: BlobView) -> TimelineItem {
        logged(Entry::ToolResult {
            summary: "output".into(),
            output: Some(FullView::Blob(output)),
        })
    }

    #[test]
    fn an_inline_output_is_searched_as_text_at_hand() {
        let inline = |text: &str| Some(FullView::Inline(text.into()));
        let mut call = done("exit 0", "ok");
        if let ToolOutcome::Done { output, .. } = &mut call {
            *output = inline("ok\nnote for the model");
        }
        let timeline = vec![
            logged(Entry::Tool(Box::new(tool(call)))),
            logged(Entry::ToolResult {
                summary: "output".into(),
                output: inline("a lone note for the model"),
            }),
            // Control: the same words absent.
            logged(Entry::ToolResult {
                summary: "output".into(),
                output: inline("nothing here"),
            }),
        ];
        // Never through the blob callback: there is no blob.
        assert_eq!(
            indices(&timeline, &Query::new("note for the model")),
            [0, 1]
        );
        let found = find_in_timeline(&timeline, &Query::new("note"), &mut |_| None);
        assert_eq!((found.not_downloaded, found.cut), (0, 0));
    }

    #[test]
    fn a_long_messages_whole_text_is_searched_once_here() {
        let here = blob(BlobState::Available {
            path: "/data/blobs/m".into(),
        });
        let away = blob(BlobState::NotDownloaded { size: 40_000 });
        let timeline = vec![
            logged(Entry::AgentMessage {
                text: "# Report".into(),
                full: Some(FullView::Blob(here.clone())),
            }),
            logged(Entry::Imported {
                at: DateTime::UNIX_EPOCH,
                entry: ImportedEntry::UserMessage {
                    text: "log:".into(),
                    full: Some(FullView::Blob(away)),
                },
            }),
            // Control: a whole message without the words.
            logged(Entry::AgentMessage {
                text: "nothing".into(),
                full: None,
            }),
        ];
        let mut asked = Vec::new();
        let found = find_in_timeline(&timeline, &Query::new("deep finding"), &mut |view| {
            asked.push(view.id);
            Some(BlobText {
                text: "# Report\n\nthe deep finding\n".into(),
                cut: false,
            })
        });
        assert_eq!(asked, [here.id]);
        assert_eq!(found.not_downloaded, 1);
        assert_eq!(
            found.hits,
            [TimelineHit {
                index: 0,
                blob: Some(BlobLine {
                    id: here.id,
                    line: 2
                }),
            }]
        );
    }

    #[test]
    fn a_scan_stops_after_its_head_bytes_and_goes_on_to_the_same_hits() {
        let here = || {
            blob(BlobState::Available {
                path: "/data/blobs/x".into(),
            })
        };
        let said = |text: &str| {
            logged(Entry::AgentMessage {
                text: text.into(),
                full: None,
            })
        };
        let needles = [here(), here()];
        let timeline = vec![
            result(here()),
            result(needles[0].clone()),
            // Costs nothing: no head to read.
            said("a needle said"),
            result(blob(BlobState::NotDownloaded { size: 10 })),
            result(here()),
            result(needles[1].clone()),
            result(here()),
        ];
        // Ten bytes each.
        let mut read = |view: &BlobView| {
            Some(BlobText {
                text: if needles.iter().any(|needle| needle.id == view.id) {
                    "a needle!\n"
                } else {
                    "only hay\n\n"
                }
                .into(),
                cut: false,
            })
        };
        let query = Query::new("needle");

        let mut scan = TimelineScan::default();
        let mut stops = Vec::new();
        loop {
            let step = scan.advance(&timeline, &query, 20, &mut read);
            stops.push(scan.next);
            if step == ScanStep::Done {
                break;
            }
        }

        // Two heads a call; the items with none to read go with the call
        // that reaches them before its budget is spent.
        assert_eq!(stops, [2, 6, 7]);
        assert_eq!(
            *scan.found(),
            find_in_timeline(&timeline, &query, &mut read)
        );
        assert_eq!(
            scan.found()
                .hits
                .iter()
                .map(|hit| hit.index)
                .collect::<Vec<_>>(),
            [1, 2, 5]
        );
        assert_eq!(scan.found().not_downloaded, 1);
    }

    #[test]
    fn blob_callback_not_called_for_undownloaded_blobs() {
        let available = blob(BlobState::Available {
            path: "/data/blobs/x".into(),
        });
        let timeline = vec![
            result(blob(BlobState::NotDownloaded { size: 10 })),
            result(blob(BlobState::Requested { size: 10 })),
            result(blob(BlobState::Downloading {
                got: 1,
                size: 10,
                paused: Some(crate::view::Pause::Offline),
            })),
            result(blob(BlobState::Failed {
                size: 10,
                reason: "size mismatch".into(),
            })),
            result(available.clone()),
        ];
        let mut asked = Vec::new();
        let found = find_in_timeline(&timeline, &Query::new("needle"), &mut |view| {
            asked.push(view.id);
            Some(BlobText {
                text: "hay\nhay\nthe NEEDLE\n".into(),
                cut: false,
            })
        });
        assert_eq!(asked, [available.id]);
        assert_eq!(found.not_downloaded, 4);
        assert_eq!(found.cut, 0);
        assert_eq!(
            found.hits,
            [TimelineHit {
                index: 4,
                blob: Some(BlobLine {
                    id: available.id,
                    line: 2
                }),
            }]
        );
        // An empty query reads nothing and counts nothing.
        let found = find_in_timeline(&timeline, &Query::new(""), &mut |_| panic!("read"));
        assert_eq!(found, TimelineFound::default());
    }

    #[test]
    fn blob_content_is_searched_in_the_order_it_shows() {
        let path = || BlobState::Available {
            path: "/data/blobs/x".into(),
        };
        let (body, output, input) = (blob(path()), blob(path()), blob(path()));
        let mut view = tool(ToolOutcome::Done {
            is_error: false,
            status: None,
            preview: String::new(),
            lines: 40,
            output: Some(FullView::Blob(output.clone())),
            took: Duration::from_secs(1),
        });
        view.body.as_mut().unwrap().full = Some(FullView::Blob(body.clone()));
        // The whole input is not shown beside a body or an output.
        view.input = Some(FullView::Blob(input.clone()));
        let timeline = vec![logged(Entry::Tool(Box::new(view)))];
        let texts = [
            (body.id, "fn main() {}\n"),
            (output.id, "ok\nok\nwarning: unused\n"),
            (input.id, "warning"),
        ];
        let mut cut = |view: &BlobView| {
            let (_, text) = texts.iter().find(|(id, _)| *id == view.id).unwrap();
            Some(BlobText {
                text: (*text).into(),
                cut: view.id == output.id,
            })
        };
        let found = find_in_timeline(&timeline, &Query::new("Warning"), &mut cut);
        assert!(found.hits.is_empty(), "case matches: {found:?}");
        let found = find_in_timeline(&timeline, &Query::new("warning"), &mut cut);
        assert_eq!(
            found.hits[0].blob,
            Some(BlobLine {
                id: output.id,
                line: 2
            })
        );
        assert_eq!((found.not_downloaded, found.cut), (0, 1));
        // A match in the view's own text has no blob line.
        let found = find_in_timeline(&timeline, &Query::new("cargo"), &mut cut);
        assert_eq!(found.hits[0].blob, None);
        // An unreadable blob is skipped.
        let found = find_in_timeline(&timeline, &Query::new("warning"), &mut |_| None);
        assert!(found.hits.is_empty());
    }

    #[test]
    fn an_approvals_own_input_is_searched_when_it_differs() {
        let path = || BlobState::Available {
            path: "/data/blobs/x".into(),
        };
        let (input, asked) = (blob(path()), blob(path()));
        let approval = |own: &BlobView| ToolApproval {
            id: crate::view::ApprovalId::new(),
            question: false,
            status: crate::view::ApprovalStatus::Pending,
            answer: None,
            input: Some(FullView::Blob(own.clone())),
        };
        let mut view = tool(ToolOutcome::Running {
            since: DateTime::UNIX_EPOCH,
        });
        view.body = None;
        view.input = Some(FullView::Blob(input.clone()));
        view.approval = Some(approval(&asked));
        let texts = [(input.id, "rm -rf build\n"), (asked.id, "rm -rf /\n")];
        let mut read = |view: &BlobView| {
            let (_, text) = texts.iter().find(|(id, _)| *id == view.id).unwrap();
            Some(BlobText {
                text: (*text).into(),
                cut: false,
            })
        };
        let timeline = vec![logged(Entry::Tool(Box::new(view.clone())))];
        let found = find_in_timeline(&timeline, &Query::new("rm -rf /"), &mut read);
        assert_eq!(
            found.hits[0].blob,
            Some(BlobLine {
                id: asked.id,
                line: 0
            })
        );
        // The call's own input blob over again is not searched twice.
        view.approval = Some(approval(&input));
        assert_eq!(entry_blobs(&Entry::Tool(Box::new(view))), vec![&input]);
    }

    #[test]
    fn first_line_counts_lines_either_way() {
        let text = "one\ntwo\nThree\nthree";
        assert_eq!(Query::new("three").first_line(text), Some(2));
        assert_eq!(Query::new("three").first_line("x\r\nthree"), Some(1));
        assert_eq!(Query::new("Three").first_line(text), Some(2));
        assert_eq!(Query::new("tHree").first_line(text), None);
        assert_eq!(Query::new("").first_line(text), None);
    }

    fn target(title: &str, named: bool, workdir: &str) -> SearchTarget {
        SearchTarget {
            id: crate::view::SessionId::new(),
            title: title.into(),
            named,
            workdir: Some(workdir.into()),
            last_activity: DateTime::UNIX_EPOCH,
        }
    }

    /// Agent messages saying `texts`, the `n`th at `n` seconds.
    fn said(texts: &[&str]) -> Vec<TimelineItem> {
        (0..)
            .zip(texts)
            .map(|(n, text)| TimelineItem::Logged {
                parent: None,
                seq: Seq(n + 1),
                at: DateTime::from_timestamp(i64::try_from(n).unwrap(), 0).unwrap(),
                context: ContextId::first_of(crate::view::SessionId::new()),
                entry: Entry::AgentMessage {
                    text: (*text).into(),
                    full: None,
                },
            })
            .collect()
    }

    /// Takes `target` with the items of `timeline` `query` matches.
    fn take(
        gathering: &mut Gathering,
        target: &SearchTarget,
        timeline: &[TimelineItem],
        query: &Query,
    ) {
        if gathering.take_session(target, query) {
            let found = find_in_timeline(timeline, query, &mut |_| None);
            gathering.take_items(target, timeline, &found, query, &HashMap::new());
        }
    }

    fn lines(found: &SessionsFound) -> Vec<Option<&str>> {
        found
            .hits
            .iter()
            .map(|hit| hit.item.as_ref().map(|item| item.line.as_str()))
            .collect()
    }

    #[test]
    fn sessions_come_first_then_items_newest_first() {
        let fox = Query::new("fox");
        let named = target("Fox den", true, "/srv/a");
        let unnamed = target("fox asked", false, "/srv/b");
        let mut gathering = Gathering::default();
        take(
            &mut gathering,
            &named,
            &said(&["a fox", "no", "two fox"]),
            &fox,
        );
        take(
            &mut gathering,
            &unnamed,
            &said(&["fox asked", "fox again"]),
            &fox,
        );
        let found = gathering.finish();

        // An unnamed session's title is its first prompt: no session hit.
        assert_eq!(found.hits[0].session, named.id);
        assert_eq!(
            lines(&found),
            [
                None,
                Some("two fox"),
                Some("fox again"),
                Some("a fox"),
                Some("fox asked")
            ]
        );
        assert!(!found.more);
    }

    #[test]
    fn the_cap_keeps_each_sessions_newest_items_and_says_more_may_match() {
        let fox = Query::new("fox");
        let many: Vec<String> = (0..SEARCH_HITS_MAX).map(|n| format!("fox {n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let first = target("one", false, "/srv/a");
        let mut gathering = Gathering::default();
        take(&mut gathering, &first, &said(&many), &fox);
        assert!(!gathering.more, "exactly at the cap, nothing was left out");

        let second = target("two", false, "/srv/fox");
        assert!(
            !gathering.take_session(&second, &fox),
            "its items are not wanted"
        );
        let found = gathering.finish();
        assert!(found.more);
        assert_eq!(found.hits.len(), SEARCH_HITS_MAX + 1);
        assert_eq!(
            found.hits[0].session, second.id,
            "its workdir still matches"
        );
        let newest = format!("fox {}", SEARCH_HITS_MAX - 1);
        assert_eq!(lines(&found)[1], Some(newest.as_str()));
    }

    #[test]
    fn a_session_past_the_cap_keeps_its_newest_items() {
        let fox = Query::new("fox");
        let many: Vec<String> = (0..SEARCH_HITS_MAX - 1)
            .map(|n| format!("fox {n}"))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let mut gathering = Gathering::default();
        take(
            &mut gathering,
            &target("one", false, "/srv/a"),
            &said(&many),
            &fox,
        );
        take(
            &mut gathering,
            &target("two", false, "/srv/b"),
            &said(&["old fox", "new fox"]),
            &fox,
        );
        let found = gathering.finish();
        assert!(found.more);
        assert_eq!(found.hits.len(), SEARCH_HITS_MAX);
        assert!(lines(&found).contains(&Some("new fox")));
        assert!(!lines(&found).contains(&Some("old fox")));
    }
}

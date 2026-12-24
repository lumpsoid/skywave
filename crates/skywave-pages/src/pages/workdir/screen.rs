//! The page's screen from the replica's [`WorkdirView`]: what each pane lists,
//! worded with [`skywave_present::workdir`]. Names, paths and reasons are the
//! server's text, so each goes through [`clean_line`]; a `path` an intent sends
//! back stays as the server named it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use skywave_present::format::{bytes, download_state};
use skywave_present::sections::change_note;
use skywave_present::text::clean_line;
use skywave_present::workdir::{
    NOT_FETCHED, change_label, change_mark, changes_capped, changes_wording, commit_time_label,
    counts_label, diff_wording, entry_detail, entry_name, fetch_label, file_wording, head_label,
    list_truncated, list_wording, log_capped, log_label, log_wording, sorted_entries, taken_label,
};
use skywave_proto::{LogResult, WriteFileResult};
use skywave_replica::engine::upload::UploadRefusal;
use skywave_replica::workdir::PushOutcome;
use skywave_replica::{
    BlobId, BlobState, BlobView, ChangedFile, ChangesResult, ContentHash, EntryKind, FileBody,
    FileChange, FileResult, LinkTarget, ListResult, PushState, SessionId, WorkdirBody,
    WorkdirDownload, WorkdirFetch, WorkdirPane, WorkdirPush, WorkdirView,
};

use super::{OpenFile, PushProposal, Text, file_name};
use crate::pieces::BlobFacts;

/// What the page shows of its session's workdir.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkdirScreen {
    pub session: SessionId,
    pub title: String,
    pub workdir: Option<String>,
    pub pane: WorkdirPane,
    /// The directory a file is pushed into unless the user says otherwise.
    pub last_dir: String,
    /// Back stays on the page; elsewhere it closes it.
    pub can_go_back: bool,
    /// Up is offered: a directory with one above it, which back shows.
    pub can_go_up: bool,
    /// What the pane shows and when it was read: `main @ 1a2b3c4 · taken
    /// 14:02:11`, `M src/a.rs  +1 −2`.
    pub header: String,
    /// Where the pane's read stands, unless it is idle.
    pub fetch: Option<Fetch>,
    pub body: PaneBody,
    /// Said under the rows: more than were listed.
    pub note: Option<String>,
    /// The files asked for download, sorted by path, on every pane.
    pub downloads: Vec<DownloadRow>,
    /// The device files pushed, sorted by path, on every pane.
    pub pushes: Vec<PushRow>,
    /// The file the user's last intent opened.
    pub opened: Option<OpenFile>,
    /// Where the file the user's last intent picked would land.
    pub push_proposal: Option<PushProposal>,
}

/// What the pane shows under its header: the rows of its kind, the diff or
/// file, or what it says instead. One at a time, as one pane shows.
#[derive(Debug, Clone, PartialEq)]
pub enum PaneBody {
    /// Nothing yet: the fetch label says it is loading, or the blob of a
    /// diff or file is not known.
    Nothing,
    /// What the pane says instead of its rows or content.
    Said(String),
    Changes(Vec<ChangeRow>),
    /// Newest first.
    Commits(Vec<CommitRow>),
    /// Directories first.
    Entries(Vec<EntryRow>),
    /// The diff or file shown.
    Content(Box<Content>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetch {
    pub label: String,
    pub failed: bool,
}

/// One changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRow {
    pub change: FileChange,
    /// As `git status --short` marks it.
    pub mark: char,
    pub change_label: &'static str,
    pub path_label: String,
    pub path: String,
    /// A rename's old path.
    pub from: Option<String>,
    pub counts: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRow {
    pub short: String,
    pub subject: String,
    pub author: String,
    /// `None` when the commit has no usable date.
    pub age: Option<String>,
}

/// One directory entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRow {
    pub name: String,
    pub detail: Option<String>,
    /// What a tap shows: a directory, or a file, whose answer says what it is
    /// when it is none.
    pub opens: WorkdirPane,
}

/// The diff or file shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub blob: BlobFacts,
    /// The file on this device, once downloaded.
    pub local_path: Option<PathBuf>,
    /// Its text, or why it could not be read; `None` until it is here.
    pub text: Option<Result<Arc<Text>, String>>,
}

/// A workdir file asked for download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRow {
    pub path: String,
    /// The file's name, which the head opens and saves it under.
    pub name: String,
    pub label: String,
    pub blob: Option<BlobFacts>,
    pub stage: DownloadStage,
}

/// Where a download stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadStage {
    /// Not asked yet, or a blob not downloaded: its facts say whether it can
    /// be.
    Waiting,
    /// Asked, or downloading: it can be cancelled.
    Running,
    /// It can be tried again.
    Failed,
    /// On this device, at this path.
    Here(PathBuf),
}

impl DownloadStage {
    /// The download can be cancelled: it is asked for or under way.
    pub fn can_cancel(&self) -> bool {
        matches!(self, DownloadStage::Running)
    }

    /// The download failed, and can be tried again.
    pub fn failed(&self) -> bool {
        matches!(self, DownloadStage::Failed)
    }

    /// The file, once on this device.
    pub fn file(&self) -> Option<&Path> {
        match self {
            DownloadStage::Here(path) => Some(path),
            DownloadStage::Waiting | DownloadStage::Running | DownloadStage::Failed => None,
        }
    }
}

/// A device file pushed into the workdir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushRow {
    pub path: String,
    pub source: PathBuf,
    /// The device file's name.
    pub name: String,
    pub label: String,
    pub stage: PushStage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushStage {
    /// It can be cancelled.
    Sending,
    Done,
    /// Another file is at the path: this is its hash, to replace it with.
    Exists(ContentHash),
    /// It can be tried again.
    Failed,
}

impl PushStage {
    /// The push can be cancelled: it is still sending.
    pub fn can_cancel(self) -> bool {
        matches!(self, PushStage::Sending)
    }

    /// The push failed, and can be tried again.
    pub fn failed(self) -> bool {
        matches!(self, PushStage::Failed)
    }

    /// The hash of the file already at the path, to replace it with.
    pub fn existing(self) -> Option<ContentHash> {
        match self {
            PushStage::Exists(there) => Some(there),
            PushStage::Sending | PushStage::Done | PushStage::Failed => None,
        }
    }
}

/// The pane back leads to from `pane`; `None` where back leaves the page.
pub(super) fn up(pane: &WorkdirPane) -> Option<WorkdirPane> {
    let parent = |path: &str| WorkdirPane::Dir {
        path: path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned(),
    };
    match pane {
        WorkdirPane::File { path } => Some(parent(path)),
        WorkdirPane::Dir { path } if !path.is_empty() => Some(parent(path)),
        WorkdirPane::Diff { .. } => Some(WorkdirPane::Changes),
        WorkdirPane::Changes | WorkdirPane::Commits | WorkdirPane::Dir { .. } => None,
    }
}

/// The blob a diff or file pane shows, if it has one.
pub(super) fn shown_blob(view: &WorkdirView) -> Option<&BlobView> {
    match &view.body {
        WorkdirBody::Diff { blob, .. } | WorkdirBody::File { blob, .. } => blob.as_ref(),
        WorkdirBody::Nothing
        | WorkdirBody::Changes(_)
        | WorkdirBody::Log(_)
        | WorkdirBody::Dir(_) => None,
    }
}

/// Whether the pane or a download shows `blob`.
pub(super) fn shows_blob(view: &WorkdirView, blob: BlobId) -> bool {
    let downloads = view.downloads.iter().filter_map(|d| d.blob.as_ref());
    shown_blob(view)
        .into_iter()
        .chain(downloads)
        .any(|shown| shown.id == blob)
}

pub(super) fn screen(
    view: &WorkdirView,
    text: Option<Result<Arc<Text>, String>>,
    (opened, push_proposal): (Option<OpenFile>, Option<PushProposal>),
    now: DateTime<Utc>,
) -> WorkdirScreen {
    let mut screen = WorkdirScreen {
        session: view.session,
        title: clean_line(&view.title),
        workdir: view.workdir.as_deref().map(clean_line),
        pane: view.pane.clone(),
        last_dir: view.last_dir.clone(),
        can_go_back: up(&view.pane).is_some(),
        can_go_up: matches!(view.pane, WorkdirPane::Dir { .. }) && up(&view.pane).is_some(),
        header: header(view, now),
        fetch: fetch_label(&view.fetch).map(|label| Fetch {
            label: clean_line(&label),
            failed: matches!(view.fetch, WorkdirFetch::Failed(_)),
        }),
        body: PaneBody::Nothing,
        note: None,
        downloads: view.downloads.iter().map(download_row).collect(),
        pushes: view.pushes.iter().map(push_row).collect(),
        opened,
        push_proposal,
    };
    let content = || match shown_blob(view) {
        Some(blob) => PaneBody::Content(Box::new(Content {
            blob: BlobFacts::of(blob),
            local_path: match &blob.state {
                BlobState::Available { path } => Some(path.clone()),
                BlobState::NotDownloaded { .. }
                | BlobState::Requested { .. }
                | BlobState::Downloading { .. }
                | BlobState::Failed { .. } => None,
            },
            text,
        })),
        None => PaneBody::Nothing,
    };
    // Each wording is `None` exactly when there are rows or content to show.
    let (said, body) = match &view.body {
        // The fetch label says it is loading.
        WorkdirBody::Nothing => (
            (view.fetch != WorkdirFetch::Loading).then(|| NOT_FETCHED.to_owned()),
            PaneBody::Nothing,
        ),
        WorkdirBody::Changes(result) => {
            let rows = match result {
                ChangesResult::Changes(set) => {
                    screen.note = changes_capped(set);
                    PaneBody::Changes(set.files.iter().map(change_row).collect())
                }
                ChangesResult::NotGit
                | ChangesResult::Failed { .. }
                | ChangesResult::UnknownSession
                | ChangesResult::WorkdirGone => PaneBody::Nothing,
            };
            (changes_wording(result), rows)
        }
        WorkdirBody::Log(result) => {
            let rows = match result {
                LogResult::Log(log) => {
                    screen.note = log_capped(log);
                    PaneBody::Commits(
                        log.commits
                            .iter()
                            .map(|commit| CommitRow {
                                short: clean_line(&commit.short),
                                subject: clean_line(&commit.subject),
                                author: clean_line(&commit.author),
                                age: commit_time_label(commit, now),
                            })
                            .collect(),
                    )
                }
                LogResult::NotGit
                | LogResult::Failed { .. }
                | LogResult::UnknownSession
                | LogResult::WorkdirGone => PaneBody::Nothing,
            };
            (log_wording(result), rows)
        }
        WorkdirBody::Dir(result) => {
            screen.note = list_truncated(result);
            let rows = match result {
                ListResult::Listed { path, entries, .. } => PaneBody::Entries(
                    sorted_entries(entries)
                        .into_iter()
                        .map(|entry| EntryRow {
                            name: clean_line(&entry_name(entry)),
                            detail: entry_detail(entry),
                            opens: opens(&entry.kind, join(path, &entry.name)),
                        })
                        .collect(),
                ),
                ListResult::NotADirectory
                | ListResult::UnknownSession
                | ListResult::WorkdirGone
                | ListResult::NotAllowed
                | ListResult::NotFound => PaneBody::Nothing,
            };
            (list_wording(result), rows)
        }
        WorkdirBody::Diff { file, .. } => (diff_wording(file.as_ref()), content()),
        WorkdirBody::File { result, .. } => (file_wording(result), content()),
    };
    screen.body = said.map_or(body, PaneBody::Said);
    screen
}

/// What tests read of the body, whichever it is.
#[cfg(test)]
impl WorkdirScreen {
    pub(super) fn wording(&self) -> Option<&str> {
        if let PaneBody::Said(said) = &self.body {
            Some(said)
        } else {
            None
        }
    }

    pub(super) fn changes(&self) -> &[ChangeRow] {
        if let PaneBody::Changes(rows) = &self.body {
            rows
        } else {
            &[]
        }
    }

    pub(super) fn commits(&self) -> &[CommitRow] {
        if let PaneBody::Commits(rows) = &self.body {
            rows
        } else {
            &[]
        }
    }

    pub(super) fn entries(&self) -> &[EntryRow] {
        if let PaneBody::Entries(rows) = &self.body {
            rows
        } else {
            &[]
        }
    }

    pub(super) fn content(&self) -> Option<&Content> {
        if let PaneBody::Content(content) = &self.body {
            Some(content)
        } else {
            None
        }
    }
}

fn opens(kind: &EntryKind, path: String) -> WorkdirPane {
    match kind {
        EntryKind::Dir
        | EntryKind::Link {
            to: LinkTarget::Dir,
        } => WorkdirPane::Dir { path },
        EntryKind::File
        | EntryKind::Other
        | EntryKind::Link {
            to: LinkTarget::File | LinkTarget::Outside | LinkTarget::Dangling,
        } => WorkdirPane::File { path },
    }
}

/// What the pane shows, and when it was read.
fn header(view: &WorkdirView, now: DateTime<Utc>) -> String {
    let (what, at) = match &view.pane {
        WorkdirPane::Changes => {
            if let WorkdirBody::Changes(ChangesResult::Changes(set)) = &view.body {
                (head_label(set), Some(set.at))
            } else {
                ("Changes".to_owned(), None)
            }
        }
        WorkdirPane::Commits => {
            if let WorkdirBody::Log(LogResult::Log(log)) = &view.body {
                (log_label(log), Some(log.at))
            } else {
                ("Commits".to_owned(), None)
            }
        }
        WorkdirPane::Diff { path, untracked } => {
            let file = if let WorkdirBody::Diff { file, .. } = &view.body {
                file.as_ref()
            } else {
                None
            };
            (diff_header(path, *untracked, file), None)
        }
        WorkdirPane::Dir { path } => {
            let at = if let WorkdirBody::Dir(ListResult::Listed { at, .. }) = &view.body {
                Some(*at)
            } else {
                None
            };
            (format!("./{path}"), at)
        }
        WorkdirPane::File { path } => {
            if let WorkdirBody::File {
                result: FileResult::File { at, size, .. },
                ..
            } = &view.body
            {
                (format!("{path}  {}", bytes(*size)), Some(*at))
            } else {
                (path.clone(), None)
            }
        }
    };
    let header = match at {
        Some(at) => format!("{what} · {}", taken_label(at, now)),
        None => what,
    };
    clean_line(&header)
}

/// `R b.rs (from a.rs)  +1 −2`; `file` is `None` until the changes are read.
fn diff_header(path: &str, untracked: bool, file: Option<&ChangedFile>) -> String {
    let unread = if untracked {
        FileChange::Untracked
    } else {
        FileChange::Modified
    };
    let change = file.map_or(unread, |file| file.change);
    let mut what = format!("{} {path}", change_mark(change));
    if let Some(from) = file.and_then(|file| file.from.as_ref()) {
        what.push_str(&format!(" (from {from})"));
    }
    if let Some(counts) = file.and_then(counts_label) {
        what.push_str(&format!("  {counts}"));
    }
    what
}

fn change_row(file: &ChangedFile) -> ChangeRow {
    ChangeRow {
        change: file.change,
        mark: change_mark(file.change),
        change_label: change_label(file.change),
        path_label: clean_line(&file.path),
        path: file.path.clone(),
        from: file.from.as_deref().map(clean_line),
        counts: counts_label(file),
    }
}

/// Where a download's ask stands, else where its content's does.
fn download_row(download: &WorkdirDownload) -> DownloadRow {
    let mut row = DownloadRow {
        path: download.path.clone(),
        name: download
            .path
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned(),
        label: String::new(),
        blob: None,
        stage: DownloadStage::Waiting,
    };
    let label = match (&download.fetch, &download.result, &download.blob) {
        (WorkdirFetch::Loading, _, _) => {
            row.stage = DownloadStage::Running;
            "Asking the server\u{2026}".to_owned()
        }
        (WorkdirFetch::Failed(reason), _, _) => {
            row.stage = DownloadStage::Failed;
            format!("Download failed: {reason}")
        }
        (WorkdirFetch::Idle, None, _) => "Not asked yet.".to_owned(),
        (WorkdirFetch::Idle, Some(_), Some(blob)) => {
            row.stage = match &blob.state {
                BlobState::Available { path } => DownloadStage::Here(path.clone()),
                BlobState::Failed { .. } => DownloadStage::Failed,
                BlobState::Requested { .. } | BlobState::Downloading { .. } => {
                    DownloadStage::Running
                }
                BlobState::NotDownloaded { .. } => DownloadStage::Waiting,
            };
            row.blob = Some(BlobFacts::of(blob));
            let state = download_state(&blob.state);
            match change_note(blob) {
                Some(note) => format!("{state} \u{b7} {note}"),
                None => state,
            }
        }
        (WorkdirFetch::Idle, Some(result), None) => {
            row.stage = DownloadStage::Failed;
            match result {
                FileResult::File {
                    content: FileBody::TooLarge,
                    size,
                    ..
                } => format!("Too large to download: {}", bytes(*size)),
                other => file_wording(other).unwrap_or_else(|| "Cannot download.".to_owned()),
            }
        }
    };
    row.label = clean_line(&label);
    row
}

fn push_row(push: &WorkdirPush) -> PushRow {
    let (label, stage) = match &push.state {
        PushState::Pushing => ("Sending\u{2026}".to_owned(), PushStage::Sending),
        PushState::Failed(reason) => (format!("Push failed: {reason}"), PushStage::Failed),
        PushState::Done(PushOutcome::Unreadable { reason }) => {
            (format!("Cannot read the file: {reason}"), PushStage::Failed)
        }
        PushState::Done(PushOutcome::UploadRefused(UploadRefusal::TooLarge)) => {
            ("Too large to send".to_owned(), PushStage::Failed)
        }
        PushState::Done(
            PushOutcome::UploadRefused(UploadRefusal::DiskLow)
            | PushOutcome::Written(WriteFileResult::DiskLow),
        ) => ("The server's disk is low".to_owned(), PushStage::Failed),
        PushState::Done(PushOutcome::UploadRefused(UploadRefusal::HashMismatch)) => (
            "The file changed while it was sent".to_owned(),
            PushStage::Failed,
        ),
        PushState::Done(PushOutcome::UploadGaveUp) => (
            "The server kept losing the upload: nothing written. Retry sends it again.".to_owned(),
            PushStage::Failed,
        ),
        PushState::Done(PushOutcome::Cancelled) => (
            "Cancelled before writing: nothing written. Retry resumes the upload.".to_owned(),
            PushStage::Failed,
        ),
        PushState::Done(PushOutcome::Written(WriteFileResult::Written { size, .. })) => {
            (format!("Written \u{b7} {}", bytes(*size)), PushStage::Done)
        }
        PushState::Done(PushOutcome::Written(WriteFileResult::Same { .. })) => {
            ("Already there".to_owned(), PushStage::Done)
        }
        PushState::Done(PushOutcome::Written(WriteFileResult::Exists { sha256, size })) => (
            format!("A file is already there ({})", bytes(*size)),
            PushStage::Exists(*sha256),
        ),
        PushState::Done(PushOutcome::Written(WriteFileResult::NotStaged)) => {
            ("The upload was lost".to_owned(), PushStage::Failed)
        }
        PushState::Done(PushOutcome::Written(WriteFileResult::IsADirectory)) => {
            ("A directory is there".to_owned(), PushStage::Failed)
        }
        PushState::Done(PushOutcome::Written(WriteFileResult::NotAFile)) => (
            "Something other than a file is there".to_owned(),
            PushStage::Failed,
        ),
        PushState::Done(PushOutcome::Written(WriteFileResult::UnknownSession)) => {
            ("The session is gone".to_owned(), PushStage::Failed)
        }
        PushState::Done(PushOutcome::Written(WriteFileResult::WorkdirGone)) => {
            ("The workdir is gone".to_owned(), PushStage::Failed)
        }
        PushState::Done(PushOutcome::Written(WriteFileResult::NotAllowed)) => {
            ("Not allowed there".to_owned(), PushStage::Failed)
        }
        PushState::Done(PushOutcome::Written(WriteFileResult::NotFound)) => {
            ("Its folder does not exist".to_owned(), PushStage::Failed)
        }
    };
    PushRow {
        path: push.path.clone(),
        source: push.source.clone(),
        name: file_name(&push.source),
        label: clean_line(&label),
        stage,
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::{Duration, TimeZone};
    use skywave_proto::{BlobRef, Commit, CommitLog, Seq};

    use super::*;

    fn taken() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 31, 12, 0, 0).unwrap()
    }

    fn view(pane: WorkdirPane, fetch: WorkdirFetch, body: WorkdirBody) -> WorkdirView {
        WorkdirView {
            session: SessionId::new(),
            title: "fix the build".into(),
            workdir: Some("/srv/work".into()),
            pane,
            last_dir: "src".into(),
            fetch,
            body,
            downloads: Vec::new(),
            pushes: Vec::new(),
        }
    }

    /// The screen of `view` an hour after [`taken`].
    fn shown(view: &WorkdirView) -> WorkdirScreen {
        screen(view, None, (None, None), taken() + Duration::hours(1))
    }

    fn log(commits: Vec<Commit>, more: bool) -> WorkdirBody {
        WorkdirBody::Log(LogResult::Log(CommitLog {
            at: taken(),
            branch: Some("main".into()),
            commits,
            more,
        }))
    }

    #[test]
    fn the_commits_pane_lists_the_newest_first_with_their_ages() {
        let commit = |short: &str, author: &str, time, subject: &str| Commit {
            sha: format!("{short}00000"),
            short: short.into(),
            author: author.into(),
            time,
            subject: subject.into(),
        };
        let commits = vec![
            commit(
                "a1b2c3d",
                "Ada",
                Some(taken() - Duration::hours(3)),
                "Add the log",
            ),
            commit("e4f5a6b", "Zoë", None, "First"),
        ];
        let body = log(commits, true);
        let screen = shown(&view(WorkdirPane::Commits, WorkdirFetch::Idle, body));
        assert_eq!(screen.header, "main · taken 12:00:00");
        assert_eq!(screen.wording(), None);
        assert_eq!(
            screen.note.as_deref(),
            Some("Showing the newest 2 commits.")
        );
        let row = |short: &str, subject: &str, author: &str, age: Option<&str>| CommitRow {
            short: short.into(),
            subject: subject.into(),
            author: author.into(),
            age: age.map(Into::into),
        };
        assert_eq!(
            screen.commits(),
            [
                row("a1b2c3d", "Add the log", "Ada", Some("4 h ago")),
                row("e4f5a6b", "First", "Zoë", None),
            ]
        );
    }

    #[test]
    fn a_read_that_brought_nothing_to_list_says_why() {
        let worded = |pane, fetch, body| {
            let screen = shown(&view(pane, fetch, body));
            assert_eq!(screen.content(), None);
            (screen.wording().map(str::to_owned), screen.header)
        };
        let boom = LogResult::Failed {
            reason: "boom".into(),
        };
        let not_git = "Not a git repository. Browse the files under Files.";
        let cases = [
            (
                WorkdirPane::Commits,
                log(Vec::new(), false),
                "No commits yet.",
                "main · taken 12:00:00",
            ),
            (
                WorkdirPane::Commits,
                WorkdirBody::Log(boom),
                "git failed: boom",
                "Commits",
            ),
            (
                WorkdirPane::Changes,
                WorkdirBody::Changes(ChangesResult::NotGit),
                not_git,
                "Changes",
            ),
            (
                WorkdirPane::Changes,
                WorkdirBody::Nothing,
                NOT_FETCHED,
                "Changes",
            ),
        ];
        for (pane, body, wording, header) in cases {
            assert_eq!(
                worded(pane, WorkdirFetch::Idle, body),
                (Some(wording.to_owned()), header.to_owned())
            );
        }

        let diff = WorkdirPane::Diff {
            path: "a.txt".into(),
            untracked: true,
        };
        let gone = WorkdirBody::Diff {
            file: None,
            blob: None,
        };
        let (wording, header) = worded(diff, WorkdirFetch::Idle, gone);
        assert!(wording.unwrap().contains("no longer in the changes"));
        assert_eq!(header, "? a.txt");
    }

    #[test]
    fn a_failed_read_is_said_beside_what_was_read_before() {
        let failed = WorkdirFetch::Failed("offline".into());
        let screen = shown(&view(WorkdirPane::Commits, failed, log(Vec::new(), false)));
        assert_eq!(
            screen.fetch,
            Some(Fetch {
                label: "Refresh failed: offline".into(),
                failed: true,
            })
        );
        assert!(screen.wording().is_some());
    }

    #[test]
    fn each_download_says_where_it_stands_and_what_can_be_done() {
        let download = |path: &str, fetch, result, blob| WorkdirDownload {
            path: path.into(),
            asked: 1,
            fetch,
            result,
            blob,
        };
        let file = |content| {
            Some(FileResult::File {
                at: taken(),
                path: "x".into(),
                size: 200 * 1024 * 1024,
                content,
            })
        };
        let with_blob = |path: &str, state| {
            let id = BlobId::new();
            let content = FileBody::Blob(BlobRef {
                id,
                size: 4096,
                sha256: ContentHash::of(b""),
            });
            let blob = BlobView {
                id,
                state,
                change: None,
                pending: None,
            };
            download(path, WorkdirFetch::Idle, file(content), Some(blob))
        };
        let here = PathBuf::from("/data/blob");
        let mut view = view(
            WorkdirPane::Changes,
            WorkdirFetch::Idle,
            WorkdirBody::Nothing,
        );
        view.downloads = vec![
            download("a", WorkdirFetch::Loading, None, None),
            download("b", WorkdirFetch::Failed("timed out".into()), None, None),
            download("c", WorkdirFetch::Idle, file(FileBody::TooLarge), None),
            with_blob(
                "d",
                BlobState::Downloading {
                    got: 1024,
                    size: 4096,
                    paused: None,
                },
            ),
            with_blob("e", BlobState::Available { path: here.clone() }),
        ];
        let rows: Vec<_> = shown(&view)
            .downloads
            .into_iter()
            .map(|row| (row.label, row.stage))
            .collect();
        let row = |label: &str, stage| (label.to_owned(), stage);
        assert_eq!(
            rows,
            [
                row("Asking the server…", DownloadStage::Running),
                row("Download failed: timed out", DownloadStage::Failed),
                row("Too large to download: 200.0 MiB", DownloadStage::Failed),
                row(
                    "downloading · 1.0 KiB of 4.0 KiB (25%)",
                    DownloadStage::Running
                ),
                row("downloaded", DownloadStage::Here(here)),
            ]
        );
    }

    #[test]
    fn each_push_says_where_it_stands_and_what_can_be_done() {
        let written = |result| PushState::Done(PushOutcome::Written(result));
        let old = ContentHash::of(b"old");
        let cases = [
            (PushState::Pushing, "Sending…", PushStage::Sending),
            (
                PushState::Failed("timed out".into()),
                "Push failed: timed out",
                PushStage::Failed,
            ),
            (
                written(WriteFileResult::Written {
                    path: "x".into(),
                    size: 2048,
                    seq: Seq(7),
                }),
                "Written · 2.0 KiB",
                PushStage::Done,
            ),
            (
                written(WriteFileResult::Same {
                    path: "x".into(),
                    size: 1,
                }),
                "Already there",
                PushStage::Done,
            ),
            (
                written(WriteFileResult::Exists {
                    sha256: old,
                    size: 3,
                }),
                "A file is already there (3 B)",
                PushStage::Exists(old),
            ),
            (
                PushState::Done(PushOutcome::UploadRefused(UploadRefusal::TooLarge)),
                "Too large to send",
                PushStage::Failed,
            ),
            (
                PushState::Done(PushOutcome::Unreadable {
                    reason: "gone".into(),
                }),
                "Cannot read the file: gone",
                PushStage::Failed,
            ),
            (
                PushState::Done(PushOutcome::Cancelled),
                "Cancelled before writing: nothing written. Retry resumes the upload.",
                PushStage::Failed,
            ),
        ];
        for (state, label, stage) in cases {
            let row = push_row(&WorkdirPush {
                path: "x".into(),
                source: "/home/me/x".into(),
                state,
            });
            assert_eq!((row.label.as_str(), row.stage), (label, stage));
        }
    }

    #[test]
    fn a_download_and_a_push_name_their_file() {
        let download = download_row(&WorkdirDownload {
            path: "site/index.html".into(),
            asked: 1,
            fetch: WorkdirFetch::Loading,
            result: None,
            blob: None,
        });
        assert_eq!(download.name, "index.html");
        let push = push_row(&WorkdirPush {
            path: "docs/n.txt".into(),
            source: "/home/me/notes.txt".into(),
            state: PushState::Pushing,
        });
        assert_eq!(push.name, "notes.txt");
    }
}

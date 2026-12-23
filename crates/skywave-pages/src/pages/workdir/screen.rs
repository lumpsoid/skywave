//! The page's screen from the replica's [`WorkdirView`]: what each pane lists,
//! worded with [`skywave_present::workdir`]. Names, paths and reasons are the
//! server's text, so each goes through [`clean_line`]; a `path` an intent sends
//! back stays as the server named it.

use std::path::PathBuf;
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

use super::{OpenFile, Text};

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
    /// What the pane shows and when it was read: `main @ 1a2b3c4 · taken
    /// 14:02:11`, `M src/a.rs  +1 −2`.
    pub header: String,
    /// Where the pane's read stands, unless it is idle.
    pub fetch: Option<Fetch>,
    /// What the pane says instead of its rows or content.
    pub wording: Option<String>,
    /// Said under the rows: more than were listed.
    pub note: Option<String>,
    pub changes: Vec<ChangeRow>,
    /// Newest first.
    pub commits: Vec<CommitRow>,
    /// Directories first.
    pub entries: Vec<EntryRow>,
    /// The diff or file shown, when it has a blob.
    pub content: Option<Content>,
    /// The files asked for download, sorted by path, on every pane.
    pub downloads: Vec<DownloadRow>,
    /// The device files pushed, sorted by path, on every pane.
    pub pushes: Vec<PushRow>,
    /// The file the user's last intent opened.
    pub opened: Option<OpenFile>,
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
    pub blob: BlobView,
    /// Its text, or why it could not be read; `None` until it is here.
    pub text: Option<Result<Arc<Text>, String>>,
}

/// A workdir file asked for download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRow {
    pub path: String,
    pub label: String,
    /// It can be tried again.
    pub failed: bool,
    pub blob: Option<BlobView>,
    /// The file, once on this device.
    pub file: Option<PathBuf>,
    pub can_cancel: bool,
}

/// A device file pushed into the workdir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushRow {
    pub path: String,
    pub source: PathBuf,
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
    opened: Option<OpenFile>,
    now: DateTime<Utc>,
) -> WorkdirScreen {
    let mut screen = WorkdirScreen {
        session: view.session,
        title: clean_line(&view.title),
        workdir: view.workdir.as_deref().map(clean_line),
        pane: view.pane.clone(),
        last_dir: view.last_dir.clone(),
        can_go_back: up(&view.pane).is_some(),
        header: header(view, now),
        fetch: fetch_label(&view.fetch).map(|label| Fetch {
            label: clean_line(&label),
            failed: matches!(view.fetch, WorkdirFetch::Failed(_)),
        }),
        wording: None,
        note: None,
        changes: Vec::new(),
        commits: Vec::new(),
        entries: Vec::new(),
        content: None,
        downloads: view.downloads.iter().map(download_row).collect(),
        pushes: view.pushes.iter().map(push_row).collect(),
        opened,
    };
    match &view.body {
        // The fetch label says it is loading.
        WorkdirBody::Nothing => {
            screen.wording = (view.fetch != WorkdirFetch::Loading).then(|| NOT_FETCHED.to_owned());
        }
        WorkdirBody::Changes(result) => {
            screen.wording = changes_wording(result);
            if let ChangesResult::Changes(set) = result {
                screen.note = changes_capped(set);
                screen.changes = set.files.iter().map(change_row).collect();
            }
        }
        WorkdirBody::Log(result) => {
            screen.wording = log_wording(result);
            if let LogResult::Log(log) = result {
                screen.note = log_capped(log);
                screen.commits = log
                    .commits
                    .iter()
                    .map(|commit| CommitRow {
                        short: clean_line(&commit.short),
                        subject: clean_line(&commit.subject),
                        author: clean_line(&commit.author),
                        age: commit_time_label(commit, now),
                    })
                    .collect();
            }
        }
        WorkdirBody::Dir(result) => {
            screen.wording = list_wording(result);
            screen.note = list_truncated(result);
            if let ListResult::Listed { path, entries, .. } = result {
                screen.entries = sorted_entries(entries)
                    .into_iter()
                    .map(|entry| EntryRow {
                        name: clean_line(&entry_name(entry)),
                        detail: entry_detail(entry),
                        opens: opens(&entry.kind, join(path, &entry.name)),
                    })
                    .collect();
            }
        }
        WorkdirBody::Diff { file, .. } => screen.wording = diff_wording(file.as_ref()),
        WorkdirBody::File { result, .. } => screen.wording = file_wording(result),
    }
    if screen.wording.is_none() {
        screen.content = shown_blob(view).map(|blob| Content {
            blob: blob.clone(),
            text,
        });
    }
    screen
}

fn opens(kind: &EntryKind, path: String) -> WorkdirPane {
    match kind {
        EntryKind::Dir
        | EntryKind::Link {
            to: LinkTarget::Dir,
        } => WorkdirPane::Dir { path },
        _ => WorkdirPane::File { path },
    }
}

/// What the pane shows, and when it was read.
fn header(view: &WorkdirView, now: DateTime<Utc>) -> String {
    let (what, at) = match (&view.pane, &view.body) {
        (WorkdirPane::Changes, WorkdirBody::Changes(ChangesResult::Changes(set))) => {
            (head_label(set), Some(set.at))
        }
        (WorkdirPane::Changes, _) => ("Changes".to_owned(), None),
        (WorkdirPane::Commits, WorkdirBody::Log(LogResult::Log(log))) => {
            (log_label(log), Some(log.at))
        }
        (WorkdirPane::Commits, _) => ("Commits".to_owned(), None),
        (WorkdirPane::Diff { path, untracked }, body) => {
            let file = match body {
                WorkdirBody::Diff { file, .. } => file.as_ref(),
                _ => None,
            };
            let change = file.map_or(
                if *untracked {
                    FileChange::Untracked
                } else {
                    FileChange::Modified
                },
                |file| file.change,
            );
            let mut what = format!("{} {path}", change_mark(change));
            if let Some(from) = file.and_then(|file| file.from.as_ref()) {
                what.push_str(&format!(" (from {from})"));
            }
            if let Some(counts) = file.and_then(counts_label) {
                what.push_str(&format!("  {counts}"));
            }
            (what, None)
        }
        (WorkdirPane::Dir { path }, body) => {
            let at = match body {
                WorkdirBody::Dir(ListResult::Listed { at, .. }) => Some(*at),
                _ => None,
            };
            (format!("./{path}"), at)
        }
        (WorkdirPane::File { path }, body) => match body {
            WorkdirBody::File {
                result: FileResult::File { at, size, .. },
                ..
            } => (format!("{path}  {}", bytes(*size)), Some(*at)),
            _ => (path.clone(), None),
        },
    };
    let header = match at {
        Some(at) => format!("{what} · {}", taken_label(at, now)),
        None => what,
    };
    clean_line(&header)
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
        label: String::new(),
        failed: false,
        blob: None,
        file: None,
        can_cancel: false,
    };
    let label = match (&download.fetch, &download.result, &download.blob) {
        (WorkdirFetch::Loading, _, _) => {
            row.can_cancel = true;
            "Asking the server\u{2026}".to_owned()
        }
        (WorkdirFetch::Failed(reason), _, _) => {
            row.failed = true;
            format!("Download failed: {reason}")
        }
        (WorkdirFetch::Idle, None, _) => "Not asked yet.".to_owned(),
        (WorkdirFetch::Idle, Some(_), Some(blob)) => {
            match &blob.state {
                BlobState::Available { path } => row.file = Some(path.clone()),
                BlobState::Failed { .. } => row.failed = true,
                BlobState::Requested { .. } | BlobState::Downloading { .. } => {
                    row.can_cancel = true;
                }
                BlobState::NotDownloaded { .. } => {}
            }
            row.blob = Some(blob.clone());
            let state = download_state(&blob.state);
            match change_note(blob) {
                Some(note) => format!("{state} \u{b7} {note}"),
                None => state,
            }
        }
        (WorkdirFetch::Idle, Some(result), None) => {
            row.failed = true;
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

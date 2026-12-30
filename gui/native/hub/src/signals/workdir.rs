use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::timeline::BlobFacts;

/// A workdir-page intent from Dart, answered with a [`WorkdirShown`] while the
/// page is open. A `path` is as the server named it, relative to the workdir.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum WorkdirIntent {
    /// The page is on screen, on the changes of `session_id`. `epoch` is the
    /// last `HubFailed::epoch` Dart saw (0 before any). `visit` tells this
    /// opening from every other of this run of the app.
    Open {
        epoch: u32,
        visit: u32,
        session_id: String,
    },
    /// The page of `visit` is gone. One that comes after the next `Open`
    /// changes nothing. Downloads and pushes go on.
    Close { visit: u32 },
    /// Shows a pane: `path` names the diff's file, the directory or the file,
    /// and is ignored for a list; `untracked` tells an untracked file's diff.
    Show {
        pane: WorkdirPaneKind,
        path: String,
        untracked: bool,
    },
    /// Shows the last directory shown, the workdir itself at first.
    ShowFiles,
    /// Goes back inside the page. Changes nothing unless `can_go_back`.
    Back,
    /// Reads the pane shown again.
    Refresh,
    /// Downloads the file at `path` as it is now.
    Download { path: String },
    /// Downloads the file at `path` as it is now, and opens it once it is
    /// here: `WorkdirScreen::opened`.
    OpenFile { path: String },
    /// Stops the download of `path`; it opens nothing any more.
    CancelDownload { path: String },
    /// Downloads a blob the page shows, or goes on with it.
    DownloadBlob { blob_id: String },
    /// The user picked the device file `source` to push: answers with where
    /// it would land, `WorkdirScreen::push_proposal`. Sends nothing.
    PushPicked { source: String },
    /// Pushes the device file `source` into the workdir at `path`. `replace` is
    /// the sha256 (64 hex digits) of the file there the user agreed to replace.
    Push {
        source: String,
        path: String,
        replace: Option<String>,
    },
    /// Stops the push to `path`.
    CancelPush { path: String },
    /// Dart could not open `file`, as the screen named it, for the system's
    /// `reason`: answered with `Failed` and why. Sent only on a failure.
    OpenFailed { file: String, reason: String },
    /// Dart could not save the download `file`, as the screen named it, for
    /// the system's `reason`: answered with `Failed` and why. Sent only on a
    /// failure.
    SaveFailed { file: String, reason: String },
}

/// What a session's workdir page shows, or why an intent did nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum WorkdirShown {
    Workdir {
        workdir: Box<WorkdirScreen>,
    },
    /// The page keeps what it showed and shows `message` until the next
    /// intent.
    Failed {
        message: String,
    },
}

/// The page's second way out: the text of the diff or file it shows, sent
/// once, before the first `WorkdirShown` whose `WorkdirContent::text_blob`
/// names it. Dart keeps the last one while the page is open; each `Open` has
/// it sent again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub struct WorkdirTextShown {
    pub session_id: String,
    pub blob_id: String,
    pub lines: Vec<WorkdirLine>,
    /// `cut short: 1.0 MiB of 3.2 MiB shown`, when the text is longer.
    pub cut: Option<String>,
}

/// Which pane of the workdir page shows, or `Show` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub enum WorkdirPaneKind {
    /// What changed against `HEAD`.
    Changes,
    /// The newest commits on `HEAD`.
    Commits,
    /// One changed file's diff.
    Diff,
    /// One directory.
    Dir,
    /// One file.
    File,
}

/// A session's workdir as last read from the server: its git changes and
/// a changed file's diff, or its files and one file's content. Every
/// label is worded by the core; the page lays them out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirScreen {
    pub session_id: String,
    /// The session's title.
    pub title: String,
    pub workdir: Option<String>,
    pub pane: WorkdirPaneKind,
    /// The pane's path, relative to the workdir: a diff's or a file's, a
    /// directory's (empty for the workdir itself); empty for the changes.
    pub path: String,
    /// The directory a file is pushed into unless the user says otherwise.
    pub last_dir: String,
    /// `Back` stays on the page; elsewhere back closes it.
    pub can_go_back: bool,
    /// What the pane shows and when it was read: `main @ 1a2b3c4 · taken
    /// 14:02:11`, `./src · taken …`, `M src/a.rs  +1 −2`, `a.txt  812 B`.
    pub header: String,
    /// `Loading…`, `Refresh failed: <reason>`; `None` when idle.
    pub fetch_label: Option<String>,
    /// `fetch_label` is a failure.
    pub fetch_failed: bool,
    /// What the pane says instead of its rows or content: never read, not
    /// a git repository, empty, binary, too large, …; `None` when they show.
    pub wording: Option<String>,
    /// Said under the rows: a capped change set, a truncated listing.
    pub notes: Vec<String>,
    /// The changes pane's files, as the server sorted them.
    pub changes: Vec<WorkdirChangeRow>,
    /// The commits pane's commits, newest first.
    pub commits: Vec<WorkdirCommitRow>,
    /// A directory below the workdir: a `..` row, which sends `Back`.
    pub can_go_up: bool,
    /// The directory pane's entries, directories first.
    pub entries: Vec<WorkdirEntryRow>,
    /// The diff or file shown, on those panes only, when it has a blob.
    pub content: Option<WorkdirContent>,
    /// The files asked for download, sorted by path, on every pane: the save
    /// flow reads them, not the pane shown.
    pub downloads: Vec<WorkdirDownloadRow>,
    /// The device files pushed into the workdir, sorted by path, on every pane.
    pub pushes: Vec<WorkdirPushRow>,
    /// The file the user's last intent opened, for Dart to open.
    pub opened: Option<WorkdirOpenedFile>,
    /// Where the file the user's last intent picked would land, for Dart to
    /// ask about before it sends `Push`.
    pub push_proposal: Option<WorkdirPushProposal>,
}

/// Where a picked device file is proposed to land in the workdir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirPushProposal {
    /// Counts up from 1 while the page is open: a screen sent again carries the
    /// same number, and asks nothing.
    pub number: u32,
    /// The device file picked.
    pub source: String,
    /// The path in the workdir: the last directory shown and the file's name,
    /// or what the user entered when it was refused.
    pub path: String,
    /// Why the path entered was refused, shown under the field; `None` for a
    /// file just picked.
    pub problem: Option<String>,
}

/// A downloaded file for Dart to open with the system's handler for `name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirOpenedFile {
    /// Counts up from 1 while the page is open: a screen sent again carries the
    /// same number, and opens nothing.
    pub number: u32,
    /// The file on this device.
    pub path: String,
    pub name: String,
    /// Says that the file is the copy downloaded before, and why.
    pub stale_label: Option<String>,
}

/// A file of the workdir asked for download, for the save flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirDownloadRow {
    /// The path in the workdir, as asked.
    pub path: String,
    /// The file's name, which Dart opens and saves it under.
    pub name: String,
    /// One line on where the download is: asking, failed, too large, or
    /// the blob's own label (with progress while downloading).
    pub label: String,
    /// The ask failed or the answer cannot be downloaded: the head offers
    /// to try again.
    pub failed: bool,
    /// The content's blob, when the answer carries one.
    pub blob: Option<BlobFacts>,
    /// The file on this device once the blob is available: the head
    /// copies it to where the user saves it.
    pub local_path: Option<String>,
    /// Cancel would stop it: the server is asked, or its content is asked for
    /// or downloading.
    pub can_cancel: bool,
}

/// A device file pushed into the workdir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirPushRow {
    /// The path in the workdir written to.
    pub path: String,
    /// The device file sent.
    pub source: String,
    /// The device file's name.
    pub name: String,
    /// One line on where the push is.
    pub label: String,
    /// A different file is at `path`: its sha256 (64 hex digits), to
    /// resend the push with as `replace` once the user agrees.
    pub existing_sha256: Option<String>,
    /// It can be tried again.
    pub failed: bool,
    /// Cancel would stop it: it is pushing.
    pub can_cancel: bool,
}

/// How a changed file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum WorkdirChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    TypeChanged,
    Untracked,
    Conflicted,
}

/// One changed file. It opens with `Show(Diff, path, untracked)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirChangeRow {
    pub change: WorkdirChangeKind,
    /// `M`, `A`, `D`, `R`, `T`, `?`, `U`, as `git status --short` marks it.
    pub mark: String,
    /// `modified`, `untracked`, ….
    pub change_label: String,
    /// The path as shown: control characters dropped.
    pub path_label: String,
    /// The path as the server named it, for `Show`.
    pub path: String,
    /// A rename's old path.
    pub from: Option<String>,
    /// `+12 −3`, `binary`.
    pub counts_label: Option<String>,
    pub untracked: bool,
}

/// One commit of the commits pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirCommitRow {
    /// The abbreviated sha.
    pub short: String,
    /// The first line of its message.
    pub subject: String,
    pub author: String,
    /// `3 h ago`; `None` when the commit has no usable date.
    pub time_label: Option<String>,
}

/// One directory entry. It opens with `Show(opens, path)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirEntryRow {
    /// The name as shown, with a `/` after a directory's.
    pub name: String,
    /// `812 B`, `→ directory`, `special file`; `None` for a directory.
    pub detail: Option<String>,
    /// `Dir` for a directory or a link to one, else `File`: the server's
    /// answer words what is not a file.
    pub opens: WorkdirPaneKind,
    /// Relative to the workdir, as the server named it, for `Show`.
    pub path: String,
}

/// The diff or file a pane shows: its blob, and which text shows. Only the
/// pane shown carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirContent {
    pub blob: BlobFacts,
    /// The whole diff or file on this device, once downloaded: Dart opens it
    /// as plain text.
    pub local_path: Option<String>,
    /// The blob whose text shows, as `WorkdirTextShown` gave it: Dart shows
    /// no other. `None` until it is downloaded, and when it can't be read.
    pub text_blob: Option<String>,
    /// The downloaded file could not be read.
    pub error: Option<String>,
}

/// One line of a diff or a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct WorkdirLine {
    pub kind: WorkdirLineKind,
    pub text: String,
}

/// A diff line's kind, from the whole diff; `Plain` for a file's lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum WorkdirLineKind {
    FileHeader,
    Hunk,
    Added,
    Removed,
    Context,
    Meta,
    Plain,
}

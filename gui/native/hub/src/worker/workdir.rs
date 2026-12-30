//! A session's workdir page's mapping: intents to calls of its controller, and
//! its screen to [`WorkdirShown`], after the [`WorkdirTextShown`] it names when
//! Dart does not hold that text.

use std::path::PathBuf;

use skywave_pages::pages::workdir::{
    ChangeRow, CommitRow, Content, DownloadRow, EntryRow, Line, OpenFile, PaneBody, PushProposal,
    PushRow, Text, TextUpdate, WorkdirModules, WorkdirPage, WorkdirPageError, WorkdirScreen,
};
use skywave_present::workdir::DiffLine;
use skywave_replica::{ContentHash, FileChange, WorkdirPane};

use super::forward::PageIntent;
use super::{Clock, Out, Shared};
use crate::intents;
use crate::signals::{
    WorkdirChangeKind, WorkdirChangeRow, WorkdirCommitRow, WorkdirContent, WorkdirDownloadRow,
    WorkdirEntryRow, WorkdirIntent, WorkdirLine, WorkdirLineKind, WorkdirOpenedFile,
    WorkdirPaneKind, WorkdirPushProposal, WorkdirPushRow, WorkdirScreen as WorkdirScreenView,
    WorkdirShown, WorkdirTextShown,
};

impl PageIntent for WorkdirIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            WorkdirIntent::Open { epoch, .. } => Some(*epoch),
            WorkdirIntent::Close { .. }
            | WorkdirIntent::Show { .. }
            | WorkdirIntent::ShowFiles
            | WorkdirIntent::Back
            | WorkdirIntent::Refresh
            | WorkdirIntent::Download { .. }
            | WorkdirIntent::OpenFile { .. }
            | WorkdirIntent::CancelDownload { .. }
            | WorkdirIntent::DownloadBlob { .. }
            | WorkdirIntent::PushPicked { .. }
            | WorkdirIntent::OpenFailed { .. }
            | WorkdirIntent::SaveFailed { .. }
            | WorkdirIntent::Push { .. }
            | WorkdirIntent::CancelPush { .. } => None,
        }
    }
}

/// Answers one workdir intent with the page's screen, or why it did nothing.
/// Nothing while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut WorkdirPage,
    intent: WorkdirIntent,
    clock: Clock,
) -> Vec<Out> {
    let screen = match intent {
        WorkdirIntent::Open {
            epoch: _,
            visit,
            session_id,
        } => intents::id("session", &session_id).and_then(|session| {
            clock.run(|now| page.open(visit, session, modules(shared), now).map(Some))
        }),
        WorkdirIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        WorkdirIntent::Show {
            pane,
            path,
            untracked,
        } => clock.run(|now| {
            page.show(core_pane(pane, path, untracked), modules(shared), now)
                .transpose()
        }),
        WorkdirIntent::ShowFiles => {
            clock.run(|now| page.show_files(modules(shared), now).transpose())
        }
        WorkdirIntent::Back => clock.run(|now| page.back(modules(shared), now).transpose()),
        WorkdirIntent::Refresh => clock.run(|now| page.refresh(modules(shared), now).transpose()),
        WorkdirIntent::Download { path } => {
            clock.run(|now| page.download(path, modules(shared), now).transpose())
        }
        WorkdirIntent::OpenFile { path } => {
            clock.run(|now| page.open_file(path, modules(shared), now).transpose())
        }
        WorkdirIntent::CancelDownload { path } => {
            clock.run(|now| page.cancel_download(path, modules(shared), now).transpose())
        }
        WorkdirIntent::DownloadBlob { blob_id } => intents::id("blob", &blob_id).and_then(|blob| {
            clock.run(|now| page.download_blob(blob, modules(shared), now).transpose())
        }),
        WorkdirIntent::PushPicked { source } => clock.run(|now| {
            page.propose_push(PathBuf::from(source), modules(shared), now)
                .transpose()
        }),
        WorkdirIntent::Push {
            source,
            path,
            replace,
        } => file_hash(replace).and_then(|replace| {
            clock.run(|now| {
                page.push(PathBuf::from(source), &path, replace, modules(shared), now)
                    .transpose()
            })
        }),
        WorkdirIntent::CancelPush { path } => {
            clock.run(|now| page.cancel_push(path, modules(shared), now).transpose())
        }
        WorkdirIntent::OpenFailed { file, reason } => page
            .open_failed(file, reason)
            .transpose()
            .map_err(|error| error.to_string()),
        WorkdirIntent::SaveFailed { file, reason } => page
            .save_failed(file, reason)
            .transpose()
            .map_err(|error| error.to_string()),
    };
    answer(page, screen)
}

/// Has the page follow the replica's change: what it shows asks for its
/// content, and a file waiting to open opens. Before the follows.
pub(crate) fn follow(shared: &mut Shared, page: &mut WorkdirPage) {
    page.follow(modules(shared));
}

/// The page if the replica's change, or the time passed, changed it. Nothing
/// while closed. Asks for nothing.
pub(crate) fn refresh(shared: &Shared, page: &mut WorkdirPage, clock: Clock) -> Vec<Out> {
    if !page.is_open() {
        return Vec::new();
    }
    let screen = clock
        .run(|now| -> Result<_, WorkdirPageError> { page.synced(&shared.core, now).transpose() });
    answer(page, screen)
}

fn modules(shared: &mut Shared) -> WorkdirModules<'_> {
    WorkdirModules {
        core: &mut shared.core,
    }
}

fn file_hash(sha256: Option<String>) -> Result<Option<ContentHash>, String> {
    sha256
        .map(|sha256| sha256.parse().map_err(|_| "bad file hash".to_owned()))
        .transpose()
}

fn core_pane(pane: WorkdirPaneKind, path: String, untracked: bool) -> WorkdirPane {
    match pane {
        WorkdirPaneKind::Changes => WorkdirPane::Changes,
        WorkdirPaneKind::Commits => WorkdirPane::Commits,
        WorkdirPaneKind::Diff => WorkdirPane::Diff { path, untracked },
        WorkdirPaneKind::Dir => WorkdirPane::Dir { path },
        WorkdirPaneKind::File => WorkdirPane::File { path },
    }
}

/// The pane's kind and its path, empty for a list.
fn pane_view(pane: WorkdirPane) -> (WorkdirPaneKind, String) {
    match pane {
        WorkdirPane::Changes => (WorkdirPaneKind::Changes, String::new()),
        WorkdirPane::Commits => (WorkdirPaneKind::Commits, String::new()),
        WorkdirPane::Diff { path, .. } => (WorkdirPaneKind::Diff, path),
        WorkdirPane::Dir { path } => (WorkdirPaneKind::Dir, path),
        WorkdirPane::File { path } => (WorkdirPaneKind::File, path),
    }
}

/// `screen` as Dart gets it: its text first when Dart does not hold it, so the
/// text a screen names is always there.
pub(super) fn answer(
    page: &mut WorkdirPage,
    screen: Result<Option<WorkdirScreen>, String>,
) -> Vec<Out> {
    let screen = match screen {
        Ok(Some(screen)) => screen,
        Ok(None) => return Vec::new(),
        Err(message) => return vec![Out::Workdir(WorkdirShown::Failed { message })],
    };
    let text = page.text_update(&screen).map(text_shown);
    let workdir = Box::new(view(screen));
    text.into_iter()
        .chain([Out::Workdir(WorkdirShown::Workdir { workdir })])
        .collect()
}

fn text_shown(update: TextUpdate) -> Out {
    Out::WorkdirText(WorkdirTextShown {
        session_id: update.session.0.to_string(),
        blob_id: update.blob.0.to_string(),
        lines: lines(&update.text),
        cut: update.text.cut.clone(),
    })
}

fn view(screen: WorkdirScreen) -> WorkdirScreenView {
    let (pane, path) = pane_view(screen.pane);
    let (fetch_label, fetch_failed) = match screen.fetch {
        Some(fetch) => (Some(fetch.label), fetch.failed),
        None => (None, false),
    };
    // One of these is filled, as the body is one of them.
    let (mut wording, mut changes, mut commits, mut entries, mut shown) =
        (None, Vec::new(), Vec::new(), Vec::new(), None);
    match screen.body {
        PaneBody::Nothing => {}
        PaneBody::Said(said) => wording = Some(said),
        PaneBody::Changes(rows) => changes = rows.into_iter().map(change_row).collect(),
        PaneBody::Commits(rows) => commits = rows.into_iter().map(commit_row).collect(),
        PaneBody::Entries(rows) => entries = rows.into_iter().map(entry_row).collect(),
        PaneBody::Content(body) => shown = Some(content(*body)),
    }
    WorkdirScreenView {
        session_id: screen.session.0.to_string(),
        title: screen.title,
        workdir: screen.workdir,
        pane,
        path,
        last_dir: screen.last_dir,
        can_go_back: screen.can_go_back,
        header: screen.header,
        fetch_label,
        fetch_failed,
        wording,
        notes: screen.note.into_iter().collect(),
        changes,
        commits,
        can_go_up: screen.can_go_up,
        entries,
        content: shown,
        downloads: screen.downloads.into_iter().map(download_row).collect(),
        pushes: screen.pushes.into_iter().map(push_row).collect(),
        opened: screen.opened.map(opened),
        push_proposal: screen.push_proposal.map(push_proposal),
    }
}

fn change_row(row: ChangeRow) -> WorkdirChangeRow {
    WorkdirChangeRow {
        change: match row.change {
            FileChange::Added => WorkdirChangeKind::Added,
            FileChange::Modified => WorkdirChangeKind::Modified,
            FileChange::Deleted => WorkdirChangeKind::Deleted,
            FileChange::Renamed => WorkdirChangeKind::Renamed,
            FileChange::TypeChanged => WorkdirChangeKind::TypeChanged,
            FileChange::Untracked => WorkdirChangeKind::Untracked,
            FileChange::Conflicted => WorkdirChangeKind::Conflicted,
        },
        mark: row.mark.to_string(),
        change_label: row.change_label.to_owned(),
        path_label: row.path_label,
        path: row.path,
        from: row.from,
        counts_label: row.counts,
        untracked: row.change == FileChange::Untracked,
    }
}

fn commit_row(row: CommitRow) -> WorkdirCommitRow {
    WorkdirCommitRow {
        short: row.short,
        subject: row.subject,
        author: row.author,
        time_label: row.age,
    }
}

fn entry_row(row: EntryRow) -> WorkdirEntryRow {
    let (opens, path) = pane_view(row.opens);
    WorkdirEntryRow {
        name: row.name,
        detail: row.detail,
        opens,
        path,
    }
}

fn content(content: Content) -> WorkdirContent {
    let (text_blob, error) = match content.text {
        Some(Ok(_)) => (Some(content.blob.blob_id.0.to_string()), None),
        Some(Err(error)) => (None, Some(error)),
        None => (None, None),
    };
    WorkdirContent {
        blob: content.blob.into(),
        local_path: content.local_path.map(|path| path.display().to_string()),
        text_blob,
        error,
    }
}

fn lines(text: &Text) -> Vec<WorkdirLine> {
    text.lines
        .iter()
        .map(|Line { kind, text }| WorkdirLine {
            kind: line_kind(*kind),
            text: text.clone(),
        })
        .collect()
}

fn line_kind(kind: Option<DiffLine>) -> WorkdirLineKind {
    match kind {
        None => WorkdirLineKind::Plain,
        Some(DiffLine::FileHeader) => WorkdirLineKind::FileHeader,
        Some(DiffLine::Hunk) => WorkdirLineKind::Hunk,
        Some(DiffLine::Added) => WorkdirLineKind::Added,
        Some(DiffLine::Removed) => WorkdirLineKind::Removed,
        Some(DiffLine::Context) => WorkdirLineKind::Context,
        Some(DiffLine::Meta) => WorkdirLineKind::Meta,
    }
}

fn download_row(row: DownloadRow) -> WorkdirDownloadRow {
    WorkdirDownloadRow {
        path: row.path,
        name: row.name,
        label: row.label,
        failed: row.stage.failed(),
        blob: row.blob.map(Into::into),
        local_path: row.stage.file().map(|file| file.display().to_string()),
        can_cancel: row.stage.can_cancel(),
    }
}

fn push_row(row: PushRow) -> WorkdirPushRow {
    WorkdirPushRow {
        path: row.path,
        source: row.source.display().to_string(),
        name: row.name,
        label: row.label,
        existing_sha256: row.stage.existing().map(|there| there.to_string()),
        failed: row.stage.failed(),
        can_cancel: row.stage.can_cancel(),
    }
}

fn opened(file: OpenFile) -> WorkdirOpenedFile {
    WorkdirOpenedFile {
        number: file.number,
        path: file.path.display().to_string(),
        name: file.name,
        stale_label: file.stale,
    }
}

fn push_proposal(proposal: PushProposal) -> WorkdirPushProposal {
    WorkdirPushProposal {
        number: proposal.number,
        source: proposal.source.display().to_string(),
        path: proposal.path,
        problem: proposal.problem,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{
        BlobRef, ChangeSet, ChangedFile, ChangesResult, DiffBody, Event, EventBatch, EventKind,
        FileBody, FileResult, WriteFileResult,
    };
    use skywave_replica::{
        BlobId, BlobQueueChange, BlobStatus, ContextId, LinkReport, PageAnswer, PairedLink,
        Request as CoreRequest, Seq, SessionId, SyncReport, TransportError,
    };
    use skywave_replica::{PushOutcome, WorkdirAnswer, WorkdirAsk};

    use super::super::tests::{Replica, Synced, hello, linked, next_request};
    use super::super::{ClockError, Request, WallClock, Worker};
    use super::*;
    use crate::signals::{BlobStateKind, SessionsIntent};

    fn open(session: SessionId) -> WorkdirIntent {
        WorkdirIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
        }
    }

    fn answer(worker: &mut Worker, intent: WorkdirIntent) -> Vec<Out> {
        worker.answer(Request::Workdir(intent))
    }

    /// The text and the screen in `outs`, in that order and alone.
    fn text_and_page(outs: Vec<Out>) -> (WorkdirTextShown, WorkdirScreenView) {
        match <[Out; 2]>::try_from(outs) {
            Ok(
                [
                    Out::WorkdirText(text),
                    Out::Workdir(WorkdirShown::Workdir { workdir }),
                ],
            ) => (text, *workdir),
            other => panic!("expected the text, then the page, got {other:?}"),
        }
    }

    /// The page's screen, the one answer in `outs`: no text is sent.
    fn page(outs: Vec<Out>) -> WorkdirScreenView {
        match <[Out; 1]>::try_from(outs) {
            Ok([Out::Workdir(WorkdirShown::Workdir { workdir })]) => *workdir,
            other => panic!("expected the page alone, got {other:?}"),
        }
    }

    /// An online worker with the page open on its one session's workdir.
    fn opened() -> (Synced, SessionId) {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let session = SessionId::new();
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(1),
            events: vec![Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(session),
                kind: EventKind::SessionCreated {
                    workdir: "/srv/work".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            }],
        }));
        let shown = page(answer(&mut synced.worker, open(session)));
        assert_eq!(shown.session_id, session.0.to_string());
        assert_eq!(shown.pane, WorkdirPaneKind::Changes);
        (synced, session)
    }

    /// The one read of the workdir asked for since the last call.
    fn read(synced: &Synced) -> (u64, WorkdirAsk) {
        let reads: Vec<_> = synced
            .requests
            .try_iter()
            .filter_map(|request| match request {
                CoreRequest::Workdir { req, ask } => Some((req, ask)),
                _ => None,
            })
            .collect();
        <[_; 1]>::try_from(reads).unwrap()[0].clone()
    }

    /// Answers the one read asked for with `result`.
    fn answered(
        synced: &mut Synced,
        result: Result<WorkdirAnswer, TransportError>,
    ) -> WorkdirScreenView {
        let (req, ask) = read(synced);
        let mut outs = synced.worker.answer(Request::Sync(SyncReport::Answer {
            req,
            answer: PageAnswer::Workdir { ask, result },
        }));
        outs.retain(|out| !matches!(out, Out::Link(_)));
        page(outs)
    }

    fn blob() -> BlobRef {
        BlobRef {
            id: BlobId::new(),
            size: 80,
            sha256: ContentHash::of(b""),
        }
    }

    /// Downloads `blob` as a file holding `text`; gives its path.
    fn downloaded(synced: &Synced, dir: &tempfile::TempDir, blob: BlobId, text: &str) -> String {
        let path = dir.path().join(blob.0.to_string());
        std::fs::write(&path, text).unwrap();
        let seam = synced.replica.core.seam();
        seam.blob_status(blob, BlobStatus::Available { path: path.clone() })
            .unwrap();
        path.display().to_string()
    }

    fn show(pane: WorkdirPaneKind, path: &str) -> WorkdirIntent {
        WorkdirIntent::Show {
            pane,
            path: path.into(),
            untracked: false,
        }
    }

    #[test]
    fn a_diff_shows_its_lines_once_downloaded() {
        let (mut synced, session) = opened();
        let dir = tempfile::tempdir().unwrap();
        let diff = blob();
        let shown = answered(
            &mut synced,
            Ok(WorkdirAnswer::Changes(ChangesResult::Changes(ChangeSet {
                at: chrono::Utc::now(),
                branch: Some("main".into()),
                head: Some("1a2b3c4".into()),
                files: vec![ChangedFile {
                    path: "a.txt".into(),
                    from: None,
                    change: FileChange::Modified,
                    added: Some(1),
                    removed: Some(1),
                    diff: DiffBody::Blob(diff.clone()),
                }],
                total: 1,
            }))),
        );
        let row = &shown.changes[0];
        assert_eq!(
            (row.change, row.mark.as_str()),
            (WorkdirChangeKind::Modified, "M")
        );
        assert_eq!((shown.can_go_back, shown.can_go_up), (false, false));

        let shown = page(answer(
            &mut synced.worker,
            show(WorkdirPaneKind::Diff, "a.txt"),
        ));
        assert_eq!(
            (shown.pane, shown.path.as_str()),
            (WorkdirPaneKind::Diff, "a.txt")
        );
        assert_eq!((shown.can_go_back, shown.can_go_up), (true, false));
        let content = shown.content.unwrap();
        assert_eq!((content.text_blob, content.local_path), (None, None));

        let path = downloaded(&synced, &dir, diff.id, "@@ -1 +1 @@\n-x\n+y\n");
        let (text, shown) = text_and_page(synced.worker.answer(next_request()));
        let content = shown.content.unwrap();
        assert_eq!(content.blob.state, BlobStateKind::Available);
        assert_eq!(content.text_blob.as_ref(), Some(&text.blob_id));
        assert_eq!(
            (text.session_id, text.blob_id, text.cut),
            (session.0.to_string(), diff.id.0.to_string(), None)
        );
        assert_eq!(content.local_path, Some(path));
        let lines: Vec<_> = text
            .lines
            .iter()
            .map(|line| (line.kind, line.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (WorkdirLineKind::Hunk, "@@ -1 +1 @@"),
                (WorkdirLineKind::Removed, "-x"),
                (WorkdirLineKind::Added, "+y"),
            ]
        );

        let shown = page(answer(&mut synced.worker, WorkdirIntent::Back));
        assert_eq!(shown.pane, WorkdirPaneKind::Changes);
    }

    /// Shows the file at `path` and has it downloaded as `text`: what goes to
    /// Dart once it is here.
    fn shown_file(
        synced: &mut Synced,
        dir: &tempfile::TempDir,
        path: &str,
        text: &str,
    ) -> Vec<Out> {
        synced.requests.try_iter().for_each(drop);
        page(answer(
            &mut synced.worker,
            show(WorkdirPaneKind::File, path),
        ));
        let content = blob();
        answered(synced, Ok(file(path, &content)));
        downloaded(synced, dir, content.id, text);
        synced.worker.answer(next_request())
    }

    fn file(path: &str, content: &BlobRef) -> WorkdirAnswer {
        WorkdirAnswer::File(FileResult::File {
            at: chrono::Utc::now(),
            path: path.into(),
            size: content.size,
            content: FileBody::Blob(content.clone()),
        })
    }

    #[test]
    fn a_text_goes_out_once_and_again_for_another_file_or_open() {
        let (mut synced, session) = opened();
        let dir = tempfile::tempdir().unwrap();
        let (a, shown) = text_and_page(shown_file(&mut synced, &dir, "a.txt", "one\n"));
        assert_eq!(shown.content.unwrap().text_blob.as_ref(), Some(&a.blob_id));

        // Another file downloads: each step moves its row, and no text.
        let download = WorkdirIntent::Download {
            path: "big.bin".into(),
        };
        page(answer(&mut synced.worker, download));
        let big = blob();
        answered(&mut synced, Ok(file("big.bin", &big)));
        let seam = synced.replica.core.seam();
        let path = dir.path().join("part");
        seam.blob_status(big.id, BlobStatus::Downloading { got: 40, path })
            .unwrap();
        let shown = page(synced.worker.answer(next_request()));
        assert!(shown.downloads[0].label.contains("40"), "{shown:?}");
        assert_eq!(shown.content.unwrap().text_blob.as_ref(), Some(&a.blob_id));

        let (b, shown) = text_and_page(shown_file(&mut synced, &dir, "b.txt", "two\n"));
        assert_ne!(a.blob_id, b.blob_id);
        assert_eq!(b.lines[0].text, "two");
        assert_eq!(shown.content.unwrap().text_blob, Some(b.blob_id));

        // Dart opens the page again after the hub failed, holding nothing the
        // hub knows of.
        page(answer(&mut synced.worker, open(session)));
        let outs = answer(&mut synced.worker, show(WorkdirPaneKind::File, "a.txt"));
        assert_eq!(text_and_page(outs).0, a);
    }

    #[test]
    fn a_directory_below_the_workdir_goes_up() {
        let (mut synced, _) = opened();
        let shown = page(answer(
            &mut synced.worker,
            show(WorkdirPaneKind::Dir, "src/ui"),
        ));
        assert_eq!((shown.can_go_back, shown.can_go_up), (true, true));
        page(answer(
            &mut synced.worker,
            show(WorkdirPaneKind::Commits, ""),
        ));
        let shown = page(answer(&mut synced.worker, WorkdirIntent::ShowFiles));
        assert_eq!(
            (shown.path.as_str(), shown.last_dir.as_str()),
            ("src/ui", "src/ui")
        );
    }

    #[test]
    fn a_file_opens_once_downloaded_and_its_progress_shows() {
        let (mut synced, _) = opened();
        let dir = tempfile::tempdir().unwrap();
        read(&synced);
        let path = String::from("site/page.html");
        let open = WorkdirIntent::OpenFile { path: path.clone() };
        let shown = page(answer(&mut synced.worker, open));
        assert!(shown.downloads[0].can_cancel);
        let content = blob();
        let shown = answered(
            &mut synced,
            Ok(WorkdirAnswer::File(FileResult::File {
                at: chrono::Utc::now(),
                path: path.clone(),
                size: content.size,
                content: FileBody::Blob(content.clone()),
            })),
        );
        assert_eq!(shown.opened, None);
        assert!(shown.downloads[0].blob.is_some());

        let local = downloaded(&synced, &dir, content.id, "<p>");
        // What the download queue did reaches the page.
        let change = BlobQueueChange::DiskFull(false);
        let shown = page(
            synced
                .worker
                .answer(Request::Sync(SyncReport::BlobQueue(change))),
        );
        assert_eq!(shown.downloads[0].local_path.as_ref(), Some(&local));
        assert_eq!(
            shown.opened,
            Some(WorkdirOpenedFile {
                number: 1,
                path: local,
                name: "page.html".into(),
                stale_label: None,
            })
        );

        let cancel = WorkdirIntent::CancelDownload { path };
        assert_eq!(page(answer(&mut synced.worker, cancel)).opened, None);
    }

    #[test]
    fn a_picked_file_comes_back_with_where_it_would_land() {
        let (mut synced, _) = opened();
        let picked = WorkdirIntent::PushPicked {
            source: "/home/me/a.txt".into(),
        };
        let proposal = page(answer(&mut synced.worker, picked)).push_proposal;
        let expected = WorkdirPushProposal {
            number: 1,
            source: "/home/me/a.txt".into(),
            path: "a.txt".into(),
            problem: None,
        };
        assert_eq!(proposal, Some(expected));
    }

    #[test]
    fn a_push_carries_the_hash_of_the_file_to_replace() {
        let (mut synced, session) = opened();
        let push = |replace: Option<String>| WorkdirIntent::Push {
            source: "/home/me/a.txt".into(),
            path: "a.txt".into(),
            replace,
        };
        let shown = page(answer(&mut synced.worker, push(None)));
        assert!(shown.pushes[0].can_cancel);
        let req = synced
            .requests
            .try_iter()
            .find_map(|request| match request {
                CoreRequest::PushWorkdirFile { req, .. } => Some(req),
                _ => None,
            })
            .unwrap();
        let there = ContentHash::of(b"old");
        let exists = WriteFileResult::Exists {
            sha256: there,
            size: 3,
        };
        let mut outs = synced.worker.answer(Request::Sync(SyncReport::Answer {
            req,
            answer: PageAnswer::Pushed {
                session,
                path: "a.txt".into(),
                result: Ok(PushOutcome::Written(exists)),
            },
        }));
        outs.retain(|out| !matches!(out, Out::Link(_)));
        let row = page(outs).pushes.remove(0);
        assert_eq!(row.existing_sha256, Some(there.to_string()));
        assert_eq!((row.failed, row.can_cancel), (false, false));

        page(answer(&mut synced.worker, push(row.existing_sha256)));
        let replaced = synced
            .requests
            .try_iter()
            .find_map(|request| match request {
                CoreRequest::PushWorkdirFile { replace, .. } => Some(replace),
                _ => None,
            });
        assert_eq!(replaced, Some(Some(there)));
        assert_eq!(
            answer(&mut synced.worker, push(Some("zz".into()))),
            failed("bad file hash")
        );
    }

    #[test]
    fn it_follows_the_sessions_name_and_not_once_closed() {
        let (mut synced, session) = opened();
        // The list, open under the page, is where a session is renamed.
        let list = SessionsIntent::Open { epoch: 0, visit: 1 };
        synced.worker.answer(Request::Sessions(list));
        let rename = |title: &str| {
            Request::Sessions(SessionsIntent::Rename {
                session_id: session.0.to_string(),
                name: title.into(),
            })
        };
        let outs = synced.worker.answer(rename("the site"));
        assert!(
            outs.iter().any(|out| matches!(
                out,
                Out::Workdir(WorkdirShown::Workdir { workdir }) if workdir.title == "the site"
            )),
            "{outs:?}"
        );

        let close_list = SessionsIntent::Close { visit: 1 };
        synced.worker.answer(Request::Sessions(close_list));
        let close = WorkdirIntent::Close { visit: 1 };
        assert_eq!(answer(&mut synced.worker, close), []);
        assert_eq!(answer(&mut synced.worker, WorkdirIntent::Refresh), []);
        assert_eq!(synced.worker.answer(Request::Tick), []);
        let link = LinkReport::Shown(PairedLink::Online { latency_ms: 9 });
        assert_eq!(synced.worker.answer(linked(link)), []);
    }

    fn failed(message: &str) -> [Out; 1] {
        [Out::Workdir(WorkdirShown::Failed {
            message: message.into(),
        })]
    }

    #[test]
    fn why_an_intent_did_nothing_goes_out_as_failed() {
        let (mut synced, _) = opened();
        let blob = WorkdirIntent::DownloadBlob {
            blob_id: "b1".into(),
        };
        assert_eq!(
            answer(&mut synced.worker, blob),
            failed("not a blob id: \"b1\"")
        );
        let not_opened = WorkdirIntent::OpenFailed {
            file: "a.txt".into(),
            reason: "no app".into(),
        };
        assert_eq!(
            answer(&mut synced.worker, not_opened),
            failed("a.txt did not open on this device: no app")
        );
        let not_saved = WorkdirIntent::SaveFailed {
            file: "a.txt".into(),
            reason: "disk full".into(),
        };
        assert_eq!(
            answer(&mut synced.worker, not_saved),
            failed("a.txt was not saved: disk full. Save it again.")
        );
        assert_eq!(
            answer(&mut synced.worker, open(SessionId::new())),
            failed(&WorkdirPageError::Gone.to_string())
        );
        let mut worker = Replica::new().worker(WallClock(|| Err(ClockError)));
        assert_eq!(
            answer(&mut worker, open(SessionId::new())),
            failed(&ClockError.to_string())
        );
    }
}

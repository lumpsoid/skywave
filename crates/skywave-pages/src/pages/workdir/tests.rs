use skywave_proto::{
    BlobRef, ChangeSet, ChangedFile, ChangesResult, ContextId, DiffBody, DirEntry, EntryKind,
    Event, EventBatch, EventKind, FileBody, FileChange, FileResult, ListResult, WriteFileResult,
};
use skywave_replica::{
    DeviceId, PairedCredentials, PairedLink, Request, Seam, Seq, TransportError,
};
use skywave_replica::{PushOutcome, WorkdirAnswer, WorkdirAsk};

use super::*;

const NOW: i64 = 1_793_448_000;

/// A paired, online core with no engine and one session in `/srv/work`, which
/// no screen of the core shows; the page is closed.
struct Fixture {
    _dir: tempfile::TempDir,
    core: Core,
    seam: Seam,
    session: SessionId,
    page: WorkdirPage,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let seam = core.seam();
        let credentials = PairedCredentials {
            device_id: DeviceId::new(),
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: "CA".into(),
        };
        seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
            .unwrap();
        seam.set_link(PairedLink::Online { latency_ms: 5 });
        let session = SessionId::new();
        let created = Event {
            session_id: session,
            at: at(),
            command_id: None,
            context: ContextId::first_of(session),
            kind: EventKind::SessionCreated {
                workdir: "/srv/work".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        };
        seam.apply_events(&EventBatch {
            from: Seq(seam.cursor().unwrap().0 + 1),
            events: vec![created],
        })
        .unwrap();
        Fixture {
            _dir: dir,
            core,
            seam,
            session,
            page: WorkdirPage::default(),
        }
    }

    /// Runs `op` on the page and gives the screen it answers with.
    fn on(
        &mut self,
        op: impl FnOnce(&mut WorkdirPage, WorkdirModules<'_>) -> Option<Answer>,
    ) -> WorkdirScreen {
        let modules = WorkdirModules {
            core: &mut self.core,
        };
        op(&mut self.page, modules).unwrap().unwrap()
    }

    fn open(&mut self) -> WorkdirScreen {
        let session = self.session;
        self.on(|page, modules| Some(page.open(1, session, modules, NOW)))
    }

    /// What the worker does after the replica changed: the page follows the
    /// change, then answers with its screen if that changed.
    fn synced(&mut self) -> Option<Answer> {
        self.page.follow(WorkdirModules {
            core: &mut self.core,
        });
        self.page.synced(&self.core, NOW)
    }

    /// The workdir reads and blobs asked for since the last call.
    fn asked(&self) -> (Vec<(u64, WorkdirAsk)>, Vec<BlobId>) {
        let (mut reads, mut blobs) = (Vec::new(), Vec::new());
        while let Some(request) = self.seam.next_request() {
            match request {
                Request::Workdir { req, ask } => reads.push((req, ask)),
                Request::DownloadBlob(id) => blobs.push(id),
                _ => {}
            }
        }
        (reads, blobs)
    }

    /// The one read asked for since the last call, answered with `answer`.
    fn answer(&self, answer: Result<WorkdirAnswer, TransportError>) -> WorkdirAsk {
        let (mut reads, _) = self.asked();
        assert_eq!(reads.len(), 1, "{reads:?}");
        let (req, ask) = reads.remove(0);
        self.seam
            .workdir_answered(req, ask.clone(), answer)
            .unwrap();
        ask
    }
}

fn at() -> chrono::DateTime<chrono::Utc> {
    DateTime::from_timestamp(NOW, 0).unwrap()
}

fn blob() -> BlobRef {
    BlobRef {
        id: BlobId::new(),
        size: 80,
        sha256: ContentHash::of(b"diff"),
    }
}

fn changes(diff: DiffBody) -> WorkdirAnswer {
    WorkdirAnswer::Changes(ChangesResult::Changes(ChangeSet {
        at: at(),
        branch: Some("main".into()),
        head: Some("1a2b3c4".into()),
        files: vec![ChangedFile {
            path: "a.txt".into(),
            from: None,
            change: FileChange::Modified,
            added: Some(1),
            removed: Some(1),
            diff,
        }],
        total: 1,
    }))
}

fn file(path: &str, blob: &BlobRef) -> WorkdirAnswer {
    WorkdirAnswer::File(FileResult::File {
        at: at(),
        path: path.into(),
        size: blob.size,
        content: FileBody::Blob(blob.clone()),
    })
}

fn dir(path: &str) -> WorkdirPane {
    WorkdirPane::Dir { path: path.into() }
}

#[test]
fn it_opens_on_the_changes_and_reads_them_once() {
    let mut f = Fixture::new();
    let shown = f.open();
    assert_eq!(shown.pane, WorkdirPane::Changes);
    assert_eq!(shown.fetch.as_ref().unwrap().label, "Loading\u{2026}");
    assert_eq!(shown.wording(), None, "the fetch label says it");
    let ask = f.answer(Ok(changes(DiffBody::Omitted)));
    assert_eq!(ask, WorkdirAsk::Changes { session: f.session });

    let shown = f.synced().unwrap().unwrap();
    assert!(shown.header.starts_with("main @ 1a2b3c4"), "{shown:?}");
    assert_eq!(shown.changes()[0].mark, 'M');
    assert_eq!(shown.changes()[0].path, "a.txt");
    assert!(!shown.can_go_back);
    assert_eq!(f.synced(), None, "nothing changed");

    f.on(|page, modules| page.show(WorkdirPane::Changes, modules, NOW));
    assert_eq!(f.asked().0, []);
    f.on(|page, modules| page.refresh(modules, NOW));
    assert_eq!(f.asked().0.len(), 1);
}

#[test]
fn a_diff_asks_for_its_content_once_and_not_after_a_stop() {
    let mut f = Fixture::new();
    f.open();
    let content = blob();
    // The diff is shown before its read is answered, so the answer brings it.
    f.on(|page, modules| {
        let pane = WorkdirPane::Diff {
            path: "a.txt".into(),
            untracked: false,
        };
        page.show(pane, modules, NOW)
    });
    f.answer(Ok(changes(DiffBody::Blob(content.clone()))));
    let shown = f.synced().unwrap().unwrap();
    assert_eq!(shown.header, "M a.txt  +1 \u{2212}1");
    assert_eq!(shown.content().unwrap().blob.blob_id, content.id);
    assert_eq!(f.asked().1, [content.id]);

    f.core
        .dispatch(Action::StopBlobDownload(content.id))
        .unwrap();
    f.synced();
    f.synced();
    assert_eq!(f.asked().1, []);
    f.on(|page, modules| page.download_blob(content.id, modules, NOW));
    assert_eq!(f.asked().1, [content.id]);
    f.on(|page, modules| page.download_blob(BlobId::new(), modules, NOW));
    assert_eq!(f.asked().1, [], "not on the page");
}

#[test]
fn a_synced_screen_asks_for_nothing_and_the_follow_asks() {
    let mut f = Fixture::new();
    f.open();
    let content = blob();
    f.on(|page, modules| {
        let pane = WorkdirPane::Diff {
            path: "a.txt".into(),
            untracked: false,
        };
        page.show(pane, modules, NOW)
    });
    f.answer(Ok(changes(DiffBody::Blob(content.clone()))));

    assert!(f.page.synced(&f.core, NOW).is_some());
    let (reads, blobs) = f.asked();
    assert_eq!((reads, blobs), (Vec::new(), Vec::new()));
    f.page.follow(WorkdirModules { core: &mut f.core });
    assert_eq!(f.asked().1, [content.id]);
}

#[test]
fn back_walks_up_and_the_files_open_where_they_were_left() {
    let mut f = Fixture::new();
    f.open();
    let shown = f.on(|page, modules| page.show_files(modules, NOW));
    assert_eq!((shown.pane, shown.can_go_back), (dir(""), false));
    let pane = WorkdirPane::File {
        path: "src/ui/a.rs".into(),
    };
    f.on(|page, modules| page.show(pane, modules, NOW));
    for (up, more) in [("src/ui", true), ("src", true), ("", false), ("", false)] {
        let shown = f.on(|page, modules| page.back(modules, NOW));
        assert_eq!((shown.pane, shown.can_go_back), (dir(up), more));
    }
    f.on(|page, modules| page.show(dir("src"), modules, NOW));
    f.on(|page, modules| page.show(WorkdirPane::Commits, modules, NOW));
    let shown = f.on(|page, modules| page.show_files(modules, NOW));
    assert_eq!(shown.pane, dir("src"));
}

#[test]
fn a_directory_lists_directories_first_with_what_each_opens() {
    let mut f = Fixture::new();
    f.open();
    f.asked();
    f.on(|page, modules| page.show(dir("src"), modules, NOW));
    let entry = |name: &str, kind, size| DirEntry {
        name: name.into(),
        kind,
        size,
    };
    f.answer(Ok(WorkdirAnswer::List(ListResult::Listed {
        at: at(),
        path: "src".into(),
        entries: vec![
            entry("b.rs", EntryKind::File, Some(812)),
            entry("a", EntryKind::Dir, None),
        ],
        truncated: false,
    })));
    let shown = f.synced().unwrap().unwrap();
    let rows: Vec<_> = shown
        .entries()
        .iter()
        .map(|e| (e.name.as_str(), e.detail.as_deref(), e.opens.clone()))
        .collect();
    let b = WorkdirPane::File {
        path: "src/b.rs".into(),
    };
    assert_eq!(
        rows,
        [("a/", None, dir("src/a")), ("b.rs", Some("812 B"), b)]
    );
}

/// Opens the page offline-ready: `site/page.html` was downloaded once, and its
/// blob is on the device.
fn with_a_copy(f: &mut Fixture) -> PathBuf {
    f.open();
    f.asked();
    f.on(|page, modules| page.download("site/page.html".into(), modules, NOW));
    let copy = blob();
    f.answer(Ok(file("site/page.html", &copy)));
    let path = f._dir.path().join("copy");
    std::fs::write(&path, "x").unwrap();
    f.seam
        .blob_status(
            copy.id,
            skywave_replica::BlobStatus::Available { path: path.clone() },
        )
        .unwrap();
    f.asked();
    path
}

fn open_page(f: &mut Fixture) -> WorkdirScreen {
    f.on(|page, modules| page.open_file("site/page.html".into(), modules, NOW))
}

#[test]
fn open_waits_for_the_answer_to_its_own_ask_and_opens_once() {
    let mut f = Fixture::new();
    let path = with_a_copy(&mut f);
    assert_eq!(open_page(&mut f).opened, None, "the copy may be old");
    f.answer(Err(TransportError::Timeout));
    let opened = f.synced().unwrap().unwrap().opened.unwrap();
    assert_eq!((opened.number, &opened.path), (1, &path));
    assert_eq!(opened.name, "page.html");
    assert!(opened.stale.unwrap().contains("site/page.html"));
    assert_eq!(f.synced(), None, "not opened again");
    assert_eq!(f.on(|page, m| page.refresh(m, NOW)).opened, None);
}

#[test]
fn offline_the_old_copy_opens_at_once_and_counts_on() {
    let mut f = Fixture::new();
    with_a_copy(&mut f);
    f.seam.set_link(PairedLink::Reconnecting {
        attempt: 1,
        retry_at: at(),
        offline_since: at(),
        reason: skywave_replica::LinkFailure::Unreachable,
    });
    assert_eq!(open_page(&mut f).opened.unwrap().number, 1);
    assert_eq!(open_page(&mut f).opened.unwrap().number, 2);
}

#[test]
fn a_cancel_and_a_close_drop_the_file_waiting_to_open() {
    let mut f = Fixture::new();
    with_a_copy(&mut f);
    open_page(&mut f);
    let shown = f.on(|page, m| page.cancel_download("site/page.html".into(), m, NOW));
    assert_eq!(shown.opened, None, "not even the old copy");
    assert!(shown.downloads[0].stage.failed());

    f.asked();
    open_page(&mut f);
    f.page.close(1);
    f.open();
    f.answer(Err(TransportError::Timeout));
    assert_eq!(f.synced().unwrap().unwrap().opened, None);
}

#[test]
fn a_push_shows_where_it_stands_and_needs_a_path() {
    let mut f = Fixture::new();
    f.open();
    let source = PathBuf::from("/home/me/notes.txt");
    let blank = f.on(|page, m| page.push(source.clone(), "  ", None, m, NOW));
    let proposal = blank.push_proposal.unwrap();
    assert_eq!((proposal.number, proposal.path.as_str()), (1, ""));
    assert_eq!(proposal.source, source);
    assert!(proposal.problem.is_some(), "the field says why");
    assert!(blank.pushes.is_empty(), "nothing sent");

    let shown = f.on(|page, m| page.push(source, " docs/notes.txt ", None, m, NOW));
    assert_eq!(shown.pushes[0].path, "docs/notes.txt");
    assert_eq!(shown.pushes[0].stage, PushStage::Sending);
    let req = std::iter::from_fn(|| f.seam.next_request())
        .find_map(|request| match request {
            Request::PushWorkdirFile { req, .. } => Some(req),
            _ => None,
        })
        .unwrap();
    let there = ContentHash::of(b"other");
    let exists = PushOutcome::Written(WriteFileResult::Exists {
        sha256: there,
        size: 5,
    });
    f.seam
        .workdir_pushed(req, f.session, "docs/notes.txt".into(), Ok(exists))
        .unwrap();
    let shown = f.synced().unwrap().unwrap();
    assert_eq!(shown.pushes[0].stage, PushStage::Exists(there));
}

#[test]
fn a_picked_file_is_proposed_into_the_last_directory_shown_once() {
    let mut f = Fixture::new();
    f.open();
    let source = PathBuf::from("/home/me/notes.txt");
    let pick =
        |page: &mut WorkdirPage, m: WorkdirModules<'_>| page.propose_push(source.clone(), m, NOW);
    let shown = f.on(pick);
    let proposal = shown.push_proposal.unwrap();
    assert_eq!((proposal.number, proposal.path.as_str()), (1, "notes.txt"));
    assert_eq!(proposal.source, source);

    f.on(|page, m| page.show(dir("src"), m, NOW));
    let proposal = f.on(pick).push_proposal.unwrap();
    assert_eq!(
        (proposal.number, proposal.path.as_str()),
        (2, "src/notes.txt")
    );
    let shown = f.on(|page, m| page.refresh(m, NOW));
    assert_eq!(shown.push_proposal, None, "asked once");
}

#[test]
fn what_the_head_could_not_do_is_said_while_open() {
    let mut f = Fixture::new();
    let failed =
        |page: &WorkdirPage| page.open_failed("page.html".into(), "no app for this file".into());
    assert_eq!(failed(&f.page), None, "closed");
    f.open();
    let said = |answer: Option<Answer>| answer.unwrap().unwrap_err().to_string();
    assert_eq!(
        said(failed(&f.page)),
        "page.html did not open on this device: no app for this file"
    );
    let save = f.page.save_failed("out/c.zip".into(), "disk full".into());
    assert_eq!(
        said(save),
        "out/c.zip was not saved: disk full. Save it again."
    );
}

#[test]
fn a_session_not_here_and_a_closed_page() {
    let mut f = Fixture::new();
    let modules = WorkdirModules { core: &mut f.core };
    let gone = f.page.open(1, SessionId::new(), modules, NOW);
    assert_eq!(gone, Err(WorkdirPageError::Gone));
    f.open();
    f.page.close(7);
    assert!(f.page.is_open(), "the close of another visit");
    f.page.close(1);
    assert_eq!(f.synced(), None);
    let modules = WorkdirModules { core: &mut f.core };
    assert_eq!(f.page.refresh(modules, NOW), None);
}

#[test]
fn the_text_shown_is_a_diffs_lines_by_kind_or_a_files_plain_ones() {
    use skywave_present::workdir::DiffLine;

    let mut f = Fixture::new();
    f.open();
    let diff = blob();
    f.answer(Ok(changes(DiffBody::Blob(diff.clone()))));
    let path = f._dir.path().join("diff");
    std::fs::write(&path, "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n---x\n+y\n").unwrap();
    let here = skywave_replica::BlobStatus::Available { path };
    f.seam.blob_status(diff.id, here).unwrap();
    let pane = WorkdirPane::Diff {
        path: "a.txt".into(),
        untracked: false,
    };
    let shown = f.on(|page, modules| page.show(pane, modules, NOW));
    let text = shown.content().unwrap().text.clone().unwrap().unwrap();
    let kinds: Vec<_> = text.lines.iter().filter_map(|line| line.kind).collect();
    // Inside a hunk `---x` is content, not a header.
    let expected = [
        DiffLine::FileHeader,
        DiffLine::FileHeader,
        DiffLine::Hunk,
        DiffLine::Removed,
        DiffLine::Added,
    ];
    assert_eq!(kinds, expected);
    assert_eq!(text.cut, None);
}

/// Shows the file at `path`, whose content `blob` is on the device as `text`.
fn show_a_file(f: &mut Fixture, path: &str, blob: &BlobRef, text: &str) -> WorkdirScreen {
    f.asked();
    let pane = WorkdirPane::File { path: path.into() };
    f.on(|page, modules| page.show(pane, modules, NOW));
    f.answer(Ok(file(path, blob)));
    let local = f._dir.path().join(blob.id.0.to_string());
    std::fs::write(&local, text).unwrap();
    let here = skywave_replica::BlobStatus::Available { path: local };
    f.seam.blob_status(blob.id, here).unwrap();
    f.synced().unwrap().unwrap()
}

#[test]
fn the_head_is_given_a_text_once_until_another_or_the_next_open() {
    let mut f = Fixture::new();
    let shown = f.open();
    assert_eq!(f.page.text_update(&shown), None, "a list has no text");
    let (a, b) = (blob(), blob());

    let shown = show_a_file(&mut f, "a.txt", &a, "one\ntwo\n");
    let update = f.page.text_update(&shown).unwrap();
    assert_eq!((update.session, update.blob), (f.session, a.id));
    assert_eq!(update.text.lines.len(), 2);
    let shown = f.on(|page, m| page.download("b.txt".into(), m, NOW));
    assert_eq!(f.page.text_update(&shown), None, "the head holds it");

    // From a list back to the same file: the head still holds it.
    let shown = f.on(|page, m| page.back(m, NOW));
    assert_eq!(f.page.text_update(&shown), None);
    let pane = WorkdirPane::File {
        path: "a.txt".into(),
    };
    let shown = f.on(|page, m| page.show(pane.clone(), m, NOW));
    assert!(shown.content().unwrap().text.is_some());
    assert_eq!(f.page.text_update(&shown), None);

    let shown = show_a_file(&mut f, "b.txt", &b, "three\n");
    assert_eq!(f.page.text_update(&shown).unwrap().blob, b.id);
    let shown = f.on(|page, m| page.show(pane.clone(), m, NOW));
    assert_eq!(f.page.text_update(&shown).unwrap().blob, a.id);

    f.open();
    let shown = f.on(|page, m| page.show(pane, m, NOW));
    assert_eq!(f.page.text_update(&shown).unwrap().blob, a.id);
}

#[test]
fn a_text_that_cannot_be_read_is_an_error_on_the_screen_alone() {
    let mut f = Fixture::new();
    f.open();
    let gone = blob();
    let path = f._dir.path().join(gone.id.0.to_string());
    let shown = show_a_file(&mut f, "a.txt", &gone, "one\n");
    assert!(f.page.text_update(&shown).is_some());

    f.open();
    std::fs::remove_file(path).unwrap();
    let pane = WorkdirPane::File {
        path: "a.txt".into(),
    };
    let shown = f.on(|page, m| page.show(pane, m, NOW));
    assert!(shown.content().unwrap().text.clone().unwrap().is_err());
    assert_eq!(f.page.text_update(&shown), None);
}

use std::ops::Range;

use skywave_proto::{BlobRef, ContentHash, ContextId, Event, EventBatch, EventKind, ShellEnd};
use skywave_replica::{BlobStatus, DeviceId, PairedCredentials, Seam, Seq, SessionId};

use super::*;

/// A paired core with no engine and one session, whose shell run left a
/// 60-line output; the page is closed.
struct Fixture {
    dir: tempfile::TempDir,
    core: Core,
    seam: Seam,
    session: SessionId,
    output: BlobId,
    page: CropPage,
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
        let f = Fixture {
            dir,
            core,
            seam,
            session: SessionId::new(),
            output: BlobId::new(),
            page: CropPage::default(),
        };
        f.log(EventKind::SessionCreated {
            workdir: "/srv/work".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        });
        f.log(EventKind::ShellFinished {
            run: CommandId::new(),
            by: DeviceId::new(),
            started_at: None,
            command_line: "make".into(),
            end: ShellEnd::Exited { code: 0 },
            cwd: None,
            preview: "line 60".into(),
            lines: 60,
            truncated: true,
            output: Some(BlobRef {
                id: f.output,
                size: 4096,
                sha256: ContentHash::of(b""),
            }),
        });
        f
    }

    fn log(&self, kind: EventKind) {
        let event = Event {
            session_id: self.session,
            at: chrono::DateTime::from_timestamp(1_793_448_000, 0).unwrap(),
            command_id: None,
            context: ContextId::first_of(self.session),
            kind,
        };
        self.seam
            .apply_events(&EventBatch {
                from: Seq(self.seam.cursor().unwrap().0 + 1),
                events: vec![event],
            })
            .unwrap();
    }

    fn on<T>(&mut self, op: impl FnOnce(&mut CropPage, CropModules<'_>) -> T) -> T {
        op(
            &mut self.page,
            CropModules {
                core: &mut self.core,
            },
        )
    }

    fn open(&mut self) -> Crop {
        let output = self.output;
        crop(Some(self.on(|page, modules| {
            page.open(1, output, "make", modules.core)
        })))
    }

    /// The output is on this device.
    fn downloaded(&self) {
        let path = self.dir.path().join("make-output");
        let mut text = String::from("\x1b[1mline 1\x1b[0m\nline\t2\n");
        for n in 3..=60 {
            text.push_str(&format!("line {n}\n"));
        }
        std::fs::write(&path, text).unwrap();
        self.seam
            .blob_status(self.output, BlobStatus::Available { path })
            .unwrap();
    }

    /// The ids of the indexes asked for since the last call.
    fn asked(&self) -> Vec<u64> {
        std::iter::from_fn(|| self.seam.next_request())
            .filter_map(|request| match request {
                Request::IndexLines { req, .. } => Some(req),
                _ => None,
            })
            .collect()
    }

    /// The index of the downloaded output's lines, as the engine builds it.
    fn index(&self) -> Arc<LineIndex> {
        Arc::new(LineIndex::open(&self.dir.path().join("make-output")).unwrap())
    }

    /// Hands the page the index it asked for in request `req`.
    fn indexed(&mut self, req: u64) -> Option<CropScreen> {
        let index = self.index();
        self.on(|page, modules| page.indexed(req, Ok(index), modules.core))
    }

    /// The windows asked for since the last call, each with its request's id.
    fn windows(&self) -> Vec<(u64, Range<u32>)> {
        std::iter::from_fn(|| self.seam.next_request())
            .filter_map(|request| match request {
                Request::ReadLines { req, window, .. } => Some((req, window)),
                _ => None,
            })
            .collect()
    }

    /// The one window asked for since the last call.
    fn window(&self) -> (u64, Range<u32>) {
        let [window] = <[_; 1]>::try_from(self.windows()).unwrap();
        window
    }

    /// Reads `window` for the page's request `req`, as the engine does.
    fn lines_read(&mut self, req: u64, window: Range<u32>) -> Option<CropScreen> {
        let texts = self
            .index()
            .texts(window.start.into()..window.end.into())
            .unwrap();
        self.on(|page, modules| page.lines_read(req, Ok(texts), modules.core))
    }

    /// The page once the lines it asks for by `show_lines` are read.
    fn show_lines(&mut self, from: u32, count: u32) -> Ready {
        self.on(|page, modules| page.show_lines(from, count, modules.core));
        let (req, window) = self.window();
        ready(self.lines_read(req, window))
    }

    /// The page open on the output, here and indexed.
    fn ready() -> Fixture {
        let mut f = Fixture::new();
        f.downloaded();
        f.open();
        let req = f.asked()[0];
        f.indexed(req);
        f
    }
}

fn crop(screen: Option<CropScreen>) -> Crop {
    match screen {
        Some(CropScreen::Crop(crop)) => *crop,
        other => panic!("not the page: {other:?}"),
    }
}

fn ready(screen: Option<CropScreen>) -> Ready {
    match crop(screen).content {
        Content::Ready(ready) => ready,
        other => panic!("not ready: {other:?}"),
    }
}

fn message(content: &Content) -> &str {
    match content {
        Content::Unready { message, .. } => message,
        Content::Ready(ready) => panic!("ready: {ready:?}"),
    }
}

fn span(first: u32, count: u32) -> LineSpan {
    LineSpan { first, count }
}

#[test]
fn an_output_not_here_offers_its_download_and_is_indexed_once_it_came() {
    let mut f = Fixture::new();
    let page = f.open();
    assert_eq!(
        message(&page.content),
        "This output isn't on this device. Download 4.0 KiB to choose lines."
    );
    assert!(matches!(
        page.content,
        Content::Unready {
            download: Some(_),
            ..
        }
    ));
    assert!(f.asked().is_empty());

    f.downloaded();
    let page = crop(f.on(|page, modules| page.synced(modules.core)));
    assert_eq!(message(&page.content), "Counting its lines…");
    let asked = f.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(f.on(|page, modules| page.synced(modules.core)), None);
    assert!(f.asked().is_empty(), "asked for once");

    assert_eq!(f.indexed(asked[0] + 1), None);
    let screen = f.indexed(asked[0]);
    let shown = ready(screen);
    assert_eq!((shown.lines, shown.window), (60, None));
    assert_eq!(shown.keeps_label, "keeps 0 of 60 lines");
    assert_eq!(shown.confirmation, None);
    let labels: Vec<_> = shown.presets.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, ["First 50", "Last 50"]);
}

#[test]
fn an_index_for_a_page_closed_or_on_another_output_since_changes_nothing() {
    let mut f = Fixture::new();
    f.downloaded();
    f.open();
    let late = f.asked()[0];
    f.page.close(1);
    assert_eq!(f.indexed(late), None);
    assert!(!f.page.is_open());

    f.open();
    let late = f.asked()[0];
    let other = BlobId::new();
    let opened = f.on(|page, modules| page.open(2, other, "test", modules.core));
    assert_eq!(f.indexed(late), None);
    let page = f.on(|page, modules| page.show_lines(0, 3, modules.core));
    assert_eq!(page, Some(opened));
    assert!(f.windows().is_empty());
}

/// One read at a time: the lines read stay until the next are here, and of
/// what was asked for meanwhile only the last is read.
#[test]
fn lines_asked_for_while_others_are_read_come_next() {
    let mut f = Fixture::ready();
    let shown = ready(f.on(|page, modules| page.show_lines(0, 3, modules.core)));
    assert_eq!(shown.window, None);
    f.on(|page, modules| page.show_lines(10, 3, modules.core));
    f.on(|page, modules| page.show_lines(20, 3, modules.core));
    let (first, window) = f.window();
    assert_eq!(window, 0..3);

    assert_eq!(f.lines_read(first + 1, 5..8), None);
    let shown = ready(f.lines_read(first, window));
    assert_eq!(shown.window.unwrap().from, 0);
    let (second, window) = f.window();
    assert_eq!(window, 20..23);
    let shown = ready(f.on(|page, modules| page.toggle(0, 0, modules.core)));
    assert!(shown.window.unwrap().lines[0].kept);
    let shown = ready(f.lines_read(second, window));
    assert_eq!(shown.window.unwrap().from, 20);
    assert!(f.windows().is_empty());
}

#[test]
fn an_output_that_went_is_indexed_and_read_anew_once_it_is_back() {
    let mut f = Fixture::ready();
    let shown = f.show_lines(0, 3);
    f.seam
        .blob_status(f.output, BlobStatus::NotDownloaded)
        .unwrap();
    let page = crop(f.on(|page, modules| page.synced(modules.core)));
    assert!(message(&page.content).starts_with("This output isn't on this device"));

    f.downloaded();
    f.on(|page, modules| page.synced(modules.core));
    let req = f.asked()[0];
    assert_eq!(ready(f.indexed(req)).window, None);
    let (req, window) = f.window();
    assert_eq!(ready(f.lines_read(req, window)), shown);
}

#[test]
fn an_output_that_cannot_be_read_says_why() {
    let mut f = Fixture::new();
    f.downloaded();
    f.open();
    let req = f.asked()[0];
    let screen = f.on(|page, modules| page.indexed(req, Err("denied".into()), modules.core));
    let content = crop(screen).content;
    assert_eq!(message(&content), "Cannot read it here: denied");

    let mut f = Fixture::ready();
    f.on(|page, modules| page.show_lines(0, 3, modules.core));
    let (req, _) = f.window();
    let screen = f.on(|page, modules| page.lines_read(req, Err("gone".into()), modules.core));
    let content = crop(screen).content;
    assert_eq!(message(&content), "Cannot read it here: gone");
}

#[test]
fn the_window_is_cleaned_cut_to_the_lines_there_are_and_marks_the_kept() {
    let mut f = Fixture::ready();
    f.on(|page, modules| page.set_keep(&[span(40, 10), span(1, 45)], modules.core));
    let shown = f.show_lines(0, 3);
    assert_eq!(shown.keep, [span(1, 49)]);
    let line = |text: &str, kept| Line {
        text: text.into(),
        kept,
    };
    assert_eq!(
        shown.window,
        Some(Window {
            from: 0,
            lines: vec![
                line("line 1", false),
                line("line    2", true),
                line("line 3", true)
            ],
        })
    );
    let shown = f.show_lines(58, 10);
    let window = shown.window.unwrap();
    assert_eq!((window.from, window.lines.len()), (58, 2));
}

#[test]
fn toggles_build_on_each_other_and_ignore_lines_not_there() {
    let mut f = Fixture::ready();
    f.on(|page, modules| page.toggle(9, 3, modules.core));
    let shown = ready(f.on(|page, modules| page.toggle(4, 4, modules.core)));
    assert_eq!(shown.keep, [span(3, 1), span(5, 5)]);
    let shown = ready(f.on(|page, modules| page.toggle(59, 60, modules.core)));
    assert_eq!(shown.keep, [span(3, 1), span(5, 5)]);
}

#[test]
fn a_confirmed_crop_is_queued_and_ends_the_page() {
    let mut f = Fixture::ready();
    let output = f.output;
    let shown = ready(f.on(|page, modules| page.set_keep(&[span(0, 50)], modules.core)));
    assert_eq!(shown.confirmation, Some(crop_confirmation(50, 60)));

    // Not the selection on screen: nothing is queued.
    let screen = f.on(|page, modules| page.crop(&[span(0, 10)], modules));
    ready(screen.unwrap());
    assert_eq!(f.core.blob_pending(output), None);

    let screen = f.on(|page, modules| page.crop(&[span(0, 50)], modules));
    assert_eq!(screen, Ok(Some(CropScreen::Sent(output))));
    assert!(!f.page.is_open());
    let pending = f.core.blob_pending(output).unwrap();
    assert_eq!(pending.kind, BlobCommand::Crop);

    // Opened again, it offers to take the crop back instead of another.
    f.open();
    let req = f.asked()[0];
    f.indexed(req);
    let page = crop(f.on(|page, modules| page.set_keep(&[span(0, 50)], modules.core)));
    let note = page.pending.unwrap();
    assert_eq!(note.note, "Crop queued");
    assert!(matches!(page.content, Content::Ready(ready) if ready.confirmation.is_none()));
    let page = f.on(|page, modules| page.discard(note.discard.unwrap(), modules));
    let page = crop(page.unwrap());
    assert_eq!(page.pending, None);
    assert!(matches!(page.content, Content::Ready(ready) if ready.confirmation.is_some()));
}

#[test]
fn a_crop_that_cannot_be_saved_says_so_and_keeps_the_selection() {
    let mut f = Fixture::ready();
    f.on(|page, modules| page.set_keep(&[span(0, 50)], modules.core));
    f.core.db().refuse_writes().unwrap();
    let screen = f.on(|page, modules| page.crop(&[span(0, 50)], modules));
    let error = CropPageError::NotCropped {
        title: "make".into(),
    };
    assert_eq!(screen, Err(error));
    let shown = ready(f.on(|page, modules| page.show_lines(0, 1, modules.core)));
    assert_eq!(shown.keep, [span(0, 50)]);
}

#[test]
fn an_output_deleted_elsewhere_leaves_nothing_to_crop() {
    let mut f = Fixture::ready();
    f.log(EventKind::BlobDeleted {
        blob: f.output,
        holds: skywave_proto::BlobUse::ShellOutput,
        by: DeviceId::new(),
    });
    let page = crop(f.on(|page, modules| page.synced(modules.core)));
    assert!(message(&page.content).starts_with("This output was deleted or cropped since"));
}

#[test]
fn only_its_own_close_ends_the_page() {
    let mut f = Fixture::new();
    f.open();
    f.page.close(2);
    assert!(f.page.is_open());
    f.page.close(1);
    assert_eq!(f.on(|page, modules| page.toggle(0, 0, modules.core)), None);
    assert_eq!(f.on(|page, modules| page.synced(modules.core)), None);
}

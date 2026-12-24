//! The crop page's mapping: intents to calls of its controller, and its screen
//! to [`CropShown`].

use std::sync::Arc;

use skywave_pages::pages::crop::{
    Content, Crop, CropModules, CropPage, CropScreen, Line, Preset, Window,
};
use skywave_replica::{LineIndex, LineSpan};

use super::forward::PageIntent;
use super::{Out, Shared};
use crate::intents;
use crate::signals::{
    CropContent, CropIntent, CropLine, CropPresetView, CropScreen as CropScreenView, CropShown,
    CropWindow, LineSpanView,
};
use crate::views::blob_facts;

impl PageIntent for CropIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            CropIntent::Open { epoch, .. } => Some(*epoch),
            CropIntent::Close { .. }
            | CropIntent::ShowLines { .. }
            | CropIntent::Toggle { .. }
            | CropIntent::SetKeep { .. }
            | CropIntent::Download
            | CropIntent::Crop { .. }
            | CropIntent::Discard { .. } => None,
        }
    }
}

/// Answers one crop intent with the page's screen, or why it did nothing.
/// Nothing while the page is closed.
pub(crate) fn handle(shared: &mut Shared, page: &mut CropPage, intent: CropIntent) -> Option<Out> {
    let core = &shared.core;
    answer(match intent {
        CropIntent::Open {
            epoch: _,
            visit,
            blob_id,
            title,
        } => intents::id("blob", &blob_id).map(|blob| Some(page.open(visit, blob, &title, core))),
        CropIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        CropIntent::ShowLines { from, count } => Ok(page.show_lines(from, count, core)),
        CropIntent::Toggle { first, last } => Ok(page.toggle(first, last, core)),
        CropIntent::SetKeep { keep } => Ok(page.set_keep(&spans(&keep), core)),
        CropIntent::Download => page
            .download(modules(shared))
            .map_err(|error| error.to_string()),
        CropIntent::Crop { keep } => page
            .crop(&spans(&keep), modules(shared))
            .map_err(|error| error.to_string()),
        CropIntent::Discard { command_id } => {
            intents::id("command", &command_id).and_then(|command| {
                page.discard(command, modules(shared))
                    .map_err(|error| error.to_string())
            })
        }
    })
}

/// Hands the page the index of its output's lines, the answer to its request
/// `req`.
pub(crate) fn indexed(
    shared: &Shared,
    page: &mut CropPage,
    req: u64,
    result: Result<Arc<LineIndex>, String>,
) -> Option<Out> {
    answer(Ok(page.indexed(req, result, &shared.core)))
}

/// Hands the page the texts of the lines it asked for in request `req`.
pub(crate) fn lines_read(
    shared: &Shared,
    page: &mut CropPage,
    req: u64,
    result: Result<Vec<String>, String>,
) -> Option<Out> {
    answer(Ok(page.lines_read(req, result, &shared.core)))
}

/// The page if the replica's change changed it. `None` while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut CropPage) -> Option<Out> {
    answer(Ok(page.synced(&shared.core)))
}

fn modules(shared: &mut Shared) -> CropModules<'_> {
    CropModules {
        core: &mut shared.core,
    }
}

fn answer(screen: Result<Option<CropScreen>, String>) -> Option<Out> {
    Some(Out::Crop(match screen {
        Ok(screen) => match screen? {
            CropScreen::Crop(crop) => CropShown::Crop {
                crop: Box::new(view(*crop)),
            },
            CropScreen::Sent(blob) => CropShown::Sent {
                blob_id: blob.0.to_string(),
            },
        },
        Err(message) => CropShown::Failed { message },
    }))
}

fn view(crop: Crop) -> CropScreenView {
    let (pending_note, discard) = match crop.pending {
        Some(pending) => (Some(pending.note), pending.discard),
        None => (None, None),
    };
    CropScreenView {
        blob_id: crop.blob.0.to_string(),
        title: crop.title,
        pending_note,
        discard_id: discard.map(|command| command.0.to_string()),
        content: content(crop.content),
    }
}

fn content(content: Content) -> CropContent {
    match content {
        Content::Unready { message, download } => CropContent::Unready {
            message,
            download: download.as_ref().map(blob_facts),
        },
        Content::Ready(ready) => CropContent::Ready {
            lines: ready.lines,
            keep: span_views(&ready.keep),
            presets: ready.presets.into_iter().map(preset).collect(),
            keeps_label: ready.keeps_label,
            confirmation: ready.confirmation,
            window: ready.window.map(window),
        },
    }
}

fn preset(preset: Preset) -> CropPresetView {
    CropPresetView {
        label: preset.label,
        keep: span_views(&preset.keep),
    }
}

fn window(window: Window) -> CropWindow {
    CropWindow {
        from: window.from,
        lines: window
            .lines
            .into_iter()
            .map(|Line { text, kept }| CropLine { text, kept })
            .collect(),
    }
}

fn span_views(spans: &[LineSpan]) -> Vec<LineSpanView> {
    spans
        .iter()
        .map(|&LineSpan { first, count }| LineSpanView { first, count })
        .collect()
}

fn spans(views: &[LineSpanView]) -> Vec<LineSpan> {
    views
        .iter()
        .map(|&LineSpanView { first, count }| LineSpan { first, count })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{
        BlobRef, ContentHash, DeviceId, Event, EventBatch, EventKind, Seq, SessionId, ShellEnd,
    };
    use skywave_replica::{
        BlobId, BlobStatus, CommandId, ContextId, LinkReport, PageAnswer, PairedLink,
        Request as CoreRequest, SyncReport,
    };

    use super::super::Request;
    use super::super::tests::{Synced, hello, linked, next_request};
    use super::*;
    use crate::signals::{BlobStateKind, LinkIntent};

    /// An online worker with the page open on the 3-line output of `make`,
    /// which is not on this device.
    fn opened() -> (Synced, BlobId) {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let (session, output) = (SessionId::new(), BlobId::new());
        let event = |kind| Event {
            session_id: session,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session),
            kind,
        };
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(1),
            events: vec![
                event(EventKind::SessionCreated {
                    workdir: "/srv/work".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                }),
                event(EventKind::ShellFinished {
                    run: CommandId::new(),
                    by: DeviceId::new(),
                    started_at: None,
                    command_line: "make".into(),
                    end: ShellEnd::Exited { code: 0 },
                    cwd: None,
                    preview: "three".into(),
                    lines: 3,
                    truncated: true,
                    output: Some(BlobRef {
                        id: output,
                        size: 4096,
                        sha256: ContentHash::of(b""),
                    }),
                }),
            ],
        }));
        let open = CropIntent::Open {
            epoch: 0,
            visit: 1,
            blob_id: output.0.to_string(),
            title: "make".into(),
        };
        let shown = page(answer(&mut synced, open));
        assert_eq!(
            (shown.blob_id, shown.title),
            (output.0.to_string(), "make".into())
        );
        let CropContent::Unready {
            download: Some(download),
            ..
        } = shown.content
        else {
            panic!("expected its download, got {:?}", shown.content);
        };
        assert_eq!(download.blob_id, output.0.to_string());
        assert_ne!(download.state, BlobStateKind::Available);
        (synced, output)
    }

    /// [`opened`], with the output downloaded and its lines indexed.
    fn ready(dir: &tempfile::TempDir) -> (Synced, BlobId) {
        let (mut synced, output) = opened();
        let path = dir.path().join("output");
        std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
        let seam = synced.replica.core.seam();
        seam.blob_status(output, BlobStatus::Available { path })
            .unwrap();
        let shown = page(synced.worker.answer(next_request()));
        assert!(
            matches!(shown.content, CropContent::Unready { download: None, .. }),
            "{shown:?}"
        );
        let shown = page(engine_reads(&mut synced));
        assert!(
            matches!(
                shown.content,
                CropContent::Ready {
                    lines: 3,
                    window: None,
                    ..
                }
            ),
            "{shown:?}"
        );
        (synced, output)
    }

    /// Plays the engine for the one read of the output the page asked for: the
    /// worker's answer to what was read.
    fn engine_reads(synced: &mut Synced) -> Vec<Out> {
        let (req, answer) = synced
            .requests
            .try_iter()
            .find_map(|request| match request {
                CoreRequest::IndexLines { req, path } => {
                    let index = LineIndex::open(&path).map(Arc::new);
                    let index = index.map_err(|error| error.to_string());
                    Some((req, PageAnswer::LinesIndexed(index)))
                }
                CoreRequest::ReadLines { req, index, window } => {
                    let texts = index.texts(window.start.into()..window.end.into());
                    let texts = texts.map_err(|error| error.to_string());
                    Some((req, PageAnswer::LinesRead(texts)))
                }
                _ => None,
            })
            .unwrap();
        let report = SyncReport::Answer { req, answer };
        synced.worker.answer(Request::Sync(report))
    }

    fn answer(synced: &mut Synced, intent: CropIntent) -> Vec<Out> {
        synced.worker.answer(Request::Crop(intent))
    }

    /// The page's screen, the one crop answer in `outs`.
    fn page(outs: Vec<Out>) -> CropScreenView {
        match shown(outs) {
            CropShown::Crop { crop } => *crop,
            other => panic!("expected the page, got {other:?}"),
        }
    }

    fn shown(outs: Vec<Out>) -> CropShown {
        let crops: Vec<_> = outs
            .into_iter()
            .filter_map(|out| match out {
                Out::Crop(shown) => Some(shown),
                _ => None,
            })
            .collect();
        <[_; 1]>::try_from(crops).unwrap()[0].clone()
    }

    fn span(first: u32, count: u32) -> LineSpanView {
        LineSpanView { first, count }
    }

    #[test]
    fn the_lines_and_the_selection_go_out_and_a_confirmed_crop_ends_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let (mut synced, output) = ready(&dir);
        answer(&mut synced, CropIntent::ShowLines { from: 1, count: 9 });
        page(engine_reads(&mut synced));
        answer(
            &mut synced,
            CropIntent::SetKeep {
                keep: vec![span(1, 2)],
            },
        );
        let shown = page(answer(
            &mut synced,
            CropIntent::Toggle { first: 2, last: 2 },
        ));
        let CropContent::Ready {
            keep,
            keeps_label,
            confirmation,
            window,
            ..
        } = shown.content
        else {
            panic!("not ready: {:?}", shown.content);
        };
        assert_eq!(keep, [span(1, 1)]);
        assert_eq!(keeps_label, "keeps 1 of 3 lines");
        assert!(confirmation.is_some());
        let line = |text: &str, kept| CropLine {
            text: text.into(),
            kept,
        };
        assert_eq!(
            window,
            Some(CropWindow {
                from: 1,
                lines: vec![line("two", true), line("three", false)],
            })
        );

        // It says how much is queued while there is no link.
        synced.report(LinkReport::Shown(PairedLink::Connecting));
        let link = LinkIntent::Open { epoch: 0, visit: 1 };
        synced.worker.answer(Request::Link(link));
        let outs = answer(&mut synced, CropIntent::Crop { keep });
        assert!(
            outs.iter().any(|out| matches!(out, Out::Link(_))),
            "the link page counts it: {outs:?}"
        );
        assert_eq!(
            self::shown(outs),
            CropShown::Sent {
                blob_id: output.0.to_string()
            }
        );
        assert_eq!(answer(&mut synced, CropIntent::Download), []);
    }

    #[test]
    fn a_closed_page_answers_nothing() {
        let (mut synced, _) = opened();
        assert_eq!(answer(&mut synced, CropIntent::Close { visit: 1 }), []);
        let show = CropIntent::ShowLines { from: 0, count: 3 };
        assert_eq!(answer(&mut synced, show), []);
        let link = LinkReport::Shown(PairedLink::Online { latency_ms: 9 });
        assert_eq!(synced.worker.answer(linked(link)), []);
    }

    #[test]
    fn a_bad_id_goes_out_as_failed() {
        let (mut synced, _) = opened();
        let discard = CropIntent::Discard {
            command_id: "c1".into(),
        };
        assert_eq!(
            shown(answer(&mut synced, discard)),
            CropShown::Failed {
                message: "not a command id: \"c1\"".into()
            }
        );
    }
}

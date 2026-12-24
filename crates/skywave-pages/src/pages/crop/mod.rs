//! The crop page: which lines of a tool's or shell run's output the server and
//! every device keep.
//!
//! The page keeps the selection, the index of the output's lines and the window
//! of them on screen; the engine reads both from the output's file, off the
//! worker. Opening the page downloads nothing. What a selection may be is
//! [`skywave_present::crop`]'s, which the TUI uses too.

mod lines;

use std::sync::Arc;

use skywave_present::blob_actions::{crop_confirmation, pending_note};
use skywave_present::crop::{crop_enabled, keeps_label, kept, normalise, presets, toggle};
use skywave_present::format::{blob_size, bytes};
use skywave_present::text::{clean, clean_line};
use skywave_replica::{
    Action, BlobCommand, BlobId, BlobPending, BlobState, BlobView, CommandId, Core, CropContent,
    LineIndex, LineSpan, Request,
};

use crate::pieces::BlobFacts;
use lines::ShownLines;

/// What the crop page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CropScreen {
    Crop(Box<Crop>),
    /// The crop of this output is on its way: the page is done, and closed.
    Sent(BlobId),
}

/// The page of one output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crop {
    pub blob: BlobId,
    /// The item's title, or the run's command.
    pub title: String,
    /// This device's own delete or crop of the output, on its way or refused.
    pub pending: Option<Pending>,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub note: String,
    /// The command to discard, while it still can be.
    pub discard: Option<CommandId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// There are no lines to choose from: `message` says why.
    Unready {
        message: String,
        /// The output, while it is not on this device.
        download: Option<BlobFacts>,
    },
    Ready(Ready),
}

/// An output's lines and which of them are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub lines: u32,
    /// Sorted and merged.
    pub keep: Vec<LineSpan>,
    pub presets: Vec<Preset>,
    /// `keeps 3 of 120 lines`.
    pub keeps_label: String,
    /// What to ask before the crop; `None` while the selection can't be sent.
    pub confirmation: Option<String>,
    /// The lines last read of those asked for; `None` before the first are here.
    pub window: Option<Window>,
}

/// A ready-made selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub label: String,
    pub keep: Vec<LineSpan>,
}

/// The lines from line `from` on, 0 the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub from: u32,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub kept: bool,
}

/// Why an intent on the page did nothing: the device could not store it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CropPageError {
    #[error("“{title}” was not cropped: this device could not save the change. Try again.")]
    NotCropped { title: String },
    #[error("“{title}” is not downloading: this device could not save the change. Try again.")]
    NotDownloading { title: String },
    #[error("The deletion of “{title}” stays: this device could not discard it. Try again.")]
    DeletionNotDiscarded { title: String },
    #[error("The crop of “{title}” stays: this device could not discard it. Try again.")]
    CropNotDiscarded { title: String },
}

/// The shared modules a crop operation writes, lent for one call.
pub struct CropModules<'a> {
    pub core: &'a mut Core,
}

type Answer = Result<Option<CropScreen>, CropPageError>;

/// The crop page.
#[derive(Debug, Default)]
pub struct CropPage {
    /// Id of the latest read asked for. Kept over a close and never reused, so
    /// a late answer fits no later page.
    last_req: u64,
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open(Box<Opened>),
}

#[derive(Debug)]
struct Opened {
    /// The `Open` that showed the page; only its own `Close` ends it.
    visit: u32,
    blob: BlobId,
    title: String,
    keep: Vec<LineSpan>,
    index: Index,
    lines: ShownLines,
    /// The screen last answered with.
    shown: Option<CropScreen>,
}

/// Where the index of the output's lines stands: asked for once each time the
/// output comes here.
#[derive(Debug)]
enum Index {
    /// The output is not here.
    Unasked,
    Asked {
        req: u64,
    },
    Built {
        index: Arc<LineIndex>,
        lines: u32,
    },
    Failed(String),
}

impl CropPage {
    /// Opens the page for `visit` on the output `blob`, called `title`, with
    /// nothing kept. An output that is here has its lines indexed. `title`
    /// comes with the id because no shared concept can load it (D72).
    pub fn open(&mut self, visit: u32, blob: BlobId, title: &str, core: &Core) -> CropScreen {
        let mut opened = Box::new(Opened {
            visit,
            blob,
            title: clean_line(title),
            keep: Vec::new(),
            index: Index::Unasked,
            lines: ShownLines::default(),
            shown: None,
        });
        opened.follow(&mut self.last_req, core);
        let screen = opened.answer(core);
        self.state = State::Open(opened);
        screen
    }

    /// Closes the page if `visit` is the one it was opened for, and drops its
    /// selection; a `Close` that comes after the next `Open` changes nothing.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open(open) if open.visit == visit) {
            self.state = State::Closed;
        }
    }

    #[cfg(test)]
    fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// Asks for lines `from .. from + count`, at most 1,000. They are in the
    /// screen once read. `None` while closed.
    pub fn show_lines(&mut self, from: u32, count: u32, core: &Core) -> Option<CropScreen> {
        self.select(core, |open| open.lines.ask(from, count))
    }

    /// Keeps lines `first ..= last`, given in either order, or drops them when
    /// all are kept. Lines the output doesn't have change nothing. `None` while
    /// closed.
    pub fn toggle(&mut self, first: u32, last: u32, core: &Core) -> Option<CropScreen> {
        self.select(core, |open| {
            if matches!(open.index, Index::Built { lines, .. } if first.max(last) < lines) {
                open.keep = toggle(&open.keep, first, last);
            }
        })
    }

    /// Keeps `keep` alone, as a preset does. `None` while closed.
    pub fn set_keep(&mut self, keep: &[LineSpan], core: &Core) -> Option<CropScreen> {
        self.select(core, |open| open.keep = normalise(keep))
    }

    /// Downloads the output, or tries again. One here, gone or already on its
    /// way changes nothing. `None` while closed.
    pub fn download(&mut self, modules: CropModules<'_>) -> Answer {
        let State::Open(open) = &self.state else {
            return Ok(None);
        };
        if matches!(
            modules.core.blob_state(open.blob),
            Some(BlobState::NotDownloaded { .. } | BlobState::Failed { .. })
        ) {
            save(modules.core, Action::DownloadBlob(open.blob), || {
                CropPageError::NotDownloading {
                    title: open.title.clone(),
                }
            })?;
        }
        Ok(self.answer(modules.core))
    }

    /// Queues the crop to `keep`, the selection the user confirmed, and ends
    /// the page. Another selection than the one shown, or one that can't be
    /// sent, changes nothing. `None` while closed.
    pub fn crop(&mut self, keep: &[LineSpan], modules: CropModules<'_>) -> Answer {
        let State::Open(open) = &mut self.state else {
            return Ok(None);
        };
        let blob = open.blob;
        let pending = modules.core.blob_pending(blob);
        let content = open.content(modules.core);
        if keep != open.keep || !crop_enabled(&content, keep, pending.as_ref()) {
            return Ok(self.answer(modules.core));
        }
        let keep = keep.to_vec();
        save(modules.core, Action::CropBlob { blob, keep }, || {
            CropPageError::NotCropped {
                title: open.title.clone(),
            }
        })?;
        if modules.core.blob_pending(blob).is_none() {
            return Ok(self.answer(modules.core));
        }
        self.state = State::Closed;
        Ok(Some(CropScreen::Sent(blob)))
    }

    /// Takes back this device's own deletion or crop of the output, `command`.
    /// One the page does not offer to discard changes nothing. `None` while
    /// closed.
    pub fn discard(&mut self, command: CommandId, modules: CropModules<'_>) -> Answer {
        let State::Open(open) = &self.state else {
            return Ok(None);
        };
        let pending = modules
            .core
            .blob_pending(open.blob)
            .filter(|pending| pending.command == command && pending.discardable);
        if let Some(pending) = pending {
            save(modules.core, Action::Discard(command), || {
                let title = open.title.clone();
                match pending.kind {
                    BlobCommand::Delete => CropPageError::DeletionNotDiscarded { title },
                    BlobCommand::Crop => CropPageError::CropNotDiscarded { title },
                }
            })?;
        }
        Ok(self.answer(modules.core))
    }

    /// Takes the index of the output's lines, the answer to request `req`; an
    /// answer to an older request changes nothing. `None` while closed, and
    /// when the screen is the one already shown.
    pub fn indexed(
        &mut self,
        req: u64,
        result: Result<Arc<LineIndex>, String>,
        core: &Core,
    ) -> Option<CropScreen> {
        if let State::Open(open) = &mut self.state
            && matches!(open.index, Index::Asked { req: asked } if asked == req)
        {
            open.index = match result {
                Ok(index) => match u32::try_from(index.len()) {
                    Ok(lines) => Index::Built { index, lines },
                    Err(_) => Index::Failed("too many lines".to_owned()),
                },
                Err(error) => Index::Failed(error),
            };
        }
        self.synced(core)
    }

    /// Takes the texts of a window of lines, the answer to request `req`, and
    /// has the window asked for meanwhile read; an answer to an older request
    /// changes nothing. `None` while closed, and when the screen is the one
    /// already shown.
    pub fn lines_read(
        &mut self,
        req: u64,
        result: Result<Vec<String>, String>,
        core: &Core,
    ) -> Option<CropScreen> {
        if let State::Open(open) = &mut self.state {
            open.lines.take(req, result);
        }
        self.synced(core)
    }

    /// The screen after the replica changed; `None` while closed, and when it is
    /// the one already shown.
    pub fn synced(&mut self, core: &Core) -> Option<CropScreen> {
        let State::Open(open) = &mut self.state else {
            return None;
        };
        open.follow(&mut self.last_req, core);
        let before = open.shown.take();
        let next = open.answer(core);
        (before.as_ref() != Some(&next)).then_some(next)
    }

    fn select(&mut self, core: &Core, change: impl FnOnce(&mut Opened)) -> Option<CropScreen> {
        if let State::Open(open) = &mut self.state {
            change(open);
        }
        self.answer(core)
    }

    fn answer(&mut self, core: &Core) -> Option<CropScreen> {
        match &mut self.state {
            State::Open(open) => {
                open.follow(&mut self.last_req, core);
                Some(open.answer(core))
            }
            State::Closed => None,
        }
    }
}

impl Opened {
    /// The page as the replica now has it, kept as the last answer. Asks for
    /// nothing.
    fn answer(&mut self, core: &Core) -> CropScreen {
        let pending = core.blob_pending(self.blob);
        let content = self.content(core);
        let screen = CropScreen::Crop(Box::new(Crop {
            blob: self.blob,
            title: self.title.clone(),
            pending: pending.as_ref().map(|pending| Pending {
                note: pending_note(pending),
                discard: pending.discardable.then_some(pending.command),
            }),
            content: self.shown_content(content, pending.as_ref()),
        }));
        self.shown = Some(screen.clone());
        screen
    }

    /// Follows the output: one that went forgets its lines, and one that came
    /// here has them indexed, then the window asked for read.
    fn follow(&mut self, last_req: &mut u64, core: &Core) {
        match core.blob_state(self.blob) {
            None => {}
            Some(BlobState::Available { path }) => match &self.index {
                Index::Unasked => {
                    *last_req += 1;
                    let req = *last_req;
                    self.index = Index::Asked { req };
                    core.request(Request::IndexLines { req, path });
                }
                Index::Built { index, lines } => {
                    let req = *last_req + 1;
                    if let Some(window) = self.lines.start_read(req, *lines) {
                        *last_req = req;
                        let index = Arc::clone(index);
                        core.request(Request::ReadLines { req, index, window });
                    }
                }
                Index::Asked { .. } | Index::Failed(_) => {}
            },
            Some(
                BlobState::NotDownloaded { .. }
                | BlobState::Requested { .. }
                | BlobState::Downloading { .. }
                | BlobState::Failed { .. },
            ) => {
                self.index = Index::Unasked;
                self.lines.forget();
            }
        }
    }

    /// Where the output stands. Asks for nothing: [`Opened::follow`] does.
    fn content(&self, core: &Core) -> CropContent {
        let path = match core.blob_state(self.blob) {
            None => return CropContent::Gone,
            Some(BlobState::Available { path }) => path,
            Some(
                state @ (BlobState::NotDownloaded { .. }
                | BlobState::Requested { .. }
                | BlobState::Downloading { .. }
                | BlobState::Failed { .. }),
            ) => return CropContent::NotHere(state),
        };
        match &self.index {
            Index::Unasked | Index::Asked { .. } => CropContent::Counting,
            Index::Built { lines, .. } => CropContent::Ready {
                path,
                lines: *lines,
            },
            Index::Failed(reason) => CropContent::Unreadable {
                reason: reason.clone(),
            },
        }
    }

    fn shown_content(&self, content: CropContent, pending: Option<&BlobPending>) -> Content {
        let can_crop = crop_enabled(&content, &self.keep, pending);
        match content {
            CropContent::NotHere(state) => {
                let size =
                    blob_size(&state).map_or_else(String::new, |size| format!(" {}", bytes(size)));
                Content::Unready {
                    message: format!(
                        "This output isn't on this device. Download{size} to choose lines."
                    ),
                    download: Some(BlobFacts::of(&BlobView {
                        id: self.blob,
                        state,
                        change: None,
                        pending: None,
                    })),
                }
            }
            CropContent::Counting => unready("Counting its lines…".to_owned()),
            CropContent::Unreadable { reason } => unreadable(&reason),
            CropContent::Gone => unready(
                "This output was deleted or cropped since: there is nothing to crop here."
                    .to_owned(),
            ),
            CropContent::Ready { lines, .. } => {
                let window = match self.lines.read() {
                    None => None,
                    Some(read) => match &read.text {
                        Ok(text) => Some(window(read.window.start, text, &self.keep)),
                        Err(error) => return unreadable(error),
                    },
                };
                let count = kept(&self.keep);
                Content::Ready(Ready {
                    lines,
                    keep: self.keep.clone(),
                    presets: presets(lines)
                        .into_iter()
                        .map(|preset| Preset {
                            label: preset.label(),
                            keep: preset.keep(lines),
                        })
                        .collect(),
                    keeps_label: keeps_label(count, lines),
                    confirmation: can_crop
                        .then(|| crop_confirmation(u32::try_from(count).unwrap_or(lines), lines)),
                    window,
                })
            }
        }
    }
}

fn unready(message: String) -> Content {
    Content::Unready {
        message,
        download: None,
    }
}

fn unreadable(reason: &str) -> Content {
    unready(format!("Cannot read it here: {}", clean(reason)))
}

fn window(from: u32, text: &[String], keep: &[LineSpan]) -> Window {
    let kept = |n: u32| {
        keep.iter()
            .any(|span| n >= span.first && n - span.first < span.count)
    };
    Window {
        from,
        lines: text
            .iter()
            .zip(from..)
            .map(|(text, n)| Line {
                text: text.clone(),
                kept: kept(n),
            })
            .collect(),
    }
}

/// Applies `action` to the replica, or says why not in `failure`'s words.
fn save(
    core: &mut Core,
    action: Action,
    failure: impl FnOnce() -> CropPageError,
) -> Result<(), CropPageError> {
    core.dispatch(action).map_err(|error| {
        tracing::warn!(%error, "a crop page's change was not applied");
        failure()
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

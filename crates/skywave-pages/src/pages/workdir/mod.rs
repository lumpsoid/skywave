//! A session's workdir: its git changes and a changed file's diff, its newest
//! commits, or its files and one file's content, with the files asked for
//! download and the device files pushed into it.
//!
//! The replica keeps the reads, the downloads and the pushes: they outlive the
//! page, the engine carries them out, and an answer to one asked again or
//! cancelled is dropped there. The page keeps where the user is, the text on
//! screen and the file waiting to open.

mod opening;
mod screen;
mod text;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::DateTime;
use skywave_replica::{
    Action, BlobId, BlobState, ContentHash, Core, SessionId, WorkdirPane, WorkdirView,
};

pub use screen::{
    ChangeRow, CommitRow, Content, DownloadRow, DownloadStage, EntryRow, Fetch, PaneBody, PushRow,
    PushStage, WorkdirScreen,
};
pub use text::{Line, Text, TextUpdate};

use opening::{Step, Wish};
use text::ShownText;

/// A downloaded file for the head to open, with the system's handler for
/// `name`. In the screen until the user's next intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenFile {
    /// Grows with each file opened while the page is open, so a screen sent
    /// again opens nothing twice.
    pub number: u32,
    pub path: PathBuf,
    pub name: String,
    /// Says that the file is the copy downloaded before, and why.
    pub stale: Option<String>,
}

/// Where a device file the user picked is proposed to land, for the head to
/// ask about before it sends the push. In the screen until the user's next
/// intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushProposal {
    /// Grows with each file picked while the page is open, so a screen sent
    /// again asks nothing twice.
    pub number: u32,
    pub source: PathBuf,
    /// The last directory shown and the file's name, or what the user
    /// entered when it was refused.
    pub path: String,
    /// Why the path entered was refused, shown under the field; `None` for
    /// a file just picked.
    pub problem: Option<String>,
}

/// Under a push's path field left empty.
const NO_TARGET: &str = "Enter the path in the workdir to write the file to.";

/// Why an intent on the page did nothing, or what the head could not do.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkdirPageError {
    #[error("This session is no longer on this device.")]
    Gone,
    #[error("That could not be saved on this device. Free some space and try again.")]
    Storage,
    /// `reason` is the system's, as the head gave it.
    #[error("{file} did not open on this device: {reason}")]
    NotOpened { file: String, reason: String },
    /// `reason` is the system's, as the head gave it.
    #[error("{file} was not saved: {reason}. Save it again.")]
    NotSaved { file: String, reason: String },
}

/// The shared modules a workdir operation writes, lent for one call. Every
/// operation writes, [`WorkdirPage::synced`] too: a look that finds a file's
/// content missing asks for it.
pub struct WorkdirModules<'a> {
    pub core: &'a mut Core,
}

type Answer = Result<WorkdirScreen, WorkdirPageError>;

/// The workdir page.
#[derive(Debug, Default)]
pub struct WorkdirPage {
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
    session: SessionId,
    pane: WorkdirPane,
    /// The last directory shown, where the files open.
    last_dir: String,
    text: ShownText,
    /// The blob whose text the head holds ([`WorkdirPage::text_update`]).
    text_sent: Option<BlobId>,
    /// The content last asked for because its pane shows it. One the user
    /// stopped is not asked for again.
    wanted: Option<BlobId>,
    /// The file waiting to open once downloaded afresh, the newest tap's.
    wish: Option<Wish>,
    /// The files opened so far.
    files_opened: u32,
    opened: Option<OpenFile>,
    /// The files picked to push so far.
    pushes_proposed: u32,
    proposal: Option<PushProposal>,
    /// The last answer given.
    shown: Option<Answer>,
}

impl WorkdirPage {
    /// Opens the page for `visit` on `session`'s changes, and reads them if
    /// they never were. Fails if the replica does not hold the session.
    pub fn open(
        &mut self,
        visit: u32,
        session: SessionId,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Answer {
        let mut opened = Box::new(Opened {
            visit,
            session,
            pane: WorkdirPane::Changes,
            last_dir: String::new(),
            text: ShownText::default(),
            text_sent: None,
            wanted: None,
            wish: None,
            files_opened: 0,
            opened: None,
            pushes_proposed: 0,
            proposal: None,
            shown: None,
        });
        modules.core.read_workdir(session, &opened.pane);
        let answer = opened.answer(modules.core, now);
        self.state = State::Open(opened);
        answer
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing. Downloads and pushes go on;
    /// a file waiting to open no longer opens.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open(open) if open.visit == visit) {
            self.state = State::Closed;
        }
    }

    /// Whether the page is open. A closed page answers nothing, so a caller
    /// that must read the time first asks this before it does: a clock that
    /// can't be read then fails no closed page.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// Shows `pane`, and reads it if it never was. The pane already shown is
    /// not read again.
    pub fn show(
        &mut self,
        pane: WorkdirPane,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            open.show(pane, core);
            Ok(())
        })
    }

    /// Shows the last directory shown, the workdir itself at first.
    pub fn show_files(&mut self, modules: WorkdirModules<'_>, now: i64) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            let path = open.last_dir.clone();
            open.show(WorkdirPane::Dir { path }, core);
            Ok(())
        })
    }

    /// Goes back inside the page: from a file to its directory, from a
    /// directory to its parent, from a diff to the changes. Changes nothing
    /// where [`WorkdirScreen::can_go_back`] is false.
    pub fn back(&mut self, modules: WorkdirModules<'_>, now: i64) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            if let Some(pane) = screen::up(&open.pane) {
                open.show(pane, core);
            }
            Ok(())
        })
    }

    /// Reads the pane shown again (a diff: the changes), keeping what it shows
    /// until the answer.
    pub fn refresh(&mut self, modules: WorkdirModules<'_>, now: i64) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            core.reread_workdir(open.session, &open.pane);
            Ok(())
        })
    }

    /// Downloads the workdir file at `path` as it is now. While that is under
    /// way, nothing changes.
    pub fn download(
        &mut self,
        path: String,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Option<Answer> {
        self.act(modules, now, |open, core| open.download(path, core))
    }

    /// Downloads the workdir file at `path` as it is now, and opens it once it
    /// is here ([`WorkdirScreen::opened`]). Only the newest file asked for
    /// opens.
    pub fn open_file(
        &mut self,
        path: String,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            let view = open.view(core)?;
            open.wish = Some(Wish::new(path.clone(), &view.downloads));
            open.download(path, core)
        })
    }

    /// Stops the download of `path`, keeping what it got. It opens nothing any
    /// more, not even an old copy.
    pub fn cancel_download(
        &mut self,
        path: String,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            open.wish.take_if(|wish| wish.is_for(&path));
            save(
                core,
                Action::CancelWorkdirDownload {
                    session_id: open.session,
                    path,
                },
            )
        })
    }

    /// Downloads `blob`, or goes on with it. One the page does not show
    /// changes nothing.
    pub fn download_blob(
        &mut self,
        blob: BlobId,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            if screen::shows_blob(&open.view(core)?, blob) {
                save(core, Action::DownloadBlob(blob))
            } else {
                Ok(())
            }
        })
    }

    /// Proposes where the device file `source`, which the user picked, lands:
    /// the last directory shown and the file's name
    /// ([`WorkdirScreen::push_proposal`]). Sends nothing.
    pub fn propose_push(
        &mut self,
        source: PathBuf,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Option<Answer> {
        self.act(modules, now, |open, _| {
            open.pushes_proposed += 1;
            open.proposal = Some(PushProposal {
                number: open.pushes_proposed,
                path: push_target(&open.last_dir, &source),
                source,
                problem: None,
            });
            Ok(())
        })
    }

    /// The head could not open `file`, a file the screen named, for the
    /// system's `reason`: answers with why. Changes nothing; `None` while
    /// closed.
    pub fn open_failed(&self, file: String, reason: String) -> Option<Answer> {
        self.is_open()
            .then_some(Err(WorkdirPageError::NotOpened { file, reason }))
    }

    /// The head could not save `file`, a download the screen named, for the
    /// system's `reason`: answers with why. Changes nothing; `None` while
    /// closed.
    pub fn save_failed(&self, file: String, reason: String) -> Option<Answer> {
        self.is_open()
            .then_some(Err(WorkdirPageError::NotSaved { file, reason }))
    }

    /// Pushes the device file `source` into the workdir at `path`. `replace` is
    /// the hash of the file there that the user agreed to replace. While a push
    /// to `path` is under way, nothing changes. An empty `path` sends nothing
    /// and proposes the file again, the field marked with why.
    pub fn push(
        &mut self,
        source: PathBuf,
        path: &str,
        replace: Option<ContentHash>,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            let path = path.trim();
            if path.is_empty() {
                open.pushes_proposed += 1;
                open.proposal = Some(PushProposal {
                    number: open.pushes_proposed,
                    source,
                    path: String::new(),
                    problem: Some(NO_TARGET.to_owned()),
                });
                return Ok(());
            }
            save(
                core,
                Action::PushWorkdirFile {
                    session_id: open.session,
                    source,
                    path: path.to_owned(),
                    replace,
                },
            )
        })
    }

    /// Stops the push to `path`, unless its write was sent already.
    pub fn cancel_push(
        &mut self,
        path: String,
        modules: WorkdirModules<'_>,
        now: i64,
    ) -> Option<Answer> {
        self.act(modules, now, |open, core| {
            save(
                core,
                Action::CancelWorkdirPush {
                    session_id: open.session,
                    path,
                },
            )
        })
    }

    /// Follows the replica's change: asks once for the content a read
    /// brought that is not here, reads the text of the blob shown once it is,
    /// and opens the file waiting to open once it is here. Nothing while
    /// closed, or while the session is gone.
    pub fn follow(&mut self, modules: WorkdirModules<'_>) {
        if let State::Open(open) = &mut self.state {
            // A gone session is the screen's to say, at the next look.
            let _gone = open.follow(modules.core);
        }
    }

    /// The screen after the replica changed or time passed, as
    /// [`WorkdirPage::follow`] left the page; `None` while closed, and when it
    /// is the one already shown. Asks for nothing.
    pub fn synced(&mut self, core: &Core, now: i64) -> Option<Answer> {
        let State::Open(open) = &mut self.state else {
            return None;
        };
        let next = open.look(core, now);
        if open.shown.as_ref() == Some(&next) {
            return None;
        }
        open.shown = Some(next.clone());
        Some(next)
    }

    /// The text `screen` shows, to send ahead of it: only when the head does
    /// not hold it, as it holds the last one given since the page opened. The
    /// text can be a megabyte, and most screens change something else.
    pub fn text_update(&mut self, screen: &WorkdirScreen) -> Option<TextUpdate> {
        let State::Open(open) = &mut self.state else {
            return None;
        };
        let PaneBody::Content(content) = &screen.body else {
            return None;
        };
        let text = content.text.as_ref()?.as_ref().ok()?;
        let blob = content.blob.blob_id;
        if open.text_sent.replace(blob) == Some(blob) {
            return None;
        }
        Some(TextUpdate {
            session: screen.session,
            blob,
            text: Arc::clone(text),
        })
    }

    /// Runs one intent of the user's on the open page and answers with its
    /// screen.
    fn act(
        &mut self,
        modules: WorkdirModules<'_>,
        now: i64,
        change: impl FnOnce(&mut Opened, &mut Core) -> Result<(), WorkdirPageError>,
    ) -> Option<Answer> {
        let State::Open(open) = &mut self.state else {
            return None;
        };
        open.opened = None;
        open.proposal = None;
        if let Err(error) = change(open, modules.core) {
            return Some(Err(error));
        }
        Some(open.answer(modules.core, now))
    }
}

impl Opened {
    fn show(&mut self, pane: WorkdirPane, core: &mut Core) {
        if pane == self.pane {
            return;
        }
        if let WorkdirPane::Dir { path } = &pane {
            self.last_dir.clone_from(path);
        }
        self.pane = pane;
        self.wanted = None;
        core.read_workdir(self.session, &self.pane);
    }

    fn download(&self, path: String, core: &mut Core) -> Result<(), WorkdirPageError> {
        save(
            core,
            Action::DownloadWorkdirFile {
                session_id: self.session,
                path,
            },
        )
    }

    fn view(&self, core: &Core) -> Result<WorkdirView, WorkdirPageError> {
        core.workdir(self.session, &self.pane, &self.last_dir)
            .ok_or(WorkdirPageError::Gone)
    }

    /// The page as the replica now has it, followed, kept as the last answer.
    fn answer(&mut self, core: &mut Core, now: i64) -> Answer {
        let answer = self.follow(core).and_then(|()| self.look(core, now));
        self.shown = Some(answer.clone());
        answer
    }

    /// Asks once for the content of the pane shown when its read brought one
    /// that is not here, reads its text once it is, and opens the file
    /// waiting to open once it is here.
    fn follow(&mut self, core: &mut Core) -> Result<(), WorkdirPageError> {
        let mut view = self.view(core)?;
        if self.want_content(&view, core) {
            view = self.view(core)?;
        }
        self.step_opening(&view);
        self.text.load(&view);
        Ok(())
    }

    /// The screen for the replica as it is now. Reads and asks for nothing:
    /// [`Opened::follow`] did.
    fn look(&self, core: &Core, now: i64) -> Answer {
        let view = self.view(core)?;
        let text = self.text.of(&view);
        let now = DateTime::from_timestamp(now, 0).unwrap_or_default();
        let asks = (self.opened.clone(), self.proposal.clone());
        Ok(screen::screen(&view, text, asks, now))
    }

    /// Asks for the content of the pane shown when its read brought one that
    /// is not here, once.
    fn want_content(&mut self, view: &WorkdirView, core: &mut Core) -> bool {
        let new = screen::shown_blob(view).filter(|blob| {
            matches!(blob.state, BlobState::NotDownloaded { .. }) && self.wanted != Some(blob.id)
        });
        let Some(blob) = new else {
            return false;
        };
        self.wanted = Some(blob.id);
        core.want_workdir_content(self.session, &self.pane);
        true
    }

    /// Opens the file waiting to open once it is here, or gives it up.
    fn step_opening(&mut self, view: &WorkdirView) {
        let Some(wish) = &self.wish else {
            return;
        };
        match wish.step(&view.downloads) {
            Step::Wait => return,
            Step::Drop => {}
            Step::Open { path, stale } => {
                self.files_opened += 1;
                self.opened = Some(wish.opened(self.files_opened, path, stale));
            }
        }
        self.wish = None;
    }
}

/// Where a device file at `source` lands in the workdir: the file's name in
/// `dir`, the workdir itself when `dir` is empty or `.`.
fn push_target(dir: &str, source: &Path) -> String {
    let name = file_name(source);
    if dir.is_empty() || dir == "." {
        name
    } else {
        format!("{dir}/{name}")
    }
}

/// The last part of the device path `path`, empty if it has none.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Applies `action` to the replica.
fn save(core: &mut Core, action: Action) -> Result<(), WorkdirPageError> {
    core.dispatch(action).map_err(|error| {
        tracing::warn!(%error, "a workdir page's change was not applied");
        WorkdirPageError::Storage
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

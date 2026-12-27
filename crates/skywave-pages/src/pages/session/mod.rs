//! The session page: its header, which view of the session it shows, the
//! session panel, its contexts, the Now strip with what the agent asks the user,
//! how the session's agent is set, the Chat tab's rows, the Shell tab's runs, the
//! app screen, and the composer with the next message's attachments, with what
//! the user can do in each.

mod app_screen;
mod ask;
mod attachments;
mod clip;
mod composer;
mod contexts;
mod effect;
mod frame;
mod held;
mod now;
mod offers;
mod reading;
mod recreate;
mod settings;
mod shell;
mod timeline;
mod views;

use std::time::Instant;

use skywave_present::app_screen::{Input, capture, devices};
use skywave_present::approval::{resolution, trust_and_approve};
use skywave_present::policy::{question_unanswered, shell_stop};
use skywave_present::sections::ItemKey;
use skywave_present::text::clean_line;
use skywave_replica::{
    Action, AgentView, ApprovalId, BlobId, CallId, CommandId, ComposerMode, ContentHash, ContextId,
    Core, Decision, Effort, PermissionMode, QuestionPrompt, Request, ScreenAction, ScreenKey, Seq,
    SessionAskView, SessionContextsView, SessionFrameView, SessionId, TaskId,
};
use skywave_replica::{AttachSource, Attached};

use crate::pieces::{ApprovalAsk, LinkNotOpened};
use crate::prompt_fields::PromptFields;

pub use crate::prompt_fields::PromptField;
use app_screen::ScreenPicks;
pub use app_screen::{AppScreen, ScreenCaptureView, ScreenDeviceRow, ScreenRequestRow};
pub use ask::{Ask, OwnAnswer, QuestionAsk, QuestionChoice, QuestionPart};
use ask::{Picks, ask, one_tap, tapped};
use attachments::{Asked, Preparations, Refusal, attach, has_room};
pub use attachments::{Attachments, DraftFile, DraftImage};
use clip::Copied;
pub use clip::CopyTarget;
use composer::{Composer, Sendable, composer_screen};
pub use composer::{
    ComposerScreen, DraftEdit, HistoryRow, HistorySearch, Microphone, ShellPrompt, SnippetRow,
    Transcription,
};
pub use contexts::{ContextMove, ContextRow, Contexts};
use contexts::{can_switch, contexts, discardable_move, label, listed, new_scope};
use effect::Effects;
pub use effect::{RowEffect, RowEffectKind};
pub use frame::{BackgroundWork, Frame, Loop, RenameNote, StopHeadings, Task};
use frame::{background_work, frame};
use held::{Held, held_of};
pub use now::{Background, Now, NowState, Offline, Step, Stop, StopTarget};
use now::{can_interrupt, now};
pub use recreate::Recreate;
use recreate::recreate_screen;
pub use settings::{AgentSettings, EffortOption, ModeOption, ModelOption, SafetyCheck};
use settings::{agent_settings, safety_check, switches_effort, switches_mode, switches_model};
use shell::run_stop;
pub use shell::{ShellRunKind, ShellRunRow};
use timeline::RowsSent;
pub use timeline::{
    CopyOffer, Fold, LineMarks, LineStyle, MarkdownAlign, MarkdownBlock, MarkdownCell,
    MarkdownKind, MarkdownRow, MarkdownSpan, RowFile, RowImage, RowKey, RowKind, RowMarks,
    RowOffers, RowsUpdate, SafetyFeedbackFacts, SafetyJudgmentView, SearchUpdate, SectionFormat,
    SectionLine, SectionView, Splice, TakeBack, TimelineRow, TimelineSearchScreen, ToolFacts,
    ToolKindView, ToolState,
};
pub use views::{Shown, ShownSubagent, ViewKind, ViewTab};
use views::{can_show, needs_devices, shown};

/// What the page shows of its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionScreen {
    pub session: SessionId,
    pub frame: Frame,
    pub shown: Shown,
    pub work: BackgroundWork,
    pub contexts: Contexts,
    pub now: Now,
    /// What the agent waits on the user for; `None` for nothing, and until the
    /// core's screen has loaded the session.
    pub ask: Option<Ask>,
    pub attachments: Attachments,
    pub composer: ComposerScreen,
    pub agent: AgentSettings,
    pub safety_check: SafetyCheck,
    /// The Chat tab's rows, in the view shown: empty until the core's screen
    /// has loaded the session.
    pub rows: Vec<TimelineRow>,
    /// The search through the rows, while one is open.
    pub search: Option<TimelineSearchScreen>,
    /// The Shell tab's runs, oldest first, whichever view shows: every device's
    /// logged runs once the core's screen has loaded the session, then this
    /// device's not in the log yet.
    pub shell: Vec<ShellRunRow>,
    /// The app screen, while it is the view shown; `None` on any other.
    pub app_screen: Option<AppScreen>,
    /// What the user's last Copy, Open or Show in chat on a row, or Copy of a
    /// shell run's output, came to, until their next intent on the page.
    pub row_effect: Option<RowEffect>,
    /// The prompt that recreates the session, while it is open: the server
    /// refused its create.
    pub recreate: Option<Recreate>,
    /// A session the page's intent made, for the head to open: New session
    /// here's at once, a moved context's once the replica holds its new
    /// session. Once, as each names another; until the page's next `Open`.
    pub opened: Option<SessionId>,
}

/// What the page answers an `Open` with, and a change of the replica.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionShow {
    /// The session, as the page shows it.
    Screen(Box<SessionScreen>),
    /// The replica does not hold the session: removed from this device,
    /// deleted everywhere, or gone in a reset. A session being created is
    /// held, so an `Open` never comes before its session; the head closes
    /// the page.
    Gone(SessionId),
}

/// Why an intent was not carried out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionPageError {
    #[error("The switch could not be saved on this device. Make it again.")]
    NotSaved,
    /// Quotes what the user typed, which the page no longer shows.
    #[error(
        "“{title}” keeps its name: this device could not save the new one, “{name}”. Rename it \
         again."
    )]
    NotRenamed { title: String, name: String },
    #[error("“{title}” was not archived: this device could not save the change. Try again.")]
    NotArchived { title: String },
    #[error("“{title}” stays archived: this device could not save the change. Try again.")]
    NotUnarchived { title: String },
    #[error("No session was started in {workdir}: this device could not save it. Try again.")]
    NotCreated { workdir: String },
    #[error("The agent was not stopped: this device could not save the stop. Try again.")]
    AgentNotStopped,
    #[error("“{task}” was not stopped: this device could not save the stop. Try again.")]
    TaskNotStopped { task: String },
    #[error("The turn was not stopped: this device could not save the stop. Try again.")]
    TurnNotStopped,
    #[error("No new context was started: this device could not save it. Try again.")]
    ContextNotStarted,
    #[error(
        "Messages still go where they went: this device could not save the switch to “{context}”. \
         Try again."
    )]
    ContextNotSwitched { context: String },
    #[error("“{context}” was not moved: this device could not save the move. Try again.")]
    ContextNotMoved { context: String },
    #[error(
        "The move of “{context}” was not discarded: this device could not save that. Try again."
    )]
    MoveNotDiscarded { context: String },
    #[error("The view was not changed: this device could not read its own data. Try again.")]
    ViewNotChanged,
    #[error(
        "The app screen was not opened: this device could not save the request for its devices. \
         Try again."
    )]
    AppScreenNotOpened,
    #[error("The link was not retried: this device could not read its own data. Try again.")]
    LinkNotRetried,
    #[error("Your answer could not be saved on this device. Answer again.")]
    NotAnswered,
    #[error("“{name}” is still attached: this device could not save the change. Remove it again.")]
    FileNotDetached { name: String },
    #[error("The image is still attached: this device could not save the change. Remove it again.")]
    ImageNotDetached,
    #[error("Nothing was sent: this device could not save the message. Send it again.")]
    NotSent,
    #[error("The snippet was not saved: this device could not store it. Save it again.")]
    SnippetNotSaved,
    #[error("The snippet was not changed: this device could not store the change. Edit it again.")]
    SnippetNotEdited,
    #[error(
        "The snippet was not deleted: this device could not store the delete. Delete it again."
    )]
    SnippetNotDeleted,
    #[error(
        "The recording was not sent to be transcribed: this device could not save that. Try again."
    )]
    NotTranscribed,
    #[error("The download was not asked for: this device could not save the request. Try again.")]
    NotDownloaded,
    #[error("Nothing was deleted: this device could not save the delete. Delete it again.")]
    NotDeleted,
    #[error("Nothing was taken back: this device could not save that. Try again.")]
    NotDiscarded,
    #[error("The message was not sent again: this device could not save that. Try again.")]
    NotResent,
    #[error("The message was not taken back to edit: this device could not save that. Try again.")]
    NotEdited,
    #[error(
        "Your feedback on the safety check was not sent: this device could not save it. Send it \
         again."
    )]
    FeedbackNotSent,
    #[error("“{words}” is not trusted: this device could not save the rule. Trust it again.")]
    NotTrusted { words: String },
    #[error("Nothing was copied: this device could not read {path} ({reason}).")]
    NotCopied { path: String, reason: String },
    #[error("The shell command was not stopped: this device could not save the stop. Try again.")]
    RunNotStopped,
    #[error("The command was not saved: this device could not store it. Save it again.")]
    CommandNotSaved,
    #[error(
        "The devices were not listed again: this device could not save the request. Try again."
    )]
    DevicesNotListed,
    #[error(
        "No capture of {device} was asked for: this device could not save the request. Try again."
    )]
    CaptureNotAsked { device: String },
    #[error("Nothing was sent to the device: this device could not save it. Try again.")]
    InputNotSent,
    #[error("Nothing was typed on the device: this device could not save it. Type it again.")]
    TextNotTyped,
    /// `reason` is the system's, as the head gave it.
    #[error("The file did not open on this device: {reason}")]
    NotOpened { reason: String },
    #[error(transparent)]
    LinkNotOpened(#[from] LinkNotOpened),
}

/// The shared modules a session operation writes, lent for one call. Nearly
/// every operation writes, [`SessionPage::follow`] too: it asks for the
/// downloads that expanded items still need. [`SessionPage::synced`] only
/// reads.
pub struct SessionModules<'a> {
    pub core: &'a mut Core,
}

/// The session page. A session and its subagents' views share it: the one on
/// top opens it.
#[derive(Debug)]
pub struct SessionPage {
    state: State,
    /// The id the next New session here gives its session, offered in every
    /// screen; replaced once a create took it.
    next_session: SessionId,
    /// What the user picked for the question they picked for last. Kept over a
    /// close, so leaving the session loses none of it.
    picks: Option<Picks>,
    preparations: Preparations,
    /// The composer of the session the page was last open on, kept over a
    /// close until its draft is saved and another session's takes its place.
    composer: Option<Composer>,
    /// The last `rev` the composer's field was given; each new one is higher.
    revs: u32,
    /// What the page holds of the session it was last open on, besides its
    /// composer; `None` until the first `Open`.
    held: Option<Held>,
    /// What row actions asked of the head while the page is open.
    effects: Effects,
    /// The last `rev` the recreate prompt's fields were filled at, kept over a
    /// close, so an edit of an earlier prompt fits no later one.
    prompt_revs: u32,
    /// The page's move of a context of a session, until the context names the
    /// session it went to; kept over a close, dropped by an `Open` on another
    /// session.
    moving: Option<(SessionId, ContextId)>,
    /// What the head holds of the rows and their search, which the rows
    /// leave the page by ([`SessionPage::rows_update`]).
    rows_sent: RowsSent,
}

#[derive(Debug)]
enum State {
    Closed {
        /// The visit a cover ended ([`SessionPage::cover`]), while the replica
        /// stays on its session: until the next `Open`, or that visit's `Close`
        /// once the page is gone.
        covered: Option<Covered>,
    },
    Open {
        /// The `Open` that showed the page; only its own `Close` ends it.
        visit: u32,
        session: SessionId,
        /// The user opened the app screen, in place of the timeline or the shell.
        app_screen: bool,
        /// The prompt that recreates the session, while it is open.
        recreate: Option<PromptFields>,
        /// The session the page's last create or move made, for the head to
        /// open.
        opened: Option<SessionId>,
        /// The last screen given; `None` while the replica does not hold the
        /// session.
        shown: Box<Option<SessionScreen>>,
    },
}

/// A visit a page of the head's covered, and what it showed.
#[derive(Debug, Clone, Copy)]
struct Covered {
    visit: u32,
    session: SessionId,
    /// The app screen showed: back on top on the same session, it shows again.
    app_screen: bool,
}

/// The screen, or why the intent failed; `None` while the page is closed or
/// the replica does not hold its session, which [`SessionShow::Gone`] said
/// already.
pub type Answer = Result<Option<SessionScreen>, SessionPageError>;

impl SessionPage {
    /// A closed page whose first New session here gives its session
    /// `next_session`.
    pub fn new(next_session: SessionId) -> Self {
        Self {
            state: State::Closed { covered: None },
            next_session,
            picks: None,
            preparations: Preparations::default(),
            composer: None,
            revs: 0,
            held: None,
            effects: Effects::default(),
            prompt_revs: 0,
            moving: None,
            rows_sent: RowsSent::default(),
        }
    }

    /// The update that takes the head's rows and search to `rows` and
    /// `search`, a screen's, which the head is sent in place of them: every
    /// row after an `Open`, else only the rows that changed. `None` when the
    /// head holds them already.
    pub fn rows_update(
        &mut self,
        rows: Vec<TimelineRow>,
        search: Option<TimelineSearchScreen>,
    ) -> Option<RowsUpdate> {
        self.rows_sent.update(rows, search)
    }

    /// Opens the page for `visit` on `session`, in place of the session it was
    /// open on, whose draft is saved first. On the same session the app screen
    /// stays open, and the composer keeps what was typed under a new `rev`, so
    /// the view built anew takes it; back from a cover on the same session, the
    /// app screen shows again if it showed. The replica is put on the session,
    /// which is in view from then on, by its own view: a subagent's shown until then steps aside.
    /// [`SessionShow::Gone`] while the replica does not hold `session`.
    pub fn open(
        &mut self,
        visit: u32,
        session: SessionId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> SessionShow {
        self.open_with(visit, session, None, None, now, modules.core)
    }

    /// Opens the page for `visit` on `session` as [`SessionPage::open`] does,
    /// by the own steps of the subagent that `call` started. A call that
    /// started none leaves the view as it was, and so does a session whose
    /// events the replica has not loaded yet.
    pub fn open_subagent(
        &mut self,
        visit: u32,
        session: SessionId,
        call: CallId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> SessionShow {
        self.open_with(visit, session, Some(call), None, now, modules.core)
    }

    /// Opens the page for `visit` on `session` as [`SessionPage::open`] does,
    /// with a search page hit opened in its timeline as
    /// [`SessionPage::open_hit`] opens it: the matches of `query` marked, and
    /// the one at logged item `at` current and shown once the timeline holds
    /// `at`.
    pub fn open_at_hit(
        &mut self,
        visit: u32,
        session: SessionId,
        query: String,
        at: Seq,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> SessionShow {
        self.open_with(visit, session, None, Some((query, at)), now, modules.core)
    }

    fn open_with(
        &mut self,
        visit: u32,
        session: SessionId,
        subagent: Option<CallId>,
        hit: Option<(String, Seq)>,
        now: Instant,
        core: &mut Core,
    ) -> SessionShow {
        // What was seen is marked before the replica moves off it.
        self.mark_read(now, true, core);
        held_of(&mut self.held, session);
        let app_screen = match self.state {
            State::Open {
                session: open,
                app_screen,
                ..
            } => open == session && app_screen,
            State::Closed { covered } => {
                covered.is_some_and(|covered| covered.session == session && covered.app_screen)
            }
        };
        self.state = State::Open {
            visit,
            session,
            app_screen,
            recreate: None,
            opened: None,
            shown: Box::new(None),
        };
        self.effects = Effects::default();
        // The page that opens holds no rows yet.
        self.rows_sent.forget();
        self.moving = self.moving.filter(|(source, _)| *source == session);
        show_session(session, core);
        in_view(None, core);
        view_subagent(session, subagent, core);
        self.follow_composer(now, core);
        self.refill_composer(session);
        if let Some((query, at)) = hit {
            held_of(&mut self.held, session)
                .timeline
                .open_hit(query, at);
        }
        // A blob may have come while the page was closed.
        self.follow_rows(core);
        let shown = self.look(session, app_screen, core);
        self.show(shown.clone());
        show(session, shown)
    }

    /// Closes the page if `visit` is the one it was opened for, saves its draft,
    /// and takes the replica off its session, which is out of view from then
    /// on; a `Close` that comes after the next `Open` changes nothing. A
    /// `Close` of the visit a cover ended takes the replica off the session it
    /// left covered and closes the app screen it kept. Leaving the session
    /// closes the app screen.
    pub fn close(&mut self, visit: u32, now: Instant, modules: SessionModules<'_>) {
        match self.state {
            State::Closed {
                covered: Some(covered),
            } if covered.visit == visit => {
                self.state = State::Closed { covered: None };
                leave_session(covered.session, modules.core);
            }
            State::Closed { .. } | State::Open { .. } => self.end(visit, false, now, modules.core),
        }
    }

    /// Closes the page as [`SessionPage::close`] does, for a page of the head's
    /// that covers it, but leaves the replica on the session, covered: back on
    /// top, its next `Open` on the same session shows the app screen again if
    /// it showed.
    pub fn cover(&mut self, visit: u32, now: Instant, modules: SessionModules<'_>) {
        self.end(visit, true, now, modules.core);
    }

    fn end(&mut self, visit: u32, cover: bool, now: Instant, core: &mut Core) {
        if let State::Open {
            visit: open,
            session,
            app_screen,
            ..
        } = self.state
            && open == visit
        {
            // What was seen is marked before the session leaves view.
            self.mark_read(now, true, core);
            // Seen by now.
            self.preparations.clear_refusals(session);
            self.state = State::Closed {
                covered: cover.then_some(Covered {
                    visit,
                    session,
                    app_screen,
                }),
            };
            self.effects = Effects::default();
            self.save_now(now, core);
            if cover {
                in_view(Some(session), core);
            } else {
                leave_session(session, core);
            }
        }
    }

    /// Queues the switch of `session`'s agent to `mode`, stored before this
    /// returns. The mode it runs in takes back a switch still waiting. One not
    /// offered, or already in effect or waited for (a second tap), changes
    /// nothing, as for a session the page is not open on.
    pub fn set_mode(
        &mut self,
        session: SessionId,
        mode: PermissionMode,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.switch(session, modules.core, |agent| {
            switches_mode(agent, mode).then_some(Action::SetPermissionMode {
                session_id: session,
                mode,
            })
        })
    }

    /// As [`SessionPage::set_mode`], for the model: an offered one's id, or any
    /// name typed in, for the agent to settle. A blank name changes nothing.
    pub fn set_model(
        &mut self,
        session: SessionId,
        model: &str,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.switch(session, modules.core, |agent| {
            let model = skywave_proto::normalise_model(model)?;
            switches_model(agent, &model).then_some(Action::SetModel {
                session_id: session,
                model,
            })
        })
    }

    /// As [`SessionPage::set_mode`], for the effort.
    pub fn set_effort(
        &mut self,
        session: SessionId,
        effort: Effort,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.switch(session, modules.core, |agent| {
            switches_effort(agent, effort).then_some(Action::SetEffort {
                session_id: session,
                effort,
            })
        })
    }

    /// Queues the switch of `session`'s safety check, stored before this
    /// returns. One the check already is, or waits to be (a second tap),
    /// changes nothing, as for a session the page is not open on.
    pub fn set_safety_check(
        &mut self,
        session: SessionId,
        on: bool,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.run(session, modules.core, |core| {
            let settings = core.session_settings(session)?;
            let action = Action::SetSafetyCheck {
                session_id: session,
                on,
            };
            (safety_check(&settings).turn_on == on).then_some((action, SessionPageError::NotSaved))
        })
    }

    /// Queues renaming `session` to `name`, stored before this returns; a blank
    /// one restores the default title. Changes nothing for a session the page
    /// is not open on.
    pub fn rename(
        &mut self,
        session: SessionId,
        name: &str,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.change(session, modules.core, |frame| {
            let action = Action::RenameSession {
                session_id: session,
                name: name.to_owned(),
            };
            let failure = SessionPageError::NotRenamed {
                title: clean_line(&frame.title),
                name: clean_line(name),
            };
            Some((action, failure))
        })
    }

    /// Queues archiving `session`, or bringing it back, stored before this
    /// returns. One that already is where the tap wants it changes nothing, as
    /// for a session the page is not open on.
    pub fn set_archived(
        &mut self,
        session: SessionId,
        archived: bool,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.change(session, modules.core, |frame| {
            let action = Action::SetSessionArchived {
                session_id: session,
                archived,
            };
            let title = clean_line(&frame.title);
            let failure = if archived {
                SessionPageError::NotArchived { title }
            } else {
                SessionPageError::NotUnarchived { title }
            };
            (frame.archived != archived).then_some((action, failure))
        })
    }

    /// Queues `new`, a new session in `session`'s workdir, once this one's
    /// draft is saved; the screen names `new` in `opened` for the head to open,
    /// and its frame offers `fresh` as `next_session`. `new` is the frame's
    /// `next_session` the user tapped: a second tap of that screen, or one with
    /// no workdir, changes nothing.
    pub fn create_like(
        &mut self,
        session: SessionId,
        new: SessionId,
        fresh: SessionId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        if new != self.next_session {
            return Ok(self.current(modules.core));
        }
        if self.is_open_on(session) {
            self.save_now(now, modules.core);
        }
        let created = self.act(session, modules.core, |core| {
            let frame = core.session_frame(session)?;
            let workdir = clean_line(frame.workdir.as_deref()?);
            let failure = SessionPageError::NotCreated { workdir };
            let action = Action::CreateSessionLike {
                from: session,
                session_id: new,
            };
            Some((vec![action], failure))
        })?;
        if created {
            self.next_session = fresh;
        }
        // A create the replica refused (an id it has) makes none.
        if created
            && modules.core.session_frame(new).is_some()
            && let State::Open { opened, .. } = &mut self.state
        {
            *opened = Some(new);
        }
        Ok(self.current(modules.core))
    }

    /// Queues stopping `session`'s agent, stored before this returns. One
    /// already stopped, or whose stop is on its way (a second tap), changes
    /// nothing, as for a session the page is not open on.
    pub fn stop_agent(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        let next_session = self.next_session;
        self.change(session, modules.core, |view| {
            let action = Action::StopSession {
                session_id: session,
            };
            frame(view, next_session, false)
                .can_stop
                .then_some((action, SessionPageError::AgentNotStopped))
        })
    }

    /// Queues stopping `task`, one of `session`'s background tasks, stored
    /// before this returns. One that ended, or whose stop is on its way (a
    /// second tap), changes nothing, as for a session the page is not open on.
    pub fn stop_task(
        &mut self,
        session: SessionId,
        task: &TaskId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.change(session, modules.core, |view| {
            let work = background_work(view);
            let row = work.tasks.into_iter().find(|row| row.id == *task)?;
            let action = Action::StopTask {
                session_id: session,
                task: row.id,
            };
            let failure = SessionPageError::TaskNotStopped { task: row.title };
            row.can_stop.then_some((action, failure))
        })
    }

    /// Queues a new context for `session`'s agent, stored before this returns:
    /// messages go to it from then on. One whose current context has no message
    /// (a second tap) changes nothing, as for a session the page is not open on.
    pub fn new_context(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.change_contexts(session, modules.core, |view| {
            let action = Action::ClearContext {
                session_id: session,
            };
            view.can_clear
                .then_some((action, SessionPageError::ContextNotStarted))
        })
    }

    /// Queues making `context` the one `session`'s messages go to, stored before
    /// this returns. The one that already is, or waits to be (a second tap), and
    /// one moved or not listed change nothing.
    pub fn switch_context(
        &mut self,
        session: SessionId,
        context: ContextId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.change_contexts(session, modules.core, |view| {
            let target = listed(view, context).filter(|target| can_switch(target))?;
            let action = Action::SwitchContext {
                session_id: session,
                context,
            };
            let failure = SessionPageError::ContextNotSwitched {
                context: label(target),
            };
            Some((action, failure))
        })
    }

    /// Queues the move of `context` into a session of its own, stored before this
    /// returns; once the replica has that session, the screen names it in
    /// `opened` if the page is still open here. Moving the current one starts a
    /// new context here. One that can't move (a second tap) changes nothing.
    pub fn move_context(
        &mut self,
        session: SessionId,
        context: ContextId,
        modules: SessionModules<'_>,
    ) -> Answer {
        let moved = self.act(session, modules.core, |core| {
            let view = core.session_contexts(session)?;
            let moved = listed(&view, context).filter(|moved| moved.can_move)?;
            let action = Action::MoveContext {
                session_id: session,
                context,
            };
            let failure = SessionPageError::ContextNotMoved {
                context: label(moved),
            };
            Some((vec![action], failure))
        })?;
        if moved {
            self.moving = Some((session, context));
        }
        Ok(self.current(modules.core))
    }

    /// Drops this device's move of `context` that the server refused or never
    /// saw. Without one (a second tap) nothing changes.
    pub fn discard_move(
        &mut self,
        session: SessionId,
        context: ContextId,
        modules: SessionModules<'_>,
    ) -> Answer {
        let discarded = self.act(session, modules.core, |core| {
            let view = core.session_contexts(session)?;
            let (command, label) = discardable_move(&view, context)?;
            let failure = SessionPageError::MoveNotDiscarded { context: label };
            Some((vec![Action::Discard(command)], failure))
        })?;
        if discarded && self.moving == Some((session, context)) {
            self.moving = None;
        }
        Ok(self.current(modules.core))
    }

    /// Narrows `session`'s timeline to `context`; `None`, or the current context,
    /// shows the whole session. Where messages go stays. One not listed, or
    /// already shown, changes nothing.
    pub fn view_context(
        &mut self,
        session: SessionId,
        context: Option<ContextId>,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.change_contexts(session, modules.core, |view| {
            let action = Action::ViewContext {
                session_id: session,
                context: new_scope(view, context)?,
            };
            Some((action, SessionPageError::ViewNotChanged))
        })
    }

    /// Shows `view`, one of `session`'s tabs: Chat and Shell put the composer in
    /// their mode; the app screen leaves the mode as it is, and asks which devices
    /// there are if that is not known or asked yet. The draft of the mode left is
    /// saved first. The tab already on (a second tap), and one not offered,
    /// change nothing, as for a session the page is not open on.
    pub fn show_view(
        &mut self,
        session: SessionId,
        view: ViewKind,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        if self.is_open_on(session) {
            self.save_now(now, modules.core);
        }
        let mut action = None;
        let mut was = None;
        if let State::Open {
            session: open,
            app_screen,
            ..
        } = &mut self.state
            && *open == session
            && let Some(scope) = modules.core.session_scope(session)
            && can_show(&scope, *app_screen, view)
        {
            let set_mode = |mode| {
                let action = Action::SetComposerMode {
                    session_id: session,
                    mode,
                };
                (scope.mode != mode).then_some((action, SessionPageError::ViewNotChanged))
            };
            action = match view {
                ViewKind::Chat => set_mode(ComposerMode::Agent),
                ViewKind::Shell => set_mode(ComposerMode::Shell),
                ViewKind::Screen => {
                    let action = Action::Screen {
                        session_id: session,
                        action: ScreenAction::Devices,
                    };
                    needs_devices(&modules.core.session_app_screen(session))
                        .then_some((action, SessionPageError::AppScreenNotOpened))
                }
            };
            was = Some(std::mem::replace(app_screen, view == ViewKind::Screen));
        }
        let answer = self.run(session, modules.core, |_| action);
        self.follow_composer(now, modules.core);
        // A refused write leaves the view that showed.
        if answer.is_err()
            && let Some(was) = was
            && let State::Open { app_screen, .. } = &mut self.state
        {
            *app_screen = was;
        }
        answer
    }

    /// Queues interrupting the turn of `session`'s agent, stored before this
    /// returns. An agent with no turn, or an interrupt on its way (a second
    /// tap), changes nothing, as for a session the page is not open on.
    pub fn interrupt(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.run(session, modules.core, |core| {
            let action = Action::Interrupt {
                session_id: session,
            };
            can_interrupt(&core.session_now(session)?)
                .then_some((action, SessionPageError::TurnNotStopped))
        })
    }

    /// Tries the link again now. One with nothing to retry stays as it is, and
    /// so it does for a session the page is not open on.
    pub fn retry_link(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.run(session, modules.core, |_| {
            Some((Action::RetryNow, SessionPageError::LinkNotRetried))
        })
    }

    /// Queues the answer to `asked`, which `session` waits on, stored before this
    /// returns; `rule` grants that offered rule with an approval. A denial
    /// declines a question. One no longer waiting for this device (a second tap,
    /// another device's answer), a question approved or a rule not offered
    /// changes nothing, as for a session the page is not open on.
    pub fn resolve(
        &mut self,
        session: SessionId,
        asked: ApprovalId,
        decision: Decision,
        rule: Option<u8>,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.reply(session, modules.core, |view| {
            let offered = match view {
                SessionAskView::Approval { prompt, item } => {
                    let ask = ApprovalAsk::of(&prompt, item.as_ref());
                    (ask.approval == asked && ask.can_answer).then_some(ask.rules.len())
                }
                SessionAskView::Question { prompt, .. } => {
                    (decision == Decision::Deny && waits(&prompt, asked)).then_some(0)
                }
            };
            Some(vec![resolution(asked, decision, rule, offered?)?])
        })
    }

    /// Queues the trust in each of `rules` and the approval `asked`, which a
    /// rule alone would leave waiting, in one write: a refused one stores none.
    /// Each rule is the first words of a command
    /// the approval offers; if one is not, or there is none, nothing changes, as
    /// for what [`SessionPage::resolve`] leaves alone.
    pub fn trust_and_approve(
        &mut self,
        session: SessionId,
        asked: ApprovalId,
        rules: Vec<Vec<String>>,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.reply(session, modules.core, |view| match view {
            SessionAskView::Approval { prompt, item } if prompt.id == asked => {
                // It offers none once answered.
                let commands = ApprovalAsk::of(&prompt, item.as_ref()).commands;
                trust_and_approve(session, asked, &commands, rules).map(|action| vec![action])
            }
            SessionAskView::Approval { .. } | SessionAskView::Question { .. } => None,
        })
    }

    /// Picks `option` of part `part` of the question `asked`, or takes the pick
    /// back, as `on` says. Where one tap answers, it queues that answer, stored
    /// before this returns. An option already so or not offered, and a question
    /// no longer waiting for this device, change nothing.
    pub fn pick(
        &mut self,
        session: SessionId,
        asked: ApprovalId,
        part: usize,
        option: usize,
        on: bool,
        modules: SessionModules<'_>,
    ) -> Answer {
        let mut answers = None;
        if let Some(prompt) = self.waiting_question(session, asked, modules.core) {
            if one_tap(&prompt.questions) {
                answers = tapped(&prompt, option).filter(|_| on && part == 0);
            } else {
                self.picks_for(&prompt)
                    .pick(&prompt.questions, part, option, on);
            }
        }
        self.reply(session, modules.core, |_| {
            Some(vec![Action::AnswerQuestion {
                id: asked,
                answers: answers?,
            }])
        })
    }

    /// Takes `text` as the user's own answer to part `part` of the question
    /// `asked`. An edit of a field emptied since it was filled at `rev` changes
    /// nothing, nor does one of a question no longer waiting for this device.
    pub fn write_answer(
        &mut self,
        session: SessionId,
        asked: ApprovalId,
        part: usize,
        rev: u32,
        text: &str,
        modules: SessionModules<'_>,
    ) -> Answer {
        if let Some(prompt) = self.waiting_question(session, asked, modules.core) {
            self.picks_for(&prompt)
                .write(&prompt.questions, part, rev, text);
        }
        self.run(session, modules.core, |_| None)
    }

    /// Queues what is picked and written for the question `asked`, stored before
    /// this returns. One with a part unanswered, or no longer waiting for this
    /// device (a second tap), changes nothing.
    pub fn send_answers(
        &mut self,
        session: SessionId,
        asked: ApprovalId,
        modules: SessionModules<'_>,
    ) -> Answer {
        let answers = self
            .waiting_question(session, asked, modules.core)
            .and_then(|prompt| {
                let picks = self.picks.as_ref().filter(|picks| picks.are_for(asked))?;
                picks.answers(&prompt.questions)
            });
        self.reply(session, modules.core, |_| {
            Some(vec![Action::AnswerQuestion {
                id: asked,
                answers: answers?,
            }])
        })
    }

    /// Has each of `sources` prepared for `session`'s next message; the answer to
    /// each comes to [`SessionPage::attachment_prepared`]. Refusals shown go, and
    /// a pasted image there is no room for is one. A session the page is not open
    /// on changes nothing.
    pub fn attach(
        &mut self,
        session: SessionId,
        sources: Vec<AttachSource>,
        modules: SessionModules<'_>,
    ) -> Answer {
        if self.is_open_on(session)
            && let Some(held) = modules.core.draft_attachments(session)
        {
            self.preparations.clear_refusals(session);
            for source in sources {
                let room = has_room(&source, &held, self.preparations.count(session));
                let req = self.preparations.ask(session, &source);
                if room {
                    let request = Request::PrepareAttachment { req, source };
                    modules.core.request(request);
                } else if let Some(asked) = self.preparations.answered(req) {
                    let refusal = Refusal::TooMany { what: asked.what };
                    self.preparations.refuse(session, &refusal);
                }
            }
        }
        self.run(session, modules.core, |_| None)
    }

    /// Attaches what preparation `req` made to the draft it was asked for, stored
    /// before this returns, or keeps why not for that session's screen. The page
    /// need not be open on it. What [`SessionPage::synced`] answers after
    /// [`SessionPage::follow`]; an answer to nothing asked changes nothing.
    pub fn attachment_prepared(
        &mut self,
        req: u64,
        prepared: Result<Attached, String>,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Option<SessionShow> {
        let Asked { session, what } = self.preparations.answered(req)?;
        let held = modules.core.draft_attachments(session).unwrap_or_default();
        let done = match prepared {
            Err(reason) => Err(Refusal::NotPrepared { what, reason }),
            Ok(attached) => attach(session, &what, attached, &held).and_then(|action| {
                let Some(action) = action else { return Ok(()) };
                modules.core.dispatch(action).map_err(|error| {
                    tracing::warn!(session = %session.0, %error, "attachment not saved");
                    Refusal::NotSaved { what }
                })
            }),
        };
        if let Err(refusal) = done {
            self.preparations.refuse(session, &refusal);
        }
        self.follow(now, SessionModules { core: modules.core });
        self.synced(modules.core)
    }

    /// Takes the image `sha256` off `session`'s next message, stored before this
    /// returns. One it does not carry (a second tap) changes nothing, as for a
    /// session the page is not open on.
    pub fn detach_image(
        &mut self,
        session: SessionId,
        sha256: ContentHash,
        modules: SessionModules<'_>,
    ) -> Answer {
        let action = Action::Detach {
            session_id: session,
            sha256,
        };
        self.detach(
            session,
            modules.core,
            action,
            SessionPageError::ImageNotDetached,
        )
    }

    /// As [`SessionPage::detach_image`], for the file called `name`.
    pub fn detach_file(
        &mut self,
        session: SessionId,
        name: String,
        modules: SessionModules<'_>,
    ) -> Answer {
        let failure = SessionPageError::FileNotDetached {
            name: clean_line(&name),
        };
        let action = Action::DetachFile {
            session_id: session,
            name,
        };
        self.detach(session, modules.core, action, failure)
    }

    /// The core drops nothing for what the draft does not carry.
    fn detach(
        &mut self,
        session: SessionId,
        core: &mut Core,
        action: Action,
        failure: SessionPageError,
    ) -> Answer {
        if self.is_open_on(session) {
            self.preparations.clear_refusals(session);
        }
        self.run(session, core, |_| Some((action, failure)))
    }

    /// Shows item `seq` of `session`'s timeline whole, and asks for the download
    /// it needs first, again if it was asked for before: tapping again is how a
    /// failed one is retried. An item with nothing more to show, or a session the
    /// page is not open on, changes nothing.
    pub fn expand_item(
        &mut self,
        session: SessionId,
        seq: Seq,
        modules: SessionModules<'_>,
    ) -> Answer {
        let asked = match modules.core.session_timeline(session) {
            Some(view) if self.is_open_on(session) => {
                held_of(&mut self.held, session).timeline.expand(seq, &view)
            }
            Some(_) | None => None,
        };
        if let Some(action) = asked
            && let Err(error) = modules.core.dispatch(action)
        {
            tracing::warn!(session = %session.0, %error, "download not asked for");
            return Err(SessionPageError::NotDownloaded);
        }
        Ok(self.current(modules.core))
    }

    /// Shows item `seq` of `session`'s timeline collapsed again.
    pub fn collapse_item(
        &mut self,
        session: SessionId,
        seq: Seq,
        modules: SessionModules<'_>,
    ) -> Answer {
        if self.is_open_on(session) {
            held_of(&mut self.held, session).timeline.collapse(seq);
        }
        Ok(self.current(modules.core))
    }

    /// Shows the finished steps of the run that starts at `run` in `session`'s
    /// timeline, each in its own row, or folds them into the run's row again, as
    /// `unfold` says.
    pub fn unfold_steps(
        &mut self,
        session: SessionId,
        run: Seq,
        unfold: bool,
        modules: SessionModules<'_>,
    ) -> Answer {
        if self.is_open_on(session) {
            held_of(&mut self.held, session)
                .timeline
                .unfold(run, unfold);
        }
        Ok(self.current(modules.core))
    }

    /// Opens a search page hit in `session`'s timeline: the matches of `query`
    /// marked, and the one at logged item `at` current and shown, expanded or
    /// unfolded as it needs, once the timeline shown holds `at`. It takes the
    /// place of the search open. A session the page is not open on changes
    /// nothing.
    pub fn open_hit(
        &mut self,
        session: SessionId,
        query: String,
        at: Seq,
        modules: SessionModules<'_>,
    ) -> Answer {
        if self.is_open_on(session) {
            held_of(&mut self.held, session)
                .timeline
                .open_hit(query, at);
        }
        Ok(self.current(modules.core))
    }

    /// Jumps to the next `older` (else newer) match of the search open in
    /// `session`'s timeline, round its ends, and shows it, expanded or unfolded
    /// as it needs. No search open, or a session the page is not open on,
    /// changes nothing.
    pub fn step_search(
        &mut self,
        session: SessionId,
        older: bool,
        modules: SessionModules<'_>,
    ) -> Answer {
        if self.is_open_on(session)
            && let Some(view) = modules.core.session_timeline(session)
        {
            held_of(&mut self.held, session)
                .timeline
                .step_search(older, &view);
        }
        Ok(self.current(modules.core))
    }

    /// Closes the search through `session`'s timeline; what it expanded stays.
    pub fn close_search(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        if self.is_open_on(session) {
            held_of(&mut self.held, session).timeline.close_search();
        }
        Ok(self.current(modules.core))
    }

    /// Asks for the download a tap on logged item `seq` of `session`'s timeline
    /// asks for, as its expand would, and leaves it collapsed. An item the
    /// screen does not show with more to show changes nothing.
    pub fn download_item(
        &mut self,
        session: SessionId,
        seq: Seq,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, core| {
            if !offers::item_download(screen, seq) {
                return None;
            }
            let view = core.session_timeline(session)?;
            let action = timeline::item_download(&view, seq)?;
            Some((action, SessionPageError::NotDownloaded))
        })
    }

    /// Asks for the download of `blob`, which a row of `session`'s timeline or
    /// the call to approve shows. One the screen offers no download of (asked
    /// for already, or not shown) changes nothing.
    pub fn download_blob(
        &mut self,
        session: SessionId,
        blob: BlobId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, _| {
            offers::download(screen, blob)
                .then_some((Action::DownloadBlob(blob), SessionPageError::NotDownloaded))
        })
    }

    /// Queues the delete of `blob`, a row's output, from the server and every
    /// device, stored before this returns; the head asked the row's question
    /// first. One no row offers to delete (a delete on its way) changes
    /// nothing.
    pub fn delete_blob(
        &mut self,
        session: SessionId,
        blob: BlobId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, _| {
            offers::delete(screen, blob)
                .then_some((Action::DeleteBlob(blob), SessionPageError::NotDeleted))
        })
    }

    /// Takes back `command`, a row's message, create or switch on its way or
    /// the delete or crop of its output, or dismisses it once refused. One no
    /// row takes back (taken back already, or sent) changes nothing.
    pub fn discard(
        &mut self,
        session: SessionId,
        command: CommandId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, _| {
            offers::discard(screen, command)
                .then_some((Action::Discard(command), SessionPageError::NotDiscarded))
        })
    }

    /// Sends `command`, a message refused for the files it found in the
    /// workdir, again, replacing them this time; the head asked first. One no
    /// row offers that for changes nothing.
    pub fn resend_replacing(
        &mut self,
        session: SessionId,
        command: CommandId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, _| {
            offers::resend_replacing(screen, command).then_some((
                Action::ResendReplacing(command),
                SessionPageError::NotResent,
            ))
        })
    }

    /// Queues the feedback on the safety check that the row of shell call
    /// `call` offers, with the judgment the row sends and the user's `note`,
    /// stored before this returns. A call no row offers feedback on changes
    /// nothing.
    pub fn send_feedback(
        &mut self,
        session: SessionId,
        call: CallId,
        note: Option<String>,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, _| {
            let action = Action::SafetyCheckFeedback {
                session_id: session,
                call,
                judgment: offers::feedback(screen, call)?,
                note,
            };
            Some((action, SessionPageError::FeedbackNotSent))
        })
    }

    /// Queues trusting shell commands that start with `words` in every
    /// session, stored before this returns. Words no shell call's row offers
    /// change nothing.
    pub fn trust_command(
        &mut self,
        session: SessionId,
        words: Vec<String>,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, _| {
            if !offers::trust(screen, &words) {
                return None;
            }
            let failure = SessionPageError::NotTrusted {
                words: clean_line(&words.join(" ")),
            };
            let action = Action::SetSafetyRule {
                session_id: session,
                words,
                on: true,
            };
            Some((action, failure))
        })
    }

    /// Takes `command`, this device's message on its way, back into the
    /// composer, stored before this returns: what was written is saved first,
    /// the message's text goes in before it, and the field takes the two under
    /// a new `rev`. One no row offers to edit (taken back already, or sent)
    /// changes nothing.
    pub fn edit_queued(
        &mut self,
        session: SessionId,
        command: CommandId,
        now: Instant,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.follow_composer(now, modules.core);
        let offered = match &self.state {
            State::Open {
                session: open,
                shown,
                ..
            } if *open == session => (**shown)
                .as_ref()
                .is_some_and(|screen| offers::edit_queued(screen, command)),
            State::Open { .. } | State::Closed { .. } => false,
        };
        if offered {
            // The core puts the message before its draft: typing not saved
            // yet would be lost.
            self.save_now(now, modules.core);
            if let Err(error) = modules.core.dispatch(Action::EditQueued(command)) {
                tracing::warn!(session = %session.0, %error, "message not taken back");
                return Err(SessionPageError::NotEdited);
            }
            self.follow_composer(now, modules.core);
        }
        Ok(self.current(modules.core))
    }

    /// Keeps the text of the message the row `key` names, logged or this
    /// device's on its way, as a snippet named `name` (a blank one is named by
    /// its first line), stored before this returns. A key that names no
    /// message row on the screen changes nothing.
    pub fn save_snippet(
        &mut self,
        session: SessionId,
        key: ItemKey,
        name: String,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, core| {
            if !offers::snippet(screen, key) {
                return None;
            }
            let text = timeline::message_text(&core.session_timeline(session)?, key)?;
            let action = Action::SaveSnippet {
                name,
                text,
                kind: ComposerMode::Agent,
            };
            Some((action, SessionPageError::SnippetNotSaved))
        })
    }

    /// Copies the content of the row `key` names, its call for
    /// [`CopyTarget::Call`], at most 1 MiB: the screen's `row_effect` puts it
    /// on the clipboard, or says why not. A blob not on this device is asked
    /// for, to copy on the next try. A key of no row on the screen with Copy
    /// changes nothing; a file that can't be read fails.
    pub fn copy(
        &mut self,
        session: SessionId,
        key: ItemKey,
        target: CopyTarget,
        modules: SessionModules<'_>,
    ) -> Answer {
        let content = self
            .shown_on(session)
            .filter(|screen| offers::copy(screen, key, target))
            .and_then(|_| modules.core.session_timeline(session))
            .and_then(|view| timeline::copy_content(&view, key, target));
        if let Some(content) = content {
            let kind = match clip::copy(content)? {
                Copied::Text { text, note } => RowEffectKind::Copy { text, note },
                Copied::Not { note, fetch } => {
                    if let Some(blob) = fetch
                        && let Err(error) = modules.core.dispatch(Action::DownloadBlob(blob))
                    {
                        tracing::warn!(session = %session.0, %error, "download not asked for");
                        return Err(SessionPageError::NotDownloaded);
                    }
                    RowEffectKind::Note(note)
                }
            };
            self.effects.give(RowKey::Item(key), kind);
        }
        Ok(self.current(modules.core))
    }

    /// Opens the whole file of `blob`, which a row's section or image shows:
    /// the screen's `row_effect` opens it while it is on this device, or says
    /// it is not downloaded yet. A blob no row on the screen shows changes
    /// nothing.
    pub fn open_full(
        &mut self,
        session: SessionId,
        blob: BlobId,
        modules: SessionModules<'_>,
    ) -> Answer {
        let key = self
            .shown_on(session)
            .and_then(|screen| offers::open_full(screen, blob));
        if let Some(key) = key {
            let path = modules
                .core
                .session_timeline(session)
                .and_then(|view| timeline::blob_path(&view, blob));
            let kind = match path {
                Some(path) => RowEffectKind::Open { path },
                None => RowEffectKind::Note("not downloaded yet".to_owned()),
            };
            self.effects.give(key, kind);
        }
        Ok(self.current(modules.core))
    }

    /// The head could not open the file a `row_effect` named, for the
    /// system's `reason`: answers with why while the page shows `session`.
    /// Changes nothing.
    pub fn open_failed(&self, session: SessionId, reason: String) -> Answer {
        match self.shown_on(session) {
            Some(_) => Err(SessionPageError::NotOpened { reason }),
            None => Ok(None),
        }
    }

    /// The head could not open a link in a message of `session`, for the
    /// system's `reason` (`None`: no app opens it): answers with why while
    /// the page shows `session`. Changes nothing.
    pub fn link_not_opened(&self, session: SessionId, reason: Option<String>) -> Answer {
        match self.shown_on(session) {
            Some(_) => Err(LinkNotOpened::of(reason).into()),
            None => Ok(None),
        }
    }

    /// Shows in chat the call that what the agent asks waits on, logged item
    /// `call`, in a row of its own: the run of steps it folds into unfolds and
    /// stays so, and it expands, asking for its download, unless it shows whole
    /// already. The screen's `row_effect` scrolls to it. A call the ask on the
    /// screen does not wait on changes nothing.
    pub fn show_call(
        &mut self,
        session: SessionId,
        call: Seq,
        modules: SessionModules<'_>,
    ) -> Answer {
        let view = self
            .shown_on(session)
            .filter(|screen| offers::show_call(screen, call))
            .and_then(|_| modules.core.session_timeline(session));
        if let Some(view) = view {
            if let Some(action) = held_of(&mut self.held, session)
                .timeline
                .reveal(call, &view)
                && let Err(error) = modules.core.dispatch(action)
            {
                tracing::warn!(session = %session.0, %error, "download not asked for");
                return Err(SessionPageError::NotDownloaded);
            }
            self.effects
                .give(RowKey::Item(ItemKey::Logged(call)), RowEffectKind::Reveal);
        }
        Ok(self.current(modules.core))
    }

    /// Shows the whole output of `run`, one of `session`'s shell runs, and asks
    /// for the download it needs, again if it was asked for before: expanding
    /// again is how a failed one is retried. A run not on the screen changes
    /// nothing.
    pub fn expand_shell_run(
        &mut self,
        session: SessionId,
        run: CommandId,
        modules: SessionModules<'_>,
    ) -> Answer {
        if self
            .shown_on(session)
            .is_some_and(|screen| offers::shell_run(screen, run))
        {
            let shell = modules.core.session_shell(session);
            if let Some(action) = held_of(&mut self.held, session).shell.expand(run, &shell)
                && let Err(error) = modules.core.dispatch(action)
            {
                tracing::warn!(session = %session.0, %error, "download not asked for");
                return Err(SessionPageError::NotDownloaded);
            }
        }
        Ok(self.current(modules.core))
    }

    /// Shows `run`, one of `session`'s shell runs, with its tail only again.
    pub fn collapse_shell_run(
        &mut self,
        session: SessionId,
        run: CommandId,
        modules: SessionModules<'_>,
    ) -> Answer {
        if self.is_open_on(session) {
            held_of(&mut self.held, session).shell.collapse(run);
        }
        Ok(self.current(modules.core))
    }

    /// The stop key in `session`'s shell: stops its running run, else takes back
    /// or stops the newest one waiting, stored before this returns. Each press
    /// passes over runs already stopping, so the next reaches the next run;
    /// with nothing left to stop it changes nothing.
    pub fn stop_shell(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.run(session, modules.core, |core| {
            let action = shell_stop(session, &core.session_shell(session))?;
            Some((action, SessionPageError::RunNotStopped))
        })
    }

    /// Stops `run`, one of `session`'s shell runs, with its own stop, stored
    /// before this returns: this device's run the server never saw is taken
    /// back, any other stopped. A run whose stop the screen does not offer
    /// (over, stopping already: a second tap) changes nothing.
    pub fn stop_shell_run(
        &mut self,
        session: SessionId,
        run: CommandId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, core| {
            if !offers::run_stop(screen, run) {
                return None;
            }
            let action = run_stop(session, &core.session_shell(session), run)?;
            Some((action, SessionPageError::RunNotStopped))
        })
    }

    /// Copies the whole output of `run`, one of `session`'s shell runs, at most
    /// 1 MiB: the screen's `row_effect` puts it on the clipboard, or says why
    /// not. A blob not on this device is asked for, to copy on the next try. A
    /// run not on the screen changes nothing; a file that can't be read fails.
    pub fn copy_shell_output(
        &mut self,
        session: SessionId,
        run: CommandId,
        modules: SessionModules<'_>,
    ) -> Answer {
        let found = self
            .shown_on(session)
            .filter(|screen| offers::shell_run(screen, run))
            .and_then(|_| {
                let shell = modules.core.session_shell(session);
                shell.runs.into_iter().find(|shown| shown.run == run)
            });
        if let Some(found) = found {
            let kind = match clip::copy_output(&found)? {
                Copied::Text { text, note } => RowEffectKind::Copy { text, note },
                Copied::Not { note, fetch } => {
                    if let Some(blob) = fetch
                        && let Err(error) = modules.core.dispatch(Action::DownloadBlob(blob))
                    {
                        tracing::warn!(session = %session.0, %error, "download not asked for");
                        return Err(SessionPageError::NotDownloaded);
                    }
                    RowEffectKind::Note(note)
                }
            };
            self.effects.give(RowKey::ShellRun(run), kind);
        }
        Ok(self.current(modules.core))
    }

    /// Keeps the command of `run`, one of `session`'s shell runs, as a saved
    /// shell command named `name` (a blank one is named by its first line),
    /// stored before this returns. A run not on the screen changes nothing.
    pub fn save_shell_command(
        &mut self,
        session: SessionId,
        run: CommandId,
        name: String,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, core| {
            if !offers::shell_run(screen, run) {
                return None;
            }
            let shell = core.session_shell(session);
            let found = shell.runs.into_iter().find(|shown| shown.run == run)?;
            let action = Action::SaveSnippet {
                name,
                text: found.command,
                kind: ComposerMode::Shell,
            };
            Some((action, SessionPageError::CommandNotSaved))
        })
    }

    /// Asks again which devices are attached to `session`'s app screen, stored
    /// before this returns. Changes nothing unless the app screen shows.
    pub fn list_screen_devices(
        &mut self,
        session: SessionId,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.act_on_shown(session, modules.core, |screen, _| {
            screen.app_screen.as_ref()?;
            Some((devices(session), SessionPageError::DevicesNotListed))
        })
    }

    /// Shows `serial`, a device the app screen lists, and asks for its capture,
    /// stored before this returns; the device shows only once that is stored. A
    /// device not listed changes nothing, nor does a pick while the app screen
    /// does not show.
    pub fn pick_screen_device(
        &mut self,
        session: SessionId,
        serial: String,
        modules: SessionModules<'_>,
    ) -> Answer {
        let listed = self
            .shown_on(session)
            .and_then(|screen| screen.app_screen.as_ref())
            .is_some_and(|app| app.devices.iter().any(|device| device.serial == serial));
        if listed {
            if let Err(error) = modules.core.dispatch(capture(session, &serial)) {
                tracing::warn!(session = %session.0, %error, "capture not asked for");
                return Err(SessionPageError::CaptureNotAsked { device: serial });
            }
            held_of(&mut self.held, session).screen.pick(serial);
        }
        Ok(self.current(modules.core))
    }

    /// Asks for a new capture of the device the app screen shows, stored before
    /// this returns. Changes nothing while it shows none.
    pub fn capture_screen(&mut self, session: SessionId, modules: SessionModules<'_>) -> Answer {
        self.act_on_shown(session, modules.core, |screen, _| {
            let device = screen.app_screen.as_ref()?.device.as_deref()?;
            let failure = SessionPageError::CaptureNotAsked {
                device: device.to_owned(),
            };
            Some((capture(session, device), failure))
        })
    }

    /// Taps `x`, `y` of the capture `aim`, in its pixels, stored before this
    /// returns. A capture no longer the shown device's latest (the screen moved
    /// on), or a point off it, changes nothing.
    pub fn tap_screen(
        &mut self,
        session: SessionId,
        aim: CommandId,
        (x, y): (u32, u32),
        modules: SessionModules<'_>,
    ) -> Answer {
        self.send_to_screen(session, aim, Input::Tap { x, y }, modules.core)
    }

    /// Swipes the capture `aim` from one point to another, in its pixels, as
    /// [`SessionPage::tap_screen`] taps it.
    pub fn swipe_screen(
        &mut self,
        session: SessionId,
        aim: CommandId,
        (from_x, from_y): (u32, u32),
        (to_x, to_y): (u32, u32),
        modules: SessionModules<'_>,
    ) -> Answer {
        let swipe = Input::Swipe {
            from_x,
            from_y,
            to_x,
            to_y,
        };
        self.send_to_screen(session, aim, swipe, modules.core)
    }

    /// Presses `key` on the screen of the capture `aim`, as
    /// [`SessionPage::tap_screen`] taps it.
    pub fn press_screen_key(
        &mut self,
        session: SessionId,
        aim: CommandId,
        key: ScreenKey,
        modules: SessionModules<'_>,
    ) -> Answer {
        self.send_to_screen(session, aim, Input::Key(key), modules.core)
    }

    /// Types `text`, the field's words at `rev`, on the screen of the capture
    /// `aim`, stored before this returns; the field then empties under a new
    /// `text_rev`. A send of another `rev` (a second press), blank text, and a
    /// capture as [`SessionPage::tap_screen`] refuses change nothing, and the
    /// field keeps its words.
    pub fn type_on_screen(
        &mut self,
        session: SessionId,
        aim: CommandId,
        rev: u32,
        text: String,
        modules: SessionModules<'_>,
    ) -> Answer {
        let action = self
            .shown_on(session)
            .and_then(|screen| screen.app_screen.as_ref())
            .filter(|app| app.text_rev == rev)
            .and_then(|_| self.screen_input(session, aim, Input::Text(text), modules.core));
        if let Some(action) = action {
            if let Err(error) = modules.core.dispatch(action) {
                tracing::warn!(session = %session.0, %error, "text not typed");
                return Err(SessionPageError::TextNotTyped);
            }
            held_of(&mut self.held, session).screen.typed();
        }
        Ok(self.current(modules.core))
    }

    /// [`SessionPage::run`] with `input` aimed at the capture `aim`.
    fn send_to_screen(
        &mut self,
        session: SessionId,
        aim: CommandId,
        input: Input,
        core: &mut Core,
    ) -> Answer {
        let action = self.screen_input(session, aim, input, core);
        self.run(session, core, |_| {
            Some((action?, SessionPageError::InputNotSent))
        })
    }

    /// The action of `input` aimed at `aim`, the capture the last screen given
    /// shows, while that is still the shown device's latest.
    fn screen_input(
        &self,
        session: SessionId,
        aim: CommandId,
        input: Input,
        core: &Core,
    ) -> Option<Action> {
        let app = self.shown_on(session)?.app_screen.as_ref()?;
        let device = app.device.as_deref()?;
        if app.capture.as_ref()?.capture != aim {
            return None;
        }
        let view = core.session_app_screen(session);
        skywave_present::app_screen::input(session, &view, device, aim, input)
    }

    /// The last screen given, while the page is open on `session`.
    fn shown_on(&self, session: SessionId) -> Option<&SessionScreen> {
        match &self.state {
            State::Open {
                session: open,
                shown,
                ..
            } if *open == session => (**shown).as_ref(),
            State::Open { .. } | State::Closed { .. } => None,
        }
    }

    /// [`SessionPage::run`] with what `action` makes of the last screen given,
    /// the one the user acted on, while the page is open on `session`.
    fn act_on_shown(
        &mut self,
        session: SessionId,
        core: &mut Core,
        action: impl FnOnce(&SessionScreen, &Core) -> Option<(Action, SessionPageError)>,
    ) -> Answer {
        let decided = match &self.state {
            State::Open {
                session: open,
                shown,
                ..
            } if *open == session => (**shown).as_ref().and_then(|screen| action(screen, core)),
            State::Open { .. } | State::Closed { .. } => None,
        };
        self.run(session, core, |_| decided)
    }

    /// The session the page is open on; `None` while closed. All its screen
    /// shows of the replica is of that session, so a change that did not touch
    /// it ([`Core::session_touched_since`]) leaves nothing to follow.
    pub fn open_on(&self) -> Option<SessionId> {
        match self.state {
            State::Open { session, .. } => Some(session),
            State::Closed { .. } => None,
        }
    }

    fn is_open_on(&self, session: SessionId) -> bool {
        matches!(&self.state, State::Open { session: open, .. } if *open == session)
    }

    /// Follows the replica's change, before [`SessionPage::synced`]: the
    /// composer takes the core's draft (saving the one it leaves, and ending a
    /// transcript it takes), the page's move settles, and the rows get what
    /// they show: a search hit opens once its item is there, the downloads
    /// the expanded items need are asked for, and what came for them is read.
    /// Nothing while closed.
    pub fn follow(&mut self, now: Instant, modules: SessionModules<'_>) {
        self.follow_composer(now, modules.core);
        self.settle_move(modules.core);
        self.follow_rows(modules.core);
    }

    /// The screen after the replica changed, as [`SessionPage::follow`] left
    /// the page, or [`SessionShow::Gone`] once the replica no longer holds the
    /// session; `None` while closed, and when it is what was given already.
    /// Reads only.
    pub fn synced(&mut self, core: &Core) -> Option<SessionShow> {
        let State::Open {
            session,
            app_screen,
            ..
        } = self.state
        else {
            return None;
        };
        let next = self.look(session, app_screen, core);
        if matches!(&self.state, State::Open { shown, .. } if **shown == next) {
            return None;
        }
        self.show(next.clone());
        Some(show(session, next))
    }

    /// The app goes away, or the hub stops: the draft is saved and what was
    /// seen is marked read, both at once, whether or not the page is open.
    pub fn away(&mut self, now: Instant, modules: SessionModules<'_>) {
        self.save_now(now, modules.core);
        self.mark_read(now, true, modules.core);
    }

    /// When something is due by itself at or after `now`: a draft whose typing
    /// paused ([`SessionPage::save_due`]), or a read mark
    /// ([`SessionPage::mark_due`]). `None` while nothing waits.
    pub fn next_wake(&self, now: Instant, core: &Core) -> Option<Instant> {
        match (self.draft_wake(), self.read_wake(now, core)) {
            (Some(draft), Some(read)) => Some(draft.min(read)),
            (draft, read) => draft.or(read),
        }
    }

    /// [`SessionPage::run`] with what `action` makes of the agent as it is set
    /// now.
    fn switch(
        &mut self,
        session: SessionId,
        core: &mut Core,
        action: impl FnOnce(&AgentView) -> Option<Action>,
    ) -> Answer {
        self.run(session, core, |core| {
            let action = action(&core.session_settings(session)?.agent)?;
            Some((action, SessionPageError::NotSaved))
        })
    }

    /// [`SessionPage::run`] with what `action` makes of the session's frame as
    /// it is now.
    fn change(
        &mut self,
        session: SessionId,
        core: &mut Core,
        action: impl FnOnce(&SessionFrameView) -> Option<(Action, SessionPageError)>,
    ) -> Answer {
        self.run(session, core, |core| action(&core.session_frame(session)?))
    }

    /// [`SessionPage::run`] with what `action` makes of the session's contexts as
    /// they are now.
    fn change_contexts(
        &mut self,
        session: SessionId,
        core: &mut Core,
        action: impl FnOnce(&SessionContextsView) -> Option<(Action, SessionPageError)>,
    ) -> Answer {
        self.run(session, core, |core| {
            action(&core.session_contexts(session)?)
        })
    }

    /// The question `asked`, while the page is open on `session`, which waits on
    /// it, and this device may answer.
    fn waiting_question(
        &self,
        session: SessionId,
        asked: ApprovalId,
        core: &Core,
    ) -> Option<QuestionPrompt> {
        if !matches!(&self.state, State::Open { session: open, .. } if *open == session) {
            return None;
        }
        match core.session_ask(session)? {
            SessionAskView::Question { prompt, .. } => waits(&prompt, asked).then_some(prompt),
            SessionAskView::Approval { .. } => None,
        }
    }

    /// The picks for `prompt`, in place of another question's.
    fn picks_for(&mut self, prompt: &QuestionPrompt) -> &mut Picks {
        let kept = self.picks.take().filter(|picks| picks.are_for(prompt.id));
        self.picks
            .insert(kept.unwrap_or_else(|| Picks::new(prompt)))
    }

    /// [`SessionPage::run_all`] with the answer `actions` makes of what the
    /// session waits on now.
    fn reply(
        &mut self,
        session: SessionId,
        core: &mut Core,
        actions: impl FnOnce(SessionAskView) -> Option<Vec<Action>>,
    ) -> Answer {
        self.run_all(session, core, |core| {
            let actions = actions(core.session_ask(session)?)?;
            Some((actions, SessionPageError::NotAnswered))
        })
    }

    /// [`SessionPage::run_all`] with one action.
    fn run(
        &mut self,
        session: SessionId,
        core: &mut Core,
        action: impl FnOnce(&Core) -> Option<(Action, SessionPageError)>,
    ) -> Answer {
        self.run_all(session, core, |core| {
            action(core).map(|(action, failure)| (vec![action], failure))
        })
    }

    /// Dispatches `actions` in order, if there are any and the page is open on
    /// `session`, and shows what follows. The error beside them is what a refused
    /// write answers.
    fn run_all(
        &mut self,
        session: SessionId,
        core: &mut Core,
        actions: impl FnOnce(&Core) -> Option<(Vec<Action>, SessionPageError)>,
    ) -> Answer {
        self.act(session, core, actions)?;
        Ok(self.current(core))
    }

    /// Dispatches `actions` in order, as [`SessionPage::run_all`] does, without
    /// answering: true once they are dispatched.
    fn act(
        &self,
        session: SessionId,
        core: &mut Core,
        actions: impl FnOnce(&Core) -> Option<(Vec<Action>, SessionPageError)>,
    ) -> Result<bool, SessionPageError> {
        if !self.is_open_on(session) {
            return Ok(false);
        }
        let Some((actions, failure)) = actions(core) else {
            return Ok(false);
        };
        for action in actions {
            if let Err(error) = core.dispatch(action) {
                tracing::warn!(session = %session.0, %error, "session not changed");
                return Err(failure);
            }
        }
        Ok(true)
    }

    /// Settles the page's move once its context names the session it went to:
    /// the page names that session to open if it is open on the source still.
    fn settle_move(&mut self, core: &Core) {
        let Some((source, context)) = self.moving else {
            return;
        };
        let Some(view) = core.session_contexts(source) else {
            return;
        };
        let Some(to) = listed(&view, context).and_then(|moved| moved.moved_to.as_ref()) else {
            return;
        };
        self.moving = None;
        if let State::Open {
            session, opened, ..
        } = &mut self.state
            && *session == source
        {
            *opened = Some(to.id);
        }
    }

    /// The answer to an intent of the user's: the screen of the session the
    /// page is open on, kept as the last one given, with the row effect this
    /// intent gave and none an earlier one gave; `None` while closed.
    fn current(&mut self, core: &mut Core) -> Option<SessionScreen> {
        let State::Open {
            session,
            app_screen,
            ..
        } = self.state
        else {
            return None;
        };
        self.effects.answer();
        self.follow_rows(core);
        let next = self.look(session, app_screen, core);
        self.show(next.clone());
        next
    }

    /// Gets the open session's rows what they show, before a look: its search
    /// follows the timeline first, so a jump it makes shows; then it asks for
    /// the downloads the expanded items still need, as they need them while
    /// they show, and reads what came for them. Nothing while closed.
    fn follow_rows(&mut self, core: &mut Core) {
        let State::Open { session, .. } = self.state else {
            return;
        };
        let held = held_of(&mut self.held, session);
        if let Some(view) = core.session_timeline(session) {
            for action in held.timeline.follow(&view) {
                dispatch_download(action, core);
            }
        }
        held.shell.follow(&core.session_shell(session));
    }

    /// Keeps `screen` as the last one given.
    fn show(&mut self, screen: Option<SessionScreen>) {
        if let State::Open { shown, .. } = &mut self.state {
            **shown = screen;
        }
    }

    /// The screen of `session` as it is now, as
    /// [`SessionPage::follow_rows`] left its rows. Reads only. `None` while
    /// the replica does not hold `session`; the page holds what it showed of
    /// it since the `Open`.
    fn look(&self, session: SessionId, app_screen: bool, core: &Core) -> Option<SessionScreen> {
        let held = self
            .held
            .as_ref()
            .filter(|held| held.session() == session)?;
        let view = core.session_timeline(session)?;
        let rows = held.timeline.rows(session, &view, core.data_dir());
        let search = held.timeline.search_screen(&view, &rows);
        let shell = held.shell.rows(session, &core.session_shell(session));
        let screen_picks = &held.screen;
        let page = Looked {
            picks: self.picks.as_ref(),
            preparations: &self.preparations,
            composer: self.composer.as_ref(),
            next_rev: self.revs + 1,
            screen_picks,
            row_effect: self.effects.last(),
            recreate: match &self.state {
                State::Open { recreate, .. } => recreate.as_ref(),
                State::Closed { .. } => None,
            },
            opened: match &self.state {
                State::Open { opened, .. } => *opened,
                State::Closed { .. } => None,
            },
            next_session: self.next_session,
        };
        look(session, app_screen, page, (rows, search, shell), core)
    }
}

/// What the page itself holds of its screen, besides the core's data.
struct Looked<'a> {
    picks: Option<&'a Picks>,
    preparations: &'a Preparations,
    composer: Option<&'a Composer>,
    /// The `rev` the composer's field takes from the core's draft when the
    /// composer does not follow it yet.
    next_rev: u32,
    screen_picks: &'a ScreenPicks,
    row_effect: Option<&'a RowEffect>,
    recreate: Option<&'a PromptFields>,
    opened: Option<SessionId>,
    next_session: SessionId,
}

/// `prompt` is the question `asked`, and this device may answer it.
fn waits(prompt: &QuestionPrompt, asked: ApprovalId) -> bool {
    prompt.id == asked && question_unanswered(prompt)
}

/// Asks for a download an expanded item needs. One that can't be saved is
/// asked again by the item's next tap, as `ExpandFetch` keeps it asked.
fn dispatch_download(action: Action, core: &mut Core) {
    if let Err(error) = core.dispatch(action) {
        tracing::warn!(%error, "download not asked for");
    }
}

/// Puts the replica on `session` and has it load its events, unless it is on
/// it already: the page reads them, and the session shown is the one in view.
/// It writes nothing to disk; a failure is logged.
fn show_session(session: SessionId, core: &mut Core) {
    if let Err(error) = core.dispatch(Action::OpenSession(session)) {
        tracing::warn!(%error, "the session not shown");
    }
}

/// What the page shows of `session`, open on it: `screen`, or that the session
/// is gone once [`SessionPage::look`] finds none, as the replica holds every
/// session the page can be opened on, a creating one too.
fn show(session: SessionId, screen: Option<SessionScreen>) -> SessionShow {
    match screen {
        Some(screen) => SessionShow::Screen(Box::new(screen)),
        None => SessionShow::Gone(session),
    }
}

/// Takes the replica off `session`, if it is still on it: the page is gone, so
/// the session is out of view. It writes nothing to disk; a failure is logged.
fn leave_session(session: SessionId, core: &mut Core) {
    if let Err(error) = core.dispatch(Action::LeaveSession(session)) {
        tracing::warn!(%error, "the session not left");
    }
}

/// Tells the replica which session the page's cover left out of view, `None`
/// once the page is open: what the user has in view decides the approvals,
/// shell alerts and read marks of the session. It writes nothing to disk; a
/// failure is logged.
fn in_view(covered: Option<SessionId>, core: &mut Core) {
    if let Err(error) = core.dispatch(Action::CoverSession(covered)) {
        tracing::warn!(%error, "whether the session is in view not told");
    }
}

/// Shows the own steps of the subagent that `call` started, or with `None` the
/// session's own view, unless that shows already. The replica ignores a call
/// that started no subagent, and holds no view of a session whose events it
/// has not loaded.
fn view_subagent(session: SessionId, call: Option<CallId>, core: &mut Core) {
    let Some(scope) = core.session_scope(session) else {
        return;
    };
    if scope.subagent.map(|on| on.call) == call {
        return;
    }
    let action = Action::ViewSubagent {
        session_id: session,
        call,
    };
    if let Err(error) = core.dispatch(action) {
        tracing::warn!(%error, "the subagent's view not shown");
    }
}

fn look(
    session: SessionId,
    app_screen: bool,
    page: Looked<'_>,
    (rows, search, shell): (
        Vec<TimelineRow>,
        Option<TimelineSearchScreen>,
        Vec<ShellRunRow>,
    ),
    core: &Core,
) -> Option<SessionScreen> {
    let Looked {
        picks,
        preparations,
        composer,
        next_rev,
        screen_picks,
        row_effect,
        recreate,
        opened,
        next_session,
    } = page;
    let held = core.draft_attachments(session)?;
    let sendable = Sendable {
        any: !held.images.is_empty() || !held.files.is_empty(),
        preparing: preparations.count(session),
    };
    let settings = core.session_settings(session)?;
    let view = core.session_frame(session)?;
    let work = background_work(&view);
    let scope = core.session_scope(session)?;
    let shown = shown(&scope, app_screen, &view.title);
    let app_screen = match &shown {
        Shown::Session {
            view: ViewKind::Screen,
            ..
        } => Some(screen_picks.screen(&core.session_app_screen(session))),
        Shown::Session { .. } | Shown::Subagent(_) => None,
    };
    Some(SessionScreen {
        session,
        shown,
        frame: frame(&view, next_session, settings.agent.model.is_none()),
        contexts: contexts(
            &core.session_contexts(session)?,
            work.stop_warning.as_deref(),
        ),
        work,
        now: now(&core.session_now(session)?, &view, &core.link_facts().link),
        ask: core.session_ask(session).map(|view| ask(&view, picks)),
        attachments: match scope.mode {
            ComposerMode::Agent => preparations.shown(session, held),
            ComposerMode::Shell => Attachments::default(),
        },
        composer: composer_screen(
            session,
            composer,
            next_rev,
            &core.session_composer(session)?,
            sendable,
        ),
        agent: agent_settings(&settings.agent),
        safety_check: safety_check(&settings),
        rows,
        search,
        shell,
        app_screen,
        row_effect: row_effect.cloned(),
        recreate: recreate.map(recreate_screen),
        opened,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

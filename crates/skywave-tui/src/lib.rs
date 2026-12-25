//! Skywave terminal head: renders a [`Snapshot`] of the core, read again
//! whenever [`Core::changes`] moved, and turns keys into core
//! [`Action`](skywave_replica::Action)s. No client logic lives here (D2).
//!
//! - [`app`]: the latest snapshot plus head-only presentation state; keys in,
//!   actions out.
//! - [`ui`]: pure render functions over an [`App`].
//! - [`snapshot`]: what the TUI reads from the core.
//! - [`client`]: the core, its sync engine and the replica's owner beside it.
//! - [`clipboard`]: copies to the terminal's clipboard (OSC 52).
//! - [`notify`]: alerts for new approvals (bell, OSC 9/777).
//! - [`run`]: the terminal event loop; [`handle_key`], [`copy`], [`alert`],
//!   [`save_draft`] and [`mark_read`] are its steps, and [`shut_down`] its
//!   one exit, for quit, SIGHUP/SIGTERM/SIGINT, a failed terminal read and
//!   a failed core.

pub mod app;
pub mod client;
pub mod clipboard;
pub mod composer;
pub mod notify;
mod signals;
pub mod snapshot;
pub mod ui;

use std::io::{self, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEvent};
use crossterm::execute;
use skywave_present::policy::{DraftSaver, ReadMarker};
use skywave_replica::{Action, Core, Link};

pub use app::App;
pub use client::{Client, ClientEvent};
pub use notify::Notify;
pub use snapshot::Snapshot;

/// How often the screen refreshes while a retry countdown or a running
/// tool's clock is shown.
const TICK: Duration = Duration::from_millis(250);

enum Msg {
    /// The replica's owner wrote what sync brought.
    Synced,
    Term(Event),
    TermFailed(io::Error),
    /// SIGHUP, SIGTERM or SIGINT: leave as quitting does.
    Signal,
    /// The engine or a thread beside the core panicked ([`Client::open`]).
    CoreFailed(String),
}

/// Why [`run`] ended other than by quitting.
#[derive(Debug)]
pub enum RunError {
    Terminal(io::Error),
    /// Sync may have stopped for good; carrying on would show a screen
    /// that silently never changes.
    CoreFailed(String),
}

impl From<io::Error> for RunError {
    fn from(err: io::Error) -> RunError {
        RunError::Terminal(err)
    }
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Terminal(err) => write!(f, "terminal: {err}"),
            RunError::CoreFailed(message) => write!(f, "the client core failed: {message}"),
        }
    }
}

impl std::error::Error for RunError {}

/// Runs the TUI over `core` until the user quits, a SIGHUP, SIGTERM or
/// SIGINT arrives or the core fails, alerting to new approvals as `notify`
/// says. `events` tells when the replica's owner wrote (the screen is read
/// again if the core changed) and when the core failed. Every exit (quit,
/// signal, a failed terminal read, a failed core) goes through
/// [`shut_down`] and restores the terminal; a panic restores it too.
pub fn run(core: &mut Core, events: Receiver<ClientEvent>, notify: Notify) -> Result<(), RunError> {
    let tmux = notify::in_tmux();
    let (tx, rx) = mpsc::channel();

    // Read before the first view, so a change after it is never missed.
    let mut changes = core.changes();
    let mut app = App::new(Snapshot::read(core));

    let signals = signals::forward(tx.clone(), || Msg::Signal)?;
    // On a thread of its own; it ends when nothing is left that can write
    // or fail.
    let beside = tx.clone();
    thread::spawn(move || {
        for event in events {
            let msg = match event {
                ClientEvent::Synced => Msg::Synced,
                ClientEvent::Failed(message) => Msg::CoreFailed(message),
            };
            let _ = beside.send(msg);
        }
    });

    // Terminal input on its own thread; it ends with the process.
    thread::spawn(move || {
        loop {
            let msg = match event::read() {
                Ok(event) => Msg::Term(event),
                Err(err) => Msg::TermFailed(err),
            };
            let failed = matches!(msg, Msg::TermFailed(_));
            if tx.send(msg).is_err() || failed {
                return;
            }
        }
    });

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableBracketedPaste);
        previous_hook(info);
    }));
    // Installs its own panic hook that restores the terminal first.
    let mut terminal = ratatui::try_init()?;
    let result = (|| {
        execute!(io::stdout(), EnableBracketedPaste)?;
        loop {
            alert(&mut app, &mut io::stdout(), notify, tmux);
            terminal.draw(|frame| ui::render(frame, &app))?;
            let tick = matches!(app.view().link, Link::Reconnecting { .. }) || app.live();
            let now = Instant::now();
            let wait = [
                tick.then_some(TICK),
                app.draft_due_in(now),
                app.read_mark_due_in(now),
            ]
            .into_iter()
            .flatten()
            .min();
            let first = if let Some(wait) = wait {
                match rx.recv_timeout(wait) {
                    Ok(msg) => Some(msg),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            } else {
                match rx.recv() {
                    Ok(msg) => Some(msg),
                    Err(_) => return Ok(()),
                }
            };
            // Handle everything that is already waiting before redrawing.
            for msg in first
                .into_iter()
                .chain(std::iter::from_fn(|| rx.try_recv().ok()))
            {
                match msg {
                    Msg::Synced => {}
                    Msg::Term(Event::Key(key)) => {
                        handle_key(&mut app, core, key);
                        copy(&mut app, &mut io::stdout(), clipboard::max());
                    }
                    Msg::Term(Event::Paste(text)) => app.on_paste(&text),
                    Msg::Term(_) => {}
                    Msg::TermFailed(err) => return Err(err.into()),
                    Msg::Signal => return Ok(()),
                    Msg::CoreFailed(message) => return Err(RunError::CoreFailed(message)),
                }
                if app.ui().quit {
                    return Ok(());
                }
                refresh(&mut app, core, &mut changes);
            }
            fetch_expanded(&mut app, core);
            save_draft(&mut app, core, Instant::now(), false);
            mark_read(&mut app, core, Instant::now(), false);
            // What the steps above wrote is drawn next, not on the next message.
            refresh(&mut app, core, &mut changes);
        }
    })();
    // A quit key has saved already, and this finds nothing left; a signal
    // or a failed read (an SSH drop) has not.
    shut_down(&mut app, core);
    signals.close();
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    ratatui::try_restore()?;
    result
}

/// Shows what `core` shows now if it changed since `changes`, the count
/// [`Core::changes`] gave when the app last read it, and moves `changes` on.
pub fn refresh(app: &mut App, core: &Core, changes: &mut u64) {
    let now = core.changes();
    if now != *changes {
        *changes = now;
        app.set_view(Snapshot::read(core));
    }
}

/// Handles a key press: its action goes to `core`. The open session's draft
/// is saved first, so leaving the session (or anything else) keeps it,
/// except before a message, whose enqueue drops the draft anyway; and again
/// before quitting. Leaving and quitting also mark what was seen read.
pub fn handle_key(app: &mut App, core: &mut Core, key: KeyEvent) -> Option<Action> {
    let action = app.on_key(key);
    if let Some(action) = &action {
        if DraftSaver::flushes_before(action) {
            save_draft(app, core, Instant::now(), true);
        }
        if ReadMarker::marks_before(action) {
            mark_read(app, core, Instant::now(), true);
        }
        app.dispatched(core.dispatch(action.clone()));
    }
    if app.ui().quit {
        shut_down(app, core);
    }
    action
}

/// Saves what the TUI holds unsaved before it exits, however it exits: the
/// open session's draft and its read mark, both forced past their idle
/// wait.
pub fn shut_down(app: &mut App, core: &mut Core) {
    save_draft(app, core, Instant::now(), true);
    mark_read(app, core, Instant::now(), true);
}

/// Sends the copy [`App::take_copy`] has, if any, to the terminal's
/// clipboard through `out`, at most `max` bytes of it.
pub fn copy(app: &mut App, out: &mut impl Write, max: usize) {
    if let Some(clip) = app.take_copy() {
        app.copied(clipboard::send(out, &clip, max));
    }
}

/// Sends the alert [`App::take_alert`] has, if any, through `out`; `tmux`
/// wraps desktop notifications for its passthrough. A failed write is
/// dropped: the screen shows the approval or the run anyway.
pub fn alert(app: &mut App, out: &mut impl Write, notify: Notify, tmux: bool) {
    if let Some(message) = app.take_alert() {
        let _ = notify::send(out, notify, &message, tmux);
    }
}

/// Saves the open session's draft if [`App::draft_save`] has one for `now`.
pub fn save_draft(app: &mut App, core: &mut Core, now: Instant, force: bool) {
    if let Some(action) = app.draft_save(now, force) {
        app.draft_saved(now, core.dispatch(action));
    }
}

/// Dispatches the downloads [`App::expanded_fetches`] has: run after every
/// snapshot, so a blob that arrives under an open item is fetched too.
pub fn fetch_expanded(app: &mut App, core: &mut Core) {
    for action in app.expanded_fetches() {
        app.fetched(core.dispatch(action));
    }
}

/// Marks the open session read if [`App::read_mark`] has a mark for `now`.
pub fn mark_read(app: &mut App, core: &mut Core, now: Instant, force: bool) {
    if let Some(action) = app.read_mark(now, force) {
        app.read_marked(core.dispatch(action));
    }
}

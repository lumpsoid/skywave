//! [`Client`]: the core and all that runs beside it. The core runs nothing
//! itself, so the TUI starts its sync engine and gives the replica's owner a
//! thread, which says when what it wrote changed the core.

use std::any::Any;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use skywave_replica::{Connector, Core, CoreError, OwnerRequest, SyncInbox, SyncReport};
use skywave_sync::{EngineConfig, SyncEngine, engine_requests};

/// How long closing waits for engine work in the middle of a step.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// Why [`Client::open`] failed.
#[derive(Debug)]
pub enum OpenError {
    Core(CoreError),
    /// A thread or the engine's runtime could not be started.
    Start(io::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Core(err) => write!(f, "{err}"),
            OpenError::Start(err) => write!(f, "cannot start the client core: {err}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// What the replica's owner thread is told: by the engine, by the core, or
/// to stop.
enum ToOwner {
    Report(SyncReport),
    Owner(OwnerRequest),
    Stop,
}

/// What the threads beside the core tell the TUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    /// The replica's owner wrote a report: the core may show something new.
    Synced,
    /// The engine or a thread beside the core panicked: from then on sync
    /// may have stopped for good.
    Failed(String),
}

/// An open core with its engine running. Dropping it stops them all and
/// closes the core.
pub struct Client {
    core: Core,
    /// `None` once stopped.
    engine: Option<SyncEngine>,
    to_owner: Sender<ToOwner>,
    /// The replica's owner.
    threads: Vec<JoinHandle<()>>,
}

impl Client {
    /// Opens the core over `data_dir` and starts its engine, reaching the
    /// server through `connector` and tuned by `config`. Each report the
    /// owner writes, and what panics beside the core, is sent to `events`.
    pub fn open(
        data_dir: &Path,
        connector: impl Connector + 'static,
        config: EngineConfig,
        events: Sender<ClientEvent>,
    ) -> Result<Client, OpenError> {
        let (requests, waiting) = engine_requests();
        let (to_owner, told) = mpsc::channel();
        let asked = to_owner.clone();
        let owner = move |request| drop(asked.send(ToOwner::Owner(request)));
        let (core, start) = Core::open(data_dir, requests, owner).map_err(OpenError::Core)?;
        // Dropped on an early return, which stops what did start.
        let mut client = Client {
            core,
            engine: None,
            to_owner,
            threads: Vec::new(),
        };

        let mut inbox = SyncInbox::new(client.core.seam());
        let synced = events.clone();
        client.spawn("skywave-inbox", &events, move || {
            loop {
                match told.recv() {
                    Ok(ToOwner::Report(report)) => inbox.take(report),
                    Ok(ToOwner::Owner(request)) => inbox.serve(request),
                    Ok(ToOwner::Stop) | Err(_) => break,
                }
                let _ = synced.send(ClientEvent::Synced);
            }
        })?;

        let reported = client.to_owner.clone();
        let engine = SyncEngine::start(
            start,
            connector,
            config,
            waiting,
            move |report| drop(reported.send(ToOwner::Report(report))),
            move |message| drop(events.send(ClientEvent::Failed(message))),
        )
        .map_err(OpenError::Start)?;
        client.engine = Some(engine);
        Ok(client)
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    /// The core, to change it: what a key press dispatches.
    pub fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    /// Runs `work` on a thread `name`, whose panic is sent to `events`.
    fn spawn(
        &mut self,
        name: &'static str,
        events: &Sender<ClientEvent>,
        work: impl FnOnce() + Send + 'static,
    ) -> Result<(), OpenError> {
        let failed = events.clone();
        let thread = thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if let Err(panic) = catch_unwind(AssertUnwindSafe(work)) {
                    let reason = panic_text(panic.as_ref());
                    let message = format!("the thread {name} panicked: {reason}");
                    let _ = failed.send(ClientEvent::Failed(message));
                }
            })
            .map_err(OpenError::Start)?;
        self.threads.push(thread);
        Ok(())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.take() {
            // Refused inside a runtime (tests), where it stops by itself.
            let _ = engine.shutdown(SHUTDOWN_TIMEOUT);
        }
        let _ = self.to_owner.send(ToOwner::Stop);
        for thread in self.threads.drain(..) {
            // Its panic was caught and sent on.
            let _ = thread.join();
        }
    }
}

fn panic_text(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("unknown panic")
}

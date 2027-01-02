//! A core with its engine and the owner that writes what sync brings, as a
//! head runs them. The owner reads the core after each report it takes, as a
//! head reads it when it changed.

// `blobs.rs` includes this file alone and reads no links.
#![allow(dead_code)]

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use skywave_replica::{
    Attention, Connector, Core, Link, OwnerRequest, Screen, SyncInbox, SyncReport,
};
use skywave_sync::{EngineConfig, SyncEngine, engine_requests};
use tokio::sync::watch;

/// What a test waits on, read from the core whole: the link, the queue, the
/// approvals and the screen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shown {
    pub link: Link,
    pub queued: usize,
    pub attention: Attention,
    pub screen: Screen,
}

impl Shown {
    pub(crate) fn read(core: &Core) -> Shown {
        let facts = core.link_facts();
        Shown {
            link: facts.link,
            queued: facts.queued,
            attention: core.attention(),
            screen: core.screen(),
        }
    }
}

/// Sends what `core` shows now. Reads the core under the channel's lock: of
/// two threads that send, the later one also read later, so no stale view
/// replaces a newer one. Records the link in `links`, if given, before any
/// waiter wakes, so a wait that sees a view finds its link there too.
fn publish(views: &watch::Sender<Shown>, core: &Core, links: Option<&Mutex<Vec<Link>>>) {
    views.send_modify(|shown| {
        *shown = Shown::read(core);
        if let Some(links) = links {
            links.lock().unwrap().push(shown.link.clone());
        }
    });
}

/// What the owner thread is told: by the engine, by the core, or to stop.
enum ToOwner {
    Report(SyncReport),
    Owner(OwnerRequest),
    Stop,
}

pub(crate) struct Running {
    pub engine: SyncEngine,
    owner: JoinHandle<()>,
    to_owner: mpsc::Sender<ToOwner>,
    views: Arc<watch::Sender<Shown>>,
    links: Arc<Mutex<Vec<Link>>>,
}

impl Running {
    pub(crate) fn open(
        dir: &Path,
        connector: impl Connector + 'static,
        config: EngineConfig,
    ) -> (Core, Running) {
        let (requests, waiting) = engine_requests();
        let (to_owner, told) = mpsc::channel();
        let asked = to_owner.clone();
        let (core, start) = Core::open(dir, requests, move |request| {
            drop(asked.send(ToOwner::Owner(request)));
        })
        .unwrap();
        let mut inbox = SyncInbox::new(&core);
        let view = Shown::read(&core);
        let links = Arc::new(Mutex::new(vec![view.link.clone()]));
        let views = Arc::new(watch::channel(view).0);
        let (shown, seen, reader) = (views.clone(), links.clone(), core.clone());
        let mut changes = core.changes();
        // Ends once told to stop, after the engine.
        let owner = thread::spawn(move || {
            for told in told {
                match told {
                    ToOwner::Report(report) => inbox.take(report),
                    ToOwner::Owner(request) => inbox.serve(request),
                    ToOwner::Stop => break,
                }
                // As a head: the core is read again only if it changed.
                let now = reader.changes();
                if now == changes {
                    continue;
                }
                changes = now;
                publish(&shown, &reader, Some(&seen));
            }
        });
        let engine = SyncEngine::start(
            start,
            connector,
            config,
            waiting,
            {
                let reported = to_owner.clone();
                move |report| drop(reported.send(ToOwner::Report(report)))
            },
            |message| eprintln!("{message}"),
        )
        .unwrap();
        (
            core,
            Running {
                engine,
                owner,
                to_owner,
                views,
                links,
            },
        )
    }

    /// The core's view as the owner last read it, or [`show`](Running::show)
    /// last sent it, then every later one.
    pub(crate) fn views(&self) -> watch::Receiver<Shown> {
        self.views.subscribe()
    }

    /// Sends what `core` shows now, after a change made outside the owner
    /// (a dispatch).
    pub(crate) fn show(&self, core: &Core) {
        publish(&self.views, core, None);
    }

    /// The link as the core showed it at open, then after every report the
    /// owner took that changed the core.
    pub(crate) fn links(&self) -> Vec<Link> {
        self.links.lock().unwrap().clone()
    }

    /// Stops the engine and closes `core`, whose last other handle the caller
    /// has dropped, so its data dir can be opened again.
    pub(crate) fn stop(self, core: Core) {
        let Running {
            engine,
            owner,
            to_owner,
            ..
        } = self;
        // Off the runtime: a shutdown refuses to block a runtime thread.
        thread::spawn(move || {
            engine.shutdown(Duration::from_secs(20)).unwrap();
            drop(to_owner.send(ToOwner::Stop));
            owner.join().unwrap();
            core.close().unwrap();
        })
        .join()
        .unwrap();
    }
}

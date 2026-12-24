//! A core with its engine and the owner that writes what sync brings, as a
//! head runs them. The owner reads the core after each report it takes, as a
//! head reads it when it changed.

// `blobs.rs` includes this file alone and reads no links.
#![allow(dead_code)]

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use skywave_replica::{Attention, Core, Link, Screen, SyncInbox};
use skywave_sync::{EngineConfig, SyncEngine, engine_requests};
use tokio::sync::watch;

/// What a test waits on, read from the core whole: the link, the queue, the
/// approvals and the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub link: Link,
    pub queued: usize,
    pub attention: Attention,
    pub screen: Screen,
}

impl Shown {
    pub fn read(core: &Core) -> Shown {
        let facts = core.link_facts();
        Shown {
            link: facts.link,
            queued: facts.queued,
            attention: core.attention(),
            screen: core.screen(),
        }
    }
}

pub struct Running {
    pub engine: SyncEngine,
    owner: JoinHandle<()>,
    views: Arc<watch::Sender<Shown>>,
    links: Arc<Mutex<Vec<Link>>>,
}

impl Running {
    pub fn open(dir: &Path, config: EngineConfig) -> (Core, Running) {
        let (requests, waiting) = engine_requests();
        let (core, start) = Core::open(dir, requests).unwrap();
        let mut inbox = SyncInbox::new(core.seam());
        let view = Shown::read(&core);
        let links = Arc::new(Mutex::new(vec![view.link.clone()]));
        let views = Arc::new(watch::channel(view).0);
        let (reported, reports) = mpsc::channel();
        let (shown, seen, reader) = (views.clone(), links.clone(), core.clone());
        let mut changes = core.changes();
        // Ends once the engine, which has the only sender, is gone.
        let owner = thread::spawn(move || {
            for report in reports {
                inbox.take(report);
                // As a head: the core is read again only if it changed.
                let now = reader.changes();
                if now == changes {
                    continue;
                }
                changes = now;
                let view = Shown::read(&reader);
                seen.lock().unwrap().push(view.link.clone());
                shown.send_replace(view);
            }
        });
        let engine = SyncEngine::start(
            start,
            config,
            waiting,
            move |report| drop(reported.send(report)),
            |message| eprintln!("{message}"),
        )
        .unwrap();
        (
            core,
            Running {
                engine,
                owner,
                views,
                links,
            },
        )
    }

    /// The core's view as the owner last read it, or [`show`](Running::show)
    /// last sent it, then every later one.
    pub fn views(&self) -> watch::Receiver<Shown> {
        self.views.subscribe()
    }

    /// Sends what `core` shows now, after a change made outside the owner
    /// (a dispatch).
    pub fn show(&self, core: &Core) {
        self.views.send_replace(Shown::read(core));
    }

    /// The link as the core showed it at open, then after every report the
    /// owner took that changed the core.
    pub fn links(&self) -> Vec<Link> {
        self.links.lock().unwrap().clone()
    }

    /// Stops the engine and closes `core`, whose last other handle the caller
    /// has dropped, so its data dir can be opened again.
    pub fn stop(self, core: Core) {
        let Running { engine, owner, .. } = self;
        // Off the runtime: a shutdown refuses to block a runtime thread.
        thread::spawn(move || {
            engine.shutdown(Duration::from_secs(20)).unwrap();
            owner.join().unwrap();
            core.close().unwrap();
        })
        .join()
        .unwrap();
    }
}

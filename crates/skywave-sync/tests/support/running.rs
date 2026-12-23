//! A core with its engine and the owner that writes what sync brings, as a
//! head runs them. Snapshots are delivered by whoever changes the core.

use std::path::Path;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use skywave_replica::{Core, SyncInbox};
use skywave_sync::{EngineConfig, SyncEngine, engine_requests};

pub struct Running {
    pub engine: SyncEngine,
    owner: JoinHandle<()>,
}

impl Running {
    pub fn open(dir: &Path, config: EngineConfig) -> (Core, Running) {
        let (requests, waiting) = engine_requests();
        let (core, start) = Core::open(dir, requests).unwrap();
        let mut inbox = SyncInbox::new(core.seam());
        let (reported, reports) = mpsc::channel();
        // Ends once the engine, which has the only sender, is gone.
        let owner = thread::spawn(move || reports.iter().for_each(|report| inbox.take(report)));
        let engine = SyncEngine::start(
            start,
            config,
            waiting,
            move |report| drop(reported.send(report)),
            |message| eprintln!("{message}"),
        )
        .unwrap();
        (core, Running { engine, owner })
    }

    /// Stops the engine and closes `core`, whose last other handle the caller
    /// has dropped, so its data dir can be opened again.
    pub fn stop(self, core: Core) {
        let Running { engine, owner } = self;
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

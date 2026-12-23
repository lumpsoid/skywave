//! Opening the core for a `Boot`, and closing it again at shutdown.
//!
//! One core per process (D17). rinf restarts the whole Rust `main` on a
//! Flutter hot restart: the old runtime sees `dart_shutdown` while the new
//! one already waits for `Boot`. [`CORE_SLOT`] makes the new core wait until
//! the old one has closed, so two engines never share the data dir.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use skywave_pages::preferences::Preferences;
use skywave_replica::{Core, CoreError, StillInUse, SubscriptionId, SyncReport, ViewState};
use skywave_replica_https::HttpsConnector;
use skywave_sync::{EngineConfig, InsideRuntime, SyncEngine, engine_requests};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::{Mutex, MutexGuard, oneshot};

use crate::delivery::DeliveryThread;
use crate::dispatcher::{Dispatcher, Report};
use crate::head::HeadPreferences;
use crate::signals::{Boot, BootFailed};
use crate::worker::{Clock, Out, Worker, WorkerThread, sync_reports};

/// The core's data dir under the directory Dart sends.
pub const DATA_DIR: &str = "skywave";

/// Whether this device has the background service that Stay connected runs
/// (D21): Android alone does.
const BACKGROUND_SERVICE: bool = cfg!(target_os = "android");

/// How long shutdown waits for engine work in the middle of a step.
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// Held by whoever has a core open in this process, until it is closed.
static CORE_SLOT: Mutex<()> = Mutex::const_new(());

/// An open core, wired to the hub task: snapshots arrive on `views`,
/// actions go through `dispatcher`, their outcomes arrive on `results`, and
/// the first panic in the sync engine or on the delivery thread on `failed`. The pages that
/// left the head run on `worker`, over the core's one database connection;
/// it also writes what sync brings. Its panic arrives on `worker_failed`.
pub struct Running {
    pub core: Core,
    /// Keeps the replica in step with the server; the head's lifecycle
    /// suspends and resumes it.
    pub engine: SyncEngine,
    pub dispatcher: Dispatcher,
    pub views: UnboundedReceiver<ViewState>,
    pub results: UnboundedReceiver<Report>,
    pub failed: oneshot::Receiver<String>,
    pub worker: WorkerThread,
    pub worker_failed: oneshot::Receiver<String>,
    /// The preferences the head reads, as they were at boot. The worker owns
    /// them.
    pub preferences: HeadPreferences,
    /// The same after each change.
    pub preferences_changed: UnboundedReceiver<HeadPreferences>,
    /// The core's data dir, under which the attachments are stored.
    pub data_dir: PathBuf,
    delivery: DeliveryThread,
    subscription: SubscriptionId,
    slot: MutexGuard<'static, ()>,
}

/// Opens the core in `<boot.dir>/skywave` under the device name Dart sent,
/// first resetting its replica if Dart asked, starts the sync engine, the
/// dispatcher, the pages' worker over the stored preferences and the delivery
/// thread, and subscribes to the core's snapshots. The error is what Dart
/// shows.
pub async fn open(boot: Boot) -> Result<Running, BootFailed> {
    let failed = |message: String| BootFailed {
        message,
        unreadable: false,
    };
    let slot = CORE_SLOT.lock().await;
    let mut opening = Opening {
        core: None,
        beside: Beside::default(),
    };
    let app_dir = PathBuf::from(boot.dir);
    let dir = app_dir.join(DATA_DIR);
    let data_dir = dir.clone();
    let config = EngineConfig {
        device_name: Some(boot.device_name),
        ..EngineConfig::new(HttpsConnector::default())
    };
    let reset = boot.reset_replica;
    tracing::info!(dir = %dir.display(), reset, "opening the core");
    // The worker's queue comes first: the engine reports to it from the
    // moment the core opens, and the worker finds those reports waiting.
    let (queue, requests) = unbounded_channel();
    let reports = sync_reports(&queue);
    // Told by whichever fails first, on its own thread; a send never blocks.
    let (failing, core_failed) = oneshot::channel();
    let failing = Arc::new(std::sync::Mutex::new(Some(failing)));
    let tell_failed = move |message: String| {
        let failing = failing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(failing) = failing {
            let _ = failing.send(message);
        }
    };
    let engine_failed = tell_failed.clone();
    // Opening reads SQLite and builds the engine's runtime, which must not
    // be dropped (on failure) on a runtime thread.
    let opened = tokio::task::spawn_blocking(move || {
        if reset {
            Core::reset_replica(&dir).map_err(cannot_open)?;
        }
        open_core(&dir, config, reports, engine_failed)
    })
    .await;
    let (core, engine) = match opened {
        Ok(opened) => opened?,
        // A panic is the hub's, not the data's: it goes on to the caller,
        // which answers `HubFailed`.
        Err(err) if err.is_panic() => std::panic::resume_unwind(err.into_panic()),
        Err(err) => return Err(failed(format!("Opening the data failed: {err}"))),
    };

    // From here on, leaving early (an error, or a panic unwinding) closes
    // the core: `opening` drops after every other local but `slot`.
    opening.core = Some(core.clone());
    opening.beside.engine = Some(engine);
    let (results_tx, results) = unbounded_channel();
    let dispatcher = Dispatcher::start(core.clone(), results_tx)
        .map_err(|err| failed(format!("Cannot start the dispatcher: {err}")))?;
    opening.beside.dispatcher = Some(dispatcher);
    let (worker_failed_tx, worker_failed) = oneshot::channel();
    let stored = Preferences::open(core.db(), &app_dir, BACKGROUND_SERVICE);
    let preferences = HeadPreferences::of(&stored);
    let (preferences_tx, preferences_changed) = unbounded_channel();
    let worker = Worker::new(core.clone(), stored, Clock::WALL);
    let emit = move |out: Out| out.send(&preferences_tx);
    let worker = WorkerThread::start(worker, queue, requests, emit, worker_failed_tx)
        .map_err(|err| failed(format!("Cannot start the pages' worker: {err}")))?;
    opening.beside.worker = Some(worker);
    let delivery = DeliveryThread::start(&core, tell_failed)
        .map_err(|err| failed(format!("Cannot start the delivery thread: {err}")))?;
    opening.beside.delivery = Some(delivery);
    let (views_tx, views) = unbounded_channel();
    // Runs on the `skywave-deliver` thread: hand the snapshot on and
    // nothing else. Once the hub task is gone the send fails, harmlessly.
    let subscription = core.subscribe(move |view| {
        let _ = views_tx.send(view);
    });
    #[cfg(test)]
    tests::panic_if_asked();
    opening.core = None;
    let Beside {
        worker: Some(worker),
        dispatcher: Some(dispatcher),
        engine: Some(engine),
        delivery: Some(delivery),
    } = std::mem::take(&mut opening.beside)
    else {
        // Not reached: all four were set above.
        return Err(failed("Cannot start the hub's threads".into()));
    };
    tracing::info!("core open");
    Ok(Running {
        core,
        engine,
        delivery,
        dispatcher,
        views,
        results,
        failed: core_failed,
        worker,
        worker_failed,
        preferences,
        preferences_changed,
        data_dir,
        subscription,
        slot,
    })
}

/// Opens the core over `dir` and starts its engine, which tells `failed` of a
/// panic. Fails with what Dart shows.
fn open_core(
    dir: &Path,
    config: EngineConfig,
    reports: impl Fn(SyncReport) + Send + Sync + 'static,
    failed: impl FnOnce(String) + Send + 'static,
) -> Result<(Core, SyncEngine), BootFailed> {
    let (requests, waiting) = engine_requests();
    let (core, start) = Core::open(dir, requests).map_err(cannot_open)?;
    let engine =
        SyncEngine::start(start, config, waiting, reports, failed).map_err(|err| BootFailed {
            message: format!("Cannot start the sync engine: {err}"),
            unreadable: false,
        })?;
    Ok((core, engine))
}

fn cannot_open(err: CoreError) -> BootFailed {
    BootFailed {
        message: format!("Cannot open the data: {err}"),
        unreadable: matches!(err, CoreError::ReplicaUnreadable { .. }),
    }
}

/// What runs beside the core, as far as it was started.
#[derive(Default)]
struct Beside {
    worker: Option<WorkerThread>,
    dispatcher: Option<Dispatcher>,
    engine: Option<SyncEngine>,
    delivery: Option<DeliveryThread>,
}

/// What [`open`] has built so far, closed if dropped before it is handed on
/// to [`Running`]: a failed open, or a panic in it, must not leave the data
/// dir locked by a core nobody closes, or the next `Boot` fails with "in
/// use".
struct Opening {
    /// `None` before the core is open, and once it was handed on.
    core: Option<Core>,
    beside: Beside,
}

impl Drop for Opening {
    fn drop(&mut self) {
        if let Some(core) = self.core.take() {
            tracing::warn!("closing a core that did not finish opening");
            log_closed(close_core(core, std::mem::take(&mut self.beside), None));
        }
    }
}

impl Running {
    /// Stops the pages' worker and the snapshots, applies every action
    /// still queued, then stops the engine and closes the core, on a plain
    /// thread: `SyncEngine::shutdown` refuses runtime threads. Blocks the caller until
    /// done; failures are logged.
    pub fn close(self) {
        let Running {
            core,
            engine,
            delivery,
            dispatcher,
            views,
            results,
            failed,
            worker,
            worker_failed,
            preferences: _,
            preferences_changed,
            data_dir: _,
            subscription,
            slot,
        } = self;
        drop((views, results, failed, worker_failed, preferences_changed));
        log_closed(close_core(
            core,
            Beside {
                worker: Some(worker),
                dispatcher: Some(dispatcher),
                engine: Some(engine),
                delivery: Some(delivery),
            },
            Some(subscription),
        ));
        // Only now may another runtime in this process open the core.
        drop(slot);
    }
}

/// Stops what runs `beside` the core, then closes it, on a plain thread:
/// `SyncEngine::shutdown` refuses runtime threads. In order: the worker, which
/// holds the core's database connection and a handle to the core;
/// `subscription`'s snapshots; the dispatcher, once it has applied what is
/// still queued; the engine; the delivery thread. Blocks until done.
fn close_core(
    core: Core,
    beside: Beside,
    subscription: Option<SubscriptionId>,
) -> Result<(), CloseError> {
    on_plain_thread(move || {
        if let Some(worker) = beside.worker {
            worker.stop();
        }
        if let Some(subscription) = subscription {
            core.unsubscribe(subscription);
        }
        if let Some(dispatcher) = beside.dispatcher {
            dispatcher.stop();
        }
        let engine = beside
            .engine
            .map_or(Ok(()), |engine| engine.shutdown(SHUTDOWN_TIMEOUT));
        if let Some(delivery) = beside.delivery {
            delivery.stop();
        }
        core.close().map_err(CloseError::Core)?;
        engine.map_err(CloseError::Engine)
    })?
}

fn log_closed(closed: Result<(), CloseError>) {
    match closed {
        Ok(()) => tracing::info!("core closed"),
        Err(err) => tracing::error!("closing the core: {err}"),
    }
}

/// Why closing the core failed.
#[derive(Debug)]
pub enum CloseError {
    /// No thread could be started to close it on; everything was dropped
    /// instead, which stops the engine in the background.
    Spawn(std::io::Error),
    /// The closing thread panicked.
    Panicked,
    Core(StillInUse),
    Engine(InsideRuntime),
}

impl std::fmt::Display for CloseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CloseError::Spawn(err) => write!(f, "cannot start the closing thread: {err}"),
            CloseError::Panicked => write!(f, "the closing thread panicked"),
            CloseError::Core(err) => write!(f, "{err}"),
            CloseError::Engine(err) => write!(f, "{err}"),
        }
    }
}

/// Runs `work` on a new thread outside any runtime and waits for it. A
/// blocking-pool thread would not do: it counts as inside the runtime.
fn on_plain_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, CloseError> {
    thread::Builder::new()
        .name("skywave-hub-close".into())
        .spawn(work)
        .map_err(CloseError::Spawn)?
        .join()
        .map_err(|_| CloseError::Panicked)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::signals::{NotificationSwitchView, NotificationsIntent};
    use crate::worker::Request;
    use crate::worker::probe::{self, ProbeIntent};

    thread_local! {
        /// Makes the next [`open`] on this thread panic once the core, the
        /// dispatcher and the subscription are all up.
        pub(crate) static PANIC_WHILE_OPENING: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn panic_if_asked() {
        if PANIC_WHILE_OPENING.with(|asked| asked.replace(false)) {
            panic!("injected panic while opening");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn shutdown_from_a_runtime_thread_closes_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let config = EngineConfig::new(HttpsConnector::default());
            let (core, engine) = open_core(dir.path(), config, |_| {}, |_| {}).unwrap();
            let beside = Beside {
                engine: Some(engine),
                ..Beside::default()
            };
            (core, beside)
        };
        // Called here directly, the engine's shutdown would refuse.
        assert!(tokio::runtime::Handle::try_current().is_ok());
        for _ in 0..2 {
            let (core, beside) = open();
            close_core(core, beside, None).unwrap();
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn open_then_close_releases_the_slot() {
        let dir = tempfile::tempdir().unwrap();
        let running = open(boot_in(dir.path(), false)).await.unwrap();
        assert!(dir.path().join(DATA_DIR).is_dir());
        running.close();
        // A second open (a hot restart's) gets the slot and the same data.
        let running = open(boot_in(dir.path(), false)).await.unwrap();
        running.close();
    }

    /// The worker's pages write through the core's own connection, and
    /// closing lets go of it: the data dir opens again.
    #[tokio::test(flavor = "current_thread")]
    async fn the_worker_shares_the_cores_connection_until_closed() {
        let dir = tempfile::tempdir().unwrap();
        let running = open(boot_in(dir.path(), false)).await.unwrap();
        let db = running.core.db();
        running.worker.send(Request::Probe(ProbeIntent::Add));
        running.close();
        // Temporary, so only the connection that made it sees it.
        assert_eq!(probe::tally(&db).unwrap(), 1);
        drop(db);
        open(boot_in(dir.path(), false)).await.unwrap().close();
    }

    /// The worker writes what sync brings through a handle to the core, which
    /// is gone before the core closes: `Core::close` would refuse.
    #[tokio::test(flavor = "current_thread")]
    async fn the_worker_lets_go_of_the_core_before_it_closes() {
        let dir = tempfile::tempdir().unwrap();
        let running = open(boot_in(dir.path(), false)).await.unwrap();
        let Running {
            core,
            engine,
            delivery,
            dispatcher,
            worker,
            subscription,
            ..
        } = running;
        worker.send(Request::Sync(SyncReport::OutboxChanged));
        let beside = Beside {
            worker: Some(worker),
            dispatcher: Some(dispatcher),
            engine: Some(engine),
            delivery: Some(delivery),
        };
        close_core(core, beside, Some(subscription)).unwrap();
    }

    /// The head hears of a change the worker stores, and the next boot reads
    /// it, after a reset too.
    #[tokio::test(flavor = "current_thread")]
    async fn a_preference_reaches_the_head_and_survives_a_reset() {
        let dir = tempfile::tempdir().unwrap();
        let mut running = open(boot_in(dir.path(), false)).await.unwrap();
        assert_eq!(running.preferences, HeadPreferences::default());
        for intent in [
            NotificationsIntent::Open { epoch: 0, visit: 1 },
            NotificationsIntent::Turn {
                which: NotificationSwitchView::Idle,
                on: false,
            },
        ] {
            running.worker.send(Request::Notifications(intent));
        }
        let told = running.preferences_changed.recv().await.unwrap();
        let mut idle_off = HeadPreferences::default();
        idle_off.notifications.idle = false;
        assert_eq!(told, idle_off);
        running.close();

        let running = open(boot_in(dir.path(), true)).await.unwrap();
        assert_eq!(running.preferences, idle_off);
        running.close();
    }

    /// An older build kept them in a file beside the core's data dir.
    #[tokio::test(flavor = "current_thread")]
    async fn the_preferences_of_an_older_build_are_moved_in() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("skywave-gui.json");
        let kept = r#"{"notifications":{"all":false,"approvals":true,"idle":true,"shell":true}}"#;
        std::fs::write(&file, kept).unwrap();
        let running = open(boot_in(dir.path(), false)).await.unwrap();
        assert!(!running.preferences.notifications.all);
        assert!(!file.exists());
        running.close();
    }

    fn boot_in(dir: &Path, reset_replica: bool) -> Boot {
        Boot {
            dir: dir.display().to_string(),
            device_name: "test device".into(),
            reset_replica,
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_failed_open_is_a_message() {
        let dir = tempfile::tempdir().unwrap();
        // The data dir's place is taken by a file.
        std::fs::write(dir.path().join(DATA_DIR), b"").unwrap();
        let err = open(boot_in(dir.path(), false)).await.err().unwrap();
        assert!(err.message.starts_with("Cannot open the data"), "{err:?}");
        assert!(!err.unreadable, "a reset would not help");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn unreadable_data_fails_as_such_until_a_boot_resets_it() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join(DATA_DIR);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(skywave_replica::store::DB_FILE), b"not sqlite").unwrap();
        let err = open(boot_in(dir.path(), false)).await.err().unwrap();
        assert!(err.unreadable, "{err:?}");
        // A retry alone fails the same way.
        assert!(
            open(boot_in(dir.path(), false))
                .await
                .err()
                .unwrap()
                .unreadable
        );
        let running = open(boot_in(dir.path(), true)).await.unwrap();
        running.close();
    }
}

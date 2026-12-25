//! [`SyncEngine`]: the running sync engine, as whoever opened the core starts
//! and stops it. It owns the runtime every engine task runs on, and holds no
//! handle to the core: [`Request`]s come in, [`SyncReport`]s go out.

use std::any::Any;
use std::fmt;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use skywave_replica::{Connector, EngineStart, Request, SyncReport};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::lock::lock;
use crate::reports::SyncReports;
use crate::sync::{Engine, EngineConfig};

/// The requests of a core that opens before its engine starts; they wait here.
#[derive(Debug)]
pub struct EngineRequests(mpsc::UnboundedReceiver<Request>);

/// The way from a core to its engine: what [`Core::open`](skywave_replica::Core::open)
/// takes, and what [`SyncEngine::start`] does.
pub fn engine_requests() -> (impl Fn(Request) + Send + Sync + 'static, EngineRequests) {
    let (requests, waiting) = mpsc::unbounded_channel();
    // An engine that is gone needs no request; the outbox keeps the work for
    // the next one.
    let send = move |request| drop(requests.send(request));
    (send, EngineRequests(waiting))
}

/// [`SyncEngine::shutdown`] was called on a thread of an async runtime, where
/// it cannot block. The engine stops in the background instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("cannot shut the sync engine down from inside an async runtime")]
pub struct InsideRuntime;

/// The running sync engine. Dropping it stops it in the background; use
/// [`shutdown`](SyncEngine::shutdown) to wait for it.
pub struct SyncEngine {
    /// `None` once stopped.
    runtime: Option<Runtime>,
    suspended: watch::Sender<bool>,
}

impl SyncEngine {
    /// Starts an engine tuned by `config` from what the core opened with
    /// ([`Core::open`](skywave_replica::Core::open)). It pairs and reaches the
    /// server through `connector`, connecting in the background once the
    /// device is paired.
    ///
    /// Each report goes to `reports`, in order, for the caller to pass to a
    /// [`SyncInbox`](skywave_replica::SyncInbox); until it does, the link waits and no
    /// page is answered. `reports` is called on the engine's threads, also
    /// before this returns, and must not block.
    ///
    /// `failed` hears of the first panic in any of the engine's tasks: what
    /// panicked and why. From then on sync may have stopped for good, so a
    /// head should close the core and say so. It is called on the thread that
    /// failed and must not block. A shutdown is no failure.
    pub fn start(
        start: EngineStart,
        connector: impl Connector + 'static,
        config: EngineConfig,
        requests: EngineRequests,
        reports: impl Fn(SyncReport) + Send + Sync + 'static,
        failed: impl FnOnce(String) + Send + 'static,
    ) -> std::io::Result<SyncEngine> {
        let reports = SyncReports::new(reports);
        SyncEngine::running(failed, |tasks, suspended| {
            Engine::new(
                start, reports, tasks, connector, config, requests.0, suspended,
            )
            .run()
        })
    }

    /// [`start`](SyncEngine::start) with the engine `engine` builds: the real
    /// one but in tests.
    fn running<E>(
        failed: impl FnOnce(String) + Send + 'static,
        engine: impl FnOnce(EngineTasks, watch::Receiver<bool>) -> E,
    ) -> std::io::Result<SyncEngine>
    where
        E: Future<Output = ()> + Send + 'static,
    {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("skywave-sync")
            .enable_all()
            .build()?;
        let (suspended, suspended_rx) = watch::channel(false);
        let tasks = EngineTasks::new(failed);
        let engine = engine(tasks.clone(), suspended_rx);
        runtime.spawn(tasks.watching("the sync engine", engine));
        Ok(SyncEngine {
            runtime: Some(runtime),
            suspended,
        })
    }

    /// Pauses the network loops, e.g. while an Android app is in the
    /// background. Nothing is lost: actions still persist and queue, and an
    /// unanswered command is resent with its id later.
    pub fn suspend(&self) {
        self.suspended.send_replace(true);
    }

    /// Undoes [`suspend`](SyncEngine::suspend): the link starts again from
    /// `Connecting`, unless the server rejected the device.
    pub fn resume(&self) {
        self.suspended.send_replace(false);
    }

    /// Stops the engine and waits until every task of it has stopped, at most
    /// `timeout` for work in the middle of a step.
    pub fn shutdown(mut self, timeout: Duration) -> Result<(), InsideRuntime> {
        if tokio::runtime::Handle::try_current().is_ok() {
            // Dropping `self` is the non-blocking fallback.
            return Err(InsideRuntime);
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(timeout);
        }
        Ok(())
    }
}

impl Drop for SyncEngine {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            // Does not block, so it is safe inside another runtime too.
            runtime.shutdown_background();
        }
    }
}

impl fmt::Debug for SyncEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SyncEngine")
    }
}

type Failed = Box<dyn FnOnce(String) + Send>;

/// Spawns the engine's tasks and tells of the first that panics.
#[derive(Clone)]
pub(crate) struct EngineTasks(Arc<Mutex<Option<Failed>>>);

impl EngineTasks {
    pub(crate) fn new(failed: impl FnOnce(String) + Send + 'static) -> EngineTasks {
        EngineTasks(Arc::new(Mutex::new(Some(Box::new(failed)))))
    }

    /// Spawns `work`, as `what`, on the current runtime; a panic in it fails
    /// the engine.
    pub(crate) fn spawn(
        &self,
        what: &'static str,
        work: impl Future<Output = ()> + Send + 'static,
    ) -> JoinHandle<()> {
        tokio::spawn(self.clone().watching(what, work))
    }

    /// Runs `work`, failing the engine when it panics, as `what` panicked.
    /// Tokio would only drop such a task's panic in its `JoinHandle`. A task
    /// cancelled (aborted, or its runtime shut down) is never polled again
    /// and fails nothing.
    async fn watching(self, what: &'static str, work: impl Future<Output = ()>) {
        let mut work = pin!(work);
        let panicked =
            poll_fn(
                |cx| match catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(cx))) {
                    Ok(Poll::Pending) => Poll::Pending,
                    Ok(Poll::Ready(())) => Poll::Ready(None),
                    Err(panic) => Poll::Ready(Some(panic_reason(panic.as_ref()).to_owned())),
                },
            )
            .await;
        if let Some(reason) = panicked {
            let message = format!("{what} panicked: {reason}");
            tracing::error!(%message, "the sync engine failed");
            let failed = lock(&self.0).take();
            if let Some(failed) = failed {
                failed(message);
            }
        }
    }
}

/// A panic's message, if it has one.
fn panic_reason(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("unknown panic")
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};

    use super::*;
    use skywave_replica::{Core, Offline};

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A core and its engine, which has no server to reach.
    fn open(dir: &Path) -> (Core, SyncEngine, Receiver<SyncReport>, Receiver<String>) {
        let (requests, waiting) = engine_requests();
        // No owner: nothing here asks it for anything.
        let (core, start) = Core::open(dir, requests, |_| {}).unwrap();
        let (reported, reports) = channel();
        let (failing, failed) = channel();
        let engine = SyncEngine::start(
            start,
            Offline,
            EngineConfig::default(),
            waiting,
            move |report| drop(reported.send(report)),
            move |message| drop(failing.send(message)),
        )
        .unwrap();
        (core, engine, reports, failed)
    }

    /// The engine holds no handle to the core: it may even outlive it.
    #[test]
    fn the_core_closes_whether_or_not_its_engine_runs() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..3 {
            let (core, engine, _reports, _failed) = open(dir.path());
            assert_eq!(core.close(), Ok(()));
            assert_eq!(engine.shutdown(TIMEOUT), Ok(()));
        }
    }

    #[test]
    fn what_the_core_asks_reaches_the_engine_whose_reports_reach_the_caller() {
        let dir = tempfile::tempdir().unwrap();
        let (core, _engine, reports, _failed) = open(dir.path());
        // Unpaired, the engine answers a server read at once.
        core.seam().request(Request::Storage { req: 7 });
        assert!(
            std::iter::from_fn(|| reports.recv_timeout(TIMEOUT).ok())
                .any(|report| matches!(report, SyncReport::Answer { req: 7, .. }))
        );
    }

    #[test]
    fn shutdown_inside_a_runtime_falls_back_instead_of_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let (_core, engine, reports, _failed) = open(dir.path());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let outcome = runtime.block_on(async { engine.shutdown(TIMEOUT) });
        assert_eq!(outcome, Err(InsideRuntime));
        // It still stops soon after, and lets go of what it reports to.
        while reports.recv_timeout(TIMEOUT).is_ok() {}
        assert_eq!(
            reports.recv_timeout(TIMEOUT),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    /// Runs `engine` as the engine until it fails: the message.
    fn failure_of<E>(engine: impl FnOnce(EngineTasks) -> E) -> String
    where
        E: Future<Output = ()> + Send + 'static,
    {
        let (failing, failed) = channel();
        let engine = SyncEngine::running(
            move |message| drop(failing.send(message)),
            |tasks, _suspended| engine(tasks),
        )
        .unwrap();
        let message = failed.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(engine.shutdown(TIMEOUT), Ok(()));
        message
    }

    #[test]
    fn a_panicking_engine_fails() {
        assert_eq!(
            failure_of(|_| async { panic!("engine blew up") }),
            "the sync engine panicked: engine blew up"
        );
    }

    #[test]
    fn a_panic_in_a_task_the_engine_spawned_fails_it() {
        let message = failure_of(|tasks| async move {
            let link = tasks.spawn("the link", async { panic!("link blew up") });
            // The engine itself carries on.
            let _ = link.await;
            std::future::pending::<()>().await;
        });
        assert_eq!(message, "the link panicked: link blew up");
    }

    #[test]
    fn a_shutdown_is_no_failure() {
        let dir = tempfile::tempdir().unwrap();
        let (_core, engine, _reports, failed) = open(dir.path());
        assert_eq!(engine.shutdown(TIMEOUT), Ok(()));
        assert_eq!(
            failed.recv_timeout(TIMEOUT),
            Err(RecvTimeoutError::Disconnected)
        );
    }
}

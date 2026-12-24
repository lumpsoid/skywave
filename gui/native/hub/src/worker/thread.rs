//! The thread the worker runs on, and its queue.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use skywave_replica::SyncReport;
use tokio::runtime::{self, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;
use tokio::time;

use super::{Out, Request, Worker};
use crate::panics::panic_message;

/// The worker's thread. It answers the requests queued on it one at a time,
/// in order, and holds the core's database connection and a handle to the
/// core until [`stop`](WorkerThread::stop).
pub(crate) struct WorkerThread {
    queue: UnboundedSender<Request>,
    thread: JoinHandle<()>,
}

impl WorkerThread {
    /// Starts `worker` on its own thread, answering what `queue` sends to
    /// `requests`. The caller makes the two, as the core reports to the queue
    /// ([`sync_reports`]) before there is a worker. Every signal the worker
    /// answers with goes to `emit`. A panic is caught there and its message sent to `failed`,
    /// and nothing queued after it is answered. While nothing is queued and
    /// [`Worker::next_wake`] names a time, the thread answers
    /// [`Request::Wake`] once it comes.
    pub(crate) fn start(
        mut worker: Worker,
        queue: UnboundedSender<Request>,
        mut requests: UnboundedReceiver<Request>,
        emit: impl Fn(Out) + Send + 'static,
        failed: oneshot::Sender<String>,
    ) -> std::io::Result<WorkerThread> {
        // Only to wait on the queue until a time: tokio's queue has no blocking
        // receive with a timeout, and the engine's weak sender rules out std's.
        let timer = runtime::Builder::new_current_thread()
            .enable_time()
            .build()?;
        let thread = thread::Builder::new()
            .name("skywave-hub-worker".into())
            .spawn(move || {
                while let Some(request) = next(&worker, &mut requests, &timer) {
                    let answered = catch_unwind(AssertUnwindSafe(|| {
                        worker.answer(request).into_iter().for_each(&emit);
                    }));
                    if let Err(payload) = answered {
                        let message = panic_message(payload.as_ref());
                        tracing::error!("the worker panicked: {message}");
                        // The hub task is gone during shutdown.
                        let _ = failed.send(message);
                        return;
                    }
                }
            })?;
        Ok(WorkerThread { queue, thread })
    }

    /// The queue, for a page's [`forward`](super::forward::forward). Every
    /// clone must be gone before [`stop`](WorkerThread::stop) returns.
    pub(crate) fn queue(&self) -> UnboundedSender<Request> {
        self.queue.clone()
    }

    /// Queues `request` behind every one sent before it. Never blocks.
    pub(crate) fn send(&self, request: Request) {
        if self.queue.send(request).is_err() {
            // The thread ended after a panic, which it has reported.
            tracing::error!("the worker is gone; request dropped");
        }
    }

    /// Answers what is still queued, then [`Request::Stop`], and waits for
    /// the thread to end and let go of the database and the core. Blocks; call it off the
    /// runtime thread.
    pub(crate) fn stop(self) {
        self.send(Request::Stop);
        let WorkerThread { queue, thread } = self;
        drop(queue);
        if thread.join().is_err() {
            tracing::error!("the worker's thread panicked");
        }
    }
}

/// The next request to answer: the next one queued, or [`Request::Wake`] if
/// the time [`Worker::next_wake`] names comes first. `None` once the queue is
/// closed and empty.
fn next(
    worker: &Worker,
    requests: &mut UnboundedReceiver<Request>,
    timer: &Runtime,
) -> Option<Request> {
    let Some(wake) = worker.next_wake(Instant::now()) else {
        return requests.blocking_recv();
    };
    timer
        .block_on(time::timeout_at(wake.into(), requests.recv()))
        .unwrap_or_else(|_elapsed| Some(Request::Wake(Instant::now())))
}

/// Where the sync engine reports: the worker's `queue`, as long as it
/// is there. It holds the queue weakly, as the engine outlives the worker: a
/// strong sender would keep [`WorkerThread::stop`] waiting for ever. What is
/// reported after that is dropped; the replica doesn't have it, so the next
/// start brings it again.
pub(crate) fn sync_reports(
    queue: &UnboundedSender<Request>,
) -> impl Fn(SyncReport) + Send + Sync + 'static {
    let queue = queue.downgrade();
    move |report| {
        if let Some(queue) = queue.upgrade() {
            // The thread ended after a panic, which it has reported.
            let _ = queue.send(Request::Sync(report));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::mpsc;

    use tokio::sync::mpsc::unbounded_channel;

    use super::super::Clock;
    use super::super::probe::{self, ProbeIntent, ProbeShown};
    use super::super::tests::Replica;
    use super::*;

    const AT_SEVEN: Clock = Clock(|| Ok(7));

    fn started(
        replica: &Replica,
    ) -> (WorkerThread, mpsc::Receiver<Out>, oneshot::Receiver<String>) {
        let (emitted, outs) = mpsc::channel();
        let (failed_tx, failed) = oneshot::channel();
        let (queue, requests) = unbounded_channel();
        let thread = WorkerThread::start(
            replica.worker(AT_SEVEN),
            queue,
            requests,
            move |out| emitted.send(out).unwrap(),
            failed_tx,
        )
        .unwrap();
        (thread, outs, failed)
    }

    #[test]
    fn stop_answers_what_is_queued_first() {
        let replica = Replica::new();
        let (thread, outs, mut failed) = started(&replica);
        thread
            .queue()
            .send(Request::Probe(ProbeIntent::Open { epoch: 0 }))
            .unwrap();
        thread.send(Request::Probe(ProbeIntent::Add));
        thread.stop();
        let shown = |count| Out::Probe(ProbeShown::Count { count, at: 7 });
        assert_eq!(outs.iter().collect::<Vec<_>>(), [shown(0), shown(1)]);
        assert!(failed.try_recv().is_err());
    }

    /// The engine keeps its sink for as long as the core lives, which is
    /// longer than the worker.
    #[test]
    fn the_sync_engine_does_not_hold_the_queue() {
        let (queue, mut requests) = unbounded_channel();
        let report = sync_reports(&queue);
        assert_eq!(queue.strong_count(), 1);
        report(SyncReport::OutboxChanged);
        assert!(matches!(
            requests.try_recv(),
            Ok(Request::Sync(SyncReport::OutboxChanged))
        ));

        drop(queue);
        report(SyncReport::OutboxChanged);
        assert!(requests.blocking_recv().is_none());
    }

    #[test]
    fn a_panic_is_reported_and_nothing_after_it_is_answered() {
        let replica = Replica::new();
        let db = replica.core.db();
        let (thread, outs, failed) = started(&replica);
        thread.send(Request::Probe(ProbeIntent::Panic));
        assert_eq!(failed.blocking_recv().unwrap(), "a page blew up");
        thread.send(Request::Probe(ProbeIntent::Add));
        thread.stop();
        assert_eq!(outs.iter().count(), 0);
        assert_eq!(probe::tally(&db).unwrap(), 0);
    }
}

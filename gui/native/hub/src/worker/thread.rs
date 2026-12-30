//! The thread the worker runs on, and its queue.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use skywave_replica::{OwnerRequest, SyncReport};
use tokio::runtime::{self, Runtime};
use tokio::sync::mpsc::error::TryRecvError;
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
    /// `requests`. The caller makes the two, as the engine and the core report
    /// to the queue ([`sync_reports`], [`owner_requests`]) before there is a
    /// worker. Every signal the worker
    /// answers with goes to `emit`. A panic is caught there and its message sent to `failed`,
    /// and nothing queued after it is answered. While nothing is queued, the
    /// thread answers [`Request::Wake`] once the time [`Worker::next_wake`]
    /// names comes, and before that the work [`Worker::due_step`] names.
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

/// The next request to answer, in this order: the next one queued;
/// [`Request::Wake`] if the time [`Worker::next_wake`] names has come; the
/// work [`Worker::due_step`] names; else the next one queued or the wake,
/// whichever comes first. `None` once the queue is closed and empty.
fn next(
    worker: &Worker,
    requests: &mut UnboundedReceiver<Request>,
    timer: &Runtime,
) -> Option<Request> {
    match requests.try_recv() {
        Ok(request) => return Some(request),
        Err(TryRecvError::Disconnected) => return None,
        Err(TryRecvError::Empty) => {}
    }
    let now = Instant::now();
    let wake = worker.next_wake(now);
    if wake.is_some_and(|wake| wake <= now) {
        return Some(Request::Wake(now));
    }
    if let Some(step) = worker.due_step() {
        return Some(step);
    }
    let Some(wake) = wake else {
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

/// Where the core asks its owner for work: the worker's `queue`, as long as
/// it is there. It holds the queue weakly, as the worker holds the core: a
/// strong sender would keep the queue open, and [`WorkerThread::stop`]
/// waiting, for ever. What is asked after that is dropped: the outbox keeps
/// its commands, a storage read is asked again when the page opens, and the
/// purge of removed sessions goes on at the next start.
pub(crate) fn owner_requests(
    queue: &UnboundedSender<Request>,
) -> impl Fn(OwnerRequest) + Send + Sync + 'static {
    let queue = queue.downgrade();
    move |request| {
        if let Some(queue) = queue.upgrade() {
            // The thread ended after a panic, which it has reported.
            let _ = queue.send(Request::Owner(request));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::mpsc;

    use tokio::sync::mpsc::unbounded_channel;

    use super::super::WallClock;
    use super::super::probe::{self, ProbeIntent, ProbeShown};
    use super::super::tests::Replica;
    use super::*;
    use crate::signals::SearchIntent;

    const AT_SEVEN: WallClock = WallClock(|| Ok(7));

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
        report(SyncReport::LinkStopped { number: 1 });
        assert!(matches!(
            requests.try_recv(),
            Ok(Request::Sync(SyncReport::LinkStopped { number: 1 }))
        ));

        drop(queue);
        report(SyncReport::LinkStopped { number: 2 });
        assert!(requests.blocking_recv().is_none());
    }

    /// The core keeps its owner's sink for as long as it lives, and the
    /// worker holds the core.
    #[test]
    fn the_core_does_not_hold_the_queue() {
        let (queue, mut requests) = unbounded_channel();
        let ask = owner_requests(&queue);
        assert_eq!(queue.strong_count(), 1);
        ask(OwnerRequest::OutboxChanged);
        assert!(matches!(
            requests.try_recv(),
            Ok(Request::Owner(OwnerRequest::OutboxChanged))
        ));

        drop(queue);
        ask(OwnerRequest::OutboxChanged);
        assert!(requests.blocking_recv().is_none());
    }

    /// A search goes a step at a time, and only while nothing is queued.
    #[test]
    fn a_queued_request_is_answered_before_a_search_step() {
        let replica = Replica::new();
        let mut worker = replica.worker(AT_SEVEN);
        let timer = runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let (queue, mut requests) = unbounded_channel();
        let open = SearchIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: None,
            query: Some("fox".into()),
        };
        worker.answer(Request::Search(open));
        queue.send(Request::Probe(ProbeIntent::Add)).unwrap();

        let first = next(&worker, &mut requests, &timer);
        assert!(
            matches!(first, Some(Request::Probe(ProbeIntent::Add))),
            "{first:?}"
        );
        let second = next(&worker, &mut requests, &timer).unwrap();
        assert!(matches!(second, Request::SearchStep), "{second:?}");
        worker.answer(second);
        assert!(
            worker.due_step().is_none(),
            "no session to search: one step"
        );

        drop(queue);
        assert!(next(&worker, &mut requests, &timer).is_none());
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

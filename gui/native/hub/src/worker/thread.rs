//! The thread the worker runs on, and its queue.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread::{self, JoinHandle};

use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use super::{Out, Request, Worker};
use crate::panics::panic_message;

/// The worker's thread. It answers the requests queued on it one at a time,
/// in order, and holds the core's database connection until
/// [`stop`](WorkerThread::stop).
pub(crate) struct WorkerThread {
    queue: UnboundedSender<Request>,
    thread: JoinHandle<()>,
}

impl WorkerThread {
    /// Starts `worker` on its own thread; every signal it answers with goes
    /// to `emit`. A panic is caught there and its message sent to `failed`,
    /// and nothing queued after it is answered.
    pub(crate) fn start(
        mut worker: Worker,
        emit: impl Fn(Out) + Send + 'static,
        failed: oneshot::Sender<String>,
    ) -> std::io::Result<WorkerThread> {
        let (queue, mut requests) = unbounded_channel::<Request>();
        let thread = thread::Builder::new()
            .name("skywave-hub-worker".into())
            .spawn(move || {
                while let Some(request) = requests.blocking_recv() {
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
    /// the thread to end and let go of the database. Blocks; call it off the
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::mpsc;

    use skywave_replica::Db;

    use super::super::Clock;
    use super::super::probe::{self, ProbeIntent, ProbeShown};
    use super::*;

    const AT_SEVEN: Clock = Clock(|| Ok(7));

    fn started(db: &Db) -> (WorkerThread, mpsc::Receiver<Out>, oneshot::Receiver<String>) {
        let (emitted, outs) = mpsc::channel();
        let (failed_tx, failed) = oneshot::channel();
        let thread = WorkerThread::start(
            Worker::new(db.clone(), AT_SEVEN),
            move |out| emitted.send(out).unwrap(),
            failed_tx,
        )
        .unwrap();
        (thread, outs, failed)
    }

    #[test]
    fn stop_answers_what_is_queued_first() {
        let db = Db::open_in_memory().unwrap();
        let (thread, outs, mut failed) = started(&db);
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

    #[test]
    fn a_panic_is_reported_and_nothing_after_it_is_answered() {
        let db = Db::open_in_memory().unwrap();
        let (thread, outs, failed) = started(&db);
        thread.send(Request::Probe(ProbeIntent::Panic));
        assert_eq!(failed.blocking_recv().unwrap(), "a page blew up");
        thread.send(Request::Probe(ProbeIntent::Add));
        thread.stop();
        assert_eq!(outs.iter().count(), 0);
        assert_eq!(probe::tally(&db).unwrap(), 0);
    }
}

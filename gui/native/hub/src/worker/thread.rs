//! The thread the worker runs on, and its queue.

use std::collections::VecDeque;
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
/// in order but for the steps of long jobs ([`Turns`]), and holds the core's
/// database connection and a handle to the core until
/// [`stop`](WorkerThread::stop).
pub(crate) struct WorkerThread {
    queue: UnboundedSender<Request>,
    thread: JoinHandle<()>,
}

impl WorkerThread {
    /// Starts `worker` on its own thread, answering what `queue` sends to
    /// `requests`. The caller makes the two, as the engine and the core report
    /// to the queue ([`sync_reports`], [`owner_requests`]) before there is a
    /// worker. Every signal the worker
    /// answers with goes to `emit`. A panic anywhere on the thread is caught there and its message sent to `failed`,
    /// and nothing queued after it is answered. What is answered next is
    /// [`Turns`]'s to say.
    pub(crate) fn start(
        mut worker: Worker,
        queue: UnboundedSender<Request>,
        requests: UnboundedReceiver<Request>,
        emit: impl Fn(Out) + Send + 'static,
        failed: oneshot::Sender<String>,
    ) -> std::io::Result<WorkerThread> {
        let mut turns = Turns::new(requests)?;
        let thread = thread::Builder::new()
            .name("skywave-hub-worker".into())
            .spawn(move || {
                // All the thread does, the wait for a request too: the hub
                // takes a thread that ends in silence for a working one.
                let ended = catch_unwind(AssertUnwindSafe(|| {
                    while let Some(request) = turns.next(&worker) {
                        worker.answer(request).into_iter().for_each(&emit);
                    }
                }));
                if let Err(payload) = ended {
                    let message = panic_message(payload.as_ref());
                    tracing::error!("the worker panicked: {message}");
                    // The hub task is gone during shutdown.
                    let _ = failed.send(message);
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
    /// the thread to end and let go of the database and the core. A long
    /// job's step still waiting is dropped. Blocks; call it off the runtime
    /// thread.
    pub(crate) fn stop(self) {
        self.send(Request::Stop);
        let WorkerThread { queue, thread } = self;
        drop(queue);
        if thread.join().is_err() {
            tracing::error!("the worker's thread panicked");
        }
    }
}

/// Whose turn it is on the worker's thread, in this order: the next request
/// queued; [`Request::Wake`] if the time [`Worker::next_wake`] names has come;
/// the work [`Worker::due_step`] names; the next step of a long job
/// ([`is_job_step`]). A job asks for its next step while it answers the last
/// one, so in the queue it would keep the wake and the search waiting until it
/// ends: its steps are set aside until nothing else waits.
struct Turns {
    requests: UnboundedReceiver<Request>,
    /// The steps set aside, oldest first.
    steps: VecDeque<Request>,
    /// Only to wait on the queue until a time: tokio's queue has no blocking
    /// receive with a timeout, and the engine's weak sender rules out std's.
    timer: Runtime,
}

/// What [`Turns::take`] finds.
#[derive(Debug)]
enum Turn {
    Answer(Request),
    /// Nothing to do before this time, or before a request comes if `None`.
    Wait(Option<Instant>),
    /// The queue is closed and empty.
    Closed,
}

impl Turns {
    fn new(requests: UnboundedReceiver<Request>) -> std::io::Result<Turns> {
        Ok(Turns {
            requests,
            steps: VecDeque::new(),
            timer: runtime::Builder::new_current_thread()
                .enable_time()
                .build()?,
        })
    }

    /// The next request to answer. Blocks until there is one; `None` once the
    /// queue is closed and empty, which drops the steps set aside.
    fn next(&mut self, worker: &Worker) -> Option<Request> {
        // What comes while nothing else waits has its turn, a job's step too.
        match self.take(worker, Instant::now()) {
            Turn::Answer(request) => Some(request),
            Turn::Closed => None,
            Turn::Wait(None) => self.requests.blocking_recv(),
            #[expect(
                clippy::disallowed_methods,
                reason = "the timeout is made in the async block"
            )]
            Turn::Wait(Some(wake)) => self
                .timer
                .block_on(async { time::timeout_at(wake.into(), self.requests.recv()).await })
                .unwrap_or_else(|_elapsed| Some(Request::Wake(Instant::now()))),
        }
    }

    /// Whose turn it is at `now`. Never blocks.
    fn take(&mut self, worker: &Worker, now: Instant) -> Turn {
        loop {
            match self.requests.try_recv() {
                Ok(step) if is_job_step(&step) => self.steps.push_back(step),
                Ok(request) => return Turn::Answer(request),
                Err(TryRecvError::Disconnected) => return Turn::Closed,
                Err(TryRecvError::Empty) => break,
            }
        }
        let wake = worker.next_wake(now);
        if wake.is_some_and(|wake| wake <= now) {
            return Turn::Answer(Request::Wake(now));
        }
        match worker.due_step().or_else(|| self.steps.pop_front()) {
            Some(step) => Turn::Answer(step),
            None => Turn::Wait(wake),
        }
    }
}

/// Whether `request` is one step of a job that asks for its own next one:
/// this device's storage read or reclaimed, or removed sessions purged.
fn is_job_step(request: &Request) -> bool {
    let Request::Owner(request) = request else {
        return false;
    };
    match request {
        OwnerRequest::DeviceStorage { .. }
        | OwnerRequest::ReclaimDeviceStorage { .. }
        | OwnerRequest::PurgeDeleted => true,
        OwnerRequest::OutboxChanged => false,
    }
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
    use std::time::Duration;

    use skywave_proto::{Event, EventBatch, EventKind};
    use skywave_replica::{Action, ContextId, DeviceId, LinkReport, Seq, SessionId};
    use tokio::sync::mpsc::unbounded_channel;

    use super::super::WallClock;
    use super::super::probe::{self, ProbeIntent, ProbeShown};
    use super::super::tests::{Replica, Synced, hello};
    use super::*;
    use crate::signals::{SearchIntent, SessionIntent, SessionShown};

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

    fn search(query: &str) -> Request {
        Request::Search(SearchIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: None,
            query: Some(query.into()),
        })
    }

    /// Logs `events` from `seq` on, all of `session`.
    fn log(synced: &mut Synced, session: SessionId, seq: u64, events: Vec<EventKind>) {
        let event = |kind| Event {
            session_id: session,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session),
            kind,
        };
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(seq),
            events: events.into_iter().map(event).collect(),
        }));
    }

    fn created() -> EventKind {
        EventKind::SessionCreated {
            workdir: "/srv/a".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        }
    }

    /// An unsaved draft in the open session, whose typing pauses at the
    /// returned time.
    fn type_draft(worker: &mut Worker, session: SessionId) -> Instant {
        let session_id = session.0.to_string();
        let outs = worker.answer(Request::Session(SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session_id.clone(),
            subagent: None,
            hit: None,
        }));
        let rev = outs.iter().find_map(|out| match out {
            Out::Session(SessionShown::Page { composer, .. }) => Some(composer.rev),
            _ => None,
        });
        worker.answer(Request::Session(SessionIntent::DraftEdited {
            session_id,
            rev: rev.unwrap(),
            text: "draft".into(),
            cursor_utf16: 5,
        }));
        worker.next_wake(Instant::now()).unwrap()
    }

    /// A purge asks for its next step while it answers the last one, so there
    /// is one waiting until it ends.
    #[test]
    fn a_due_wake_and_a_search_go_before_the_steps_of_a_purge() {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        let (kept, removed) = (SessionId::new(), SessionId::new());
        log(&mut synced, kept, 1, vec![created()]);
        let said = |n| EventKind::AgentMessage {
            parent: None,
            text: format!("fox {n}"),
            full: None,
        };
        // More than two steps of a purge.
        let archived = EventKind::SessionArchived {
            archived: true,
            by: DeviceId::new(),
        };
        let events = [created(), archived]
            .into_iter()
            .chain((0..250).map(said))
            .collect();
        log(&mut synced, removed, 2, events);
        synced.owner.try_iter().for_each(drop);

        let (queue, requests) = unbounded_channel();
        let ask = owner_requests(&queue);
        let mut turns = Turns::new(requests).unwrap();
        let remove = Action::DeleteSessionsLocally {
            session_ids: vec![removed],
        };
        synced.replica.core.dispatch(remove).unwrap();
        synced.owner.try_iter().for_each(&ask);
        let mut answer = |worker: &mut Worker, now| {
            let Turn::Answer(request) = turns.take(worker, now) else {
                return None;
            };
            let name = match &request {
                Request::Owner(OwnerRequest::PurgeDeleted) => "purge",
                Request::SearchStep => "search",
                Request::Wake(_) => "wake",
                other => panic!("nothing asked for {other:?}"),
            };
            worker.answer(request);
            synced.owner.try_iter().for_each(&ask);
            Some(name)
        };

        let now = Instant::now();
        assert_eq!(answer(&mut synced.worker, now), Some("purge"));

        let due = type_draft(&mut synced.worker, kept);
        synced.worker.answer(search("fox"));
        let later = due + Duration::from_millis(1);
        assert_eq!(answer(&mut synced.worker, later), Some("wake"));
        assert_eq!(answer(&mut synced.worker, later), Some("search"));
        while synced.worker.due_step().is_some() {
            assert_eq!(answer(&mut synced.worker, later), Some("search"));
        }
        assert_eq!(answer(&mut synced.worker, later), Some("purge"));
        assert_eq!(answer(&mut synced.worker, later), Some("purge"));
        assert_eq!(answer(&mut synced.worker, later), None, "the purge ended");
    }

    /// What the worker is asked for while a job runs is answered between two
    /// of its steps, the outbox's next command too.
    #[test]
    fn a_queued_request_is_answered_before_a_jobs_step() {
        let replica = Replica::new();
        let worker = replica.worker(AT_SEVEN);
        let (queue, requests) = unbounded_channel();
        let ask = owner_requests(&queue);
        let mut turns = Turns::new(requests).unwrap();
        ask(OwnerRequest::PurgeDeleted);
        ask(OwnerRequest::DeviceStorage { req: 1 });
        ask(OwnerRequest::OutboxChanged);

        let mut asked = || match turns.next(&worker) {
            Some(Request::Owner(request)) => request,
            other => panic!("expected an owner request, got {other:?}"),
        };
        assert_eq!(asked(), OwnerRequest::OutboxChanged);
        assert_eq!(asked(), OwnerRequest::PurgeDeleted);
        assert_eq!(asked(), OwnerRequest::DeviceStorage { req: 1 });

        ask(OwnerRequest::PurgeDeleted);
        drop(queue);
        assert!(turns.next(&worker).is_none(), "a stop waits for no job");
    }

    /// A search goes a step at a time, and only while nothing is queued.
    #[test]
    fn a_queued_request_is_answered_before_a_search_step() {
        let replica = Replica::new();
        let mut worker = replica.worker(AT_SEVEN);
        let (queue, requests) = unbounded_channel();
        let mut turns = Turns::new(requests).unwrap();
        worker.answer(search("fox"));
        queue.send(Request::Probe(ProbeIntent::Add)).unwrap();

        let first = turns.next(&worker);
        assert!(
            matches!(first, Some(Request::Probe(ProbeIntent::Add))),
            "{first:?}"
        );
        let second = turns.next(&worker).unwrap();
        assert!(matches!(second, Request::SearchStep), "{second:?}");
        worker.answer(second);
        assert!(
            worker.due_step().is_none(),
            "no session to search: one step"
        );

        drop(queue);
        assert!(turns.next(&worker).is_none());
    }

    /// With nothing queued the thread sleeps until the wake, here the save of
    /// a draft whose typing paused.
    #[test]
    fn a_wake_comes_by_itself_while_nothing_is_queued() {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        let session = SessionId::new();
        log(&mut synced, session, 1, vec![created()]);
        let (_queue, requests) = unbounded_channel();
        let mut turns = Turns::new(requests).unwrap();

        let due = type_draft(&mut synced.worker, session);
        let woken = turns.next(&synced.worker);
        assert!(
            matches!(woken, Some(Request::Wake(at)) if at >= due),
            "{woken:?}"
        );
    }

    /// The hub must hear of it: a thread that ends in silence leaves pages
    /// that answer nothing.
    #[test]
    fn a_panic_between_two_requests_is_reported() {
        let replica = Replica::new();
        let (thread, _outs, failed) = started(&replica);
        thread.send(Request::Probe(ProbeIntent::PanicWaiting));
        assert_eq!(failed.blocking_recv().unwrap(), "the wait blew up");
        thread.stop();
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

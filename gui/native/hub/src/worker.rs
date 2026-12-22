//! The worker: one thread that owns every page that left the head, and
//! answers one [`Request`] at a time (`ARCH-CORE-HEAD.md` C6-C8). It runs
//! beside the head, over the same core, until no page is left there.
//!
//! - [`Worker::answer`]: a request in, the signals it sends out.
//! - `worker/<page>.rs`: one page's mapping.
//! - [`follow`]: which other pages a request changes.
//! - [`forward`]: a page's Dart channel into the worker's queue.
//! - [`thread`]: the thread and its queue.

pub(crate) mod follow;
pub(crate) mod forward;
#[cfg(test)]
pub(crate) mod probe;
mod thread;

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use skywave_replica::Db;

pub(crate) use thread::WorkerThread;

/// One thing the worker is asked to do. Each page that moves adds its
/// intents.
#[derive(Debug)]
pub(crate) enum Request {
    /// The app came on screen, or left it.
    OnScreen(bool),
    /// The hub is closing: save what must be saved. The last request.
    Stop,
    #[cfg(test)]
    Probe(probe::ProbeIntent),
    #[cfg(test)]
    Echo(probe::EchoIntent),
}

/// One signal to Dart. Each page that moves adds its `Shown`.
#[derive(Debug, PartialEq)]
pub(crate) enum Out {
    #[cfg(test)]
    Probe(probe::ProbeShown),
    #[cfg(test)]
    Echo(probe::EchoShown),
}

impl Out {
    /// Sends the signal to Dart.
    pub(crate) fn send(self) {
        match self {
            // No Dart side.
            #[cfg(test)]
            Out::Probe(_) | Out::Echo(_) => {}
        }
    }
}

/// What more than one page uses, lent to a page for one call.
#[derive(Debug)]
pub(crate) struct Shared {
    /// The core's one connection: each concept and page store keeps a clone.
    db: Db,
}

/// Every page's controller.
#[derive(Debug, Default)]
pub(crate) struct Pages {
    #[cfg(test)]
    probe: probe::ProbePage,
    #[cfg(test)]
    echo: probe::EchoPage,
}

/// Owns every shared concept and every page.
#[derive(Debug)]
pub(crate) struct Worker {
    shared: Shared,
    pages: Pages,
    clock: Clock,
    /// Whether the app is on screen. Off it the system may kill the app at
    /// any time, so nothing may wait to be saved.
    on_screen: bool,
}

impl Worker {
    /// A worker with every page closed, over `db`, the app on screen.
    pub(crate) fn new(db: Db, clock: Clock) -> Worker {
        Worker {
            shared: Shared { db },
            pages: Pages::default(),
            clock,
            on_screen: true,
        }
    }

    /// Answers `request`: its page's answer, then the screens of the other
    /// pages it changed.
    pub(crate) fn answer(&mut self, request: Request) -> Vec<Out> {
        // Read before the request moves.
        let followers = follow::followers(&request);
        let (shared, pages) = (&mut self.shared, &mut self.pages);
        let mut outs = match request {
            Request::OnScreen(on_screen) => {
                self.on_screen = on_screen;
                Vec::new()
            }
            Request::Stop => Vec::new(),
            #[cfg(test)]
            Request::Probe(intent) => probe::handle(shared, &mut pages.probe, intent, self.clock),
            #[cfg(test)]
            Request::Echo(intent) => probe::handle_echo(shared, &mut pages.echo, intent),
        };
        outs.extend(follow::refresh(followers, shared, pages));
        outs
    }
}

/// The wall clock in Unix seconds, read only by a request that needs the
/// time, and once: a clock that can't be read fails that request and no
/// other.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clock(pub(crate) fn() -> Result<i64, ClockError>);

/// The system's clock can't be read as a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClockError;

impl fmt::Display for ClockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("This device's clock is set before 1970. Set it to the right time.")
    }
}

impl Clock {
    /// The system's clock.
    pub(crate) const WALL: Clock = Clock(|| {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ClockError)?;
        i64::try_from(since.as_secs()).map_err(|_| ClockError)
    });

    /// Runs `op` at the time the clock reads. A clock that can't be read, or
    /// `op` failing, gives the message the page shows.
    pub(crate) fn run<T, E: fmt::Display>(
        self,
        op: impl FnOnce(i64) -> Result<T, E>,
    ) -> Result<T, String> {
        let now = (self.0)().map_err(|error| error.to_string())?;
        op(now).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::cell::Cell;

    use super::probe::{EchoIntent, EchoShown, ProbeIntent, ProbeShown};
    use super::*;

    thread_local! {
        static READS: Cell<i64> = const { Cell::new(0) };
    }

    /// Reads 1, then 2, and so on, from each [`worker`] on.
    const COUNTING: Clock = Clock(|| {
        READS.with(|reads| {
            reads.set(reads.get() + 1);
            Ok(reads.get())
        })
    });

    const BROKEN: Clock = Clock(|| Err(ClockError));

    fn worker(clock: Clock) -> Worker {
        READS.set(0);
        Worker::new(Db::open_in_memory().unwrap(), clock)
    }

    fn open_probe(worker: &mut Worker) -> Vec<Out> {
        worker.answer(Request::Probe(ProbeIntent::Open { epoch: 0 }))
    }

    #[test]
    fn a_request_is_answered_then_the_page_it_moves_follows() {
        let mut worker = worker(COUNTING);
        open_probe(&mut worker);
        assert_eq!(
            worker.answer(Request::Echo(EchoIntent::Open)),
            [Out::Echo(EchoShown { count: 0 })],
            "opening the follower moves no other page"
        );
        assert_eq!(
            worker.answer(Request::Probe(ProbeIntent::Add)),
            [
                Out::Probe(ProbeShown::Count { count: 1, at: 2 }),
                Out::Echo(EchoShown { count: 1 }),
            ]
        );
    }

    #[test]
    fn a_closed_page_follows_nothing() {
        let mut worker = worker(COUNTING);
        open_probe(&mut worker);
        worker.answer(Request::Echo(EchoIntent::Open));
        assert_eq!(worker.answer(Request::Echo(EchoIntent::Close)), []);
        assert_eq!(
            worker.answer(Request::Probe(ProbeIntent::Add)),
            [Out::Probe(ProbeShown::Count { count: 1, at: 2 })]
        );
    }

    #[test]
    fn the_clock_is_read_once_and_only_by_a_request_that_needs_it() {
        let mut worker = worker(COUNTING);
        open_probe(&mut worker);
        assert_eq!(READS.get(), 1);
        worker.answer(Request::Probe(ProbeIntent::Close));
        worker.answer(Request::OnScreen(false));
        worker.answer(Request::Stop);
        assert_eq!(READS.get(), 1);
    }

    #[test]
    fn a_broken_clock_fails_only_the_request_that_reads_it() {
        let mut worker = worker(BROKEN);
        assert_eq!(
            open_probe(&mut worker),
            [Out::Probe(ProbeShown::Failed {
                message: ClockError.to_string()
            })]
        );
        assert_eq!(
            worker.answer(Request::Echo(EchoIntent::Open)),
            [Out::Echo(EchoShown { count: 0 })]
        );
    }

    #[test]
    fn it_knows_whether_the_app_is_on_screen() {
        let mut worker = worker(COUNTING);
        assert!(worker.on_screen);
        worker.answer(Request::OnScreen(false));
        assert!(!worker.on_screen);
        worker.answer(Request::OnScreen(true));
        assert!(worker.on_screen);
    }

    #[test]
    fn the_wall_clock_reads_a_time_after_this_was_written() {
        assert!(Clock::WALL.run(Ok::<_, ClockError>).unwrap() > 1_760_000_000);
    }
}

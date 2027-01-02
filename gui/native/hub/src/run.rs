//! The hub task: boots the core on `Boot`, then runs one `select!` loop
//! that owns the core and the Dart receivers,
//! until `main` tells it to stop. One task, so everything it owns changes
//! one step at a time, without locks. It decides nothing: the app's moves
//! go to [`Awake`], and it carries out what comes back.
//!
//! The pages run beside it, on the `worker` thread; the loop only tells that
//! thread what the lifecycle decided.
//!
//! A panic in the task (an index out of range, an overflow: clippy denies
//! only the explicit kinds), in opening the core, on the worker's thread or
//! in the sync engine is caught
//! where it happens: the core is closed, Dart gets `HubFailed`,
//! and the task waits for the next `Boot` to open the core again with a
//! fresh worker. Intents Dart sent before it saw `HubFailed` never reach
//! that worker: each page channel waits for an `Open` of the new epoch
//! ([`Failures`]). Off screen with the background service holding the
//! link, nobody would see the Restart page, so the hub reopens the core
//! itself, once ([`Recovery`]).

use std::convert::Infallible;
use std::future::{Future, pending, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use rinf::{DartSignal, DartSignalPack, SignalReceiver};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;
use tokio::time::sleep;

use skywave_pages::alerts;

use crate::boot::{self, Running};
use crate::lifecycle::{Awake, Call, Holder, Moved};
use crate::panics::panic_message;
use crate::signals::{
    ApprovalsIntent, BackgroundServiceShown, Boot, CropIntent, HubFailed, LifecycleIntent,
    LinkIntent, NotificationsIntent, PairingIntent, SearchIntent, ServerAddressesIntent,
    SessionInfoIntent, SessionIntent, SessionsIntent, SettingsIntent, StorageIntent, UsageIntent,
    UsageLimitsIntent, WorkdirIntent, WorktreesIntent,
};
use crate::worker::alerts::shown;
use crate::worker::forward::forward;
use crate::worker::{Out, Request};

/// How often "N min ago" on a page is brought up to date.
const AGES_TICK: Duration = Duration::from_secs(60);

/// Why the hub failed when the worker's thread ended and said nothing.
const WORKER_GONE: &str = "the pages' worker ended without saying why";

/// Why the hub failed when the sync engine's tasks ended and said nothing.
const ENGINE_GONE: &str = "the sync engine ended without saying why";

/// Runs the hub over Dart's own channels until `stop` fires (or its sender
/// goes), and returns with the core closed.
pub(crate) async fn boot_then_run(stop: oneshot::Receiver<()>) {
    // rinf keeps one receiver per signal type: these, handed on to the
    // loop, are the only ones. Intents sent before the loop are queued.
    let ins = LoopIntents::receivers();
    let pages = PageIntents::receivers();
    boot_and_serve(ins, pages, Out::send, stop).await;
}

/// Waits for `Boot` and opens the core, answering `Booted`, or
/// `BootFailed` and waiting for the next `Boot`; then runs the loop. After
/// a panic, answers `HubFailed`, then reopens the core itself or waits for
/// `Boot` again, as [`Recovery`] says. Every answer goes to `emit`. Returns
/// once `stop` fires (or its sender goes), with the core closed.
async fn boot_and_serve(
    ins: LoopIntents,
    pages: PageIntents,
    emit: impl Fn(Out) + Clone + Send + Sync + 'static,
    stop: oneshot::Receiver<()>,
) {
    let mut stop = Stop::new(stop);
    let mut failures = Failures::default();
    let mut recovery = Recovery::default();
    // A core the hub reopened itself after a failure.
    let mut reopened = None;
    loop {
        let hub = match reopened.take() {
            Some(hub) => hub,
            None => match catching(open_on_boot(&ins.boot, &emit, &mut stop)).await {
                Ok(None) => return,
                Ok(Some((hub, booted))) => {
                    recovery.boot = Some(booted);
                    hub
                }
                Err(message) => {
                    tracing::error!("hub panicked while booting: {message}");
                    emit(Out::HubFailed(failures.failed(message)));
                    continue;
                }
            },
        };
        match serve(hub, &ins, &pages, failures.epoch, &mut recovery, &mut stop).await {
            Served::Stopped => return,
            Served::Failed(message) => emit(Out::HubFailed(failures.failed(message))),
        }
        reopened = recover(&mut recovery, &emit).await;
    }
}

/// The Dart channels the loop takes itself, one field each.
struct LoopIntents {
    boot: SignalReceiver<DartSignalPack<Boot>>,
    lifecycle: SignalReceiver<DartSignalPack<LifecycleIntent>>,
}

impl LoopIntents {
    fn receivers() -> LoopIntents {
        LoopIntents {
            boot: Boot::get_dart_signal_receiver(),
            lifecycle: LifecycleIntent::get_dart_signal_receiver(),
        }
    }
}

/// The Dart channels of the pages, one field each.
struct PageIntents {
    approvals: SignalReceiver<DartSignalPack<ApprovalsIntent>>,
    crop: SignalReceiver<DartSignalPack<CropIntent>>,
    link: SignalReceiver<DartSignalPack<LinkIntent>>,
    notifications: SignalReceiver<DartSignalPack<NotificationsIntent>>,
    pairing: SignalReceiver<DartSignalPack<PairingIntent>>,
    search: SignalReceiver<DartSignalPack<SearchIntent>>,
    server_addresses: SignalReceiver<DartSignalPack<ServerAddressesIntent>>,
    session: SignalReceiver<DartSignalPack<SessionIntent>>,
    session_info: SignalReceiver<DartSignalPack<SessionInfoIntent>>,
    sessions: SignalReceiver<DartSignalPack<SessionsIntent>>,
    settings: SignalReceiver<DartSignalPack<SettingsIntent>>,
    storage: SignalReceiver<DartSignalPack<StorageIntent>>,
    usage: SignalReceiver<DartSignalPack<UsageIntent>>,
    usage_limits: SignalReceiver<DartSignalPack<UsageLimitsIntent>>,
    workdir: SignalReceiver<DartSignalPack<WorkdirIntent>>,
    worktrees: SignalReceiver<DartSignalPack<WorktreesIntent>>,
}

impl PageIntents {
    fn receivers() -> PageIntents {
        PageIntents {
            approvals: ApprovalsIntent::get_dart_signal_receiver(),
            crop: CropIntent::get_dart_signal_receiver(),
            link: LinkIntent::get_dart_signal_receiver(),
            notifications: NotificationsIntent::get_dart_signal_receiver(),
            pairing: PairingIntent::get_dart_signal_receiver(),
            search: SearchIntent::get_dart_signal_receiver(),
            server_addresses: ServerAddressesIntent::get_dart_signal_receiver(),
            session: SessionIntent::get_dart_signal_receiver(),
            session_info: SessionInfoIntent::get_dart_signal_receiver(),
            sessions: SessionsIntent::get_dart_signal_receiver(),
            settings: SettingsIntent::get_dart_signal_receiver(),
            storage: StorageIntent::get_dart_signal_receiver(),
            usage: UsageIntent::get_dart_signal_receiver(),
            usage_limits: UsageLimitsIntent::get_dart_signal_receiver(),
            workdir: WorkdirIntent::get_dart_signal_receiver(),
            worktrees: WorktreesIntent::get_dart_signal_receiver(),
        }
    }

    /// Forwards every channel to `worker`, from each page's first `Open` of
    /// `epoch` on. Never ends: that the worker is gone is the loop's to say.
    async fn forward(&self, epoch: u32, worker: UnboundedSender<Request>) -> Infallible {
        tokio::join!(
            forward(&self.approvals, epoch, worker.clone(), Request::Approvals),
            forward(&self.crop, epoch, worker.clone(), Request::Crop),
            forward(&self.link, epoch, worker.clone(), Request::Link),
            forward(
                &self.notifications,
                epoch,
                worker.clone(),
                Request::Notifications
            ),
            forward(&self.pairing, epoch, worker.clone(), Request::Pairing),
            forward(&self.search, epoch, worker.clone(), Request::Search),
            forward(
                &self.server_addresses,
                epoch,
                worker.clone(),
                Request::ServerAddresses
            ),
            forward(&self.session, epoch, worker.clone(), Request::Session),
            forward(
                &self.session_info,
                epoch,
                worker.clone(),
                Request::SessionInfo
            ),
            forward(&self.sessions, epoch, worker.clone(), Request::Sessions),
            forward(&self.settings, epoch, worker.clone(), Request::Settings),
            forward(&self.storage, epoch, worker.clone(), Request::Storage),
            forward(&self.usage, epoch, worker.clone(), Request::Usage),
            forward(
                &self.usage_limits,
                epoch,
                worker.clone(),
                Request::UsageLimits
            ),
            forward(&self.workdir, epoch, worker.clone(), Request::Workdir),
            forward(&self.worktrees, epoch, worker, Request::Worktrees),
        );
        pending().await
    }
}

/// Tells `worker` once a minute that time passed, for the ages on screen.
/// Never ends: that the worker is gone is the loop's to say.
async fn tick(worker: UnboundedSender<Request>) -> Infallible {
    loop {
        sleep(AGES_TICK).await;
        // The loop hears of a worker that is gone by itself.
        let _ = worker.send(Request::Tick);
    }
}

/// What a hub failure does, from where the app was when it failed. On
/// screen, or off it with nothing holding the link, the user restarts it
/// (the Restart page). Off screen with the background service holding the
/// link, nobody sees that page while the service's notification still
/// says the link is open: the hub reopens the core itself, once. Failing
/// again before the app is back on screen, it stops the service and says
/// so in a notification, rather than restart a failure that repeats.
#[derive(Debug, Default)]
struct Recovery {
    /// The `Boot` that opened the core last; a restart opens it again.
    boot: Option<Boot>,
    /// The holders after the running loop's last step, and the ones the
    /// next loop starts with.
    holders: Awake,
    /// The hub restarted itself since the app was last on screen.
    restarted: bool,
}

/// What [`Recovery::failed`] decided.
#[derive(Debug)]
enum Recover {
    /// Wait for Dart's `Boot`.
    Wait,
    /// Open the core again with this `Boot`, without Dart asking.
    Restart(Boot),
    /// Stop the service and say the hub stopped; then wait for `Boot`.
    GiveUp,
}

impl Recovery {
    /// The running loop's holders after a whole step: on screen, the next
    /// failure may restart again.
    fn stepped(&mut self, holders: Awake) {
        if holders.holds(Holder::Visible) {
            self.restarted = false;
        }
        self.holders = holders;
    }

    /// The hub failed. A restarted loop starts with the holders the failed
    /// one had; any other starts on screen, as Dart's `Boot` follows the
    /// user's tap.
    fn failed(&mut self) -> Recover {
        let away = !self.holders.holds(Holder::Visible) && self.holders.holds(Holder::Service);
        let decided = match (away, self.restarted, &self.boot) {
            (false, ..) => Recover::Wait,
            (true, false, Some(boot)) => Recover::Restart(boot.clone()),
            (true, ..) => Recover::GiveUp,
        };
        match decided {
            Recover::Restart(_) => self.restarted = true,
            Recover::Wait | Recover::GiveUp => self.holders = Awake::default(),
        }
        decided
    }
}

/// Carries out what [`Recovery::failed`] decides: a core reopened, or
/// `None` to wait for Dart's `Boot`. A restart that cannot open the core
/// gives up.
async fn recover(
    recovery: &mut Recovery,
    emit: &(impl Fn(Out) + Clone + Send + Sync + 'static),
) -> Option<Running> {
    let boot = match recovery.failed() {
        Recover::Wait => return None,
        Recover::GiveUp => {
            give_up(emit);
            return None;
        }
        Recover::Restart(boot) => boot,
    };
    tracing::warn!("hub failed off screen while the service holds the link: reopening the core");
    match catching(boot::open(boot, emit.clone())).await {
        Ok(Ok(hub)) => {
            booted(&hub);
            Some(hub)
        }
        Ok(Err(failed)) => {
            tracing::warn!(
                unreadable = failed.unreadable,
                "restart failed: {}",
                failed.message
            );
            emit(Out::BootFailed(failed));
            give_up(emit);
            None
        }
        Err(message) => {
            tracing::error!("hub panicked while restarting: {message}");
            give_up(emit);
            None
        }
    }
}

/// Stops the background service, whose notification would claim a link
/// that is gone, and says the hub stopped. The Restart page waits for the
/// user; a successful boot takes the notification down.
fn give_up(emit: &impl Fn(Out)) {
    tracing::error!("hub failed off screen again: stopping the background service");
    emit(Out::BackgroundService(BackgroundServiceShown {
        run: false,
    }));
    emit(Out::Alert(shown(alerts::stopped())));
}

/// The hub's failures in this process. Each page's channel drops what Dart
/// sent before it saw the last one: its intents until an `Open` of this
/// epoch.
#[derive(Debug, Default)]
struct Failures {
    /// Failures so far in this process; the last one's is the epoch.
    epoch: u32,
}

impl Failures {
    /// The hub failed with the panic's `message`: what Dart is told, under a
    /// new epoch.
    fn failed(&mut self, message: String) -> HubFailed {
        self.epoch = self.epoch.wrapping_add(1);
        HubFailed {
            message: format!("Skywave stopped after an internal error: {message}"),
            epoch: self.epoch,
        }
    }
}

/// `main`'s stop, which stays fired once it has: a panic may end the loop
/// after it fired, and the boot that follows must see it too.
struct Stop {
    receiver: oneshot::Receiver<()>,
    fired: bool,
}

impl Stop {
    fn new(receiver: oneshot::Receiver<()>) -> Stop {
        Stop {
            receiver,
            fired: false,
        }
    }

    /// Resolves once `main` stops the hub (or is gone), and at once from
    /// then on. Cancel-safe.
    async fn fired(&mut self) {
        if !self.fired {
            let _ = (&mut self.receiver).await;
            self.fired = true;
        }
    }
}

/// Waits for `Boot` and opens the core, answering `Booted`, or
/// `BootFailed` and waiting for the next `Boot`. Returns the open core and
/// the `Boot` that opened it; `None`: stopped first.
async fn open_on_boot(
    boot: &SignalReceiver<DartSignalPack<Boot>>,
    emit: &(impl Fn(Out) + Clone + Send + Sync + 'static),
    stop: &mut Stop,
) -> Option<(Running, Boot)> {
    loop {
        tokio::select! {
            () = stop.fired() => return None,
            pack = boot.recv() => {
                let asked = pack?.message;
                // Reopened later as it was opened now, not reset again.
                let again = Boot { reset_replica: false, ..asked.clone() };
                match boot::open(asked, emit.clone()).await {
                    Ok(running) => {
                        booted(&running);
                        // Up if the hub gave up off screen; the user has
                        // restarted it now.
                        emit(Out::Alert(shown(alerts::restarted())));
                        return Some((running, again));
                    }
                    Err(failed) => {
                        tracing::warn!(unreadable = failed.unreadable, "boot failed: {}", failed.message);
                        emit(Out::BootFailed(failed));
                    }
                }
            }
        }
    }
}

/// Has the worker tell Dart that the core is open, with the page to start
/// on.
fn booted(hub: &Running) {
    hub.worker.send(Request::Booted);
}

/// How serving an open core ended.
enum Served {
    Stopped,
    /// With the panic's message.
    Failed(String),
}

/// Runs the loop over `hub` until `stop` fires, then closes the core. A
/// panic, in the loop, on the worker's thread or in the sync engine, ends
/// the loop where it happens, and the core is closed all the same, but a
/// worker that panicked makes no last draft save or read mark. Closing releases the core's slot and data dir, so the next `Boot`
/// opens it again.
async fn serve(
    mut hub: Running,
    ins: &LoopIntents,
    pages: &PageIntents,
    epoch: u32,
    recovery: &mut Recovery,
    stop: &mut Stop,
) -> Served {
    // Their clones of the worker's queue go with them, which `close` waits
    // for.
    let forwarding = pages.forward(epoch, hub.worker.queue());
    let ticking = tick(hub.worker.queue());
    let ran = catching(async {
        tokio::select! {
            ran = run(&mut hub, ins, recovery, stop) => ran,
            never = forwarding => match never {},
            never = ticking => match never {},
        }
    })
    .await;
    hub.close();
    match ran {
        Ok(Ok(())) => Served::Stopped,
        Ok(Err(message)) => {
            tracing::error!("hub's worker or sync engine failed: {message}");
            Served::Failed(message)
        }
        Err(message) => {
            tracing::error!("hub panicked: {message}");
            Served::Failed(message)
        }
    }
}

/// The loop. `Err`: the worker or the sync engine failed, with this
/// message.
async fn run(
    hub: &mut Running,
    ins: &LoopIntents,
    recovery: &mut Recovery,
    stop: &mut Stop,
) -> Result<(), String> {
    // A restarted hub starts with the holders the failed one had.
    let mut awake = recovery.holders;
    recovery.stepped(awake);
    // The worker starts on screen; a restarted hub may start away.
    let mut on_screen = true;
    tell_worker(hub, &mut on_screen, &awake);
    loop {
        tokio::select! {
            () = stop.fired() => break,
            // Dart lost its state (a retry racing the answer): the core is
            // open already, so it is not opened again.
            Some(_) = ins.boot.recv() => booted(hub),
            Some(pack) = ins.lifecycle.recv() => {
                let calls = lifecycle_calls(&mut awake, pack.message);
                make_calls(calls, hub);
            }
            // The sync engine is gone, by a panic if it said so: sync may
            // have stopped for good. Its tasks end otherwise only as the
            // core closes, once the loop has.
            said = &mut hub.failed => {
                return Err(said.unwrap_or_else(|_closed| ENGINE_GONE.to_owned()));
            }
            // The worker is gone, by a panic if it said so: no page of its
            // answers any more. Its thread ends otherwise only once the loop
            // has.
            said = &mut hub.worker_failed => {
                return Err(said.unwrap_or_else(|_closed| WORKER_GONE.to_owned()));
            }
        };
        #[cfg(test)]
        tests::panic_if_asked();
        recovery.stepped(awake);
        tell_worker(hub, &mut on_screen, &awake);
    }
    // The one way out of the loop: closing stops the worker, which saves the
    // unsaved draft and marks what was seen read.
    Ok(())
}

/// What `intent`, a report from Dart or Kotlin, makes `awake` call.
fn lifecycle_calls(awake: &mut Awake, intent: LifecycleIntent) -> Vec<Call> {
    match intent {
        LifecycleIntent::Backgrounded => awake.moved(Moved::Backgrounded),
        LifecycleIntent::Foregrounded => awake.moved(Moved::Foregrounded),
        LifecycleIntent::BackgroundService { running } => awake.service(running),
    }
}

/// Makes `calls` in order: suspend and resume to the engine (neither
/// blocks: each only flips its flag), a retry to the worker, the replica's
/// one writer.
fn make_calls(calls: Vec<Call>, hub: &Running) {
    for call in calls {
        match call {
            Call::Suspend => {
                tracing::info!("nothing holds the link: suspending the engine");
                hub.engine.suspend();
            }
            Call::Resume => {
                tracing::info!("the link is held again: resuming the engine");
                hub.engine.resume();
            }
            Call::RetryNow => hub.worker.send(Request::RetryNow),
        }
    }
}

/// Tells the worker when the app came on screen or left it, by the
/// holders. `told` is what the worker knows.
fn tell_worker(hub: &Running, told: &mut bool, awake: &Awake) {
    let on_screen = awake.holds(Holder::Visible);
    if on_screen != *told {
        hub.worker.send(Request::OnScreen(on_screen));
        *told = on_screen;
    }
}

/// Runs `work`, turning a panic in it into the panic's message. The future
/// is dropped where it panicked, so what it borrowed is intact for the
/// caller to close.
async fn catching<T>(work: impl Future<Output = T>) -> Result<T, String> {
    let mut work = pin!(work);
    poll_fn(
        |cx| match catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(done)) => Poll::Ready(Ok(done)),
            Err(payload) => Poll::Ready(Err(panic_message(payload.as_ref()))),
        },
    )
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;

    use rinf::SignalSender;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use tokio::time::Instant as TokioInstant;

    use super::*;
    use crate::lifecycle::{Moved, Target};
    use crate::worker::alerts::shown as alert;
    use crate::worker::probe::ProbeIntent;

    /// A phone's holders off screen, with the service holding the link or not.
    fn away(service: bool) -> Awake {
        let mut awake = Awake::new(Target::Mobile);
        awake.service(service);
        awake.moved(Moved::Backgrounded);
        awake
    }

    /// A phone's holders on screen, the service running.
    fn shown() -> Awake {
        let mut awake = away(true);
        awake.moved(Moved::Foregrounded);
        awake
    }

    fn booted_once(dir: &Path) -> Recovery {
        Recovery {
            boot: Some(boot_in(dir)),
            ..Recovery::default()
        }
    }

    #[test]
    fn a_failure_on_screen_or_with_nothing_holding_waits_for_the_user() {
        let dir = Path::new("/nowhere");
        for holders in [Awake::default(), shown(), away(false)] {
            let mut recovery = booted_once(dir);
            recovery.stepped(holders);
            assert!(matches!(recovery.failed(), Recover::Wait), "{holders:?}");
            assert_eq!(
                recovery.holders,
                Awake::default(),
                "the next loop starts on screen"
            );
        }
    }

    #[test]
    fn a_failure_off_screen_under_the_service_restarts_once_then_gives_up() {
        let mut recovery = booted_once(Path::new("/data"));
        recovery.stepped(away(true));
        let Recover::Restart(boot) = recovery.failed() else {
            panic!("not restarted");
        };
        assert_eq!(boot.dir, "/data");
        assert_eq!(
            recovery.holders,
            away(true),
            "the restarted loop starts away"
        );

        // The restarted loop fails again, before or after a step off screen.
        recovery.stepped(recovery.holders);
        assert!(matches!(recovery.failed(), Recover::GiveUp));
        assert_eq!(recovery.holders, Awake::default());
    }

    #[test]
    fn coming_back_on_screen_allows_another_restart() {
        let mut recovery = booted_once(Path::new("/data"));
        recovery.stepped(away(true));
        assert!(matches!(recovery.failed(), Recover::Restart(_)));
        recovery.stepped(shown());
        recovery.stepped(away(true));
        assert!(matches!(recovery.failed(), Recover::Restart(_)));
    }

    #[test]
    fn a_failure_off_screen_before_any_boot_gives_up() {
        let mut recovery = Recovery::default();
        recovery.stepped(away(true));
        assert!(matches!(recovery.failed(), Recover::GiveUp));
    }

    /// The whole path: a loop off screen under the service panics, and the
    /// hub reopens the core without a `Boot`, its loop starting away.
    #[tokio::test(flavor = "current_thread")]
    async fn a_hub_failing_off_screen_under_the_service_reopens_the_core_itself() {
        let dir = tempfile::tempdir().unwrap();
        let (_dart, ins) = one_step_waiting();
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);
        let pages = PageIntents::receivers();
        let mut recovery = booted_once(dir.path());
        recovery.holders = away(true);

        let hub = reopen(dir.path()).await;
        panic_at_step(1);
        let served = serve(hub, &ins, &pages, 0, &mut recovery, &mut stop).await;
        assert!(matches!(served, Served::Failed(_)));

        let hub = tokio::time::timeout(Duration::from_secs(10), recover(&mut recovery, &|_| {}))
            .await
            .expect("the last core released its slot")
            .expect("the core reopened");
        assert_eq!(recovery.holders, away(true));
        let mut stop = stopped();
        let served = serve(hub, &ins, &pages, 0, &mut recovery, &mut stop).await;
        assert!(matches!(served, Served::Stopped));
    }

    thread_local! {
        /// The hub's step that panics, counted down to, after the loop has
        /// taken its input; 0: none. The test's own thread, as a
        /// current-thread runtime runs the loop on it.
        static PANIC_IN_STEPS: Cell<u32> = const { Cell::new(0) };
    }

    /// Makes the hub's `nth` step from now panic.
    fn panic_at_step(nth: u32) {
        PANIC_IN_STEPS.set(nth);
    }

    pub(super) fn panic_if_asked() {
        let left = PANIC_IN_STEPS.get();
        PANIC_IN_STEPS.set(left.saturating_sub(1));
        if left == 1 {
            panic!("injected panic");
        }
    }

    /// The loop's own channels, with Dart's ends to keep them open, and one
    /// report waiting on them for the loop to step on: the service runs,
    /// which a phone it holds the link of knew already.
    fn one_step_waiting() -> (impl Sized, LoopIntents) {
        let (boot_dart, boot) = rinf::signal_channel();
        let (lifecycle_dart, lifecycle) = rinf::signal_channel();
        lifecycle_dart.send(DartSignalPack {
            message: LifecycleIntent::BackgroundService { running: true },
            binary: Vec::new(),
        });
        let ins = LoopIntents { boot, lifecycle };
        ((boot_dart, lifecycle_dart), ins)
    }

    fn boot_in(dir: &Path) -> Boot {
        Boot {
            dir: dir.display().to_string(),
            device_name: "test device".into(),
            reset_replica: false,
        }
    }

    /// Opens the core in `dir`, failing rather than waiting forever if the
    /// last one still holds the slot.
    async fn reopen(dir: &Path) -> Running {
        tokio::time::timeout(Duration::from_secs(10), boot::open(boot_in(dir), |_| {}))
            .await
            .expect("the last core released its slot")
            .unwrap()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panicking_step_fails_the_hub_and_a_reboot_opens_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let (_dart, ins) = one_step_waiting();
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);

        // The lifecycle report waiting is the step that panics.
        let hub = reopen(dir.path()).await;
        panic_at_step(1);
        let Served::Failed(message) = serve(
            hub,
            &ins,
            &PageIntents::receivers(),
            0,
            &mut Recovery::default(),
            &mut stop,
        )
        .await
        else {
            panic!("the hub stopped without failing");
        };
        assert_eq!(message, "injected panic");

        // The core was closed: the slot is free and the data dir unlocked,
        // and a fresh hub runs over the reopened core until stopped.
        let hub = reopen(dir.path()).await;
        assert!(matches!(
            serve(
                hub,
                &ins,
                &PageIntents::receivers(),
                0,
                &mut Recovery::default(),
                &mut stopped()
            )
            .await,
            Served::Stopped
        ));
    }

    /// A stop that has fired already.
    fn stopped() -> Stop {
        let (stopping, stopped) = oneshot::channel();
        stopping.send(()).unwrap();
        Stop::new(stopped)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panicking_worker_fails_the_hub_and_a_reboot_opens_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let ins = LoopIntents::receivers();
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);

        let hub = reopen(dir.path()).await;
        hub.worker.send(Request::Probe(ProbeIntent::Panic));

        let served = tokio::time::timeout(
            Duration::from_secs(10),
            serve(
                hub,
                &ins,
                &PageIntents::receivers(),
                0,
                &mut Recovery::default(),
                &mut stop,
            ),
        )
        .await
        .expect("the hub noticed the worker's panic");
        let Served::Failed(message) = served else {
            panic!("the hub stopped without failing");
        };
        assert_eq!(message, "a page blew up");

        // Closed as after any panic: the core opens again at once.
        reopen(dir.path()).await.close();
    }

    /// However the worker's thread ends, its pages answer nothing any more.
    #[tokio::test(flavor = "current_thread")]
    async fn a_worker_gone_without_a_word_fails_the_hub() {
        let dir = tempfile::tempdir().unwrap();
        let ins = LoopIntents::receivers();
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);

        let mut hub = reopen(dir.path()).await;
        let (silent, worker_failed) = oneshot::channel();
        hub.worker_failed = worker_failed;
        drop(silent);

        let served = tokio::time::timeout(
            Duration::from_secs(10),
            serve(
                hub,
                &ins,
                &PageIntents::receivers(),
                0,
                &mut Recovery::default(),
                &mut stop,
            ),
        )
        .await
        .expect("the hub noticed that the worker is gone");
        let Served::Failed(message) = served else {
            panic!("the hub stopped without failing");
        };
        assert_eq!(message, WORKER_GONE);
    }

    /// However the engine's tasks end, nothing is synced any more.
    #[tokio::test(flavor = "current_thread")]
    async fn an_engine_gone_without_a_word_fails_the_hub() {
        let dir = tempfile::tempdir().unwrap();
        // No step is waiting: only the closed channel wakes the loop.
        let (_boot_dart, boot) = rinf::signal_channel();
        let (_lifecycle_dart, lifecycle) = rinf::signal_channel();
        let ins = LoopIntents { boot, lifecycle };
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);

        let mut hub = reopen(dir.path()).await;
        let (silent, failed) = oneshot::channel();
        hub.failed = failed;
        drop(silent);

        let served = tokio::time::timeout(
            Duration::from_secs(10),
            serve(
                hub,
                &ins,
                &PageIntents::receivers(),
                0,
                &mut Recovery::default(),
                &mut stop,
            ),
        )
        .await
        .expect("the hub noticed that the engine is gone");
        let Served::Failed(message) = served else {
            panic!("the hub stopped without failing");
        };
        assert_eq!(message, ENGINE_GONE);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_failed_core_fails_the_hub_and_a_reboot_opens_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let ins = LoopIntents::receivers();
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);

        // The core reports a panic on its engine, as its watcher would.
        let mut hub = reopen(dir.path()).await;
        let (failing, failed) = oneshot::channel();
        hub.failed = failed;
        failing
            .send("the sync engine panicked: engine blew up".to_owned())
            .unwrap();

        let served = tokio::time::timeout(
            Duration::from_secs(10),
            serve(
                hub,
                &ins,
                &PageIntents::receivers(),
                0,
                &mut Recovery::default(),
                &mut stop,
            ),
        )
        .await
        .expect("the hub noticed the core's failure");
        let Served::Failed(message) = served else {
            panic!("the hub stopped without failing");
        };
        assert_eq!(message, "the sync engine panicked: engine blew up");

        // Closed as after any panic: the core opens again at once, and a
        // core that never fails serves until stopped.
        let hub = reopen(dir.path()).await;
        assert!(matches!(
            serve(
                hub,
                &ins,
                &PageIntents::receivers(),
                0,
                &mut Recovery::default(),
                &mut stopped()
            )
            .await,
            Served::Stopped
        ));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panic_while_opening_closes_the_half_open_core() {
        let dir = tempfile::tempdir().unwrap();
        boot::tests::PANIC_WHILE_OPENING.with(|asked| asked.set(true));
        let caught = catching(boot::open(boot_in(dir.path()), |_| {})).await;
        assert_eq!(caught.err().unwrap(), "injected panic while opening");
        // The core, its engine and its worker were closed before the
        // slot was released: the data dir is not "in use".
        reopen(dir.path()).await.close();
    }

    /// Dart, as the whole hub sees it: what it sends, and what it is told.
    struct Dart {
        boot: SignalSender<DartSignalPack<Boot>>,
        lifecycle: SignalSender<DartSignalPack<LifecycleIntent>>,
        settings: SignalSender<DartSignalPack<SettingsIntent>>,
        told: UnboundedReceiver<Out>,
        /// `None` once the hub was stopped.
        stop: Option<oneshot::Sender<()>>,
    }

    /// The hub over channels of its own, for the test to run, and its Dart.
    fn whole_hub() -> (Dart, impl Future<Output = ()> + Send + 'static) {
        let (boot, boot_in) = rinf::signal_channel();
        let (lifecycle, lifecycle_in) = rinf::signal_channel();
        let (settings, settings_in) = rinf::signal_channel();
        let (telling, told) = unbounded_channel();
        let (stop, stopped) = oneshot::channel();
        let ins = LoopIntents {
            boot: boot_in,
            lifecycle: lifecycle_in,
        };
        let pages = PageIntents {
            settings: settings_in,
            approvals: unused(),
            crop: unused(),
            link: unused(),
            notifications: unused(),
            pairing: unused(),
            search: unused(),
            server_addresses: unused(),
            session: unused(),
            session_info: unused(),
            sessions: unused(),
            storage: unused(),
            usage: unused(),
            usage_limits: unused(),
            workdir: unused(),
            worktrees: unused(),
        };
        let emit = move |out| {
            // The test may have seen enough.
            let _ = telling.send(out);
        };
        let dart = Dart {
            boot,
            lifecycle,
            settings,
            told,
            stop: Some(stop),
        };
        (dart, boot_and_serve(ins, pages, emit, stopped))
    }

    /// The channel of a page the test never opens.
    fn unused<I>() -> SignalReceiver<DartSignalPack<I>> {
        rinf::signal_channel().1
    }

    fn pack<I>(message: I) -> DartSignalPack<I> {
        DartSignalPack {
            message,
            binary: Vec::new(),
        }
    }

    impl Dart {
        fn boots(&self, dir: &Path) {
            self.boot.send(pack(boot_in(dir)));
        }

        /// A report the loop steps on, and nothing else: it says what the
        /// loop knew already, once it knows that the service runs.
        fn reports_the_service(&self) {
            let running = LifecycleIntent::BackgroundService { running: true };
            self.lifecycle.send(pack(running));
        }

        /// What the hub tells next.
        async fn hears(&mut self) -> Out {
            tokio::time::timeout(Duration::from_secs(10), self.told.recv())
                .await
                .expect("the hub answered")
                .expect("the hub runs")
        }

        /// The next two things the hub tells, which may come in either
        /// order: the worker's thread tells of an open core, the hub's task
        /// takes the "stopped" notification down.
        async fn hears_of_the_boot(&mut self) {
            let told = [self.hears().await, self.hears().await];
            assert!(
                told.iter().any(|out| matches!(out, Out::Booted(_))),
                "{told:?}"
            );
            assert!(told.contains(&restarted()), "{told:?}");
        }

        /// The Settings page, opened having seen `epoch`, is answered: the
        /// hub serves.
        async fn is_served(&mut self, epoch: u32) {
            let open = SettingsIntent::Open { epoch, visit: 1 };
            self.settings.send(pack(open));
            let told = self.hears().await;
            assert!(matches!(told, Out::Settings(_)), "{told:?}");
        }

        fn stops_the_hub(&mut self) {
            self.stop.take().unwrap().send(()).expect("the hub runs");
        }
    }

    /// `hub` returns, its stop fired, with the core over `dir` closed: the
    /// data dir opens again.
    async fn returns_closed(hub: impl Future<Output = ()>, dir: &Path) {
        tokio::time::timeout(Duration::from_secs(10), hub)
            .await
            .expect("the hub returned");
        reopen(dir).await.close();
    }

    fn hub_failed(panic: &str, epoch: u32) -> Out {
        Out::HubFailed(HubFailed {
            message: format!("Skywave stopped after an internal error: {panic}"),
            epoch,
        })
    }

    fn restarted() -> Out {
        Out::Alert(alert(alerts::restarted()))
    }

    /// What tells Dart that the hub gave up off screen.
    fn gave_up() -> [Out; 2] {
        [
            Out::BackgroundService(BackgroundServiceShown { run: false }),
            Out::Alert(alert(alerts::stopped())),
        ]
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_failure_on_screen_is_told_and_the_next_boot_serves_again() {
        let dir = tempfile::tempdir().unwrap();
        let (mut dart, hub) = whole_hub();
        let hub = tokio::spawn(hub);
        dart.boots(dir.path());
        dart.hears_of_the_boot().await;
        dart.is_served(0).await;

        panic_at_step(1);
        dart.reports_the_service();
        assert_eq!(dart.hears().await, hub_failed("injected panic", 1));

        dart.boots(dir.path());
        dart.hears_of_the_boot().await;
        dart.is_served(1).await;

        dart.stops_the_hub();
        returns_closed(async { hub.await.unwrap() }, dir.path()).await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panic_while_booting_is_told_and_the_next_boot_is_tried() {
        let dir = tempfile::tempdir().unwrap();
        let (mut dart, hub) = whole_hub();
        let hub = tokio::spawn(hub);
        boot::tests::PANIC_WHILE_OPENING.with(|asked| asked.set(true));
        dart.boots(dir.path());
        assert_eq!(
            dart.hears().await,
            hub_failed("injected panic while opening", 1)
        );

        dart.boots(dir.path());
        dart.hears_of_the_boot().await;
        dart.is_served(1).await;

        dart.stops_the_hub();
        returns_closed(async { hub.await.unwrap() }, dir.path()).await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_failed_open_is_told_and_the_next_boot_is_tried() {
        let dir = tempfile::tempdir().unwrap();
        // The data dir's place is taken by a file.
        let taken = dir.path().join(boot::DATA_DIR);
        std::fs::write(&taken, b"").unwrap();
        let (mut dart, hub) = whole_hub();
        let hub = tokio::spawn(hub);
        dart.boots(dir.path());
        let told = dart.hears().await;
        assert!(matches!(told, Out::BootFailed(_)), "{told:?}");

        std::fs::remove_file(&taken).unwrap();
        dart.boots(dir.path());
        dart.hears_of_the_boot().await;
        // No failure of the hub: the epoch is still the first.
        dart.is_served(0).await;

        dart.stops_the_hub();
        returns_closed(async { hub.await.unwrap() }, dir.path()).await;
    }

    /// Dart sends the app off screen under the service, and the hub's loop
    /// fails once it knows.
    fn fails_off_screen(dart: &Dart) {
        panic_at_step(3);
        dart.reports_the_service();
        dart.lifecycle.send(pack(LifecycleIntent::Backgrounded));
        dart.reports_the_service();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_second_failure_off_screen_stops_the_service_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let (mut dart, hub) = whole_hub();
        let hub = tokio::spawn(hub);
        dart.boots(dir.path());
        dart.hears_of_the_boot().await;

        fails_off_screen(&dart);
        assert_eq!(dart.hears().await, hub_failed("injected panic", 1));
        // Dart sent no `Boot`.
        let told = dart.hears().await;
        assert!(matches!(told, Out::Booted(_)), "{told:?}");

        panic_at_step(1);
        dart.reports_the_service();
        assert_eq!(dart.hears().await, hub_failed("injected panic", 2));
        assert_eq!([dart.hears().await, dart.hears().await], gave_up());

        // The user opens the app and restarts it.
        dart.boots(dir.path());
        dart.hears_of_the_boot().await;
        dart.is_served(2).await;

        dart.stops_the_hub();
        returns_closed(async { hub.await.unwrap() }, dir.path()).await;
    }

    /// What `recover` tells Dart when it restarts the hub over `dir` and
    /// cannot.
    async fn a_restart_that_fails(dir: &Path) -> Vec<Out> {
        let mut recovery = booted_once(dir);
        recovery.holders = away(true);
        let (telling, mut told) = unbounded_channel();
        let emit = move |out| telling.send(out).unwrap();
        assert!(recover(&mut recovery, &emit).await.is_none());
        std::iter::from_fn(|| told.try_recv().ok()).collect()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_restart_that_cannot_open_the_core_gives_up() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(boot::DATA_DIR), b"").unwrap();
        let mut told = a_restart_that_fails(dir.path()).await;
        let first = told.remove(0);
        assert!(matches!(first, Out::BootFailed(_)), "{first:?}");
        assert_eq!(told, gave_up());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_restart_that_panics_gives_up() {
        let dir = tempfile::tempdir().unwrap();
        boot::tests::PANIC_WHILE_OPENING.with(|asked| asked.set(true));
        assert_eq!(a_restart_that_fails(dir.path()).await, gave_up());
        reopen(dir.path()).await.close();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_stop_before_any_boot_ends_the_hub() {
        let dir = tempfile::tempdir().unwrap();
        let (mut dart, hub) = whole_hub();
        dart.stops_the_hub();
        returns_closed(hub, dir.path()).await;
    }

    /// The open is not cut short: the core it opens is closed again.
    #[tokio::test(flavor = "current_thread")]
    async fn a_stop_while_the_core_opens_closes_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut dart, hub) = whole_hub();
        let mut hub = pin!(hub);
        dart.boots(dir.path());
        tokio::select! {
            biased;
            () = &mut hub => panic!("the hub ended by itself"),
            // Polled only once the hub, having taken the `Boot`, waits for
            // the core to open.
            () = std::future::ready(()) => {}
        }
        dart.stops_the_hub();
        returns_closed(hub, dir.path()).await;
        dart.hears_of_the_boot().await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_stop_after_a_failure_ends_the_hub() {
        let dir = tempfile::tempdir().unwrap();
        let (mut dart, hub) = whole_hub();
        let hub = tokio::spawn(hub);
        dart.boots(dir.path());
        dart.hears_of_the_boot().await;
        panic_at_step(1);
        dart.reports_the_service();
        assert_eq!(dart.hears().await, hub_failed("injected panic", 1));

        dart.stops_the_hub();
        returns_closed(async { hub.await.unwrap() }, dir.path()).await;
    }

    /// The hub's own restart is not cut short either.
    #[tokio::test(flavor = "current_thread")]
    async fn a_stop_while_the_hub_restarts_itself_closes_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let (mut dart, hub) = whole_hub();
        let hub = tokio::spawn(hub);
        dart.boots(dir.path());
        dart.hears_of_the_boot().await;
        fails_off_screen(&dart);
        // Told in the step that goes on to open the core, so the hub waits
        // for that now.
        assert_eq!(dart.hears().await, hub_failed("injected panic", 1));

        dart.stops_the_hub();
        returns_closed(async { hub.await.unwrap() }, dir.path()).await;
        let told = dart.hears().await;
        assert!(matches!(told, Out::Booted(_)), "{told:?}");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_page_intent_reaches_the_worker_from_an_open_of_the_epoch_on() {
        let (_workdir_dart, workdir) = rinf::signal_channel();
        let (dart, worktrees) = rinf::signal_channel();
        // Silent, and they hold up no other page's.
        let (_approvals_dart, approvals) = rinf::signal_channel();
        let (_crop_dart, crop) = rinf::signal_channel();
        let (_link_dart, link) = rinf::signal_channel();
        let (_notifications_dart, notifications) = rinf::signal_channel();
        let (_pairing_dart, pairing) = rinf::signal_channel();
        let (_search_dart, search) = rinf::signal_channel();
        let (_server_addresses_dart, server_addresses) = rinf::signal_channel();
        let (_session_dart, session) = rinf::signal_channel();
        let (_session_info_dart, session_info) = rinf::signal_channel();
        let (_sessions_dart, sessions) = rinf::signal_channel();
        let (_settings_dart, settings) = rinf::signal_channel();
        let (_storage_dart, storage) = rinf::signal_channel();
        let (_usage_dart, usage) = rinf::signal_channel();
        let (_usage_limits_dart, usage_limits) = rinf::signal_channel();
        let open = WorktreesIntent::Open { epoch: 1, visit: 2 };
        for message in [
            WorktreesIntent::Open { epoch: 0, visit: 1 },
            WorktreesIntent::Refresh,
            open.clone(),
            WorktreesIntent::Refresh,
        ] {
            dart.send(DartSignalPack {
                message,
                binary: Vec::new(),
            });
        }
        let pages = PageIntents {
            approvals,
            crop,
            link,
            notifications,
            pairing,
            search,
            server_addresses,
            session,
            session_info,
            sessions,
            settings,
            storage,
            usage,
            usage_limits,
            workdir,
            worktrees,
        };
        let (queue, mut requests) = unbounded_channel();
        tokio::select! {
            biased;
            never = pages.forward(1, queue) => match never {},
            // Polled only once the forward waits for more.
            () = std::future::ready(()) => {}
        }
        for expected in [open, WorktreesIntent::Refresh] {
            let request = requests.try_recv().unwrap();
            assert!(
                matches!(&request, Request::Worktrees(intent) if *intent == expected),
                "{request:?}"
            );
        }
        assert!(requests.try_recv().is_err());
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn the_worker_hears_of_every_minute() {
        let (queue, mut requests) = unbounded_channel();
        let start = TokioInstant::now();
        for minute in 1..=2 {
            tokio::select! {
                never = tick(queue.clone()) => match never {},
                request = requests.recv() => {
                    assert!(matches!(request, Some(Request::Tick)), "{request:?}");
                }
            }
            assert_eq!(start.elapsed(), AGES_TICK * minute);
        }
    }

    /// Pairs the core in `dir` with the server at `address`, with
    /// certificates a connection can be made with.
    #[cfg(target_os = "linux")]
    async fn pair(dir: &Path, address: std::net::SocketAddr) {
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::default()
            .self_signed(&key)
            .unwrap();
        let credentials = skywave_replica::PairedCredentials {
            device_id: skywave_proto::DeviceId::new(),
            device_key_pem: key.serialize_pem(),
            device_cert_pem: cert.pem(),
            ca_cert_pem: cert.pem(),
        };
        let hub = reopen(dir).await;
        hub.core
            .seam()
            .pairing_succeeded(&address.to_string().parse().unwrap(), credentials)
            .unwrap();
        hub.close();
    }

    /// On a phone: leaving the app closes its connection, and coming back
    /// opens one. The server here never answers, so a connection ends only
    /// when the app ends it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "current_thread")]
    async fn leaving_the_app_drops_the_link_and_coming_back_connects_again() {
        use tokio::io::AsyncReadExt;
        const SOON: Duration = Duration::from_secs(10);

        let dir = tempfile::tempdir().unwrap();
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        pair(dir.path(), server.local_addr().unwrap()).await;

        let (_boot_dart, boot) = rinf::signal_channel();
        let (app, lifecycle) = rinf::signal_channel();
        let ins = LoopIntents { boot, lifecycle };
        let (stopping, stopped) = oneshot::channel();
        let mut stop = Stop::new(stopped);
        let pages = PageIntents::receivers();
        let mut recovery = booted_once(dir.path());
        recovery.holders = Awake::new(Target::Mobile);
        let hub = reopen(dir.path()).await;

        let user = async {
            let connected = async || {
                let accepted = tokio::time::timeout(SOON, server.accept()).await;
                accepted.expect("the app connects").unwrap().0
            };
            let mut link = connected().await;
            app.send(pack(LifecycleIntent::Backgrounded));
            let closed = async {
                let mut sent = Vec::new();
                // A reset is as closed as an end.
                let _ = link.read_to_end(&mut sent).await;
            };
            tokio::time::timeout(SOON, closed)
                .await
                .expect("the app let go of its connection");

            app.send(pack(LifecycleIntent::Foregrounded));
            connected().await;
            stopping.send(()).unwrap();
        };
        let (served, ()) =
            tokio::join!(serve(hub, &ins, &pages, 0, &mut recovery, &mut stop), user);
        assert!(matches!(served, Served::Stopped));
    }

    /// Each report reaches its holder; what that calls is `Awake`'s.
    #[test]
    fn a_lifecycle_report_moves_its_holder() {
        let mut awake = Awake::new(Target::Mobile);
        assert_eq!(
            lifecycle_calls(&mut awake, LifecycleIntent::Backgrounded),
            [Call::Suspend]
        );
        assert!(!awake.holds(Holder::Visible));
        assert_eq!(
            lifecycle_calls(
                &mut awake,
                LifecycleIntent::BackgroundService { running: true }
            ),
            [Call::Resume, Call::RetryNow]
        );
        assert!(awake.holds(Holder::Service));
        assert_eq!(
            lifecycle_calls(&mut awake, LifecycleIntent::Foregrounded),
            [Call::RetryNow]
        );
        assert!(awake.holds(Holder::Visible));
    }

    #[test]
    fn each_failure_counts_a_new_epoch_and_says_what_stopped() {
        let mut failures = Failures::default();
        let first = failures.failed("first".into());
        assert_eq!(first.epoch, 1);
        assert_eq!(
            first.message,
            "Skywave stopped after an internal error: first"
        );
        assert_eq!(failures.failed("second".into()).epoch, 2);
        assert_eq!(failures.epoch, 2);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_stop_stays_fired() {
        let (stopping, stopped) = oneshot::channel();
        let mut stop = Stop::new(stopped);
        stopping.send(()).unwrap();
        stop.fired().await;
        // Polling the receiver again would panic: a boot after a panic
        // during the stop must still see it.
        stop.fired().await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panic_with_a_formatted_message_keeps_it() {
        let caught = catching(async { panic!("index {} out of range", 3) }).await;
        assert_eq!(caught.err().unwrap(), "index 3 out of range");
        assert_eq!(catching(async { 7 }).await.unwrap(), 7);
    }
}

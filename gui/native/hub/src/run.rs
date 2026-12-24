//! The hub task: boots the core on `Boot`, then runs one `select!` loop
//! that owns the core, the [`Head`], the dispatcher's results and the
//! Dart receivers, until `main` tells it to stop. One task, so everything
//! it owns changes one step at a time, without locks. It decides nothing:
//! each arm hands its input to the head, or the app's moves to [`Awake`],
//! and carries out what comes back.
//!
//! The pages that left the head run beside it, on the `worker` thread; the
//! loop only tells that thread what the lifecycle decided.
//!
//! A panic in the task (an index out of range, an overflow: clippy denies
//! only the explicit kinds), in opening the core, on the dispatch thread, on
//! the worker's, in the sync engine or on the delivery thread is caught
//! where it happens: the core is closed, Dart gets `HubFailed`,
//! and the task waits for the next `Boot` to open the core again with a
//! fresh head. Intents Dart sent before it saw `HubFailed` never reach that
//! head ([`Gate`]). Off screen with the background service holding the
//! link, nobody would see the Restart page, so the hub reopens the core
//! itself, once ([`Recovery`]).

use std::convert::Infallible;
use std::future::{Future, pending, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use rinf::{DartSignal, DartSignalPack, RustSignal, SignalReceiver};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;
use tokio::time::sleep;

use crate::boot::{self, Running};
use crate::dispatcher::Report;
use crate::head::{Head, Out};
use crate::lifecycle::{Awake, Call, Holder, Moved};
use crate::panics::panic_message;
use crate::signals::{
    AlertShown, ApprovalsIntent, Boot, Booted, CropIntent, GuiIntent, HubFailed, LifecycleIntent,
    LinkIntent, NotificationsIntent, NotifyKind, PairingIntent, PlatformEffect, ScreenUpdate,
    ScreenView, SearchIntent, ServerAddressesIntent, SessionInfoIntent, SessionIntent,
    SessionsIntent, SettingsIntent, StorageIntent, UsageIntent, UsageLimitsIntent, WorkdirIntent,
    WorktreesIntent,
};
use crate::worker::Request;
use crate::worker::forward::forward;

/// How often "N min ago" on a page is brought up to date.
const AGES_TICK: Duration = Duration::from_secs(60);

/// Waits for `Boot` and opens the core, answering `Booted`, or
/// `BootFailed` and waiting for the next `Boot`; then runs the loop. After
/// a panic, answers `HubFailed`, then reopens the core itself or waits for
/// `Boot` again, as [`Recovery`] says. Returns once `stop` fires (or its
/// sender goes), with the core closed.
pub async fn boot_then_run(stop: oneshot::Receiver<()>) {
    let mut stop = Stop::new(stop);
    // rinf keeps one receiver per signal type: these, handed on to the
    // loop, are the only ones. Intents sent before the loop are queued.
    let ins = LoopIntents::receivers();
    let pages = PageIntents::receivers();
    let mut gate = Gate::default();
    let mut recovery = Recovery::default();
    // A core the hub reopened itself after a failure.
    let mut reopened = None;
    loop {
        let hub = match reopened.take() {
            Some(hub) => hub,
            None => match catching(open_on_boot(&ins.boot, &mut stop)).await {
                Ok(None) => return,
                Ok(Some((hub, booted))) => {
                    recovery.boot = Some(booted);
                    hub
                }
                Err(message) => {
                    tracing::error!("hub panicked while booting: {message}");
                    gate.failed(message).send_signal_to_dart();
                    continue;
                }
            },
        };
        match serve(hub, &ins, &pages, &mut gate, &mut recovery, &mut stop).await {
            Served::Stopped => return,
            Served::Failed(message) => gate.failed(message).send_signal_to_dart(),
        }
        reopened = recover(&mut recovery).await;
    }
}

/// The Dart channels the loop takes itself, one field each.
struct LoopIntents {
    boot: SignalReceiver<DartSignalPack<Boot>>,
    intents: SignalReceiver<DartSignalPack<GuiIntent>>,
    lifecycle: SignalReceiver<DartSignalPack<LifecycleIntent>>,
}

impl LoopIntents {
    fn receivers() -> LoopIntents {
        LoopIntents {
            boot: Boot::get_dart_signal_receiver(),
            intents: GuiIntent::get_dart_signal_receiver(),
            lifecycle: LifecycleIntent::get_dart_signal_receiver(),
        }
    }
}

/// The Dart channels of the pages that left the head, one field each.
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
    /// The holders after the running head's last step, and the ones the
    /// next head starts with.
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
    /// The running head's holders after a whole step: on screen, the next
    /// failure may restart again.
    fn stepped(&mut self, holders: Awake) {
        if holders.holds(Holder::Visible) {
            self.restarted = false;
        }
        self.holders = holders;
    }

    /// The hub failed. A restarted head starts with the holders the failed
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
async fn recover(recovery: &mut Recovery) -> Option<Running> {
    let boot = match recovery.failed() {
        Recover::Wait => return None,
        Recover::GiveUp => {
            give_up();
            return None;
        }
        Recover::Restart(boot) => boot,
    };
    tracing::warn!("hub failed off screen while the service holds the link: reopening the core");
    match catching(boot::open(boot)).await {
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
            failed.send_signal_to_dart();
            give_up();
            None
        }
        Err(message) => {
            tracing::error!("hub panicked while restarting: {message}");
            give_up();
            None
        }
    }
}

/// The notification saying the hub stopped off screen: negative, apart from
/// every session's (`NotificationId` is positive), and not -1, the background
/// service's (`StayConnectedService.NOTIFICATION_ID`).
const STOPPED: i32 = -2;

/// Stops the background service, whose notification would claim a link
/// that is gone, and says the hub stopped. The Restart page waits for the
/// user; a successful boot takes the notification down.
fn give_up() {
    tracing::error!("hub failed off screen again: stopping the background service");
    PlatformEffect::BackgroundService { run: false }.send_signal_to_dart();
    AlertShown::Post {
        id: STOPPED,
        title: "Skywave stopped".to_owned(),
        body: "An internal error stopped it in the background. Open it to restart.".to_owned(),
        session_id: None,
        kind: NotifyKind::Stopped,
    }
    .send_signal_to_dart();
}

/// Which intents reach the head. Dart sends intents and `Boot` on separate
/// channels, so only the intents themselves can say which head they were
/// for: after `HubFailed`, Dart answers with `HubFailedSeen` of its epoch,
/// and every intent queued before that marker is dropped.
#[derive(Debug, Default)]
struct Gate {
    /// Failures so far in this process; the last one's is the epoch.
    epoch: u32,
    /// The last failure's marker has not arrived yet.
    closed: bool,
}

impl Gate {
    /// The hub failed with `message`: what Dart is told, under a new epoch,
    /// and intents are dropped until Dart answers it.
    fn failed(&mut self, message: String) -> HubFailed {
        self.epoch = self.epoch.wrapping_add(1);
        self.closed = true;
        HubFailed {
            message,
            epoch: self.epoch,
        }
    }

    /// Whether `intent` goes to the head. A marker never does; the last
    /// failure's opens the gate (an older one, overtaken by a second
    /// failure, does not).
    fn admit(&mut self, intent: &GuiIntent) -> bool {
        match intent {
            GuiIntent::HubFailedSeen { epoch } => {
                if *epoch == self.epoch {
                    self.closed = false;
                }
                false
            }
            _ => !self.closed,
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
    stop: &mut Stop,
) -> Option<(Running, Boot)> {
    loop {
        tokio::select! {
            () = stop.fired() => return None,
            pack = boot.recv() => {
                let asked = pack?.message;
                // Reopened later as it was opened now, not reset again.
                let again = Boot { reset_replica: false, ..asked.clone() };
                match boot::open(asked).await {
                    Ok(running) => {
                        booted(&running);
                        // Up if the hub gave up off screen; the user has
                        // restarted it now.
                        AlertShown::Dismiss { id: STOPPED }.send_signal_to_dart();
                        return Some((running, again));
                    }
                    Err(failed) => {
                        tracing::warn!(unreadable = failed.unreadable, "boot failed: {}", failed.message);
                        failed.send_signal_to_dart();
                    }
                }
            }
        }
    }
}

/// Tells Dart that the core is open, and the worker that Dart was told.
fn booted(hub: &Running) {
    Booted.send_signal_to_dart();
    hub.worker.send(Request::Booted);
}

/// How serving an open core ended.
enum Served {
    Stopped,
    /// With the panic's message.
    Failed(String),
}

/// Runs the loop over `hub` until `stop` fires, then closes the core. A
/// panic, in the loop, on the dispatch thread, on the worker's or on the
/// threads beside the core, ends the loop where it
/// happens, and the core is closed all the same: actions dispatched before
/// it are applied (on the dispatch thread, those before the one that
/// panicked), but a worker that panicked makes no last draft save or read
/// mark. Closing releases the core's slot and data dir, so the next `Boot`
/// opens it again.
async fn serve(
    mut hub: Running,
    ins: &LoopIntents,
    pages: &PageIntents,
    gate: &mut Gate,
    recovery: &mut Recovery,
    stop: &mut Stop,
) -> Served {
    // Their clones of the worker's queue go with them, which `close` waits
    // for.
    let forwarding = pages.forward(gate.epoch, hub.worker.queue());
    let ticking = tick(hub.worker.queue());
    let ran = catching(async {
        tokio::select! {
            ran = run(&mut hub, ins, gate, recovery, stop) => ran,
            never = forwarding => match never {},
            never = ticking => match never {},
        }
    })
    .await;
    hub.close();
    match ran {
        Ok(Ok(())) => Served::Stopped,
        Ok(Err(message)) => {
            tracing::error!("hub's dispatch thread, worker or core failed: {message}");
            Served::Failed(message)
        }
        Err(message) => {
            tracing::error!("hub panicked: {message}");
            Served::Failed(message)
        }
    }
}

/// The loop. `Err`: the dispatch thread, the worker or the core's own
/// threads failed, with this message.
async fn run(
    hub: &mut Running,
    ins: &LoopIntents,
    gate: &mut Gate,
    recovery: &mut Recovery,
    stop: &mut Stop,
) -> Result<(), String> {
    let mut head = Head::default();
    // A restarted hub starts with the holders the failed one had.
    let mut awake = recovery.holders;
    recovery.stepped(awake);
    // The worker starts on screen; a restarted hub may start away.
    let mut on_screen = true;
    tell_worker(hub, &mut on_screen, &awake);
    let mut shown = None;
    loop {
        let outs = tokio::select! {
            () = stop.fired() => break,
            // Dart lost its state (a retry racing the answer): the core is
            // open already, so it is not opened again.
            Some(_) = ins.boot.recv() => {
                booted(hub);
                continue;
            }
            Some(pack) = ins.lifecycle.recv() => {
                let calls = lifecycle_calls(&mut awake, pack.message);
                make_calls(calls, hub);
                Vec::new()
            }
            Some(pack) = ins.intents.recv() => {
                if !gate.admit(&pack.message) {
                    tracing::debug!(
                        intent = ?pack.message,
                        "intent for a failed hub dropped"
                    );
                    continue;
                }
                head.on_intent(pack.message)
            }
            Some(mut view) = hub.views.recv() => {
                // Snapshots are whole: only the newest waiting one matters.
                while let Ok(newer) = hub.views.try_recv() {
                    view = newer;
                }
                // The link page and the list show what the head's own
                // actions change.
                hub.worker.send(Request::ReplicaChanged);
                head.on_view(view)
            }
            // The channel closes only when the dispatch thread ends, which
            // while the hub runs means it panicked: then no action is
            // applied any more, so the hub fails rather than carry on.
            report = hub.results.recv() => match report {
                Some(Report::Done(done)) => head.on_dispatched(done),
                Some(Report::Panicked { message, .. }) => return Err(message),
                None => return Err("the dispatch thread ended".to_owned()),
            },
            // The core's engine or delivery thread panicked: sync or
            // snapshots may have stopped for good. Closed only with the
            // core, so this branch then just goes quiet.
            Ok(message) = &mut hub.failed => return Err(message),
            // The worker panicked: no page of its answers any more. Its
            // thread ends otherwise only once the loop has.
            Ok(message) = &mut hub.worker_failed => return Err(message),
        };
        #[cfg(test)]
        tests::panic_if_asked();
        perform(outs, hub, &mut shown);
        recovery.stepped(awake);
        tell_worker(hub, &mut on_screen, &awake);
    }
    // The one way out of the loop: closing stops the worker, which saves the
    // unsaved draft and marks what was seen read, then applies everything
    // queued before shutdown.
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

/// Carries out a head step's outputs in order: signals to Dart, actions to
/// the dispatcher.
fn perform(outs: Vec<Out>, hub: &Running, shown: &mut Option<&'static str>) {
    for out in outs {
        match out {
            Out::Screen(update) => {
                let kind = screen_kind(&update);
                if *shown != Some(kind) {
                    tracing::info!(screen = kind, "screen update");
                    *shown = Some(kind);
                }
                update.send_signal_to_dart();
            }
            Out::Dispatch(tag, action) => {
                tracing::debug!(tag, ?action, "dispatch");
                hub.dispatcher.send(tag, action);
            }
        }
    }
}

fn screen_kind(update: &ScreenUpdate) -> &'static str {
    match update.screen {
        ScreenView::Unpaired => "unpaired",
        ScreenView::SessionList => "session list",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;

    use skywave_replica::Action;
    use tokio::sync::mpsc::unbounded_channel;
    use tokio::time::Instant as TokioInstant;

    use super::*;
    use crate::dispatcher::Dispatcher;
    use crate::lifecycle::{Moved, Target};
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
                "the next head starts on screen"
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
            "the restarted head starts away"
        );

        // The restarted head fails again, before or after a step off screen.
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

    /// The whole path: a head off screen under the service panics, and the
    /// hub reopens the core without a `Boot`, its head starting away.
    #[tokio::test(flavor = "current_thread")]
    async fn a_hub_failing_off_screen_under_the_service_reopens_the_core_itself() {
        let dir = tempfile::tempdir().unwrap();
        let ins = LoopIntents::receivers();
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);
        let pages = PageIntents::receivers();
        let mut recovery = booted_once(dir.path());
        recovery.holders = away(true);

        let mut gate = Gate::default();
        let hub = reopen(dir.path()).await;
        PANIC_NEXT_STEP.with(|asked| asked.set(true));
        let served = serve(hub, &ins, &pages, &mut gate, &mut recovery, &mut stop).await;
        assert!(matches!(served, Served::Failed(_)));

        let hub = tokio::time::timeout(Duration::from_secs(10), recover(&mut recovery))
            .await
            .expect("the last core released its slot")
            .expect("the core reopened");
        assert_eq!(recovery.holders, away(true));
        let mut stop = stopped();
        let served = serve(hub, &ins, &pages, &mut gate, &mut recovery, &mut stop).await;
        assert!(matches!(served, Served::Stopped));
    }

    thread_local! {
        /// Makes the hub's next step panic, after the head has taken its
        /// input: the test's own thread, as a current-thread runtime runs
        /// the loop on it.
        static PANIC_NEXT_STEP: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn panic_if_asked() {
        if PANIC_NEXT_STEP.with(|asked| asked.replace(false)) {
            panic!("injected panic");
        }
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
        tokio::time::timeout(Duration::from_secs(10), boot::open(boot_in(dir)))
            .await
            .expect("the last core released its slot")
            .unwrap()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panicking_step_fails_the_hub_and_a_reboot_opens_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let ins = LoopIntents::receivers();
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);

        // The core's first snapshot is the step that panics.
        let hub = reopen(dir.path()).await;
        PANIC_NEXT_STEP.with(|asked| asked.set(true));
        let mut gate = Gate::default();
        let Served::Failed(message) = serve(
            hub,
            &ins,
            &PageIntents::receivers(),
            &mut gate,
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
                &mut gate,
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
    async fn a_panicking_dispatch_fails_the_hub_and_a_reboot_opens_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let ins = LoopIntents::receivers();
        let (_running, never) = oneshot::channel();
        let mut stop = Stop::new(never);

        // The dispatch thread's next action panics.
        let mut hub = reopen(dir.path()).await;
        let (reports_tx, reports) = tokio::sync::mpsc::unbounded_channel();
        let panicking = Dispatcher::start_with(reports_tx, |_| panic!("dispatch blew up")).unwrap();
        std::mem::replace(&mut hub.dispatcher, panicking).stop();
        hub.results = reports;
        hub.dispatcher.send(1, Action::RetryNow);

        let served = tokio::time::timeout(
            Duration::from_secs(10),
            serve(
                hub,
                &ins,
                &PageIntents::receivers(),
                &mut Gate::default(),
                &mut Recovery::default(),
                &mut stop,
            ),
        )
        .await
        .expect("the hub noticed the dispatch thread's panic");
        let Served::Failed(message) = served else {
            panic!("the hub stopped without failing");
        };
        assert_eq!(message, "dispatch blew up");

        // Closed as after any panic: the core opens again at once.
        let hub = reopen(dir.path()).await;
        assert!(matches!(
            serve(
                hub,
                &ins,
                &PageIntents::receivers(),
                &mut Gate::default(),
                &mut Recovery::default(),
                &mut stopped()
            )
            .await,
            Served::Stopped
        ));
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
                &mut Gate::default(),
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
                &mut Gate::default(),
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
                &mut Gate::default(),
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
        let caught = catching(boot::open(boot_in(dir.path()))).await;
        assert_eq!(caught.err().unwrap(), "injected panic while opening");
        // The core, its dispatcher and its engine were closed before the
        // slot was released: the data dir is not "in use".
        reopen(dir.path()).await.close();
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

    fn back() -> GuiIntent {
        GuiIntent::Act {
            action: crate::signals::ActionIntent::Back,
        }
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
    fn intents_sent_before_dart_saw_the_failure_are_dropped() {
        let mut gate = Gate::default();
        // Before any failure everything goes through, markers excepted.
        assert!(gate.admit(&GuiIntent::AppReady));
        assert!(!gate.admit(&GuiIntent::HubFailedSeen { epoch: 0 }));

        assert_eq!(gate.failed("first".into()).epoch, 1);
        assert!(!gate.admit(&back()));
        // A second failure before Dart answered the first: the first's
        // marker does not open the gate.
        assert_eq!(gate.failed("second".into()).epoch, 2);
        assert!(!gate.admit(&GuiIntent::HubFailedSeen { epoch: 1 }));
        assert!(!gate.admit(&back()));
        // The last one's does, and what follows it is for the new head.
        assert!(!gate.admit(&GuiIntent::HubFailedSeen { epoch: 2 }));
        assert!(gate.admit(&GuiIntent::AppReady));
        assert!(gate.admit(&back()));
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

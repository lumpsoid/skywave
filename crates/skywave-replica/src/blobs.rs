//! The blob downloader (architecture.md "Client core", D6): fetches blob content into the
//! core's data directory, apart from event sync.
//!
//! What to do is decided by the pure rules of [`crate::engine::downloads`]:
//! which blob is next ([`Queue`]) and what a failed try means ([`Tries`]).
//! The code here carries them out on the files and the network. It never
//! touches the replica: it asks the replica's owner
//! ([`SyncInbox`](crate::SyncInbox)) for what it must know or write
//! ([`BlobAsk`]), and waits for the answer.
//!
//! **What gets downloaded.** [`BlobQueue`] holds the blobs waiting for a
//! download. A blob the user asks for (`Action::DownloadBlob`) goes to the
//! front. With [`BlobPolicy::Eager`], every blob a pulled batch registers
//! goes to the back, as does every blob neither available nor failed when
//! the policy switches to `Eager` (on startup too); switching back to `OnDemand` drops the waiting
//! blobs nobody asked for, and stops those a worker holds: a download in
//! progress at its next chunk (or as its request waits), one backing off
//! at once. Bytes are dear over a bad network, so a dropped blob keeps
//! what it got: its `.part` file stays and its row goes from `Downloading`
//! to `BlobStatus::Stopped` with the recorded progress, which the views
//! show as not downloaded (no download under way). Asking for it, or
//! `Eager` again, resumes from those bytes. On startup a blob left
//! `Downloading` in the replica is queued again under either policy: the
//! restart resumes what the store says was under way. The store does not
//! say who started it, so the policy decides: under `OnDemand` it resumes
//! as asked for (only a request could have started it, bar a kill
//! between a switch and its stop), under `Eager` as a background download
//! (a workdir blob's always as asked for), which a later switch to
//! `OnDemand` stops; a user who asked before the restart asks again. A
//! `Stopped` one is queued only by `Eager`, so a restart under `OnDemand`
//! does not resume a download nobody asked for.
//! Workdir blobs (named by a stored workdir answer, `BlobRecord::workdir`)
//! are never fetched eagerly, whatever the policy: only a request for one
//! queues it, so a Changes refresh never starts megabytes of diffs.
//!
//! **How.** The downloader runs on its own task beside the link, with its
//! own [`Transport`] (built by the engine's connector on first use), so
//! blob traffic never shares a connection with the long-poll or the outbox
//! sender, and the link's `CatchingUp`/`Online` never wait on a blob:
//! metadata synced counts as synced (D6). Two workers take whatever comes
//! first in the queue; a third takes only blobs the user asked for, so a
//! request never waits on eager downloads that are slow, stalled or
//! waiting out a retry. A blob asked for while one of the first two holds
//! it moves to the third when a try there fails (a stall ends in the
//! transport's timeout), if that worker is idle: the eager worker lets it
//! go instead of backing off, and the blob waits for the third worker
//! alone, so it is never fetched twice at once and the eager worker never
//! takes it back to back off again. The hand-over takes the idle worker
//! (one blob per idle spell), which takes that blob before any other.
//! A retryable failure (D7) is retried after [`Backoff::delay`](crate::Backoff::delay), the
//! attempt count resetting whenever a try received some bytes; a rejection
//! is retried the same way until the link, which sees it too, stops the
//! downloader. Every request names the run the link expects
//! ([`ExpectedRun`](crate::ExpectedRun)), so a server in another run
//! refuses it ([`TransportError::RunChanged`], retryable): by a later try
//! the link has met the new run, or stopped on a lost log. The queue outlives the downloader, so a suspend, a
//! reconnect or a restart picks up where it left off.
//!
//! **Files.** `<data_dir>/blobs/<id>.part` while downloading, renamed to
//! `<data_dir>/blobs/<id>` once complete. Every `Downloading { got }` the
//! store records follows an fsync of those `got` bytes, so the recorded
//! count never runs past durable data. A try resumes from that count (or
//! the file's length, if shorter; `Range: bytes=<from>-`) and truncates
//! the file there: bytes written after the last report, or a length a
//! power loss kept without its data, are fetched again rather than trusted.
//! If the server sends the whole blob instead of the range, the file starts
//! over. The content must have exactly the size the event's `BlobRef`
//! gave, and the server must agree on it; a mismatch, an unknown blob or a
//! local file error deletes the `.part` file, logs an error and leaves the
//! blob `BlobStatus::Failed` with that reason until it is asked for again.
//! The store keeps it, so a restart neither resumes it nor, with `Eager`,
//! queues it: a blob that keeps failing its hash or is gone from the server
//! costs nothing more until someone asks.
//!
//! **Disk full.** A blob file write that finds the device's disk full
//! (`ENOSPC`, `ErrorKind::StorageFull`, or a quota: `QuotaExceeded`), or a
//! progress report the replica refuses with `SQLITE_FULL`, is no failure
//! of the blob: deleting its `.part` would free the space for the next
//! eager blob to fill, so the whole queue would be fetched and thrown away
//! in turn, and retrying a full replica would refetch the same span
//! forever. The blob keeps its `.part` and its recorded progress (it stays
//! `Downloading`, or `NotDownloaded` if no report made it; a file write
//! that fails records what the synced file holds, never more, as tokio
//! reports a failed background write only on the next one), goes back to
//! the front of the queue, and every download pauses:
//! no worker takes a blob, and one backing off lets its blob go the same
//! way. Nothing measures free space. The pause ends on a definitive signal
//! only: a download asked for ([`Queue::want`], the user acting once
//! space may be free; if it is not, the next write pauses again), or a
//! restart (the pause is in memory; the store resumes what was
//! `Downloading`). The views show it (`Pause::DiskFull` on a download in
//! progress, `SettingsView::blobs_disk_full`), reported by the queue under
//! its lock so they follow it in order.
//!
//! **Checked by hash.** The complete `.part` file must hash to the
//! `BlobRef`'s `sha256` before it is renamed; nothing else checks the
//! bytes a try resumed after (`BlobId` is no content hash). On a mismatch
//! the file is deleted at once. The first mismatch a worker sees while it
//! holds the blob may be the device's own (bytes kept from an earlier try
//! or another run), so the blob is fetched again from zero straight away.
//! A second one in the same hold is the server's: every byte hashed was
//! fetched from it after the first was discarded. The blob then fails as
//! above (`Failed` with the mismatch as its reason), never looping on a
//! server that keeps serving the wrong bytes; asking for it again starts
//! over with a fresh allowance. A blob that leaves the replica
//! (its session deleted from this device, no stored workdir answer
//! naming it any more, or deleted or cropped on the server) loses both
//! files; a download of it stops, without a
//! retry, when its next report finds the blob unknown, and removes what it
//! wrote meanwhile.
//!
//! **Startup sweep.** A purge commits the rows first and removes the files
//! after, so a crash in between leaves files no row owns. On startup,
//! before the downloader runs, [`Downloads::restore`] removes them
//! ([`sweep_blob_files`]), from the rows it reads anyway: a row owns its
//! complete file when `Available`, its `.part` when `Downloading` or
//! `Stopped`. A `.part` beside a `NotDownloaded` or `Failed` row goes too:
//! no recorded progress points into it, so a try would truncate it.
//!
//! **Purged, then registered again.** Workdir blob ids recur: the server
//! names content by its hash, so a refresh can drop a blob and the next
//! one name it again while a worker still writes the old download. A row
//! with that id existing again is no proof the download is current, so
//! each try reads the blob's record together with a [`BlobLease`] (a number for
//! that registration, kept beside the replica under the same lock and
//! dropped when the blob is purged, never reused), and every
//! report carries it: once the blob was purged, the report fails as for
//! an unknown blob, whatever row has the id now, and the worker lets go
//! as above. A request for the blob made while a worker holds it is kept
//! and queued once the worker lets go, so asking for the registered-again
//! blob is not lost to the stale download. A waiting request needs no
//! lease: the core hands requests over in the order of the changes that
//! made them (`Shared::update` sends under the state lock), so the purge's
//! `BlobsPurged` always reaches the queue before a later change's request
//! for the same id, which then stays queued, and after any earlier one,
//! which it drops.
//!
//! **Local crops.** A server crop of a blob this device holds (available,
//! or itself the `into` of a crop still pending: a crop of a crop) is made
//! here, not fetched ([`PendingCrop`]). Its `into` is queued at the front,
//! whatever the policy, as a job with the source `LocalCrop { from }`, and
//! a worker claims it like any download, so no eager download or request
//! of `into` writes its `.part` file meanwhile. Whatever queued `into` (a
//! request or `Eager` can before the engine queues the crop), the worker
//! claiming it asks the replica for a pending crop and makes that first.
//! A job waits while the blob it reads is still queued or held, so a crop
//! of a crop runs after the first. An eager worker backing off from a
//! blob lets it go to a crop waiting (queued again behind the crops), so a
//! crop never waits on a link that is down. The worker crops `from`'s file into `blobs/<into>.part` on a
//! blocking thread, checks size and hash, renames it and marks `into`
//! `Available` under its lease, as a download completes. Made or not, the
//! old blob is then purged ([`BlobAsk::CropEnded`]). A missing file, a
//! mismatch or an I/O error deletes the `.part`, and the same claim falls
//! through to a fetch of `into` if it is wanted (asked for, or `Eager`)
//! and has no fate of its own (the server no longer has a crop's middle
//! blob); otherwise `into` stays `NotDownloaded`. An `into` purged meanwhile fails
//! the lease check: its files go, and the store purged the old blob with
//! it. A pending crop is derived from the store (a `Cropped` fate whose
//! blob still has a row), so a restart queues it again.
//!
//! **Status.** `Downloading { got, path }` (`path` the `.part` file) is
//! reported when a response starts, then at most every
//! [`PROGRESS_EVERY`] (also while the body stalls, if bytes arrived since
//! the last report), and when a try ends early;
//! `Available { path }` carries the absolute path of the complete file.

use std::collections::HashMap;
use std::convert::Infallible;
use std::fs::File;
use std::io::{Read, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use skywave_proto::ContentHash;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::sync::{Notify, OnceCell, oneshot};

use crate::client::lock;
use crate::engine::downloads::{
    AfterFailure, BackingOff, BlobFacts, BlobQueueChange, FetchError, First, LetGo, Queue, Queued,
    Slot, Tries, body_start, check_fits, resume_from,
};
use crate::identity::Identity;
use crate::model::{
    BlobLease, BlobPolicy, BlobRecord, BlobRefusal, BlobStatus, PendingCrop, ServerAddress,
};
use crate::seam::LinkServer;
use crate::sync::EngineConfig;
use crate::sync_messages::{BlobAnswer, BlobAsk, OpenedBlob, SyncReport, SyncReports};
use crate::transport::{ExpectedRun, Transport, TransportError};
use crate::view::BlobId;

/// How often a running download reports its progress, at most.
pub(crate) const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Where a data directory keeps blob files.
pub fn blob_dir(data_dir: &Path) -> PathBuf {
    std::path::absolute(data_dir)
        .unwrap_or_else(|_| data_dir.to_owned())
        .join("blobs")
}

/// The head of a downloaded blob's file, as heads show and search it: its
/// first `max` bytes as text (invalid UTF-8 replaced), and the file's size.
/// One bounded reader, so a huge blob never gets read whole.
pub fn read_head(path: &Path, max: u64) -> std::io::Result<(String, u64)> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut head = Vec::new();
    file.take(max).read_to_end(&mut head)?;
    Ok((String::from_utf8_lossy(&head).into_owned(), size))
}

/// The blobs waiting for the downloader ([`Queue`], which decides), shared by
/// the engine and the workers; see the module docs.
pub(crate) struct BlobQueue {
    queue: Mutex<Queue>,
    /// Notified after every change of the queue.
    wake: Notify,
    /// Where its changes go, sent under the queue's lock: the replica's owner
    /// hears of them in order, and before anything a worker that takes the
    /// blob later asks.
    reports: SyncReports,
}

impl BlobQueue {
    fn new(queue: Queue, reports: SyncReports) -> BlobQueue {
        BlobQueue {
            queue: Mutex::new(queue),
            wake: Notify::new(),
            reports,
        }
    }

    /// Changes the queue, tells the replica's owner what follows, and has
    /// every worker look again.
    fn change<C>(&self, change: impl FnOnce(&mut Queue) -> C)
    where
        C: IntoIterator<Item = BlobQueueChange>,
    {
        {
            let mut queue = lock(&self.queue);
            for change in change(&mut queue) {
                self.reports.send(SyncReport::BlobQueue(change));
            }
        }
        self.wake.notify_waiters();
    }

    /// See [`Queue::want`].
    pub(crate) fn want(&self, id: BlobId) {
        self.change(|queue| queue.want(id));
    }

    /// See [`Queue::cancel`].
    pub(crate) fn cancel(&self, id: BlobId) {
        self.change(|queue| queue.cancel(id));
    }

    /// See [`Queue::set_policy`].
    pub(crate) fn set_policy(&self, policy: BlobPolicy, blobs: &[BlobRecord]) {
        self.change(|queue| queue.set_policy(policy, blobs));
    }

    /// See [`Queue::registered`].
    pub(crate) fn registered(&self, ids: &[BlobId]) {
        self.change(|queue| {
            queue.registered(ids);
            None
        });
    }

    /// See [`Queue::local_crops`].
    pub(crate) fn local_crops(&self, crops: &[PendingCrop]) {
        self.change(|queue| {
            queue.local_crops(crops);
            None
        });
    }

    /// See [`Queue::purged`].
    pub(crate) fn purged(&self, ids: &[BlobId]) {
        self.change(|queue| {
            queue.purged(ids);
            None
        });
    }

    /// Resolves once a worker holding `item` must let it go
    /// ([`Queue::drops`]).
    async fn dropped(&self, item: &Queued) {
        loop {
            let notified = self.wake.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if lock(&self.queue).drops(item) {
                return;
            }
            notified.await;
        }
    }

    /// Waits for the next blob `slot` takes and holds it.
    async fn next(&self, slot: Slot) -> Claim<'_> {
        // However this ends (a blob taken, or the downloader stopped), the
        // Wanted worker is no longer idle.
        let _idle = (slot == Slot::Wanted).then(|| WantedIdle(self));
        loop {
            let notified = self.wake.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let became_idle = {
                let mut queue = lock(&self.queue);
                if let Some(item) = queue.take(slot) {
                    return Claim {
                        queue: self,
                        item,
                        released: false,
                    };
                }
                queue.now_idle(slot)
            };
            if became_idle {
                self.wake.notify_waiters();
            }
            notified.await;
        }
    }

    /// Waits out an eager worker's backoff `delay` before it tries `claim`
    /// again, and gives the claim back; or `None` once the queue takes the
    /// blob from it ([`Queue::backing_off`]).
    async fn back_off<'a>(&'a self, mut claim: Claim<'a>, delay: Duration) -> Option<Claim<'a>> {
        let sleep = tokio::time::sleep(delay);
        tokio::pin!(sleep);
        loop {
            let notified = self.wake.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let backing_off = {
                let mut queue = lock(&self.queue);
                let backing_off = queue.backing_off(&claim.item);
                if let BackingOff::LetGo(Some(change)) = backing_off {
                    self.reports.send(SyncReport::BlobQueue(change));
                }
                backing_off
            };
            match backing_off {
                BackingOff::Wait => {}
                BackingOff::LetGo(_) => {
                    claim.released = true;
                    self.wake.notify_waiters();
                    return None;
                }
            }
            tokio::select! {
                () = &mut sleep => return Some(claim),
                () = notified => {}
            }
        }
    }
}

/// The Wanted worker waiting in [`BlobQueue::next`]; no longer idle once
/// dropped.
struct WantedIdle<'a>(&'a BlobQueue);

impl Drop for WantedIdle<'_> {
    fn drop(&mut self) {
        lock(&self.0.queue).not_idle();
    }
}

/// A blob a worker holds. Dropped (the downloader stopped), it is let go
/// unfinished.
struct Claim<'a> {
    queue: &'a BlobQueue,
    item: Queued,
    /// Let go already: dropping it does nothing.
    released: bool,
}

impl Claim<'_> {
    /// Lets go of the blob; see [`Queue::let_go`].
    fn release(mut self, how: LetGo) {
        self.let_go(how);
    }

    /// Lets go of the blob, whose write found the device's disk full, and
    /// pauses every download; see [`Queue::disk_full`].
    fn pause_all(mut self) {
        self.released = true;
        self.queue.change(|queue| queue.disk_full(&self.item));
    }

    fn let_go(&mut self, how: LetGo) {
        self.released = true;
        self.queue.change(|queue| queue.let_go(&self.item, how));
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if !self.released {
            self.let_go(LetGo::Unfinished);
        }
    }
}

/// The downloader's asks the replica's owner has not answered yet, by number.
#[derive(Clone, Default)]
struct BlobAnswers(Arc<Mutex<Unanswered>>);

#[derive(Default)]
struct Unanswered {
    /// The number of the last ask; never reused.
    last: u64,
    asks: HashMap<u64, oneshot::Sender<BlobAnswer>>,
}

impl BlobAnswers {
    /// Numbers a new ask; its answer arrives on the receiver.
    fn expect(&self) -> (u64, oneshot::Receiver<BlobAnswer>) {
        let (answered, answer) = oneshot::channel();
        let mut unanswered = lock(&self.0);
        unanswered.last += 1;
        let number = unanswered.last;
        unanswered.asks.insert(number, answered);
        (number, answer)
    }

    /// Hands `answer` to whoever asked `number`; nobody waits for it once the
    /// downloader stopped.
    fn answered(&self, number: u64, answer: BlobAnswer) {
        let asked = lock(&self.0).asks.remove(&number);
        if let Some(asked) = asked {
            let _ = asked.send(answer);
        }
    }
}

/// The way to one server's replica, through its owner.
struct Replica {
    /// Which server's ([`LinkServer::replica`]).
    epoch: u64,
    reports: SyncReports,
    answers: BlobAnswers,
}

impl Replica {
    /// Sends `ask` and waits for the answer. An owner that is gone never
    /// answers: the core is closing, and stops the downloader.
    async fn ask(&self, ask: BlobAsk) -> BlobAnswer {
        let (number, answer) = self.answers.expect();
        self.reports.send(SyncReport::Blob {
            replica: self.epoch,
            number,
            ask,
        });
        match answer.await {
            Ok(answer) => answer,
            Err(_) => std::future::pending().await,
        }
    }

    async fn facts(&self, ask: BlobAsk) -> Result<BlobFacts, BlobRefusal> {
        match self.ask(ask).await {
            BlobAnswer::Facts(facts) => facts,
            other => Err(unexpected(&other)),
        }
    }

    async fn open(&self, ask: BlobAsk) -> Result<Option<OpenedBlob>, BlobRefusal> {
        match self.ask(ask).await {
            BlobAnswer::Opened(opened) => opened,
            other => Err(unexpected(&other)),
        }
    }

    /// Records how far the download of `id` holding `lease` got.
    async fn write(
        &self,
        id: BlobId,
        lease: BlobLease,
        status: BlobStatus,
    ) -> Result<(), BlobRefusal> {
        match self.ask(BlobAsk::Write { id, lease, status }).await {
            BlobAnswer::Written(written) => written,
            other => Err(unexpected(&other)),
        }
    }
}

/// An answer to another kind of ask, which no owner gives.
fn unexpected(answer: &BlobAnswer) -> BlobRefusal {
    BlobRefusal::Failed(format!("the replica answered something else: {answer:?}"))
}

/// The blobs' part of the engine: the queue, which outlives each downloader,
/// and the way to the replica's owner.
pub(crate) struct Downloads {
    reports: SyncReports,
    answers: BlobAnswers,
    queue: Arc<BlobQueue>,
}

impl Downloads {
    /// With `queue` as the replica leaves it ([`EngineStart::downloads`]).
    ///
    /// [`EngineStart::downloads`]: crate::EngineStart::downloads
    pub(crate) fn new(queue: Queue, reports: SyncReports) -> Downloads {
        Downloads {
            queue: Arc::new(BlobQueue::new(queue, reports.clone())),
            answers: BlobAnswers::default(),
            reports,
        }
    }

    pub(crate) fn queue(&self) -> &BlobQueue {
        &self.queue
    }

    /// The replica's owner answered ask `number` of a downloader.
    pub(crate) fn answered(&self, number: u64, answer: BlobAnswer) {
        self.answers.answered(number, answer);
    }

    /// What a downloader from `server` into `data_dir` needs. Once the device
    /// pairs with another server, what it brings is no longer written to the
    /// replica.
    pub(crate) fn ctx(
        &self,
        server: &LinkServer,
        data_dir: PathBuf,
        config: Arc<EngineConfig>,
        run: ExpectedRun,
    ) -> BlobCtx {
        BlobCtx {
            replica: Replica {
                epoch: server.replica,
                reports: self.reports.clone(),
                answers: self.answers.clone(),
            },
            data_dir,
            config,
            address: server.pairing.addresses.current().clone(),
            identity: server.pairing.clone(),
            run,
            queue: self.queue.clone(),
        }
    }
}

/// What the downloader needs.
pub(crate) struct BlobCtx {
    replica: Replica,
    data_dir: PathBuf,
    config: Arc<EngineConfig>,
    address: ServerAddress,
    identity: Arc<dyn Identity>,
    /// The link's; the downloader only reads it.
    run: ExpectedRun,
    queue: Arc<BlobQueue>,
}

/// Downloads queued blobs until stopped: two of any kind at a time, plus
/// one the user asked for.
pub(crate) async fn run_downloader(ctx: BlobCtx) -> Infallible {
    let transport = OnceCell::new();
    let (never, _, _) = tokio::join!(
        worker(&ctx, &transport, Slot::Any),
        worker(&ctx, &transport, Slot::Any),
        worker(&ctx, &transport, Slot::Wanted),
    );
    never
}

/// Takes one blob after the other and does with it what [`Queue::first`]
/// says.
async fn worker(ctx: &BlobCtx, transport: &OnceCell<Arc<dyn Transport>>, slot: Slot) -> Infallible {
    loop {
        let mut claim = ctx.queue.next(slot).await;
        let facts = ctx.replica.facts(BlobAsk::Facts(claim.item.id)).await;
        let mut first = lock(&ctx.queue.queue).first(&mut claim.item, &facts);
        loop {
            match first {
                First::Crop(crop) => first = crop_locally(ctx, &mut claim.item, crop).await,
                First::Fetch => break download(ctx, transport, slot, claim).await,
                First::Wait => break claim.release(LetGo::Unfinished),
                First::Finish => break claim.release(LetGo::Finished),
            }
        }
    }
}

/// Tries to fetch the blob `claim` holds until it settles or is let go;
/// [`Tries::failed`] decides what each failure means.
async fn download(
    ctx: &BlobCtx,
    transport: &OnceCell<Arc<dyn Transport>>,
    slot: Slot,
    mut claim: Claim<'_>,
) {
    let id = claim.item.id;
    let mut tries = Tries::default();
    loop {
        let mut progressed = false;
        let mut lease = None;
        let tried = fetch(ctx, transport, &claim.item, &mut lease, &mut progressed).await;
        let Err(error) = tried else {
            return claim.release(LetGo::Finished);
        };
        let config = &ctx.config;
        match tries.failed(&error, progressed, &config.backoff, config.jitter.sample()) {
            AfterFailure::LetGo => {
                tracing::debug!(?id, "blob download stopped: nobody asked for it");
                return claim.release(LetGo::Unfinished);
            }
            AfterFailure::RemoveFiles => {
                tracing::debug!(?id, "blob purged during its download");
                blocking(|| remove_blob_files(&ctx.data_dir, id));
                return claim.release(LetGo::Finished);
            }
            AfterFailure::PauseAll => {
                tracing::warn!(?id, %error, "device disk full: blob downloads paused");
                return claim.pause_all();
            }
            AfterFailure::TryAgain => {
                tracing::warn!(?id, %error, "blob content mismatch: fetching it again");
            }
            AfterFailure::GiveUp => {
                give_up(ctx, id, lease, &error).await;
                return claim.release(LetGo::Finished);
            }
            AfterFailure::Retry(delay) => {
                tracing::debug!(?id, %error, ?delay, "blob download interrupted");
                match slot {
                    Slot::Any => match ctx.queue.back_off(claim, delay).await {
                        Some(kept) => claim = kept,
                        None => {
                            tracing::debug!(?id, "blob let go while waiting to retry");
                            return;
                        }
                    },
                    Slot::Wanted => {
                        let stopped = tokio::select! {
                            biased;
                            () = ctx.queue.dropped(&claim.item) => true,
                            () = tokio::time::sleep(delay) => false,
                        };
                        if stopped {
                            tracing::debug!(?id, "blob download stopped while waiting to retry");
                            return claim.release(LetGo::Unfinished);
                        }
                    }
                }
            }
        }
    }
}

/// Deletes what was fetched of a blob and leaves it `Failed`, stored with
/// its reason, until it is asked for again: a restart does not queue it,
/// nor does `Eager`. `lease` is the failed try's; a try without one never
/// had the blob's record, so there is nothing to mark.
async fn give_up(ctx: &BlobCtx, id: BlobId, lease: Option<BlobLease>, error: &FetchError) {
    tracing::error!(?id, %error, "blob download failed");
    let part = part_path(&blob_dir(&ctx.data_dir), id);
    let _ = tokio::fs::remove_file(&part).await;
    let Some(lease) = lease else { return };
    let reason = error.to_string();
    let failed = BlobStatus::Failed { reason };
    match ctx.replica.write(id, lease, failed).await {
        Ok(()) | Err(BlobRefusal::Gone) => {}
        Err(error) => tracing::warn!(?id, %error, "cannot mark the blob failed"),
    }
}

/// Runs blocking work (the disk) from engine code. On the
/// engine's multi-thread runtime it runs in `block_in_place`, so the
/// worker's other tasks (the link, downloads) move to another thread
/// meanwhile. Elsewhere (a `current_thread` test runtime, where `block_in_place` would panic) it just runs.
fn blocking<R>(work: impl FnOnce() -> R) -> R {
    let multi_thread = tokio::runtime::Handle::try_current()
        .is_ok_and(|handle| handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread);
    if multi_thread {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

fn part_path(dir: &Path, id: BlobId) -> PathBuf {
    dir.join(format!("{}.part", id.0))
}

/// Removes a blob's files, complete and partial, from `data_dir`; a file
/// already gone is no error.
pub(crate) fn remove_blob_files(data_dir: &Path, id: BlobId) {
    let dir = blob_dir(data_dir);
    for path in [dir.join(id.0.to_string()), part_path(&dir, id)] {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(?id, %error, "cannot remove a blob file"),
        }
    }
}

/// Removes every blob file, complete and partial, from `data_dir`; a
/// directory already gone is no error.
pub(crate) fn remove_all_blob_files(data_dir: &Path) {
    match std::fs::remove_dir_all(blob_dir(data_dir)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, "cannot remove the blob files"),
    }
}

/// A file name in the blob directory, as the downloader and local crops
/// write them: `<id>` or `<id>.part`, the id hyphenated as `Display` gives
/// it. Anything else is not ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlobFile {
    Complete(BlobId),
    Part(BlobId),
    /// A device's own image being made, `<id>.own`; only a crash leaves one
    /// behind (`apply_events` renames or removes it within the batch).
    Own(BlobId),
}

impl BlobFile {
    fn parse(name: &str) -> Option<BlobFile> {
        let (stem, kind): (&str, fn(BlobId) -> BlobFile) =
            if let Some(stem) = name.strip_suffix(".part") {
                (stem, BlobFile::Part)
            } else if let Some(stem) = name.strip_suffix(".own") {
                (stem, BlobFile::Own)
            } else {
                (name, BlobFile::Complete)
            };
        let id = uuid::Uuid::try_parse(stem).ok()?;
        // Only the exact spelling we write: `try_parse` also takes the
        // simple, braced and URN forms, and upper case.
        if id.to_string() != stem {
            return None;
        }
        Some(kind(BlobId(id)))
    }

    /// Whether a row in `status` owns this file: an `Available` blob its
    /// complete file, a `Downloading` or `Stopped` one its `.part`, which
    /// holds the recorded progress. `NotDownloaded` and `Failed` own none:
    /// a try for them starts from zero and truncates any `.part`, so one
    /// left beside them (a disk-full pause before the first report, a crash
    /// before a failure's delete) holds nothing anybody resumes from. A
    /// complete file whose row is not `Available` (a crash between the
    /// rename and the report) is fetched again over. A `.own` file is owned
    /// by no row: the sweep always removes it.
    fn owned_by(self, status: &BlobStatus) -> bool {
        matches!(
            (self, status),
            (BlobFile::Complete(_), BlobStatus::Available { .. })
                | (
                    BlobFile::Part(_),
                    BlobStatus::Downloading { .. } | BlobStatus::Stopped { .. }
                )
        )
    }
}

/// Removes every file in `data_dir`'s blob directory that no row in
/// `blobs` (the whole replica's, event and workdir blobs alike) owns
/// ([`BlobFile::owned_by`]): what a crash between a purge's commit and its
/// file removal leaves, as the server's `BlobStore::sweep` does on its
/// side. Returns how many went. Startup only, before the downloader runs:
/// a download or a crop in flight writes exactly such files. A purge
/// meanwhile only removes files, and a row registered meanwhile has none.
/// A name that is not a blob file's, or a directory, is left alone and
/// logged.
pub(crate) fn sweep_blob_files(data_dir: &Path, blobs: &[BlobRecord]) -> usize {
    let dir = blob_dir(data_dir);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return 0,
        Err(error) => {
            tracing::warn!(%error, "cannot list the blob files; none swept");
            return 0;
        }
    };
    let statuses: std::collections::HashMap<BlobId, &BlobStatus> =
        blobs.iter().map(|b| (b.id, &b.status)).collect();
    let mut removed = 0;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(%error, "cannot list the blob files; sweep cut short");
                break;
            }
        };
        let path = entry.path();
        let file = entry.file_name().to_str().and_then(BlobFile::parse);
        let Some(file) = file.filter(|_| entry.file_type().is_ok_and(|t| t.is_file())) else {
            tracing::info!(path = %path.display(), "not a blob file; left alone");
            continue;
        };
        let id = match file {
            BlobFile::Complete(id) | BlobFile::Part(id) | BlobFile::Own(id) => id,
        };
        if statuses
            .get(&id)
            .is_some_and(|status| file.owned_by(status))
        {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                tracing::debug!(path = %path.display(), "removed a blob file no row owns");
                removed += 1;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "cannot remove a blob file")
            }
        }
    }
    if removed > 0 {
        tracing::info!(removed, "swept blob files no row owns");
    }
    removed
}

/// Makes `crop.into`, the blob `item` holds, from the bytes of `crop.from`
/// (module docs, "Local crops"), then lets `crop.from` go, made or not. What
/// is left to do for `crop.into`: nothing if it was made or is gone from the
/// replica, else what [`Queue::after_crop`] says.
async fn crop_locally(ctx: &BlobCtx, item: &mut Queued, crop: PendingCrop) -> First {
    let settled = match make_crop(ctx, crop).await {
        Ok(()) => true,
        Err(FetchError::Replica(BlobRefusal::Gone)) => {
            // Whatever it wrote may have outlived the purge.
            tracing::debug!(?crop, "cropped blob purged during its local crop");
            blocking(|| remove_blob_files(&ctx.data_dir, crop.into));
            true
        }
        Err(error) => {
            tracing::warn!(?crop, %error, "cannot crop the blob here");
            let part = part_path(&blob_dir(&ctx.data_dir), crop.into);
            let _ = tokio::fs::remove_file(&part).await;
            false
        }
    };
    let facts = ctx.replica.facts(BlobAsk::CropEnded(crop)).await;
    if settled {
        First::Finish
    } else {
        lock(&ctx.queue.queue).after_crop(item, &facts)
    }
}

/// Crops `crop.from`'s file into `crop.into`'s `.part` file on a blocking
/// thread, then checks and completes it as a download ([`complete`]),
/// under `into`'s lease. `into` made already (before a restart) or gone
/// needs nothing.
async fn make_crop(ctx: &BlobCtx, crop: PendingCrop) -> Result<(), FetchError> {
    let Some(opened) = ctx.replica.open(BlobAsk::OpenCrop(crop)).await? else {
        return Ok(());
    };
    let OpenedBlob {
        record,
        lease,
        source,
    } = opened;
    let dir = blob_dir(&ctx.data_dir);
    let done = dir.join(crop.into.0.to_string());
    if let BlobStatus::Available { path } = &record.status
        && tokio::fs::try_exists(path).await.unwrap_or(false)
    {
        return Ok(());
    }
    let Some(source) = source else {
        return Err(FetchError::File(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the cropped blob is not here",
        )));
    };
    tokio::fs::create_dir_all(&dir).await?;
    let part = part_path(&dir, crop.into);
    let written = part.clone();
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        let content = std::io::BufReader::new(File::open(&source.path)?);
        let mut out = File::create(&written)?;
        skywave_proto::crop::crop(content, &mut out, &source.kept)
            .map_err(std::io::Error::other)?;
        out.sync_all()
    })
    .await
    .map_err(std::io::Error::other)??;
    complete(ctx, crop.into, lease, &part, &done, &record).await
}

/// One try at `item`, a blob its worker holds: resume its `.part` file and
/// finish it. `lease` is set once the record is read; every report holds
/// it. `progressed` is set once some bytes arrived. Once nobody wants it
/// ([`Queue::drops`]), a request waiting or a body under way ends
/// the try with [`FetchError::Stopped`], a body after recording what it
/// got; checking and completing a whole file is never cut short.
async fn fetch(
    ctx: &BlobCtx,
    transport: &OnceCell<Arc<dyn Transport>>,
    item: &Queued,
    lease_out: &mut Option<BlobLease>,
    progressed: &mut bool,
) -> Result<(), FetchError> {
    let id = item.id;
    let Some(opened) = ctx.replica.open(BlobAsk::Open(id)).await? else {
        tracing::warn!(?id, "asked to download an unknown blob");
        return Ok(());
    };
    let OpenedBlob { record, lease, .. } = opened;
    *lease_out = Some(lease);
    let dir = blob_dir(&ctx.data_dir);
    let done = dir.join(id.0.to_string());
    if let BlobStatus::Available { path } = &record.status
        && tokio::fs::try_exists(path).await.unwrap_or(false)
    {
        return Ok(());
    }
    tokio::fs::create_dir_all(&dir).await?;
    let part = part_path(&dir, id);
    let size = record.size;
    // The file may be longer than the recorded progress; the excess is
    // truncated below.
    let held = match tokio::fs::metadata(&part).await {
        Ok(meta) => meta.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error.into()),
    };
    let from = resume_from(&record.status, held);
    // A whole kept file needs no request, only its check. An empty blob is
    // whole before any byte arrives, with no `.part` file yet: create it.
    if from == size {
        let file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&part)
            .await?;
        file.set_len(size).await?;
        file.sync_all().await?;
        drop(file);
        return complete(ctx, id, lease, &part, &done, &record).await;
    }

    let transport = transport
        .get_or_try_init(|| async {
            ctx.config
                .connector
                .connect(&ctx.address, ctx.identity.as_ref(), &ctx.run)
        })
        .await?;
    // Dropped first, here and below: a blob dropped meanwhile takes no
    // more bytes, however fast they come.
    let asked = tokio::select! {
        biased;
        () = ctx.queue.dropped(item) => return Err(FetchError::Stopped),
        asked = transport.blob(id, from) => asked,
    };
    let mut download = match asked {
        Ok(download) => download,
        Err(TransportError::RangeNotSatisfiable { size: actual }) => {
            return Err(FetchError::Size {
                expected: size,
                actual: actual.unwrap_or(0),
            });
        }
        Err(error) => return Err(error.into()),
    };
    let mut got = body_start(size, from, download.total, download.offset)?;
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&part)
        .await?;
    file.set_len(got).await?;
    file.seek(SeekFrom::Start(got)).await?;
    // Records `got` bytes as downloaded, once they are durable: a restart
    // resumes from the recorded count, never past what survived.
    let report = async |file: &mut tokio::fs::File, got: u64| -> Result<(), FetchError> {
        file.flush().await?;
        file.sync_data().await?;
        #[cfg(test)]
        tests::replica_room(id, got)?;
        let path = part.clone();
        let status = BlobStatus::Downloading { got, path };
        ctx.replica.write(id, lease, status).await?;
        Ok(())
    };
    report(&mut file, got).await?;
    let mut reported = tokio::time::Instant::now();
    let mut recorded = got;
    loop {
        // A stalled body still records what it got, so a kill while it
        // waits keeps that progress.
        let next = {
            let mut next = download.body.next_chunk();
            loop {
                tokio::select! {
                    biased;
                    () = ctx.queue.dropped(item) => {
                        // Keep what it paid for: the blob stops from here.
                        if got > recorded {
                            report(&mut file, got).await?;
                        }
                        return Err(FetchError::Stopped);
                    }
                    chunk = &mut next => break chunk,
                    () = tokio::time::sleep_until(reported + PROGRESS_EVERY), if got > recorded => {
                        report(&mut file, got).await?;
                        (reported, recorded) = (tokio::time::Instant::now(), got);
                    }
                }
            }
        };
        let chunk = match next {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(error) => {
                report(&mut file, got).await?;
                return Err(error.into());
            }
        };
        let len = chunk.len() as u64;
        check_fits(size, got + len)?;
        if let Err(error) = write_chunk(&mut file, id, got, &chunk).await {
            let error = FetchError::from(error);
            if error.is_disk_full() {
                // Keep what made it, if the disk lets the sync through, so
                // the try resumes from there once space is freed. Only what
                // the synced file holds: tokio's write returns once it
                // queued the bytes, and a background write that failed
                // reports on the next one, so `got` may count bytes that
                // never landed.
                let held = async {
                    file.flush().await?;
                    file.sync_data().await?;
                    file.metadata().await.map(|meta| meta.len())
                }
                .await;
                match held {
                    Ok(len) if len.min(got) > recorded => {
                        if let Err(report_error) = report(&mut file, len.min(got)).await {
                            tracing::debug!(?id, %report_error, "cannot record progress on a full disk");
                        }
                    }
                    Ok(_) => {}
                    Err(sync_error) => {
                        tracing::debug!(?id, %sync_error, "cannot sync a blob on a full disk");
                    }
                }
            }
            return Err(error);
        }
        got += len;
        *progressed |= len > 0;
        if reported.elapsed() >= PROGRESS_EVERY {
            report(&mut file, got).await?;
            (reported, recorded) = (tokio::time::Instant::now(), got);
        }
    }
    if got != size {
        // The body ended early without an error: a broken response.
        report(&mut file, got).await?;
        return Err(TransportError::Io(format!("blob body ended at {got} of {size} bytes")).into());
    }
    file.sync_all().await?;
    drop(file);
    complete(ctx, id, lease, &part, &done, &record).await
}

/// Appends `chunk`, which starts at byte `at` of blob `id`, to its `.part`
/// file. Tests fill the disk here (`tests::disk_room`), the write failing
/// at once or, as tokio's background write does, only on the next one.
async fn write_chunk(
    file: &mut tokio::fs::File,
    id: BlobId,
    at: u64,
    chunk: &[u8],
) -> std::io::Result<()> {
    #[cfg(test)]
    if tests::disk_room(id, at + chunk.len() as u64)? == tests::Write::Lost {
        return Ok(());
    }
    #[cfg(not(test))]
    let _ = (id, at);
    file.write_all(chunk).await
}

/// The `.part` file holds the whole blob: check its size and hash, move it
/// in place and mark the blob available. A file whose hash is wrong is
/// deleted, so the next try starts from zero.
async fn complete(
    ctx: &BlobCtx,
    id: BlobId,
    lease: BlobLease,
    part: &Path,
    done: &Path,
    record: &BlobRecord,
) -> Result<(), FetchError> {
    let size = record.size;
    let actual = tokio::fs::metadata(part).await?.len();
    if actual != size {
        return Err(FetchError::Size {
            expected: size,
            actual,
        });
    }
    let hashed = part.to_owned();
    let actual = tokio::task::spawn_blocking(move || ContentHash::read(File::open(hashed)?))
        .await
        .map_err(std::io::Error::other)??;
    if actual != record.sha256 {
        tokio::fs::remove_file(part).await?;
        return Err(FetchError::Hash {
            expected: record.sha256,
            actual,
        });
    }
    tokio::fs::rename(part, done).await?;
    let path = done.to_owned();
    let status = BlobStatus::Available { path };
    ctx.replica.write(id, lease, status).await?;
    tracing::debug!(?id, size, "blob downloaded");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bytes::Bytes;
    use chrono::Utc;
    use skywave_proto::{
        BlobId as ProtoBlobId, BlobRef, Command, CommandResult, Event, EventBatch, EventKind,
        EventsQuery, Full, HelloResponse, LineSpan, Seq, SessionId, ToolResult,
    };

    use super::*;
    use crate::SyncInbox;
    use crate::client::CoreError;
    use crate::fakes::FakeConnector;
    use crate::identity::PairedCredentials;
    use crate::seam::Request;
    use crate::transport::{BlobBody, BlobDownload, BoxFuture};
    use crate::view::{BlobState, DeviceId, Entry, FullView, Pause, Screen, TimelineItem};
    use crate::{Action, Core, Seam};
    use crate::{Backoff, Jitter};

    /// Serves one blob's content (claiming `total` as its size), honouring
    /// `from`, in chunks of `chunk` bytes; records each request's `from`.
    struct BlobServer {
        content: Vec<u8>,
        total: u64,
        chunk: usize,
        /// Chunks served before the connection "breaks", once.
        break_after: Mutex<Option<usize>>,
        froms: Mutex<Vec<u64>>,
        calls: AtomicUsize,
        /// Runs once, as the first response starts.
        on_blob: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Runs once, before the first response's second chunk.
        mid_body: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Blobs never served.
        held: Mutex<HashMap<ProtoBlobId, Hold>>,
    }

    /// How a held blob is never served.
    #[derive(Debug, Clone, Copy)]
    enum Hold {
        /// The response never starts.
        Stall,
        /// Every try fails as if offline.
        Offline,
    }

    struct Chunks {
        chunks: VecDeque<Result<Bytes, TransportError>>,
        served: usize,
        mid_body: Option<Box<dyn FnOnce() + Send>>,
    }

    impl BlobBody for Chunks {
        fn next_chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
            Box::pin(async move {
                if self.served == 1
                    && let Some(hook) = self.mid_body.take()
                {
                    hook();
                }
                self.served += 1;
                self.chunks.pop_front().transpose()
            })
        }
    }

    impl Transport for BlobServer {
        fn hello(
            &self,
            _since: Option<skywave_proto::RunId>,
        ) -> BoxFuture<'_, Result<HelloResponse, TransportError>> {
            Box::pin(async { Err(TransportError::Io("unused".into())) })
        }

        fn send_command<'a>(
            &'a self,
            _command: &'a Command,
        ) -> BoxFuture<'a, Result<CommandResult, TransportError>> {
            Box::pin(async { Err(TransportError::Io("unused".into())) })
        }

        fn events(&self, _query: EventsQuery) -> BoxFuture<'_, Result<EventBatch, TransportError>> {
            Box::pin(async { Err(TransportError::Io("unused".into())) })
        }

        fn blob(
            &self,
            id: ProtoBlobId,
            from: u64,
        ) -> BoxFuture<'_, Result<BlobDownload, TransportError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                let hold = self.held.lock().unwrap().get(&id).copied();
                match hold {
                    Some(Hold::Stall) => return std::future::pending().await,
                    Some(Hold::Offline) => return Err(TransportError::Io("offline".into())),
                    None => {}
                }
                self.froms.lock().unwrap().push(from);
                if let Some(hook) = self.on_blob.lock().unwrap().take() {
                    hook();
                }
                let rest = &self.content[from as usize..];
                let mut chunks: VecDeque<_> = rest
                    .chunks(self.chunk)
                    .map(|c| Ok(Bytes::copy_from_slice(c)))
                    .collect();
                if let Some(after) = self.break_after.lock().unwrap().take() {
                    chunks.truncate(after);
                    chunks.push_back(Err(TransportError::Io("cut".into())));
                }
                Ok(BlobDownload {
                    offset: from,
                    total: self.total,
                    body: Box::new(Chunks {
                        chunks,
                        served: 0,
                        mid_body: self.mid_body.lock().unwrap().take(),
                    }),
                })
            })
        }
    }

    /// The replica's owner over a detached core, for a downloader without an
    /// engine: it takes each report at once, where a head's thread would,
    /// and hands its answers to the downloader. It holds no [`SyncReports`]:
    /// they hold it, so the store would stay open over a restart.
    struct Owner {
        seam: Seam,
        inbox: Mutex<SyncInbox>,
        /// Set once the downloads are restored, which takes the reports.
        answers: OnceLock<BlobAnswers>,
        /// The other requests the core made, for a test that plays the
        /// engine.
        requests: Mutex<Vec<Request>>,
    }

    impl Owner {
        /// The downloads as the engine restores them from `seam`, served by
        /// their owner.
        fn restore(seam: &Seam) -> (Arc<Owner>, Downloads) {
            let owner = Arc::new(Owner {
                seam: seam.clone(),
                inbox: Mutex::new(SyncInbox::new(seam.clone())),
                answers: OnceLock::new(),
                requests: Mutex::default(),
            });
            let served = owner.clone();
            let reports = SyncReports::new(move |report| {
                lock(&served.inbox).take(report);
                served.serve();
            });
            let downloads = Downloads::new(seam.engine_start().downloads, reports);
            let _ = owner.answers.set(downloads.answers.clone());
            (owner, downloads)
        }

        /// Passes on the answers the core made since the last call, and keeps
        /// its other requests.
        fn serve(&self) {
            loop {
                let next = lock(&self.seam.core.shared.request_rx)
                    .as_ref()
                    .and_then(|requests| requests.try_recv().ok());
                match next {
                    Some(Request::Blob { number, answer }) => {
                        let answers = self.answers.get().expect("asked before the restore");
                        answers.answered(number, answer);
                    }
                    Some(request) => lock(&self.requests).push(request),
                    None => return,
                }
            }
        }

        /// The requests kept since the last call.
        fn take_requests(&self) -> Vec<Request> {
            self.serve();
            std::mem::take(&mut *lock(&self.requests))
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        owner: Arc<Owner>,
        downloads: Downloads,
        session_id: SessionId,
        blob: BlobRef,
        server: Arc<BlobServer>,
        queue: Arc<BlobQueue>,
    }

    impl Fixture {
        /// A paired replica with one blob of `size` bytes registered, whose
        /// hash is that of the first `size` bytes of `content`; the server
        /// has `content` for it and claims `total` bytes.
        fn new(size: u64, content: Vec<u8>, total: u64) -> Fixture {
            let hashed = &content[..content.len().min(size as usize)];
            let sha256 = ContentHash::of(hashed);
            Fixture::hashed(size, sha256, content, total)
        }

        /// As [`Fixture::new`], with the event's `BlobRef` promising `sha256`.
        fn hashed(size: u64, sha256: ContentHash, content: Vec<u8>, total: u64) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            let seam = core.seam();
            seam.pairing_succeeded(
                &"srv:7443".parse().unwrap(),
                PairedCredentials {
                    device_id: DeviceId::new(),
                    device_key_pem: "KEY".into(),
                    device_cert_pem: "CERT".into(),
                    ca_cert_pem: "CA".into(),
                },
            )
            .unwrap();
            let blob = BlobRef {
                id: ProtoBlobId::new(),
                size,
                sha256,
            };
            let session_id = SessionId::new();
            let event = |kind: EventKind| Event {
                session_id,
                at: Utc::now(),
                command_id: kind.logged_by_command().then(skywave_proto::CommandId::new),
                context: skywave_proto::ContextId::first_of(session_id),
                kind,
            };
            seam.apply_events(&EventBatch {
                from: Seq(1),
                events: vec![
                    event(EventKind::SessionCreated {
                        workdir: "/srv".into(),
                        context_name: "start".into(),
                        from: None,
                        worktree: None,
                    }),
                    event(EventKind::ToolResult(ToolResult {
                        call: None,
                        is_error: false,
                        status: None,
                        preview: "big".into(),
                        lines: 1,
                        output: Some(Full::Blob(blob.clone())),
                    })),
                ],
            })
            .unwrap();
            let server = Arc::new(BlobServer {
                content,
                total,
                chunk: 1000,
                break_after: Mutex::new(None),
                froms: Mutex::new(Vec::new()),
                calls: AtomicUsize::new(0),
                on_blob: Mutex::new(None),
                mid_body: Mutex::new(None),
                held: Mutex::new(HashMap::new()),
            });
            let (owner, downloads) = Owner::restore(&seam);
            let queue = downloads.queue.clone();
            Fixture {
                _dir: dir,
                core,
                seam,
                owner,
                downloads,
                session_id,
                blob,
                server,
                queue,
            }
        }

        fn ctx(&self) -> BlobCtx {
            self.ctx_backing_off(Duration::from_millis(1), Duration::from_millis(5))
        }

        fn ctx_backing_off(&self, base: Duration, cap: Duration) -> BlobCtx {
            let server = self.server.clone();
            let config = EngineConfig {
                backoff: Backoff { base, cap },
                jitter: Jitter::fixed(1.0),
                connector: FakeConnector::answering(move || {
                    Ok(server.clone() as Arc<dyn Transport>)
                }),
                ..EngineConfig::default()
            };
            self.downloads.ctx(
                &self.seam.link_server().unwrap(),
                self.seam.data_dir(),
                Arc::new(config),
                ExpectedRun::default(),
            )
        }

        fn status(&self) -> BlobStatus {
            self.seam.blob(self.blob.id).unwrap().unwrap().status
        }

        /// Runs the downloader until the blob's status satisfies `done`.
        async fn run_until(&self, done: impl Fn(&BlobStatus) -> bool) {
            let downloader = tokio::spawn(run_downloader(self.ctx()));
            tokio::time::timeout(Duration::from_secs(10), async {
                while !done(&self.status()) || !lock(&self.queue.queue).held().is_empty() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("blob status stuck at {:?}", self.status()));
            downloader.abort();
            // Gone once this returns, with the core handle it held.
            let _ = downloader.await;
        }

        /// The device restarts: the core opens the same data directory
        /// again and the blob queue is restored from it, as the engine does.
        /// The server stays.
        fn restarted(self) -> Fixture {
            let Fixture {
                _dir: dir,
                core,
                seam,
                owner,
                downloads,
                session_id,
                blob,
                server,
                queue,
            } = self;
            drop((core, seam, owner, downloads, queue));
            let core = Core::open_detached(dir.path()).unwrap();
            let seam = core.seam();
            let (owner, downloads) = Owner::restore(&seam);
            let queue = downloads.queue.clone();
            Fixture {
                _dir: dir,
                core,
                seam,
                owner,
                downloads,
                session_id,
                blob,
                server,
                queue,
            }
        }

        /// The blob as the open session shows it.
        fn shown(&self) -> BlobState {
            self.core
                .dispatch(Action::OpenSession(self.session_id))
                .unwrap();
            match self.core.view().screen {
                Screen::Session(view) => match &view.timeline[..] {
                    [
                        TimelineItem::Logged {
                            entry: Entry::Created { .. },
                            ..
                        },
                        TimelineItem::Logged {
                            entry:
                                Entry::ToolResult {
                                    output: Some(FullView::Blob(blob)),
                                    ..
                                },
                            ..
                        },
                    ] => blob.state.clone(),
                    other => panic!("expected the tool result, got {other:?}"),
                },
                other => panic!("expected the session, got {other:?}"),
            }
        }

        fn part(&self) -> PathBuf {
            part_path(&blob_dir(&self.seam.data_dir()), self.blob.id)
        }

        /// Registers `count` more blobs, from `from`, held by the server.
        fn held_blobs(&self, from: u64, count: usize, hold: Hold) -> Vec<BlobId> {
            let ids: Vec<_> = (0..count).map(|_| ProtoBlobId::new()).collect();
            let events = ids.iter().map(|id| Event {
                session_id: self.session_id,
                at: Utc::now(),
                command_id: None,
                context: skywave_proto::ContextId::first_of(self.session_id),
                kind: EventKind::ToolResult(ToolResult {
                    call: None,
                    is_error: false,
                    status: None,
                    preview: "held".into(),
                    lines: 1,
                    output: Some(Full::Blob(BlobRef {
                        id: *id,
                        size: 10,
                        sha256: ContentHash::of(&[0; 10]),
                    })),
                }),
            });
            self.seam
                .apply_events(&EventBatch {
                    from: Seq(from),
                    events: events.collect(),
                })
                .unwrap();
            let mut held = self.server.held.lock().unwrap();
            for id in &ids {
                held.insert(*id, hold);
            }
            ids
        }

        /// Both eager slots take a held blob; then the user asks for the
        /// fixture's blob, which must still arrive.
        async fn want_past_held_eager(&self, hold: Hold) {
            let held = self.held_blobs(3, 2, hold);
            self.queue.set_policy(BlobPolicy::Eager, &[]);
            self.queue.registered(&held);
            let downloader = tokio::spawn(run_downloader(self.ctx()));
            tokio::time::timeout(Duration::from_secs(10), async {
                while lock(&self.queue.queue).held().len() < 2
                    || self.server.calls.load(Ordering::SeqCst) < 2
                {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("both eager slots take a held blob");

            self.queue.want(self.blob.id);
            tokio::time::timeout(Duration::from_secs(10), async {
                while !matches!(self.status(), BlobStatus::Available { .. }) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("blob status stuck at {:?}", self.status()));
            let active = lock(&self.queue.queue).held().clone();
            downloader.abort();
            assert_eq!(active, held.into_iter().collect(), "still held");
        }
    }

    /// `count` lines of text.
    fn text(count: usize) -> Vec<u8> {
        (0..count)
            .flat_map(|i| format!("line {i}\n").into_bytes())
            .collect()
    }

    impl Fixture {
        /// Makes the fixture's blob `Available` with the server's content,
        /// then applies, at `seq`, the server's crop of it to `keep`.
        /// Returns the crop, pending, and what it makes.
        fn held_and_cropped(&self, seq: u64, keep: &[LineSpan]) -> (PendingCrop, Vec<u8>) {
            let dir = blob_dir(&self.seam.data_dir());
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(self.blob.id.0.to_string());
            std::fs::write(&path, &self.server.content).unwrap();
            self.seam
                .blob_status(self.blob.id, BlobStatus::Available { path })
                .unwrap();
            let mut made = Vec::new();
            let lines = skywave_proto::crop::crop(&self.server.content[..], &mut made, keep)
                .unwrap()
                .lines;
            let into = BlobRef {
                id: ProtoBlobId::new(),
                size: made.len() as u64,
                sha256: ContentHash::of(&made),
            };
            let applied = self
                .seam
                .apply_events(&EventBatch {
                    from: Seq(seq),
                    events: vec![Event {
                        session_id: self.session_id,
                        at: Utc::now(),
                        command_id: Some(skywave_proto::CommandId::new()),
                        context: skywave_proto::ContextId::first_of(self.session_id),
                        kind: EventKind::BlobCropped {
                            blob: self.blob.id,
                            holds: skywave_proto::BlobUse::ToolOutput,
                            into,
                            kept: keep.to_vec(),
                            lines,
                            by: DeviceId::new(),
                        },
                    }],
                })
                .unwrap();
            let [crop] = applied.local_crops[..] else {
                panic!("expected one pending crop: {applied:?}");
            };
            (crop, made)
        }

        /// Runs `downloader` until the local crop of `crop` ended (its old
        /// blob gone) and every worker let go.
        async fn until_crop_ended(&self, crop: PendingCrop) {
            tokio::time::timeout(Duration::from_secs(10), async {
                while self.seam.blob(crop.from).unwrap().is_some()
                    || !lock(&self.queue.queue).held().is_empty()
                {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("the crop never ended: {:?}", lock(&self.queue.queue)));
        }
    }

    /// A worker that claims a blob queued for a fetch (asked for before
    /// the engine queued its crop) makes the pending crop instead; the
    /// crop queued late finds nothing left to do.
    #[tokio::test]
    async fn a_blob_claimed_for_a_fetch_is_cropped_locally_first() {
        let bytes = text(40);
        let f = Fixture::new(bytes.len() as u64, bytes.clone(), bytes.len() as u64);
        let (crop, made) = f.held_and_cropped(3, &[LineSpan { first: 2, count: 5 }]);
        f.queue.want(crop.into);
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        f.until_crop_ended(crop).await;
        f.queue.local_crops(&[crop]);
        tokio::time::timeout(Duration::from_secs(10), async {
            while !waiting(&f.queue).is_empty() || !lock(&f.queue.queue).held().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the late crop is let go");
        downloader.abort();

        let BlobStatus::Available { path } = f.seam.blob(crop.into).unwrap().unwrap().status else {
            panic!("the crop is made");
        };
        assert_eq!(std::fs::read(path).unwrap(), made);
        assert_eq!(f.server.calls.load(Ordering::SeqCst), 0, "nothing fetched");
    }

    /// Both eager workers backing off from blobs the server cannot serve
    /// (here for a minute) let go of them for a local crop, which needs no
    /// network: it is made at once.
    #[tokio::test]
    async fn a_local_crop_never_waits_on_eager_workers_backing_off() {
        let bytes = text(40);
        let f = Fixture::new(bytes.len() as u64, bytes.clone(), bytes.len() as u64);
        let held = f.held_blobs(3, 2, Hold::Offline);
        f.queue.set_policy(BlobPolicy::Eager, &[]);
        f.queue.registered(&held);
        let minute = Duration::from_secs(60);
        let downloader = tokio::spawn(run_downloader(f.ctx_backing_off(minute, minute)));
        tokio::time::timeout(Duration::from_secs(10), async {
            while lock(&f.queue.queue).held().len() < 2 || f.server.calls.load(Ordering::SeqCst) < 2
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("both eager slots back off from a held blob");

        let (crop, made) = f.held_and_cropped(5, &[LineSpan { first: 0, count: 3 }]);
        f.queue.local_crops(&[crop]);
        tokio::time::timeout(Duration::from_secs(10), async {
            while !matches!(
                f.seam.blob(crop.into).unwrap().unwrap().status,
                BlobStatus::Available { .. }
            ) || f.seam.blob(crop.from).unwrap().is_some()
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the crop is made while the eager workers back off");
        let kept: Vec<_> = {
            let queue = lock(&f.queue.queue);
            let waiting = queue.waiting().into_iter().map(|(id, _)| id);
            waiting.chain(queue.held().iter().copied()).collect()
        };
        downloader.abort();
        let BlobStatus::Available { path } = f.seam.blob(crop.into).unwrap().unwrap().status else {
            unreachable!()
        };
        assert_eq!(std::fs::read(path).unwrap(), made);
        for id in &held {
            assert!(kept.contains(id), "{id:?} is queued again or taken back");
        }
    }

    /// A held copy that no longer crops to the server's bytes, under
    /// `OnDemand`: the bad crop is deleted, the old blob purged, and the
    /// cropped blob, not asked for, is not fetched. Checked once the
    /// worker let go of it, after it decided.
    #[tokio::test]
    async fn a_failed_local_crop_fetches_nothing_unless_wanted() {
        let bytes = text(40);
        let f = Fixture::new(bytes.len() as u64, bytes.clone(), bytes.len() as u64);
        let (crop, _) = f.held_and_cropped(3, &[LineSpan { first: 2, count: 5 }]);
        let BlobStatus::Available { path } = f.status() else {
            unreachable!()
        };
        std::fs::write(&path, bytes.to_ascii_uppercase()).unwrap();
        f.queue.local_crops(&[crop]);
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        f.until_crop_ended(crop).await;
        downloader.abort();

        assert_eq!(f.server.calls.load(Ordering::SeqCst), 0, "nothing fetched");
        assert_eq!(
            f.seam.blob(crop.into).unwrap().unwrap().status,
            BlobStatus::NotDownloaded
        );
        let dir = blob_dir(&f.seam.data_dir());
        for id in [crop.into, crop.from] {
            assert!(!dir.join(id.0.to_string()).exists());
            assert!(!part_path(&dir, id).exists());
        }
    }

    fn content(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    /// A blob's disk filling up: its `.part` writes find it full once they
    /// would reach past `room` bytes.
    #[derive(Debug, Clone, Copy)]
    struct FullDisk {
        id: BlobId,
        room: u64,
        /// The first write past `room` returns as if it landed and is
        /// lost, as tokio's background write does; the next one fails.
        late: bool,
    }

    /// The full disks, by blob id. Ids are fresh per test, so tests
    /// running at once never share an entry.
    static FULL_DISK: Mutex<Vec<FullDisk>> = Mutex::new(Vec::new());

    /// Blobs whose progress reports find the replica full (`SQLITE_FULL`)
    /// once they count more than the bytes given; by id, as above.
    static FULL_REPLICA: Mutex<Vec<(BlobId, u64)>> = Mutex::new(Vec::new());

    /// What a write [`write_chunk`] makes does, as [`disk_room`] says.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Write {
        Lands,
        /// Returns as if written; nothing reaches the file.
        Lost,
    }

    /// The fault [`write_chunk`] injects: a write of `id` up to byte `end`
    /// fails as `ENOSPC` does once that blob's disk is full (a late disk
    /// loses that write and fails the next).
    pub(super) fn disk_room(id: BlobId, end: u64) -> std::io::Result<Write> {
        let mut disks = lock(&FULL_DISK);
        let Some(disk) = disks.iter_mut().find(|d| d.id == id && end > d.room) else {
            return Ok(Write::Lands);
        };
        if std::mem::replace(&mut disk.late, false) {
            return Ok(Write::Lost);
        }
        Err(std::io::ErrorKind::StorageFull.into())
    }

    /// The fault a progress report injects: the replica refuses a report
    /// of `got` bytes of `id` as its owner does on a full disk.
    pub(super) fn replica_room(id: BlobId, got: u64) -> Result<(), BlobRefusal> {
        let full = (lock(&FULL_REPLICA).iter()).any(|&(blob, room)| blob == id && got > room);
        if full {
            Err(BlobRefusal::DiskFull)
        } else {
            Ok(())
        }
    }

    fn fill_disk(id: BlobId, room: u64) {
        lock(&FULL_DISK).push(FullDisk {
            id,
            room,
            late: false,
        });
    }

    fn free_disk(id: BlobId) {
        lock(&FULL_DISK).retain(|disk| disk.id != id);
        lock(&FULL_REPLICA).retain(|&(blob, _)| blob != id);
    }

    impl Fixture {
        /// Neither worker slot would take a blob now: asked directly, the
        /// queue's `next` hands out nothing on its first look.
        async fn takes_nothing(&self) -> bool {
            for slot in [Slot::Any, Slot::Wanted] {
                let first_look = tokio::time::timeout(Duration::ZERO, self.queue.next(slot));
                if first_look.await.is_ok() {
                    return false;
                }
            }
            true
        }
    }

    /// Waits for `done`, polling.
    async fn until(what: &str, done: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("never {what}"));
    }

    impl Fixture {
        /// The queue paused on a full disk, every worker idle.
        fn paused_idle(&self) -> bool {
            let queue = lock(&self.queue.queue);
            queue.is_paused() && queue.held().is_empty()
        }

        fn settings(&self) -> crate::SettingsView {
            self.core
                .dispatch(Action::Navigate(crate::Route::Settings))
                .unwrap();
            match self.core.view().screen {
                Screen::Settings(view) => view,
                other => panic!("expected settings, got {other:?}"),
            }
        }
    }

    /// A report the replica refuses as full (`SQLITE_FULL`) pauses like a
    /// full blob file, instead of retrying it forever; the `.part` stays.
    #[tokio::test]
    async fn a_full_replica_pauses_downloads_too() {
        let f = Fixture::new(5000, content(5000), 5000);
        // Two chunks, then the body breaks: the try reports what it got.
        *f.server.break_after.lock().unwrap() = Some(2);
        lock(&FULL_REPLICA).push((f.blob.id, 0));
        f.queue.want(f.blob.id);
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        until("paused", || f.paused_idle()).await;
        assert!(f.takes_nothing().await);
        assert_eq!(f.server.calls.load(Ordering::SeqCst), 1, "not retried");
        let started = BlobStatus::Downloading {
            got: 0,
            path: f.part(),
        };
        assert_eq!(f.status(), started, "only the report that made it");
        assert_eq!(std::fs::metadata(f.part()).unwrap().len(), 2000, "kept");

        free_disk(f.blob.id);
        f.queue.want(f.blob.id);
        until("downloaded", || {
            matches!(f.status(), BlobStatus::Available { .. })
        })
        .await;
        downloader.abort();
    }

    /// A write that failed in the background reports on the next one: the
    /// progress recorded then counts only what the synced file holds, not
    /// the lost chunk the write before had counted.
    #[tokio::test]
    async fn a_late_disk_full_records_only_what_landed() {
        let f = Fixture::new(5000, content(5000), 5000);
        lock(&FULL_DISK).push(FullDisk {
            id: f.blob.id,
            room: 2500,
            late: true,
        });
        f.queue.want(f.blob.id);
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        until("paused", || f.paused_idle()).await;
        downloader.abort();
        let _ = downloader.await;
        // Chunk three "landed", chunk four failed: 3000 counted, 2000 held.
        let kept = BlobStatus::Downloading {
            got: 2000,
            path: f.part(),
        };
        assert_eq!(f.status(), kept);
        assert_eq!(std::fs::metadata(f.part()).unwrap().len(), 2000);

        free_disk(f.blob.id);
        f.queue.want(f.blob.id);
        f.run_until(|status| matches!(status, BlobStatus::Available { .. }))
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0, 2000], "resumed");
    }

    /// A write that finds the disk full keeps what the blob got (`.part`
    /// and recorded progress, `Downloading`, not `Failed`) and pauses every
    /// download, eager ones registered meanwhile too; the views say so.
    /// Asking for a download resumes them all, the blob from what it kept.
    #[tokio::test]
    async fn a_full_disk_keeps_the_download_and_pauses_every_download() {
        let f = Fixture::new(5000, content(5000), 5000);
        fill_disk(f.blob.id, 2500);
        f.queue
            .set_policy(BlobPolicy::Eager, &f.seam.blobs().unwrap());
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        until("paused", || f.paused_idle()).await;

        let kept = BlobStatus::Downloading {
            got: 2000,
            path: f.part(),
        };
        assert_eq!(f.status(), kept, "the two chunks written are recorded");
        assert!(std::fs::metadata(f.part()).unwrap().len() >= 2000);
        assert_eq!(waiting(&f.queue), [(f.blob.id, false)], "at the front");
        assert_eq!(
            f.shown(),
            BlobState::Downloading {
                got: 2000,
                size: 5000,
                paused: Some(Pause::DiskFull),
            }
        );
        assert!(f.settings().blobs_disk_full);

        // Eager blobs registered while paused wait too.
        let later = f.held_blobs(3, 2, Hold::Offline);
        f.queue.registered(&later);
        let queued = [(f.blob.id, false), (later[0], false), (later[1], false)];
        assert_eq!(waiting(&f.queue), queued);
        assert!(f.takes_nothing().await, "no slot takes one while paused");
        assert_eq!(waiting(&f.queue), queued, "and none is taken");
        assert!(lock(&f.queue.queue).held().is_empty());
        assert_eq!(f.server.calls.load(Ordering::SeqCst), 1, "none tried");

        // The user frees space and asks for it.
        free_disk(f.blob.id);
        f.core.dispatch(Action::DownloadBlob(f.blob.id)).unwrap();
        f.queue.want(f.blob.id);
        assert!(!f.settings().blobs_disk_full, "resumed at once");
        until("downloaded, eager blobs tried", || {
            matches!(f.status(), BlobStatus::Available { .. })
                && f.server.calls.load(Ordering::SeqCst) >= 3
        })
        .await;
        downloader.abort();
        assert_eq!(*f.server.froms.lock().unwrap(), [0, 2000], "resumed");
    }

    /// A disk still full when asked again pauses again at the first write,
    /// keeping the same progress; a restart, which forgets the pause,
    /// resumes what the store says was downloading.
    #[tokio::test]
    async fn a_restart_resumes_a_download_paused_on_a_full_disk() {
        let f = Fixture::new(5000, content(5000), 5000);
        fill_disk(f.blob.id, 2500);
        f.queue.want(f.blob.id);
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        until("paused", || f.paused_idle()).await;
        assert_eq!(waiting(&f.queue), [(f.blob.id, true)]);

        f.queue.want(f.blob.id);
        until("tried again", || f.server.calls.load(Ordering::SeqCst) >= 2).await;
        until("paused again", || f.paused_idle()).await;
        downloader.abort();
        let _ = downloader.await;
        let kept = BlobStatus::Downloading {
            got: 2000,
            path: f.part(),
        };
        assert_eq!(f.status(), kept);
        assert_eq!(*f.server.froms.lock().unwrap(), [0, 2000]);

        let f = f.restarted();
        assert!(!lock(&f.queue.queue).is_paused());
        assert!(!f.settings().blobs_disk_full);
        assert_eq!(waiting(&f.queue), [(f.blob.id, true)]);
        free_disk(f.blob.id);
        f.run_until(|status| matches!(status, BlobStatus::Available { .. }))
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0, 2000, 2000]);
    }

    #[test]
    fn read_head_reads_at_most_max_bytes_lossily() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob");
        std::fs::write(&path, b"ab\xffcdef").unwrap();
        assert_eq!(read_head(&path, 4).unwrap(), ("ab\u{fffd}c".to_owned(), 7));
        assert_eq!(
            read_head(&path, 100).unwrap(),
            ("ab\u{fffd}cdef".to_owned(), 7)
        );
        assert!(read_head(&dir.path().join("gone"), 4).is_err());
    }

    #[tokio::test]
    async fn a_broken_body_resumes_from_the_part_file() {
        let bytes = content(10_500);
        let f = Fixture::new(10_500, bytes.clone(), 10_500);
        *f.server.break_after.lock().unwrap() = Some(4);
        f.queue.want(f.blob.id);
        f.run_until(|s| matches!(s, BlobStatus::Available { .. }))
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0, 4000]);
        let BlobStatus::Available { path } = f.status() else {
            unreachable!()
        };
        assert!(path.is_absolute());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(!f.part().exists());
    }

    /// Bytes inside the recorded range are only checked by the hash: a
    /// part file whose kept bytes are wrong is caught at the end, deleted
    /// and fetched again from zero, and the right content then renamed.
    #[tokio::test]
    async fn a_resumed_part_file_with_wrong_bytes_is_fetched_again_from_zero() {
        let bytes = content(5000);
        for kept in [2000u64, 5000] {
            let f = Fixture::new(5000, bytes.clone(), 5000);
            std::fs::create_dir_all(blob_dir(&f.seam.data_dir())).unwrap();
            std::fs::write(f.part(), vec![7u8; kept as usize]).unwrap();
            f.seam
                .blob_status(
                    f.blob.id,
                    BlobStatus::Downloading {
                        got: kept,
                        path: f.part(),
                    },
                )
                .unwrap();
            f.queue.want(f.blob.id);
            f.run_until(|s| matches!(s, BlobStatus::Available { .. }))
                .await;
            // A whole kept file needs no request before its check.
            let froms: &[u64] = if kept == 5000 { &[0] } else { &[kept, 0] };
            assert_eq!(*f.server.froms.lock().unwrap(), froms, "kept {kept}");
            let BlobStatus::Available { path } = f.status() else {
                unreachable!()
            };
            assert_eq!(std::fs::read(path).unwrap(), bytes, "kept {kept}");
            assert!(!f.part().exists());
        }
    }

    /// A server that keeps serving bytes other than the hash promises gets
    /// two tries from zero, then the blob fails, with no file left.
    #[tokio::test]
    async fn content_that_keeps_hashing_wrong_fails_after_a_second_try() {
        let promised = ContentHash::of(b"other content");
        let f = Fixture::hashed(5000, promised, content(5000), 5000);
        f.queue.want(f.blob.id);
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        tokio::time::timeout(Duration::from_secs(10), async {
            while f.server.calls.load(Ordering::SeqCst) < 2
                || !lock(&f.queue.queue).held().is_empty()
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the worker lets the blob go");
        // Well past the backoff a retry would wait.
        tokio::time::sleep(Duration::from_millis(50)).await;
        downloader.abort();

        assert_eq!(
            *f.server.froms.lock().unwrap(),
            [0, 0],
            "two tries, no more"
        );
        let actual = ContentHash::of(&content(5000));
        let reason = format!("blob content hash mismatch: expected {promised}, got {actual}");
        assert_eq!(
            f.status(),
            BlobStatus::Failed {
                reason: reason.clone()
            }
        );
        assert!(!f.part().exists());
        let done = blob_dir(&f.seam.data_dir()).join(f.blob.id.0.to_string());
        assert!(!done.exists(), "never renamed");
        assert_eq!(f.shown(), BlobState::Failed { size: 5000, reason });
        // Asking again starts over with a fresh allowance.
        f.core.dispatch(Action::DownloadBlob(f.blob.id)).unwrap();
        assert_eq!(f.shown(), BlobState::Requested { size: 5000 });
    }

    #[tokio::test]
    async fn a_server_size_other_than_the_events_is_refused() {
        // The server claims more than the event did.
        let f = Fixture::new(5000, content(6000), 6000);
        f.queue.want(f.blob.id);
        f.run_until(|_| f.server.calls.load(Ordering::SeqCst) >= 1)
            .await;
        assert!(matches!(f.status(), BlobStatus::Failed { .. }));
        assert!(!f.part().exists());
        assert_eq!(f.server.calls.load(Ordering::SeqCst), 1, "not retried");
        // It says why it stopped, until asked for again.
        assert_eq!(
            f.shown(),
            BlobState::Failed {
                size: 5000,
                reason: "blob size mismatch: expected 5000 bytes, the server has 6000".into()
            }
        );
        f.core.dispatch(Action::DownloadBlob(f.blob.id)).unwrap();
        assert_eq!(f.shown(), BlobState::Requested { size: 5000 });
    }

    /// The reason a blob of the fixture's fails with: the server has more
    /// than the event promised.
    const TOO_BIG: &str = "blob size mismatch: expected 5000 bytes, the server has 6000";

    /// A fixture whose blob was asked for and given up on at the first try.
    async fn failed_fixture() -> Fixture {
        let f = Fixture::new(5000, content(6000), 6000);
        f.queue.want(f.blob.id);
        f.run_until(|_| f.server.calls.load(Ordering::SeqCst) >= 1)
            .await;
        let failed = BlobStatus::Failed {
            reason: TOO_BIG.into(),
        };
        assert_eq!(f.status(), failed);
        f
    }

    /// A blob given up on stays `Failed`, with its reason, over a restart,
    /// and `Eager` does not queue it again, on startup or when switched
    /// to; a blob that never failed is queued as ever.
    #[tokio::test]
    async fn a_failed_blob_stays_failed_over_a_restart() {
        let f = failed_fixture().await;
        let [never_tried] = f.held_blobs(3, 1, Hold::Offline)[..] else {
            unreachable!()
        };
        f.core
            .dispatch(Action::SetBlobPolicy(BlobPolicy::Eager))
            .unwrap();

        let f = f.restarted();
        let failed = BlobStatus::Failed {
            reason: TOO_BIG.into(),
        };
        assert_eq!(f.status(), failed);
        assert_eq!(waiting(&f.queue), [(never_tried, false)]);
        f.queue
            .set_policy(BlobPolicy::Eager, &f.seam.blobs().unwrap());
        assert_eq!(waiting(&f.queue), [(never_tried, false)], "nor switched to");
        assert_eq!(
            f.server.calls.load(Ordering::SeqCst),
            1,
            "never tried again"
        );
    }

    /// Only asking again tries a blob that failed before a restart: it is
    /// fetched once more, and fails again for the same reason.
    #[tokio::test]
    async fn asking_for_a_failed_blob_after_a_restart_tries_it_again() {
        let f = failed_fixture().await.restarted();
        assert!(waiting(&f.queue).is_empty(), "nothing queued it");
        assert_eq!(
            f.shown(),
            BlobState::Failed {
                size: 5000,
                reason: TOO_BIG.into()
            },
            "and it still says why"
        );

        f.core.dispatch(Action::DownloadBlob(f.blob.id)).unwrap();
        assert_eq!(f.shown(), BlobState::Requested { size: 5000 });
        // The engine's part: the request reaches the queue.
        f.queue.want(f.blob.id);
        f.run_until(|_| f.server.calls.load(Ordering::SeqCst) >= 2)
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0, 0]);
        assert_eq!(
            f.status(),
            BlobStatus::Failed {
                reason: TOO_BIG.into()
            }
        );
    }

    #[tokio::test]
    async fn a_body_longer_than_the_blob_is_refused() {
        // The server claims the right size but sends more bytes.
        let f = Fixture::new(5000, content(7000), 5000);
        f.queue.want(f.blob.id);
        f.run_until(|_| f.server.calls.load(Ordering::SeqCst) >= 1)
            .await;
        assert!(matches!(f.status(), BlobStatus::Failed { .. }));
        assert!(!f.part().exists());
    }

    /// An empty blob (the server makes them, e.g. a conflicted file's diff)
    /// is whole before any byte arrives: it settles without a request,
    /// through the same size and hash check, as an empty file.
    #[tokio::test]
    async fn an_empty_blob_settles_available_without_a_request() {
        let f = Fixture::new(0, Vec::new(), 0);
        f.queue.want(f.blob.id);
        f.run_until(|s| matches!(s, BlobStatus::Available { .. }))
            .await;
        assert_eq!(f.server.calls.load(Ordering::SeqCst), 0);
        let BlobStatus::Available { path } = f.status() else {
            unreachable!()
        };
        assert_eq!(std::fs::read(&path).unwrap(), b"");
        assert!(!f.part().exists());
        assert_eq!(f.shown(), BlobState::Available { path });
    }

    /// The empty blob still goes through the hash check: one promising
    /// other content fails rather than settling.
    #[tokio::test]
    async fn an_empty_blob_promising_other_content_fails() {
        let promised = ContentHash::of(b"other content");
        let f = Fixture::hashed(0, promised, Vec::new(), 0);
        f.queue.want(f.blob.id);
        f.run_until(|_| matches!(f.shown(), BlobState::Failed { .. }))
            .await;
        let actual = ContentHash::of(b"");
        let reason = format!("blob content hash mismatch: expected {promised}, got {actual}");
        assert_eq!(
            f.status(),
            BlobStatus::Failed {
                reason: reason.clone()
            }
        );
        assert!(!f.part().exists());
        assert_eq!(f.shown(), BlobState::Failed { size: 0, reason });
        assert_eq!(f.server.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn an_oversized_part_file_starts_over() {
        let bytes = content(3000);
        let f = Fixture::new(3000, bytes.clone(), 3000);
        std::fs::create_dir_all(blob_dir(&f.seam.data_dir())).unwrap();
        std::fs::write(f.part(), vec![7u8; 4000]).unwrap();
        f.queue.want(f.blob.id);
        f.run_until(|s| matches!(s, BlobStatus::Available { .. }))
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0]);
        let BlobStatus::Available { path } = f.status() else {
            unreachable!()
        };
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    #[tokio::test]
    async fn purge_during_download_leaves_no_file_and_no_retry() {
        let f = Fixture::new(5000, content(5000), 5000);
        f.seam
            .apply_events(&EventBatch {
                from: Seq(3),
                events: vec![Event {
                    session_id: f.session_id,
                    at: Utc::now(),
                    command_id: Some(skywave_proto::CommandId::new()),
                    context: skywave_proto::ContextId::first_of(f.session_id),
                    kind: EventKind::SessionArchived {
                        archived: true,
                        by: DeviceId::new(),
                    },
                }],
            })
            .unwrap();
        // The session is deleted here while the server starts sending.
        let (core, session_id) = (f.core.clone(), f.session_id);
        *f.server.on_blob.lock().unwrap() = Some(Box::new(move || {
            core.dispatch(Action::DeleteSessionLocally { session_id })
                .unwrap();
        }));
        f.queue.want(f.blob.id);
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        tokio::time::timeout(Duration::from_secs(10), async {
            while f.server.calls.load(Ordering::SeqCst) == 0
                || !lock(&f.queue.queue).held().is_empty()
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the worker lets the blob go");
        // Well past the backoff a retry would wait.
        tokio::time::sleep(Duration::from_millis(50)).await;
        downloader.abort();

        assert_eq!(f.server.calls.load(Ordering::SeqCst), 1, "not retried");
        assert!(waiting(&f.queue).is_empty());
        assert_eq!(f.seam.blob(f.blob.id).unwrap(), None);
        assert!(!f.part().exists(), "the part file it wrote is gone");
        let done = blob_dir(&f.seam.data_dir()).join(f.blob.id.0.to_string());
        assert!(!done.exists());
    }

    /// Workdir blob ids recur: a refresh purges the blob a worker is
    /// writing and the next one names it again. The stale download must not
    /// write for the new registration, and the request the pane makes for
    /// the new one, while the worker still holds the blob, is kept and
    /// downloaded afresh once it lets go.
    #[tokio::test]
    async fn a_blob_purged_and_registered_again_while_held_downloads_afresh() {
        use skywave_proto::{ChangesResult, FileBody, FileResult};

        use crate::view::{WorkdirBody, WorkdirPane};
        use crate::workdir::{WorkdirAnswer, WorkdirAsk};

        let bytes = content(5000);
        let f = Fixture::new(5000, bytes.clone(), 5000);
        let blob = BlobRef {
            id: ProtoBlobId::new(),
            size: 5000,
            sha256: ContentHash::of(&bytes),
        };
        // Plays the engine for the requests waiting: answers every workdir
        // read (the file's with `content`), returns the downloads asked for.
        let serve = {
            let (seam, owner) = (f.seam.clone(), f.owner.clone());
            move |content: FileBody| {
                let mut downloads = Vec::new();
                loop {
                    let requests = owner.take_requests();
                    if requests.is_empty() {
                        return downloads;
                    }
                    for request in requests {
                        match request {
                            Request::Workdir { req, ask } => {
                                let answer = match ask {
                                    WorkdirAsk::Changes { .. } => {
                                        WorkdirAnswer::Changes(ChangesResult::NotGit)
                                    }
                                    _ => WorkdirAnswer::File(FileResult::File {
                                        at: Utc::now(),
                                        path: "a.txt".into(),
                                        size: 5000,
                                        content: content.clone(),
                                    }),
                                };
                                seam.workdir_answered(req, ask, Ok(answer)).unwrap();
                            }
                            Request::DownloadBlob(id) => downloads.push(id),
                            _ => {}
                        }
                    }
                }
            }
        };
        f.core
            .dispatch(Action::OpenWorkdir {
                session_id: f.session_id,
            })
            .unwrap();
        f.core
            .dispatch(Action::ShowWorkdir(WorkdirPane::File {
                path: "a.txt".into(),
            }))
            .unwrap();
        assert_eq!(serve(FileBody::Blob(blob.clone())), [blob.id]);
        f.queue.want(blob.id);

        let (core, queue, again) = (f.core.clone(), f.queue.clone(), blob.clone());
        let seam = f.seam.clone();
        *f.server.mid_body.lock().unwrap() = Some(Box::new(move || {
            // What the running download holds.
            let (_, held) = seam.leased_blob(again.id).unwrap().unwrap();
            // Refreshed twice mid-download: gone, then named again.
            core.dispatch(Action::RefreshWorkdir).unwrap();
            assert!(serve(FileBody::Binary).is_empty());
            core.dispatch(Action::RefreshWorkdir).unwrap();
            let downloads = serve(FileBody::Blob(again.clone()));
            // The row is back, but not for the download running: what it
            // would report is refused and the new row stays untouched.
            let done = BlobStatus::Available {
                path: "/gone".into(),
            };
            assert!(matches!(
                seam.leased_blob_status(again.id, held, done),
                Err(CoreError::Store(crate::store::StoreError::UnknownBlob(_)))
            ));
            assert_eq!(
                seam.blob(again.id).unwrap().map(|b| b.status),
                Some(BlobStatus::NotDownloaded)
            );
            // The pane on screen asks for it again, as the engine passes on.
            assert_eq!(downloads, [again.id]);
            queue.want(again.id);
        }));
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        let status = || f.seam.blob(blob.id).unwrap().map(|b| b.status);
        tokio::time::timeout(Duration::from_secs(10), async {
            while !matches!(status(), Some(BlobStatus::Available { .. }))
                || !lock(&f.queue.queue).held().is_empty()
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("blob status stuck at {:?}", status()));
        downloader.abort();

        assert_eq!(*f.server.froms.lock().unwrap(), [0, 0], "downloaded afresh");
        let Some(BlobStatus::Available { path }) = status() else {
            unreachable!()
        };
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        assert!(!part_path(&blob_dir(&f.seam.data_dir()), blob.id).exists());
        let Screen::Workdir(view) = f.core.view().screen else {
            panic!("expected the workdir screen");
        };
        let WorkdirBody::File {
            blob: Some(shown), ..
        } = view.body
        else {
            panic!("expected the file, got {:?}", view.body);
        };
        assert!(matches!(shown.state, BlobState::Available { .. }));
    }

    #[tokio::test]
    async fn a_wanted_blob_passes_stalled_eager_downloads() {
        let bytes = content(3000);
        let f = Fixture::new(3000, bytes.clone(), 3000);
        f.want_past_held_eager(Hold::Stall).await;
        let BlobStatus::Available { path } = f.status() else {
            unreachable!()
        };
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    #[tokio::test]
    async fn a_wanted_blob_passes_eager_downloads_retrying_offline() {
        let f = Fixture::new(3000, content(3000), 3000);
        f.want_past_held_eager(Hold::Offline).await;
    }

    /// An eager worker waiting out an hour's backoff on a blob the user
    /// then asks for lets it go at once, and the Wanted worker fetches it.
    #[tokio::test]
    async fn an_eager_worker_backing_off_hands_a_blob_asked_for_to_the_wanted_slot() {
        let bytes = content(3000);
        let f = Fixture::new(3000, bytes.clone(), 3000);
        f.server
            .held
            .lock()
            .unwrap()
            .insert(f.blob.id, Hold::Offline);
        f.queue.set_policy(BlobPolicy::Eager, &[]);
        f.queue.registered(&[f.blob.id]);
        let hour = Duration::from_secs(3600);
        let downloader = tokio::spawn(run_downloader(f.ctx_backing_off(hour, hour)));
        tokio::time::timeout(Duration::from_secs(10), async {
            while f.server.calls.load(Ordering::SeqCst) < 1 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("an eager worker tries the blob");
        assert!(lock(&f.queue.queue).held().contains(&f.blob.id));

        f.server.held.lock().unwrap().clear();
        f.queue.want(f.blob.id);
        tokio::time::timeout(Duration::from_secs(10), async {
            while !matches!(f.status(), BlobStatus::Available { .. }) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("blob status stuck at {:?}", f.status()));
        downloader.abort();
        assert_eq!(f.server.calls.load(Ordering::SeqCst), 2, "one more try");
        let BlobStatus::Available { path } = f.status() else {
            unreachable!()
        };
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    /// An empty queue whose changes nobody hears of.
    fn ownerless_queue() -> BlobQueue {
        BlobQueue::new(Queue::default(), SyncReports::new(|_| {}))
    }

    /// Polls `future` once: `Some` if it is ready.
    async fn ready_now<F: Future>(future: F) -> Option<F::Output> {
        tokio::time::timeout(Duration::ZERO, future).await.ok()
    }

    #[tokio::test(start_paused = true)]
    async fn a_wanted_blob_whose_eager_try_fails_goes_to_the_wanted_slot_next() {
        let queue = ownerless_queue();
        let id = ProtoBlobId::new();
        let hour = Duration::from_secs(3600);
        queue.set_policy(BlobPolicy::Eager, &[]);
        queue.registered(&[id]);
        let claim = ready_now(queue.next(Slot::Any)).await.expect("queued");
        let wanted = queue.next(Slot::Wanted);
        tokio::pin!(wanted);
        assert!(ready_now(&mut wanted).await.is_none(), "nothing asked for");

        // Not asked for: the eager worker waits out its backoff.
        let start = tokio::time::Instant::now();
        let claim = queue.back_off(claim, hour).await.expect("kept");
        assert_eq!(start.elapsed(), hour);

        // Asked for: it lets the blob go at once, to the Wanted worker
        // alone.
        queue.want(id);
        let start = tokio::time::Instant::now();
        assert!(queue.back_off(claim, hour).await.is_none(), "handed over");
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert_eq!(waiting(&queue), [(id, true)]);
        assert!(ready_now(queue.next(Slot::Any)).await.is_none(), "reserved");
        let taken = ready_now(&mut wanted)
            .await
            .expect("the Wanted worker takes it");
        assert_eq!(taken.item, Queued::wanted(id));
    }

    /// While the Wanted worker is busy, an eager worker keeps the blob
    /// asked for and backs off as before.
    #[tokio::test(start_paused = true)]
    async fn a_wanted_blob_stays_with_its_eager_worker_while_the_wanted_slot_is_busy() {
        let queue = ownerless_queue();
        let (busy, id) = (ProtoBlobId::new(), ProtoBlobId::new());
        let hour = Duration::from_secs(3600);
        queue.want(busy);
        let _busy = ready_now(queue.next(Slot::Wanted))
            .await
            .expect("asked for");
        queue.set_policy(BlobPolicy::Eager, &[]);
        queue.registered(&[id]);
        let claim = ready_now(queue.next(Slot::Any)).await.expect("queued");
        queue.want(id);
        let start = tokio::time::Instant::now();
        assert!(queue.back_off(claim, hour).await.is_some(), "kept");
        assert_eq!(start.elapsed(), hour);
    }

    /// Two eager workers back off from blobs asked for while the Wanted
    /// worker is idle: it takes one, and the other stays with its eager
    /// worker rather than waiting behind the first.
    #[tokio::test(start_paused = true)]
    async fn one_idle_wanted_slot_takes_one_handed_over_blob() {
        let queue = ownerless_queue();
        let (a, b) = (ProtoBlobId::new(), ProtoBlobId::new());
        let hour = Duration::from_secs(3600);
        // Both resumed (asked for), both taken by the eager workers first.
        queue.want(b);
        queue.want(a);
        let claim_a = ready_now(queue.next(Slot::Any)).await.expect("queued");
        let claim_b = ready_now(queue.next(Slot::Any)).await.expect("queued");
        assert_eq!((claim_a.item.id, claim_b.item.id), (a, b));
        let wanted = queue.next(Slot::Wanted);
        tokio::pin!(wanted);
        assert!(ready_now(&mut wanted).await.is_none(), "idle");

        // Both tries fail before the Wanted worker runs again.
        assert!(queue.back_off(claim_a, hour).await.is_none(), "handed over");
        let start = tokio::time::Instant::now();
        let _claim_b = queue.back_off(claim_b, hour).await.expect("kept");
        assert_eq!(start.elapsed(), hour);
        let taken = ready_now(&mut wanted).await.expect("takes a");
        assert_eq!(taken.item.id, a);
        assert!(waiting(&queue).is_empty());
    }

    /// A blob asked for after one was handed over does not pass it: the
    /// Wanted worker takes the handed-over blob first.
    #[tokio::test(start_paused = true)]
    async fn the_wanted_slot_takes_a_handed_over_blob_before_a_newer_request() {
        let queue = ownerless_queue();
        let (a, x) = (ProtoBlobId::new(), ProtoBlobId::new());
        queue.set_policy(BlobPolicy::Eager, &[]);
        queue.registered(&[a]);
        let claim = ready_now(queue.next(Slot::Any)).await.expect("queued");
        let wanted = queue.next(Slot::Wanted);
        tokio::pin!(wanted);
        assert!(ready_now(&mut wanted).await.is_none(), "idle");
        queue.want(a);
        assert!(
            queue
                .back_off(claim, Duration::from_secs(3600))
                .await
                .is_none()
        );

        queue.want(x);
        assert_eq!(waiting(&queue), [(x, true), (a, true)]);
        let taken = ready_now(&mut wanted).await.expect("takes a");
        assert_eq!(taken.item.id, a);
        // Positive control: the newer request is next, for any worker.
        let next = ready_now(queue.next(Slot::Any)).await.expect("queued");
        assert_eq!(next.item.id, x);
    }

    /// Changes on many threads hand their requests to the engine in the
    /// order they were made, so a purge's `BlobsPurged` can never land
    /// after the `DownloadBlob` of a later change re-registering the id.
    #[test]
    fn requests_reach_the_engine_in_the_order_of_their_changes() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let requests = core.seam().take_requests().unwrap();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let core = core.clone();
                std::thread::spawn(move || {
                    for _ in 0..2000 {
                        core.shared
                            .update::<(), Infallible>(|state, requests| {
                                requests.push(crate::Request::ListDirs {
                                    req: state.version,
                                    dir: String::new(),
                                });
                                Ok(())
                            })
                            .unwrap_or_else(|never| match never {});
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let order: Vec<u64> = requests
            .try_iter()
            .map(|request| match request {
                crate::Request::ListDirs { req, .. } => req,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(order.len(), 16_000);
        assert!(order.windows(2).all(|w| w[0] < w[1]), "out of change order");
    }

    fn waiting(queue: &BlobQueue) -> Vec<(BlobId, bool)> {
        lock(&queue.queue).waiting()
    }

    #[test]
    fn restore_under_eager_queues_no_workdir_blob_but_resumes_one() {
        use crate::store::Store;
        use crate::workdir::{WorkdirAnswer, WorkdirAsk};
        use skywave_proto::{ChangeSet, ChangedFile, DiffBody, FileBody, FileChange, FileResult};

        let dir = tempfile::tempdir().unwrap();
        let session_id = SessionId::new();
        let event_blob = BlobRef {
            id: ProtoBlobId::new(),
            size: 3,
            sha256: ContentHash::of(b""),
        };
        let file_blob = BlobRef {
            id: ProtoBlobId::new(),
            size: 4,
            sha256: ContentHash::of(b""),
        };
        let diff_blob = BlobRef {
            id: ProtoBlobId::new(),
            size: 5,
            sha256: ContentHash::of(b""),
        };
        {
            let mut store = Store::open(dir.path()).unwrap();
            let event = |kind: EventKind| Event {
                session_id,
                at: Utc::now(),
                command_id: None,
                context: skywave_proto::ContextId::first_of(session_id),
                kind,
            };
            store
                .apply_batch(
                    &EventBatch {
                        from: Seq(1),
                        events: vec![
                            event(EventKind::SessionCreated {
                                workdir: "/srv".into(),
                                context_name: "start".into(),
                                from: None,
                                worktree: None,
                            }),
                            event(EventKind::ToolResult(ToolResult {
                                call: None,
                                is_error: false,
                                status: None,
                                preview: "big".into(),
                                lines: 1,
                                output: Some(Full::Blob(event_blob.clone())),
                            })),
                        ],
                    },
                    Utc::now(),
                )
                .unwrap();
            let file = FileResult::File {
                at: Utc::now(),
                path: "a.txt".into(),
                size: 4,
                content: FileBody::Blob(file_blob.clone()),
            };
            let ask = WorkdirAsk::File {
                session: session_id,
                path: "a.txt".into(),
            };
            assert!(
                store
                    .put_workdir(&ask, &WorkdirAnswer::File(file))
                    .unwrap()
                    .is_some()
            );
            let changes = skywave_proto::ChangesResult::Changes(ChangeSet {
                at: Utc::now(),
                branch: None,
                head: None,
                files: vec![ChangedFile {
                    path: "b.txt".into(),
                    from: None,
                    change: FileChange::Modified,
                    added: Some(1),
                    removed: Some(0),
                    diff: DiffBody::Blob(diff_blob.clone()),
                }],
                total: 1,
            });
            let ask = WorkdirAsk::Changes {
                session: session_id,
            };
            store
                .put_workdir(&ask, &WorkdirAnswer::Changes(changes))
                .unwrap();
            // The user opened the diff and the app stopped mid-download.
            store
                .set_blob_status(
                    diff_blob.id,
                    &BlobStatus::Downloading {
                        got: 1,
                        path: "/x.part".into(),
                    },
                )
                .unwrap();
            store.set_blob_policy(BlobPolicy::Eager).unwrap();
        }
        let core = Core::open_detached(dir.path()).unwrap();
        let downloads = Downloads::new(
            core.seam().engine_start().downloads,
            SyncReports::new(|_| {}),
        );
        assert_eq!(
            waiting(downloads.queue()),
            [(diff_blob.id, true), (event_blob.id, false)]
        );
    }

    /// With one worker, a plain blocking `recv` would leave the sender task
    /// nowhere to run; `blocking` hands the worker over meanwhile.
    #[test]
    fn blocking_work_leaves_the_worker_to_other_tasks() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let received = runtime.block_on(async {
            tokio::spawn(async {
                let (tx, rx) = std::sync::mpsc::channel::<()>();
                tokio::spawn(async move {
                    let _ = tx.send(());
                });
                blocking(|| rx.recv_timeout(Duration::from_secs(5)))
            })
            .await
            .unwrap()
        });
        assert_eq!(received, Ok(()));
    }

    /// `block_in_place` panics on a current-thread runtime; there the work
    /// must just run.
    #[tokio::test]
    async fn blocking_runs_inline_on_a_current_thread_runtime() {
        assert_eq!(blocking(|| 7), 7);
    }

    /// Startup removes the blob files no row owns, by the row's status,
    /// workdir blobs included, and leaves names that are no blob file's.
    #[test]
    fn restore_sweeps_the_blob_files_no_row_owns() {
        use crate::store::Store;
        use crate::workdir::{WorkdirAnswer, WorkdirAsk};
        use skywave_proto::{FileBody, FileResult};

        let dir = tempfile::tempdir().unwrap();
        let blobs = blob_dir(dir.path());
        let session_id = SessionId::new();
        let blob = |size| BlobRef {
            id: ProtoBlobId::new(),
            size,
            sha256: ContentHash::of(b""),
        };
        let [available, downloading, stopped, failed, not_downloaded] = [1, 2, 3, 4, 5].map(blob);
        let workdir = blob(6);
        let orphan = blob(7);
        let done = |b: &BlobRef| blobs.join(b.id.0.to_string());
        let part = |b: &BlobRef| part_path(&blobs, b.id);
        {
            let mut store = Store::open(dir.path()).unwrap();
            let event = |kind: EventKind| Event {
                session_id,
                at: Utc::now(),
                command_id: None,
                context: skywave_proto::ContextId::first_of(session_id),
                kind,
            };
            let mut events = vec![event(EventKind::SessionCreated {
                workdir: "/srv".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            })];
            for b in [&available, &downloading, &stopped, &failed, &not_downloaded] {
                events.push(event(EventKind::ToolResult(ToolResult {
                    call: None,
                    is_error: false,
                    status: None,
                    preview: "big".into(),
                    lines: 1,
                    output: Some(Full::Blob(b.clone())),
                })));
            }
            store
                .apply_batch(
                    &EventBatch {
                        from: Seq(1),
                        events,
                    },
                    Utc::now(),
                )
                .unwrap();
            let file = FileResult::File {
                at: Utc::now(),
                path: "a.txt".into(),
                size: 6,
                content: FileBody::Blob(workdir.clone()),
            };
            let ask = WorkdirAsk::File {
                session: session_id,
                path: "a.txt".into(),
            };
            store
                .put_workdir(&ask, &WorkdirAnswer::File(file))
                .unwrap()
                .unwrap();
            for (b, status) in [
                (
                    &available,
                    BlobStatus::Available {
                        path: done(&available),
                    },
                ),
                (
                    &downloading,
                    BlobStatus::Downloading {
                        got: 1,
                        path: part(&downloading),
                    },
                ),
                (
                    &stopped,
                    BlobStatus::Stopped {
                        got: 1,
                        path: part(&stopped),
                    },
                ),
                (
                    &failed,
                    BlobStatus::Failed {
                        reason: "gone".into(),
                    },
                ),
                (
                    &workdir,
                    BlobStatus::Available {
                        path: done(&workdir),
                    },
                ),
            ] {
                store.set_blob_status(b.id, &status).unwrap();
            }
        }
        std::fs::create_dir_all(&blobs).unwrap();
        let every = [
            &available,
            &downloading,
            &stopped,
            &failed,
            &not_downloaded,
            &workdir,
            &orphan,
        ];
        for b in every {
            std::fs::write(done(b), b"x").unwrap();
            std::fs::write(part(b), b"x").unwrap();
        }
        let others = [
            blobs.join("notes.txt"),
            blobs.join(orphan.id.0.to_string().to_uppercase()),
            blobs.join(orphan.id.0.simple().to_string()),
            blobs.join(format!("{}.part.tmp", orphan.id.0)),
        ];
        for path in &others {
            std::fs::write(path, b"x").unwrap();
        }
        // A directory under a blob's name is no blob file either.
        let subdir = blobs.join(ProtoBlobId::new().0.to_string());
        std::fs::create_dir(&subdir).unwrap();

        let core = Core::open_detached(dir.path()).unwrap();
        let _downloads = Downloads::new(
            core.seam().engine_start().downloads,
            SyncReports::new(|_| {}),
        );

        let kept = |path: &PathBuf| path.exists();
        let expect = [
            (done(&available), true),
            (part(&available), false),
            (done(&downloading), false),
            (part(&downloading), true),
            (done(&stopped), false),
            (part(&stopped), true),
            (done(&failed), false),
            (part(&failed), false),
            (done(&not_downloaded), false),
            (part(&not_downloaded), false),
            (done(&workdir), true),
            (part(&workdir), false),
            (done(&orphan), false),
            (part(&orphan), false),
        ];
        for (path, want) in &expect {
            assert_eq!(kept(path), *want, "{}", path.display());
        }
        for path in &others {
            assert!(kept(path), "{} is no blob file", path.display());
        }
        assert!(subdir.is_dir());
        // The statuses the sweep read are untouched.
        assert!(matches!(
            core.seam().blob(stopped.id).unwrap().unwrap().status,
            BlobStatus::Stopped { got: 1, .. }
        ));
    }

    #[test]
    fn a_missing_blob_directory_sweeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(sweep_blob_files(dir.path(), &[]), 0);
        assert!(!blob_dir(dir.path()).exists());
    }

    /// A crash while `apply_events` makes its own image leaves `<id>.own`;
    /// no row owns it, even an `Available` blob's, whose complete file stays.
    #[test]
    fn sweep_removes_a_leftover_own_image_file() {
        let dir = tempfile::tempdir().unwrap();
        let blobs = blob_dir(dir.path());
        std::fs::create_dir_all(&blobs).unwrap();
        let id = BlobId::new();
        let own = blobs.join(format!("{}.own", id.0));
        let complete = blobs.join(id.0.to_string());
        std::fs::write(&own, b"own").unwrap();
        std::fs::write(&complete, b"done").unwrap();
        let record = BlobRecord {
            id,
            size: 4,
            sha256: ContentHash::of(b"done"),
            status: BlobStatus::Available {
                path: complete.clone(),
            },
            workdir: false,
        };
        assert_eq!(sweep_blob_files(dir.path(), &[record]), 1);
        assert!(!own.exists());
        assert!(complete.exists());
    }

    impl Fixture {
        /// The blob is `Stopped` and no worker holds it.
        fn stopped_idle(&self) -> bool {
            matches!(self.status(), BlobStatus::Stopped { .. })
                && lock(&self.queue.queue).held().is_empty()
        }

        /// Switches the queue to `OnDemand` before the first response's
        /// second chunk, as the engine does on the setting.
        fn on_demand_mid_body(&self) {
            let queue = self.queue.clone();
            *self.server.mid_body.lock().unwrap() = Some(Box::new(move || {
                queue.set_policy(BlobPolicy::OnDemand, &[])
            }));
        }

        /// Cancels the download before the first response's second chunk,
        /// as the user does by hand.
        fn cancel_mid_body(&self) {
            let queue = self.queue.clone();
            let id = self.blob.id;
            *self.server.mid_body.lock().unwrap() = Some(Box::new(move || queue.cancel(id)));
        }
    }

    /// An eager download in flight when the policy turns `OnDemand` stops
    /// at its next chunk, keeping what it got (`.part` and progress,
    /// `Stopped`), and shows as not downloaded. A restart under `OnDemand`
    /// leaves it; asking for it resumes from the kept bytes.
    #[tokio::test]
    async fn an_eager_download_in_flight_stops_when_the_policy_turns_on_demand() {
        let bytes = content(5000);
        let f = Fixture::new(5000, bytes.clone(), 5000);
        f.queue
            .set_policy(BlobPolicy::Eager, &f.seam.blobs().unwrap());
        f.on_demand_mid_body();
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        until("stopped", || f.stopped_idle()).await;
        let stopped = BlobStatus::Stopped {
            got: 2000,
            path: f.part(),
        };
        assert_eq!(f.status(), stopped, "the two chunks it took are kept");
        assert_eq!(std::fs::metadata(f.part()).unwrap().len(), 2000);
        assert!(waiting(&f.queue).is_empty(), "not queued again");
        assert!(f.takes_nothing().await);
        assert_eq!(f.shown(), BlobState::NotDownloaded { size: 5000 });
        downloader.abort();
        let _ = downloader.await;

        // The store keeps `OnDemand`: a restart resumes nothing.
        let f = f.restarted();
        assert_eq!(f.status(), stopped);
        assert!(waiting(&f.queue).is_empty());
        assert!(f.takes_nothing().await);

        f.queue.want(f.blob.id);
        f.run_until(|status| matches!(status, BlobStatus::Available { .. }))
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0, 2000], "resumed");
        let BlobStatus::Available { path } = f.status() else {
            unreachable!()
        };
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    /// Positive control: a download the user asked for keeps going when
    /// the policy turns `OnDemand` mid-body.
    #[tokio::test]
    async fn a_download_asked_for_keeps_going_when_the_policy_turns_on_demand() {
        let f = Fixture::new(5000, content(5000), 5000);
        f.queue
            .set_policy(BlobPolicy::Eager, &f.seam.blobs().unwrap());
        f.queue.want(f.blob.id);
        f.on_demand_mid_body();
        f.run_until(|status| matches!(status, BlobStatus::Available { .. }))
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0], "one try, whole");
    }

    /// The user stops a download asked for: it is `Stopped` with what it got,
    /// its `.part` kept, and not queued again. Asking for it resumes it.
    #[tokio::test]
    async fn a_download_asked_for_stops_when_cancelled_keeping_its_part() {
        let f = Fixture::new(5000, content(5000), 5000);
        f.queue.want(f.blob.id);
        f.cancel_mid_body();
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        until("stopped", || f.stopped_idle()).await;
        let BlobStatus::Stopped { got, path } = f.status() else {
            panic!("expected Stopped, got {:?}", f.status())
        };
        assert!(got > 0 && got < 5000, "some chunks, not all: {got}");
        assert_eq!(path, f.part());
        assert_eq!(std::fs::metadata(f.part()).unwrap().len(), got);
        assert!(waiting(&f.queue).is_empty(), "not queued again");
        assert!(f.takes_nothing().await);
        assert_eq!(f.shown(), BlobState::NotDownloaded { size: 5000 });
        downloader.abort();
        let _ = downloader.await;

        f.queue.want(f.blob.id);
        f.run_until(|status| matches!(status, BlobStatus::Available { .. }))
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0, got], "resumed");
    }

    /// Under `Eager`, a download the user stopped stays stopped: the policy
    /// would otherwise queue it again.
    #[tokio::test]
    async fn a_cancelled_download_stays_stopped_under_eager() {
        let f = Fixture::new(5000, content(5000), 5000);
        f.queue
            .set_policy(BlobPolicy::Eager, &f.seam.blobs().unwrap());
        f.cancel_mid_body();
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        until("stopped", || f.stopped_idle()).await;
        assert!(waiting(&f.queue).is_empty(), "not queued again");
        assert!(f.takes_nothing().await);
        downloader.abort();
        let _ = downloader.await;
    }

    /// A download waiting in the queue that the user stops leaves it.
    #[tokio::test]
    async fn a_waiting_download_cancelled_leaves_the_queue() {
        let f = Fixture::new(5000, content(5000), 5000);
        f.queue.want(f.blob.id);
        assert!(!waiting(&f.queue).is_empty());
        f.queue.cancel(f.blob.id);
        assert!(waiting(&f.queue).is_empty());
        assert!(f.takes_nothing().await);
    }

    /// A download the user asked for, retrying on the Wanted worker while
    /// the link is down, stops at once when cancelled: it does not sit out
    /// its minute-long backoff first.
    #[tokio::test]
    async fn a_download_waiting_to_retry_stops_when_cancelled() {
        let f = Fixture::new(5000, content(5000), 5000);
        // The first try gets two chunks, then the link goes down.
        *f.server.break_after.lock().unwrap() = Some(2);
        let server = f.server.clone();
        let id = f.blob.id;
        *f.server.mid_body.lock().unwrap() = Some(Box::new(move || {
            server.held.lock().unwrap().insert(id, Hold::Offline);
        }));
        f.queue.want(id);
        let downloader = tokio::spawn(run_downloader(
            f.ctx_backing_off(Duration::from_secs(60), Duration::from_secs(60)),
        ));
        // The second try, on the Wanted worker, fails too: it is then in
        // its wait.
        until("retrying offline", || {
            f.server.calls.load(Ordering::SeqCst) >= 2
        })
        .await;

        f.queue.cancel(id);
        until("stopped", || f.stopped_idle()).await;
        assert!(matches!(f.status(), BlobStatus::Stopped { .. }));
        assert!(waiting(&f.queue).is_empty());
        assert!(f.takes_nothing().await);
        downloader.abort();
        let _ = downloader.await;
    }

    /// An eager worker retrying a blob while the link is down lets it go
    /// once the policy turns `OnDemand`, keeping the bytes an earlier try
    /// got; asking for it resumes from them.
    #[tokio::test]
    async fn an_eager_worker_retrying_offline_drops_its_blob_on_demand() {
        let f = Fixture::new(5000, content(5000), 5000);
        // The first try gets two chunks, then the link goes down.
        *f.server.break_after.lock().unwrap() = Some(2);
        let server = f.server.clone();
        let id = f.blob.id;
        *f.server.mid_body.lock().unwrap() = Some(Box::new(move || {
            server.held.lock().unwrap().insert(id, Hold::Offline);
        }));
        f.queue
            .set_policy(BlobPolicy::Eager, &f.seam.blobs().unwrap());
        let downloader = tokio::spawn(run_downloader(f.ctx()));
        until("retrying offline", || {
            f.server.calls.load(Ordering::SeqCst) >= 3
        })
        .await;
        assert!(lock(&f.queue.queue).held().contains(&id), "still held");

        f.queue
            .set_policy(BlobPolicy::OnDemand, &f.seam.blobs().unwrap());
        until("stopped", || f.stopped_idle()).await;
        assert_eq!(
            f.status(),
            BlobStatus::Stopped {
                got: 2000,
                path: f.part()
            }
        );
        assert!(waiting(&f.queue).is_empty());
        assert!(f.takes_nothing().await);
        downloader.abort();
        let _ = downloader.await;

        f.server.held.lock().unwrap().clear();
        f.queue.want(id);
        f.run_until(|status| matches!(status, BlobStatus::Available { .. }))
            .await;
        assert_eq!(*f.server.froms.lock().unwrap(), [0, 2000], "resumed");
    }

    /// The backoff itself: under `OnDemand`, an eager worker lets a blob
    /// nobody asked for go at once and for good; one asked for it keeps
    /// (the Wanted worker busy) and waits out its backoff.
    #[tokio::test(start_paused = true)]
    async fn backing_off_under_on_demand_drops_only_a_blob_nobody_asked_for() {
        let queue = ownerless_queue();
        let (busy, eager, asked) = (ProtoBlobId::new(), ProtoBlobId::new(), ProtoBlobId::new());
        let hour = Duration::from_secs(3600);
        queue.want(busy);
        let _busy = ready_now(queue.next(Slot::Wanted))
            .await
            .expect("asked for");
        queue.set_policy(BlobPolicy::Eager, &[]);
        queue.registered(&[eager, asked]);
        let claim = ready_now(queue.next(Slot::Any)).await.expect("queued");
        let asked_claim = ready_now(queue.next(Slot::Any)).await.expect("queued");
        assert_eq!((claim.item.id, asked_claim.item.id), (eager, asked));
        queue.want(asked);
        queue.set_policy(BlobPolicy::OnDemand, &[]);

        let start = tokio::time::Instant::now();
        assert!(queue.back_off(claim, hour).await.is_none(), "dropped");
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert!(!lock(&queue.queue).held().contains(&eager));
        assert!(waiting(&queue).is_empty(), "for good");

        let start = tokio::time::Instant::now();
        assert!(queue.back_off(asked_claim, hour).await.is_some(), "kept");
        assert_eq!(start.elapsed(), hour);
    }

    /// A waiting blob the switch to `OnDemand` drops is `Stopped` if its
    /// download had started (here: let go when a downloader stopped under
    /// `Eager`); a restart under `OnDemand` leaves it, `Eager` queues it.
    #[tokio::test]
    async fn a_waiting_started_download_dropped_on_demand_is_stopped() {
        let f = Fixture::new(5000, content(5000), 5000);
        let started = BlobStatus::Downloading {
            got: 1000,
            path: f.part(),
        };
        f.seam.blob_status(f.blob.id, started).unwrap();
        f.queue
            .set_policy(BlobPolicy::Eager, &f.seam.blobs().unwrap());
        assert_eq!(waiting(&f.queue), [(f.blob.id, false)]);

        f.queue
            .set_policy(BlobPolicy::OnDemand, &f.seam.blobs().unwrap());
        assert!(waiting(&f.queue).is_empty());
        let stopped = BlobStatus::Stopped {
            got: 1000,
            path: f.part(),
        };
        assert_eq!(f.status(), stopped);
        assert_eq!(f.shown(), BlobState::NotDownloaded { size: 5000 });
        // Asked for, it shows requested until a worker reports.
        f.core.dispatch(Action::DownloadBlob(f.blob.id)).unwrap();
        assert_eq!(f.shown(), BlobState::Requested { size: 5000 });

        let f = f.restarted();
        assert!(waiting(&f.queue).is_empty(), "not resumed under OnDemand");
        f.queue
            .set_policy(BlobPolicy::Eager, &f.seam.blobs().unwrap());
        assert_eq!(waiting(&f.queue), [(f.blob.id, false)], "Eager takes it");
    }

    /// The engine reads the blobs before the queue's lock: a blob whose
    /// worker recorded progress and let it go after that read (a yield to
    /// a crop, a full disk) is still stopped, as is every dropped blob a
    /// worker took when the read failed and the list is empty.
    #[tokio::test]
    async fn the_switch_to_on_demand_stops_what_a_stale_snapshot_missed() {
        for empty in [false, true] {
            let f = Fixture::new(5000, content(5000), 5000);
            let before = f.seam.blobs().unwrap();
            f.queue.set_policy(BlobPolicy::Eager, &before);
            assert_eq!(waiting(&f.queue), [(f.blob.id, false)]);
            // A worker takes it, records progress and lets it go, unfinished:
            // under `Eager` it waits at the front again.
            let claim = ready_now(f.queue.next(Slot::Any)).await.expect("queued");
            let started = BlobStatus::Downloading {
                got: 1000,
                path: f.part(),
            };
            f.seam.blob_status(f.blob.id, started).unwrap();
            drop(claim);
            assert_eq!(waiting(&f.queue), [(f.blob.id, false)]);

            let snapshot: &[BlobRecord] = if empty { &[] } else { &before };
            assert_eq!(
                snapshot.first().map(|b| &b.status),
                (!empty).then_some(&BlobStatus::NotDownloaded),
                "stale"
            );
            f.queue.set_policy(BlobPolicy::OnDemand, snapshot);
            assert!(waiting(&f.queue).is_empty());
            assert_eq!(
                f.status(),
                BlobStatus::Stopped {
                    got: 1000,
                    path: f.part()
                },
                "empty snapshot: {empty}"
            );
        }
    }

    /// A restart under `Eager` resumes an event blob's download as a
    /// background one, which a switch to `OnDemand` then stops, keeping
    /// its bytes; under `OnDemand` it resumes as asked for and is kept.
    #[tokio::test]
    async fn a_download_resumed_under_eager_stops_on_demand() {
        for policy in [BlobPolicy::Eager, BlobPolicy::OnDemand] {
            let f = Fixture::new(5000, content(5000), 5000);
            f.core.dispatch(Action::SetBlobPolicy(policy)).unwrap();
            let started = BlobStatus::Downloading {
                got: 1000,
                path: f.part(),
            };
            f.seam.blob_status(f.blob.id, started.clone()).unwrap();

            let f = f.restarted();
            let asked = policy == BlobPolicy::OnDemand;
            assert_eq!(waiting(&f.queue), [(f.blob.id, asked)], "{policy:?}");
            f.queue
                .set_policy(BlobPolicy::OnDemand, &f.seam.blobs().unwrap());
            if asked {
                assert_eq!(waiting(&f.queue), [(f.blob.id, true)], "kept");
                assert_eq!(f.status(), started);
            } else {
                assert!(waiting(&f.queue).is_empty(), "dropped");
                let stopped = BlobStatus::Stopped {
                    got: 1000,
                    path: f.part(),
                };
                assert_eq!(f.status(), stopped);
            }
        }
    }
}

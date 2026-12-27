//! Which blob is downloaded next ([`BlobQueue`]), and what a try at one that
//! failed means ([`BlobTries`]). The downloader (`skywave-sync`) carries both
//! out, and its docs tell the whole story. What a rule needs to know of the
//! replica comes in as a value ([`BlobFacts`]), and what a change of the queue
//! means for it goes out as one ([`BlobQueueChange`]).

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use skywave_proto::ContentHash;

use crate::engine::backoff::Backoff;
use crate::model::{BlobPolicy, BlobRefusal, BlobStatus, LocalBlob, PendingCrop};
use crate::store::io_disk_full;
use crate::transport::TransportError;
use crate::view::BlobId;

/// Where a queued blob's bytes come from first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The server.
    Network,
    /// A server crop of `from`, whose bytes this device holds: made here,
    /// then fetched only if that fails and the blob is wanted.
    LocalCrop { from: BlobId },
}

/// A blob waiting for a download, or held by a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueuedBlob {
    pub id: BlobId,
    /// Asked for by the user (or resumed): kept when the policy goes back
    /// to `OnDemand`.
    pub wanted: bool,
    /// Let go by an eager worker to the [`BlobSlot::Wanted`] worker: only that
    /// one takes it.
    pub reserved: bool,
    pub source: Source,
}

impl QueuedBlob {
    pub fn eager(id: BlobId) -> QueuedBlob {
        QueuedBlob {
            id,
            wanted: false,
            reserved: false,
            source: Source::Network,
        }
    }

    pub fn wanted(id: BlobId) -> QueuedBlob {
        QueuedBlob {
            wanted: true,
            ..QueuedBlob::eager(id)
        }
    }

    pub fn local_crop(crop: PendingCrop) -> QueuedBlob {
        QueuedBlob {
            source: Source::LocalCrop { from: crop.from },
            ..QueuedBlob::eager(crop.into)
        }
    }

    /// A local crop waits under any policy: it needs no network.
    fn kept_on_demand(&self) -> bool {
        self.wanted || self.is_local_crop()
    }

    fn is_local_crop(&self) -> bool {
        matches!(self.source, Source::LocalCrop { .. })
    }
}

/// The blobs waiting, in the order workers take them, each at most once,
/// with their ids beside for a constant-time membership check. Every
/// change goes through these methods, so the two never disagree.
#[derive(Debug, Default)]
struct Waiting {
    order: VecDeque<QueuedBlob>,
    ids: HashSet<BlobId>,
}

impl Waiting {
    fn contains(&self, id: BlobId) -> bool {
        self.ids.contains(&id)
    }

    fn iter(&self) -> impl DoubleEndedIterator<Item = &QueuedBlob> + ExactSizeIterator {
        self.order.iter()
    }

    fn admit(&mut self, id: BlobId) {
        let fresh = self.ids.insert(id);
        debug_assert!(fresh, "{id:?} waits twice");
    }

    fn push_front(&mut self, item: QueuedBlob) {
        self.admit(item.id);
        self.order.push_front(item);
    }

    fn push_back(&mut self, item: QueuedBlob) {
        self.admit(item.id);
        self.order.push_back(item);
    }

    fn insert(&mut self, at: usize, item: QueuedBlob) {
        self.admit(item.id);
        self.order.insert(at, item);
    }

    fn remove_at(&mut self, at: usize) -> Option<QueuedBlob> {
        let item = self.order.remove(at)?;
        self.ids.remove(&item.id);
        Some(item)
    }

    /// Takes `id` out; a scan only when it is there.
    fn remove(&mut self, id: BlobId) -> Option<QueuedBlob> {
        if !self.ids.remove(&id) {
            return None;
        }
        let at = self.order.iter().position(|q| q.id == id);
        at.and_then(|at| self.order.remove(at))
    }

    /// Keeps the entries `keep` says, in order.
    fn retain(&mut self, mut keep: impl FnMut(&QueuedBlob) -> bool) {
        let ids = &mut self.ids;
        self.order.retain(|q| {
            let kept = keep(q);
            if !kept {
                ids.remove(&q.id);
            }
            kept
        });
        debug_assert_eq!(self.order.len(), self.ids.len());
    }

    /// The order and the ids name the same blobs, each once.
    #[cfg(any(test, feature = "fakes"))]
    fn consistent(&self) -> bool {
        self.order.len() == self.ids.len() && self.order.iter().all(|q| self.ids.contains(&q.id))
    }
}

/// Which blobs a worker takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobSlot {
    /// The front of the queue, asked for or not.
    Any,
    /// Only blobs the user asked for (or resumed).
    Wanted,
}

/// How a worker lets go of a blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobLetGo {
    /// Available, failed or gone.
    Finished,
    /// The downloader stopped, the blob must wait for the one it is cropped
    /// from, the disk is full, or the blob is dropped ([`BlobQueue::drops`]).
    Unfinished,
    /// To the [`BlobSlot::Wanted`] worker, idle now.
    HandedOver,
    /// To a local crop waiting, which needs no network; queued again
    /// behind it.
    Yielded,
}

/// What a change of the [`BlobQueue`] changes in the replica and its views.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobQueueChange {
    /// Nobody holds this blob or waits for it any more, and its download may
    /// have started: if it did, it is stopped, keeping what it got.
    Stopped(BlobId),
    /// Every download paused on a full device disk, or goes on.
    DiskFull(bool),
}

/// What a worker waiting to retry a blob does.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobBackingOff {
    /// Keep the blob, and wait on.
    Wait,
    /// The queue took the blob back.
    LetGo(Option<BlobQueueChange>),
}

/// What the replica says of a blob a worker took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobFacts {
    /// The crop this device still has to make it by.
    pub crop: Option<PendingCrop>,
    /// The server deleted or cropped it, so no longer serves it.
    pub fated: bool,
}

/// What a worker does first with a blob it took.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobStart {
    /// Let go of it: the blob it is cropped from is not here yet.
    Wait,
    /// Make it by this crop.
    Crop(PendingCrop),
    Fetch,
    /// There is nothing to do.
    Finish,
}

/// The blobs waiting for the downloader and those its workers hold.
#[derive(Debug, Default)]
pub struct BlobQueue {
    policy: BlobPolicy,
    waiting: Waiting,
    /// Blobs whose download may have started since the store was read: a
    /// worker took them, or the store left them `Downloading`. Only these
    /// can be `Downloading` with nobody holding them, so only these are
    /// stopped when `OnDemand` drops them ([`BlobQueue::set_policy`]), rather
    /// than one replica read per blob dropped.
    started: HashSet<BlobId>,
    /// Blobs a worker holds.
    active: HashSet<BlobId>,
    /// Blobs asked for while a worker held them: queued again, as asked
    /// for, once it lets go.
    again: HashSet<BlobId>,
    /// Blobs the user stopped while a worker held them: it lets them go,
    /// `Stopped` with what they got, whatever the policy.
    cancelled: HashSet<BlobId>,
    /// The [`BlobSlot::Wanted`] worker waits for a blob.
    wanted_idle: bool,
    /// A write failed on a full device disk: no worker takes a blob until
    /// one is asked for.
    disk_full: bool,
}

impl BlobQueue {
    /// The queue as the replica leaves it, `blobs` being at least its
    /// [`local`](crate::Store::local_blobs) ones, and all for `Eager`:
    /// pending local crops first, in log order, then blobs left
    /// `Downloading`, then, with `Eager`, every event blob not downloaded
    /// yet.
    ///
    /// The store does not say who started a download. Under `OnDemand` only a
    /// request could have (bar a kill between a switch and its stop), so it
    /// resumes as asked for. Under `Eager` an event blob's may be the
    /// background's, so it resumes as one and a later switch to `OnDemand`
    /// stops it: a user who asked before the restart asks again. A workdir
    /// blob is never fetched in the background: asked for.
    pub fn restored(policy: BlobPolicy, blobs: &[LocalBlob], crops: &[PendingCrop]) -> BlobQueue {
        let mut queue = BlobQueue {
            policy,
            ..BlobQueue::default()
        };
        for blob in blobs {
            if matches!(blob.status, BlobStatus::Downloading { .. }) {
                queue.started.insert(blob.id);
                let asked = policy == BlobPolicy::OnDemand || blob.workdir;
                queue.waiting.push_back(if asked {
                    QueuedBlob::wanted(blob.id)
                } else {
                    QueuedBlob::eager(blob.id)
                });
            }
        }
        queue.local_crops(crops);
        if policy == BlobPolicy::Eager {
            queue.queue_eager(blobs);
        }
        queue
    }

    /// The user asked for this blob: it goes first. One a worker holds is
    /// marked asked for, and an eager worker backing off from it lets it go.
    /// A disk-full pause ends: the user may have freed space.
    pub fn want(&mut self, id: BlobId) -> Option<BlobQueueChange> {
        self.cancelled.remove(&id);
        if self.active.contains(&id) {
            self.again.insert(id);
        } else {
            let found = self.waiting.remove(id);
            self.waiting.push_front(QueuedBlob {
                reserved: found.is_some_and(|q| q.reserved),
                source: found.map_or(Source::Network, |q| q.source),
                ..QueuedBlob::wanted(id)
            });
        }
        self.set_disk_full(false)
    }

    /// The user stopped `id`'s download, asked for or not: a waiting one
    /// leaves the queue, and one a worker holds is dropped
    /// ([`BlobQueue::drops`]).
    pub fn cancel(&mut self, id: BlobId) -> Option<BlobQueueChange> {
        self.again.remove(&id);
        if self.active.contains(&id) {
            self.cancelled.insert(id);
            return None;
        }
        self.waiting.remove(id);
        self.stop(id)
    }

    /// The policy changed; `blobs` is every blob the replica knows, read only
    /// for `Eager`. With `OnDemand`, the waiting blobs nobody asked for go,
    /// and a worker holding one lets it go ([`BlobQueue::drops`]).
    ///
    /// Every dropped one that may have started is stopped, whatever `blobs`
    /// says: a worker may have recorded progress and let it go since they
    /// were read.
    pub fn set_policy(&mut self, policy: BlobPolicy, blobs: &[LocalBlob]) -> Vec<BlobQueueChange> {
        self.policy = policy;
        match policy {
            BlobPolicy::OnDemand => {
                let mut dropped = Vec::new();
                self.waiting.retain(|q| {
                    let kept = q.kept_on_demand();
                    if !kept {
                        dropped.push(q.id);
                    }
                    kept
                });
                (dropped.into_iter())
                    .filter_map(|id| self.stop(id))
                    .collect()
            }
            BlobPolicy::Eager => {
                self.queue_eager(blobs);
                Vec::new()
            }
        }
    }

    /// Queues what `Eager` downloads of `blobs`, newest first: ids are
    /// time-ordered. Workdir blobs only download when asked for, as does a
    /// blob that failed.
    fn queue_eager(&mut self, blobs: &[LocalBlob]) {
        for blob in blobs.iter().rev().filter(|blob| !blob.workdir) {
            match blob.status {
                BlobStatus::Downloading { .. } => {
                    self.started.insert(blob.id);
                    self.push_back(blob.id);
                }
                BlobStatus::NotDownloaded | BlobStatus::Stopped { .. } => self.push_back(blob.id),
                BlobStatus::Available { .. } | BlobStatus::Failed { .. } => {}
            }
        }
    }

    /// A pulled batch registered these blobs; with `Eager` they are queued.
    /// Only for event blobs: the blobs a stored workdir answer registers
    /// never come here, as they download only when asked for.
    pub fn registered(&mut self, ids: &[BlobId]) {
        if self.policy == BlobPolicy::Eager {
            for id in ids {
                self.push_back(*id);
            }
        }
    }

    /// Queues local crops at the front, in the order given, under any policy
    /// and ahead of anything queued for the same blob. One a worker holds
    /// already is left to it: it was queued after the batch that made the
    /// crop pending was stored, so the worker, asking the replica about it,
    /// makes it locally ([`BlobQueue::first`]).
    pub fn local_crops(&mut self, crops: &[PendingCrop]) {
        for crop in crops.iter().rev() {
            if self.active.contains(&crop.into) {
                continue;
            }
            let wanted = self.waiting.remove(crop.into).is_some_and(|q| q.wanted);
            self.waiting.push_front(QueuedBlob {
                wanted,
                ..QueuedBlob::local_crop(*crop)
            });
        }
    }

    /// These blobs left the replica (a session deleted from this device, or
    /// a refreshed workdir answer no longer naming them): they wait no
    /// longer. One a worker holds is let go by the worker itself, when its
    /// next report finds the blob unknown.
    pub fn purged(&mut self, ids: &[BlobId]) {
        let ids: HashSet<BlobId> = ids.iter().copied().collect();
        self.waiting.retain(|q| !ids.contains(&q.id));
        self.again.retain(|id| !ids.contains(id));
        self.cancelled.retain(|id| !ids.contains(id));
        // One a worker holds may record progress (on a row registered
        // again) until it lets go: it stays started.
        let BlobQueue {
            started, active, ..
        } = self;
        started.retain(|id| !ids.contains(id) || active.contains(id));
    }

    /// The next blob for `slot`, now held by its worker, if there is one.
    pub fn take(&mut self, slot: BlobSlot) -> Option<QueuedBlob> {
        if self.disk_full {
            // Whatever a worker takes would write to the full disk.
            return None;
        }
        let ready = |q: &QueuedBlob| self.ready(q);
        let at = match slot {
            BlobSlot::Any => (self.waiting.iter()).position(|q| !q.reserved && ready(q)),
            // The blob handed over first: it was asked for before anything
            // queued since, and nothing else may take it.
            BlobSlot::Wanted => (self.waiting.iter().position(|q| q.reserved))
                .or_else(|| self.waiting.iter().position(|q| q.wanted && ready(q))),
        };
        let mut item = self.waiting.remove_at(at?)?;
        item.reserved = false;
        self.active.insert(item.id);
        self.started.insert(item.id);
        Some(item)
    }

    /// The worker of `slot` found nothing to take. Whether an eager worker
    /// waiting to retry may hand its blob over now, which it could not
    /// before.
    pub fn now_idle(&mut self, slot: BlobSlot) -> bool {
        slot == BlobSlot::Wanted && !std::mem::replace(&mut self.wanted_idle, true)
    }

    /// The [`BlobSlot::Wanted`] worker waits no longer.
    pub fn not_idle(&mut self) {
        self.wanted_idle = false;
    }

    /// What the worker that took `item` does first, given what the replica
    /// says of it. However the blob was queued (a request or `Eager` may
    /// queue it before its crop is), a crop pending for it is made first. A
    /// replica that can't say leaves it as queued.
    pub fn first(
        &self,
        item: &mut QueuedBlob,
        facts: &Result<BlobFacts, BlobRefusal>,
    ) -> BlobStart {
        let queued_as_crop = item.is_local_crop();
        let crop = match (facts, item.source) {
            (Ok(facts), _) => facts.crop,
            (Err(_), Source::LocalCrop { from }) => Some(PendingCrop {
                into: item.id,
                from,
            }),
            (Err(_), Source::Network) => None,
        };
        let Some(crop) = crop else {
            item.source = Source::Network;
            // Queued as a crop, it is made already, or gone.
            return if queued_as_crop {
                self.after_crop(item, facts)
            } else {
                BlobStart::Fetch
            };
        };
        item.source = Source::LocalCrop { from: crop.from };
        if self.ready(item) {
            BlobStart::Crop(crop)
        } else {
            BlobStart::Wait
        }
    }

    /// What to do with a blob whose local crop did not make it: fetch it if
    /// it is wanted (asked for, or `Eager`) and the server still has it. One
    /// with a fate of its own (the middle of a crop of a crop) is gone from
    /// the server; the next crop, reading it, purges it.
    pub fn after_crop(
        &self,
        item: &mut QueuedBlob,
        facts: &Result<BlobFacts, BlobRefusal>,
    ) -> BlobStart {
        item.source = Source::Network;
        let wanted = item.wanted || self.again.contains(&item.id);
        let fated = facts.as_ref().is_ok_and(|facts| facts.fated);
        if (wanted || self.policy == BlobPolicy::Eager) && !fated {
            BlobStart::Fetch
        } else {
            BlobStart::Finish
        }
    }

    /// Whether a worker holding `item` lets it go now: the user stopped it
    /// ([`BlobQueue::cancel`]), or the policy is `OnDemand`, and nobody asked for
    /// it (nor is it a local crop).
    pub fn drops(&self, item: &QueuedBlob) -> bool {
        self.cancelled.contains(&item.id)
            || (self.policy == BlobPolicy::OnDemand
                && !item.kept_on_demand()
                && !self.again.contains(&item.id))
    }

    /// What an eager worker waiting to retry `item` does, asked whenever the
    /// queue changed. It lets the blob go when downloads pause; when nobody
    /// wants it any more; to the [`BlobSlot::Wanted`] worker, once the blob is
    /// asked for and that worker idle; or for a local crop, which needs no
    /// network, so never waits on a link that is down. A hand-over ends the
    /// idle spell, so one spell takes one blob.
    pub fn backing_off(&mut self, item: &QueuedBlob) -> BlobBackingOff {
        let wanted = item.wanted || self.again.contains(&item.id);
        let how = if self.disk_full || self.drops(item) {
            BlobLetGo::Unfinished
        } else if wanted && self.wanted_idle {
            self.wanted_idle = false;
            BlobLetGo::HandedOver
        } else if self.crop_ready() {
            BlobLetGo::Yielded
        } else {
            return BlobBackingOff::Wait;
        };
        BlobBackingOff::LetGo(self.let_go(item, how))
    }

    /// The worker holding `item` lets it go. Asked for again meanwhile, or
    /// left unfinished while asked for or under `Eager`, it waits at the
    /// front.
    pub fn let_go(&mut self, item: &QueuedBlob, how: BlobLetGo) -> Option<BlobQueueChange> {
        let id = item.id;
        self.active.remove(&id);
        let again = self.again.remove(&id);
        let cancelled = self.cancelled.remove(&id);
        let kept = item.kept_on_demand() || self.policy == BlobPolicy::Eager;
        match how {
            BlobLetGo::HandedOver => self.waiting.push_front(QueuedBlob {
                reserved: true,
                ..QueuedBlob::wanted(id)
            }),
            // Behind the local crops, which it let go for.
            BlobLetGo::Yielded if again || kept => {
                let at = (self.waiting.iter())
                    .rposition(QueuedBlob::is_local_crop)
                    .map_or(0, |at| at + 1);
                let wanted = item.wanted || again;
                self.waiting.insert(at, QueuedBlob { wanted, ..*item });
            }
            BlobLetGo::Yielded => return self.stop(id),
            // Stopped by the user: what it got stays, whatever the policy.
            BlobLetGo::Unfinished if cancelled => return self.stop(id),
            // A local crop not yet tried keeps its source.
            BlobLetGo::Finished | BlobLetGo::Unfinished if again => {
                self.waiting.push_front(QueuedBlob {
                    wanted: true,
                    reserved: false,
                    ..*item
                })
            }
            // Not asked for, it waits only while the policy is Eager (or it
            // is a local crop): one switched to OnDemand while a worker
            // held it goes, as the switch dropped the waiting ones.
            BlobLetGo::Unfinished if kept => self.waiting.push_front(*item),
            BlobLetGo::Unfinished => return self.stop(id),
            // Nothing left to stop.
            BlobLetGo::Finished => {
                self.started.remove(&id);
            }
        }
        None
    }

    /// A write of the worker holding `item` failed on a full device disk: it
    /// lets go of the blob, which waits at the front, and every download
    /// pauses until one is asked for.
    pub fn disk_full(&mut self, item: &QueuedBlob) -> Vec<BlobQueueChange> {
        let let_go = self.let_go(item, BlobLetGo::Unfinished);
        let_go.into_iter().chain(self.set_disk_full(true)).collect()
    }

    fn holds(&self, id: BlobId) -> bool {
        self.active.contains(&id) || self.waiting.contains(id)
    }

    fn push_back(&mut self, id: BlobId) {
        if !self.holds(id) {
            self.waiting.push_back(QueuedBlob::eager(id));
        }
    }

    /// Whether a worker may take `item` now: a local crop waits while the
    /// blob it reads is still queued or held (the `into` of an earlier
    /// crop, a crop of a crop), so the two run in log order.
    fn ready(&self, item: &QueuedBlob) -> bool {
        match item.source {
            Source::Network => true,
            Source::LocalCrop { from } => !self.holds(from),
        }
    }

    /// A local crop a worker may take now is waiting.
    fn crop_ready(&self) -> bool {
        (self.waiting.iter()).any(|q| q.is_local_crop() && self.ready(q))
    }

    /// `id` is dropped with nobody holding it.
    fn stop(&mut self, id: BlobId) -> Option<BlobQueueChange> {
        (self.started.remove(&id)).then_some(BlobQueueChange::Stopped(id))
    }

    fn set_disk_full(&mut self, full: bool) -> Option<BlobQueueChange> {
        let changed = std::mem::replace(&mut self.disk_full, full) != full;
        changed.then_some(BlobQueueChange::DiskFull(full))
    }

    /// The blobs waiting, in order, each with whether it was asked for.
    #[cfg(any(test, feature = "fakes"))]
    pub fn waiting(&self) -> Vec<(BlobId, bool)> {
        assert!(self.waiting.consistent(), "order and ids agree");
        self.waiting.iter().map(|q| (q.id, q.wanted)).collect()
    }

    /// The blobs workers hold.
    #[cfg(any(test, feature = "fakes"))]
    pub fn held(&self) -> &HashSet<BlobId> {
        &self.active
    }

    /// Every download waits for space on the device's disk.
    #[cfg(any(test, feature = "fakes"))]
    pub fn is_paused(&self) -> bool {
        self.disk_full
    }
}

/// Why one try at a blob failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlobFetchError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error(transparent)]
    Replica(#[from] BlobRefusal),
    /// The blob's file could not be read or written.
    #[error("blob file: {0}")]
    File(String),
    /// Writing the blob's file found the device's disk, or the user's
    /// quota, full.
    #[error("blob file: the device's disk is full")]
    DiskFull,
    #[error("blob size mismatch: expected {expected} bytes, the server has {actual}")]
    Size { expected: u64, actual: u64 },
    #[error("asked for the blob from byte {asked}, the server sent it from {sent}")]
    Offset { asked: u64, sent: u64 },
    #[error("blob content hash mismatch: expected {expected}, got {actual}")]
    Hash {
        expected: ContentHash,
        actual: ContentHash,
    },
    /// Nobody wants the blob any more ([`BlobQueue::drops`]): no failure, and
    /// no retry.
    #[error("blob download stopped: nobody asked for it")]
    Stopped,
}

impl BlobFetchError {
    /// A write, to the blob file or to the replica recording its progress,
    /// found the device's disk (or the user's quota) full: nothing wrong
    /// with the blob, and no try succeeds until space is freed.
    pub fn is_disk_full(&self) -> bool {
        match self {
            BlobFetchError::DiskFull => true,
            BlobFetchError::Replica(refusal) => *refusal == BlobRefusal::DiskFull,
            BlobFetchError::File(_)
            | BlobFetchError::Transport(_)
            | BlobFetchError::Size { .. }
            | BlobFetchError::Offset { .. }
            | BlobFetchError::Hash { .. }
            | BlobFetchError::Stopped => false,
        }
    }
}

/// A file system error at the blob's file: [`BlobFetchError::DiskFull`] when
/// it says the disk is full, else [`BlobFetchError::File`].
impl From<std::io::Error> for BlobFetchError {
    fn from(error: std::io::Error) -> BlobFetchError {
        if io_disk_full(&error) {
            BlobFetchError::DiskFull
        } else {
            BlobFetchError::File(error.to_string())
        }
    }
}

/// What to do after a try at a blob failed.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobAfterFailure {
    /// Nobody wants it any more: let it go unfinished.
    LetGo,
    /// It left the replica: remove what this try wrote, which may have
    /// outlived the purge, and let it go.
    RemoveFiles,
    /// The device's disk is full: keep what it got, and pause every
    /// download. Giving up would delete that, freeing the space the next
    /// blob then fills.
    PauseAll,
    /// Try again at once. The bad file is deleted, so from zero.
    TryAgain,
    /// Wait this long, then try again.
    Retry(Duration),
    /// Remove what it got: it failed, until it is asked for again.
    GiveUp,
}

/// The tries at one blob while a worker holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlobTries {
    /// Failures in a row, for their backoff.
    failures: u32,
    /// The content was found not to match its hash once.
    mismatched: bool,
}

impl BlobTries {
    /// What the failure of a try means; `progressed`: it received some bytes.
    /// `unit` is the random value of a backoff ([`Backoff::delay`]).
    ///
    /// The first hash mismatch may be the device's own (bytes kept from an
    /// earlier try or another run). In a second one, every byte hashed came
    /// from the server since, so it is the server's. A rejection of the
    /// device is the link's to report, and it stops the downloader: until
    /// then it is retried. So is a replica that failed, but for a full disk,
    /// which would refetch the span since the last report for ever.
    pub fn failed(
        &mut self,
        error: &BlobFetchError,
        progressed: bool,
        backoff: &Backoff,
        unit: f64,
    ) -> BlobAfterFailure {
        if error.is_disk_full() {
            return BlobAfterFailure::PauseAll;
        }
        match error {
            BlobFetchError::Stopped => return BlobAfterFailure::LetGo,
            BlobFetchError::Replica(BlobRefusal::Gone) => return BlobAfterFailure::RemoveFiles,
            BlobFetchError::Hash { .. } if !self.mismatched => {
                self.mismatched = true;
                return BlobAfterFailure::TryAgain;
            }
            BlobFetchError::Transport(e) if e.is_retryable() || e.rejection().is_some() => {}
            BlobFetchError::Replica(BlobRefusal::DiskFull | BlobRefusal::Failed(_)) => {}
            BlobFetchError::Transport(_)
            | BlobFetchError::File(_)
            | BlobFetchError::DiskFull
            | BlobFetchError::Size { .. }
            | BlobFetchError::Offset { .. }
            | BlobFetchError::Hash { .. } => return BlobAfterFailure::GiveUp,
        }
        self.failures = if progressed {
            1
        } else {
            self.failures.saturating_add(1)
        };
        BlobAfterFailure::Retry(backoff.delay(self.failures, unit))
    }
}

/// The byte a try at a blob in `status` starts from, its `.part` file being
/// `held` bytes long. Only the recorded progress is durable: every report
/// follows an fsync of the bytes it counts. The file may be longer (written
/// after the last report) and, after a power loss, hold a kept length over
/// lost data.
pub fn blob_resume_from(status: &BlobStatus, held: u64) -> u64 {
    match status {
        BlobStatus::Downloading { got, .. } | BlobStatus::Stopped { got, .. } => held.min(*got),
        BlobStatus::NotDownloaded | BlobStatus::Failed { .. } | BlobStatus::Available { .. } => 0,
    }
}

/// The byte the server's body for a blob of `size` bytes starts at, asked for
/// from `asked`: there, or at 0 if the server sends the whole blob instead of
/// the range. The server must agree on the size.
pub fn blob_body_start(
    size: u64,
    asked: u64,
    total: u64,
    offset: u64,
) -> Result<u64, BlobFetchError> {
    if total != size {
        return Err(BlobFetchError::Size {
            expected: size,
            actual: total,
        });
    }
    if offset == asked || offset == 0 {
        Ok(offset)
    } else {
        Err(BlobFetchError::Offset {
            asked,
            sent: offset,
        })
    }
}

/// Refuses a body that brings a blob of `size` bytes past its size, to `got`.
pub fn check_blob_fits(size: u64, got: u64) -> Result<(), BlobFetchError> {
    if got > size {
        Err(BlobFetchError::Size {
            expected: size,
            actual: got,
        })
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eager_queue(ids: &[BlobId]) -> BlobQueue {
        let mut queue = BlobQueue::default();
        assert_eq!(queue.set_policy(BlobPolicy::Eager, &[]), []);
        queue.registered(ids);
        queue
    }

    fn record(status: BlobStatus) -> LocalBlob {
        LocalBlob {
            id: BlobId::new(),
            size: 1,
            status,
            workdir: false,
        }
    }

    fn downloading() -> BlobStatus {
        BlobStatus::Downloading {
            got: 1,
            path: "/x.part".into(),
        }
    }

    const FREE: Result<BlobFacts, BlobRefusal> = Ok(BlobFacts {
        crop: None,
        fated: false,
    });

    fn unreadable() -> Result<BlobFacts, BlobRefusal> {
        Err(BlobRefusal::Failed("busy".into()))
    }

    /// Local crops go to the front in log order, survive a switch to
    /// `OnDemand` and a request (which keeps their source), and a crop of
    /// a crop waits while the blob it reads is queued.
    #[test]
    fn local_crops_queue_in_order_under_any_policy() {
        let [eager, a, b, c] = std::array::from_fn(|_| BlobId::new());
        let mut queue = eager_queue(&[eager]);
        let (first, second) = (
            PendingCrop { into: b, from: a },
            PendingCrop { into: c, from: b },
        );
        queue.local_crops(&[first, second]);
        assert_eq!(queue.waiting(), [(b, false), (c, false), (eager, false)]);
        assert_eq!(queue.set_policy(BlobPolicy::OnDemand, &[]), []);
        assert_eq!(queue.want(c), None);
        let waiting: Vec<QueuedBlob> = queue.waiting.iter().copied().collect();
        let asked = QueuedBlob {
            wanted: true,
            ..QueuedBlob::local_crop(second)
        };
        assert_eq!(waiting, [asked, QueuedBlob::local_crop(first)]);

        let taken = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(taken.id, b, "c waits for the crop that makes b");
        assert_eq!(queue.take(BlobSlot::Any), None);
        assert_eq!(queue.let_go(&taken, BlobLetGo::Finished), None);
        assert_eq!(queue.take(BlobSlot::Any), Some(asked));
    }

    /// What the engine sees for a blob purged by one answer and registered
    /// again (and asked for) by the next: the purge first, so the request
    /// stays queued.
    #[test]
    fn a_purge_before_a_request_for_the_registered_again_blob_keeps_it_queued() {
        let mut queue = BlobQueue::default();
        let id = BlobId::new();
        assert_eq!(queue.want(id), None);
        queue.purged(&[id]);
        assert_eq!(queue.waiting(), [], "the old request goes");
        assert_eq!(queue.want(id), None);
        assert_eq!(queue.waiting(), [(id, true)]);
    }

    #[test]
    fn the_queue_follows_the_policy() {
        let mut queue = BlobQueue::default();
        let a = record(BlobStatus::NotDownloaded);
        let b = record(BlobStatus::Available { path: "/x".into() });
        let c = record(BlobStatus::NotDownloaded);
        let failed = record(BlobStatus::Failed {
            reason: "gone".into(),
        });

        // OnDemand: registered blobs wait for the user.
        queue.registered(&[a.id]);
        assert_eq!(queue.waiting(), []);
        assert_eq!(queue.want(a.id), None);
        assert_eq!(queue.waiting(), [(a.id, true)]);

        // Eager: everything neither available nor failed, newest first, no
        // duplicates; a user request jumps the queue.
        let known = [a.clone(), b, c.clone(), failed];
        assert_eq!(queue.set_policy(BlobPolicy::Eager, &known), []);
        assert_eq!(queue.waiting(), [(a.id, true), (c.id, false)]);
        let d = BlobId::new();
        queue.registered(&[d, c.id]);
        assert_eq!(queue.waiting(), [(a.id, true), (c.id, false), (d, false)]);
        assert_eq!(queue.want(d), None);
        assert_eq!(queue.waiting(), [(d, true), (a.id, true), (c.id, false)]);

        // Back to OnDemand: only what the user asked for stays.
        assert_eq!(queue.set_policy(BlobPolicy::OnDemand, &[]), []);
        assert_eq!(queue.waiting(), [(d, true), (a.id, true)]);

        // A purged blob waits no longer, asked for or not.
        queue.purged(&[d, c.id]);
        assert_eq!(queue.waiting(), [(a.id, true)]);
    }

    /// A first sync's worth of blobs: registering them (twice), switching
    /// to `Eager` over them, purging half and switching to `OnDemand` each
    /// check membership per blob, which must not scan the queue (50k
    /// blobs scanned per blob would be billions of comparisons, minutes in
    /// a debug build). The switch to `OnDemand` stops only the one blob a
    /// worker took, not every blob it drops.
    #[test]
    fn a_large_queue_registers_switches_and_purges_without_scanning() {
        const COUNT: usize = 50_000;
        let records: Vec<LocalBlob> = (0..COUNT)
            .map(|_| record(BlobStatus::NotDownloaded))
            .collect();
        let ids: Vec<BlobId> = records.iter().map(|b| b.id).collect();
        let mut queue = eager_queue(&ids);
        queue.registered(&ids);
        assert_eq!(queue.set_policy(BlobPolicy::Eager, &records), []);
        let waiting = |queue: &BlobQueue| -> Vec<BlobId> {
            queue.waiting().into_iter().map(|(id, _)| id).collect()
        };
        assert_eq!(waiting(&queue), ids, "registration order, no duplicates");

        // A worker takes the first and lets it go unfinished: it waits at
        // the front again, started.
        let taken = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(taken.id, ids[0]);
        assert_eq!(queue.let_go(&taken, BlobLetGo::Unfinished), None);
        assert_eq!(waiting(&queue).len(), COUNT);

        let (gone, kept) = ids.split_at(COUNT / 2);
        queue.purged(&gone[1..]);
        let left = waiting(&queue);
        assert_eq!(left[0], ids[0]);
        assert_eq!(left[1..], *kept);

        let changes = queue.set_policy(BlobPolicy::OnDemand, &records);
        assert_eq!(queue.waiting(), []);
        assert_eq!(changes, [BlobQueueChange::Stopped(ids[0])], "only that one");
    }

    #[test]
    fn switching_to_eager_queues_no_workdir_blob() {
        let event = record(BlobStatus::NotDownloaded);
        let workdir = LocalBlob {
            workdir: true,
            ..record(BlobStatus::NotDownloaded)
        };
        let mut queue = BlobQueue::default();
        let known = [event.clone(), workdir.clone()];
        assert_eq!(queue.set_policy(BlobPolicy::Eager, &known), []);
        assert_eq!(queue.waiting(), [(event.id, false)]);
        // Asked for, a workdir blob downloads like any other.
        assert_eq!(queue.want(workdir.id), None);
        assert_eq!(queue.waiting(), [(workdir.id, true), (event.id, false)]);
    }

    /// Crops first; then what was downloading, as asked for unless `Eager`
    /// may have started it; then, under `Eager`, the rest.
    #[test]
    fn a_restored_queue_resumes_what_the_store_says_was_under_way() {
        let under_way = record(downloading());
        let workdir = LocalBlob {
            workdir: true,
            ..record(downloading())
        };
        let stopped = record(BlobStatus::Stopped {
            got: 1,
            path: "/x.part".into(),
        });
        let crop = PendingCrop {
            into: BlobId::new(),
            from: BlobId::new(),
        };
        let blobs = [under_way.clone(), workdir.clone(), stopped.clone()];

        let queue = BlobQueue::restored(BlobPolicy::OnDemand, &blobs, &[crop]);
        let resumed = [(crop.into, false), (under_way.id, true), (workdir.id, true)];
        assert_eq!(queue.waiting(), resumed);

        let mut queue = BlobQueue::restored(BlobPolicy::Eager, &blobs, &[crop]);
        let queued = [
            (crop.into, false),
            (under_way.id, false),
            (workdir.id, true),
            (stopped.id, false),
        ];
        assert_eq!(queue.waiting(), queued);
        assert_eq!(
            queue.set_policy(BlobPolicy::OnDemand, &[]),
            [BlobQueueChange::Stopped(under_way.id)],
            "of those dropped, only it was under way"
        );
    }

    #[test]
    fn asking_for_a_blob_an_eager_worker_holds_survives_on_demand() {
        let (id, other) = (BlobId::new(), BlobId::new());
        let mut queue = eager_queue(&[id, other]);
        let held = queue.take(BlobSlot::Any).unwrap();
        let unasked = queue.take(BlobSlot::Any).unwrap();
        assert_eq!((held.id, unasked.id), (id, other));
        assert_eq!(queue.want(id), None);
        // The downloader stops, then the policy goes back to OnDemand:
        // the blob asked for waits, the other one goes.
        assert_eq!(queue.let_go(&held, BlobLetGo::Unfinished), None);
        assert_eq!(queue.let_go(&unasked, BlobLetGo::Unfinished), None);
        assert_eq!(queue.waiting(), [(other, false), (id, true)]);
        let stopped = BlobQueueChange::Stopped(other);
        assert_eq!(queue.set_policy(BlobPolicy::OnDemand, &[]), [stopped]);
        assert_eq!(queue.waiting(), [(id, true)]);

        // The other order: switched while held, then stopped.
        let held = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(queue.want(id), None);
        assert_eq!(queue.set_policy(BlobPolicy::OnDemand, &[]), []);
        assert_eq!(queue.let_go(&held, BlobLetGo::Unfinished), None);
        assert_eq!(queue.waiting(), [(id, true)]);
    }

    /// An eager blob a worker holds while the policy goes to OnDemand, left
    /// unfinished, goes for good; asked for meanwhile, it is queued again;
    /// under `Eager` still, it is too, at the front.
    #[test]
    fn an_unfinished_eager_blob_waits_only_while_wanted() {
        let (id, other) = (BlobId::new(), BlobId::new());

        let mut queue = eager_queue(&[id]);
        let held = queue.take(BlobSlot::Any).unwrap();
        assert!(!queue.drops(&held));
        assert_eq!(queue.set_policy(BlobPolicy::OnDemand, &[]), []);
        assert!(queue.drops(&held));
        let stopped = Some(BlobQueueChange::Stopped(id));
        assert_eq!(queue.let_go(&held, BlobLetGo::Unfinished), stopped);
        assert!(!queue.holds(id), "let go");

        let mut queue = eager_queue(&[id]);
        let held = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(queue.set_policy(BlobPolicy::OnDemand, &[]), []);
        assert_eq!(queue.want(id), None);
        assert!(!queue.drops(&held));
        assert_eq!(queue.let_go(&held, BlobLetGo::Unfinished), None);
        assert_eq!(queue.waiting(), [(id, true)]);

        let mut queue = eager_queue(&[id, other]);
        let held = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(queue.let_go(&held, BlobLetGo::Unfinished), None);
        assert_eq!(queue.waiting(), [(id, false), (other, false)]);
    }

    #[test]
    fn a_cancelled_blob_is_stopped_whatever_the_policy() {
        let (held, waiting) = (BlobId::new(), BlobId::new());
        let mut queue = eager_queue(&[held, waiting]);
        let item = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(queue.cancel(waiting), None, "it never started");
        assert_eq!(queue.waiting(), []);
        assert_eq!(queue.cancel(held), None, "its worker lets it go");
        assert!(queue.drops(&item));
        let stopped = Some(BlobQueueChange::Stopped(held));
        assert_eq!(queue.let_go(&item, BlobLetGo::Unfinished), stopped);
        assert_eq!(queue.waiting(), []);
    }

    /// A worker backing off hands its blob over once it is asked for and the
    /// Wanted worker idle, one blob per idle spell, for that worker alone.
    #[test]
    fn a_blob_asked_for_goes_to_the_idle_wanted_worker() {
        let (a, b) = (BlobId::new(), BlobId::new());
        let mut queue = eager_queue(&[a, b]);
        let held_a = queue.take(BlobSlot::Any).unwrap();
        let held_b = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(queue.want(a), None);
        assert_eq!(queue.want(b), None);
        assert_eq!(
            queue.backing_off(&held_a),
            BlobBackingOff::Wait,
            "it is busy"
        );

        assert_eq!(queue.take(BlobSlot::Wanted), None);
        assert!(queue.now_idle(BlobSlot::Wanted));
        assert!(!queue.now_idle(BlobSlot::Wanted), "it was already");
        assert_eq!(queue.backing_off(&held_a), BlobBackingOff::LetGo(None));
        assert_eq!(queue.backing_off(&held_b), BlobBackingOff::Wait);
        assert_eq!(queue.take(BlobSlot::Any), None, "reserved");
        assert_eq!(queue.take(BlobSlot::Wanted), Some(QueuedBlob::wanted(a)));
    }

    /// A worker backing off lets its blob go for a local crop, behind it.
    #[test]
    fn a_worker_backing_off_yields_to_a_local_crop() {
        let id = BlobId::new();
        let mut queue = eager_queue(&[id]);
        let held = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(queue.backing_off(&held), BlobBackingOff::Wait);
        let crop = PendingCrop {
            into: BlobId::new(),
            from: BlobId::new(),
        };
        queue.local_crops(&[crop]);
        assert_eq!(queue.backing_off(&held), BlobBackingOff::LetGo(None));
        assert_eq!(queue.waiting(), [(crop.into, false), (id, false)]);
    }

    #[test]
    fn a_full_disk_pauses_every_download_until_one_is_asked_for() {
        let (id, other) = (BlobId::new(), BlobId::new());
        let mut queue = eager_queue(&[id, other]);
        let held = queue.take(BlobSlot::Any).unwrap();
        let backing_off = queue.take(BlobSlot::Any).unwrap();
        let paused = BlobQueueChange::DiskFull(true);
        assert_eq!(queue.disk_full(&held), [paused]);
        assert_eq!(queue.backing_off(&backing_off), BlobBackingOff::LetGo(None));
        assert_eq!(queue.waiting(), [(other, false), (id, false)]);
        assert_eq!(queue.take(BlobSlot::Any), None);
        assert_eq!(queue.take(BlobSlot::Wanted), None);

        assert_eq!(queue.want(id), Some(BlobQueueChange::DiskFull(false)));
        assert_eq!(queue.take(BlobSlot::Any), Some(QueuedBlob::wanted(id)));
    }

    /// The replica says whether a blob is made by a crop, however it was
    /// queued; how it was queued counts only when the replica can't say.
    #[test]
    fn a_blob_with_a_crop_pending_is_cropped_first() {
        let crop = PendingCrop {
            into: BlobId::new(),
            from: BlobId::new(),
        };
        let pending = Ok(BlobFacts {
            crop: Some(crop),
            fated: false,
        });
        let mut queue = BlobQueue::default();
        assert_eq!(queue.want(crop.into), None);
        let mut item = queue.take(BlobSlot::Any).unwrap();
        assert_eq!(queue.first(&mut item, &unreadable()), BlobStart::Fetch);
        assert_eq!(queue.first(&mut item, &FREE), BlobStart::Fetch);
        assert_eq!(queue.first(&mut item, &pending), BlobStart::Crop(crop));
        assert_eq!(item.source, Source::LocalCrop { from: crop.from });
        assert_eq!(queue.first(&mut item, &unreadable()), BlobStart::Crop(crop));

        assert_eq!(queue.want(crop.from), None);
        assert_eq!(queue.first(&mut item, &pending), BlobStart::Wait);
        assert_eq!(queue.let_go(&item, BlobLetGo::Unfinished), None);
        assert_eq!(queue.take(BlobSlot::Any).unwrap().id, crop.from);
        assert_eq!(queue.take(BlobSlot::Any), None, "it waits as a crop now");
    }

    #[test]
    fn a_blob_no_crop_made_is_fetched_only_if_wanted_and_still_served() {
        let crop = PendingCrop {
            into: BlobId::new(),
            from: BlobId::new(),
        };
        let fated = Ok(BlobFacts {
            crop: None,
            fated: true,
        });
        let mut queue = BlobQueue::default();
        queue.local_crops(&[crop]);
        let taken = queue.take(BlobSlot::Any).unwrap();
        let unreadable = unreadable();
        let first = |queue: &BlobQueue, facts| queue.first(&mut { taken }, facts);
        let after = |queue: &BlobQueue, facts| queue.after_crop(&mut { taken }, facts);
        assert_eq!(first(&queue, &FREE), BlobStart::Finish, "made already");
        assert_eq!(after(&queue, &FREE), BlobStart::Finish);

        assert_eq!(queue.want(crop.into), None);
        assert_eq!(first(&queue, &FREE), BlobStart::Fetch);
        assert_eq!(after(&queue, &FREE), BlobStart::Fetch);
        assert_eq!(after(&queue, &unreadable), BlobStart::Fetch);
        assert_eq!(after(&queue, &fated), BlobStart::Finish);

        let mut queue = eager_queue(&[]);
        assert_eq!(after(&queue, &FREE), BlobStart::Fetch);
        assert_eq!(queue.set_policy(BlobPolicy::OnDemand, &[]), []);
        assert_eq!(after(&queue, &FREE), BlobStart::Finish);
    }

    fn failed(tries: &mut BlobTries, error: BlobFetchError, progressed: bool) -> BlobAfterFailure {
        tries.failed(&error, progressed, &Backoff::default(), 1.0)
    }

    fn offline() -> BlobFetchError {
        TransportError::Io("offline".into()).into()
    }

    #[test]
    fn a_retryable_failure_backs_off_from_the_last_progress() {
        let retry = |ms| BlobAfterFailure::Retry(Duration::from_millis(ms));
        let mut tries = BlobTries::default();
        assert_eq!(failed(&mut tries, offline(), false), retry(500));
        assert_eq!(failed(&mut tries, offline(), false), retry(1000));
        let busy = BlobRefusal::Failed("busy".into());
        assert_eq!(failed(&mut tries, busy.into(), false), retry(2000));
        assert_eq!(failed(&mut tries, offline(), true), retry(500));
        assert_eq!(failed(&mut tries, offline(), false), retry(1000));
    }

    #[test]
    fn a_second_hash_mismatch_in_a_hold_is_the_servers() {
        let mismatch = || BlobFetchError::Hash {
            expected: ContentHash::of(b"a"),
            actual: ContentHash::of(b"b"),
        };
        let mut tries = BlobTries::default();
        assert_eq!(
            failed(&mut tries, mismatch(), true),
            BlobAfterFailure::TryAgain
        );
        let retry = BlobAfterFailure::Retry(Duration::from_millis(500));
        assert_eq!(failed(&mut tries, offline(), false), retry);
        assert_eq!(
            failed(&mut tries, mismatch(), true),
            BlobAfterFailure::GiveUp
        );
    }

    #[test]
    fn a_failure_no_retry_mends_ends_the_tries() {
        let size = BlobFetchError::Size {
            expected: 1,
            actual: 2,
        };
        let offset = BlobFetchError::Offset { asked: 2, sent: 1 };
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let full = || std::io::Error::from(std::io::ErrorKind::StorageFull);
        for (error, after) in [
            (size, BlobAfterFailure::GiveUp),
            (offset, BlobAfterFailure::GiveUp),
            (denied.into(), BlobAfterFailure::GiveUp),
            (full().into(), BlobAfterFailure::PauseAll),
            (BlobRefusal::DiskFull.into(), BlobAfterFailure::PauseAll),
            (BlobRefusal::Gone.into(), BlobAfterFailure::RemoveFiles),
            (BlobFetchError::Stopped, BlobAfterFailure::LetGo),
        ] {
            let what = error.to_string();
            assert_eq!(
                failed(&mut BlobTries::default(), error, true),
                after,
                "{what}"
            );
        }
    }

    /// The fault the disk-full rule reads: the OS's `ENOSPC` and quota
    /// errors, nothing else.
    #[cfg(unix)]
    #[test]
    fn only_a_full_disk_or_quota_is_disk_full() {
        let file = |raw| BlobFetchError::from(std::io::Error::from_raw_os_error(raw));
        assert!(file(libc::ENOSPC).is_disk_full());
        assert!(file(libc::EDQUOT).is_disk_full());
        assert!(!file(libc::EACCES).is_disk_full());
        assert!(!file(libc::ENOENT).is_disk_full());
        assert!(!offline().is_disk_full());
    }

    #[test]
    fn a_try_resumes_from_the_recorded_bytes_the_file_still_has() {
        let path = std::path::PathBuf::from("/x.part");
        let got = |got| BlobStatus::Downloading {
            got,
            path: path.clone(),
        };
        assert_eq!(
            blob_resume_from(&got(5), 9),
            5,
            "the rest may not be durable"
        );
        assert_eq!(blob_resume_from(&got(5), 3), 3);
        let stopped = BlobStatus::Stopped {
            got: 5,
            path: path.clone(),
        };
        assert_eq!(blob_resume_from(&stopped, 9), 5);
        assert_eq!(blob_resume_from(&BlobStatus::NotDownloaded, 9), 0);
    }

    #[test]
    fn a_body_starts_where_asked_or_at_zero_and_never_passes_the_size() {
        assert_eq!(blob_body_start(10, 4, 10, 4).unwrap(), 4);
        assert_eq!(blob_body_start(10, 4, 10, 0).unwrap(), 0, "the whole blob");
        assert!(matches!(
            blob_body_start(10, 4, 10, 3),
            Err(BlobFetchError::Offset { asked: 4, sent: 3 })
        ));
        assert!(matches!(
            blob_body_start(10, 0, 11, 0),
            Err(BlobFetchError::Size {
                expected: 10,
                actual: 11
            })
        ));
        assert!(check_blob_fits(10, 10).is_ok());
        assert!(check_blob_fits(10, 11).is_err());
    }
}

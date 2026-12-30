//! The replica's side of sync: takes what the engine reports, writes it,
//! orders the link what to do next and answers the blob downloader (see
//! [`sync_messages`]).
//!
//! [`sync_messages`]: crate::sync_messages

use std::collections::HashSet;
use std::fmt;

use skywave_proto::{EventBatch, HelloResponse};

use crate::client::{Core, CoreError};
use crate::engine::downloads::{BlobFacts, BlobQueueChange};
use crate::engine::outbox::{HandOver, Step};
use crate::model::BlobRefusal;
use crate::pairing::{PairError, Paired};
use crate::seam::{OwnerRequest, Request, Seam};
use crate::store::{LogCheck, StoreError};
use crate::sync_messages::{
    BlobAnswer, BlobAsk, ConnectionId, LinkOrder, LinkReport, OpenedBlob, PageAnswer, SendOutcome,
    SyncReport,
};
use crate::view::{BlobId, CommandId, DeviceId, PairedLink};

/// The one writer of what sync brings. Its orders go out as
/// [`Request::Link`] and its answers to the blob downloader as
/// [`Request::Blob`], on the core's request channel. It holds a handle to the
/// core, so it must go before [`Core::close`](crate::Core::close).
pub struct SyncInbox {
    seam: Seam,
    /// The highest connection number heard of: reports of a lower one are
    /// from a connection that ended.
    newest: u64,
    /// The connection whose `hello` passed the log check, until it ends.
    open: Option<OpenConnection>,
}

impl SyncInbox {
    /// The owner of `core`'s replica, with no connection open. Whoever
    /// starts the engine makes one, and passes it every report.
    pub fn new(core: &Core) -> SyncInbox {
        SyncInbox {
            seam: core.seam(),
            newest: 0,
            open: None,
        }
    }

    /// Writes what `report` brings and orders the link what follows from it.
    /// A report of a connection older than one already heard of changes
    /// nothing. When the replica can't be read or written, the connection
    /// gets [`LinkOrder::Failed`] and is over.
    pub fn take(&mut self, report: SyncReport) {
        match report {
            SyncReport::Link { connection, report } => {
                if !self.hear(connection.number) {
                    tracing::debug!(?connection, "dropping a report of an ended connection");
                    return;
                }
                if let Err(error) = self.link_reported(connection, report) {
                    self.fail(connection, &error);
                }
            }
            SyncReport::LinkStopped { number } => {
                if self.hear(number) {
                    self.open = None;
                }
            }
            SyncReport::Answer { req, answer } => {
                if let Err(error) = self.answered(req, answer) {
                    tracing::warn!(%error, req, "cannot keep a page's answer");
                }
            }
            SyncReport::Pairing(outcome) => self.pairing_ended(outcome),
            SyncReport::Blob {
                replica,
                number,
                ask,
            } => {
                let answer = blob_answer(&self.seam.bound_to(replica), ask);
                self.seam.request(Request::Blob { number, answer });
            }
            SyncReport::BlobQueue(change) => self.blob_queue_changed(change),
        }
    }

    /// Does what the core asked of the replica's owner: hands the open
    /// connection the next command, or takes one step of reading or
    /// reclaiming this device's storage, or of deleting what removed sessions
    /// left. A step asks for the next one the
    /// same way, so what else the owner has queued goes in between.
    pub fn serve(&mut self, request: OwnerRequest) {
        match request {
            OwnerRequest::OutboxChanged => {
                if let Some(open) = &mut self.open
                    && let Err(error) = open.advance()
                {
                    let connection = open.id;
                    self.fail(connection, &error);
                }
            }
            OwnerRequest::DeviceStorage { req } => self.seam.device_storage_step(req),
            OwnerRequest::ReclaimDeviceStorage { req } => self.reclaim_device_space(req),
            OwnerRequest::PurgeDeleted => {
                if let Err(error) = self.seam.core.purge_step() {
                    tracing::warn!(%error, "cannot delete what removed sessions left");
                }
            }
        }
    }

    /// Stores and shows what the download queue did.
    fn blob_queue_changed(&self, change: BlobQueueChange) {
        match change {
            BlobQueueChange::Stopped(id) => {
                if let Err(error) = self.seam.blob_stopped(id) {
                    tracing::warn!(?id, %error, "cannot mark the blob's download stopped");
                }
            }
            BlobQueueChange::DiskFull(full) => self.seam.blobs_disk_full(full),
        }
    }

    /// Gives the answer to the core's request `req` to the page that asked,
    /// storing what is kept. One the page no longer waits for changes
    /// nothing.
    fn answered(&self, req: u64, answer: PageAnswer) -> Result<(), CoreError> {
        let seam = &self.seam;
        match answer {
            PageAnswer::Dirs(result) => seam.dirs_listed(req, result),
            PageAnswer::Conversations(result) => seam.conversations_listed(req, result),
            PageAnswer::Storage(result) => seam.storage_reported(req, result),
            PageAnswer::StorageReclaimed(result) => seam.storage_reclaimed(req, result),
            // The worktrees page takes it before it gets here: nothing of it
            // is stored.
            PageAnswer::Worktrees(_) => {
                tracing::debug!(req, "a worktree list nobody asked for dropped");
            }
            PageAnswer::UsageLimits(result) => seam.usage_limits_answered(req, result)?,
            PageAnswer::LoginStarted(result) => seam.login_started(req, result),
            PageAnswer::LoginFinished(result) => seam.login_finished(req, result)?,
            PageAnswer::Workdir { ask, result } => seam.workdir_answered(req, ask, result)?,
            PageAnswer::Pushed {
                session,
                path,
                result,
            } => seam.workdir_pushed(req, session, path, result)?,
            PageAnswer::Transcribed(result) => seam.transcribed(req, result),
            PageAnswer::LinesIndexed(result) => {
                seam.lines_counted(req, result.map(|index| index.len()));
            }
            // The core's own crop page never asks: its head reads them.
            PageAnswer::LinesRead(_) => {
                tracing::debug!(req, "lines nobody asked for dropped");
            }
            // The session page takes it before it gets here.
            PageAnswer::AttachmentPrepared(_) => {
                tracing::debug!(req, "an attachment nobody asked for dropped");
            }
        }
        Ok(())
    }

    /// Stores a new pairing, which asks for a connection; or the pairing
    /// screen shows why there is none.
    fn pairing_ended(&self, outcome: Result<Paired, PairError>) {
        match outcome {
            Ok(Paired {
                address,
                credentials,
            }) => {
                if let Err(error) = self.seam.pairing_succeeded(&address, credentials) {
                    let reason = format!("paired, but could not save the identity: {error}");
                    self.seam.pairing_failed(reason);
                }
            }
            Err(error) => self.seam.pairing_failed(error.to_string()),
        }
    }

    /// Takes one step of the reclaim `req` ([`Core::reclaim_step`]). If that
    /// fails, so does `req`.
    ///
    /// [`Core::reclaim_step`]: crate::Core::reclaim_step
    fn reclaim_device_space(&self, req: u64) {
        if let Err(error) = self.seam.core.reclaim_step(req) {
            tracing::warn!(%error, "cannot reclaim this device's storage");
            self.seam.device_reclaim_failed(req, error.to_string());
        }
    }

    /// Whether connection `number` is the newest heard of. A newer one than
    /// that ends the one before.
    fn hear(&mut self, number: u64) -> bool {
        if number > self.newest {
            self.newest = number;
            self.open = None;
        }
        number == self.newest
    }

    fn link_reported(
        &mut self,
        connection: ConnectionId,
        report: LinkReport,
    ) -> Result<(), CoreError> {
        let seam = self.seam.bound_to(connection.replica);
        match report {
            LinkReport::Shown(link) => {
                match link {
                    PairedLink::Connecting
                    | PairedLink::Reconnecting { .. }
                    | PairedLink::Rejected(_) => self.open = None,
                    PairedLink::Online { .. } | PairedLink::CatchingUp { .. } => {}
                }
                seam.set_link(link);
                Ok(())
            }
            LinkReport::Opening => {
                let since = seam.server_run()?;
                order(&seam, connection, LinkOrder::Greet { since });
                Ok(())
            }
            LinkReport::Hello(hello) => self.greeted(connection, seam, &hello),
            LinkReport::DraftImages => {
                let hashes = seam.draft_image_hashes()?;
                order(&seam, connection, LinkOrder::DraftImages(hashes));
                Ok(())
            }
            LinkReport::Batch(batch) => self.on_open(|open| open.store(&batch)),
            LinkReport::Devices(hello) => self.on_open(|open| open.seam.hello_received(&hello)),
            LinkReport::Sent { id, outcome } => self.on_open(|open| open.sent(id, outcome)),
        }
    }

    /// Opens the connection if the server's log goes on from the replica's.
    fn greeted(
        &mut self,
        connection: ConnectionId,
        seam: Seam,
        hello: &HelloResponse,
    ) -> Result<(), CoreError> {
        if let LogCheck::Lost { seen } = seam.log_checked(hello)? {
            tracing::warn!(?seen, head = ?hello.head, log = ?hello.log, "the server's log lost events this device holds");
            order(&seam, connection, LinkOrder::HistoryLost { seen });
            return Ok(());
        }
        seam.hello_received(hello)?;
        let after = seam.cursor()?;
        order(&seam, connection, LinkOrder::Start { after });
        self.open
            .insert(OpenConnection {
                id: connection,
                seam,
                hand_over: HandOver::default(),
                asked: HashSet::new(),
            })
            .advance()
    }

    /// Runs `change` on the open connection. Without one there is nothing to
    /// do: the report was sent before its connection heard that it is over.
    fn on_open(
        &mut self,
        change: impl FnOnce(&mut OpenConnection) -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        self.open.as_mut().map_or(Ok(()), change)
    }

    fn fail(&mut self, connection: ConnectionId, error: &CoreError) {
        tracing::warn!(%error, "the replica could not serve the link");
        self.open = None;
        let message = error.to_string();
        order(&self.seam, connection, LinkOrder::Failed { message });
    }
}

impl fmt::Debug for SyncInbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncInbox")
            .field("newest", &self.newest)
            .field("open", &self.open.as_ref().map(|open| open.id))
            .finish()
    }
}

/// A connection that may pull and send.
struct OpenConnection {
    id: ConnectionId,
    /// Bound to the connection's replica.
    seam: Seam,
    hand_over: HandOver,
    /// Devices the server was asked about on this connection, so one it does
    /// not list costs one more `hello`, not one per batch.
    asked: HashSet<DeviceId>,
}

impl OpenConnection {
    /// Stores a pulled batch, then says so.
    fn store(&mut self, batch: &EventBatch) -> Result<(), CoreError> {
        let applied = self.seam.apply_events(batch)?;
        if !applied.blobs.is_empty() || !applied.local_crops.is_empty() {
            self.seam.core.shared.request(Request::BlobsRegistered {
                ids: applied.blobs,
                crops: applied.local_crops,
            });
        }
        let unnamed = self.seam.unnamed_devices(batch);
        let new = unnamed.into_iter().filter(|id| self.asked.insert(*id));
        let ask_devices = new.count() > 0;
        order(&self.seam, self.id, LinkOrder::Stored { ask_devices });
        // The batch may have settled the command the engine has, or be what
        // a lost reply waits for.
        self.advance()
    }

    /// Settles command `id` as `outcome` says, then hands over the next.
    fn sent(&mut self, id: CommandId, outcome: SendOutcome) -> Result<(), CoreError> {
        match outcome {
            SendOutcome::Answered(result) => self.seam.command_result(id, &result)?,
            SendOutcome::AttachmentRefused(reason) => {
                self.seam.command_attachment_refused(id, reason)?;
            }
            SendOutcome::FileExists { position, existing } => {
                self.seam.command_file_exists(id, position, existing)?;
            }
            SendOutcome::Undeliverable => self.seam.command_undeliverable(id)?,
            SendOutcome::Unsent => {}
            SendOutcome::ReplyLost { head } => {
                self.hand_over.reply_lost(id, head);
                return self.advance();
            }
        }
        self.hand_over.done(id);
        self.advance()
    }

    /// Carries out what [`HandOver::next`] says until it says wait. A command
    /// is claimed on disk before it is handed over, so a crash can't forget
    /// that it may have been sent.
    fn advance(&mut self) -> Result<(), CoreError> {
        loop {
            let pending = self.seam.pending_outbox()?;
            let ids: Vec<CommandId> = pending.iter().map(|entry| entry.command.id).collect();
            match self.hand_over.next(&ids) {
                Step::Send(id) => {
                    if self.seam.command_sending(id)?
                        && let Some(entry) = pending.into_iter().find(|e| e.command.id == id)
                    {
                        self.hand_over.handed_over(id);
                        let send = LinkOrder::Send {
                            command: Box::new(entry.command),
                            files: entry.files,
                        };
                        order(&self.seam, self.id, send);
                    }
                }
                Step::TakeBack(id) => order(&self.seam, self.id, LinkOrder::TakeBack(id)),
                Step::AskLog { id, head } => {
                    if !self.seam.command_unlogged(id, head)? {
                        return Ok(());
                    }
                    self.hand_over.done(id);
                }
                Step::Wait => return Ok(()),
            }
        }
    }
}

/// Does what a blob's download asks, through `seam`, which is bound to the
/// replica it downloads for.
fn blob_answer(seam: &Seam, ask: BlobAsk) -> BlobAnswer {
    match ask {
        BlobAsk::Facts(id) => BlobAnswer::Facts(blob_facts(seam, id)),
        BlobAsk::Open(id) => BlobAnswer::Opened(match seam.leased_blob(id) {
            Ok(found) => Ok(found.map(|(record, lease)| OpenedBlob {
                record,
                lease,
                source: None,
            })),
            Err(error) => Err(refusal(id, &error)),
        }),
        BlobAsk::OpenCrop(crop) => BlobAnswer::Opened(match seam.local_crop(crop) {
            Ok(found) => Ok(found.map(|(record, lease, source)| OpenedBlob {
                record,
                lease,
                source,
            })),
            Err(error) => Err(refusal(crop.into, &error)),
        }),
        BlobAsk::Write { id, lease, status } => BlobAnswer::Written(
            seam.leased_blob_status(id, lease, status)
                .map_err(|error| refusal(id, &error)),
        ),
        BlobAsk::CropEnded(crop) => {
            match seam.local_crop_ended(crop) {
                Ok(()) | Err(CoreError::Superseded) => {}
                Err(error) => tracing::warn!(?crop, %error, "cannot purge the cropped blob"),
            }
            BlobAnswer::Facts(blob_facts(seam, crop.into))
        }
    }
}

fn blob_facts(seam: &Seam, id: BlobId) -> Result<BlobFacts, BlobRefusal> {
    let read = || {
        Ok(BlobFacts {
            crop: seam.pending_crop_into(id)?,
            fated: seam.blob_fated(id)?,
        })
    };
    read().map_err(|error| refusal(id, &error))
}

/// Why the replica refused what a download of `id` asked, as the downloader
/// needs to know it.
fn refusal(id: BlobId, error: &CoreError) -> BlobRefusal {
    match error {
        CoreError::Store(StoreError::UnknownBlob(_)) | CoreError::Superseded => BlobRefusal::Gone,
        CoreError::Store(error) if error.disk_full() => BlobRefusal::DiskFull,
        error => {
            tracing::warn!(?id, %error, "the replica could not serve a blob's download");
            BlobRefusal::Failed(error.to_string())
        }
    }
}

fn order(seam: &Seam, connection: ConnectionId, order: LinkOrder) {
    let request = Request::Link { connection, order };
    seam.core.shared.request(request);
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use skywave_proto::{
        BlobRef, BlobUse, ChangesResult, CommandKind, CommandResult, ContentHash, ContextId,
        DeviceInfo, Event, EventKind, FileBody, FileResult, Full, LineSpan, LogId, LogRun,
        LoginFlowId, LoginStartResult, PROTOCOL_VERSION, RunId, RunsSince, ServerId, ToolResult,
        UsageLimitsResult,
    };

    use super::*;
    use crate::client::{Core, lock};
    use crate::identity::PairedCredentials;
    use crate::model::{AttachmentRefusal, OutboxEntry, OutboxStatus};
    use crate::model::{BlobStatus, ChangedSince, CropSource, PendingCrop};
    use crate::transport::TransportError;
    use crate::view::{Link, LinkRejection, Screen, Seq, SessionId, WorkdirPane};
    use crate::workdir::{WorkdirAnswer, WorkdirAsk};
    use crate::{Action, Route};

    /// An inbox over a paired core nobody else serves.
    struct Fixture {
        _dir: tempfile::TempDir,
        seam: Seam,
        requests: Receiver<Request>,
        owner: Receiver<OwnerRequest>,
        inbox: SyncInbox,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let seam = Core::open_detached(dir.path()).unwrap().seam();
            pair(&seam, "CA");
            let requests = seam.take_requests().unwrap();
            let owner = seam.take_owner_requests().unwrap();
            Fixture {
                _dir: dir,
                inbox: SyncInbox::new(seam.core()),
                seam,
                requests,
                owner,
            }
        }

        /// A fixture whose connection 1 is open, with `commands` queued
        /// before; what it ordered is still to be read.
        fn open(commands: usize) -> (Fixture, Vec<CommandId>) {
            let mut fixture = Fixture::new();
            let ids = (0..commands).map(|_| fixture.queue()).collect();
            fixture.report(1, LinkReport::Hello(hello(Seq::ZERO)));
            (fixture, ids)
        }

        fn connection(&self, number: u64) -> ConnectionId {
            let replica = lock(&self.seam.core.shared.state).server_epoch;
            ConnectionId { replica, number }
        }

        fn report(&mut self, number: u64, report: LinkReport) {
            let connection = self.connection(number);
            self.inbox.take(SyncReport::Link { connection, report });
        }

        fn sent(&mut self, id: CommandId, outcome: SendOutcome) {
            self.report(1, LinkReport::Sent { id, outcome });
        }

        /// The user queues a command; the inbox is not told.
        fn queue(&mut self) -> CommandId {
            self.seam
                .core
                .dispatch(Action::CreateSession {
                    session_id: SessionId::new(),
                    workdir: "/srv/a".into(),
                    conversation: None,
                    worktree: None,
                })
                .unwrap();
            self.outbox().last().unwrap().command.id
        }

        /// Every outbox entry, as on disk.
        fn outbox(&self) -> Vec<OutboxEntry> {
            lock(&self.seam.core.shared.state).store.outbox().unwrap()
        }

        fn entry(&self, id: CommandId) -> OutboxEntry {
            let mut outbox = self.outbox().into_iter();
            outbox.find(|entry| entry.command.id == id).unwrap()
        }

        /// The orders since the last look, each with its connection's number.
        fn numbered_orders(&self) -> Vec<(u64, LinkOrder)> {
            self.requests
                .try_iter()
                .filter_map(|request| match request {
                    Request::Link { connection, order } => Some((connection.number, order)),
                    _ => None,
                })
                .collect()
        }

        fn orders(&self) -> Vec<LinkOrder> {
            self.numbered_orders().into_iter().map(|(_, o)| o).collect()
        }

        fn send(&self, id: CommandId) -> LinkOrder {
            LinkOrder::Send {
                command: Box::new(self.entry(id).command),
                files: Vec::new(),
            }
        }
    }

    fn pair(seam: &Seam, ca: &str) {
        let credentials = PairedCredentials {
            device_id: DeviceId::new(),
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: ca.into(),
        };
        seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
            .unwrap();
    }

    const RUN: RunId = RunId(uuid::Uuid::from_u128(2));

    fn hello(head: Seq) -> HelloResponse {
        HelloResponse {
            protocol_version: PROTOCOL_VERSION,
            server_id: ServerId::new(),
            device_id: DeviceId::new(),
            head,
            log: LogRun {
                log: LogId(uuid::Uuid::from_u128(1)),
                run: RUN,
                since: Some(RunsSince::Known { next_start: None }),
            },
            devices: Vec::new(),
            shell: false,
            screen: false,
            bypass: false,
            login_expires: None,
            agent_login_offered: false,
            agent_logged_out: false,
            transcribe: false,
        }
    }

    fn event(session_id: SessionId, command_id: Option<CommandId>, kind: EventKind) -> Event {
        Event {
            session_id,
            at: chrono::Utc::now(),
            command_id,
            context: ContextId::first_of(session_id),
            kind,
        }
    }

    fn created(session_id: SessionId, command_id: Option<CommandId>) -> Event {
        let kind = EventKind::SessionCreated {
            workdir: "/srv/a".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        event(session_id, command_id, kind)
    }

    fn batch(from: u64, events: Vec<Event>) -> LinkReport {
        LinkReport::Batch(EventBatch {
            from: Seq(from),
            events,
        })
    }

    const STORED: LinkOrder = LinkOrder::Stored { ask_devices: false };
    const START: LinkOrder = LinkOrder::Start { after: Seq::ZERO };

    #[test]
    fn a_connection_is_greeted_with_the_run_last_seen_and_started_at_the_cursor() {
        let mut fixture = Fixture::new();
        fixture.report(1, LinkReport::Opening);
        assert_eq!(fixture.orders(), [LinkOrder::Greet { since: None }]);
        fixture.report(1, LinkReport::Hello(hello(Seq(1))));
        assert_eq!(fixture.orders(), [START]);
        fixture.report(1, batch(1, vec![created(SessionId::new(), None)]));
        assert_eq!(fixture.orders(), [STORED]);

        fixture.report(2, LinkReport::Opening);
        fixture.report(2, LinkReport::Hello(hello(Seq(1))));
        assert_eq!(
            fixture.orders(),
            [
                LinkOrder::Greet { since: Some(RUN) },
                LinkOrder::Start { after: Seq(1) }
            ]
        );
    }

    #[test]
    fn a_log_that_lost_events_opens_no_connection() {
        let (mut fixture, _) = Fixture::open(0);
        fixture.report(1, batch(1, vec![created(SessionId::new(), None)]));
        fixture.queue();
        fixture.orders();

        fixture.report(2, LinkReport::Hello(hello(Seq::ZERO)));
        fixture.inbox.serve(OwnerRequest::OutboxChanged);
        assert_eq!(fixture.orders(), [LinkOrder::HistoryLost { seen: Seq(1) }]);
    }

    #[test]
    fn a_command_is_claimed_on_disk_and_handed_over_one_at_a_time() {
        let (mut fixture, ids) = Fixture::open(2);
        assert_eq!(fixture.orders(), [START, fixture.send(ids[0])]);
        let claimed = fixture.entry(ids[0]);
        assert_eq!((claimed.status, claimed.tries), (OutboxStatus::Sending, 1));
        assert_eq!(fixture.entry(ids[1]).tries, 0);

        let result = CommandResult::Accepted { seq: Seq(1) };
        fixture.sent(ids[0], SendOutcome::Answered(result.clone()));
        assert_eq!(fixture.entry(ids[0]).status, OutboxStatus::Done(result));
        assert_eq!(fixture.orders(), [fixture.send(ids[1])]);
    }

    /// The claim comes first: one that can't be written hands nothing over.
    #[test]
    fn a_command_whose_claim_fails_is_not_handed_over() {
        let (mut fixture, _) = Fixture::open(0);
        let id = fixture.queue();
        fixture.orders();
        fixture.seam.core.db().refuse_writes().unwrap();

        fixture.inbox.serve(OwnerRequest::OutboxChanged);
        let orders = fixture.orders();
        assert!(
            matches!(orders.as_slice(), [LinkOrder::Failed { .. }]),
            "{orders:?}"
        );
        assert_eq!(fixture.entry(id).tries, 0);

        // The connection is over.
        fixture.inbox.serve(OwnerRequest::OutboxChanged);
        assert_eq!(fixture.orders(), []);
    }

    #[test]
    fn an_unsent_command_is_claimed_again() {
        let (mut fixture, ids) = Fixture::open(1);
        fixture.orders();
        fixture.sent(ids[0], SendOutcome::Unsent);
        assert_eq!(fixture.orders(), [fixture.send(ids[0])]);
        assert_eq!(fixture.entry(ids[0]).tries, 2);
    }

    #[test]
    fn a_command_given_up_on_is_settled_and_the_next_goes_out() {
        let refused = AttachmentRefusal::Missing;
        for (outcome, status) in [
            (SendOutcome::Undeliverable, OutboxStatus::Undeliverable),
            (
                SendOutcome::AttachmentRefused(refused),
                OutboxStatus::AttachmentRefused(refused),
            ),
            (
                SendOutcome::FileExists {
                    position: 0,
                    existing: ContentHash::of(b"other"),
                },
                OutboxStatus::AttachmentRefused(AttachmentRefusal::FileExists),
            ),
        ] {
            let (mut fixture, ids) = Fixture::open(2);
            fixture.orders();
            fixture.sent(ids[0], outcome);
            assert_eq!(fixture.entry(ids[0]).status, status);
            assert_eq!(fixture.orders(), [fixture.send(ids[1])]);
        }
    }

    #[test]
    fn a_command_taken_back_is_let_go_before_the_next_goes_out() {
        let (mut fixture, ids) = Fixture::open(2);
        fixture.orders();
        let core = &mut fixture.seam.core;
        core.dispatch(Action::Discard(ids[0])).unwrap();
        fixture.inbox.serve(OwnerRequest::OutboxChanged);
        assert_eq!(fixture.orders(), [LinkOrder::TakeBack(ids[0])]);
        fixture.sent(ids[0], SendOutcome::Unsent);
        assert_eq!(fixture.orders(), [fixture.send(ids[1])]);
    }

    #[test]
    fn a_command_with_a_lost_reply_fails_once_the_log_is_applied_without_it() {
        let (mut fixture, ids) = Fixture::open(2);
        fixture.orders();
        fixture.sent(ids[0], SendOutcome::ReplyLost { head: Seq(2) });
        fixture.report(1, batch(1, vec![created(SessionId::new(), None)]));
        assert_eq!(fixture.orders(), [STORED], "the log can't tell yet");
        assert_eq!(fixture.entry(ids[0]).status, OutboxStatus::Sending);

        fixture.report(1, batch(2, vec![created(SessionId::new(), None)]));
        assert_eq!(fixture.entry(ids[0]).status, OutboxStatus::Undeliverable);
        assert_eq!(fixture.orders(), [STORED, fixture.send(ids[1])]);
    }

    #[test]
    fn a_command_with_a_lost_reply_is_accepted_by_its_event() {
        let (mut fixture, ids) = Fixture::open(2);
        fixture.orders();
        let CommandKind::CreateSession { session_id, .. } = fixture.entry(ids[0]).command.kind
        else {
            panic!("the fixture queues session creations");
        };
        fixture.sent(ids[0], SendOutcome::ReplyLost { head: Seq(1) });
        fixture.report(1, batch(1, vec![created(session_id, Some(ids[0]))]));
        assert_eq!(
            fixture.entry(ids[0]).status,
            OutboxStatus::Done(CommandResult::Accepted { seq: Seq(1) })
        );
        assert_eq!(fixture.orders(), [STORED, fixture.send(ids[1])]);
    }

    #[test]
    fn reports_of_an_older_connection_are_dropped() {
        let (mut fixture, ids) = Fixture::open(1);
        fixture.report(2, LinkReport::Opening);
        fixture.orders();

        fixture.report(1, batch(1, vec![created(SessionId::new(), None)]));
        fixture.sent(ids[0], SendOutcome::Undeliverable);
        fixture.report(1, LinkReport::Hello(hello(Seq::ZERO)));
        fixture.inbox.take(SyncReport::LinkStopped { number: 1 });
        assert_eq!(fixture.orders(), []);
        assert_eq!(fixture.seam.cursor().unwrap(), Seq::ZERO);
        assert_eq!(fixture.entry(ids[0]).status, OutboxStatus::Sending);

        // The newer one goes on, and sends the command again.
        fixture.report(2, LinkReport::Hello(hello(Seq::ZERO)));
        let send = fixture.send(ids[0]);
        assert_eq!(fixture.numbered_orders(), [(2, START), (2, send)]);
    }

    #[test]
    fn nothing_is_handed_over_while_no_connection_is_open() {
        let mut fixture = Fixture::new();
        let id = fixture.queue();
        fixture.inbox.serve(OwnerRequest::OutboxChanged);
        fixture.report(1, LinkReport::Shown(PairedLink::Connecting));
        fixture.report(1, LinkReport::Opening);
        fixture.inbox.serve(OwnerRequest::OutboxChanged);
        assert_eq!(fixture.orders(), [LinkOrder::Greet { since: None }]);

        let ends = [
            SyncReport::Link {
                connection: fixture.connection(1),
                report: LinkReport::Shown(PairedLink::Rejected(LinkRejection::Revoked)),
            },
            SyncReport::LinkStopped { number: 3 },
        ];
        for (number, end) in [1, 2].into_iter().zip(ends) {
            fixture.report(number, LinkReport::Hello(hello(Seq::ZERO)));
            assert_eq!(fixture.orders(), [START, fixture.send(id)]);
            fixture.inbox.take(end);
            fixture.report(
                number,
                LinkReport::Sent {
                    id,
                    outcome: SendOutcome::Unsent,
                },
            );
            fixture.inbox.serve(OwnerRequest::OutboxChanged);
            assert_eq!(fixture.orders(), []);
        }
    }

    #[test]
    fn the_links_state_is_shown_and_online_keeps_the_connection_open() {
        let (mut fixture, _) = Fixture::open(0);
        let id = fixture.queue();
        fixture.orders();
        fixture.report(1, LinkReport::Shown(PairedLink::Online { latency_ms: 7 }));
        assert_eq!(
            fixture.seam.core.link_facts().link,
            Link::Online { latency_ms: 7 }
        );
        fixture.inbox.serve(OwnerRequest::OutboxChanged);
        assert_eq!(fixture.orders(), [fixture.send(id)]);
    }

    #[test]
    fn a_connection_to_the_old_server_cannot_write_after_pairing_elsewhere() {
        let (mut fixture, _) = Fixture::open(0);
        let old = fixture.connection(1);
        pair(&fixture.seam, "ANOTHER CA");
        fixture.orders();
        fixture.inbox.take(SyncReport::Link {
            connection: old,
            report: batch(1, vec![created(SessionId::new(), None)]),
        });
        let message = CoreError::Superseded.to_string();
        assert_eq!(fixture.orders(), [LinkOrder::Failed { message }]);
        assert_eq!(fixture.seam.cursor().unwrap(), Seq::ZERO);
    }

    #[test]
    fn a_batch_that_leaves_a_gap_ends_the_connection() {
        let (mut fixture, _) = Fixture::open(0);
        fixture.orders();
        fixture.report(1, batch(5, vec![created(SessionId::new(), None)]));
        let orders = fixture.orders();
        assert!(
            matches!(orders.as_slice(), [LinkOrder::Failed { .. }]),
            "{orders:?}"
        );
    }

    #[test]
    fn an_unknown_device_is_asked_about_once_per_connection() {
        let (mut fixture, _) = Fixture::open(0);
        fixture.orders();
        let session = SessionId::new();
        let by = DeviceId::new();
        let renamed = |name: &str| {
            let name = Some(name.into());
            event(session, None, EventKind::SessionRenamed { name, by })
        };
        fixture.report(1, batch(1, vec![created(session, None), renamed("a")]));
        assert_eq!(fixture.orders(), [LinkOrder::Stored { ask_devices: true }]);
        fixture.report(1, batch(3, vec![renamed("b")]));
        assert_eq!(fixture.orders(), [STORED], "the server does not list it");

        // Named by the `hello` it asked for: a later connection need not ask.
        let devices = vec![DeviceInfo {
            id: by,
            name: "phone".into(),
        }];
        fixture.report(
            1,
            LinkReport::Devices(HelloResponse {
                devices: devices.clone(),
                ..hello(Seq(3))
            }),
        );
        fixture.report(
            2,
            LinkReport::Hello(HelloResponse {
                devices,
                ..hello(Seq(3))
            }),
        );
        fixture.orders();
        fixture.report(2, batch(4, vec![renamed("c")]));
        assert_eq!(fixture.orders(), [STORED]);
    }

    fn blob_of(content: &[u8]) -> BlobRef {
        BlobRef {
            id: BlobId::new(),
            size: content.len() as u64,
            sha256: ContentHash::of(content),
        }
    }

    /// A new session whose one tool result is `blob`.
    fn session_with(session: SessionId, blob: &BlobRef) -> Vec<Event> {
        let output = EventKind::ToolResult(ToolResult {
            call: None,
            is_error: false,
            status: None,
            preview: "log".into(),
            lines: 1,
            output: Some(Full::Blob(blob.clone())),
        });
        vec![created(session, None), event(session, None, output)]
    }

    #[test]
    fn a_stored_batch_tells_the_blob_queue_before_the_link() {
        let (mut fixture, _) = Fixture::open(0);
        fixture.orders();
        let blob = blob_of(b"abc");
        fixture.report(1, batch(1, session_with(SessionId::new(), &blob)));
        assert_eq!(
            fixture.requests.try_iter().collect::<Vec<_>>(),
            [
                Request::BlobsRegistered {
                    ids: vec![blob.id],
                    crops: Vec::new(),
                },
                Request::Link {
                    connection: fixture.connection(1),
                    order: STORED,
                },
            ]
        );
    }

    impl Fixture {
        /// The epoch of the server the device is paired with.
        fn replica(&self) -> u64 {
            self.connection(1).replica
        }

        fn store(&self, from: u64, events: Vec<Event>) {
            let from = Seq(from);
            self.seam
                .apply_events(&EventBatch { from, events })
                .unwrap();
        }

        /// The one answer to `ask`, made for the downloads of `replica`.
        fn asked(&mut self, replica: u64, ask: BlobAsk) -> BlobAnswer {
            const NUMBER: u64 = 7;
            self.requests.try_iter().for_each(drop);
            self.inbox.take(SyncReport::Blob {
                replica,
                number: NUMBER,
                ask,
            });
            let mut answers: Vec<_> = self
                .requests
                .try_iter()
                .filter_map(|request| match request {
                    Request::Blob { number, answer } => Some((number, answer)),
                    _ => None,
                })
                .collect();
            assert_eq!(answers.len(), 1, "{answers:?}");
            let (number, answer) = answers.remove(0);
            assert_eq!(number, NUMBER);
            answer
        }

        /// What the ask for a blob the replica has is answered with.
        fn opened(&mut self, replica: u64, ask: BlobAsk) -> OpenedBlob {
            match self.asked(replica, ask) {
                BlobAnswer::Opened(Ok(Some(opened))) => opened,
                other => panic!("expected the blob, got {other:?}"),
            }
        }

        fn blob_status(&self, id: BlobId) -> BlobStatus {
            self.seam.blob(id).unwrap().unwrap().status
        }

        /// Answers every workdir read the core asked for, a file's with
        /// `content`.
        fn answer_workdir(&self, content: &FileBody) {
            while let Ok(request) = self.requests.try_recv() {
                let Request::Workdir { req, ask } = request else {
                    continue;
                };
                let answer = match ask {
                    WorkdirAsk::Changes { .. } => WorkdirAnswer::Changes(ChangesResult::NotGit),
                    _ => WorkdirAnswer::File(FileResult::File {
                        at: chrono::Utc::now(),
                        path: "a.txt".into(),
                        size: 3,
                        content: content.clone(),
                    }),
                };
                self.seam.workdir_answered(req, ask, Ok(answer)).unwrap();
            }
        }
    }

    const NOTHING_KNOWN: BlobFacts = BlobFacts {
        crop: None,
        fated: false,
    };

    fn downloading() -> BlobStatus {
        BlobStatus::Downloading {
            got: 1,
            path: "/x.part".into(),
        }
    }

    #[test]
    fn a_download_reads_and_writes_the_replica_by_asking() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let replica = f.replica();
        let blob = blob_of(b"abc");
        f.store(1, session_with(SessionId::new(), &blob));

        let facts = f.asked(replica, BlobAsk::Facts(blob.id));
        assert_eq!(facts, BlobAnswer::Facts(Ok(NOTHING_KNOWN)));
        let unknown = f.asked(replica, BlobAsk::Open(BlobId::new()));
        assert_eq!(unknown, BlobAnswer::Opened(Ok(None)));
        let opened = f.opened(replica, BlobAsk::Open(blob.id));
        assert_eq!(Some(opened.record), f.seam.blob(blob.id).unwrap());
        assert_eq!(opened.source, None);

        for status in [
            downloading(),
            BlobStatus::Failed {
                reason: "gone".into(),
            },
            BlobStatus::Available { path: "/x".into() },
        ] {
            let write = BlobAsk::Write {
                id: blob.id,
                lease: opened.lease,
                status: status.clone(),
            };
            assert_eq!(f.asked(replica, write), BlobAnswer::Written(Ok(())));
            assert_eq!(f.blob_status(blob.id), status);
        }
    }

    /// A head redraws a download's count less often than anything else, so
    /// only a write that moves nothing else is counted as progress.
    #[test]
    fn only_a_running_downloads_next_count_is_progress_alone() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let replica = f.replica();
        let blob = blob_of(b"abc");
        f.store(1, session_with(SessionId::new(), &blob));
        let lease = f.opened(replica, BlobAsk::Open(blob.id)).lease;
        let write = |f: &mut Fixture, status: BlobStatus| {
            let before = f.seam.core.change_count();
            let ask = BlobAsk::Write {
                id: blob.id,
                lease,
                status,
            };
            assert_eq!(f.asked(replica, ask), BlobAnswer::Written(Ok(())));
            f.seam.core.change_count().since(before)
        };
        let downloading = |got| BlobStatus::Downloading {
            got,
            path: "/x.part".into(),
        };

        assert_eq!(write(f, downloading(1)), ChangedSince::More, "it starts");
        assert_eq!(write(f, downloading(2)), ChangedSince::OnlyProgress);
        assert_eq!(write(f, downloading(3)), ChangedSince::OnlyProgress);
        let failed = BlobStatus::Failed {
            reason: "gone".into(),
        };
        assert_eq!(write(f, failed), ChangedSince::More);
        assert_eq!(write(f, downloading(1)), ChangedSince::More, "again");
        let available = BlobStatus::Available { path: "/x".into() };
        assert_eq!(write(f, available), ChangedSince::More);

        // A stop goes through the queue, not a write.
        let before = f.seam.core.change_count();
        f.seam.blob_status(blob.id, downloading(1)).unwrap();
        f.inbox
            .take(SyncReport::BlobQueue(BlobQueueChange::Stopped(blob.id)));
        assert_eq!(f.seam.core.change_count().since(before), ChangedSince::More);
    }

    /// A batch of another session's `kind`, over two sessions the first of
    /// which is asked about: whether it was touched.
    fn touched_by_anothers(kind: impl FnOnce(&BlobRef) -> EventKind) -> bool {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let (one, other, blob) = (SessionId::new(), SessionId::new(), blob_of(b"abc"));
        f.store(1, vec![created(one, None)]);
        f.store(2, session_with(other, &blob));
        let before = f.seam.core.change_count();
        f.store(4, vec![event(other, None, kind(&blob))]);
        assert!(f.seam.core.session_touched_since(other, before));
        assert_eq!(f.seam.core.change_count().since(before), ChangedSince::More);
        f.seam.core.session_touched_since(one, before)
    }

    fn message() -> EventKind {
        EventKind::AgentMessage {
            parent: None,
            text: "I run the tests.".into(),
            full: None,
        }
    }

    #[test]
    fn a_batch_touches_another_session_only_with_what_that_shows_too() {
        let by = DeviceId::new();
        assert!(!touched_by_anothers(|_| message()));
        assert!(!touched_by_anothers(|_| EventKind::SessionStopped));
        assert!(
            !touched_by_anothers(|_| EventKind::SessionRenamed { name: None, by }),
            "it is called what it was"
        );

        let name = Some("another".into());
        assert!(touched_by_anothers(|_| EventKind::SessionRenamed {
            name,
            by
        }));
        let models = Vec::new();
        assert!(touched_by_anothers(|_| EventKind::ModelsOffered { models }));
        assert!(touched_by_anothers(|_| EventKind::SafetyRuleSet {
            words: vec!["ls".into()],
            on: true,
            by,
        }));
        assert!(touched_by_anothers(|_| EventKind::ShellRequested {
            command: "ls".into(),
            when: skywave_proto::RunWhen::Always,
            by,
        }));
        assert!(touched_by_anothers(|_| EventKind::SessionDeleted { by }));
        assert!(touched_by_anothers(|blob| EventKind::BlobDeleted {
            blob: blob.id,
            holds: BlobUse::ToolOutput,
            by,
        }));
    }

    /// Accepted, a command shows as on its way until the cursor passes its
    /// seq: that moves its session, or any when it is of no one session.
    #[test]
    fn a_batch_touches_the_sessions_of_the_commands_it_passes() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let [one, other, third] = [(); 3].map(|()| SessionId::new());
        f.store(1, [one, other, third].map(|id| created(id, None)).into());
        let accepted = |f: &mut Fixture, action: Action, seq: u64| {
            f.seam.core.dispatch(action).unwrap();
            let id = f.outbox().last().unwrap().command.id;
            let accepted = CommandResult::Accepted { seq: Seq(seq) };
            f.seam.command_result(id, &accepted).unwrap();
        };
        let stop = Action::StopSession { session_id: one };
        accepted(f, stop, 5);

        let before = f.seam.core.change_count();
        f.store(4, vec![event(other, None, message())]);
        assert!(!f.seam.core.session_touched_since(one, before), "not yet");
        f.store(5, vec![event(other, None, message())]);
        assert!(f.seam.core.session_touched_since(one, before));
        assert!(!f.seam.core.session_touched_since(third, before));

        let create = Action::CreateSession {
            session_id: SessionId::new(),
            workdir: "/srv/a".into(),
            conversation: None,
            worktree: None,
        };
        accepted(f, create, 6);
        let before = f.seam.core.change_count();
        f.store(6, vec![event(other, None, message())]);
        assert!(f.seam.core.session_touched_since(third, before));
    }

    #[test]
    fn a_write_that_does_not_say_whose_views_it_moves_touches_every_session() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let session = SessionId::new();
        f.store(1, vec![created(session, None)]);
        let before = f.seam.core.change_count();
        f.queue();
        assert!(f.seam.core.session_touched_since(session, before));

        // A refused batch may have resynced the model.
        let before = f.seam.core.change_count();
        let gap = EventBatch {
            from: Seq(9),
            events: vec![event(SessionId::new(), None, message())],
        };
        f.seam.apply_events(&gap).unwrap_err();
        assert!(f.seam.core.session_touched_since(session, before));
    }

    #[test]
    fn a_local_crop_is_opened_with_its_source_and_ends_with_the_old_blob_gone() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let replica = f.replica();
        let (session, from, into) = (SessionId::new(), blob_of(b"a\nb\n"), blob_of(b"b\n"));
        f.store(1, session_with(session, &from));
        let path = std::path::PathBuf::from("/x");
        let available = BlobStatus::Available { path: path.clone() };
        f.seam.blob_status(from.id, available).unwrap();
        let kept = vec![LineSpan { first: 1, count: 1 }];
        let cropped = EventKind::BlobCropped {
            blob: from.id,
            holds: BlobUse::ToolOutput,
            into: into.clone(),
            kept: kept.clone(),
            lines: 2,
            by: DeviceId::new(),
        };
        f.store(3, vec![event(session, Some(CommandId::new()), cropped)]);

        let crop = PendingCrop {
            into: into.id,
            from: from.id,
        };
        let facts = BlobFacts {
            crop: Some(crop),
            fated: false,
        };
        let answer = f.asked(replica, BlobAsk::Facts(into.id));
        assert_eq!(answer, BlobAnswer::Facts(Ok(facts)));
        let opened = f.opened(replica, BlobAsk::OpenCrop(crop));
        assert_eq!(opened.record.id, into.id);
        assert_eq!(opened.source, Some(CropSource { path, kept }));

        let ended = f.asked(replica, BlobAsk::CropEnded(crop));
        assert_eq!(ended, BlobAnswer::Facts(Ok(NOTHING_KNOWN)));
        assert_eq!(f.seam.blob(from.id).unwrap(), None);
        let fated = BlobFacts {
            crop: None,
            fated: true,
        };
        let answer = f.asked(replica, BlobAsk::Facts(from.id));
        assert_eq!(answer, BlobAnswer::Facts(Ok(fated)));
    }

    /// Workdir blob ids recur: a row with the id is no proof that the
    /// download is for it.
    #[test]
    fn a_write_for_a_blob_purged_and_registered_again_is_refused() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let replica = f.replica();
        let session_id = SessionId::new();
        f.store(1, vec![created(session_id, None)]);
        let blob = blob_of(b"abc");
        let named = FileBody::Blob(blob.clone());
        let mut core = f.seam.core.clone();
        core.dispatch(Action::OpenWorkdir { session_id }).unwrap();
        let path = "a.txt".into();
        core.dispatch(Action::ShowWorkdir(WorkdirPane::File { path }))
            .unwrap();
        f.answer_workdir(&named);

        let write = BlobAsk::Write {
            id: blob.id,
            lease: f.opened(replica, BlobAsk::Open(blob.id)).lease,
            status: downloading(),
        };
        let gone = BlobAnswer::Written(Err(BlobRefusal::Gone));
        core.dispatch(Action::RefreshWorkdir).unwrap();
        f.answer_workdir(&FileBody::Binary);
        assert_eq!(f.seam.blob(blob.id).unwrap(), None);
        assert_eq!(f.asked(replica, write.clone()), gone);

        core.dispatch(Action::RefreshWorkdir).unwrap();
        f.answer_workdir(&named);
        assert_eq!(f.asked(replica, write), gone);
        assert_eq!(f.blob_status(blob.id), BlobStatus::NotDownloaded);
    }

    #[test]
    fn a_download_from_the_old_server_cannot_write_after_pairing_elsewhere() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let old = f.replica();
        pair(&f.seam, "ANOTHER CA");
        let new = f.replica();
        let blob = blob_of(b"abc");
        f.store(1, session_with(SessionId::new(), &blob));

        // Even with the lease the blob has now.
        let write = BlobAsk::Write {
            id: blob.id,
            lease: f.opened(new, BlobAsk::Open(blob.id)).lease,
            status: downloading(),
        };
        let gone = BlobAnswer::Written(Err(BlobRefusal::Gone));
        assert_eq!(f.asked(old, write.clone()), gone);
        assert_eq!(f.blob_status(blob.id), BlobStatus::NotDownloaded);
        assert_eq!(f.asked(new, write), BlobAnswer::Written(Ok(())));
        assert_eq!(f.blob_status(blob.id), downloading());
    }

    /// Only SQLite's full disk is one, not its other faults.
    #[test]
    fn a_refusal_says_what_the_download_must_know() {
        let id = BlobId::new();
        let sqlite = |code| {
            let error = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
            refusal(id, &StoreError::from(error).into())
        };
        assert_eq!(sqlite(rusqlite::ffi::SQLITE_FULL), BlobRefusal::DiskFull);
        let busy = sqlite(rusqlite::ffi::SQLITE_BUSY);
        assert!(matches!(busy, BlobRefusal::Failed(_)), "{busy:?}");
        let unknown = StoreError::UnknownBlob(id).into();
        assert_eq!(refusal(id, &unknown), BlobRefusal::Gone);
        assert_eq!(refusal(id, &CoreError::Superseded), BlobRefusal::Gone);
    }

    #[test]
    fn what_the_download_queue_did_is_stored_and_shown() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let blob = blob_of(b"abc");
        f.store(1, session_with(SessionId::new(), &blob));
        f.seam.blob_status(blob.id, downloading()).unwrap();
        let stopped = BlobQueueChange::Stopped(blob.id);
        f.inbox.take(SyncReport::BlobQueue(stopped));
        let kept = BlobStatus::Stopped {
            got: 1,
            path: "/x.part".into(),
        };
        assert_eq!(f.blob_status(blob.id), kept);

        let mut core = f.seam.core.clone();
        core.dispatch(Action::Navigate(Route::Settings)).unwrap();
        for full in [true, false] {
            let change = BlobQueueChange::DiskFull(full);
            f.inbox.take(SyncReport::BlobQueue(change));
            let Screen::Settings(view) = core.screen() else {
                panic!("expected the settings");
            };
            assert_eq!(view.blobs_disk_full, full);
        }
    }

    #[test]
    fn the_drafts_images_are_answered() {
        let mut fixture = Fixture::new();
        fixture.report(1, LinkReport::DraftImages);
        assert_eq!(fixture.orders(), [LinkOrder::DraftImages(Vec::new())]);
    }

    /// Dispatches `actions`, the last of which makes the page ask what
    /// `asked` picks out: that request's id.
    fn ask(
        fixture: &mut Fixture,
        actions: impl IntoIterator<Item = Action>,
        asked: impl Fn(&Request) -> Option<u64>,
    ) -> u64 {
        for action in actions {
            fixture.seam.core.dispatch(action).unwrap();
        }
        let requests: Vec<Request> = fixture.requests.try_iter().collect();
        requests.iter().filter_map(asked).next_back().unwrap()
    }

    /// `answer` changes nothing as the answer to an older request than
    /// `req`, and is shown as the answer to `req`.
    fn taken_only_for(fixture: &mut Fixture, req: u64, answer: &PageAnswer) {
        let waiting = fixture.seam.core.screen();
        for (req, dropped) in [(req - 1, true), (req, false)] {
            fixture.inbox.take(SyncReport::Answer {
                req,
                answer: answer.clone(),
            });
            let unchanged = fixture.seam.core.screen() == waiting;
            assert_eq!(unchanged, dropped, "request {req}: {answer:?}");
        }
    }

    macro_rules! asks {
        ($request:ident) => {
            |request: &Request| match request {
                Request::$request { req, .. } => Some(*req),
                _ => None,
            }
        };
    }

    #[test]
    fn this_devices_report_is_read_a_step_at_a_time_for_the_latest_ask() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        let session = SessionId::new();
        let events = vec![created(session, None)];
        let from = Seq(1);
        f.seam.apply_events(&EventBatch { from, events }).unwrap();
        let asked_device = |f: &mut Fixture, action| {
            f.seam.core.dispatch(action).unwrap();
            let asked: Vec<OwnerRequest> = f.owner.try_iter().collect();
            match asked[..] {
                [OwnerRequest::DeviceStorage { req }] => req,
                ref other => panic!("expected a device storage request, got {other:?}"),
            }
        };
        let stale = asked_device(f, Action::Navigate(Route::Storage));
        let req = asked_device(f, Action::RefreshStorage);
        let waiting = f.seam.core.screen();

        f.inbox.serve(OwnerRequest::DeviceStorage { req: stale });
        assert_eq!(f.owner.try_iter().count(), 0, "a stale step reads nothing");
        assert_eq!(f.seam.core.screen(), waiting);

        let mut steps = 0;
        loop {
            f.inbox.serve(OwnerRequest::DeviceStorage { req });
            let next: Vec<OwnerRequest> = f.owner.try_iter().collect();
            match &next[..] {
                [OwnerRequest::DeviceStorage { req: again }] if *again == req => steps += 1,
                [] => break,
                other => panic!("expected the next step, got {other:?}"),
            }
            assert_eq!(f.seam.core.screen(), waiting, "nothing shows halfway");
        }
        assert_eq!(steps, 2, "the totals, then the one page of events");
        assert_ne!(f.seam.core.screen(), waiting, "the report shows");
    }

    #[test]
    fn a_page_takes_only_the_answer_it_waits_for() {
        const DOWN: TransportError = TransportError::BadStatus(503);
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        f.seam.set_link(PairedLink::Online { latency_ms: 5 });
        let session = SessionId::new();
        let events = vec![created(session, None)];
        let from = Seq(1);
        f.seam.apply_events(&EventBatch { from, events }).unwrap();

        let input = "/srv/".into();
        let req = ask(f, [Action::CompleteWorkdir { input }], asks!(ListDirs));
        taken_only_for(f, req, &PageAnswer::Dirs(Err(DOWN)));

        let req = ask(f, [Action::ListConversations], asks!(ListConversations));
        taken_only_for(f, req, &PageAnswer::Conversations(Err(DOWN)));

        let storage = || [Action::Navigate(Route::Storage)];
        let req = ask(f, storage(), asks!(Storage));
        taken_only_for(f, req, &PageAnswer::Storage(Err(DOWN)));

        let req = ask(f, [Action::ReclaimServerSpace], asks!(ReclaimStorage));
        taken_only_for(f, req, &PageAnswer::StorageReclaimed(Err(DOWN)));

        let limits = [Action::Navigate(Route::UsageLimits)];
        let req = ask(f, limits, asks!(UsageLimits));
        taken_only_for(f, req, &PageAnswer::UsageLimits(Err(DOWN)));

        let login = [Action::Navigate(Route::Settings), Action::StartAgentLogin];
        let req = ask(f, login, asks!(LoginStart));
        let open = LoginStartResult::Open {
            flow: LoginFlowId::random(),
            url: "https://login.example".into(),
        };
        taken_only_for(f, req, &PageAnswer::LoginStarted(Ok(open)));

        let code = crate::LoginCode::new("code#state");
        let req = ask(f, [Action::FinishAgentLogin { code }], asks!(LoginFinish));
        taken_only_for(f, req, &PageAnswer::LoginFinished(Err(DOWN)));

        let session_id = session;
        let req = ask(f, [Action::OpenWorkdir { session_id }], asks!(Workdir));
        let answer = PageAnswer::Workdir {
            ask: WorkdirAsk::Changes { session },
            result: Err(DOWN),
        };
        taken_only_for(f, req, &answer);
    }

    /// The answer that is kept goes to disk too, a stale one doesn't.
    #[test]
    fn only_the_awaited_usage_limits_are_stored() {
        let mut fixture = Fixture::new();
        let f = &mut fixture;
        f.seam.set_link(PairedLink::Online { latency_ms: 5 });
        let stored = |f: &Fixture| {
            let state = lock(&f.seam.core.shared.state);
            state.store.usage_limits().unwrap()
        };
        let limits = [Action::Navigate(Route::UsageLimits)];
        let req = ask(f, limits, asks!(UsageLimits));
        let read = UsageLimitsResult::Read {
            at: chrono::Utc::now(),
            limits: Vec::new(),
        };
        let answer = PageAnswer::UsageLimits(Ok(read.clone()));
        for (req, kept) in [(req - 1, None), (req, Some(read))] {
            let answer = answer.clone();
            f.inbox.take(SyncReport::Answer { req, answer });
            assert_eq!(stored(f), kept);
        }
    }
}

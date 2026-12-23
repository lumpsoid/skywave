//! What the sync engine and the replica's owner say to each other: the
//! engine never touches the replica, and its owner
//! ([`SyncInbox`](crate::sync_inbox::SyncInbox)) never touches the network.
//!
//! A connection asks and is answered: `Opening` by `Greet`; `Hello` by
//! `HistoryLost` or `Start`; `Batch` by `Stored`; `DraftImages` by the
//! hashes. Every command handed over with `Send` gets exactly one `Sent`,
//! unless the connection ends first. `Failed` answers whatever the replica
//! could not take, and ends the connection.
//!
//! What a page asked for ([`PageAnswer`]) and a pairing belong to no
//! connection and get no order back.

use std::fmt;
use std::sync::Arc;

use skywave_proto::{
    Command, CommandResult, ContentHash, ConversationsResult, DirsResult, EventBatch,
    HelloResponse, LoginFinishResult, LoginStartResult, RunId, SessionId, StorageReport,
    TranscribeResult, UsageLimitsResult, WorktreeList,
};

use crate::model::{AttachmentRefusal, OutboxFile};
use crate::pairing::{PairError, Paired};
use crate::transport::TransportError;
use crate::view::{CommandId, DeviceStorage, PairedLink, Seq};
use crate::workdir::{PushOutcome, WorkdirAnswer, WorkdirAsk};

/// One connection attempt of the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionId {
    /// The server epoch the link was started for ([`LinkServer::replica`]):
    /// what it brings is only written to that server's replica.
    ///
    /// [`LinkServer::replica`]: crate::LinkServer::replica
    pub replica: u64,
    /// Counts up over every attempt of the engine, so a newer connection has
    /// a higher number.
    pub number: u64,
}

/// What the engine tells the replica's owner.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncReport {
    Link {
        connection: ConnectionId,
        report: LinkReport,
    },
    /// The engine stopped the link (suspended, or about to start another).
    /// `number` is a fresh one, so a report the stopped link still sent is
    /// older and dropped.
    LinkStopped { number: u64 },
    /// The user queued a command or took one back.
    OutboxChanged,
    /// What came of the core's request `req`, for the page that asked. It
    /// belongs to no connection, and is dropped unless the page still waits
    /// for `req`.
    Answer { req: u64, answer: PageAnswer },
    /// What came of a [`Request::Pair`](crate::Request::Pair).
    Pairing(Result<Paired, PairError>),
    /// The user wants the free pages of this device's database back on its
    /// disk ([`Request::ReclaimDeviceStorage`]). The owner runs the `VACUUM`,
    /// then asks for the storage report `req` waits on
    /// ([`Request::DeviceStorage`]).
    ///
    /// [`Request::ReclaimDeviceStorage`]: crate::Request::ReclaimDeviceStorage
    /// [`Request::DeviceStorage`]: crate::Request::DeviceStorage
    ReclaimDeviceSpace { req: u64 },
}

/// What the engine read for a page, or why it could not. A failure to read
/// this device's own disk is text.
#[derive(Debug, Clone, PartialEq)]
pub enum PageAnswer {
    /// To [`Request::ListDirs`](crate::Request::ListDirs).
    Dirs(Result<DirsResult, TransportError>),
    /// To [`Request::ListConversations`](crate::Request::ListConversations).
    Conversations(Result<ConversationsResult, TransportError>),
    /// To [`Request::Storage`](crate::Request::Storage).
    Storage(Result<StorageReport, TransportError>),
    /// To [`Request::ReclaimStorage`](crate::Request::ReclaimStorage).
    StorageReclaimed(Result<StorageReport, TransportError>),
    /// To [`Request::DeviceStorage`](crate::Request::DeviceStorage).
    DeviceStorage(Result<DeviceStorage, String>),
    /// To [`Request::Worktrees`](crate::Request::Worktrees).
    Worktrees(Result<WorktreeList, TransportError>),
    /// To [`Request::UsageLimits`](crate::Request::UsageLimits).
    UsageLimits(Result<UsageLimitsResult, TransportError>),
    /// To [`Request::LoginStart`](crate::Request::LoginStart).
    LoginStarted(Result<LoginStartResult, TransportError>),
    /// To [`Request::LoginFinish`](crate::Request::LoginFinish).
    LoginFinished(Result<LoginFinishResult, TransportError>),
    /// To [`Request::Workdir`](crate::Request::Workdir), which asked `ask`.
    Workdir {
        ask: WorkdirAsk,
        result: Result<WorkdirAnswer, TransportError>,
    },
    /// To [`Request::PushWorkdirFile`](crate::Request::PushWorkdirFile), for
    /// the push to `path` of `session`.
    Pushed {
        session: SessionId,
        path: String,
        result: Result<PushOutcome, TransportError>,
    },
    /// To [`Request::Transcribe`](crate::Request::Transcribe).
    Transcribed(Result<TranscribeResult, TransportError>),
    /// To [`Request::CountLines`](crate::Request::CountLines).
    Lines(Result<u64, String>),
}

/// Where the engine's reports go: to the replica's owner, in the order they
/// were sent.
#[derive(Clone)]
pub(crate) struct SyncReports(Arc<dyn Fn(SyncReport) + Send + Sync>);

impl SyncReports {
    /// `deliver` must not wait for the owner: the engine calls it from its
    /// tasks.
    pub(crate) fn new(deliver: impl Fn(SyncReport) + Send + Sync + 'static) -> SyncReports {
        SyncReports(Arc::new(deliver))
    }

    pub(crate) fn send(&self, report: SyncReport) {
        (self.0)(report);
    }
}

impl fmt::Debug for SyncReports {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SyncReports")
    }
}

/// What one connection of the link brings or asks.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkReport {
    /// The link's state changed.
    Shown(PairedLink),
    /// About to say `hello`: which run to ask about?
    Opening,
    /// The server answered `hello`: does its log go on from the replica's?
    Hello(HelloResponse),
    /// Events pulled from the log.
    Batch(EventBatch),
    /// The answer to one more `hello`, asked for its devices.
    Devices(HelloResponse),
    /// Which images do the drafts hold?
    DraftImages,
    /// The engine is done with a command it was handed.
    Sent { id: CommandId, outcome: SendOutcome },
}

/// What became of a command handed to the engine.
#[derive(Debug, Clone, PartialEq)]
pub enum SendOutcome {
    Answered(CommandResult),
    /// Never posted: an image or file of it could not be staged.
    AttachmentRefused(AttachmentRefusal),
    /// Never posted: the workdir holds other content, with the hash
    /// `existing`, at the name of the file at `position`.
    FileExists {
        position: usize,
        existing: ContentHash,
    },
    /// The server refused the request for good.
    Undeliverable,
    /// The server may have taken it. `head` is its log head read after the
    /// reply that told nothing.
    ReplyLost {
        head: Seq,
    },
    /// To be sent again, its backoff over, or not at all, as it was taken
    /// back: the outbox tells which.
    Unsent,
}

/// What the replica's owner answers a connection of the link, or asks of it.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkOrder {
    /// Say `hello`, asking about the run `since`.
    Greet { since: Option<RunId> },
    /// The server's log lost events the replica has seen, up to `seen`.
    HistoryLost { seen: Seq },
    /// The connection is open: pull from `after`.
    Start { after: Seq },
    /// The batch is stored. `ask_devices`: it names devices the replica has
    /// no name for, so say `hello` once more.
    Stored { ask_devices: bool },
    /// The images the drafts hold, each once.
    DraftImages(Vec<ContentHash>),
    /// Send this command, claimed on disk, once its `files` are written.
    Send {
        command: Box<Command>,
        files: Vec<OutboxFile>,
    },
    /// The command is no longer pending: stop sending it, unless its request
    /// is out already, and report it `Sent` either way.
    TakeBack(CommandId),
    /// The replica could not be read or written: end the connection.
    Failed { message: String },
}

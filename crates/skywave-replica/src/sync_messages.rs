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
//!
//! Nor do blob downloads: the downloader numbers each [`BlobAsk`], and the
//! owner answers every one with a [`Request::Blob`](crate::Request::Blob) of
//! that number, in the order they were sent.

use std::sync::Arc;

use skywave_proto::{
    Command, CommandResult, ContentHash, ConversationsResult, DirsResult, EventBatch,
    HelloResponse, LoginFinishResult, LoginStartResult, RunId, SessionId, StorageReport,
    TranscribeResult, UsageLimitsResult, WorktreeList,
};

use crate::attachment::Attached;
use crate::engine::downloads::{BlobFacts, BlobQueueChange};
use crate::lines::LineIndex;
use crate::model::{
    AttachmentRefusal, BlobLease, BlobRecord, BlobRefusal, BlobStatus, CropSource, OutboxFile,
    PendingCrop,
};
use crate::pairing::{PairError, Paired};
use crate::transport::TransportError;
use crate::view::{BlobId, CommandId, PairedLink, Seq};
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
    /// disk ([`Request::ReclaimDeviceStorage`]). The owner gives a few back,
    /// then asks for the next step, or after the last one for the storage
    /// report `req` waits on ([`Request::DeviceStorage`]).
    ///
    /// [`Request::ReclaimDeviceStorage`]: crate::Request::ReclaimDeviceStorage
    /// [`Request::DeviceStorage`]: crate::Request::DeviceStorage
    ReclaimDeviceSpace { req: u64 },
    /// The storage report `req` waits on wants its next step
    /// ([`Request::DeviceStorage`]): the owner reads a few more of this
    /// device's events, then asks for the step after, or shows the report.
    ///
    /// [`Request::DeviceStorage`]: crate::Request::DeviceStorage
    ReadDeviceStorage { req: u64 },
    /// The blob downloader asks for `ask`, on behalf of a server's downloads:
    /// `replica` is that server's epoch ([`LinkServer::replica`]), whose
    /// replica alone is written. Answered with [`Request::Blob`] `number`.
    ///
    /// [`LinkServer::replica`]: crate::LinkServer::replica
    /// [`Request::Blob`]: crate::Request::Blob
    Blob {
        replica: u64,
        number: u64,
        ask: BlobAsk,
    },
    /// The queue of blob downloads changed in a way the replica or its views
    /// must hear of. Not answered.
    BlobQueue(BlobQueueChange),
}

/// What a blob's download asks of the replica.
#[derive(Debug, Clone, PartialEq)]
pub enum BlobAsk {
    /// What is there to do for this blob? Answered with
    /// [`BlobAnswer::Facts`].
    Facts(BlobId),
    /// The record of this blob, to download it. Answered with
    /// [`BlobAnswer::Opened`].
    Open(BlobId),
    /// The record of what this crop makes, and the bytes to make it from.
    /// Answered with [`BlobAnswer::Opened`].
    OpenCrop(PendingCrop),
    /// The download holding `lease` got this far, ended or failed. Answered
    /// with [`BlobAnswer::Written`].
    Write {
        id: BlobId,
        lease: BlobLease,
        status: BlobStatus,
    },
    /// This crop was made here, or can't be: the blob it was made from may
    /// go. Answered with the [`BlobAnswer::Facts`] of what it makes.
    CropEnded(PendingCrop),
}

/// What the replica's owner answers a [`BlobAsk`].
#[derive(Debug, Clone, PartialEq)]
pub enum BlobAnswer {
    Facts(Result<BlobFacts, BlobRefusal>),
    /// `None`: the replica has no such blob.
    Opened(Result<Option<OpenedBlob>, BlobRefusal>),
    Written(Result<(), BlobRefusal>),
}

/// A blob about to be downloaded, or made here.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedBlob {
    pub record: BlobRecord,
    /// What every [`BlobAsk::Write`] of this try carries.
    pub lease: BlobLease,
    /// What to crop it from, asked for with [`BlobAsk::OpenCrop`]; `None` if
    /// the cropped blob is not here.
    pub source: Option<CropSource>,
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
    /// To [`Request::IndexLines`](crate::Request::IndexLines).
    LinesIndexed(Result<Arc<LineIndex>, String>),
    /// To [`Request::ReadLines`](crate::Request::ReadLines): each line's text
    /// ([`LineIndex::texts`]).
    LinesRead(Result<Vec<String>, String>),
    /// To [`Request::PrepareAttachment`](crate::Request::PrepareAttachment).
    AttachmentPrepared(Result<Attached, String>),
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

impl SendOutcome {
    /// Whether the command is over by what the server or the device said of
    /// it, which counts as progress for the link's backoff. One the log is
    /// to settle is not: the pull that settles it is progress of its own.
    pub fn settles(&self) -> bool {
        match self {
            SendOutcome::Answered(_)
            | SendOutcome::AttachmentRefused(_)
            | SendOutcome::FileExists { .. }
            | SendOutcome::Undeliverable => true,
            SendOutcome::ReplyLost { .. } | SendOutcome::Unsent => false,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_command_over_by_what_was_said_of_it_settles() {
        let accepted = CommandResult::Accepted { seq: Seq(4) };
        for outcome in [
            SendOutcome::Answered(accepted),
            SendOutcome::AttachmentRefused(AttachmentRefusal::Missing),
            SendOutcome::FileExists {
                position: 0,
                existing: ContentHash::of(b"other"),
            },
            SendOutcome::Undeliverable,
        ] {
            assert!(outcome.settles(), "{outcome:?}");
        }
        for outcome in [SendOutcome::ReplyLost { head: Seq(9) }, SendOutcome::Unsent] {
            assert!(!outcome.settles(), "{outcome:?}");
        }
    }
}

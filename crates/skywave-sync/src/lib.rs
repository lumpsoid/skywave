//! The sync engine: keeps the replica in step with the server
//! (architecture.md "Client core", D7, D72).
//!
//! It is the edge: it has the runtime, the timers, the files and, through the
//! [`Connector`](skywave_replica::Connector) it is started with, the network.
//! What to do next is decided by the replica's pure rules. It holds no handle to the replica:
//! [`Request`](skywave_replica::Request)s come in,
//! [`SyncReport`](skywave_replica::SyncReport)s go out to the replica's owner,
//! who writes them ([`SyncInbox`](skywave_replica::SyncInbox)).
//!
//! The head that opens the core starts the [`SyncEngine`] from what the core
//! opened with, and suspends, resumes and stops it.

#![cfg_attr(not(test), warn(clippy::disallowed_methods))]

mod downloader;
#[cfg(test)]
mod fakes;
mod jitter;
mod lock;
mod reports;
mod sync;
mod sync_engine;
mod transcription;

pub use jitter::Jitter;
pub use sync::{DEFAULT_WAIT_SECS, EngineConfig, WallClock, default_device_name};
pub use sync_engine::{EngineRequests, InsideRuntime, SyncEngine, engine_requests};

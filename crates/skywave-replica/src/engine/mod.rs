//! The pure rules: functions over plain values, with no storage, no I/O and
//! no clock. They depend on [`model`](crate::model), never the reverse.

pub mod backoff;
pub mod downloads;
pub mod link;
pub mod outbox;
pub mod projection;
pub mod search;
pub mod staging;
pub mod transcription;
pub mod upload;

//! The pure rules: functions over plain values, with no storage, no I/O and
//! no clock. They depend on [`model`](crate::model), never the reverse.

pub(crate) mod backoff;
pub(crate) mod downloads;
pub(crate) mod link;
pub(crate) mod outbox;
pub(crate) mod projection;
pub(crate) mod search;
pub(crate) mod session_commands;
pub(crate) mod staging;
pub(crate) mod touched;
pub(crate) mod transcription;
pub(crate) mod upload;

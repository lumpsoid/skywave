use serde::{Deserialize, Serialize};

/// Why the outbox gave up on a message's image or file before posting it:
/// the server refused the upload, the local file is gone, or the workdir
/// refused a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentRefusal {
    /// The server refused the upload as larger than it takes.
    TooLarge,
    /// The server did not read the upload as an image. Since protocol v36 the
    /// server no longer answers this; kept for outbox entries stored before.
    NotAnImage,
    /// The server's hash of the upload differs from the one asked for.
    HashMismatch,
    /// The local file under the attachments directory is gone or unreadable.
    Missing,
    /// A file of the message is already in the workdir with other content;
    /// its hash is the file's `existing`.
    FileExists,
    /// The workdir refused a file of the message.
    FileNotWritten,
    /// The server was low on disk for a file of the message.
    ServerDiskLow,
}

//! What the session's next message carries besides its text: images and files,
//! those still being prepared, and those that could not be attached.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use skywave_present::format::bytes;
use skywave_present::text::clean_line;
use skywave_proto::limits::{ATTACHMENTS_MAX, ATTACHMENTS_MAX_TOTAL_BYTES};
use skywave_replica::attachment::{AttachSource, Attached};
use skywave_replica::{Action, ContentHash, DraftAttachments, SessionId};

/// The attachments of the message being written; none in shell mode, whose
/// commands carry none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attachments {
    /// In the order they were attached.
    pub images: Vec<DraftImage>,
    /// Likewise.
    pub files: Vec<DraftFile>,
    /// How many are still being prepared.
    pub preparing: usize,
    /// Why what was picked or pasted last was not attached, a sentence each.
    pub refusals: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftImage {
    pub sha256: ContentHash,
    /// Its file on this device, for a thumbnail.
    pub path: PathBuf,
    /// `1.2 MiB`.
    pub size_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftFile {
    /// What it is written as in the workdir.
    pub name: String,
    /// `1.2 MiB`.
    pub size_label: String,
    /// It is written over a file of this name there, as the user agreed.
    pub replaces: bool,
}

/// Why something was not attached. `what` begins the sentence.
#[derive(Debug, thiserror::Error)]
pub(super) enum Refusal {
    #[error("{what} was not attached: {reason}.")]
    NotPrepared { what: String, reason: String },
    #[error(
        "{what} was not attached: a message takes at most {ATTACHMENTS_MAX} images. Remove one, or \
         send this message first."
    )]
    TooMany { what: String },
    #[error(
        "{what} was not attached: the images of a message take at most {} together. Remove one, \
         or send this message first.",
        bytes(ATTACHMENTS_MAX_TOTAL_BYTES)
    )]
    TooLarge { what: String },
    #[error("{what} was not attached: the message has a file of that name. Remove that one first.")]
    SameName { what: String },
    #[error("{what} was not attached: this device could not save it. Attach it again.")]
    NotSaved { what: String },
}

/// One attachment being prepared.
#[derive(Debug)]
pub(super) struct Asked {
    pub(super) session: SessionId,
    /// As a sentence about it begins: `“notes.pdf”`, `The pasted image`.
    pub(super) what: String,
}

/// What is on its way into each session's draft, and what was refused there.
/// Kept over a close: the draft is the session's, not the page's.
#[derive(Debug, Default)]
pub(super) struct Preparations {
    last_req: u64,
    asked: HashMap<u64, Asked>,
    refused: HashMap<SessionId, Vec<String>>,
}

impl Preparations {
    /// Notes that `source` is being prepared for `session`, and returns the
    /// number its answer comes by.
    pub(super) fn ask(&mut self, session: SessionId, source: &AttachSource) -> u64 {
        self.last_req += 1;
        let what = what(source);
        self.asked.insert(self.last_req, Asked { session, what });
        self.last_req
    }

    /// Takes what `req` was asked for; `None` if nothing waits for it.
    pub(super) fn answered(&mut self, req: u64) -> Option<Asked> {
        self.asked.remove(&req)
    }

    pub(super) fn count(&self, session: SessionId) -> usize {
        self.asked
            .values()
            .filter(|asked| asked.session == session)
            .count()
    }

    pub(super) fn refuse(&mut self, session: SessionId, refusal: &Refusal) {
        let refused = self.refused.entry(session).or_default();
        refused.push(refusal.to_string());
    }

    /// Forgets what was refused in `session`.
    pub(super) fn clear_refusals(&mut self, session: SessionId) {
        self.refused.remove(&session);
    }

    /// `draft`, `session`'s, as the page shows it.
    pub(super) fn shown(&self, session: SessionId, draft: DraftAttachments) -> Attachments {
        Attachments {
            images: draft
                .images
                .into_iter()
                .map(|(image, path)| DraftImage {
                    sha256: image.sha256,
                    path,
                    size_label: bytes(image.size),
                })
                .collect(),
            files: draft
                .files
                .into_iter()
                .map(|file| DraftFile {
                    size_label: bytes(file.size),
                    replaces: file.replace.is_some(),
                    name: file.name,
                })
                .collect(),
            preparing: self.count(session),
            refusals: self.refused.get(&session).cloned().unwrap_or_default(),
        }
    }
}

/// Pasted bytes are always an image, so `held` and the `preparing` ones can
/// already leave no room for it. A file may turn out to be an image: [`attach`]
/// counts then.
pub(super) fn has_room(source: &AttachSource, held: &DraftAttachments, preparing: usize) -> bool {
    match source {
        AttachSource::File(_) => true,
        AttachSource::Bytes(_) => held.images.len().saturating_add(preparing) < ATTACHMENTS_MAX,
    }
}

/// What attaches the prepared `attached` to `session`'s draft, which holds
/// `held`; `None` for an image it holds already.
pub(super) fn attach(
    session: SessionId,
    what: &str,
    attached: Attached,
    held: &DraftAttachments,
) -> Result<Option<Action>, Refusal> {
    let what = || what.to_owned();
    match attached {
        Attached::Image(image) => {
            if held
                .images
                .iter()
                .any(|(old, _)| old.sha256 == image.sha256)
            {
                return Ok(None);
            }
            if held.images.len() >= ATTACHMENTS_MAX {
                return Err(Refusal::TooMany { what: what() });
            }
            let total: u64 = held.images.iter().map(|(old, _)| old.size).sum();
            if total.saturating_add(image.size) > ATTACHMENTS_MAX_TOTAL_BYTES {
                return Err(Refusal::TooLarge { what: what() });
            }
            Ok(Some(Action::Attach {
                session_id: session,
                image,
            }))
        }
        Attached::File(file) => {
            if held.files.iter().any(|old| old.name == file.name) {
                return Err(Refusal::SameName { what: what() });
            }
            Ok(Some(Action::AttachFile {
                session_id: session,
                file,
            }))
        }
    }
}

fn what(source: &AttachSource) -> String {
    match source {
        AttachSource::File(path) => {
            let name = path.file_name().unwrap_or(path.as_os_str());
            format!("“{}”", clean_line(&Path::new(name).to_string_lossy()))
        }
        AttachSource::Bytes(_) => "The pasted image".to_owned(),
    }
}

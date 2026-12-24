//! Sends a recording to the server and gets its words, as
//! [`skywave_replica::transcription`] says, asking the rules of
//! [`skywave_replica::engine::transcription`] what each answer leads to.

use std::path::Path;

use skywave_proto::{ContentHash, TranscribeRequest, TranscribeResult};
use skywave_replica::engine::transcription::{Asking, Step};
use skywave_replica::engine::upload::Uploaded;
use skywave_replica::{StagedUpload, Transport, TransportError, UploadFile};
use tokio::sync::oneshot;

use crate::sync::{EngineConfig, hash_file, upload_resuming};

/// Asks for the words of the recording at `path`, staging it when the
/// server lacks it, until the server settles it: an answer, or an error the
/// link cannot fix. What each answer leads to is [`Asking`]'s to say. A
/// recording that cannot be read ends it too. A cancel sent on `cancelled`
/// ends it with `None`; a dropped sender is no cancel.
pub(crate) async fn transcribe_recording(
    transport: &impl Transport,
    path: &Path,
    config: &EngineConfig,
    cancelled: oneshot::Receiver<()>,
) -> Option<Result<TranscribeResult, TransportError>> {
    let cancel = async {
        if cancelled.await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        biased;
        () = cancel => None,
        settled = settle(transport, path, config) => Some(settled),
    }
}

/// Carries out the steps of one transcription until it is over.
async fn settle(
    transport: &impl Transport,
    path: &Path,
    config: &EngineConfig,
) -> Result<TranscribeResult, TransportError> {
    let backoff = &config.backoff;
    let mut asking = Asking::default();
    loop {
        let (audio, len) = match hash_file(path).await {
            Ok(hashed) => hashed,
            Err(error) => {
                return Ok(TranscribeResult::Failed {
                    reason: format!("the recording cannot be read: {error}"),
                });
            }
        };
        let mut step = Step::Ask;
        loop {
            step = match step {
                Step::Ask => {
                    let answer = transport.transcribe(&TranscribeRequest { audio }).await;
                    asking.answered(answer, backoff, config.jitter.sample())
                }
                Step::Stage => {
                    let staged = stage(transport, path, audio, len).await;
                    asking.staged(staged, backoff, config.jitter.sample())
                }
                Step::StartOver(after) => {
                    tracing::debug!(?after, "transcription will be tried again");
                    tokio::time::sleep(after).await;
                    break;
                }
                Step::Done(result) => return result,
            };
        }
    }
}

/// Uploads the recording at `path`, unless the server holds it.
async fn stage(
    transport: &impl Transport,
    path: &Path,
    audio: ContentHash,
    len: u64,
) -> Result<Uploaded, TransportError> {
    let held = match transport.attachment_staged(audio).await? {
        StagedUpload::Staged => return Ok(Uploaded::Stored),
        StagedUpload::Missing { held } => held,
    };
    let path = path.to_path_buf();
    upload_resuming(transport, audio, UploadFile { path, len }, held).await
}

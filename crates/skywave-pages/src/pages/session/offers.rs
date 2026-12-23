//! What the screen the user saw offers to do to its rows and to what the agent
//! asks: a row action is checked here before it is dispatched, so one naming
//! something the screen does not offer (a late or second tap, a row folded
//! away) changes nothing.

use skywave_present::sections::ItemKey;
use skywave_replica::{BlobId, CallId, CommandId, SafetyJudgment, Seq};

use super::timeline::{RowKey, RowKind, SafetyJudgmentView, TimelineRow, can_download};
use super::{Ask, SessionScreen};

/// Logged item `seq` shows, with more to show: a tap on it may download.
pub(super) fn item_download(screen: &SessionScreen, seq: Seq) -> bool {
    let key = RowKey::Item(ItemKey::Logged(seq));
    screen
        .rows
        .iter()
        .any(|row| row.key == key && row.expandable)
}

/// A row's section or image, or the preview of the call to approve, shows
/// `blob` with a download that would fetch it.
pub(super) fn download(screen: &SessionScreen, blob: BlobId) -> bool {
    let in_row = |row: &TimelineRow| {
        row.sections
            .iter()
            .filter_map(|section| section.blob.as_ref())
            .any(|facts| facts.blob_id == blob && facts.can_download)
            || row
                .images
                .iter()
                .any(|image| image.blob_id == Some(blob) && image.can_download)
    };
    let in_ask = match &screen.ask {
        Some(Ask::Approval(ask)) => ask
            .preview
            .as_ref()
            .and_then(|preview| preview.blob.as_ref())
            .is_some_and(|view| view.id == blob && can_download(&view.state)),
        Some(Ask::Question(_)) | None => false,
    };
    in_ask || screen.rows.iter().any(in_row)
}

/// A row offers to delete `blob`, its output.
pub(super) fn delete(screen: &SessionScreen, blob: BlobId) -> bool {
    screen.rows.iter().any(|row| {
        row.blob_target
            .as_ref()
            .is_some_and(|target| target.blob_id == blob && target.delete_question.is_some())
    })
}

/// A row takes `command` back: its own message, create or switch on its way,
/// or the delete or crop of its output.
pub(super) fn discard(screen: &SessionScreen, command: CommandId) -> bool {
    screen.rows.iter().any(|row| {
        (row.discardable && row.command_id == Some(command))
            || row
                .blob_target
                .as_ref()
                .is_some_and(|target| target.discard_id == Some(command))
    })
}

/// A row offers to take `command`, this device's message on its way, back
/// into the composer.
pub(super) fn edit_queued(screen: &SessionScreen, command: CommandId) -> bool {
    screen.rows.iter().any(|row| {
        row.kind == RowKind::PendingMessage && row.discardable && row.command_id == Some(command)
    })
}

/// The row `key` names is a message the user wrote, whose text can be kept as
/// a snippet.
pub(super) fn snippet(screen: &SessionScreen, key: ItemKey) -> bool {
    screen.rows.iter().any(|row| {
        row.key == RowKey::Item(key)
            && matches!(row.kind, RowKind::UserMessage | RowKind::PendingMessage)
    })
}

/// A row offers to send `command`, its refused message, again replacing the
/// files found in the workdir.
pub(super) fn resend_replacing(screen: &SessionScreen, command: CommandId) -> bool {
    screen
        .rows
        .iter()
        .any(|row| row.can_resend_replacing && row.command_id == Some(command))
}

/// The judgment the row of shell call `call` sends as feedback on the safety
/// check; `None` when no row offers feedback on it.
pub(super) fn feedback(screen: &SessionScreen, call: CallId) -> Option<SafetyJudgment> {
    let facts = screen
        .rows
        .iter()
        .filter_map(|row| row.tool.as_ref()?.feedback.as_ref())
        .find(|facts| facts.call == call)?;
    Some(match facts.judgment {
        SafetyJudgmentView::ShouldApprove => SafetyJudgment::ShouldApprove,
        SafetyJudgmentView::ShouldAsk => SafetyJudgment::ShouldAsk,
    })
}

/// A shell call's row offers `words` to trust as a safety rule.
pub(super) fn trust(screen: &SessionScreen, words: &[String]) -> bool {
    screen
        .rows
        .iter()
        .filter_map(|row| row.tool.as_ref())
        .any(|tool| tool.rule_candidates.iter().any(|offered| offered == words))
}

/// The row `key` names has a menu with Copy.
pub(super) fn copy(screen: &SessionScreen, key: ItemKey) -> bool {
    screen
        .rows
        .iter()
        .any(|row| row.key == RowKey::Item(key) && row.selectable)
}

/// The row whose section or image shows `blob`, which it opens whole; `None`
/// when no row shows it.
pub(super) fn open_full(screen: &SessionScreen, blob: BlobId) -> Option<RowKey> {
    let shows = |row: &&TimelineRow| {
        row.sections
            .iter()
            .filter_map(|section| section.blob.as_ref())
            .any(|facts| facts.blob_id == blob)
            || row.images.iter().any(|image| image.blob_id == Some(blob))
    };
    screen.rows.iter().find(shows).map(|row| row.key)
}

/// What the agent asks on the screen waits on the call that is logged item
/// `call`, which the view shows.
pub(super) fn show_call(screen: &SessionScreen, call: Seq) -> bool {
    let asked = match &screen.ask {
        Some(Ask::Approval(ask)) => ask.call,
        Some(Ask::Question(ask)) => ask.call,
        None => None,
    };
    asked == Some(call)
}

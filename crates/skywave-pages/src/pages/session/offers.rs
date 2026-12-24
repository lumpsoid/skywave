//! What the screen the user saw offers to do to its rows, its shell runs and to
//! what the agent asks: a row action is checked here before it is dispatched, so one naming
//! something the screen does not offer (a late or second tap, a row folded
//! away) changes nothing.

use skywave_present::sections::ItemKey;
use skywave_replica::{BlobId, CallId, CommandId, SafetyJudgment, Seq};

use super::timeline::{RowKey, SafetyJudgmentView, TakeBack, TimelineRow};
use super::{Ask, CopyTarget, SessionScreen, ShellRunRow};
use crate::pieces::BlobTargetView;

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
            .is_some_and(|facts| facts.blob_id == blob && facts.can_download),
        Some(Ask::Question(_)) | None => false,
    };
    let in_run = |run: &ShellRunRow| {
        run.output
            .as_ref()
            .is_some_and(|facts| facts.blob_id == blob && facts.can_download)
    };
    in_ask || screen.rows.iter().any(in_row) || screen.shell.iter().any(in_run)
}

/// A row or a shell run offers to delete `blob`, its output.
pub(super) fn delete(screen: &SessionScreen, blob: BlobId) -> bool {
    let offers = |target: Option<&BlobTargetView>| {
        target.is_some_and(|target| target.blob_id == blob && target.delete_question.is_some())
    };
    screen
        .rows
        .iter()
        .any(|row| offers(row.blob_target.as_ref()))
        || screen.shell.iter().any(|run| offers(run.target.as_ref()))
}

/// A row takes `command` back: its own message, create or switch on its way,
/// or the delete or crop of its output; or a shell run does: itself, or the
/// delete or crop of its output; or the app screen's request `command` is
/// dismissed.
pub(super) fn discard(screen: &SessionScreen, command: CommandId) -> bool {
    let takes_back = |target: Option<&BlobTargetView>| {
        target.is_some_and(|target| target.discard_id == Some(command))
    };
    let dismissed = screen.app_screen.as_ref().is_some_and(|app| {
        app.requests
            .iter()
            .any(|request| request.discardable && request.request == command)
    });
    dismissed
        || screen.rows.iter().any(|row| {
            row.offers.take_back.map(TakeBack::command) == Some(command)
                || takes_back(row.blob_target.as_ref())
        })
        || screen
            .shell
            .iter()
            .any(|run| (run.discardable && run.key == command) || takes_back(run.target.as_ref()))
}

/// A row offers to take `command`, this device's message on its way, back
/// into the composer, or a shell run, this device's run on its way.
pub(super) fn edit_queued(screen: &SessionScreen, command: CommandId) -> bool {
    screen
        .rows
        .iter()
        .any(|row| row.offers.take_back == Some(TakeBack::Message(command)))
        || screen
            .shell
            .iter()
            .any(|run| run.discardable && run.key == command)
}

/// The shell run `run` shows: it can be expanded, copied and its command
/// saved.
pub(super) fn shell_run(screen: &SessionScreen, run: CommandId) -> bool {
    screen.shell.iter().any(|shown| shown.key == run)
}

/// The shell run `run` shows with its own stop.
pub(super) fn run_stop(screen: &SessionScreen, run: CommandId) -> bool {
    screen
        .shell
        .iter()
        .any(|shown| shown.key == run && shown.can_stop)
}

/// The row `key` names offers to keep its text as a snippet: a message the
/// user wrote.
pub(super) fn snippet(screen: &SessionScreen, key: ItemKey) -> bool {
    screen
        .rows
        .iter()
        .any(|row| row.key == RowKey::Item(key) && row.offers.snippet)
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

/// The row `key` names offers to copy `target`.
pub(super) fn copy(screen: &SessionScreen, key: ItemKey, target: CopyTarget) -> bool {
    screen.rows.iter().any(|row| {
        row.key == RowKey::Item(key)
            && match target {
                CopyTarget::Main => row.offers.copy.is_some(),
                CopyTarget::Call => row.offers.copy_call,
            }
    })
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

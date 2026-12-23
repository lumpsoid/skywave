//! What the session list says.

use skywave_present::format::{adopting_note, dir_name, fail_reason, outgoing_label};
use skywave_present::text::clean_line;
use skywave_replica::{ListKind, Outgoing, PendingSession, SessionListView};

use super::rows::Note;

/// What an empty `list` says; `None` when it has rows.
pub(super) fn empty(list: &SessionListView) -> Option<String> {
    if !list.sessions.is_empty() {
        return None;
    }
    let text = match list.kind {
        ListKind::Archived => "No archived sessions.",
        ListKind::All => "No sessions yet.",
        ListKind::Active if !list.creating.is_empty() => "No sessions yet.",
        ListKind::Active if list.other_count > 0 => "No active sessions.",
        ListKind::Active => "No sessions yet. Start one.",
    };
    Some(text.to_owned())
}

/// The header of the project `key`.
pub(super) fn group_name(key: &str) -> String {
    if key.is_empty() {
        "no directory".to_owned()
    } else {
        clean_line(dir_name(key))
    }
}

/// A rename on its way, `queued`, or why it failed; `None` once settled.
pub(super) fn rename_note(rename: &Outgoing) -> Option<Note> {
    match rename {
        Outgoing::Accepted(_) => None,
        Outgoing::Failed(reason) => Some(Note {
            label: format!("rename failed: {}", fail_reason(*reason)),
            failed: true,
        }),
        Outgoing::Queued | Outgoing::Sending => Some(Note {
            label: outgoing_label(rename),
            failed: false,
        }),
    }
}

/// `1 approval pending`; `None` for none.
pub(super) fn approvals(pending: usize) -> Option<String> {
    match pending {
        0 => None,
        1 => Some("1 approval pending".to_owned()),
        n => Some(format!("{n} approvals pending")),
    }
}

/// Why an archived session with something still open can't be deleted.
pub(super) fn delete_blocked(title: &str) -> String {
    format!("cannot delete {title} yet: answer or cancel first")
}

/// How a session's creation stands.
pub(super) fn creating(pending: &PendingSession) -> String {
    match (adopting_note(pending), &pending.outgoing) {
        (Some(note), _) => note.to_owned(),
        (None, Outgoing::Queued) => "waits for the server".to_owned(),
        (None, Outgoing::Sending) => outgoing_label(&pending.outgoing),
        (None, Outgoing::Accepted(_)) => "created, syncing…".to_owned(),
        (None, Outgoing::Failed(reason)) => fail_reason(*reason).to_owned(),
    }
}

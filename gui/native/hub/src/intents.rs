//! Plain intents as core [`Action`]s: ids parsed from the strings Dart
//! sends. A malformed id is an error for Dart to show, never a panic.

use skywave_replica::{Action, Decision, Effort, PermissionMode};
use uuid::Uuid;

use crate::signals::{ActionIntent, DecisionView, EffortView, PermissionModeView};

/// `intent` as a core action, or why it is not one.
pub fn action(intent: ActionIntent) -> Result<Action, String> {
    Ok(match intent {
        ActionIntent::Discard { command_id } => Action::Discard(id("command", &command_id)?),
        ActionIntent::EditQueued { command_id } => Action::EditQueued(id("command", &command_id)?),
        ActionIntent::EditSnippet {
            snippet_id,
            name,
            text,
        } => Action::EditSnippet {
            id: id("snippet", &snippet_id)?,
            name,
            text,
        },
        ActionIntent::DeleteSnippet { snippet_id } => {
            Action::DeleteSnippet(id("snippet", &snippet_id)?)
        }
        ActionIntent::OpenSession { session_id } => {
            Action::OpenSession(id("session", &session_id)?)
        }
        ActionIntent::DownloadBlob { blob_id } => Action::DownloadBlob(id("blob", &blob_id)?),
        ActionIntent::DeleteBlob { blob_id } => Action::DeleteBlob(id("blob", &blob_id)?),
        ActionIntent::Back => Action::Back,
        ActionIntent::CoverSession { session_id } => Action::CoverSession(
            session_id
                .as_deref()
                .map(|text| id("session", text))
                .transpose()?,
        ),
    })
}

pub(crate) fn decision(decision: DecisionView) -> Decision {
    match decision {
        DecisionView::Approve => Decision::Approve,
        DecisionView::Deny => Decision::Deny,
    }
}

/// The index of an offered rule, as an answer names it.
pub(crate) fn rule(rule: Option<u32>) -> Result<Option<u8>, String> {
    rule.map(|rule| u8::try_from(rule).map_err(|_| format!("no rule {rule}")))
        .transpose()
}

pub(crate) fn permission_mode(mode: PermissionModeView) -> PermissionMode {
    match mode {
        PermissionModeView::Ask => PermissionMode::Ask,
        PermissionModeView::AcceptEdits => PermissionMode::AcceptEdits,
        PermissionModeView::Plan => PermissionMode::Plan,
        PermissionModeView::Auto => PermissionMode::Auto,
        PermissionModeView::DontAsk => PermissionMode::DontAsk,
        PermissionModeView::Bypass => PermissionMode::Bypass,
    }
}

pub(crate) fn effort(effort: EffortView) -> Effort {
    match effort {
        EffortView::Low => Effort::Low,
        EffortView::Medium => Effort::Medium,
        EffortView::High => Effort::High,
        EffortView::XHigh => Effort::XHigh,
        EffortView::Max => Effort::Max,
    }
}

/// A UUID id of the kind `what`, as core's id types take it.
pub fn id<T: From<Uuid>>(what: &str, text: &str) -> Result<T, String> {
    Uuid::parse_str(text)
        .map(T::from)
        .map_err(|_| format!("not a {what} id: {text:?}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::SessionId;

    use super::*;

    #[test]
    fn ids_parse_and_malformed_ones_are_errors() {
        let session = SessionId::new();
        assert_eq!(
            action(ActionIntent::OpenSession {
                session_id: session.0.to_string(),
            }),
            Ok(Action::OpenSession(session))
        );
        assert_eq!(
            action(ActionIntent::OpenSession {
                session_id: "nope".into(),
            }),
            Err("not a session id: \"nope\"".to_owned())
        );
        assert_eq!(rule(Some(2)), Ok(Some(2)));
        assert_eq!(rule(Some(300)), Err("no rule 300".to_owned()));
    }
}

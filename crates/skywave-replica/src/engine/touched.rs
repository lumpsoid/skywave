//! Which events change what other sessions' views show (D73).

use skywave_proto::EventKind;

/// Whether an event of `kind` may change what the views of sessions other
/// than its own show. A title does too, as a context moved between two
/// sessions names both, but which events change one is the summary's to say
/// ([`Model::touched_since`](crate::state_machine::Model::touched_since)
/// compares them).
///
/// No `_` arm: a new event says here whose views it moves.
pub(crate) fn shown_by_others(kind: &EventKind) -> bool {
    match kind {
        // Offered, and in force, in every session.
        EventKind::ModelsOffered { .. } | EventKind::SafetyRuleSet { .. }
        // Every session's shell recalls the commands of all.
        | EventKind::ShellRequested { .. }
        // What named the session names one that is gone; its blobs go too.
        | EventKind::SessionDeleted { .. }
        // Sessions can share a blob: a moved context's history names its
        // source's.
        | EventKind::BlobDeleted { .. }
        | EventKind::BlobCropped { .. } => true,
        // Its captures are blobs it deletes.
        EventKind::ScreenDone { pruned, .. } => !pruned.is_empty(),
        EventKind::SessionCreated { .. }
        | EventKind::ContextStarted { .. }
        | EventKind::ContextSwitched { .. }
        | EventKind::ContextMoved { .. }
        | EventKind::UserMessage { .. }
        | EventKind::AgentMessage { .. }
        | EventKind::ToolCall(_)
        | EventKind::ToolResult(_)
        | EventKind::ApprovalRequested { .. }
        | EventKind::ApprovalResolved { .. }
        | EventKind::ApprovalCancelled { .. }
        | EventKind::QuestionAsked { .. }
        | EventKind::QuestionAnswered { .. }
        | EventKind::TurnInterrupted
        | EventKind::SessionStopped
        | EventKind::SessionRenamed { .. }
        | EventKind::SessionArchived { .. }
        | EventKind::Erased
        | EventKind::WorktreeRemoved { .. }
        | EventKind::SessionStateChanged(_)
        | EventKind::TurnUsage(_)
        | EventKind::SubagentUsage(_)
        | EventKind::ContextLimitChanged { .. }
        | EventKind::ContextCompactionStarted
        | EventKind::ContextCompactionEnded { .. }
        | EventKind::PermissionModeRequested { .. }
        | EventKind::PermissionModeChanged { .. }
        | EventKind::PermissionModeRefused { .. }
        | EventKind::ModelRequested { .. }
        | EventKind::ModelChanged { .. }
        | EventKind::ModelRefused { .. }
        | EventKind::AgentVersionUnconfirmed { .. }
        | EventKind::AgentConversation { .. }
        | EventKind::EffortRequested { .. }
        | EventKind::EffortChanged { .. }
        | EventKind::EffortRefused { .. }
        | EventKind::SafetyCheckSet { .. }
        | EventKind::SafetyCheckApproved { .. }
        | EventKind::SafetyCheckFeedback { .. }
        | EventKind::BackgroundTasksChanged { .. }
        | EventKind::SchedulesChanged { .. }
        | EventKind::TaskStopRequested { .. }
        | EventKind::TaskStopRefused { .. }
        | EventKind::CallsUnanswered { .. }
        | EventKind::ShellStopRequested { .. }
        | EventKind::ShellStarted { .. }
        | EventKind::ShellOutput { .. }
        | EventKind::ShellFinished { .. }
        | EventKind::ScreenRequested { .. }
        | EventKind::Imported { .. }
        | EventKind::ImportFinished { .. }
        | EventKind::FileWritten { .. } => false,
    }
}

//! The session's contexts, in words, and what may be done to each.

use skywave_present::format::{
    context_moved_label, context_row, move_refusal, outgoing_label, viewing_hint,
};
use skywave_present::text::clean_line;
use skywave_replica::{CommandId, ContextId, ContextView, SessionContextsView, SessionId};

/// The contexts of the session, and which of them the timeline shows. No rows
/// until the core's screen has loaded the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contexts {
    /// In log order.
    pub rows: Vec<ContextRow>,
    /// The one messages go to, as its row names it.
    pub current_label: Option<String>,
    /// A new context can be started: the current one has a message.
    pub can_start: bool,
    /// What starting one does, why there is nothing to start, or how this
    /// device's stands: `new context queued`, `new context failed: <why>`.
    pub start_label: String,
    /// `switch queued`, `switch failed: <why>`, while on its way.
    pub switch_label: Option<String>,
    /// `Viewing start — messages go to velvet walrus`; `None` while the whole
    /// session or the current context shows.
    pub viewing_hint: Option<String>,
}

/// One context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextRow {
    pub id: ContextId,
    /// `velvet walrus · fix the flaky test`, or the name alone.
    pub label: String,
    /// Messages go here.
    pub current: bool,
    /// `queued`, `sending`, ...: this device's change of it on its way.
    pub outgoing_label: Option<String>,
    /// The session it was moved to, when it was.
    pub moved_to: Option<SessionId>,
    /// `moved → “fix the flaky test”`; `None` for one not moved.
    pub moved_label: Option<String>,
    /// Messages can be sent here instead: it is neither current nor moved.
    pub can_switch: bool,
    /// Viewing it would change what the timeline shows.
    pub can_view: bool,
    pub can_move: bool,
    /// Why it can't move; `None` while it can, or once moved.
    pub move_refusal: Option<String>,
    /// What moving it does to the agent's work: moving the current one stops the
    /// agent. `None` when nothing is lost.
    pub move_warning: Option<String>,
    /// This device's refused or untried move of it can be discarded.
    pub can_discard_move: bool,
}

/// `view` in words. `stop_warning` says what stopping the agent ends.
pub(super) fn contexts(view: &SessionContextsView, stop_warning: Option<&str>) -> Contexts {
    let current = view.contexts.iter().find(|context| context.current);
    Contexts {
        rows: view
            .contexts
            .iter()
            .map(|context| row(view, context, stop_warning))
            .collect(),
        current_label: current.map(label),
        can_start: view.can_clear,
        start_label: match &view.clear {
            Some(clear) => format!("new context {}", outgoing_label(clear)),
            None if view.can_clear => "Clear the agent's context".to_owned(),
            None => "This context is empty".to_owned(),
        },
        switch_label: view
            .switch
            .as_ref()
            .map(|switch| format!("switch {}", outgoing_label(switch))),
        viewing_hint: viewing_hint(&view.contexts, view.context, view.viewing)
            .map(|hint| clean_line(&hint)),
    }
}

fn row(
    view: &SessionContextsView,
    context: &ContextView,
    stop_warning: Option<&str>,
) -> ContextRow {
    let moved = context.moved_to.is_some();
    ContextRow {
        id: context.id,
        label: label(context),
        current: context.current,
        outgoing_label: context.outgoing.as_ref().map(outgoing_label),
        moved_to: context.moved_to.as_ref().map(|to| to.id),
        moved_label: context_moved_label(context).map(|label| clean_line(&label)),
        can_switch: can_switch(context),
        can_view: scope(context) != view.viewing,
        can_move: context.can_move,
        move_refusal: (!context.can_move && !moved).then(|| move_refusal(context).to_owned()),
        move_warning: stop_warning.filter(|_| context.current).map(str::to_owned),
        can_discard_move: context.discard_move.is_some(),
    }
}

/// Its name and first prompt are the server's text.
pub(super) fn label(context: &ContextView) -> String {
    clean_line(&context_row(context))
}

/// `context`, if it is one of those listed.
pub(super) fn listed(view: &SessionContextsView, context: ContextId) -> Option<&ContextView> {
    view.contexts.iter().find(|listed| listed.id == context)
}

pub(super) fn can_switch(context: &ContextView) -> bool {
    !context.current && context.moved_to.is_none()
}

/// What the timeline narrows to when `context` is viewed: the current one shows
/// the whole session.
fn scope(context: &ContextView) -> Option<ContextId> {
    (!context.current).then_some(context.id)
}

/// The timeline's new scope once `context` is viewed, or the whole session for
/// `None`. No answer when that is what shows, or the context is not listed.
pub(super) fn new_scope(
    view: &SessionContextsView,
    context: Option<ContextId>,
) -> Option<Option<ContextId>> {
    let scope = match context {
        Some(context) => scope(listed(view, context)?),
        None => None,
    };
    (scope != view.viewing).then_some(scope)
}

/// This device's move of `context` that can be taken back, and the context's
/// label.
pub(super) fn discardable_move(
    view: &SessionContextsView,
    context: ContextId,
) -> Option<(CommandId, String)> {
    let context = listed(view, context)?;
    Some((context.discard_move?, label(context)))
}

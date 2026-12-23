//! What an approval prompt says beside the call: the lasting rules it offers,
//! this device's answer, and where the whole input is.

use skywave_replica::{ApprovalPrompt, BlobView, Outgoing, RuleSuggestion};

use crate::format::{answer_words, blob_size, bytes, delivery_label, outgoing_label, scope_label};
use crate::text::clean_line;

/// A rule as listed: its label, then how far it reaches.
pub fn rule_text(rule: &RuleSuggestion) -> String {
    format!("{} ({})", clean_line(&rule.label), scope_label(rule.scope))
}

/// What approving always would grant: `always allow · <rule> (<scope>)`, or
/// that there are rules to choose from; `None` when no rule is offered.
pub fn always_label(suggestions: &[RuleSuggestion]) -> Option<String> {
    match suggestions {
        [] => None,
        [rule] => Some(format!("always allow · {}", rule_text(rule))),
        rules => Some(format!(
            "always allow · choose one of {} rules",
            rules.len()
        )),
    }
}

/// This device's answer to `prompt` and how it stands: `you approved ·
/// queued 14:02:11`; `None` before it gave one.
pub fn answer_label(prompt: &ApprovalPrompt) -> Option<String> {
    let answer = prompt.answer.as_ref()?;
    // On its way: how long it has waited says more than "queued".
    let label = match (&answer.outgoing, &answer.delivery) {
        (Outgoing::Queued | Outgoing::Sending, Some(delivery)) => {
            delivery_label(delivery, &answer.outgoing)
        }
        _ => outgoing_label(&answer.outgoing),
    };
    let rule = answer
        .rule
        .as_ref()
        .map_or_else(String::new, |rule| format!(" · {}", rule_text(rule)));
    let words = answer_words(answer.decision, answer.rule.as_ref());
    Some(format!("you {words}{rule} · {label}"))
}

/// Names the whole input kept as `blob`, when nothing else of it shows: `full
/// input 4.0 KiB`.
pub fn full_input_label(blob: &BlobView) -> String {
    blob_size(&blob.state).map_or_else(
        || "full input".to_owned(),
        |size| format!("full input {}", bytes(size)),
    )
}

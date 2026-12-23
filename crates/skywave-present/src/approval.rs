//! What an approval prompt says beside the call: the lasting rules it offers,
//! this device's answer, and where the whole input is; and which answers it
//! takes.

use skywave_replica::{
    Action, Answer, ApprovalId, ApprovalPrompt, BlobView, Decision, Outgoing, RuleSuggestion,
    SessionId,
};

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
    let label = standing(answer);
    let rule = answer
        .rule
        .as_ref()
        .map_or_else(String::new, |rule| format!(" · {}", rule_text(rule)));
    let words = answer_words(answer.decision, answer.rule.as_ref());
    Some(format!("you {words}{rule} · {label}"))
}

/// How an answer of this device's stands. On its way, how long it has waited
/// says more than "queued".
pub(crate) fn standing(answer: &Answer) -> String {
    match (&answer.outgoing, &answer.delivery) {
        (Outgoing::Queued | Outgoing::Sending, Some(delivery)) => {
            delivery_label(delivery, &answer.outgoing)
        }
        _ => outgoing_label(&answer.outgoing),
    }
}

/// The answer `decision` to `approval`, which offers `offered` lasting rules;
/// `rule` grants one of them with an approval. `None` for a rule not offered,
/// or one with a denial.
pub fn resolution(
    approval: ApprovalId,
    decision: Decision,
    rule: Option<u8>,
    offered: usize,
) -> Option<Action> {
    rule.is_none_or(|rule| decision == Decision::Approve && usize::from(rule) < offered)
        .then_some(Action::ResolveApproval {
            id: approval,
            decision,
            rule,
        })
}

/// Trusts each of `rules` in `session`, then approves `approval`, which a rule
/// alone would leave waiting. Each rule is the first words of one of the
/// `commands` offered; `None` if one is not, or there is none.
pub fn trust_and_approve(
    session: SessionId,
    approval: ApprovalId,
    commands: &[Vec<String>],
    rules: Vec<Vec<String>>,
) -> Option<Vec<Action>> {
    let offered = |rule: &Vec<String>| {
        !rule.is_empty() && commands.iter().any(|words| words.starts_with(rule))
    };
    if rules.is_empty() || !rules.iter().all(offered) {
        return None;
    }
    let trust = rules.into_iter().map(|words| Action::SetSafetyRule {
        session_id: session,
        words,
        on: true,
    });
    let approve = Action::ResolveApproval {
        id: approval,
        decision: Decision::Approve,
        rule: None,
    };
    Some(trust.chain([approve]).collect())
}

/// Names the whole input kept as `blob`, when nothing else of it shows: `full
/// input 4.0 KiB`.
pub fn full_input_label(blob: &BlobView) -> String {
    blob_size(&blob.state).map_or_else(
        || "full input".to_owned(),
        |size| format!("full input {}", bytes(size)),
    )
}

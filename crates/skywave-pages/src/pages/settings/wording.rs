//! The settings page's words.

use skywave_present::format::{fail_reason, mode_detail, mode_label};
use skywave_replica::{BlobPolicy, Outgoing, PendingSafetyRule, PermissionMode};

use crate::preferences::NotificationSwitches;

/// What the Notifications tile says of the switches on its page.
pub(super) fn notifications(switches: NotificationSwitches) -> &'static str {
    let NotificationSwitches {
        all,
        approvals,
        idle,
        shell,
    } = switches;
    if !all {
        "Off"
    } else if approvals && idle && shell {
        "On"
    } else {
        "Some off"
    }
}

/// The policy and what it costs.
pub(super) fn blob_policy(policy: BlobPolicy) -> &'static str {
    match policy {
        BlobPolicy::Eager => "Right away · ready offline; uses more data and disk",
        BlobPolicy::OnDemand => {
            "When opened · saves data and space; opening one needs a connection the first time"
        }
    }
}

/// The mode new sessions start in and what it lets the agent do. A bypass
/// default stays stored where the server disallows it, but new sessions then
/// start in the agent's own mode.
pub(super) fn default_mode(mode: Option<PermissionMode>, bypass_allowed: bool) -> String {
    match mode {
        None => "the agent's own · whatever mode the agent starts in".to_owned(),
        Some(PermissionMode::Bypass) if !bypass_allowed => format!(
            "{} (not allowed by this server: the agent's own)",
            mode_label(PermissionMode::Bypass)
        ),
        Some(mode) => format!("{} · {}", mode_label(mode), mode_detail(mode)),
    }
}

/// What the server's tile says of the other addresses it leads to.
pub(super) fn server_addresses(others: usize) -> String {
    match others {
        0 => "Switch or add an address".to_owned(),
        1 => "1 other address".to_owned(),
        n => format!("{n} other addresses"),
    }
}

/// What the trusted commands' section says above them: how to trust one
/// while there are `none`, else what they do.
pub(super) fn rules_note(none: bool) -> &'static str {
    if none {
        "None yet. In every session with the safety check on, a trusted command runs \
         without asking. To trust one, pick \"Trust command…\" in a shell command's menu, \
         or \"Trust…\" on its approval."
    } else {
        "In every session with the safety check on, these run without asking."
    }
}

/// Where this device's change to a trusted command stands.
pub(super) fn rule_change(change: &PendingSafetyRule) -> String {
    match &change.outgoing {
        Outgoing::Failed(reason) => {
            let verb = if change.on { "add" } else { "remove" };
            format!("could not {verb}: {}", fail_reason(*reason))
        }
        Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_) if change.on => {
            "adding".to_owned()
        }
        Outgoing::Queued | Outgoing::Sending | Outgoing::Accepted(_) => "removing".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use skywave_replica::{CommandId, FailReason};

    use super::*;

    #[test]
    fn the_trusted_commands_note_says_how_to_trust_one_while_there_is_none() {
        assert!(rules_note(true).starts_with("None yet."));
        assert!(rules_note(true).contains("\"Trust command…\""));
        assert!(rules_note(false).ends_with("these run without asking."));
    }

    #[test]
    fn the_notifications_tile_says_off_some_off_or_on() {
        let on = NotificationSwitches::ON;
        assert_eq!(notifications(on), "On");
        assert_eq!(
            notifications(NotificationSwitches { idle: false, ..on }),
            "Some off"
        );
        assert_eq!(
            notifications(NotificationSwitches { all: false, ..on }),
            "Off"
        );
    }

    #[test]
    fn a_bypass_default_the_server_disallows_says_so() {
        let bypass = Some(PermissionMode::Bypass);
        assert_eq!(
            default_mode(bypass, false),
            "bypass (not allowed by this server: the agent's own)"
        );
        assert_eq!(
            default_mode(bypass, true),
            "bypass · never asks; everything runs"
        );
        assert_eq!(
            default_mode(None, true),
            "the agent's own · whatever mode the agent starts in"
        );
    }

    #[test]
    fn the_server_tile_counts_the_other_addresses() {
        assert_eq!(server_addresses(0), "Switch or add an address");
        assert_eq!(server_addresses(1), "1 other address");
        assert_eq!(server_addresses(3), "3 other addresses");
    }

    #[test]
    fn a_change_to_a_rule_says_where_it_stands() {
        let says = |on, outgoing| {
            rule_change(&PendingSafetyRule {
                command: CommandId::new(),
                on,
                outgoing,
            })
        };
        assert_eq!(says(true, Outgoing::Queued), "adding");
        assert_eq!(says(false, Outgoing::Sending), "removing");
        assert_eq!(
            says(true, Outgoing::Failed(FailReason::Undeliverable)),
            "could not add: the server could not take it"
        );
    }
}

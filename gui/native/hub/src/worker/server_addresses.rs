//! The server addresses page's mapping: intents to calls of its controller, and
//! its screen to [`ServerAddressesShown`].

use skywave_pages::pages::server_addresses::{
    ServerAddressesModules, ServerAddressesPage, ServerAddressesScreen,
};

use super::forward::PageIntent;
use super::{Out, Shared};
use crate::signals::{ServerAddressesIntent, ServerAddressesShown};

impl PageIntent for ServerAddressesIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            ServerAddressesIntent::Open { epoch, .. } => Some(*epoch),
            ServerAddressesIntent::Close { .. }
            | ServerAddressesIntent::Connect { .. }
            | ServerAddressesIntent::Switch { .. }
            | ServerAddressesIntent::Forget { .. }
            | ServerAddressesIntent::UndoForget { .. } => None,
        }
    }
}

/// Answers one server addresses intent with the page's screen, or its failure.
/// Nothing while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut ServerAddressesPage,
    intent: ServerAddressesIntent,
) -> Vec<Out> {
    let core = &shared.core;
    let screen = match intent {
        ServerAddressesIntent::Open { epoch: _, visit } => Ok(Some(page.open(visit, core))),
        ServerAddressesIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        ServerAddressesIntent::Connect { field_rev, address } => {
            page.connect(field_rev, &address, modules(shared))
        }
        ServerAddressesIntent::Switch { address } => page.switch(&address, modules(shared)),
        ServerAddressesIntent::Forget { address } => page.forget(&address, modules(shared)),
        ServerAddressesIntent::UndoForget { address } => {
            page.undo_forget(&address, modules(shared))
        }
    };
    let shown = match screen {
        Ok(screen) => screen.map(shown),
        Err(error) => Some(ServerAddressesShown::Failed {
            message: error.to_string(),
        }),
    };
    shown.map(Out::ServerAddresses).into_iter().collect()
}

/// The addresses after the replica changed, for a follow; `None` while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut ServerAddressesPage) -> Option<Out> {
    page.synced(&shared.core)
        .map(shown)
        .map(Out::ServerAddresses)
}

fn modules(shared: &mut Shared) -> ServerAddressesModules<'_> {
    ServerAddressesModules {
        core: &mut shared.core,
    }
}

fn shown(screen: ServerAddressesScreen) -> ServerAddressesShown {
    ServerAddressesShown::Addresses {
        current: screen.current,
        others: screen.others,
        problem: screen.problem,
        field_rev: screen.field_rev,
        forgotten: screen.forgotten,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_pages::pages::server_addresses::ServerAddressesPageError;
    use skywave_replica::{DeviceId, Paired, PairedCredentials, SyncReport};

    use super::super::Request;
    use super::super::tests::Synced;
    use super::*;
    use crate::signals::{SettingsIntent, SettingsShown};

    const OPEN: ServerAddressesIntent = ServerAddressesIntent::Open { epoch: 0, visit: 1 };

    fn answer(synced: &mut Synced, intent: ServerAddressesIntent) -> Vec<Out> {
        synced.worker.answer(Request::ServerAddresses(intent))
    }

    fn connect(field_rev: u32, address: &str) -> ServerAddressesIntent {
        ServerAddressesIntent::Connect {
            field_rev,
            address: address.into(),
        }
    }

    fn addresses(current: &str, others: &[&str], field_rev: u32, forgotten: Option<&str>) -> Out {
        Out::ServerAddresses(ServerAddressesShown::Addresses {
            current: current.into(),
            others: others.iter().map(ToString::to_string).collect(),
            problem: None,
            field_rev,
            forgotten: forgotten.map(str::to_owned),
        })
    }

    #[test]
    fn each_intent_reaches_its_operation() {
        let mut synced = Synced::new();
        let address = || "srv:7443".to_owned();
        let steps = [
            (OPEN, addresses("srv:7443", &[], 0, None)),
            (
                connect(0, "vpn"),
                addresses("vpn:7443", &["srv:7443"], 1, None),
            ),
            (
                ServerAddressesIntent::Forget { address: address() },
                addresses("vpn:7443", &[], 1, Some("srv:7443")),
            ),
            (
                ServerAddressesIntent::UndoForget { address: address() },
                addresses("vpn:7443", &["srv:7443"], 1, None),
            ),
            (
                ServerAddressesIntent::Switch { address: address() },
                addresses("srv:7443", &["vpn:7443"], 1, None),
            ),
        ];
        for (intent, shown) in steps {
            let step = format!("{intent:?}");
            assert_eq!(answer(&mut synced, intent), [shown], "{step}");
        }
        let close = ServerAddressesIntent::Close { visit: 1 };
        assert_eq!(answer(&mut synced, close), []);
        assert_eq!(answer(&mut synced, connect(1, "lan")), []);
    }

    #[test]
    fn a_refused_address_is_the_fields_and_an_unsaved_one_a_failure() {
        let mut synced = Synced::new();
        answer(&mut synced, OPEN);
        let outs = answer(&mut synced, connect(0, "h:p"));
        assert!(
            matches!(
                &outs[..],
                [Out::ServerAddresses(ServerAddressesShown::Addresses {
                    problem: Some(_),
                    ..
                })]
            ),
            "{outs:?}"
        );

        synced.replica.refuse_pairing_writes();
        let message =
            ServerAddressesPageError::NotSwitched("vpn:7443".parse().unwrap()).to_string();
        assert_eq!(
            answer(&mut synced, connect(0, "vpn")),
            [Out::ServerAddresses(ServerAddressesShown::Failed {
                message
            })]
        );
    }

    #[test]
    fn the_settings_under_it_follow_a_change_and_it_follows_a_pairing() {
        let mut synced = Synced::new();
        let settings = SettingsIntent::Open { epoch: 0, visit: 1 };
        synced.worker.answer(Request::Settings(settings));
        answer(&mut synced, OPEN);
        let outs = answer(&mut synced, connect(0, "vpn"));
        assert!(
            matches!(
                &outs[..],
                [
                    Out::ServerAddresses(_),
                    Out::Settings(SettingsShown::Settings { server, .. })
                ] if server == "vpn:7443"
            ),
            "{outs:?}"
        );

        let paired = SyncReport::Pairing(Ok(Paired {
            address: "lan:7443".parse().unwrap(),
            credentials: PairedCredentials {
                device_id: DeviceId::new(),
                device_key_pem: "KEY".into(),
                device_cert_pem: "CERT".into(),
                ca_cert_pem: "CA".into(),
            },
        }));
        let outs = synced.worker.answer(Request::Sync(paired));
        let shown = addresses("lan:7443", &["srv:7443", "vpn:7443"], 1, None);
        assert!(outs.contains(&shown), "{outs:?}");
    }
}

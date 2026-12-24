//! Which page the app starts on, which the hub sends with `Booted` (C6).

use skywave_replica::Core;

/// The page at the bottom of the app's stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartPage {
    /// The device never paired: nothing else can be shown until it does.
    Pairing,
    SessionList,
}

/// The page the app starts on: pairing for a device never paired, the session
/// list for one that is. A running core never loses its pairing (a revoked
/// device re-pairs over the list), so this holds until the next boot.
pub fn start_page(core: &Core) -> StartPage {
    match core.pairing().paired {
        Some(_) => StartPage::SessionList,
        None => StartPage::Pairing,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use skywave_replica::{DeviceId, PairedCredentials};

    use super::*;

    #[test]
    fn a_device_never_paired_starts_on_pairing_and_a_paired_one_on_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        assert_eq!(start_page(&core), StartPage::Pairing);

        let credentials = PairedCredentials {
            device_id: DeviceId::new(),
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: "CA".into(),
        };
        core.seam()
            .pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
            .unwrap();

        assert_eq!(start_page(&core), StartPage::SessionList);
    }
}

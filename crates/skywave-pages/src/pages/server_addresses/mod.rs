//! The server addresses page: where the paired server is reached, the other
//! addresses it was reached at, and a field for a new one. Only the address
//! changes; the pairing stays.
//!
//! The addresses are the replica's. The page's own state is what it says of
//! the field, and what was forgotten since it opened, to undo.

use skywave_replica::{Action, Core, Fingerprint, ServerAddress, SettingsView};

use crate::text::{ADDRESS_MISSING, sentence};

/// What the server addresses page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddressesScreen {
    /// The address in use, or `not paired`.
    pub current: String,
    /// The others, in the order they were left.
    pub others: Vec<String>,
    /// Why the typed address was refused.
    pub problem: Option<String>,
    /// Goes up each time the page took the typed address: the field is then
    /// empty again. Otherwise its text is the user's.
    pub field_rev: u32,
    /// The address forgotten last, to put back.
    pub forgotten: Option<String>,
}

/// Why an intent on the server addresses page failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ServerAddressesPageError {
    #[error("The server is not reached at {0}: this device could not save the address. Try again.")]
    NotSwitched(ServerAddress),
    #[error("{0} is still kept: this device could not save its removal. Try again.")]
    NotForgotten(ServerAddress),
    #[error("{0} was not put back: this device could not save it. Try again.")]
    NotRestored(ServerAddress),
}

/// The shared modules a server addresses operation writes, lent for one call.
pub struct ServerAddressesModules<'a> {
    pub core: &'a mut Core,
}

type Answer = Result<Option<ServerAddressesScreen>, ServerAddressesPageError>;

/// The server addresses page.
#[derive(Debug, Default)]
pub struct ServerAddressesPage {
    /// The latest [`ServerAddressesScreen::field_rev`]. Kept over a close and
    /// never reused.
    field_rev: u32,
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open(Opened),
}

#[derive(Debug)]
struct Opened {
    /// The `Open` that showed the page; only its own `Close` ends it.
    visit: u32,
    problem: Option<String>,
    /// The server the forgotten addresses are of.
    server: Option<Fingerprint>,
    /// What was forgotten since the page opened, the latest last.
    forgotten: Vec<Forgotten>,
}

#[derive(Debug)]
struct Forgotten {
    address: ServerAddress,
    /// Its position among the others.
    at: usize,
}

impl ServerAddressesPage {
    /// Opens the page for `visit`, with nothing to undo.
    pub fn open(&mut self, visit: u32, core: &Core) -> ServerAddressesScreen {
        let settings = core.settings();
        let mut opened = Opened {
            visit,
            problem: None,
            server: settings.server_fingerprint,
            forgotten: Vec::new(),
        };
        let screen = opened.screen(&settings, self.field_rev);
        self.state = State::Open(opened);
        screen
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing. What was forgotten stays
    /// forgotten.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open(opened) if opened.visit == visit) {
            self.state = State::Closed;
        }
    }

    /// Reaches the server at the address `typed` from now on, or says under
    /// the field why not. Nothing changes when the field was emptied after
    /// `field_rev`, as a second tap finds it. `None` while closed.
    pub fn connect(
        &mut self,
        field_rev: u32,
        typed: &str,
        modules: ServerAddressesModules<'_>,
    ) -> Answer {
        let State::Open(opened) = &mut self.state else {
            return Ok(None);
        };
        if field_rev == self.field_rev {
            match parse(typed) {
                Ok(address) => {
                    // A refused write leaves the problem shown before.
                    switch_to(address, modules.core)?;
                    opened.problem = None;
                    self.field_rev += 1;
                }
                Err(problem) => opened.problem = Some(problem),
            }
        }
        Ok(self.synced(modules.core))
    }

    /// Reaches the server at `address`, one of the others, from now on. One
    /// not listed changes nothing. `None` while closed.
    pub fn switch(&mut self, address: &str, modules: ServerAddressesModules<'_>) -> Answer {
        if matches!(self.state, State::Closed) {
            return Ok(None);
        }
        if let Some(Forgotten { address, .. }) = listed(address, modules.core) {
            switch_to(address, modules.core)?;
        }
        Ok(self.synced(modules.core))
    }

    /// Drops `address` from the others, to be put back by
    /// [`undo_forget`](Self::undo_forget) while the page is open. One not
    /// listed changes nothing. `None` while closed.
    pub fn forget(&mut self, address: &str, modules: ServerAddressesModules<'_>) -> Answer {
        let State::Open(opened) = &mut self.state else {
            return Ok(None);
        };
        if let Some(listed) = listed(address, modules.core) {
            let forget = Action::ForgetServerAddress {
                address: listed.address.to_string(),
            };
            modules.core.dispatch(forget).map_err(|error| {
                tracing::warn!(%error, "an address could not be forgotten");
                ServerAddressesPageError::NotForgotten(listed.address.clone())
            })?;
            opened.forgotten.push(listed);
        }
        Ok(self.synced(modules.core))
    }

    /// Puts `address` back where it was, if it is the one the screen offers;
    /// the one forgotten before it is offered next. Any other changes nothing.
    /// `None` while closed.
    pub fn undo_forget(&mut self, address: &str, modules: ServerAddressesModules<'_>) -> Answer {
        let State::Open(opened) = &mut self.state else {
            return Ok(None);
        };
        opened.drop_stale(&modules.core.settings());
        if let Some(last) = opened.forgotten.last()
            && last.address.to_string() == address
        {
            let restore = Action::RestoreServerAddress {
                address: last.address.clone(),
                at: last.at,
            };
            modules.core.dispatch(restore).map_err(|error| {
                tracing::warn!(%error, "an address could not be put back");
                ServerAddressesPageError::NotRestored(last.address.clone())
            })?;
            opened.forgotten.pop();
        }
        Ok(self.synced(modules.core))
    }

    /// The screen as the replica stands. `None` while closed.
    pub fn synced(&mut self, core: &Core) -> Option<ServerAddressesScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        Some(opened.screen(&core.settings(), self.field_rev))
    }
}

impl Opened {
    fn screen(&mut self, settings: &SettingsView, field_rev: u32) -> ServerAddressesScreen {
        self.drop_stale(settings);
        ServerAddressesScreen {
            current: settings
                .server_address
                .as_ref()
                .map_or_else(|| "not paired".to_owned(), ToString::to_string),
            others: settings
                .other_addresses
                .iter()
                .map(ToString::to_string)
                .collect(),
            problem: self.problem.clone(),
            field_rev,
            forgotten: self.forgotten.last().map(|last| last.address.to_string()),
        }
    }

    /// Drops what there is no undoing: an address back in use or in the list,
    /// and every one of a server this device is no longer paired with.
    fn drop_stale(&mut self, settings: &SettingsView) {
        if self.server != settings.server_fingerprint {
            self.server = settings.server_fingerprint;
            self.forgotten.clear();
        }
        self.forgotten.retain(|Forgotten { address, .. }| {
            settings.server_address.as_ref() != Some(address)
                && !settings.other_addresses.contains(address)
        });
    }
}

/// The address `typed`, or what to say under the field.
fn parse(typed: &str) -> Result<ServerAddress, String> {
    if typed.trim().is_empty() {
        return Err(ADDRESS_MISSING.to_owned());
    }
    ServerAddress::parse(typed).map_err(|error| sentence(&error))
}

/// `address` as it stands among the others.
fn listed(address: &str, core: &Core) -> Option<Forgotten> {
    core.settings()
        .other_addresses
        .into_iter()
        .enumerate()
        .find(|(_, other)| other.to_string() == address)
        .map(|(at, address)| Forgotten { address, at })
}

/// Nothing changes for the address in use.
fn switch_to(address: ServerAddress, core: &mut Core) -> Result<(), ServerAddressesPageError> {
    let switch = Action::SetServerAddress {
        address: address.to_string(),
    };
    core.dispatch(switch).map_err(|error| {
        tracing::warn!(%error, "the server's address could not be changed");
        ServerAddressesPageError::NotSwitched(address)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::{DeviceId, PairedCredentials, Request, Seam};

    use super::*;

    /// A core paired at `srv:7443` with no engine, and the page over it, open
    /// for visit 1.
    struct Fixture {
        dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        page: ServerAddressesPage,
    }

    /// `ca` is any base64: only the CA's fingerprint is read.
    fn credentials(ca: &str) -> PairedCredentials {
        PairedCredentials {
            device_id: DeviceId::new(),
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: format!("-----BEGIN CERTIFICATE-----\n{ca}\n-----END CERTIFICATE-----\n"),
        }
    }

    impl Fixture {
        /// `others` are kept, in their order.
        fn with_others(others: &[&str]) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let mut core = Core::open_detached(dir.path()).unwrap();
            let seam = core.seam();
            let mut path = others.iter().copied().chain(["srv:7443"]);
            let first = path.next().unwrap().parse().unwrap();
            seam.pairing_succeeded(&first, credentials("AAAA")).unwrap();
            for address in path {
                let address = address.into();
                core.dispatch(Action::SetServerAddress { address }).unwrap();
            }
            while seam.next_request().is_some() {}
            let mut fixture = Fixture {
                dir,
                core,
                seam,
                page: ServerAddressesPage::default(),
            };
            let shown = fixture.call(|page, modules| Ok(Some(page.open(1, modules.core))));
            assert_eq!(shown.current, "srv:7443");
            assert_eq!(shown.others, others);
            fixture
        }

        fn try_call(
            &mut self,
            op: impl FnOnce(&mut ServerAddressesPage, ServerAddressesModules<'_>) -> Answer,
        ) -> Answer {
            op(
                &mut self.page,
                ServerAddressesModules {
                    core: &mut self.core,
                },
            )
        }

        fn call(
            &mut self,
            op: impl FnOnce(&mut ServerAddressesPage, ServerAddressesModules<'_>) -> Answer,
        ) -> ServerAddressesScreen {
            self.try_call(op).unwrap().unwrap()
        }

        /// From here on the pairing's record can't be written.
        fn refuse_writes(&self) {
            std::fs::create_dir(self.dir.path().join("pairing.json.new")).unwrap();
        }

        fn reconnects(&self) -> usize {
            std::iter::from_fn(|| self.seam.next_request())
                .filter(|request| matches!(request, Request::Connect(_)))
                .count()
        }
    }

    #[test]
    fn a_typed_address_is_taken_once_and_empties_the_field() {
        let mut f = Fixture::with_others(&[]);
        let rev = f.call(|page, m| Ok(page.synced(m.core))).field_rev;
        let shown = f.call(|page, m| page.connect(rev, " VPN ", m));
        assert_eq!(shown.current, "vpn:7443");
        assert_eq!(shown.others, ["srv:7443"]);
        assert_eq!(shown.field_rev, rev + 1);
        assert_eq!(f.reconnects(), 1);

        // Sent before the user saw the field emptied.
        assert_eq!(f.call(|page, m| page.connect(rev, "lan", m)), shown);
        assert_eq!(f.reconnects(), 0);

        // The one in use, spelt otherwise: nothing to change, nothing refused.
        let again = f.call(|page, m| page.connect(rev + 1, "vpn:7443", m));
        assert_eq!((again.others.len(), again.field_rev), (1, rev + 2));
        assert_eq!(f.reconnects(), 0);
    }

    #[test]
    fn a_refused_address_says_why_and_keeps_the_field() {
        let mut f = Fixture::with_others(&[]);
        let bad = f.call(|page, m| page.connect(0, "h:p", m));
        assert_eq!(
            bad.problem.as_deref(),
            Some("Invalid server address \"h:p\": expected host:port, e.g. myhost.local:7443.")
        );
        assert_eq!((bad.current.as_str(), bad.field_rev), ("srv:7443", 0));
        let blank = f.call(|page, m| page.connect(0, "  ", m));
        assert_eq!(blank.problem.as_deref(), Some(ADDRESS_MISSING));
        assert_eq!(f.reconnects(), 0);

        assert_eq!(f.call(|page, m| page.connect(0, "vpn", m)).problem, None);
    }

    #[test]
    fn a_listed_address_is_switched_to_and_no_other() {
        let mut f = Fixture::with_others(&["home:7443", "vpn:7443"]);
        let before = f.call(|page, m| Ok(page.synced(m.core)));
        assert_eq!(f.call(|page, m| page.switch("lan:7443", m)), before);
        let shown = f.call(|page, m| page.switch("home:7443", m));
        assert_eq!(shown.current, "home:7443");
        assert_eq!(shown.others, ["vpn:7443", "srv:7443"]);
        assert_eq!(shown.field_rev, before.field_rev, "the field is the user's");
        assert_eq!(f.reconnects(), 1);
    }

    #[test]
    fn what_was_forgotten_comes_back_where_it_was_the_last_first() {
        let all = ["home:7443", "vpn:7443", "lan:7443"];
        let mut f = Fixture::with_others(&all);
        f.call(|page, m| page.forget("home:7443", m));
        let shown = f.call(|page, m| page.forget("vpn:7443", m));
        assert_eq!(shown.others, ["lan:7443"]);
        assert_eq!(shown.forgotten.as_deref(), Some("vpn:7443"));
        assert_eq!(f.call(|page, m| page.forget("vpn:7443", m)), shown, "again");
        assert_eq!(
            f.call(|page, m| page.undo_forget("home:7443", m)),
            shown,
            "not the one offered"
        );

        let shown = f.call(|page, m| page.undo_forget("vpn:7443", m));
        assert_eq!(shown.others, ["vpn:7443", "lan:7443"]);
        assert_eq!(shown.forgotten.as_deref(), Some("home:7443"));
        let shown = f.call(|page, m| page.undo_forget("home:7443", m));
        assert_eq!(shown.others, all);
        assert_eq!(shown.forgotten, None);
        assert_eq!(f.reconnects(), 0);
    }

    #[test]
    fn nothing_is_offered_back_that_is_there_or_of_another_server() {
        let mut f = Fixture::with_others(&["home:7443", "vpn:7443"]);
        f.call(|page, m| page.forget("home:7443", m));
        f.call(|page, m| page.forget("vpn:7443", m));
        // Typed again: it is in use.
        let shown = f.call(|page, m| page.connect(0, "vpn", m));
        assert_eq!(shown.forgotten.as_deref(), Some("home:7443"));

        let address = "other:7443".parse().unwrap();
        f.seam
            .pairing_succeeded(&address, credentials("BBBB"))
            .unwrap();
        let shown = f.call(|page, m| Ok(page.synced(m.core)));
        assert_eq!(shown.current, "other:7443");
        assert_eq!(shown.forgotten, None);
    }

    #[test]
    fn a_change_that_is_not_saved_fails_and_leaves_the_addresses() {
        let mut f = Fixture::with_others(&["home:7443", "vpn:7443"]);
        f.call(|page, m| page.forget("vpn:7443", m));
        let before = f.call(|page, m| page.connect(0, "h:p", m));
        assert!(before.problem.is_some());
        f.refuse_writes();
        let home = || "home:7443".parse().unwrap();
        assert_eq!(
            f.try_call(|page, m| page.connect(0, "home", m)),
            Err(ServerAddressesPageError::NotSwitched(home()))
        );
        assert_eq!(
            f.try_call(|page, m| page.forget("home:7443", m)),
            Err(ServerAddressesPageError::NotForgotten(home()))
        );
        assert_eq!(
            f.try_call(|page, m| page.undo_forget("vpn:7443", m)),
            Err(ServerAddressesPageError::NotRestored(
                "vpn".parse().unwrap()
            ))
        );
        assert_eq!(f.call(|page, m| Ok(page.synced(m.core))), before);
    }

    #[test]
    fn closed_it_answers_nothing_and_an_old_close_leaves_it_open() {
        let mut f = Fixture::with_others(&["vpn:7443"]);
        f.call(|page, m| Ok(Some(page.open(2, m.core))));
        f.page.close(1);
        assert!(
            f.try_call(|page, m| Ok(page.synced(m.core)))
                .unwrap()
                .is_some()
        );
        f.page.close(2);
        for op in [
            ServerAddressesPage::switch,
            ServerAddressesPage::forget,
            ServerAddressesPage::undo_forget,
        ] {
            assert_eq!(f.try_call(|page, m| op(page, "vpn:7443", m)), Ok(None));
        }
        assert_eq!(f.try_call(|page, m| page.connect(0, "lan", m)), Ok(None));
        assert_eq!(f.core.settings().other_addresses.len(), 1);
    }
}

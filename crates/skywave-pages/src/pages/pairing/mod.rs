//! The pairing page, first or again: the three things `skywaved pair`
//! printed, typed, pasted or scanned, and how the last attempt went.
//!
//! The attempt is the replica's: it goes on when the page closes, and a page
//! opened again finds it. The page's own state is the form: what it filled
//! in, and why it refused what a field held.

mod wording;

use skywave_present::policy::looks_like_pair_uri;
use skywave_replica::{
    Core, DeviceId, PairError, PairUri, PairingStatus, ServerAddress, normalize_code,
    parse_fingerprint, parse_pair_uri,
};

/// What the pairing page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingScreen {
    Form(Box<PairingForm>),
    /// The device paired: the page has done its work and is closed.
    Paired,
}

/// The form, and what is said around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingForm {
    /// The pairing this one replaces; `None` before the first.
    pub paired: Option<PairedWith>,
    pub filled: Filled,
    pub problems: Problems,
    pub attempt: Attempt,
}

/// The pairing in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedWith {
    /// This device's id on the server.
    pub device: String,
    pub server: String,
}

/// What the page last put in the fields. They are the user's until `rev`
/// changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filled {
    pub address: String,
    pub code: String,
    pub fingerprint: String,
    pub rev: u32,
}

/// Why each field was refused; `None` for one that was not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Problems {
    pub address: Option<String>,
    pub code: Option<String>,
    pub fingerprint: Option<String>,
}

/// Where the last attempt to pair stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attempt {
    /// None to speak of.
    None,
    /// Under way: the form waits for it.
    InProgress {
        label: String,
    },
    Failed {
        label: String,
    },
}

/// A field of the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingField {
    Address,
    Code,
    Fingerprint,
}

/// The fields as the user left them, unparsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    pub address: String,
    pub code: String,
    pub fingerprint: String,
}

/// Why an intent on the pairing page failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairingPageError {
    /// No field holds a scan, so none can be marked.
    #[error("The QR code was not used: {0}.")]
    NotScanned(PairError),
}

/// The shared modules a pairing operation writes, lent for one call.
pub struct PairingModules<'a> {
    pub core: &'a mut Core,
}

/// The pairing page.
#[derive(Debug, Default)]
pub struct PairingPage {
    /// The latest [`Filled::rev`]. Kept over a close and never reused.
    last_rev: u32,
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
    filled: Filled,
    problems: Problems,
    /// This device's id when the page opened. Every pairing gets a new one
    /// from the server, so another id is the sign an attempt paired.
    paired_at_open: Option<DeviceId>,
    /// The user went on from the last failure: it is not shown again.
    moved_on: bool,
}

impl PairingPage {
    /// Opens the page for `visit`. Pairing again starts from the address the
    /// device is paired with.
    pub fn open(&mut self, visit: u32, core: &Core) -> PairingScreen {
        let paired = core.pairing().paired;
        let address = paired
            .as_ref()
            .map(|paired| paired.server_address.to_string());
        let opened = Opened {
            visit,
            filled: Filled {
                address: address.unwrap_or_default(),
                rev: next_rev(&mut self.last_rev),
                ..Filled::default()
            },
            problems: Problems::default(),
            paired_at_open: paired.map(|paired| paired.device_id),
            moved_on: false,
        };
        let screen = opened.screen(core);
        self.state = State::Open(opened);
        screen
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing. An attempt goes on.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open(opened) if opened.visit == visit) {
            self.state = State::Closed;
        }
    }

    /// Starts pairing with what the user typed, or says under each refused
    /// field why. A pairing link in one field fills the form instead. Nothing
    /// changes while an attempt is under way, or when the form was filled
    /// anew after `rev`, which the user had not seen. `None` while closed.
    pub fn submit(
        &mut self,
        rev: u32,
        typed: &Typed,
        modules: PairingModules<'_>,
    ) -> Option<PairingScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        if rev == opened.filled.rev && !under_way(modules.core) {
            if let Some((field, link)) = typed.link() {
                opened.take_link(field, link, &mut self.last_rev);
            } else {
                match typed.parse() {
                    Ok(to) => {
                        opened.problems = Problems::default();
                        opened.moved_on = false;
                        modules.core.pair(to);
                    }
                    Err(problems) => {
                        opened.problems = problems;
                        opened.moved_on = true;
                    }
                }
            }
        }
        Some(opened.screen(modules.core))
    }

    /// Fills the form from a pairing link pasted into `field`; a malformed one
    /// is refused under it. Any other text is the field's own, and nothing
    /// changes while an attempt is under way. `None` while closed.
    pub fn pasted(
        &mut self,
        field: PairingField,
        text: &str,
        core: &Core,
    ) -> Option<PairingScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        if looks_like_pair_uri(text) && !under_way(core) {
            opened.take_link(field, text, &mut self.last_rev);
        }
        Some(opened.screen(core))
    }

    /// Fills the form from a scanned QR code, which must be a pairing link.
    /// Nothing changes while an attempt is under way. `None` while closed.
    pub fn scanned(
        &mut self,
        text: &str,
        core: &Core,
    ) -> Result<Option<PairingScreen>, PairingPageError> {
        let State::Open(opened) = &mut self.state else {
            return Ok(None);
        };
        if !under_way(core) {
            let link = parse_pair_uri(text).map_err(PairingPageError::NotScanned)?;
            opened.fill(link, &mut self.last_rev);
        }
        Ok(Some(opened.screen(core)))
    }

    /// The screen after the replica changed. An attempt that paired the device
    /// closes the page. `None` while closed.
    pub fn synced(&mut self, core: &Core) -> Option<PairingScreen> {
        let State::Open(opened) = &mut self.state else {
            return None;
        };
        let screen = opened.screen(core);
        if screen == PairingScreen::Paired {
            self.state = State::Closed;
        }
        Some(screen)
    }
}

impl Opened {
    /// The screen as the replica stands: paired once the device has an id
    /// other than the one it had when the page opened. A failed attempt stays
    /// until the next.
    fn screen(&self, core: &Core) -> PairingScreen {
        let pairing = core.pairing();
        let device = pairing.paired.as_ref().map(|paired| paired.device_id);
        if device.is_some() && device != self.paired_at_open {
            return PairingScreen::Paired;
        }
        let attempt = match wording::attempt(&pairing.status) {
            Attempt::Failed { .. } if self.moved_on => Attempt::None,
            attempt @ (Attempt::None | Attempt::InProgress { .. } | Attempt::Failed { .. }) => {
                attempt
            }
        };
        PairingScreen::Form(Box::new(PairingForm {
            paired: pairing.paired.map(|paired| PairedWith {
                device: paired.device_id.0.to_string(),
                server: paired.server_address.to_string(),
            }),
            filled: self.filled.clone(),
            problems: self.problems.clone(),
            attempt,
        }))
    }

    /// Fills the form from `text`, found in `field`, or refuses it there.
    fn take_link(&mut self, field: PairingField, text: &str, last_rev: &mut u32) {
        match parse_pair_uri(text) {
            Ok(link) => self.fill(link, last_rev),
            Err(error) => {
                self.problems = Problems::default();
                *self.problems.of(field) = Some(wording::refused(&error));
                self.moved_on = true;
            }
        }
    }

    fn fill(&mut self, link: PairUri, last_rev: &mut u32) {
        self.filled = Filled {
            address: link.address.to_string(),
            code: link.code,
            fingerprint: link.fingerprint,
            rev: next_rev(last_rev),
        };
        self.problems = Problems::default();
        self.moved_on = true;
    }
}

impl Problems {
    fn of(&mut self, field: PairingField) -> &mut Option<String> {
        match field {
            PairingField::Address => &mut self.address,
            PairingField::Code => &mut self.code,
            PairingField::Fingerprint => &mut self.fingerprint,
        }
    }
}

impl Typed {
    /// The first field that holds a pairing link, and the link.
    fn link(&self) -> Option<(PairingField, &str)> {
        [
            (PairingField::Address, self.address.as_str()),
            (PairingField::Code, self.code.as_str()),
            (PairingField::Fingerprint, self.fingerprint.as_str()),
        ]
        .into_iter()
        .find(|(_, text)| looks_like_pair_uri(text))
    }

    /// What to pair with, or what is wrong with each refused field.
    fn parse(&self) -> Result<PairUri, Problems> {
        let address = parse_field(PairingField::Address, &self.address, |text| {
            Ok(ServerAddress::parse(text)?)
        });
        let code = parse_field(PairingField::Code, &self.code, normalize_code);
        let fingerprint = parse_field(
            PairingField::Fingerprint,
            &self.fingerprint,
            parse_fingerprint,
        );
        match (address, code, fingerprint) {
            (Ok(address), Ok(code), Ok(fingerprint)) => Ok(PairUri {
                address,
                code,
                fingerprint: fingerprint.to_string(),
            }),
            (address, code, fingerprint) => Err(Problems {
                address: address.err(),
                code: code.err(),
                fingerprint: fingerprint.err(),
            }),
        }
    }
}

/// `text` as `field`'s value, or what to say under it.
fn parse_field<T>(
    field: PairingField,
    text: &str,
    parse: impl FnOnce(&str) -> Result<T, PairError>,
) -> Result<T, String> {
    if text.trim().is_empty() {
        return Err(wording::missing(field));
    }
    parse(text).map_err(|error| wording::refused(&error))
}

fn under_way(core: &Core) -> bool {
    matches!(core.pairing().status, PairingStatus::InProgress { .. })
}

fn next_rev(last_rev: &mut u32) -> u32 {
    *last_rev += 1;
    *last_rev
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::Fingerprint;
    use skywave_replica::{DeviceId, PairedCredentials, Request, Seam};

    use super::*;

    /// A core with no engine, and the page over it.
    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        page: PairingPage,
    }

    fn credentials() -> PairedCredentials {
        PairedCredentials {
            device_id: DeviceId::new(),
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: "CA".into(),
        }
    }

    fn fingerprint() -> Fingerprint {
        Fingerprint::of_der(b"ca")
    }

    fn link() -> String {
        format!(
            "skywave://pair?addr=host%3A7443&code=abcde-12345&fp={}",
            fingerprint().to_hex()
        )
    }

    fn typed(address: &str, code: &str, fingerprint: &str) -> Typed {
        Typed {
            address: address.into(),
            code: code.into(),
            fingerprint: fingerprint.into(),
        }
    }

    /// Three fields that parse.
    fn complete() -> Typed {
        typed(" Host ", "abcde-12345", &fingerprint().to_hex())
    }

    fn form(screen: PairingScreen) -> PairingForm {
        match screen {
            PairingScreen::Form(form) => *form,
            PairingScreen::Paired => panic!("paired"),
        }
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            Fixture {
                _dir: dir,
                seam: core.seam(),
                core,
                page: PairingPage::default(),
            }
        }

        fn paired() -> Fixture {
            let f = Fixture::new();
            f.pairing_succeeds();
            while f.seam.next_request().is_some() {}
            f
        }

        fn pairing_succeeds(&self) {
            self.seam
                .pairing_succeeded(&"srv:7443".parse().unwrap(), credentials())
                .unwrap();
        }

        fn open(&mut self) -> PairingForm {
            form(self.page.open(1, &self.core))
        }

        fn submit(&mut self, rev: u32, typed: &Typed) -> PairingForm {
            let modules = PairingModules {
                core: &mut self.core,
            };
            form(self.page.submit(rev, typed, modules).unwrap())
        }

        fn pasted(&mut self, field: PairingField, text: &str) -> PairingForm {
            form(self.page.pasted(field, text, &self.core).unwrap())
        }

        fn scanned(&mut self, text: &str) -> Result<Option<PairingScreen>, PairingPageError> {
            self.page.scanned(text, &self.core)
        }

        fn synced(&mut self) -> Option<PairingScreen> {
            self.page.synced(&self.core)
        }
    }

    #[test]
    fn a_first_pairing_starts_empty_and_a_re_pair_from_the_address() {
        let first = Fixture::new().open();
        assert_eq!(first.paired, None);
        assert_eq!(first.filled.address, "");
        assert_eq!(first.attempt, Attempt::None);

        let again = Fixture::paired().open();
        assert_eq!(again.paired.unwrap().server, "srv:7443");
        assert_eq!(again.filled.address, "srv:7443");
        assert_eq!(again.filled.code, "");
    }

    #[test]
    fn a_complete_form_pairs_once() {
        let mut f = Fixture::paired();
        let rev = f.open().filled.rev;
        let waiting = Attempt::InProgress {
            label: "Pairing with host:7443…".into(),
        };
        assert_eq!(f.submit(rev, &complete()).attempt, waiting);
        let asked = Request::Pair {
            address: "host:7443".parse().unwrap(),
            code: "ABCDE12345".into(),
            fingerprint: fingerprint().to_string(),
        };
        assert_eq!(f.seam.next_request(), Some(asked));

        assert_eq!(f.submit(rev, &complete()).attempt, waiting, "a second tap");
        f.pasted(PairingField::Code, &link());
        assert_eq!(f.scanned("not a link").map(|_| ()), Ok(()));
        assert_eq!(f.seam.next_request(), None);
    }

    #[test]
    fn each_refused_field_says_why_and_nothing_is_asked() {
        let mut f = Fixture::new();
        let rev = f.open().filled.rev;
        let problems = f.submit(rev, &typed("h:p", " ", "ab:cd")).problems;
        assert_eq!(
            problems.address.as_deref(),
            Some("Invalid server address \"h:p\": expected host:port, e.g. myhost.local:7443.")
        );
        assert_eq!(
            problems.code.as_deref(),
            Some("Enter the code `skywaved pair` printed.")
        );
        assert_eq!(
            problems.fingerprint.as_deref(),
            Some("The fingerprint must be 64 hex digits (32 colon-separated pairs).")
        );
        assert_eq!(f.seam.next_request(), None);

        assert_eq!(f.submit(rev, &complete()).problems, Problems::default());
    }

    #[test]
    fn a_pasted_link_fills_the_form_and_a_malformed_one_is_refused_under_its_field() {
        let mut f = Fixture::new();
        let empty = f.open();
        let refused = f.pasted(PairingField::Code, "skywave://pair?addr=x");
        assert_eq!(refused.filled, empty.filled, "the field keeps its text");
        assert_eq!(
            refused.problems,
            Problems {
                code: Some(
                    "Not a pairing link: missing code; copy the whole link `skywaved pair` \
                     printed."
                        .into()
                ),
                ..Problems::default()
            }
        );
        assert_eq!(
            f.pasted(PairingField::Address, "host"),
            refused,
            "plain text is the field's"
        );

        let filled = f.pasted(PairingField::Code, &link());
        assert_eq!(filled.problems, Problems::default());
        assert!(filled.filled.rev > empty.filled.rev);
        assert_eq!(
            filled.filled,
            Filled {
                address: "host:7443".into(),
                code: "ABCDE12345".into(),
                fingerprint: fingerprint().to_string(),
                rev: filled.filled.rev,
            }
        );
    }

    #[test]
    fn a_link_submitted_in_a_field_fills_the_form_instead_of_pairing() {
        let mut f = Fixture::new();
        let rev = f.open().filled.rev;
        let bad = f.submit(rev, &typed("skywave://pair", "", ""));
        assert!(bad.problems.address.is_some());
        assert_eq!(bad.problems.code, None, "the link would have filled it");

        let filled = f.submit(rev, &typed("", "", &link()));
        assert_eq!(filled.filled.address, "host:7443");
        assert_eq!(filled.attempt, Attempt::None);
        assert_eq!(f.seam.next_request(), None);

        // Sent before the user saw the filled form.
        assert_eq!(f.submit(rev, &complete()), filled);
        assert_eq!(f.seam.next_request(), None);
    }

    #[test]
    fn a_scan_must_be_a_pairing_link() {
        let mut f = Fixture::new();
        let before = f.open();
        let error = f.scanned("https://example.com").unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("The QR code was not used: not a pairing link"),
            "{error}"
        );
        assert_eq!(f.synced(), Some(PairingScreen::Form(Box::new(before))));

        let filled = form(f.scanned(&link()).unwrap().unwrap());
        assert_eq!(filled.filled.code, "ABCDE12345");
    }

    #[test]
    fn a_failure_shows_until_the_user_goes_on() {
        let mut f = Fixture::new();
        let rev = f.open().filled.rev;
        f.submit(rev, &complete());
        f.seam.pairing_failed("bad code");
        let failed = Attempt::Failed {
            label: "Pairing with host:7443 failed: bad code.".into(),
        };
        assert_eq!(form(f.synced().unwrap()).attempt, failed);
        assert_eq!(form(f.synced().unwrap()).attempt, failed);

        assert_eq!(f.submit(rev, &typed("", "", "")).attempt, Attempt::None);
        f.submit(rev, &complete());
        f.seam.pairing_failed("bad code");
        assert_eq!(form(f.synced().unwrap()).attempt, failed, "a new failure");
    }

    #[test]
    fn an_attempt_outlives_the_page_and_a_paired_device_closes_it() {
        let mut f = Fixture::new();
        let rev = f.open().filled.rev;
        f.submit(rev, &complete());
        f.page.close(1);
        assert_eq!(f.synced(), None);
        assert!(matches!(f.open().attempt, Attempt::InProgress { .. }));

        f.pairing_succeeds();
        assert_eq!(f.synced(), Some(PairingScreen::Paired));
        assert_eq!(f.synced(), None, "said once");
    }

    #[test]
    fn pairing_again_closes_the_page_on_the_new_device_id() {
        let mut f = Fixture::paired();
        let rev = f.open().filled.rev;
        assert!(matches!(f.synced(), Some(PairingScreen::Form(_))));
        f.submit(rev, &complete());
        f.pairing_succeeds();
        assert_eq!(f.synced(), Some(PairingScreen::Paired));
    }

    #[test]
    fn closed_it_answers_nothing_and_an_old_close_leaves_it_open() {
        let mut f = Fixture::new();
        let rev = f.open().filled.rev;
        f.page.open(2, &f.core);
        f.page.close(1);
        assert!(f.synced().is_some());
        f.page.close(2);

        let modules = PairingModules { core: &mut f.core };
        assert_eq!(f.page.submit(rev, &complete(), modules), None);
        assert_eq!(f.page.pasted(PairingField::Code, &link(), &f.core), None);
        assert_eq!(f.scanned("nope"), Ok(None));
        assert_eq!(f.seam.next_request(), None);
    }
}

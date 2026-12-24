//! The settings page: how new sessions start, the trusted commands, the
//! preferences of this device, the server it is paired with, and logging the
//! server's agent in from here.
//!
//! Everything it shows is read from the replica and the [`Preferences`] for
//! every screen. The login outlives the page: it is the replica's.

mod login;
mod wording;

use chrono::{DateTime, Utc};
use skywave_present::format::{mode_detail, mode_label, mode_needs_confirmation, offered_modes};
use skywave_present::login::expiry_label;
use skywave_replica::{
    Action, BlobPolicy, CommandId, Core, LoginCode, Outgoing, PermissionMode, SafetyRuleView,
    SettingsView,
};

pub use login::{LoginPanel, LoginState};

use crate::preferences::{Preferences, PreferencesError, ServiceAsk};

/// What the settings page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsScreen {
    /// The modes a new session can start in. The agent's own is not one of
    /// them: it is `default_mode: None`.
    pub modes: Vec<ModeChoice>,
    pub default_mode: Option<PermissionMode>,
    pub default_mode_label: String,
    /// New sessions start with the safety check on.
    pub safety_check: bool,
    pub rules: Vec<TrustedCommand>,
    /// Above `rules`: how to trust a command while there is none, else what
    /// they do.
    pub rules_note: &'static str,
    /// `On`, `Off` or `Some off`.
    pub notifications: &'static str,
    /// `None` where this device can't do it, so it is not offered.
    pub stay_connected: Option<bool>,
    /// When tool details download; the head names it (a value enum, C1).
    pub blob_policy: BlobPolicy,
    /// The address, or `not paired`.
    pub server: String,
    /// Under the address, on the tile that leads to the others; `None` while
    /// unpaired.
    pub server_addresses: Option<String>,
    /// This device's id, or `not paired`.
    pub device: String,
    /// The pinned server CA's, to compare with what `skywaved` prints.
    pub fingerprint: Option<String>,
    /// When the agent's login expires, however far off; `None` while unpaired.
    pub login_expiry: Option<String>,
    /// `None` while unpaired.
    pub login: Option<LoginPanel>,
    /// This build's version: `0.1.0 (2391c1d)`.
    pub version: &'static str,
}

/// A mode new sessions can start in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeChoice {
    pub mode: PermissionMode,
    pub label: &'static str,
    pub detail: &'static str,
    /// It lets every tool run unasked: ask once more first.
    pub needs_confirmation: bool,
    pub current: bool,
}

/// A command the safety check trusts, or a change to one on its way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedCommand {
    /// What tells it from the others: two can share a label.
    pub words: Vec<String>,
    pub label: String,
    /// It can be removed: the server trusts it, and no change of this device
    /// is on its way or refused.
    pub can_remove: bool,
    /// Where this device's change to it stands.
    pub pending: Option<String>,
    /// The refused change, to dismiss.
    pub refused: Option<CommandId>,
}

/// Why an intent on the settings page failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsPageError {
    #[error("Nothing was changed: this device could not save that. Try again.")]
    NotSaved,
    #[error("“{label}” is still trusted: this device could not save its removal. Try again.")]
    StillTrusted { label: String },
    #[error("The login did not go on: this device could not read its own data. Try again.")]
    LoginStuck,
    #[error(transparent)]
    Preferences(#[from] PreferencesError),
    #[error(
        "The login page did not open: no app on this device opens it. Copy its address instead."
    )]
    NoAppForLogin,
    /// `reason` is the system's, as the head gave it.
    #[error("The login page did not open on this device: {reason}. Copy its address instead.")]
    LoginNotOpened { reason: String },
}

/// The shared modules a settings operation writes, lent for one call.
pub struct SettingsModules<'a> {
    pub core: &'a mut Core,
    pub preferences: &'a mut Preferences,
}

type Answer = Result<Option<SettingsScreen>, SettingsPageError>;

/// What switching Stay connected answers: the screen, and what to ask of
/// the background service so that it follows the stored choice.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StayConnectedAnswer {
    pub screen: SettingsScreen,
    pub service: Option<ServiceAsk>,
}

/// The settings page.
#[derive(Debug)]
pub struct SettingsPage {
    /// The build's version, which the screen shows.
    version: &'static str,
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open {
        /// The `Open` that showed the page; only its own `Close` ends it.
        visit: u32,
        /// The last screen answered with.
        shown: Box<SettingsScreen>,
    },
}

impl SettingsPage {
    /// A closed page of a build whose version is `version`.
    pub fn new(version: &'static str) -> SettingsPage {
        SettingsPage {
            version,
            state: State::Closed,
        }
    }

    /// Opens the page for `visit`.
    pub fn open(
        &mut self,
        visit: u32,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> SettingsScreen {
        let shown = look(core, preferences, self.version, now);
        self.state = State::Open {
            visit,
            shown: Box::new(shown.clone()),
        };
        shown
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing. A login goes on.
    pub fn close(&mut self, visit: u32) {
        if matches!(&self.state, State::Open { visit: open, .. } if *open == visit) {
            self.state = State::Closed;
        }
    }

    /// Whether the page is open. A closed page answers nothing, so a caller
    /// that must read the time first asks this before it does: a clock that
    /// can't be read then fails no closed page.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open { .. })
    }

    /// Sets the mode new sessions start in, `None` for the agent's own. One
    /// the server does not offer changes nothing. `None` while closed.
    pub fn set_default_mode(
        &mut self,
        mode: Option<PermissionMode>,
        modules: SettingsModules<'_>,
        now: i64,
    ) -> Answer {
        self.run(modules, now, |screen| {
            mode.is_none_or(|mode| screen.modes.iter().any(|choice| choice.mode == mode))
                .then_some((Action::SetDefaultMode(mode), SettingsPageError::NotSaved))
        })
    }

    /// Sets whether new sessions start with the safety check on. `None` while
    /// closed.
    pub fn set_safety_check(&mut self, on: bool, modules: SettingsModules<'_>, now: i64) -> Answer {
        self.run(modules, now, |_| {
            Some((
                Action::SetDefaultSafetyCheck(on),
                SettingsPageError::NotSaved,
            ))
        })
    }

    /// Sets when tool details download. `None` while closed.
    pub fn set_blob_policy(
        &mut self,
        policy: BlobPolicy,
        modules: SettingsModules<'_>,
        now: i64,
    ) -> Answer {
        self.run(modules, now, |_| {
            Some((Action::SetBlobPolicy(policy), SettingsPageError::NotSaved))
        })
    }

    /// Queues the end of the trust in the command `words`, stored before this
    /// returns. One the screen does not offer to remove changes nothing.
    /// `None` while closed.
    pub fn stop_trusting(
        &mut self,
        words: &[String],
        modules: SettingsModules<'_>,
        now: i64,
    ) -> Answer {
        let rules = modules.core.settings().safety_rules;
        self.run(modules, now, |screen| {
            let row = screen
                .rules
                .iter()
                .find(|row| row.words == words && row.can_remove)?;
            let rule = rules.into_iter().find(|rule| rule.words == words)?;
            let removal = Action::SetSafetyRule {
                session_id: rule.session_id,
                words: rule.words,
                on: false,
            };
            let label = row.label.clone();
            Some((removal, SettingsPageError::StillTrusted { label }))
        })
    }

    /// Takes the refused change `command` to a trusted command off the list.
    /// One no longer there changes nothing. `None` while closed.
    pub fn dismiss_change(
        &mut self,
        command: CommandId,
        modules: SettingsModules<'_>,
        now: i64,
    ) -> Answer {
        self.run(modules, now, |screen| {
            screen
                .rules
                .iter()
                .any(|row| row.refused == Some(command))
                .then_some((Action::Discard(command), SettingsPageError::NotSaved))
        })
    }

    /// Switches Stay connected, stored before this returns; where it is not
    /// offered nothing changes. Once stored, the answer asks the background
    /// service to follow; a refused write asks nothing. `None` while closed.
    pub fn set_stay_connected(
        &mut self,
        on: bool,
        modules: SettingsModules<'_>,
        now: i64,
    ) -> Result<Option<StayConnectedAnswer>, SettingsPageError> {
        if !self.is_open() {
            return Ok(None);
        }
        modules.preferences.set_stay_connected(on)?;
        let service = modules.preferences.service_to_follow();
        Ok(self
            .answer(modules.core, modules.preferences, now)
            .map(|screen| StayConnectedAnswer { screen, service }))
    }

    /// Asks the server to start logging its agent in. Nothing while the
    /// screen offers no start. `None` while closed.
    pub fn start_login(&mut self, modules: SettingsModules<'_>, now: i64) -> Answer {
        self.step_login(modules, now, |panel| {
            panel.can_start.then_some(Action::StartAgentLogin)
        })
    }

    /// Sends the pasted `code` for the open login; the panel says why one was
    /// refused here. Nothing without an open login. `None` while closed.
    pub fn finish_login(
        &mut self,
        code: LoginCode,
        modules: SettingsModules<'_>,
        now: i64,
    ) -> Answer {
        self.step_login(modules, now, |panel| {
            panel
                .can_finish
                .then_some(Action::FinishAgentLogin { code })
        })
    }

    /// Sends the code that got no answer again. Nothing without one. `None`
    /// while closed.
    pub fn retry_login(&mut self, modules: SettingsModules<'_>, now: i64) -> Answer {
        self.step_login(modules, now, |panel| {
            panel.can_retry.then_some(Action::RetryAgentLogin)
        })
    }

    /// Forgets the login, its code included. `None` while closed.
    pub fn dismiss_login(&mut self, modules: SettingsModules<'_>, now: i64) -> Answer {
        self.step_login(modules, now, |panel| {
            panel.can_dismiss.then_some(Action::DismissAgentLogin)
        })
    }

    /// The head could not open the login's page, for the system's `reason`
    /// (`None`: no app opens it): answers with why. Changes nothing; `None`
    /// while closed.
    pub fn login_not_opened(&self, reason: Option<String>) -> Answer {
        if !self.is_open() {
            return Ok(None);
        }
        Err(match reason {
            Some(reason) => SettingsPageError::LoginNotOpened { reason },
            None => SettingsPageError::NoAppForLogin,
        })
    }

    /// The screen after the replica or a preference changed, or time passed;
    /// `None` while closed, and when it is the one already shown.
    pub fn synced(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SettingsScreen> {
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        let next = look(core, preferences, self.version, now);
        (**shown != next).then(|| {
            **shown = next.clone();
            next
        })
    }

    fn step_login(
        &mut self,
        modules: SettingsModules<'_>,
        now: i64,
        step: impl FnOnce(&LoginPanel) -> Option<Action>,
    ) -> Answer {
        self.run(modules, now, |screen| {
            let action = step(screen.login.as_ref()?)?;
            Some((action, SettingsPageError::LoginStuck))
        })
    }

    /// Dispatches what `decide` makes of the screen as it stands, if anything;
    /// refused, it fails with the error beside it.
    fn run(
        &mut self,
        modules: SettingsModules<'_>,
        now: i64,
        decide: impl FnOnce(&SettingsScreen) -> Option<(Action, SettingsPageError)>,
    ) -> Answer {
        if !self.is_open() {
            return Ok(None);
        }
        if let Some((action, failure)) =
            decide(&look(modules.core, modules.preferences, self.version, now))
        {
            modules.core.dispatch(action).map_err(|error| {
                tracing::warn!(%error, "a settings intent failed");
                failure
            })?;
        }
        Ok(self.answer(modules.core, modules.preferences, now))
    }

    /// The screen as it stands, taken as shown; `None` while closed.
    fn answer(
        &mut self,
        core: &Core,
        preferences: &Preferences,
        now: i64,
    ) -> Option<SettingsScreen> {
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        **shown = look(core, preferences, self.version, now);
        Some((**shown).clone())
    }
}

fn look(core: &Core, preferences: &Preferences, version: &'static str, now: i64) -> SettingsScreen {
    let now = DateTime::from_timestamp(now, 0).unwrap_or_default();
    screen(&core.settings(), preferences, version, now)
}

fn screen(
    settings: &SettingsView,
    preferences: &Preferences,
    version: &'static str,
    now: DateTime<Utc>,
) -> SettingsScreen {
    let paired = settings.device_id;
    let modes = offered_modes(settings.bypass_allowed)
        .into_iter()
        .map(|mode| ModeChoice {
            mode,
            label: mode_label(mode),
            detail: mode_detail(mode),
            needs_confirmation: mode_needs_confirmation(mode),
            current: settings.default_mode == Some(mode),
        })
        .collect();
    let not_paired = || "not paired".to_owned();
    SettingsScreen {
        modes,
        default_mode: settings.default_mode,
        default_mode_label: wording::default_mode(settings.default_mode, settings.bypass_allowed),
        safety_check: settings.default_safety_check,
        rules: settings.safety_rules.iter().map(trusted).collect(),
        rules_note: wording::rules_note(settings.safety_rules.is_empty()),
        notifications: wording::notifications(preferences.notifications()),
        stay_connected: preferences.stay_connected(),
        blob_policy: settings.blob_policy,
        server: settings
            .server_address
            .as_ref()
            .map_or_else(not_paired, ToString::to_string),
        server_addresses: paired.map(|_| wording::server_addresses(settings.other_addresses.len())),
        device: paired.map_or_else(not_paired, |id| id.0.to_string()),
        fingerprint: settings.server_fingerprint.map(|f| f.to_string()),
        login_expiry: paired.map(|_| expiry_label(settings.login.expires, now)),
        login: paired.map(|_| login::panel(&settings.login, now)),
        version,
    }
}

fn trusted(rule: &SafetyRuleView) -> TrustedCommand {
    TrustedCommand {
        words: rule.words.clone(),
        label: rule.words.join(" "),
        can_remove: rule.on && rule.pending.is_none(),
        pending: rule.pending.as_ref().map(wording::rule_change),
        refused: rule
            .pending
            .as_ref()
            .filter(|change| matches!(change.outgoing, Outgoing::Failed(_)))
            .map(|change| change.command),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{LoginFlowId, LoginStartResult};
    use skywave_replica::{
        DeviceId, FailReason, PairedCredentials, PairedLink, PendingSafetyRule, Request, Seam,
        SessionId, TransportError,
    };

    use super::*;

    const NOW: i64 = 1_794_000_000;
    const VERSION: &str = "0.1.0 (2391c1d)";

    /// A paired, online core with no engine, and the page over it, open for
    /// visit 1.
    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        preferences: Preferences,
        page: SettingsPage,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open_detached(dir.path()).unwrap();
            let seam = core.seam();
            let credentials = PairedCredentials {
                device_id: DeviceId::new(),
                device_key_pem: "KEY".into(),
                device_cert_pem: "CERT".into(),
                ca_cert_pem: "CA".into(),
            };
            seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
                .unwrap();
            seam.set_link(PairedLink::Online { latency_ms: 5 });
            while seam.next_request().is_some() {}
            let mut fixture = Fixture {
                preferences: Preferences::open(core.db(), dir.path(), true),
                _dir: dir,
                core,
                seam,
                page: SettingsPage::new(VERSION),
            };
            fixture.call(|page, modules| {
                Ok(Some(page.open(1, modules.core, modules.preferences, NOW)))
            });
            fixture
        }

        fn try_call(
            &mut self,
            op: impl FnOnce(&mut SettingsPage, SettingsModules<'_>) -> Answer,
        ) -> Answer {
            let modules = SettingsModules {
                core: &mut self.core,
                preferences: &mut self.preferences,
            };
            op(&mut self.page, modules)
        }

        fn call(
            &mut self,
            op: impl FnOnce(&mut SettingsPage, SettingsModules<'_>) -> Answer,
        ) -> SettingsScreen {
            self.try_call(op).unwrap().unwrap()
        }

        fn switch_stay_connected(
            &mut self,
            on: bool,
        ) -> Result<Option<StayConnectedAnswer>, SettingsPageError> {
            let modules = SettingsModules {
                core: &mut self.core,
                preferences: &mut self.preferences,
            };
            self.page.set_stay_connected(on, modules, NOW)
        }

        /// Trusts `ls`, as a session page would.
        fn trust_ls(&mut self) {
            let rule = Action::SetSafetyRule {
                session_id: SessionId::new(),
                words: vec!["ls".into()],
                on: true,
            };
            self.core.dispatch(rule).unwrap();
        }
    }

    #[test]
    fn a_paired_device_shows_its_server_and_the_defaults() {
        let mut f = Fixture::new();
        let screen =
            f.call(|page, modules| Ok(Some(page.open(2, modules.core, modules.preferences, NOW))));
        assert_eq!(screen.server, "srv:7443");
        assert_eq!(
            screen.server_addresses.as_deref(),
            Some("Switch or add an address")
        );
        assert_eq!(screen.login_expiry.as_deref(), Some("no expiry reported"));
        assert_eq!(screen.notifications, "On");
        assert_eq!(screen.stay_connected, Some(false));
        assert!(screen.modes.iter().all(|choice| !choice.current));
    }

    #[test]
    fn the_new_session_defaults_and_the_policy_are_set() {
        let mut f = Fixture::new();
        let plan = Some(PermissionMode::Plan);
        let screen = f.call(|page, modules| page.set_default_mode(plan, modules, NOW));
        assert_eq!(screen.default_mode, plan);
        let current = |choice: &&ModeChoice| choice.current;
        assert_eq!(
            screen.modes.iter().find(current).map(|c| c.mode),
            plan,
            "{screen:?}"
        );
        let on = f.call(|page, modules| page.set_safety_check(true, modules, NOW));
        assert!(on.safety_check);
        let eager = f.call(|page, modules| page.set_blob_policy(BlobPolicy::Eager, modules, NOW));
        assert_eq!(eager.blob_policy, BlobPolicy::Eager);
    }

    /// The server says nothing of bypass, so it is not offered.
    #[test]
    fn a_mode_not_offered_changes_nothing() {
        let mut f = Fixture::new();
        let bypass = Some(PermissionMode::Bypass);
        let screen = f.call(|page, modules| page.set_default_mode(bypass, modules, NOW));
        assert_eq!(screen.default_mode, None);
    }

    #[test]
    fn an_unpaired_device_has_no_server_to_show() {
        let f = Fixture::new();
        let mut settings = f.core.settings();
        settings.device_id = None;
        settings.server_address = None;
        let now = DateTime::from_timestamp(NOW, 0).unwrap();
        let shown = screen(&settings, &f.preferences, VERSION, now);
        assert_eq!(shown.server, "not paired");
        assert_eq!(shown.device, "not paired");
        assert_eq!(shown.server_addresses, None);
        assert_eq!(shown.login_expiry, None);
        assert_eq!(shown.login, None);
    }

    /// The default itself stays bypass, for a server that allows it.
    #[test]
    fn bypass_is_offered_only_where_the_server_allows_it() {
        let f = Fixture::new();
        let bypass = Some(PermissionMode::Bypass);
        let mut settings = f.core.settings();
        settings.default_mode = bypass;
        let now = DateTime::from_timestamp(NOW, 0).unwrap();
        for allowed in [false, true] {
            settings.bypass_allowed = allowed;
            let shown = screen(&settings, &f.preferences, VERSION, now);
            assert_eq!(shown.default_mode, bypass);
            let current = shown.modes.iter().find(|choice| choice.current);
            assert_eq!(current.map(|c| c.mode), bypass.filter(|_| allowed));
        }
    }

    #[test]
    fn a_trusted_command_says_where_a_change_to_it_stands() {
        let command = CommandId::new();
        let shown = |on, change: Option<(bool, Outgoing)>| {
            trusted(&SafetyRuleView {
                words: vec!["git".into(), "commit".into()],
                session_id: SessionId::new(),
                on,
                pending: change.map(|(on, outgoing)| PendingSafetyRule {
                    command,
                    on,
                    outgoing,
                }),
            })
        };
        let logged = shown(true, None);
        assert_eq!(logged.label, "git commit");
        assert!(logged.can_remove);
        assert_eq!((logged.pending, logged.refused), (None, None));

        let removing = shown(true, Some((false, Outgoing::Queued)));
        assert!(!removing.can_remove, "asked for already");
        assert_eq!(removing.pending.as_deref(), Some("removing"));
        assert_eq!(removing.refused, None);

        let failed = Outgoing::Failed(FailReason::Undeliverable);
        assert_eq!(shown(false, Some((true, failed))).refused, Some(command));
    }

    #[test]
    fn a_rule_only_on_its_way_cannot_be_removed() {
        let mut f = Fixture::new();
        f.trust_ls();
        let screen = f.call(|page, modules| page.stop_trusting(&["ls".into()], modules, NOW));
        assert_eq!(screen.rules[0].pending.as_deref(), Some("adding"));
        assert!(!screen.rules[0].can_remove);
        assert!(
            screen.rules_note.starts_with("In every session"),
            "{screen:?}"
        );
        assert_eq!(f.seam.pending_outbox().unwrap().len(), 1);
    }

    #[test]
    fn a_refused_write_says_nothing_was_changed() {
        let mut f = Fixture::new();
        f.core.db().refuse_writes().unwrap();
        let refused = f.try_call(|page, modules| page.set_safety_check(true, modules, NOW));
        assert_eq!(refused, Err(SettingsPageError::NotSaved));
        let refused = f.switch_stay_connected(true);
        assert_eq!(refused, Err(PreferencesError::NotSaved.into()));
        assert_eq!(f.preferences.stay_connected(), Some(false));
    }

    #[test]
    fn switching_stay_connected_asks_the_service_to_follow() {
        let mut f = Fixture::new();
        let on = f.switch_stay_connected(true).unwrap().unwrap();
        assert_eq!(on.screen.stay_connected, Some(true));
        assert_eq!(on.service, Some(ServiceAsk::Run));
        let off = f.switch_stay_connected(false).unwrap().unwrap();
        assert_eq!(off.service, Some(ServiceAsk::Stop));
    }

    #[test]
    fn a_login_goes_on_over_a_close_and_takes_only_offered_steps() {
        let mut f = Fixture::new();
        let hello = |f: &mut Fixture| f.call(|page, modules| page.start_login(modules, NOW));
        // The server offers no login from a device yet.
        assert_eq!(hello(&mut f).login.unwrap().state, LoginState::Idle);
        assert!(f.seam.next_request().is_none());

        f.core.dispatch(Action::StartAgentLogin).unwrap();
        let Some(Request::LoginStart { req }) = f.seam.next_request() else {
            panic!("no login asked for");
        };
        f.page.close(1);
        f.seam.login_started(
            req,
            Ok(LoginStartResult::Open {
                flow: LoginFlowId::random(),
                url: "https://example.test/login".into(),
            }),
        );
        let screen =
            f.call(|page, modules| Ok(Some(page.open(2, modules.core, modules.preferences, NOW))));
        assert_eq!(screen.login.unwrap().state, LoginState::Open);
        let code = LoginCode::new("a#b");
        let screen = f.call(|page, modules| page.finish_login(code, modules, NOW));
        assert_eq!(screen.login.unwrap().state, LoginState::Finishing);
        let Some(Request::LoginFinish { req, finish }) = f.seam.next_request() else {
            panic!("no code sent");
        };
        assert_eq!(finish.code, "a#b");
        f.seam
            .login_finished(req, Err(TransportError::Unreachable("cut".into())))
            .unwrap();
        let screen = f.call(|page, modules| page.retry_login(modules, NOW));
        assert_eq!(screen.login.unwrap().state, LoginState::Finishing);
        let Some(Request::LoginFinish { finish: again, .. }) = f.seam.next_request() else {
            panic!("the code was not sent again");
        };
        assert_eq!(again, finish);
        let screen = f.call(|page, modules| page.dismiss_login(modules, NOW));
        assert_eq!(screen.login.unwrap().state, LoginState::Idle);
    }

    #[test]
    fn only_its_own_close_ends_it_and_closed_it_changes_nothing() {
        let mut f = Fixture::new();
        f.call(|page, modules| Ok(Some(page.open(2, modules.core, modules.preferences, NOW))));
        f.page.close(1);
        assert!(f.page.is_open());
        f.page.close(2);
        let closed = f.try_call(|page, modules| page.set_safety_check(true, modules, NOW));
        assert_eq!(closed, Ok(None));
        assert!(!f.core.settings().default_safety_check);
    }

    #[test]
    fn a_login_page_that_did_not_open_says_why_while_open() {
        let mut f = Fixture::new();
        assert_eq!(
            f.page.login_not_opened(None),
            Err(SettingsPageError::NoAppForLogin)
        );
        f.page.close(1);
        assert_eq!(f.page.login_not_opened(Some("denied".into())), Ok(None));
    }

    #[test]
    fn a_change_elsewhere_is_shown_once() {
        let mut f = Fixture::new();
        let synced = |f: &mut Fixture| {
            f.try_call(|page, modules| Ok(page.synced(modules.core, modules.preferences, NOW)))
                .unwrap()
        };
        assert_eq!(synced(&mut f), None);
        f.trust_ls();
        assert_eq!(synced(&mut f).unwrap().rules.len(), 1);
        assert_eq!(synced(&mut f), None);
    }
}

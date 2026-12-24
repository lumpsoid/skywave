//! The settings page's mapping: intents to calls of its controller, and its
//! screen to [`SettingsShown`].

use skywave_pages::pages::settings::{
    LoginPanel, LoginState, ModeChoice, SettingsModules, SettingsPage, SettingsPageError,
    SettingsScreen, StayConnectedAnswer, TrustedCommand,
};
use skywave_replica::{BlobPolicy, LoginCode};

use super::forward::PageIntent;
use super::{Clock, Out, Shared, stay_connected};
use crate::intents::{self, permission_mode};
use crate::screen::mode_view;
use crate::signals::{
    BlobPolicyView, DefaultModeView, LoginFlowState, LoginPanelView, PastedCode, SettingsIntent,
    SettingsShown, TrustedCommandView,
};

impl PageIntent for SettingsIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            SettingsIntent::Open { epoch, .. } => Some(*epoch),
            SettingsIntent::Close { .. }
            | SettingsIntent::SetDefaultMode { .. }
            | SettingsIntent::SetSafetyCheck { .. }
            | SettingsIntent::SetBlobPolicy { .. }
            | SettingsIntent::StopTrusting { .. }
            | SettingsIntent::DismissChange { .. }
            | SettingsIntent::SetStayConnected { .. }
            | SettingsIntent::StartLogin
            | SettingsIntent::FinishLogin { .. }
            | SettingsIntent::RetryLogin
            | SettingsIntent::DismissLogin
            | SettingsIntent::LoginNotOpened { .. } => None,
        }
    }
}

/// Answers one settings intent with the page's screen, or its failure.
/// Nothing while the page is closed. Stay connected, once stored, also
/// sends what the page asks of the background service.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut SettingsPage,
    intent: SettingsIntent,
    clock: Clock,
) -> Vec<Out> {
    let screen = match intent {
        SettingsIntent::Open { epoch: _, visit } => clock.run(|now| {
            let opened = page.open(visit, &shared.core, &shared.preferences, now);
            Ok::<_, SettingsPageError>(Some(opened))
        }),
        SettingsIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        SettingsIntent::SetDefaultMode { mode } => {
            clock.run(|now| page.set_default_mode(mode.map(permission_mode), modules(shared), now))
        }
        SettingsIntent::SetSafetyCheck { on } => {
            clock.run(|now| page.set_safety_check(on, modules(shared), now))
        }
        SettingsIntent::SetBlobPolicy { policy } => {
            clock.run(|now| page.set_blob_policy(policy.into(), modules(shared), now))
        }
        SettingsIntent::StopTrusting { words } => {
            clock.run(|now| page.stop_trusting(&words, modules(shared), now))
        }
        SettingsIntent::DismissChange { command_id } => intents::id("command", &command_id)
            .and_then(|command| {
                clock.run(|now| page.dismiss_change(command, modules(shared), now))
            }),
        SettingsIntent::SetStayConnected { on } => {
            let switched = clock.run(|now| page.set_stay_connected(on, modules(shared), now));
            let (screen, service) = match switched {
                Ok(Some(StayConnectedAnswer { screen, service })) => (Ok(Some(screen)), service),
                Ok(None) => (Ok(None), None),
                Err(message) => (Err(message), None),
            };
            let mut outs: Vec<Out> = answer(screen).into_iter().collect();
            outs.extend(service.map(stay_connected::service));
            return outs;
        }
        SettingsIntent::StartLogin => clock.run(|now| page.start_login(modules(shared), now)),
        SettingsIntent::FinishLogin {
            code: PastedCode { text },
        } => clock.run(|now| page.finish_login(LoginCode::new(text), modules(shared), now)),
        SettingsIntent::RetryLogin => clock.run(|now| page.retry_login(modules(shared), now)),
        SettingsIntent::DismissLogin => clock.run(|now| page.dismiss_login(modules(shared), now)),
        SettingsIntent::LoginNotOpened { reason } => page
            .login_not_opened(reason)
            .map_err(|error| error.to_string()),
    };
    answer(screen).into_iter().collect()
}

/// The settings if the replica's change, a preference's, or the time passed
/// changed them. `None` while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut SettingsPage, clock: Clock) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    let (core, preferences) = (&shared.core, &shared.preferences);
    answer(clock.run(|now| Ok::<_, SettingsPageError>(page.synced(core, preferences, now))))
}

fn modules(shared: &mut Shared) -> SettingsModules<'_> {
    SettingsModules {
        core: &mut shared.core,
        preferences: &mut shared.preferences,
    }
}

fn answer(screen: Result<Option<SettingsScreen>, String>) -> Option<Out> {
    let shown = match screen {
        Ok(screen) => shown(screen?),
        Err(message) => SettingsShown::Failed { message },
    };
    Some(Out::Settings(shown))
}

fn shown(screen: SettingsScreen) -> SettingsShown {
    SettingsShown::Settings {
        modes: screen.modes.into_iter().map(mode_choice).collect(),
        default_mode: screen.default_mode.map(mode_view),
        default_mode_label: screen.default_mode_label,
        safety_check: screen.safety_check,
        rules: screen.rules.into_iter().map(trusted).collect(),
        rules_note: screen.rules_note.to_owned(),
        notifications_label: screen.notifications.to_owned(),
        stay_connected: screen.stay_connected,
        blob_policy: screen.blob_policy.into(),
        blob_policy_label: screen.blob_policy_label.to_owned(),
        server: screen.server,
        server_addresses: screen.server_addresses,
        device: screen.device,
        fingerprint: screen.fingerprint,
        login_expiry: screen.login_expiry,
        login: screen.login.map(login_panel),
        version: screen.version.to_owned(),
    }
}

fn mode_choice(choice: ModeChoice) -> DefaultModeView {
    DefaultModeView {
        mode: mode_view(choice.mode),
        label: choice.label.to_owned(),
        detail: choice.detail.to_owned(),
        needs_confirmation: choice.needs_confirmation,
        current: choice.current,
    }
}

fn trusted(command: TrustedCommand) -> TrustedCommandView {
    TrustedCommandView {
        words: command.words,
        label: command.label,
        can_remove: command.can_remove,
        pending: command.pending,
        refused: command.refused.map(|id| id.0.to_string()),
    }
}

fn login_panel(panel: LoginPanel) -> LoginPanelView {
    LoginPanelView {
        offered: panel.offered,
        start_label: panel.start_label.to_owned(),
        state: panel.state.into(),
        url: panel.url,
        lines: panel.lines,
        can_start: panel.can_start,
        can_finish: panel.can_finish,
        can_retry: panel.can_retry,
        can_dismiss: panel.can_dismiss,
    }
}

impl From<LoginState> for LoginFlowState {
    fn from(state: LoginState) -> LoginFlowState {
        match state {
            LoginState::Idle => LoginFlowState::Idle,
            LoginState::Starting => LoginFlowState::Starting,
            LoginState::Open => LoginFlowState::Open,
            LoginState::Finishing => LoginFlowState::Finishing,
            LoginState::NoAnswer => LoginFlowState::NoAnswer,
            LoginState::LoggedIn => LoginFlowState::LoggedIn,
            LoginState::Failed => LoginFlowState::Failed,
        }
    }
}

impl From<BlobPolicy> for BlobPolicyView {
    fn from(policy: BlobPolicy) -> BlobPolicyView {
        match policy {
            BlobPolicy::Eager => BlobPolicyView::Eager,
            BlobPolicy::OnDemand => BlobPolicyView::OnDemand,
        }
    }
}

impl From<BlobPolicyView> for BlobPolicy {
    fn from(policy: BlobPolicyView) -> BlobPolicy {
        match policy {
            BlobPolicyView::Eager => BlobPolicy::Eager,
            BlobPolicyView::OnDemand => BlobPolicy::OnDemand,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_pages::preferences::PreferencesError;
    use skywave_replica::{Action, LinkReport, OwnerRequest, PairedLink, SessionId};

    use super::super::tests::{Replica, Synced, hello, linked, next_request};
    use super::super::{Request, Worker};
    use super::*;
    use crate::signals::{
        NotificationSwitchView, NotificationsIntent, PermissionModeView, PlatformEffect,
    };

    const OPEN: SettingsIntent = SettingsIntent::Open { epoch: 0, visit: 1 };

    fn answer(worker: &mut Worker, intent: SettingsIntent) -> Vec<Out> {
        worker.answer(Request::Settings(intent))
    }

    /// The first settings among `outs`.
    fn settings(outs: Vec<Out>) -> SettingsShown {
        let shown = outs.into_iter().find_map(|out| match out {
            Out::Settings(shown) => Some(shown),
            _ => None,
        });
        shown.expect("the settings")
    }

    fn login(shown: SettingsShown) -> LoginPanelView {
        match shown {
            SettingsShown::Settings { login, .. } => login.unwrap(),
            other @ SettingsShown::Failed { .. } => panic!("{other:?}"),
        }
    }

    #[test]
    fn each_default_is_set_and_shown() {
        let mut worker = Synced::new().worker;
        answer(&mut worker, OPEN);
        let plan = Some(PermissionModeView::Plan);
        answer(&mut worker, SettingsIntent::SetDefaultMode { mode: plan });
        answer(&mut worker, SettingsIntent::SetSafetyCheck { on: true });
        let policy = BlobPolicyView::Eager;
        let outs = answer(&mut worker, SettingsIntent::SetBlobPolicy { policy });
        let SettingsShown::Settings {
            default_mode,
            safety_check,
            blob_policy,
            version,
            ..
        } = settings(outs)
        else {
            panic!("failed");
        };
        assert_eq!((default_mode, safety_check), (plan, true));
        assert_eq!(blob_policy, policy);
        assert_eq!(version, skywave_version::VERSION);
    }

    #[test]
    fn a_refused_write_and_a_malformed_id_go_out_as_failed() {
        let mut synced = Synced::new();
        answer(&mut synced.worker, OPEN);
        let command_id = "nope".to_owned();
        let outs = answer(
            &mut synced.worker,
            SettingsIntent::DismissChange { command_id },
        );
        let message = "not a command id: \"nope\"".to_owned();
        assert_eq!(settings(outs), SettingsShown::Failed { message });
        synced.replica.core.db().refuse_writes().unwrap();
        let outs = answer(
            &mut synced.worker,
            SettingsIntent::SetSafetyCheck { on: true },
        );
        let message = SettingsPageError::NotSaved.to_string();
        assert_eq!(settings(outs), SettingsShown::Failed { message });
    }

    #[test]
    fn a_login_page_that_did_not_open_goes_out_as_failed() {
        let mut worker = Synced::new().worker;
        answer(&mut worker, OPEN);
        let reason = Some("denied".to_owned());
        let outs = answer(&mut worker, SettingsIntent::LoginNotOpened { reason });
        let message =
            "The login page did not open on this device: denied. Copy its address instead."
                .to_owned();
        assert_eq!(settings(outs), SettingsShown::Failed { message });
    }

    #[test]
    fn an_open_page_follows_the_replica_and_the_switches() {
        let mut synced = Synced::new();
        answer(&mut synced.worker, OPEN);
        let trust = Action::SetSafetyRule {
            session_id: SessionId::new(),
            words: vec!["ls".into()],
            on: true,
        };
        synced.replica.core.dispatch(trust).unwrap();
        let SettingsShown::Settings { rules, .. } = settings(synced.worker.answer(next_request()))
        else {
            panic!("failed");
        };
        assert_eq!(rules[0].pending.as_deref(), Some("adding"));
        let same = synced
            .worker
            .answer(Request::Owner(OwnerRequest::OutboxChanged));
        assert_eq!(same, [], "nothing changed since");

        for intent in [
            NotificationsIntent::Open { epoch: 0, visit: 1 },
            NotificationsIntent::Turn {
                which: NotificationSwitchView::Idle,
                on: false,
            },
        ] {
            let outs = synced.worker.answer(Request::Notifications(intent));
            if let Some(Out::Settings(shown)) =
                outs.iter().find(|out| matches!(out, Out::Settings(_)))
            {
                assert!(matches!(
                    shown,
                    SettingsShown::Settings { notifications_label, .. }
                        if notifications_label == "Some off"
                ));
                return;
            }
        }
        panic!("the switch did not reach the settings");
    }

    #[test]
    fn a_login_starts_where_the_server_offers_it() {
        let mut synced = Synced::new();
        answer(&mut synced.worker, OPEN);
        let offered = LinkReport::Hello(skywave_proto::HelloResponse {
            agent_login_offered: true,
            ..hello()
        });
        synced.worker.answer(linked(offered));
        let online = LinkReport::Shown(PairedLink::Online { latency_ms: 5 });
        synced.worker.answer(linked(online));
        let outs = answer(&mut synced.worker, SettingsIntent::StartLogin);
        assert_eq!(login(settings(outs)).state, LoginFlowState::Starting);
        let outs = answer(&mut synced.worker, SettingsIntent::DismissLogin);
        assert_eq!(login(settings(outs)).state, LoginFlowState::Idle);
    }

    #[test]
    fn stay_connected_once_stored_asks_for_the_service() {
        let replica = Replica::new();
        let mut worker = replica.worker_with(Clock::WALL, true);
        let set = |on| SettingsIntent::SetStayConnected { on };
        assert_eq!(answer(&mut worker, set(true)), [], "closed");
        answer(&mut worker, OPEN);
        let outs = answer(&mut worker, set(true));
        let run = Out::Effect(PlatformEffect::BackgroundService { run: true });
        assert_eq!(outs.last(), Some(&run));
        replica.core.db().refuse_writes().unwrap();
        let message = PreferencesError::NotSaved.to_string();
        assert_eq!(
            answer(&mut worker, set(false)),
            [Out::Settings(SettingsShown::Failed { message })],
            "and the service is left"
        );
    }

    /// The hub logs intents with their `Debug`.
    #[test]
    fn a_pasted_login_code_never_shows_in_a_settings_intent() {
        let secret = "sk-secret-code-4711";
        let code = PastedCode {
            text: secret.into(),
        };
        let intent = SettingsIntent::FinishLogin { code };
        assert!(!format!("{intent:?}").contains(secret));
        assert!(format!("{intent:?}").contains("FinishLogin"));
    }

    #[test]
    fn closing_answers_nothing() {
        let mut worker = Synced::new().worker;
        answer(&mut worker, OPEN);
        assert_eq!(answer(&mut worker, SettingsIntent::Close { visit: 1 }), []);
        assert_eq!(answer(&mut worker, SettingsIntent::StartLogin), []);
    }
}

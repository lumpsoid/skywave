//! Logging the server's agent in from this device, as the settings page shows
//! it.

use chrono::{DateTime, Utc};
use skywave_present::login::{flow_lines, start_label};
use skywave_present::text::{clean, clean_line};
use skywave_replica::{LoginFlowView, LoginOutcome, LoginView};

/// The login's button and, once one is started, the panel under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPanel {
    /// The server lets a device log its agent in, so the button is there.
    pub offered: bool,
    pub start_label: &'static str,
    pub state: LoginState,
    /// The page to log in at, to open or copy.
    pub url: Option<String>,
    /// Where the login stands; empty with nothing to say.
    pub lines: Vec<String>,
    /// A start would start one: offered, and no answer is waited for.
    pub can_start: bool,
    /// A pasted code would be sent.
    pub can_finish: bool,
    /// The unanswered code can be sent again.
    pub can_retry: bool,
    /// There is a login to forget.
    pub can_dismiss: bool,
}

/// Where the login stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginState {
    /// None started, or the last one dismissed.
    Idle,
    Starting,
    /// Waiting for the pasted code.
    Open,
    /// The code is on its way.
    Finishing,
    /// The code got no answer.
    NoAnswer,
    LoggedIn,
    /// Ended without logging in.
    Failed,
}

pub(super) fn panel(login: &LoginView, now: DateTime<Utc>) -> LoginPanel {
    let (state, url) = match &login.flow {
        LoginFlowView::Idle => (LoginState::Idle, None),
        LoginFlowView::Starting => (LoginState::Starting, None),
        LoginFlowView::Open { url, .. } => (LoginState::Open, Some(url)),
        LoginFlowView::Finishing { url } => (LoginState::Finishing, Some(url)),
        LoginFlowView::NoAnswer { url, .. } => (LoginState::NoAnswer, Some(url)),
        LoginFlowView::Done(LoginOutcome::LoggedIn) => (LoginState::LoggedIn, None),
        LoginFlowView::Done(
            LoginOutcome::Busy
            | LoginOutcome::Unavailable
            | LoginOutcome::NoFlow
            | LoginOutcome::Offline
            | LoginOutcome::Failed(_),
        ) => (LoginState::Failed, None),
    };
    LoginPanel {
        offered: login.offered,
        start_label: start_label(login, now),
        state,
        url: url.map(|url| clean_line(url)),
        // Server text among them (a failure's words): its breaks become
        // spaces, so each stays one line and keeps its advice at the end.
        lines: flow_lines(login, now)
            .iter()
            .map(|line| clean(&line.replace(['\r', '\n'], " ")))
            .collect(),
        // A start while one is on its way, or while a code is, would only
        // drop that answer.
        can_start: login.offered && !matches!(state, LoginState::Starting | LoginState::Finishing),
        can_finish: state == LoginState::Open,
        can_retry: state == LoginState::NoAnswer,
        can_dismiss: state != LoginState::Idle,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::LoginNoAnswer;

    use super::*;

    fn shown(offered: bool, flow: LoginFlowView) -> LoginPanel {
        let login = LoginView {
            offered,
            logged_out: true,
            expires: None,
            flow,
        };
        panel(&login, DateTime::from_timestamp(1_794_000_000, 0).unwrap())
    }

    #[test]
    fn a_login_starts_only_where_the_server_offers_it() {
        assert!(shown(true, LoginFlowView::Idle).can_start);
        let not = shown(false, LoginFlowView::Idle);
        assert!(!not.offered && !not.can_start);
    }

    #[test]
    fn a_login_still_good_can_be_renewed() {
        let login = LoginView {
            offered: true,
            logged_out: false,
            expires: None,
            flow: LoginFlowView::Idle,
        };
        let shown = panel(&login, DateTime::from_timestamp(1_794_000_000, 0).unwrap());
        assert!(shown.can_start);
        assert_eq!(shown.start_label, "Renew");
    }

    #[test]
    fn each_state_offers_its_steps() {
        let url = || "https://example.test/login".to_owned();
        let failed = LoginOutcome::Failed("refused\nsecond line".into());
        let no_answer = LoginFlowView::NoAnswer {
            url: url(),
            why: LoginNoAnswer::Offline,
        };
        let open = LoginFlowView::Open {
            url: url(),
            refused: None,
        };
        // A URL shows from the open login to its unanswered code.
        let with_url = [
            LoginState::Open,
            LoginState::Finishing,
            LoginState::NoAnswer,
        ];
        // The state, then start, finish, retry, dismiss.
        for (flow, state, steps) in [
            (
                LoginFlowView::Idle,
                LoginState::Idle,
                [true, false, false, false],
            ),
            (
                LoginFlowView::Starting,
                LoginState::Starting,
                [false, false, false, true],
            ),
            (open, LoginState::Open, [true, true, false, true]),
            (
                LoginFlowView::Finishing { url: url() },
                LoginState::Finishing,
                [false, false, false, true],
            ),
            (no_answer, LoginState::NoAnswer, [true, false, true, true]),
            (
                LoginFlowView::Done(LoginOutcome::LoggedIn),
                LoginState::LoggedIn,
                [true, false, false, true],
            ),
            (
                LoginFlowView::Done(failed.clone()),
                LoginState::Failed,
                [true, false, false, true],
            ),
        ] {
            let p = shown(true, flow);
            assert_eq!(p.state, state);
            assert_eq!(p.url, with_url.contains(&state).then(url), "{state:?}");
            assert_eq!(
                [p.can_start, p.can_finish, p.can_retry, p.can_dismiss],
                steps,
                "{state:?}"
            );
        }
        assert_eq!(
            shown(true, LoginFlowView::Done(failed)).lines,
            ["login failed: refused second line · start again"]
        );
    }
}

//! A session's info page: what the session is, its agent's conversations, the
//! usage limits of the agent's account, what its turns took, how its agent is
//! set and every subagent it ran.
//!
//! All of it is the replica's, so the page reads offline. Only the limits are
//! asked for.

use skywave_present::session_info::{self as wording, Field};
use skywave_present::text::clean_line;
use skywave_replica::{Core, SessionId, SessionInfoView};

pub use skywave_present::session_info::{
    ConversationRow, NO_CONVERSATION, NO_SUBAGENTS, Section, SubagentRow,
};

use crate::usage_limits::{self, Limits};

/// What the page shows of its session.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionInfoScreen {
    pub session: SessionId,
    /// Each context's agent conversation, in the session's order. One without
    /// an id yet reads [`NO_CONVERSATION`].
    pub conversations: Vec<ConversationRow>,
    /// The session, its usage, its agent and its models, in that order; no
    /// models while no turn reported usage.
    pub sections: Vec<Section>,
    pub limits: Limits,
    /// In the order they were launched, nested ones included. Without any the
    /// page says [`NO_SUBAGENTS`].
    pub subagents: Vec<SubagentRow>,
}

/// Why the page has nothing new to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SessionInfoPageError {
    #[error("This session is no longer on this device.")]
    Gone,
    #[error("This session could not be read from this device's storage. Open the page again.")]
    Storage,
}

/// The shared modules a session info operation writes, lent for one call.
pub struct SessionInfoModules<'a> {
    pub core: &'a mut Core,
}

/// The session info page.
#[derive(Debug, Default)]
pub struct SessionInfoPage {
    state: State,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Closed,
    Open {
        /// The `Open` that showed the page; only its own `Close` ends it.
        visit: u32,
        session: SessionId,
        /// The last answer given.
        shown: Box<Result<SessionInfoScreen, SessionInfoPageError>>,
    },
}

impl SessionInfoPage {
    /// Opens the page for `visit` on `session`. Asks for the usage limits only
    /// when none are stored. Fails if the replica does not hold the session.
    pub fn open(
        &mut self,
        visit: u32,
        session: SessionId,
        modules: SessionInfoModules<'_>,
        now: i64,
    ) -> Result<SessionInfoScreen, SessionInfoPageError> {
        modules.core.open_usage_limits();
        let screen = look(session, modules.core, now);
        self.state = State::Open {
            visit,
            session,
            shown: Box::new(screen.clone()),
        };
        screen
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing.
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

    /// The session the page is open on; `None` while closed. All its screen
    /// shows of the replica is of that session or the usage limits, which touch
    /// every session, so a change that did not touch it
    /// ([`Core::session_touched_since`]) moves nothing on it.
    pub fn open_on(&self) -> Option<SessionId> {
        match self.state {
            State::Open { session, .. } => Some(session),
            State::Closed => None,
        }
    }

    /// Asks for the usage limits again, keeping those shown until the answer.
    /// While they are asked for already, nothing changes. `None` while closed.
    pub fn refresh_limits(
        &mut self,
        modules: SessionInfoModules<'_>,
        now: i64,
    ) -> Option<Result<SessionInfoScreen, SessionInfoPageError>> {
        let State::Open { session, shown, .. } = &mut self.state else {
            return None;
        };
        usage_limits::refresh(modules.core);
        **shown = look(*session, modules.core, now);
        Some((**shown).clone())
    }

    /// The screen after the replica changed or time passed; `None` while
    /// closed, and when it is the one already shown.
    pub fn synced(
        &mut self,
        core: &Core,
        now: i64,
    ) -> Option<Result<SessionInfoScreen, SessionInfoPageError>> {
        let State::Open { session, shown, .. } = &mut self.state else {
            return None;
        };
        let next = look(*session, core, now);
        (**shown != next).then(|| {
            **shown = next.clone();
            next
        })
    }
}

fn look(
    session: SessionId,
    core: &Core,
    now: i64,
) -> Result<SessionInfoScreen, SessionInfoPageError> {
    let view = core
        .session_info(session)
        .map_err(|error| {
            tracing::warn!(session = %session.0, %error, "session info not read");
            SessionInfoPageError::Storage
        })?
        .ok_or(SessionInfoPageError::Gone)?;
    Ok(screen(&view, Limits::of(core, now)))
}

/// Names, directories, models and titles are the server's text.
fn screen(view: &SessionInfoView, limits: Limits) -> SessionInfoScreen {
    SessionInfoScreen {
        session: view.id,
        conversations: wording::conversation_rows(view)
            .into_iter()
            .map(|row| ConversationRow {
                label: clean_line(&row.label),
                conversation: row.conversation.as_deref().map(clean_line),
            })
            .collect(),
        sections: wording::sections(view)
            .into_iter()
            .map(|section| Section {
                title: section.title,
                fields: section.fields.into_iter().map(cleaned).collect(),
            })
            .collect(),
        limits,
        subagents: wording::subagents(view)
            .into_iter()
            .map(|row| SubagentRow {
                title: clean_line(&row.title),
                detail: row.detail.as_deref().map(clean_line),
                trail: clean_line(&row.trail),
                status: clean_line(&row.status),
                live: row.live,
            })
            .collect(),
    }
}

fn cleaned(field: Field) -> Field {
    Field {
        label: clean_line(&field.label),
        value: clean_line(&field.value),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::DateTime;
    use skywave_proto::{
        CallId, ContextId, Event, EventBatch, EventKind, ToolCall, ToolDisplay, ToolKind,
    };
    use skywave_replica::{
        Action, DeviceId, PairedCredentials, PairedLink, Request, Seam, Seq, TransportError,
    };

    use super::*;

    const NOW: i64 = 1_793_448_000;

    /// A paired, online core with no engine and one session in `/srv/work`,
    /// which no screen of the core shows; the page is closed.
    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        session: SessionId,
        page: SessionInfoPage,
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
            let fixture = Fixture {
                _dir: dir,
                core,
                seam,
                session: SessionId::new(),
                page: SessionInfoPage::default(),
            };
            fixture.log(EventKind::SessionCreated {
                workdir: "/srv/work".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            });
            fixture
        }

        fn log(&self, kind: EventKind) {
            let event = Event {
                session_id: self.session,
                at: DateTime::from_timestamp(NOW, 0).unwrap(),
                command_id: None,
                context: ContextId::first_of(self.session),
                kind,
            };
            self.seam
                .apply_events(&EventBatch {
                    from: Seq(self.seam.cursor().unwrap().0 + 1),
                    events: vec![event],
                })
                .unwrap();
        }

        fn subagent(&self, title: &str) {
            self.log(EventKind::ToolCall(ToolCall {
                call: Some(CallId::new()),
                parent: None,
                name: "Agent".into(),
                display: ToolDisplay {
                    kind: ToolKind::Subagent,
                    title: title.into(),
                    detail: None,
                    body: None,
                },
                input: None,
            }));
        }

        fn call<T>(
            &mut self,
            op: impl FnOnce(&mut SessionInfoPage, SessionInfoModules<'_>) -> T,
        ) -> T {
            op(
                &mut self.page,
                SessionInfoModules {
                    core: &mut self.core,
                },
            )
        }

        fn open(&mut self) -> SessionInfoScreen {
            let session = self.session;
            self.call(|page, modules| page.open(1, session, modules, NOW))
                .unwrap()
        }

        fn synced(&mut self) -> Option<SessionInfoScreen> {
            self.call(|page, modules| page.synced(modules.core, NOW))
                .map(Result::unwrap)
        }

        /// The ids of the limit reads asked for since the last call.
        fn asked(&self) -> Vec<u64> {
            std::iter::from_fn(|| self.seam.next_request())
                .filter_map(|request| match request {
                    Request::UsageLimits { req } => Some(req),
                    _ => None,
                })
                .collect()
        }
    }

    fn titles(screen: &SessionInfoScreen) -> Vec<&str> {
        screen.subagents.iter().map(|s| s.title.as_str()).collect()
    }

    #[test]
    fn it_shows_a_session_no_screen_of_the_core_has_loaded_and_follows_the_log() {
        let mut f = Fixture::new();
        f.subagent("find\nthe bug");
        f.log(EventKind::AgentConversation {
            conversation: "4db1-a".into(),
        });

        let shown = f.open();
        assert_eq!(shown.session, f.session);
        let sections: Vec<_> = shown.sections.iter().map(|s| s.title).collect();
        assert_eq!(sections, ["Session", "Usage", "Agent"]);
        assert_eq!(shown.sections[0].fields[1].value, "/srv/work");
        let [row] = &shown.conversations[..] else {
            panic!("expected one context, got {:?}", shown.conversations);
        };
        assert_eq!(
            (row.label.as_str(), row.conversation.as_deref()),
            ("start", Some("4db1-a"))
        );
        assert_eq!(shown.subagents.len(), 1);
        assert!(!titles(&shown)[0].contains('\n'), "{shown:?}");
        assert_eq!(f.synced(), None, "said once");

        f.subagent("late");
        assert_eq!(titles(&f.synced().unwrap())[1], "late");
    }

    #[test]
    fn it_reads_the_same_with_the_session_open_in_the_core() {
        let mut f = Fixture::new();
        f.subagent("find the bug");
        let shown = f.open();
        f.core.dispatch(Action::OpenSession(f.session)).unwrap();
        assert_eq!(f.open(), shown);
    }

    #[test]
    fn opening_asks_for_the_limits_and_a_second_refresh_asks_nothing() {
        let mut f = Fixture::new();
        let shown = f.open();
        assert_eq!(shown.limits.status.as_deref(), Some("Asking the agent…"));
        let asked = f.asked();
        assert_eq!(asked.len(), 1);
        f.call(|page, modules| page.refresh_limits(modules, NOW));
        assert!(f.asked().is_empty(), "asked for already");

        f.seam
            .usage_limits_answered(asked[0], Err(TransportError::Timeout))
            .unwrap();
        let failed = f.synced().unwrap().limits.status.unwrap();
        assert!(failed.starts_with("Could not read"), "{failed}");
        let again = f.call(|page, modules| page.refresh_limits(modules, NOW));
        assert_eq!(
            again.unwrap().unwrap().limits.status.as_deref(),
            Some("Asking the agent…")
        );
        assert_eq!(f.asked().len(), 1);
    }

    #[test]
    fn a_session_the_replica_does_not_hold_is_said_to_be_gone() {
        let mut f = Fixture::new();
        let unknown = SessionId::new();
        assert_eq!(
            f.call(|page, modules| page.open(1, unknown, modules, NOW)),
            Err(SessionInfoPageError::Gone)
        );
        assert_eq!(f.call(|page, modules| page.synced(modules.core, NOW)), None);
    }

    #[test]
    fn a_late_close_changes_nothing_and_a_closed_page_answers_nothing() {
        let mut f = Fixture::new();
        let session = f.session;
        f.open();
        f.call(|page, modules| page.open(2, session, modules, NOW))
            .unwrap();
        f.page.close(1);
        assert!(f.page.is_open());

        f.page.close(2);
        f.asked();
        f.subagent("late");
        assert_eq!(f.synced(), None);
        let refreshed = f.call(|page, modules| page.refresh_limits(modules, NOW));
        assert_eq!(refreshed, None);
        assert!(f.asked().is_empty());
    }
}

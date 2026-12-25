//! The usage limits page: the limits of the account the server's agent runs
//! as, one row per limit.
//!
//! The replica keeps the limits last read and the read under way, as a
//! session's info page shows them too. So the page reads offline.

use skywave_replica::Core;

use crate::usage_limits::{self, Limits};

/// The shared modules a usage limits operation writes, lent for one call.
pub struct UsageLimitsModules<'a> {
    pub core: &'a mut Core,
}

/// The usage limits page.
#[derive(Debug, Default)]
pub struct UsageLimitsPage {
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
        shown: Box<Limits>,
    },
}

impl UsageLimitsPage {
    /// Opens the page for `visit` on the limits last read. Asks for them only
    /// when none are stored.
    pub fn open(&mut self, visit: u32, modules: UsageLimitsModules<'_>, now: i64) -> Limits {
        modules.core.open_usage_limits();
        let screen = Limits::of(modules.core, now);
        self.state = State::Open {
            visit,
            shown: Box::new(screen.clone()),
        };
        screen
    }

    /// Closes the page if `visit` is the one it was opened for; a `Close` that
    /// comes after the next `Open` changes nothing. A read goes on, and its
    /// answer is stored.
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

    /// Asks for the limits again, keeping those shown until the answer. While
    /// they are asked for already, nothing changes. `None` while closed.
    pub fn refresh(&mut self, modules: UsageLimitsModules<'_>, now: i64) -> Option<Limits> {
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        usage_limits::refresh(modules.core);
        **shown = Limits::of(modules.core, now);
        Some((**shown).clone())
    }

    /// The screen after the replica changed or time passed; `None` while
    /// closed, and when it is the one already shown.
    pub fn synced(&mut self, core: &Core, now: i64) -> Option<Limits> {
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        let next = Limits::of(core, now);
        (**shown != next).then(|| {
            **shown = next.clone();
            next
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use chrono::{DateTime, Utc};
    use skywave_proto::{LimitSeverity, LimitWindow, UsageLimit, UsageLimitsResult};
    use skywave_replica::{
        DeviceId, LinkFailure, PairedCredentials, PairedLink, Request, Seam, TransportError,
    };

    use super::*;

    const NOW: i64 = 1_793_448_000;
    const EMPTY: &str = "No usage limits read yet.";

    /// A paired, online core with no engine, and the page over it.
    struct Fixture {
        _dir: tempfile::TempDir,
        core: Core,
        seam: Seam,
        page: UsageLimitsPage,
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
            Fixture {
                _dir: dir,
                core,
                seam,
                page: UsageLimitsPage::default(),
            }
        }

        fn call<T>(
            &mut self,
            op: impl FnOnce(&mut UsageLimitsPage, UsageLimitsModules<'_>) -> T,
        ) -> T {
            op(
                &mut self.page,
                UsageLimitsModules {
                    core: &mut self.core,
                },
            )
        }

        fn open(&mut self) -> Limits {
            self.call(|page, modules| page.open(1, modules, NOW))
        }

        fn refresh(&mut self) -> Limits {
            self.call(|page, modules| page.refresh(modules, NOW))
                .unwrap()
        }

        fn synced(&mut self) -> Option<Limits> {
            self.call(|page, modules| page.synced(modules.core, NOW))
        }

        /// The ids of the reads asked for since the last call.
        fn asked(&self) -> Vec<u64> {
            std::iter::from_fn(|| self.seam.next_request())
                .filter_map(|request| match request {
                    Request::UsageLimits { req } => Some(req),
                    _ => None,
                })
                .collect()
        }

        /// The agent answers the one read asked for: one weekly limit, read
        /// at [`NOW`].
        fn answer(&self, percent: u32) {
            let asked = self.asked();
            let [req] = asked[..] else {
                panic!("expected one read, got {asked:?}");
            };
            let read = UsageLimitsResult::Read {
                at: DateTime::from_timestamp(NOW, 0).unwrap(),
                limits: vec![UsageLimit {
                    window: LimitWindow::Weekly,
                    scope: Some("Fa\nble".into()),
                    percent: Some(percent),
                    severity: Some(LimitSeverity::Normal),
                    resets_at: None,
                }],
            };
            self.seam.usage_limits_answered(req, Ok(read)).unwrap();
        }
    }

    #[test]
    fn it_asks_when_none_are_stored_and_shows_the_answer() {
        let mut f = Fixture::new();
        let shown = f.open();
        assert_eq!(shown.status.as_deref(), Some("Asking the agent…"));
        assert_eq!((shown.read, shown.rows), (None, Vec::new()));
        assert_eq!(shown.empty.as_deref(), Some(EMPTY));

        f.answer(22);
        let shown = f.synced().unwrap();
        assert_eq!((shown.status, shown.empty), (None, None));
        assert!(shown.read.is_some_and(|read| read.starts_with("Read ")));
        let [row] = &shown.rows[..] else {
            panic!("expected one row, got {:?}", shown.rows);
        };
        assert_eq!(row.percent.as_deref(), Some("22%"));
        assert!(!row.label.contains('\n'), "{:?}", row.label);
        assert_eq!(f.synced(), None, "said once");

        f.page.close(1);
        assert_eq!(f.open().rows.len(), 1);
        assert!(f.asked().is_empty(), "stored: shown, not asked for");
    }

    #[test]
    fn a_refresh_asks_once_and_keeps_the_limits_until_the_answer() {
        let mut f = Fixture::new();
        f.open();
        f.answer(22);
        f.synced();

        let shown = f.refresh();
        assert_eq!(shown.status.as_deref(), Some("Refreshing…"));
        assert_eq!(shown.rows.len(), 1);
        assert_eq!(f.refresh(), shown, "a second tap");
        f.answer(23);
        let shown = f.synced().unwrap();
        assert_eq!(shown.rows[0].percent.as_deref(), Some("23%"));
    }

    #[test]
    fn a_failed_read_says_so_over_the_limits_it_has() {
        let mut f = Fixture::new();
        f.open();
        f.answer(22);
        f.synced();
        f.refresh();
        let req = f.asked()[0];
        f.seam
            .usage_limits_answered(req, Err(TransportError::Timeout))
            .unwrap();
        let shown = f.synced().unwrap();
        assert!(
            shown
                .status
                .is_some_and(|s| s.starts_with("Refresh failed"))
        );
        assert_eq!(shown.rows.len(), 1);
        f.refresh();
        assert_eq!(f.asked().len(), 1, "it can be asked again");
    }

    #[test]
    fn offline_nothing_is_asked() {
        let mut f = Fixture::new();
        f.seam.set_link(PairedLink::Reconnecting {
            attempt: 1,
            retry_at: Utc::now(),
            offline_since: Utc::now(),
            reason: LinkFailure::Unreachable,
        });
        let shown = f.open();
        assert!(shown.status.is_some_and(|s| s.starts_with("Offline")));
        f.refresh();
        assert!(f.asked().is_empty());
    }

    #[test]
    fn a_late_close_changes_nothing_and_a_closed_page_asks_nothing() {
        let mut f = Fixture::new();
        f.open();
        f.answer(22);
        f.call(|page, modules| page.open(2, modules, NOW));
        f.page.close(1);
        assert!(f.page.is_open());

        f.page.close(2);
        assert_eq!(f.call(|page, modules| page.refresh(modules, NOW)), None);
        assert_eq!(f.synced(), None);
        assert!(f.asked().is_empty());
    }
}

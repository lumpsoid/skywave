//! The usage limits page: the limits of the account the server's agent runs
//! as, one row per limit.
//!
//! The replica keeps the limits last read and the read under way, as a
//! session's info page shows them too. So the page reads offline.

use chrono::{DateTime, Utc};
use skywave_present::limits::{self, Body};
use skywave_present::text::clean_line;
use skywave_replica::{Core, UsageLimitsStatus, UsageLimitsView};

pub use skywave_present::limits::LimitRow;

/// What the usage limits page shows.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageLimitsScreen {
    /// Asking, offline or failed; `None` otherwise.
    pub status: Option<String>,
    /// When the limits were read; `None` without limits to list.
    pub read: Option<String>,
    /// In the agent's order.
    pub rows: Vec<LimitRow>,
    /// Why there is nothing to list; `None` when there are rows.
    pub empty: Option<String>,
}

/// The shared modules a usage limits operation uses, lent for one call.
#[derive(Clone, Copy)]
pub struct UsageLimitsModules<'a> {
    pub core: &'a Core,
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
        shown: Box<UsageLimitsScreen>,
    },
}

impl UsageLimitsPage {
    /// Opens the page for `visit` on the limits last read. Asks for them only
    /// when none are stored.
    pub fn open(
        &mut self,
        visit: u32,
        modules: UsageLimitsModules<'_>,
        now: i64,
    ) -> UsageLimitsScreen {
        modules.core.open_usage_limits();
        let screen = look(modules, now);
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

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open { .. })
    }

    /// Asks for the limits again, keeping those shown until the answer. While
    /// they are asked for already, nothing changes. `None` while closed.
    pub fn refresh(
        &mut self,
        modules: UsageLimitsModules<'_>,
        now: i64,
    ) -> Option<UsageLimitsScreen> {
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        match modules.core.usage_limits().status {
            UsageLimitsStatus::Loading => {}
            UsageLimitsStatus::Idle | UsageLimitsStatus::Unavailable(_) => {
                modules.core.refresh_usage_limits();
            }
        }
        **shown = look(modules, now);
        Some((**shown).clone())
    }

    /// The screen after the replica changed or time passed; `None` while
    /// closed, and when it is the one already shown.
    pub fn synced(
        &mut self,
        modules: UsageLimitsModules<'_>,
        now: i64,
    ) -> Option<UsageLimitsScreen> {
        let State::Open { shown, .. } = &mut self.state else {
            return None;
        };
        let next = look(modules, now);
        (**shown != next).then(|| {
            **shown = next.clone();
            next
        })
    }
}

fn look(modules: UsageLimitsModules<'_>, now: i64) -> UsageLimitsScreen {
    let now = DateTime::from_timestamp(now, 0).unwrap_or_default();
    screen(&modules.core.usage_limits(), now)
}

fn screen(view: &UsageLimitsView, now: DateTime<Utc>) -> UsageLimitsScreen {
    let (read, rows, empty) = match limits::body(view.answer.as_ref(), now) {
        Body::Limits { read, rows } => (Some(read), rows, None),
        Body::Empty(why) => (None, Vec::new(), Some(why)),
    };
    UsageLimitsScreen {
        status: limits::status_line(view),
        read,
        rows: rows.into_iter().map(cleaned).collect(),
        empty,
    }
}

/// A scope is the server's text.
fn cleaned(row: LimitRow) -> LimitRow {
    LimitRow {
        label: clean_line(&row.label),
        ..row
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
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
            op(&mut self.page, UsageLimitsModules { core: &self.core })
        }

        fn open(&mut self) -> UsageLimitsScreen {
            self.call(|page, modules| page.open(1, modules, NOW))
        }

        fn refresh(&mut self) -> UsageLimitsScreen {
            self.call(|page, modules| page.refresh(modules, NOW))
                .unwrap()
        }

        fn synced(&mut self) -> Option<UsageLimitsScreen> {
            self.call(|page, modules| page.synced(modules, NOW))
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

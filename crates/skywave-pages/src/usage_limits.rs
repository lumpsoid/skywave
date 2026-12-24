//! The usage limits of the account the server's agent runs as, as their own
//! page and a session's info page list them.
//!
//! The replica keeps the limits last read and the read under way, so they
//! read offline.

use chrono::DateTime;
use skywave_present::limits::{self, Body};
use skywave_present::text::clean_line;
use skywave_replica::{Core, UsageLimitsStatus};

pub use skywave_present::limits::LimitRow;

/// The limits as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Asking, offline or failed; `None` otherwise.
    pub status: Option<String>,
    /// When the limits were read; `None` without limits to list.
    pub read: Option<String>,
    /// In the agent's order.
    pub rows: Vec<LimitRow>,
    /// Why there is nothing to list; `None` when there are rows.
    pub empty: Option<String>,
}

impl Limits {
    /// The limits `core` read last, worded at `now` (Unix seconds).
    pub fn of(core: &Core, now: i64) -> Limits {
        let view = core.usage_limits();
        let now = DateTime::from_timestamp(now, 0).unwrap_or_default();
        let (read, rows, empty) = match limits::body(view.answer.as_ref(), now) {
            Body::Limits { read, rows } => (Some(read), rows, None),
            Body::Empty(why) => (None, Vec::new(), Some(why)),
        };
        Limits {
            status: limits::status_line(&view),
            read,
            rows: rows.into_iter().map(cleaned).collect(),
            empty,
        }
    }
}

/// Asks for the limits again, keeping those last read until the answer.
/// While they are asked for already, nothing changes.
pub fn refresh(core: &mut Core) {
    match core.usage_limits().status {
        UsageLimitsStatus::Loading => {}
        UsageLimitsStatus::Idle | UsageLimitsStatus::Unavailable(_) => core.refresh_usage_limits(),
    }
}

/// A scope is the server's text.
fn cleaned(row: LimitRow) -> LimitRow {
    LimitRow {
        label: clean_line(&row.label),
        ..row
    }
}

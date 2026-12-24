//! [`SyncReports`]: how the engine's tasks report.

use std::fmt;
use std::sync::Arc;

use skywave_replica::SyncReport;

/// Where the engine's reports go: to the replica's owner, in the order they
/// were sent.
#[derive(Clone)]
pub(crate) struct SyncReports(Arc<dyn Fn(SyncReport) + Send + Sync>);

impl SyncReports {
    /// `deliver` must not wait for the owner: the engine calls it from its
    /// tasks.
    pub(crate) fn new(deliver: impl Fn(SyncReport) + Send + Sync + 'static) -> SyncReports {
        SyncReports(Arc::new(deliver))
    }

    pub(crate) fn send(&self, report: SyncReport) {
        (self.0)(report);
    }
}

impl fmt::Debug for SyncReports {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SyncReports")
    }
}

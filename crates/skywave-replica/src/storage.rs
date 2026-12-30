//! The storage screen: what the server's data takes on its disk, and what
//! this device keeps, asked for when the screen opens and on every refresh.
//!
//! Only the latest request's answer is kept; an older one is dropped. A
//! failed refresh keeps the report before it. Offline nothing is asked of the
//! server and the screen says so at once; this device's report is asked
//! either way. Everything here is in memory: the report goes stale as the
//! server works, and opening the screen asks again.

use skywave_proto::StorageReport;

use crate::seam::{Ask, OwnerRequest, Request};
use crate::store::DeviceScan;
use crate::transport::TransportError;
use crate::view::{DeviceStatus, DeviceStorage, StorageStatus, StorageUnavailable};

/// The reports and what is asked for, held by whoever shows them: the model
/// for the TUI, the GUI's storage page. What they show now is
/// [`Core::storage_view`](crate::Core::storage_view).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Storage {
    /// Id of the latest [`Request::Storage`] or [`Request::ReclaimStorage`];
    /// never reused.
    req: u64,
    /// The request the screen waits on; `None` when nothing is in flight.
    waiting: Option<u64>,
    status: Option<StorageStatus>,
    report: Option<StorageReport>,
    /// Id of the latest [`OwnerRequest::DeviceStorage`] or
    /// [`OwnerRequest::ReclaimDeviceStorage`]; never reused.
    device_req: u64,
    /// The device request the screen waits on, and the scan of this device
    /// that answers it once no reclaim runs; `None` when nothing is in
    /// flight.
    device_waiting: Option<(u64, DeviceScan)>,
    device: Option<DeviceStorage>,
    /// `Reclaiming` while the request `device_waiting` names is a
    /// `ReclaimDeviceStorage`.
    device_status: DeviceStatus,
}

impl Storage {
    /// The screen opened: forget the last reports and any reclaim in flight,
    /// and ask again.
    pub fn open(&mut self, online: bool) -> Vec<Ask> {
        self.forget();
        self.refresh(online)
    }

    /// The screen closed: forget the reports, and wait for nothing asked. The
    /// ids handed out are kept, so a late answer fits no later request.
    pub fn forget(&mut self) {
        *self = Storage {
            req: self.req,
            device_req: self.device_req,
            ..Storage::default()
        };
    }

    /// Asks the server again, and this device for its report, keeping the
    /// reports shown until the answers. Offline the server is unavailable at
    /// once. Nothing while a server reclaim runs. This device's report is not
    /// asked while its own reclaim runs: its answer would supersede the
    /// reclaim's.
    pub fn refresh(&mut self, online: bool) -> Vec<Ask> {
        if self.reclaiming() {
            return Vec::new();
        }
        let mut asked = Vec::new();
        if online {
            self.req += 1;
            self.waiting = Some(self.req);
            self.status = Some(StorageStatus::Loading);
            asked.push(Request::Storage { req: self.req }.into());
        } else {
            self.waiting = None;
            self.status = Some(StorageStatus::Unavailable(StorageUnavailable::Offline));
        }
        if !self.reclaiming_device() {
            asked.push(self.ask_device().into());
        }
        asked
    }

    /// Asks the server to reclaim its space, keeping the report shown until
    /// the answer. Nothing while a reclaim runs. Offline it is unavailable
    /// at once.
    pub fn reclaim(&mut self, online: bool) -> Option<Request> {
        if self.reclaiming() {
            return None;
        }
        if !online {
            self.waiting = None;
            self.status = Some(StorageStatus::Unavailable(StorageUnavailable::Offline));
            return None;
        }
        self.req += 1;
        self.waiting = Some(self.req);
        self.status = Some(StorageStatus::Reclaiming);
        Some(Request::ReclaimStorage { req: self.req })
    }

    /// Asks this device to reclaim its database's space, keeping the device
    /// report shown until the answer, which is this device's report read
    /// again. Nothing while a device reclaim runs.
    pub fn reclaim_device(&mut self) -> Option<OwnerRequest> {
        if self.reclaiming_device() {
            return None;
        }
        self.device_req += 1;
        self.device_waiting = Some((self.device_req, DeviceScan::default()));
        self.device_status = DeviceStatus::Reclaiming;
        Some(OwnerRequest::ReclaimDeviceStorage {
            req: self.device_req,
        })
    }

    /// The server's answer to request `req`; a stale one is ignored.
    pub fn reported(&mut self, req: u64, result: Result<StorageReport, TransportError>) {
        if self.waiting != Some(req) {
            return;
        }
        self.waiting = None;
        self.status = Some(match result {
            Ok(report) => {
                self.report = Some(report);
                StorageStatus::Ready
            }
            // The engine's answer while the link is down, or a server that
            // could not be reached.
            Err(TransportError::Unreachable(_)) => {
                StorageStatus::Unavailable(StorageUnavailable::Offline)
            }
            Err(error) => {
                tracing::debug!(%error, "storage report failed");
                StorageStatus::Unavailable(StorageUnavailable::Failed(error.to_string()))
            }
        });
    }

    /// The server's answer to reclaim request `req`; a stale one is ignored.
    /// A `507` means its free disk is below what a reclaim needs: nothing
    /// was done, and the report shown stays.
    pub fn reclaimed(&mut self, req: u64, result: Result<StorageReport, TransportError>) {
        if matches!(result, Err(TransportError::BadStatus(507))) && self.waiting == Some(req) {
            self.waiting = None;
            self.status = Some(StorageStatus::Unavailable(
                StorageUnavailable::NoRoomToReclaim,
            ));
        } else {
            self.reported(req, result);
        }
    }

    /// This device's answer to device request `req`; a stale one is ignored.
    /// A failed read keeps the report before it.
    pub fn device_read(&mut self, req: u64, result: Result<DeviceStorage, String>) {
        if !self.device_awaited(req) {
            return;
        }
        self.device_waiting = None;
        self.device_status = match result {
            Ok(device) => {
                self.device = Some(device);
                DeviceStatus::Ready
            }
            Err(error) => {
                tracing::warn!(%error, "device storage report failed");
                DeviceStatus::ReadFailed(error)
            }
        };
    }

    /// This device's reclaim `req` could not go on; a stale one is ignored.
    /// The report before it is kept.
    pub fn device_reclaim_failed(&mut self, req: u64, error: String) {
        if !self.device_awaited(req) {
            return;
        }
        self.device_waiting = None;
        self.device_status = DeviceStatus::ReclaimFailed(error);
    }

    /// What this device keeps changed under its report: a scan under way
    /// starts over for the request it answers (a reclaim's too), else the
    /// report is asked again, the one shown kept until the answer.
    pub fn device_changed(&mut self) -> Option<OwnerRequest> {
        match &mut self.device_waiting {
            Some((_, scan)) => {
                *scan = DeviceScan::default();
                None
            }
            None => Some(self.ask_device()),
        }
    }

    /// The scan that answers device request `req`, to take its next step
    /// ([`Store::device_scan_step`](crate::Store::device_scan_step)); `None`
    /// for a stale one.
    pub fn device_scan(&mut self, req: u64) -> Option<&mut DeviceScan> {
        match &mut self.device_waiting {
            Some((waiting, scan)) if *waiting == req => Some(scan),
            Some(_) | None => None,
        }
    }

    fn device_awaited(&self, req: u64) -> bool {
        matches!(&self.device_waiting, Some((waiting, _)) if *waiting == req)
    }

    /// What the screen shows: its status, the latest server report and this
    /// device's.
    pub(crate) fn shown(&self) -> (StorageStatus, Option<StorageReport>, Option<DeviceStorage>) {
        (
            self.status.clone().unwrap_or(StorageStatus::Loading),
            self.report.clone(),
            self.device.clone(),
        )
    }

    /// Asks this device for its report: each [`OwnerRequest::DeviceStorage`]
    /// comes back to the holder as one step of its scan.
    fn ask_device(&mut self) -> OwnerRequest {
        self.device_req += 1;
        self.device_waiting = Some((self.device_req, DeviceScan::default()));
        self.device_status = DeviceStatus::Reading;
        OwnerRequest::DeviceStorage {
            req: self.device_req,
        }
    }

    fn reclaiming(&self) -> bool {
        matches!(self.status, Some(StorageStatus::Reclaiming))
    }

    fn reclaiming_device(&self) -> bool {
        self.device_status == DeviceStatus::Reclaiming
    }

    /// Where this device's report stands.
    pub(crate) fn device_status(&self) -> &DeviceStatus {
        &self.device_status
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(database: u64) -> StorageReport {
        StorageReport {
            database,
            reclaimable: 0,
            event_blobs: 0,
            workdir_blobs: 0,
            shell_running: 0,
            log_file: None,
            free: None,
            min_free: 0,
            sessions: Vec::new(),
            blobs: Vec::new(),
            shell_runs: Vec::new(),
        }
    }

    fn device(database: u64) -> DeviceStorage {
        DeviceStorage {
            database,
            reclaimable: 0,
            blobs: 0,
            attachments: 0,
            sessions: Vec::new(),
        }
    }

    /// The id of the server's storage request among `asked`.
    fn req(asked: Vec<Ask>) -> u64 {
        asked
            .iter()
            .find_map(|request| match request {
                Ask::Engine(Request::Storage { req }) => Some(*req),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no storage request in {asked:?}"))
    }

    /// The id of this device's storage request among `asked`.
    fn device_req(asked: Vec<Ask>) -> u64 {
        asked
            .iter()
            .find_map(|request| match request {
                Ask::Owner(OwnerRequest::DeviceStorage { req }) => Some(*req),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no device storage request in {asked:?}"))
    }

    fn reclaim_req(request: Option<Request>) -> u64 {
        match request {
            Some(Request::ReclaimStorage { req }) => req,
            other => panic!("expected a reclaim request, got {other:?}"),
        }
    }

    fn device_reclaim_req(request: Option<OwnerRequest>) -> u64 {
        match request {
            Some(OwnerRequest::ReclaimDeviceStorage { req }) => req,
            other => panic!("expected a device reclaim request, got {other:?}"),
        }
    }

    #[test]
    fn opening_asks_and_shows_the_answer() {
        let mut storage = Storage::default();
        let first = req(storage.open(true));
        assert_eq!(storage.shown(), (StorageStatus::Loading, None, None));
        storage.reported(first, Ok(report(1)));
        assert_eq!(
            storage.shown(),
            (StorageStatus::Ready, Some(report(1)), None)
        );
    }

    #[test]
    fn only_the_latest_request_is_answered() {
        let mut storage = Storage::default();
        let first = req(storage.open(true));
        let second = req(storage.refresh(true));
        storage.reported(first, Ok(report(1)));
        assert_eq!(storage.shown(), (StorageStatus::Loading, None, None));
        storage.reported(second, Ok(report(2)));
        assert_eq!(
            storage.shown(),
            (StorageStatus::Ready, Some(report(2)), None)
        );
        // Answered: a repeat of it changes nothing.
        storage.reported(second, Ok(report(3)));
        assert_eq!(storage.shown().1, Some(report(2)));
    }

    #[test]
    fn a_failed_refresh_keeps_the_report_and_reopening_drops_it() {
        let mut storage = Storage::default();
        let first = req(storage.open(true));
        storage.reported(first, Ok(report(1)));
        let second = req(storage.refresh(true));
        assert_eq!(
            storage.shown(),
            (StorageStatus::Loading, Some(report(1)), None)
        );
        storage.reported(second, Err(TransportError::Timeout));
        let (status, kept, _) = storage.shown();
        assert!(matches!(
            status,
            StorageStatus::Unavailable(StorageUnavailable::Failed(_))
        ));
        assert_eq!(kept, Some(report(1)));
        req(storage.open(true));
        assert_eq!(storage.shown(), (StorageStatus::Loading, None, None));
    }

    #[test]
    fn offline_no_server_report_is_asked() {
        let mut storage = Storage::default();
        let asked = storage.open(false);
        assert_eq!(asked, [OwnerRequest::DeviceStorage { req: 1 }.into()]);
        assert_eq!(
            storage.shown(),
            (
                StorageStatus::Unavailable(StorageUnavailable::Offline),
                None,
                None
            )
        );
    }

    #[test]
    fn the_device_report_is_shown_and_a_stale_one_ignored() {
        let mut storage = Storage::default();
        let first = device_req(storage.open(true));
        let second = device_req(storage.refresh(true));
        storage.device_read(first, Ok(device(1)));
        assert_eq!(storage.shown().2, None);
        storage.device_read(second, Ok(device(2)));
        assert_eq!(storage.shown().2, Some(device(2)));
    }

    #[test]
    fn a_change_under_the_device_report_reads_it_again() {
        let mut storage = Storage::default();
        let first = device_req(storage.open(true));
        storage.device_read(first, Ok(device(1)));
        let again = device_req(
            storage
                .device_changed()
                .map(Ask::from)
                .into_iter()
                .collect(),
        );
        assert_ne!(again, first);
        assert_eq!(storage.device_status(), &DeviceStatus::Reading);
        assert_eq!(storage.shown().2, Some(device(1)), "kept until the answer");
        storage.device_read(again, Ok(device(2)));
        assert_eq!(storage.shown().2, Some(device(2)));
    }

    /// Its steps are already queued, so it is not asked again.
    #[test]
    fn a_change_under_a_scan_starts_it_over() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::Store::open_in_memory().unwrap();
        let mut storage = Storage::default();
        let read = device_req(storage.open(true));
        assert_a_change_starts_the_scan_over(&mut storage, read, &store, dir.path());
        assert_eq!(storage.device_status(), &DeviceStatus::Reading);

        // A reclaim's scan too, and the reclaim is still what is answered.
        storage.device_read(read, Ok(device(1)));
        let reclaim = device_reclaim_req(storage.reclaim_device());
        assert_a_change_starts_the_scan_over(&mut storage, reclaim, &store, dir.path());
        assert_eq!(storage.device_status(), &DeviceStatus::Reclaiming);
        storage.device_read(reclaim, Ok(device(2)));
        assert_eq!(storage.shown().2, Some(device(2)));
        assert_eq!(storage.device_status(), &DeviceStatus::Ready);
    }

    fn assert_a_change_starts_the_scan_over(
        storage: &mut Storage,
        req: u64,
        store: &crate::Store,
        dir: &std::path::Path,
    ) {
        let scan = storage.device_scan(req).unwrap();
        let step = store.device_scan_step(dir, scan).unwrap();
        assert_eq!(step, crate::DeviceScanStep::More);
        assert_ne!(scan, &DeviceScan::default(), "it is under way");
        assert_eq!(storage.device_changed(), None);
        assert_eq!(storage.device_scan(req), Some(&mut DeviceScan::default()));
    }

    #[test]
    fn a_failed_device_read_keeps_the_one_before() {
        let mut storage = Storage::default();
        let first = device_req(storage.open(true));
        storage.device_read(first, Ok(device(1)));
        let second = device_req(storage.refresh(true));
        storage.device_read(second, Err("corrupt".to_owned()));
        assert_eq!(storage.shown().2, Some(device(1)));
        let failed = DeviceStatus::ReadFailed("corrupt".to_owned());
        assert_eq!(storage.device_status(), &failed);
        // The next try starts clean.
        storage.refresh(true);
        assert_eq!(storage.device_status(), &DeviceStatus::Reading);
    }

    #[test]
    fn reclaiming_the_device_shows_the_fresh_report() {
        let mut storage = Storage::default();
        let first = device_req(storage.open(true));
        storage.device_read(first, Ok(device(1)));
        let reclaim = device_reclaim_req(storage.reclaim_device());
        assert_eq!(storage.device_status(), &DeviceStatus::Reclaiming);
        assert_eq!(storage.reclaim_device(), None);
        // The server is still asked; this device's report is not, as its
        // answer would supersede the reclaim's.
        let asked = storage.refresh(true);
        assert!(
            asked.contains(&Request::Storage { req: 2 }.into()),
            "{asked:?}"
        );
        assert!(
            asked
                .iter()
                .all(|ask| !matches!(ask, Ask::Owner(OwnerRequest::DeviceStorage { .. }))),
            "{asked:?}"
        );
        assert_eq!(storage.shown().2, Some(device(1)));
        storage.device_read(reclaim, Ok(device(2)));
        assert_eq!(storage.shown().2, Some(device(2)));
        assert_eq!(storage.device_status(), &DeviceStatus::Ready);
    }

    #[test]
    fn a_failed_device_reclaim_keeps_the_report_before() {
        let mut storage = Storage::default();
        let first = device_req(storage.open(true));
        storage.device_read(first, Ok(device(1)));
        let reclaim = device_reclaim_req(storage.reclaim_device());
        storage.device_reclaim_failed(first, "stale".to_owned());
        assert_eq!(storage.device_status(), &DeviceStatus::Reclaiming);
        storage.device_reclaim_failed(reclaim, "corrupt".to_owned());
        assert_eq!(storage.shown().2, Some(device(1)));
        let failed = DeviceStatus::ReclaimFailed("corrupt".to_owned());
        assert_eq!(storage.device_status(), &failed);
        assert!(storage.reclaim_device().is_some());
    }

    #[test]
    fn opening_the_screen_forgets_a_device_reclaim() {
        let mut storage = Storage::default();
        device_req(storage.open(true));
        let reclaim = device_reclaim_req(storage.reclaim_device());
        let reopened = device_req(storage.open(true));
        assert_ne!(reopened, reclaim);
        assert_eq!(storage.device_status(), &DeviceStatus::Reading);
        // The reclaim's answer is no longer waited on.
        storage.device_read(reclaim, Ok(device(9)));
        assert_eq!(storage.shown().2, None);
        storage.device_read(reopened, Ok(device(3)));
        assert_eq!(storage.shown().2, Some(device(3)));
    }

    #[test]
    fn reclaiming_shows_the_fresh_report() {
        let mut storage = Storage::default();
        let first = req(storage.open(true));
        storage.reported(first, Ok(report(1)));
        let reclaim = reclaim_req(storage.reclaim(true));
        assert_eq!(
            storage.shown(),
            (StorageStatus::Reclaiming, Some(report(1)), None)
        );
        // Nothing else is asked while it runs, the device report included.
        assert!(storage.refresh(true).is_empty());
        assert_eq!(storage.reclaim(true), None);
        assert_eq!(storage.shown().0, StorageStatus::Reclaiming);
        storage.reclaimed(reclaim, Ok(report(2)));
        assert_eq!(
            storage.shown(),
            (StorageStatus::Ready, Some(report(2)), None)
        );
    }

    #[test]
    fn opening_the_screen_forgets_a_reclaim_in_flight() {
        let mut storage = Storage::default();
        let first = req(storage.open(true));
        let reclaim = reclaim_req(storage.reclaim(true));
        let reopened = req(storage.open(true));
        assert_ne!(reopened, first);
        assert_eq!(storage.shown(), (StorageStatus::Loading, None, None));
        // The reclaim's answer is no longer waited on.
        storage.reclaimed(reclaim, Ok(report(1)));
        assert_eq!(storage.shown(), (StorageStatus::Loading, None, None));
        storage.reported(reopened, Ok(report(2)));
        assert_eq!(
            storage.shown(),
            (StorageStatus::Ready, Some(report(2)), None)
        );
    }

    #[test]
    fn a_reclaim_with_no_room_says_so_and_keeps_the_report() {
        let mut storage = Storage::default();
        let first = req(storage.open(true));
        storage.reported(first, Ok(report(1)));
        let reclaim = reclaim_req(storage.reclaim(true));
        storage.reclaimed(reclaim, Err(TransportError::BadStatus(507)));
        assert_eq!(
            storage.shown(),
            (
                StorageStatus::Unavailable(StorageUnavailable::NoRoomToReclaim),
                Some(report(1)),
                None
            )
        );
        // Any other failure of a reclaim is a plain failure.
        let busy = reclaim_req(storage.reclaim(true));
        storage.reclaimed(busy, Err(TransportError::BadStatus(503)));
        assert!(matches!(
            storage.shown().0,
            StorageStatus::Unavailable(StorageUnavailable::Failed(_))
        ));
    }

    #[test]
    fn offline_nothing_is_reclaimed() {
        let mut storage = Storage::default();
        let first = req(storage.open(true));
        storage.reported(first, Ok(report(1)));
        assert_eq!(storage.reclaim(false), None);
        assert_eq!(
            storage.shown(),
            (
                StorageStatus::Unavailable(StorageUnavailable::Offline),
                Some(report(1)),
                None
            )
        );
        reclaim_req(storage.reclaim(true));
    }
}

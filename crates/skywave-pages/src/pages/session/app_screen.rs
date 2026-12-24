//! The app screen (D65) as the session page shows it: the devices, the shown
//! device's latest capture and its newest requests, every label final, so a
//! head lays them out and decides nothing.

use std::path::PathBuf;

use skywave_present::app_screen::{
    action_label, capture_note, default_device, device_label, stale, state_label, waiting,
};
use skywave_replica::{
    AppCapture, AppScreenView, BlobState, CommandId, ScreenDevice, ScreenRequest, SessionId,
};

/// Most requests the app screen lists, the newest last.
pub(super) const SCREEN_REQUEST_ROWS: usize = 5;

/// The app screen while it is the view shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppScreen {
    /// The devices the server last listed.
    pub devices: Vec<ScreenDeviceRow>,
    /// The device shown, by serial: the one the user picked, else the first
    /// ready one.
    pub device: Option<String>,
    /// Its latest capture, the one inputs aim at.
    pub capture: Option<ScreenCaptureView>,
    /// The shown device's newest requests and the device listings, oldest
    /// first, at most [`SCREEN_REQUEST_ROWS`].
    pub requests: Vec<ScreenRequestRow>,
    /// The revision of the field text is typed in: a send names it, and the
    /// field empties when it changes, once a send was queued.
    pub text_rev: u32,
}

/// One attached device, as the device picker shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenDeviceRow {
    pub serial: String,
    /// Its model and serial, or the serial alone.
    pub label: String,
    /// Ready to capture (adb state `device`).
    pub ready: bool,
}

/// A device's latest capture, as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenCaptureView {
    /// The id inputs aim at.
    pub capture: CommandId,
    /// The image file once on this device.
    pub path: Option<PathBuf>,
    /// The image's size in pixels; inputs give coordinates in these.
    pub width: u32,
    pub height: u32,
    /// Shown while `path` is `None`: `loading 40%`, `capture deleted`.
    pub note: Option<String>,
}

/// One request of the device's, as the request list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenRequestRow {
    /// The request's id: what its dismiss names.
    pub request: CommandId,
    /// What it asks, in words: `tap 10,20`, `capture`.
    pub label: String,
    /// How it stands: `waiting to send`, `done`, `failed: …`.
    pub state_label: String,
    /// Still waiting for the server.
    pub waiting: bool,
    /// The screen moved on since the capture it aimed at.
    pub stale: bool,
    /// The server refused it for good.
    pub refused: bool,
    /// `Discard` dismisses it.
    pub discardable: bool,
}

/// What the page holds of one session's app screen besides the replica's: the
/// device the user picked, and the revision of the field text is typed in.
#[derive(Debug)]
pub(super) struct ScreenPicks {
    session: SessionId,
    device: Option<String>,
    text_rev: u32,
}

impl ScreenPicks {
    /// Session `session`'s app screen, no device picked, its field at
    /// `text_rev`.
    pub(super) fn new(session: SessionId, text_rev: u32) -> Self {
        Self {
            session,
            device: None,
            text_rev,
        }
    }

    /// The session they are of.
    pub(super) fn session(&self) -> SessionId {
        self.session
    }

    /// The revision of the field text is typed in.
    pub(super) fn text_rev(&self) -> u32 {
        self.text_rev
    }

    /// Shows device `serial` from now on.
    pub(super) fn pick(&mut self, serial: String) {
        self.device = Some(serial);
    }

    /// A send from the field was queued: the field empties under a new
    /// revision.
    pub(super) fn typed(&mut self) {
        self.text_rev += 1;
    }

    /// `app` as the screen shows it, with the device picked, else the default.
    pub(super) fn screen(&self, app: &AppScreenView) -> AppScreen {
        let shown = self
            .device
            .clone()
            .or_else(|| default_device(app).map(str::to_owned));
        let capture = shown
            .as_deref()
            .and_then(|serial| app.latest(serial))
            .map(capture_view);
        let of_shown: Vec<&ScreenRequest> = app
            .requests
            .iter()
            .filter(|request| {
                request
                    .action
                    .device()
                    .is_none_or(|serial| Some(serial) == shown.as_deref())
            })
            .collect();
        let skip = of_shown.len().saturating_sub(SCREEN_REQUEST_ROWS);
        AppScreen {
            devices: app.devices.iter().map(device_row).collect(),
            device: shown,
            capture,
            requests: of_shown[skip..]
                .iter()
                .map(|request| request_row(request))
                .collect(),
            text_rev: self.text_rev,
        }
    }
}

fn device_row(device: &ScreenDevice) -> ScreenDeviceRow {
    ScreenDeviceRow {
        serial: device.serial.clone(),
        label: device_label(device),
        ready: device.state == "device",
    }
}

fn capture_view(capture: &AppCapture) -> ScreenCaptureView {
    ScreenCaptureView {
        capture: capture.capture,
        path: capture.content.blob().and_then(|blob| match &blob.state {
            BlobState::Available { path } => Some(path.clone()),
            BlobState::NotDownloaded { .. }
            | BlobState::Requested { .. }
            | BlobState::Downloading { .. }
            | BlobState::Failed { .. } => None,
        }),
        width: capture.width,
        height: capture.height,
        note: capture_note(capture),
    }
}

fn request_row(request: &ScreenRequest) -> ScreenRequestRow {
    ScreenRequestRow {
        request: request.request,
        label: action_label(&request.action),
        state_label: state_label(request),
        waiting: waiting(request),
        stale: stale(request),
        refused: request.refused(),
        discardable: request.discardable,
    }
}

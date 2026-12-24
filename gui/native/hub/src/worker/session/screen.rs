//! The app screen of the session page's screen, mapped to its signal twins, and
//! the key a key intent names read into the replica's.

use skywave_pages::pages::session as page;
use skywave_replica::ScreenKey;

use crate::signals::{
    AppScreenKeyView, ScreenCaptureView, ScreenDeviceView, ScreenPaneView, ScreenRequestView,
};

impl From<page::AppScreen> for ScreenPaneView {
    fn from(app: page::AppScreen) -> Self {
        Self {
            devices: app.devices.into_iter().map(Into::into).collect(),
            device: app.device,
            capture: app.capture.map(Into::into),
            requests: app.requests.into_iter().map(Into::into).collect(),
            text_rev: app.text_rev,
        }
    }
}

impl From<page::ScreenDeviceRow> for ScreenDeviceView {
    fn from(device: page::ScreenDeviceRow) -> Self {
        Self {
            serial: device.serial,
            label: device.label,
            ready: device.ready,
        }
    }
}

impl From<page::ScreenCaptureView> for ScreenCaptureView {
    fn from(capture: page::ScreenCaptureView) -> Self {
        Self {
            capture_id: capture.capture.0.to_string(),
            path: capture.path.map(|path| path.display().to_string()),
            width: capture.width,
            height: capture.height,
            note: capture.note,
        }
    }
}

impl From<page::ScreenRequestRow> for ScreenRequestView {
    fn from(request: page::ScreenRequestRow) -> Self {
        Self {
            key: request.request.0.to_string(),
            label: request.label,
            state_label: request.state_label,
            waiting: request.waiting,
            stale: request.stale,
            refused: request.refused,
            discardable: request.discardable,
        }
    }
}

impl From<AppScreenKeyView> for ScreenKey {
    fn from(key: AppScreenKeyView) -> Self {
        match key {
            AppScreenKeyView::Back => Self::Back,
            AppScreenKeyView::Home => Self::Home,
            AppScreenKeyView::Recents => Self::Recents,
            AppScreenKeyView::Enter => Self::Enter,
            AppScreenKeyView::Delete => Self::Delete,
        }
    }
}

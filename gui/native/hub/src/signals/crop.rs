use rinf::{DartSignal, RustSignal, SignalPiece};
use serde::{Deserialize, Serialize};

use super::timeline::BlobFacts;

/// A crop-page intent from Dart, answered with a [`CropShown`]. While the page
/// is closed, one but `Open` changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, DartSignal)]
pub enum CropIntent {
    /// The page is on screen, for the output `blob_id`, which it calls
    /// `title`. `epoch` is the hub's failure epoch Dart last saw; `visit` names
    /// this opening.
    Open {
        epoch: u32,
        visit: u32,
        blob_id: String,
        title: String,
    },
    /// The page of `visit` is gone, and its selection with it. One of an
    /// earlier opening changes nothing.
    Close { visit: u32 },
    /// Lines `from .. from + count` are wanted, 0 the first, at most 1,000.
    ShowLines { from: u32, count: u32 },
    /// Keep lines `first ..= last`, in either order, or drop them when all are
    /// kept.
    Toggle { first: u32, last: u32 },
    /// Keep `keep` alone, as a preset does.
    SetKeep { keep: Vec<LineSpanView> },
    /// Download the output, or try again.
    Download,
    /// Crop to `keep`, the selection the user confirmed. Another than the one
    /// shown changes nothing.
    Crop { keep: Vec<LineSpanView> },
    /// Take back this device's own delete or crop of the output.
    Discard { command_id: String },
}

/// What the crop page shows, or why an intent did nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum CropShown {
    Crop {
        crop: Box<CropScreen>,
    },
    /// The crop of `blob_id` is queued: its page is done, and closed.
    Sent {
        blob_id: String,
    },
    /// The page keeps what it showed and shows `message` until the next intent.
    Failed {
        message: String,
    },
}

/// Which lines of an output to keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct CropScreen {
    /// The output the page is of.
    pub blob_id: String,
    pub title: String,
    /// This device's own delete or crop of the output, as a target says it.
    pub pending_note: Option<String>,
    /// The command `Discard` takes back, while it still can.
    pub discard_id: Option<String>,
    pub content: CropContent,
}

/// The output's lines, or why there are none to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub enum CropContent {
    Unready {
        message: String,
        /// The output while it is not on this device; `can_download` offers
        /// its Download button.
        download: Option<BlobFacts>,
    },
    Ready {
        /// How many lines the output has.
        lines: u32,
        /// The selection, sorted and merged.
        keep: Vec<LineSpanView>,
        /// The ready-made selections worth offering.
        presets: Vec<CropPresetView>,
        /// `keeps 3 of 120 lines`.
        keeps_label: String,
        /// What to ask before `Crop`; `None` while the selection can't be sent.
        confirmation: Option<String>,
        /// The lines last asked for; `None` until `ShowLines`.
        window: Option<CropWindow>,
    },
}

/// Lines `first .. first + count` of some content, 0 the first line, as a
/// crop names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, SignalPiece)]
pub struct LineSpanView {
    pub first: u32,
    pub count: u32,
}

/// One ready-made selection: `First 50`, `Last 200`, ….
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct CropPresetView {
    pub label: String,
    pub keep: Vec<LineSpanView>,
}

/// The output's lines from line `from` on, 0 the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct CropWindow {
    pub from: u32,
    pub lines: Vec<CropLine>,
}

/// One line of the crop page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct CropLine {
    /// ANSI stripped, tabs as spaces, other control characters dropped.
    pub text: String,
    /// The selection keeps it.
    pub kept: bool,
}

/// The blob a timeline item's output, a shell run's output or a storage
/// row stands for, and what may be done to it: every field is final, so
/// Dart decides nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, SignalPiece)]
pub struct BlobTargetView {
    /// For a delete and the crop page: the blob a view shows now, a crop's
    /// after a crop.
    pub blob_id: String,
    /// The crop page is offered.
    pub can_crop: bool,
    /// What to ask before a delete; `None` when it is not offered. Only the
    /// confirmed dialog sends it.
    pub delete_question: Option<String>,
    /// This device's own delete or crop of it on its way, or refused:
    /// `Delete queued`, `Crop failed: …`. Shown instead of the offers.
    pub pending_note: Option<String>,
    /// The command `Discard` takes back, while it still can.
    pub discard_id: Option<String>,
    /// What the crop page calls it.
    pub title: String,
}

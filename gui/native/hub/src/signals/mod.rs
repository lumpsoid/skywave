//! The Dart contract: one file per feature, DTOs shaped for the GUI.
//! Run `rinf gen` in `gui/` after changing anything here.
//!
//! `rinf gen` reads every signal type in the crate into one flat namespace,
//! so names are unique across files and avoid Flutter's own.
//!
//! - [`alerts`]: the system notifications to post or take down
//!   (`AlertShown`), a signal of no page.
//! - [`approvals`]: the approvals page's own channel (`ApprovalsIntent` in,
//!   `ApprovalsShown` out), and an approval prompt and its answer, here or on
//!   the session page (`ApprovalPromptView`, `DecisionView`).
//! - [`background_service`]: what the preferences ask of Android's
//!   stay-connected service (`BackgroundServiceShown`), a signal of no page.
//! - [`boot`]: `Boot` in, `Booted` (with the start page)/`BootFailed` out,
//!   `HubFailed` on a panic.
//! - [`crop`]: the crop page's own channel (`CropIntent` in, `CropShown` out),
//!   and the blob a delete or crop names (`BlobTargetView`).
//! - [`lifecycle`]: the app's moves and the background service's reports
//!   (`LifecycleIntent`), the one channel in of no page.
//! - [`link`]: the link page's own channel (`LinkIntent` in, `LinkShown`
//!   out): the banner, the status line, the approvals elsewhere and the
//!   re-pair notice.
//! - [`notifications`]: the notifications page's own channel
//!   (`NotificationsIntent` in, `NotificationsShown` out).
//! - [`pairing`]: the pairing page's own channel (`PairingIntent` in,
//!   `PairingShown` out).
//! - [`search_page`]: the search page's own channel (`SearchIntent` in,
//!   `SearchShown` out).
//! - [`server_addresses`]: the server addresses page's own channel
//!   (`ServerAddressesIntent` in, `ServerAddressesShown` out).
//! - [`session`]: the session page's own channel (`SessionIntent` in,
//!   `SessionShown` out): the whole page but its timeline's rows and search,
//!   shell runs and app screen included.
//! - [`session_info`]: a session's info page's own channel
//!   (`SessionInfoIntent` in, `SessionInfoShown` out).
//! - [`session_list`]: the session list's own channel (`SessionsIntent` in,
//!   `SessionsShown` out).
//! - [`settings`]: the settings page's own channel (`SettingsIntent` in,
//!   `SettingsShown` out).
//! - [`storage`]: the storage page's own channel (`StorageIntent` in,
//!   `StorageShown` out).
//! - [`timeline`]: the session page's second way out, `TimelineShown`: its
//!   timeline's rows as diffs and its search (D72), with the pieces of a row
//!   and where the search matches in a row's strings (`TimelineHit`).
//! - [`usage`]: the usage page's own channel (`UsageIntent` in, `UsageShown`
//!   out).
//! - [`usage_limits`]: the usage limits page's own channel
//!   (`UsageLimitsIntent` in, `UsageLimitsShown` out).
//! - [`workdir`]: a session's workdir page's own channel (`WorkdirIntent` in,
//!   `WorkdirShown` out), and its second way out, `WorkdirTextShown`: the
//!   text of the diff or file shown, once per blob (D72).
//! - [`worktrees`]: the worktrees page's own channel (`WorktreesIntent` in,
//!   `WorktreesShown` out).
//!
//! Pieces several pages' signals carry sit here: [`AgentState`],
//! [`Utf16Range`] and [`count`].

use std::ops::Range;

use rinf::SignalPiece;
use serde::Serialize;

mod alerts;
mod approvals;
mod background_service;
mod boot;
mod crop;
mod lifecycle;
mod link;
mod notifications;
mod pairing;
mod search_page;
mod server_addresses;
mod session;
mod session_info;
mod session_list;
mod settings;
mod storage;
mod timeline;
mod usage;
mod usage_limits;
mod workdir;
mod worktrees;

pub use alerts::{AlertShown, NotifyKind};
pub use approvals::{
    AlwaysAllowView, AlwaysRule, ApprovalAsk, ApprovalPromptView, ApprovalsIntent, ApprovalsShown,
    DecisionView, GivenAnswerView, WaitingApprovalView,
};
pub use background_service::BackgroundServiceShown;
pub use boot::{Boot, BootFailed, Booted, HubFailed, StartPageView};
pub use crop::{
    BlobTargetView, CropContent, CropIntent, CropLine, CropPresetView, CropScreen, CropShown,
    CropWindow, LineSpanView,
};
pub use lifecycle::LifecycleIntent;
pub use link::{
    ApprovalsElsewhereView, LinkBannerView, LinkIntent, LinkShown, LinkState, RepairNoticeView,
};
pub use notifications::{NotificationSwitchView, NotificationsIntent, NotificationsShown};
pub use pairing::{
    PairedWithView, PairingAttemptView, PairingFieldView, PairingFilledView, PairingIntent,
    PairingProblemsView, PairingShown,
};
pub use search_page::{SearchHitRow, SearchIntent, SearchScopeView, SearchShown};
pub use server_addresses::{ServerAddressesIntent, ServerAddressesShown};
pub use session::{
    AgentSettingsView, AppScreenKeyView, AskView, AttachmentsView, BackgroundWorkView,
    ComposerFile, ComposerImage, ComposerModeView, ComposerScreenView, ComposerTranscription,
    ContextMoveView, ContextRow, ContextsView, CopyWhat, EffortOption, EffortView, HistoryRowView,
    HistorySearchView, LoopRow, MicrophoneView, ModeOption, ModelOption, NowBackground, NowOffline,
    NowStep, NowStop, NowStrip, OwnAnswerView, PastedImage, PermissionModeView, QuestionChoiceView,
    QuestionPartView, RowEffectKind, RowEffectView, SafetyCheckView, ScreenCaptureView,
    ScreenDeviceView, ScreenPaneView, ScreenRequestView, SessionFrameView, SessionHit,
    SessionIntent, SessionQuestionView, SessionShown, SessionViewKind, ShellPromptView,
    ShellRunKind, ShellRunView, ShownView, SnippetView, StopHeadings, StopTarget,
    SubagentHeaderView, TaskRow, ViewTab,
};
pub use session_info::{
    ConversationIdView, InfoFieldView, InfoSectionView, SessionInfoIntent, SessionInfoShown,
    SubagentRowView,
};
pub use session_list::{
    CandidateView, CompletionPopup, ConversationRowView, ConversationsView, CreatePrompt,
    CreatePromptIntent, CreatingView, DeleteFromView, DeleteOfferView, ListKindView,
    NewSessionView, NoteView, SessionGroupView, SessionRowView, SessionsIntent, SessionsShown,
};
pub use settings::{
    BlobPolicyView, DefaultModeView, LoginFlowState, LoginPanelView, PastedCode, SettingsIntent,
    SettingsShown, TrustedCommandView,
};
pub use storage::{
    StorageGroupingView, StorageIntent, StorageKindView, StorageQuestionView, StorageReclaimView,
    StorageRowView, StorageSelectionView, StorageSessionView, StorageShown, StorageStoreView,
    StorageTotalView,
};
pub use timeline::{
    BlobFacts, BlobStateKind, CopyOffer, LineStyle, MarkdownAlign, MarkdownBlock, MarkdownCell,
    MarkdownKind, MarkdownRow, MarkdownSpan, OutgoingState, OutgoingView, RowFile, RowFold,
    RowImage, RowKind, RowOffers, RowSplice, SafetyFeedbackFacts, SafetyJudgmentView, SearchChange,
    SectionFormat, SectionLine, SectionView, TakeBack, TimelineHit, TimelineLineHit, TimelineRow,
    TimelineSearchView, TimelineShown, ToolFacts, ToolKindView, ToolState,
};
pub use usage::{UsageGroupingView, UsageIntent, UsageRowView, UsageShown, UsageSpanView};
pub use usage_limits::{LimitRowView, LimitsView, UsageLimitsIntent, UsageLimitsShown};
pub use workdir::{
    WorkdirChangeKind, WorkdirChangeRow, WorkdirCommitRow, WorkdirContent, WorkdirDownloadRow,
    WorkdirEntryRow, WorkdirIntent, WorkdirLine, WorkdirLineKind, WorkdirOpenedFile,
    WorkdirPaneKind, WorkdirPushProposal, WorkdirPushRow, WorkdirScreen, WorkdirShown,
    WorkdirTextShown,
};
pub use worktrees::{
    WorktreeRepoView, WorktreeSessionView, WorktreeTagView, WorktreeView, WorktreesIntent,
    WorktreesShown,
};

/// A count as the contract carries it.
pub fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A session's agent state, as the session list and the session page's
/// now strip show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub enum AgentState {
    Idle,
    /// Its create is on its way: the server has not made it yet.
    Creating,
    Working,
    AwaitingApproval,
    Errored,
    Stopped,
}

/// `start..end` in UTF-16 code units, as Dart strings index: where a query
/// matches, on the session page and the search page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, SignalPiece)]
pub struct Utf16Range {
    pub start: u32,
    pub end: u32,
}

impl From<Range<u64>> for Utf16Range {
    /// `range`, in UTF-16 code units; past `u32::MAX` is `u32::MAX`.
    fn from(range: Range<u64>) -> Self {
        let unit = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        Self {
            start: unit(range.start),
            end: unit(range.end),
        }
    }
}

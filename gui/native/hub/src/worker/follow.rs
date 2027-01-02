//! The one list of cross-page links (`ARCH-CORE-HEAD.md` C8): when a request
//! on one page changes what another shows, it is here and nowhere else.

use std::time::Instant;

use skywave_replica::{OwnerRequest, PageAnswer, SyncReport};

use crate::signals::{
    ApprovalsIntent, CreatePromptIntent, CropIntent, LinkIntent, NotificationsIntent,
    PairingIntent, SearchIntent, ServerAddressesIntent, SessionInfoIntent, SessionIntent,
    SessionsIntent, SettingsIntent, StorageIntent, UsageIntent, UsageLimitsIntent, WorkdirIntent,
    WorktreesIntent,
};

#[cfg(test)]
use super::probe::{self, EchoIntent, ProbeIntent};
use super::{
    Clock, Out, Pages, Request, Shared, approvals, crop, link, pairing, search, server_addresses,
    session, session_info, sessions, settings, storage, usage, usage_limits, workdir, worktrees,
};

/// Which of the pages open on one session a change of the replica may move:
/// those whose session it touched (D73). Each builds its session's whole
/// timeline to look, so it is left alone by a change of other sessions only.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SessionPagesMoved {
    pub(crate) session: bool,
    pub(crate) session_info: bool,
}

/// The pages a request changes besides its own, one field each.
#[derive(Debug, Default)]
pub(crate) struct Followers {
    approvals: bool,
    crop: bool,
    link: bool,
    pairing: bool,
    search: bool,
    server_addresses: bool,
    session: bool,
    session_info: bool,
    sessions: bool,
    settings: bool,
    storage: bool,
    usage: bool,
    usage_limits: bool,
    workdir: bool,
    worktrees: bool,
    #[cfg(test)]
    echo: bool,
}

impl Followers {
    /// The session page marked its session read after a request: the session
    /// list says which sessions have news.
    pub(crate) fn read_marked(&mut self) {
        self.sessions = true;
    }

    /// The replica changed during the request, by sync or by a page's own
    /// write, or beside the worker before it: every page that shows what the
    /// replica holds looks again. The pairing and server addresses pages show
    /// what an attempt to pair or a switch came to, and the worktrees page
    /// what it was last answered, which sync's reports bring. The session page
    /// and the session info page look only when `moved` says so: what changed
    /// may be of their session.
    pub(crate) fn replica_changed(&mut self, moved: SessionPagesMoved) {
        self.approvals = true;
        self.crop = true;
        self.link = true;
        self.search = true;
        self.sessions = true;
        self.settings = true;
        self.storage = true;
        self.usage = true;
        self.session |= moved.session;
        self.session_info |= moved.session_info;
        self.usage_limits = true;
        self.workdir = true;
    }

    /// Only running downloads' counts of bytes moved, and the progress floor
    /// says they show ([`ProgressFloor`](super::progress::ProgressFloor)):
    /// the pages that label a download with its count look again. Those are
    /// the session page (rows, shell runs, the app screen), the approvals
    /// page (an input kept as a blob), the workdir page (a file) and the crop
    /// page (its output). Nothing else shows a count, so no other page looks.
    pub(crate) fn download_progress(&mut self) {
        self.approvals = true;
        self.crop = true;
        self.session = true;
        self.workdir = true;
    }
}

/// The pages `request` changes besides its own. No `_` arm: a new request
/// says here what it moves. A read mark the session page makes when one is
/// due after any request moves the session list ([`Followers::read_marked`]),
/// and any request that changed the replica moves every page that shows it
/// ([`Followers::replica_changed`]), on top of what is listed here. One that
/// moved only running downloads' counts moves the pages that show a count, at
/// most once a second ([`Followers::download_progress`]).
///
/// - The app coming back on screen may be days later: the link page's login
///   warning counts them, and the session list says how long ago each session
///   was active, so every page that shows the replica looks again. A minute
///   passing changes only the ages.
/// - The usage page counts days back from today, and the usage limits page says
///   how long ago the limits were read and when each resets.
/// - The usage page names the sessions and marks the archived ones; one deleted
///   takes its turns with it.
/// - The storage page names the sessions and blobs its reports list, and says
///   what may be done to each: whether a session is archived, busy or in the
///   replica, and what is on its way for a blob. The sessions it archives,
///   removes or deletes leave the other lists, and what it queues, the link
///   page counts.
/// - The link page's reset empties the replica, and its retry can move the
///   link; the other pages are told by the reports that follow.
/// - The retry of the app coming back on screen can move the link, as the
///   link page's own.
/// - An attempt to pair shows on the pairing page alone. What it comes to is
///   sync's to bring.
/// - What the session list and the worktrees page queue, the link page counts.
///   Each of the two can remove a worktree the other shows.
/// - The notification switches are read by the alerts at each change to the
///   replica, so they need no follow. The list's layout is the session list's
///   alone.
/// - The settings page shows the trusted commands, the login and its expiry in
///   days, and sums up the notification switches. The changes to a trusted
///   command it queues, the link page counts.
/// - The settings page shows the server's address and counts the others. A
///   switch reconnects, which moves what the link does.
/// - A session's info page shows its name, all the log says of it, and the usage
///   limits with their ages. Both it and the usage limits page can be open, and
///   each one's read of the limits shows on the other.
/// - A session's workdir page shows its name and how long ago each commit was
///   made. What it reads, downloads and pushes shows on it alone.
/// - The crop page says where its output stands: on this device or not, deleted,
///   and what is on its way for it. What the page queues or takes back, the link
///   page counts and the storage page notes on the output's row.
/// - The approvals page names the sessions, and loses the approvals of one
///   that is gone. An answer given there leaves the link page's bell and joins
///   its queue, and can bring a trusted command to the settings page. The
///   session list counts what waits in the log, which only sync changes.
/// - The session page shows what its session waits on, so an answer on it or on
///   the approvals page moves the other, and what an answer moves as above. A
///   pick can be the answer; what is written waits to be sent.
/// - The search page says how long ago each hit was, and names the one session
///   it searches; once that is gone it searches every session. Its hits stay
///   those of its last search.
/// - A switch of the agent's settings on the session page joins the link page's
///   queue, and the session's info page lists the settings. So do a new context
///   there, a switch or a move of one, and a move dropped: the info page lists
///   the contexts. Which one is viewed shows on the session page alone.
///   Stopping the agent, its turn or one of its tasks there joins the queue too.
///   A retry of the link there can move the link, as the link page's own: the
///   reports tell.
/// - The session page shows its session's name and whether it is archived, which
///   the session list and the storage page change. Changed on the page, they
///   move the list, and what the list's own change of them moves. A session
///   made there joins the list and the queue, and so does a refused one
///   recreated there; its prompt shows on the session page alone.
/// - The session list marks a session whose next message carries something: what
///   is taken off there moves it, and what is attached once it is prepared.
/// - The session list also marks a session with a draft. A draft is saved once
///   its typing pauses (a wake), when a snippet is put in, and when it is sent,
///   which joins the link page's queue; so does a snippet run, and a
///   transcription asked for, retried or given up. A save that fails shows on
///   the session page. A draft saved because the app left the screen shows once
///   it is back. Recalling, the history picker and the condition change only
///   the field until the save. A wake's save writes the replica, which moves
///   the list as any change does; a wake that saves nothing (a download's
///   count due, a read mark) moves only the session page, so a download
///   rebuilds no list.
/// - Which rows of the session page are expanded or unfolded shows on it alone,
///   and so does the download an expand asks for, as the crop page's own. The
///   search through its timeline, and what its jumps expand, too.
/// - A row's own downloads show on the session page alone, as an expand's. The
///   delete of a row's output joins the link page's queue, and the storage and
///   crop pages say it is on its way. Taking back what a row has on its way
///   leaves the queue, and can be a session's create (the session list), a
///   switch (the info page) or a delete or crop (the storage and crop pages).
///   A resend and safety feedback join the queue; a trusted command too, and
///   the settings page lists it. A message taken back to edit leaves the queue
///   for the draft, as a send the other way. A row's text kept as a snippet
///   shows in the session page's composer alone, as the composer's own. What a
///   copy, an open or a show in chat asks of Dart is the session page's, and so
///   are the download a copy asks for and what a show in chat unfolds and
///   expands.
/// - A shell run's own stop, and the shell's stop key, join the link page's
///   queue, or take this device's run back out of it. Which runs show whole,
///   the download that asks for, a copy of a run's output and a run's command
///   kept as a saved one show on the session page alone, as a row's. A run's
///   download, delete, take-back and edit go by the row intents above.
/// - On the app screen, a listing of the devices, a pick (its capture), a
///   capture and each input join the link page's queue. A request's dismiss
///   goes by the row intent `Discard` above.
/// - The session page marks what was seen read when it leaves its session
///   (another `Open`, `Close`, `Cover`), which the session list shows. Whether
///   the newest row is on screen moves nothing until a mark is due.
pub(crate) fn followers(request: &Request) -> Followers {
    match request {
        Request::Sync(report) => synced(report),
        Request::Owner(request) => owned(*request),
        Request::RetryNow => Followers {
            link: true,
            ..Followers::default()
        },
        Request::OnScreen(_) => {
            let mut followers = Followers::default();
            followers.replica_changed(SessionPagesMoved {
                session: true,
                session_info: true,
            });
            followers
        }
        Request::Notifications(NotificationsIntent::Turn { .. }) => Followers {
            settings: true,
            ..Followers::default()
        },
        Request::Wake(_) => Followers {
            session: true,
            ..Followers::default()
        },
        Request::Session(SessionIntent::Send { .. } | SessionIntent::EditQueued { .. }) => {
            Followers {
                link: true,
                sessions: true,
                ..Followers::default()
            }
        }
        Request::Session(
            SessionIntent::InsertSnippet { .. }
            | SessionIntent::Open { .. }
            | SessionIntent::Close { .. }
            | SessionIntent::Cover { .. },
        ) => Followers {
            sessions: true,
            ..Followers::default()
        },
        Request::Session(
            SessionIntent::RunSnippet { .. }
            | SessionIntent::Transcribe { .. }
            | SessionIntent::RetryTranscription { .. }
            | SessionIntent::EndTranscription { .. },
        ) => Followers {
            link: true,
            ..Followers::default()
        },
        Request::Tick => Followers {
            search: true,
            sessions: true,
            settings: true,
            usage: true,
            session_info: true,
            usage_limits: true,
            workdir: true,
            ..Followers::default()
        },
        Request::Settings(
            SettingsIntent::StopTrusting { .. } | SettingsIntent::DismissChange { .. },
        ) => Followers {
            link: true,
            ..Followers::default()
        },
        Request::ServerAddresses(
            ServerAddressesIntent::Connect { .. } | ServerAddressesIntent::Switch { .. },
        ) => Followers {
            link: true,
            sessions: true,
            settings: true,
            worktrees: true,
            ..Followers::default()
        },
        Request::ServerAddresses(
            ServerAddressesIntent::Forget { .. } | ServerAddressesIntent::UndoForget { .. },
        ) => Followers {
            settings: true,
            ..Followers::default()
        },
        Request::Storage(
            StorageIntent::Archive { .. }
            | StorageIntent::Remove { .. }
            | StorageIntent::DeleteEverywhere { .. },
        ) => Followers {
            approvals: true,
            link: true,
            search: true,
            session: true,
            sessions: true,
            usage: true,
            worktrees: true,
            ..Followers::default()
        },
        Request::Storage(StorageIntent::DeleteBlob { .. } | StorageIntent::Discard { .. }) => {
            Followers {
                link: true,
                ..Followers::default()
            }
        }
        Request::Crop(CropIntent::Crop { .. } | CropIntent::Discard { .. }) => Followers {
            link: true,
            storage: true,
            ..Followers::default()
        },
        Request::Approvals(
            ApprovalsIntent::Resolve { .. } | ApprovalsIntent::TrustAndApprove { .. },
        ) => Followers {
            link: true,
            session: true,
            settings: true,
            ..Followers::default()
        },
        Request::Worktrees(WorktreesIntent::RemoveWorktree { .. }) => Followers {
            link: true,
            sessions: true,
            storage: true,
            ..Followers::default()
        },
        Request::Sessions(SessionsIntent::RemoveWorktree { .. }) => Followers {
            link: true,
            storage: true,
            worktrees: true,
            ..Followers::default()
        },
        Request::Sessions(
            SessionsIntent::SetArchived { .. }
            | SessionsIntent::Rename { .. }
            | SessionsIntent::Delete { .. },
        ) => Followers {
            approvals: true,
            search: true,
            session: true,
            session_info: true,
            link: true,
            storage: true,
            usage: true,
            workdir: true,
            ..Followers::default()
        },
        Request::Session(SessionIntent::Rename { .. } | SessionIntent::SetArchived { .. }) => {
            Followers {
                approvals: true,
                link: true,
                search: true,
                session_info: true,
                sessions: true,
                storage: true,
                usage: true,
                workdir: true,
                ..Followers::default()
            }
        }
        Request::Session(
            SessionIntent::Resolve { .. }
            | SessionIntent::TrustAndApprove { .. }
            | SessionIntent::Pick { .. }
            | SessionIntent::SendAnswers { .. },
        ) => Followers {
            approvals: true,
            link: true,
            settings: true,
            ..Followers::default()
        },
        Request::Session(SessionIntent::DetachImage { .. } | SessionIntent::DetachFile { .. }) => {
            Followers {
                sessions: true,
                ..Followers::default()
            }
        }
        Request::Session(SessionIntent::CreateLike { .. } | SessionIntent::Recreate { .. }) => {
            Followers {
                link: true,
                sessions: true,
                ..Followers::default()
            }
        }
        Request::Session(
            SessionIntent::StopAgent { .. }
            | SessionIntent::StopTask { .. }
            | SessionIntent::ShowView { .. }
            | SessionIntent::Interrupt { .. }
            | SessionIntent::StopShell { .. }
            | SessionIntent::StopShellRun { .. }
            | SessionIntent::ListScreenDevices { .. }
            | SessionIntent::PickScreenDevice { .. }
            | SessionIntent::CaptureScreen { .. }
            | SessionIntent::TapScreen { .. }
            | SessionIntent::SwipeScreen { .. }
            | SessionIntent::PressScreenKey { .. }
            | SessionIntent::TypeOnScreen { .. },
        ) => Followers {
            link: true,
            ..Followers::default()
        },
        Request::Session(SessionIntent::DeleteBlob { .. }) => Followers {
            crop: true,
            link: true,
            storage: true,
            ..Followers::default()
        },
        Request::Session(SessionIntent::Discard { .. }) => Followers {
            crop: true,
            link: true,
            session_info: true,
            sessions: true,
            storage: true,
            ..Followers::default()
        },
        Request::Session(
            SessionIntent::ResendReplacing { .. } | SessionIntent::SafetyCheckFeedback { .. },
        ) => Followers {
            link: true,
            ..Followers::default()
        },
        Request::Session(SessionIntent::TrustCommand { .. }) => Followers {
            link: true,
            settings: true,
            ..Followers::default()
        },
        Request::UsageLimits(UsageLimitsIntent::Open { .. } | UsageLimitsIntent::Refresh) => {
            Followers {
                session_info: true,
                ..Followers::default()
            }
        }
        Request::Session(
            SessionIntent::SetMode { .. }
            | SessionIntent::SetModel { .. }
            | SessionIntent::SetEffort { .. }
            | SessionIntent::SetSafetyCheck { .. }
            | SessionIntent::NewContext { .. }
            | SessionIntent::SwitchContext { .. }
            | SessionIntent::MoveContext { .. }
            | SessionIntent::DiscardMove { .. },
        ) => Followers {
            link: true,
            session_info: true,
            ..Followers::default()
        },
        Request::SessionInfo(SessionInfoIntent::Open { .. } | SessionInfoIntent::RefreshLimits) => {
            Followers {
                usage_limits: true,
                ..Followers::default()
            }
        }
        Request::Sessions(
            SessionsIntent::CreateLike { .. }
            | SessionsIntent::Dismiss { .. }
            | SessionsIntent::ConversationPick { .. }
            | SessionsIntent::Create {
                intent: CreatePromptIntent::Accept,
            },
        ) => Followers {
            link: true,
            ..Followers::default()
        },
        Request::Sessions(
            SessionsIntent::Open { .. }
            | SessionsIntent::Close { .. }
            | SessionsIntent::Cover { .. }
            | SessionsIntent::Show { .. }
            | SessionsIntent::Back
            | SessionsIntent::SetPlain { .. }
            | SessionsIntent::CreateOpen
            | SessionsIntent::Create {
                intent:
                    CreatePromptIntent::WorkdirTyped { .. }
                    | CreatePromptIntent::ConversationTyped { .. }
                    | CreatePromptIntent::WorktreeTyped { .. }
                    | CreatePromptIntent::Complete
                    | CreatePromptIntent::Move { .. }
                    | CreatePromptIntent::Enter { .. }
                    | CreatePromptIntent::Cancel,
            }
            | SessionsIntent::CreateClose
            | SessionsIntent::ConversationsOpen
            | SessionsIntent::ConversationsClose,
        )
        | Request::Worktrees(
            WorktreesIntent::Open { .. } | WorktreesIntent::Close { .. } | WorktreesIntent::Refresh,
        )
        | Request::ServerAddresses(
            ServerAddressesIntent::Open { .. } | ServerAddressesIntent::Close { .. },
        )
        | Request::Notifications(
            NotificationsIntent::Open { .. } | NotificationsIntent::Close { .. },
        )
        | Request::Settings(
            SettingsIntent::Open { .. }
            | SettingsIntent::Close { .. }
            | SettingsIntent::SetDefaultMode { .. }
            | SettingsIntent::SetSafetyCheck { .. }
            | SettingsIntent::SetBlobPolicy { .. }
            | SettingsIntent::SetStayConnected { .. }
            | SettingsIntent::StartLogin
            | SettingsIntent::FinishLogin { .. }
            | SettingsIntent::RetryLogin
            | SettingsIntent::DismissLogin
            | SettingsIntent::LoginNotOpened { .. },
        )
        | Request::Storage(
            StorageIntent::Open { .. }
            | StorageIntent::Close { .. }
            | StorageIntent::Refresh
            | StorageIntent::ReclaimServer
            | StorageIntent::ReclaimDevice
            | StorageIntent::PickGrouping { .. }
            | StorageIntent::Tick { .. }
            | StorageIntent::ClearTicks,
        )
        | Request::Usage(
            UsageIntent::Open { .. }
            | UsageIntent::Close { .. }
            | UsageIntent::PickSpan { .. }
            | UsageIntent::PickGrouping { .. },
        )
        | Request::UsageLimits(UsageLimitsIntent::Close { .. })
        | Request::Session(
            SessionIntent::Following { .. }
            | SessionIntent::RetryLink { .. }
            | SessionIntent::ViewContext { .. }
            | SessionIntent::WriteAnswer { .. }
            | SessionIntent::AttachFiles { .. }
            | SessionIntent::AttachImageBytes { .. }
            | SessionIntent::DraftEdited { .. }
            | SessionIntent::Recall { .. }
            | SessionIntent::OpenHistorySearch { .. }
            | SessionIntent::MoveHistorySearch { .. }
            | SessionIntent::AcceptHistorySearch { .. }
            | SessionIntent::CloseHistorySearch { .. }
            | SessionIntent::CycleCondition { .. }
            | SessionIntent::SaveAsSnippet { .. }
            | SessionIntent::EditSnippet { .. }
            | SessionIntent::DeleteSnippet { .. }
            | SessionIntent::SaveSnippet { .. }
            | SessionIntent::StartRecreate { .. }
            | SessionIntent::ExpandItem { .. }
            | SessionIntent::CollapseItem { .. }
            | SessionIntent::UnfoldSteps { .. }
            | SessionIntent::StepSearch { .. }
            | SessionIntent::CloseSearch { .. }
            | SessionIntent::DownloadItem { .. }
            | SessionIntent::DownloadBlob { .. }
            | SessionIntent::Copy { .. }
            | SessionIntent::OpenFull { .. }
            | SessionIntent::OpenFailed { .. }
            | SessionIntent::LinkNotOpened { .. }
            | SessionIntent::ShowCall { .. }
            | SessionIntent::ExpandShellRun { .. }
            | SessionIntent::CollapseShellRun { .. }
            | SessionIntent::CopyShellOutput { .. }
            | SessionIntent::SaveShellCommand { .. },
        )
        | Request::SessionInfo(SessionInfoIntent::Close { .. })
        | Request::Workdir(
            WorkdirIntent::Open { .. }
            | WorkdirIntent::Close { .. }
            | WorkdirIntent::Show { .. }
            | WorkdirIntent::ShowFiles
            | WorkdirIntent::Back
            | WorkdirIntent::Refresh
            | WorkdirIntent::Download { .. }
            | WorkdirIntent::OpenFile { .. }
            | WorkdirIntent::CancelDownload { .. }
            | WorkdirIntent::DownloadBlob { .. }
            | WorkdirIntent::PushPicked { .. }
            | WorkdirIntent::OpenFailed { .. }
            | WorkdirIntent::SaveFailed { .. }
            | WorkdirIntent::Push { .. }
            | WorkdirIntent::CancelPush { .. },
        )
        | Request::Crop(
            CropIntent::Open { .. }
            | CropIntent::Close { .. }
            | CropIntent::ShowLines { .. }
            | CropIntent::Toggle { .. }
            | CropIntent::SetKeep { .. }
            | CropIntent::Download,
        )
        | Request::Approvals(
            ApprovalsIntent::Open { .. }
            | ApprovalsIntent::Close { .. }
            | ApprovalsIntent::LinkNotOpened { .. },
        )
        | Request::Search(
            SearchIntent::Open { .. }
            | SearchIntent::Close { .. }
            | SearchIntent::Search { .. }
            | SearchIntent::SearchEverywhere,
        )
        | Request::Link(
            LinkIntent::Open { .. }
            | LinkIntent::Close { .. }
            | LinkIntent::Retry
            | LinkIntent::ResetReplica
            | LinkIntent::DismissLogin { .. }
            | LinkIntent::DismissRepair { .. },
        )
        | Request::Pairing(
            PairingIntent::Open { .. }
            | PairingIntent::Close { .. }
            | PairingIntent::Submit { .. }
            | PairingIntent::Pasted { .. }
            | PairingIntent::Scanned { .. },
        )
        | Request::SearchStep
        | Request::Booted
        | Request::Stop => Followers::default(),
        // The echo page shows the tally an add raises.
        #[cfg(test)]
        Request::Probe(ProbeIntent::Add) => Followers {
            echo: true,
            ..Followers::default()
        },
        #[cfg(test)]
        Request::Probe(
            ProbeIntent::Open { .. }
            | ProbeIntent::Close
            | ProbeIntent::Panic
            | ProbeIntent::PanicWaiting,
        )
        | Request::Echo(EchoIntent::Open | EchoIntent::Close) => Followers::default(),
    }
}

/// The pages what sync brings changes. The session list shows the sessions, and
/// the worktrees page those in each worktree and where a removal stands: the
/// log, a command's result, a queued command and a new pairing change them. The link page shows the
/// link, how much is queued, the approvals waiting, and the agent's login, which
/// a page's answer can change too: a login from this device. The settings page
/// shows the server, the trusted commands and that login. The pairing page
/// shows how an attempt to pair ended, and nothing else sync brings; the server
/// addresses page the addresses it left. The usage page totals the turns in the
/// log, and the usage limits page shows what became of the read it asked for, as a
/// session's info page does beside what the log says of the session. The
/// storage page follows the sessions and blobs it lists, and says when the
/// server can't be asked. A session's workdir page shows what its reads and
/// pushes came to, and how far each download is; the crop page, how far its
/// output's is, and whether it is still there to crop. The approvals page lists
/// what waits in the log and is not answered in the outbox. The search page
/// names the session it searches.
fn synced(report: &SyncReport) -> Followers {
    match report {
        SyncReport::Link { .. } => replica_wide(),
        SyncReport::Pairing(_) => Followers {
            approvals: true,
            crop: true,
            link: true,
            pairing: true,
            search: true,
            server_addresses: true,
            sessions: true,
            settings: true,
            storage: true,
            usage: true,
            session: true,
            session_info: true,
            usage_limits: true,
            workdir: true,
            worktrees: true,
            #[cfg(test)]
            echo: false,
        },
        // Into a draft, which the session list marks.
        SyncReport::Answer {
            answer: PageAnswer::AttachmentPrepared(_),
            ..
        } => Followers {
            sessions: true,
            ..Followers::default()
        },
        // Otherwise an answer goes to the page that asked.
        SyncReport::Answer {
            answer:
                PageAnswer::Dirs(_)
                | PageAnswer::Conversations(_)
                | PageAnswer::Storage(_)
                | PageAnswer::StorageReclaimed(_)
                | PageAnswer::Worktrees(_)
                | PageAnswer::UsageLimits(_)
                | PageAnswer::LoginStarted(_)
                | PageAnswer::LoginFinished(_)
                | PageAnswer::Workdir { .. }
                | PageAnswer::Pushed { .. }
                | PageAnswer::Transcribed(_)
                | PageAnswer::LinesIndexed(_)
                | PageAnswer::LinesRead(_),
            ..
        } => Followers {
            link: true,
            settings: true,
            session_info: true,
            usage_limits: true,
            workdir: true,
            ..Followers::default()
        },
        SyncReport::Blob { .. } | SyncReport::BlobQueue(_) => Followers {
            crop: true,
            workdir: true,
            ..Followers::default()
        },
        SyncReport::LinkStopped { .. } => Followers::default(),
    }
}

/// The pages what the core asks of its owner changes. Handing the link the
/// outbox's next command writes the replica as a link report does; a device
/// step answers its own page.
fn owned(request: OwnerRequest) -> Followers {
    match request {
        OwnerRequest::OutboxChanged => replica_wide(),
        OwnerRequest::DeviceStorage { .. }
        | OwnerRequest::ReclaimDeviceStorage { .. }
        | OwnerRequest::PurgeDeleted => Followers::default(),
    }
}

/// Every page that shows what the replica holds, as the link writes it, but the
/// session page and the session info page: each looks when its session moved
/// ([`Followers::replica_changed`]).
fn replica_wide() -> Followers {
    Followers {
        approvals: true,
        crop: true,
        link: true,
        search: true,
        sessions: true,
        settings: true,
        storage: true,
        usage: true,
        usage_limits: true,
        workdir: true,
        worktrees: true,
        ..Followers::default()
    }
}

/// Has every page that follows the replica's change by asking or writing do
/// so, after a request that changed it and before [`refresh`]: the workdir
/// asks for a file's content and opens what came, the session page takes the
/// draft and asks for its rows' downloads, the worktrees and storage pages ask
/// again for what a removal or deletion made stale, and the session list's
/// prompt, paired again, lists anew. A closed page does nothing, and the session
/// page nothing unless `session_moved`: what changed may be of its session.
pub(crate) fn changed(shared: &mut Shared, pages: &mut Pages, now: Instant, session_moved: bool) {
    workdir::follow(shared, &mut pages.workdir);
    if session_moved {
        session::follow(shared, &mut pages.session, now);
    }
    worktrees::follow(shared, &mut pages.worktrees);
    storage::follow(shared, &mut pages.storage);
    sessions::follow(shared, &mut pages.sessions);
}

/// The screens of `followers`, as they stand. A closed page has none. Only
/// reads: a page that follows a change by asking for more did so before, in
/// its own `follow` the worker calls.
pub(crate) fn refresh(
    followers: Followers,
    shared: &Shared,
    pages: &mut Pages,
    clock: Clock,
) -> Vec<Out> {
    let mut outs = Vec::new();
    if followers.approvals {
        outs.extend(approvals::refresh(shared, &mut pages.approvals));
    }
    if followers.crop {
        outs.extend(crop::refresh(shared, &mut pages.crop));
    }
    if followers.link {
        outs.extend(link::refresh(shared, &mut pages.link, clock));
    }
    if followers.pairing {
        outs.extend(pairing::refresh(shared, &mut pages.pairing));
    }
    if followers.search {
        outs.extend(search::refresh(shared, &mut pages.search, clock));
    }
    if followers.server_addresses {
        outs.extend(server_addresses::refresh(
            shared,
            &mut pages.server_addresses,
        ));
    }
    if followers.session {
        outs.extend(session::refresh(shared, &mut pages.session));
    }
    if followers.session_info {
        outs.extend(session_info::refresh(
            shared,
            &mut pages.session_info,
            clock,
        ));
    }
    if followers.sessions {
        outs.extend(sessions::refresh(shared, &mut pages.sessions, clock));
    }
    if followers.settings {
        outs.extend(settings::refresh(shared, &mut pages.settings, clock));
    }
    if followers.storage {
        outs.extend(storage::refresh(shared, &mut pages.storage));
    }
    if followers.usage {
        outs.extend(usage::refresh(shared, &mut pages.usage, clock));
    }
    if followers.usage_limits {
        outs.extend(usage_limits::refresh(
            shared,
            &mut pages.usage_limits,
            clock,
        ));
    }
    if followers.workdir {
        outs.extend(workdir::refresh(shared, &mut pages.workdir, clock));
    }
    if followers.worktrees {
        outs.extend(worktrees::refresh(shared, &mut pages.worktrees));
    }
    #[cfg(test)]
    if followers.echo {
        outs.extend(probe::refresh_echo(shared, &mut pages.echo));
    }
    outs
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{ApprovalId, ContextId, Event, EventBatch, EventKind};
    use skywave_replica::{Action, LinkReport, PairedLink, Seq, SessionId};

    use super::*;
    use crate::signals::{LinkIntent, LinkShown};
    use crate::worker::tests::{Synced, hello, next_request};

    /// An online worker with one session whose agent waits on an approval,
    /// and the link page open, its bell on that approval.
    fn waiting() -> (Synced, SessionId) {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        synced.report(LinkReport::Shown(PairedLink::Online { latency_ms: 5 }));
        let session = SessionId::new();
        let event = |kind| Event {
            session_id: session,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session),
            kind,
        };
        synced.report(LinkReport::Batch(EventBatch {
            from: Seq(1),
            events: vec![
                event(EventKind::SessionCreated {
                    workdir: "/srv/work".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                }),
                event(EventKind::ApprovalRequested {
                    id: ApprovalId::new(),
                    call: None,
                    tool: "Bash".into(),
                    summary: "ls".into(),
                    input: None,
                    suggestions: Vec::new(),
                    shell: None,
                }),
            ],
        }));
        let open = LinkIntent::Open { epoch: 0, visit: 1 };
        let outs = synced.worker.answer(Request::Link(open));
        assert_eq!(rings(&outs), Some(true), "{outs:?}");
        (synced, session)
    }

    /// Whether the link page among `outs` rings for an approval outside the
    /// open session; `None` when it is not among them.
    fn rings(outs: &[Out]) -> Option<bool> {
        outs.iter().find_map(|out| match out {
            Out::Link(LinkShown::Link { elsewhere, .. }) => Some(elsewhere.is_some()),
            _ => None,
        })
    }

    /// Opening the session page lists only the session list, but the session
    /// it opens is the one the approval waits in: the bell goes quiet.
    #[test]
    fn a_pages_own_write_moves_every_page_that_shows_the_replica() {
        let (mut synced, session) = waiting();
        let open = SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
            subagent: None,
            hit: None,
        };
        let outs = synced.worker.answer(Request::Session(open));
        assert_eq!(rings(&outs), Some(false), "{outs:?}");
    }

    /// The follows only read: with pages open on a replica that changed
    /// beside the worker, sending every screen again asks nothing of the
    /// engine or the owner and changes nothing. A page that asks for more
    /// does it in its own follow, before.
    #[test]
    fn a_follow_writes_nothing() {
        let (mut synced, session) = waiting();
        let open = SessionIntent::Open {
            epoch: 0,
            visit: 1,
            session_id: session.0.to_string(),
            subagent: None,
            hit: None,
        };
        synced.worker.answer(Request::Session(open));
        let open = WorktreesIntent::Open { epoch: 0, visit: 1 };
        synced.worker.answer(Request::Worktrees(open));
        let open = StorageIntent::Open { epoch: 0, visit: 1 };
        synced.worker.answer(Request::Storage(open));
        let seam = synced.replica.core.seam();
        let asked = EventKind::ApprovalRequested {
            id: ApprovalId::new(),
            call: None,
            tool: "Bash".into(),
            summary: "pwd".into(),
            input: None,
            suggestions: Vec::new(),
            shell: None,
        };
        seam.apply_events(&EventBatch {
            from: Seq(seam.cursor().unwrap().0 + 1),
            events: vec![Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(session),
                kind: asked,
            }],
        })
        .unwrap();
        synced.requests.try_iter().for_each(drop);
        synced.owner.try_iter().for_each(drop);

        let before = synced.worker.shared.core.changes();
        let everything = Followers {
            pairing: true,
            server_addresses: true,
            session: true,
            session_info: true,
            ..replica_wide()
        };
        let clock = synced.worker.clock.read();
        let outs = refresh(
            everything,
            &synced.worker.shared,
            &mut synced.worker.pages,
            clock,
        );

        let session_shown = outs.iter().any(|out| matches!(out, Out::Session(_)));
        assert!(session_shown, "the new approval shows: {outs:?}");
        assert_eq!(synced.worker.shared.core.changes(), before);
        assert_eq!(synced.requests.try_iter().count(), 0, "nothing asked");
        assert_eq!(synced.owner.try_iter().count(), 0, "nothing asked");
    }

    /// A minute passing lists no link page, and moves it only once the
    /// replica changed beside the worker.
    #[test]
    fn a_request_follows_a_change_beside_it_and_no_other() {
        let (mut synced, session) = waiting();
        assert_eq!(synced.worker.answer(next_request()), []);
        let open = Action::OpenSession(session);
        synced.replica.core.dispatch(open).unwrap();
        let outs = synced.worker.answer(next_request());
        assert_eq!(rings(&outs), Some(false), "{outs:?}");
    }
}

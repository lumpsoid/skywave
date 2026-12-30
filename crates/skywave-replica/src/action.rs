//! User intents a head hands to [`Core::dispatch`](crate::Core::dispatch).

use std::path::PathBuf;

use skywave_proto::{ContentHash, SafetyJudgment, ScreenAction};

use crate::login::LoginCode;
use crate::model::{AttachedFile, AttachedImage, BlobPolicy, ServerAddress};
use crate::view::{
    ApprovalId, BlobId, BlobUse, CallId, CommandId, ComposerMode, ContextId, Decision, Effort,
    LineSpan, PermissionMode, QuestionAnswer, RunWhen, Seq, SessionId, SnippetId, TaskId,
    WorkdirPane,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Pair with a server using what `skywaved pair` printed. Also re-pairs
    /// a paired device, e.g. after a rejection that
    /// [`needs_repair`](crate::LinkRejection::needs_repair).
    Pair {
        address: String,
        code: String,
        fingerprint: String,
    },
    /// Reach the paired server at another address, e.g. after its IP
    /// changed, and reconnect there. No re-pairing: the pinned CA and this
    /// device's certificate still decide whom the link trusts, so a wrong
    /// address can only fail to connect. The address it replaces is kept
    /// among the others ([`ServerAddresses::switch_to`](crate::ServerAddresses::switch_to)),
    /// to switch back to. Trimmed; a no-op when unpaired, unchanged or not
    /// a [`ServerAddress`].
    SetServerAddress {
        address: String,
    },
    /// Drop one of the server's other addresses; a no-op for one not kept,
    /// the current address included.
    ForgetServerAddress {
        address: String,
    },
    /// Put a forgotten address back among the server's others, at the
    /// position `at` it had
    /// ([`ServerAddresses::restore`](crate::ServerAddresses::restore)); a
    /// no-op for one kept or in use.
    RestoreServerAddress {
        address: ServerAddress,
        at: usize,
    },
    /// Start a session in a server directory under a configured root (D14).
    ///
    /// `conversation` is the agent's own id of a conversation it had
    /// outside Skywave, which the session continues; blank is `None`.
    /// Whether it is usable is the server's and the agent's call. Ends the
    /// conversation picker and the workdir completion.
    ///
    /// `worktree` is a new branch to create a git worktree on; the session
    /// runs in that worktree. `None` or blank: run in `workdir`.
    ///
    /// Opens the new session at once, from a session list or a session's
    /// page; it shows as creating, and takes messages, until its
    /// `SessionCreated` reaches the replica.
    ///
    /// `session_id` is the new session's, made where the intent is decided,
    /// so the asker can name it; an id the replica already holds, or
    /// creates, changes nothing (a repeated request).
    CreateSession {
        session_id: SessionId,
        workdir: String,
        conversation: Option<String>,
        worktree: Option<String>,
    },
    /// Start session `session_id` in `from`'s workdir, from its page or from
    /// a session list, and open it at once, as a creating session (see
    /// [`Action::CreateSession`], also for `session_id`).
    CreateSessionLike {
        from: SessionId,
        session_id: SessionId,
    },
    /// Ask again for a session the server refused, under the same id, and
    /// send its refused or still queued messages again behind it, in order.
    /// Does nothing unless the session's create was refused.
    RecreateSession {
        session_id: SessionId,
        workdir: String,
        conversation: Option<String>,
        worktree: Option<String>,
    },
    /// Complete `input` as a workdir: the session list's
    /// [`completion`](crate::SessionListView::completion) shows the
    /// candidates. Heads send it on Tab and on every edit while the
    /// candidates are shown. The server is asked again when the directory
    /// part changes, when the same input is completed twice, or after a
    /// failed listing; otherwise the last listing is filtered.
    CompleteWorkdir {
        input: String,
    },
    /// The new-session prompt closed: forget the completion and its
    /// listing.
    EndCompletion,
    /// Open the conversation picker on the session list (paired only): ask
    /// the server for its agent's conversations, which the list's
    /// [`conversations`](crate::SessionListView::conversations) shows.
    /// Sending it again asks again; an older answer is then ignored.
    /// Offline it is `Unavailable` at once and nothing is asked later.
    ListConversations,
    /// The conversation picker closed: forget its listing.
    EndConversations,
    /// Ask the server for its storage report again, on the storage screen
    /// (paired only). The report shown stays until the answer; offline the
    /// screen is `Unavailable` at once and nothing is asked later.
    RefreshStorage,
    /// Ask the server to compact its database (`VACUUM`), on the storage
    /// screen (paired only); the screen shows the fresh report after. Nothing
    /// while one runs.
    ReclaimServerSpace,
    /// Give the free space of this device's database back to its disk, on the
    /// storage screen. The device report shows the result.
    ReclaimDeviceSpace,
    /// Ask the server for its agent's usage limits again, on the usage
    /// limits page or a session's info page (paired only). The stored answer stays shown until the
    /// new one; offline the page is `Unavailable` at once and nothing is
    /// asked later.
    RefreshUsageLimits,
    /// Start logging the server's agent in (paired only): the settings view's [`login`](crate::SettingsView::login)
    /// shows the URL to log in at once the server opens it. Sending it
    /// again starts over (the server joins the login it has open); an
    /// older answer is then ignored. Offline the login ends `Offline` at
    /// once and nothing is asked later.
    StartAgentLogin,
    /// Send the code the login page showed, for the open login, trimmed. Nothing is sent while none is open;
    /// a blank code or one over the server's cap is not sent either, and
    /// the login stays open saying why
    /// ([`LoginCodeRefused`](crate::LoginCodeRefused)). Offline nothing is
    /// sent: the code waits for [`Action::RetryAgentLogin`]. A code the
    /// server refuses ends the login; start again.
    FinishAgentLogin {
        code: LoginCode,
    },
    /// Send the code that got no answer again, with its flow, unchanged
    /// ([`LoginFlowView::NoAnswer`](crate::LoginFlowView::NoAnswer)); the
    /// server answers a repeated code with the first one's outcome.
    RetryAgentLogin,
    /// Forget this device's login, the code included, sending nothing; an
    /// answer still on its way is dropped.
    DismissAgentLogin,
    /// Queue a message, written for the session view's
    /// [`context`](crate::SessionView::context), with the session's draft
    /// images ([`SessionView::draft_images`](crate::SessionView::draft_images))
    /// as its attachments, in order. The draft's files
    /// ([`SessionView::draft_files`](crate::SessionView::draft_files)) add one
    /// `Attached file: ./<name>` line each to the text. Sent when the text is
    /// not blank or the draft holds images or files, so a blank message with
    /// images or files goes as it is. Past either cap the draft's images allow
    /// (see [`Action::Attach`]) it queues nothing. Queuing drops the session's
    /// agent draft: its text, images and files.
    SendMessage {
        session_id: SessionId,
        text: String,
    },
    /// Queue a shell command to run in the session's workdir on the server,
    /// in send order with its messages. `when` is the condition it runs on,
    /// as the user picked it; the core adds nothing. Blank text (after
    /// trimming), or an unknown session, is a no-op. A command over the
    /// server's size limit is queued anyway and shows as refused, so its
    /// text can be taken back. Queuing drops the session's shell draft.
    RunShell {
        session_id: SessionId,
        command: String,
        when: RunWhen,
    },
    /// Ask the server to stop the shell run `run` (the id of this or any
    /// device's `RunShell`). A no-op for an unknown session.
    StopShell {
        session_id: SessionId,
        run: CommandId,
    },
    /// Queue a screen action for the session (D65): list the server's
    /// attached devices, capture one, or send it an input. An input names
    /// the capture it was aimed at; the server refuses it as
    /// `ScreenStale` once that capture is no longer the device's latest,
    /// so a queued input is never applied to a screen that moved on. A
    /// no-op for an unknown session.
    Screen {
        session_id: SessionId,
        action: ScreenAction,
    },
    /// Switch what the session's composer writes on this device. Kept per
    /// session across restarts; a no-op for an unknown session.
    SetComposerMode {
        session_id: SessionId,
        mode: ComposerMode,
    },
    /// Keep the session's unsent message (`mode` agent) or shell command
    /// (`mode` shell) on this device. `cursor` counts `char`s. Blank text
    /// drops the draft, except a shell draft whose `when` is not
    /// [`RunWhen::Always`]: the condition was picked before typing. `when`
    /// is ignored for an agent draft. Heads save when the user pauses or
    /// leaves, not per keystroke: every save is a durable write.
    SaveDraft {
        session_id: SessionId,
        mode: ComposerMode,
        text: String,
        cursor: usize,
        when: RunWhen,
    },
    /// Add an image to the session's agent draft, after the images it holds.
    /// The head prepares the picked or pasted file and stores it first
    /// (`attachment::prepare`, `attachment::store`); the action carries
    /// metadata only. A no-op for an unknown session, for an image the draft
    /// already holds (a draft holds each image once), and for one that would
    /// take the draft past `skywave_proto::limits::ATTACHMENTS_MAX` images or
    /// `skywave_proto::limits::ATTACHMENTS_MAX_TOTAL_BYTES` bytes together.
    /// There is no notice from the core: the head counts the images its view
    /// shows and words the refusal.
    Attach {
        session_id: SessionId,
        image: AttachedImage,
    },
    /// Take the image with `sha256` off the session's agent draft. A no-op
    /// when the draft does not hold it.
    Detach {
        session_id: SessionId,
        sha256: ContentHash,
    },
    /// Add a non-image file to the session's agent draft, after the files it
    /// holds. The head copies it first (`store_attachment_file`); the sender
    /// writes it into the workdir root as `file.name` before posting. A
    /// no-op for an unknown session, for a name the draft already holds, and
    /// for a name that is not a single plain path component.
    AttachFile {
        session_id: SessionId,
        file: AttachedFile,
    },
    /// Take the file called `name` off the session's agent draft. A no-op
    /// when the draft does not hold it.
    DetachFile {
        session_id: SessionId,
        name: String,
    },
    /// Keep `text` on this device as a snippet of `kind`, to use again in
    /// any session, named `name` (blank for none; normalised as a session
    /// name). It lists first. Saving a text saved already as that kind
    /// moves that snippet first instead, renamed unless `name` is blank.
    /// Blank text is a no-op.
    SaveSnippet {
        name: String,
        text: String,
        kind: ComposerMode,
    },
    /// The snippet was put into a composer: it lists first.
    UseSnippet(SnippetId),
    /// Change a snippet's name (blank for none; normalised as a session
    /// name) and text; it keeps its place and kind. Another snippet of its
    /// kind with that text already goes. Blank text, or an unknown snippet,
    /// is a no-op.
    EditSnippet {
        id: SnippetId,
        name: String,
        text: String,
    },
    DeleteSnippet(SnippetId),
    /// Take back one of this device's messages, shell runs, screen actions
    /// or session creations that the server never saw, or dismiss one it
    /// refused; or dismiss a context clear or switch, or a mode, model or
    /// effort switch, it refused or could not deliver (with the earlier
    /// failed ones of its kind). Only items shown as `discardable` can be;
    /// anything else is a no-op.
    Discard(CommandId),
    /// Take back a `discardable` message into its session's draft, ahead of
    /// what the draft held, its images ahead of the draft's, to edit and send
    /// again; a shell run likewise
    /// into the shell draft, with its `when`. The session view's
    /// `draft_rev` changes so heads refill their composer.
    EditQueued(CommandId),
    /// Send again a message the outbox refused because a file it writes is
    /// already in the workdir with other content, replacing that file this
    /// time. The head asks the user first. A no-op for any other entry.
    ResendReplacing(CommandId),
    /// Answer an approval. `rule` grants the prompt's suggestion with that
    /// index along with an approval; with a denial, or an index the prompt
    /// does not offer, the action is a no-op.
    ResolveApproval {
        id: ApprovalId,
        decision: Decision,
        rule: Option<u8>,
    },
    /// Trust each of `rules` as [`Action::SetSafetyRule`] does, logged in
    /// `session_id`, and approve `id`, in one write: either every command
    /// is queued or none is. A no-op unless `id` can be approved as
    /// [`Action::ResolveApproval`] would, and `rules` is not empty and holds
    /// no empty rule or word.
    TrustAndApprove {
        session_id: SessionId,
        id: ApprovalId,
        rules: Vec<Vec<String>>,
    },
    /// Answer a question ([`QuestionPrompt`](crate::QuestionPrompt)), one
    /// answer per question in order. A no-op unless the open session asks
    /// it and the answers fit ([`skywave_proto::answers_fit`]); decline it
    /// with a denial ([`Action::ResolveApproval`]).
    AnswerQuestion {
        id: ApprovalId,
        answers: Vec<QuestionAnswer>,
    },
    /// Stop the agent's current turn.
    Interrupt {
        session_id: SessionId,
    },
    /// Shut down the session's agent; the next message starts it again.
    StopSession {
        session_id: SessionId,
    },
    /// Start the session afresh in a new, empty context, which messages go
    /// to from now on; the earlier ones stay to switch back to. The core
    /// picks its id and a name no context of the session has, as far as
    /// this device knows. It is current at once, marked by the view's
    /// `clear` until its effect is in the replica.
    ClearContext {
        session_id: SessionId,
    },
    /// Make one of the session's contexts current again: messages go to it
    /// and its agent resumes it. Shown at once, marked by the view's
    /// `switch` until its effect is in the replica.
    SwitchContext {
        session_id: SessionId,
        context: ContextId,
    },
    /// Move one of the open session's contexts into a new session of its
    /// own, where its agent goes on from its conversation; here it is never
    /// current again. A no-op unless the session view lists it as
    /// [`can_move`](crate::ContextView::can_move). The context messages go
    /// to now is cleared first (as [`Action::ClearContext`]), so the
    /// session goes on in a fresh one. The new session's first context
    /// keeps the moved one's name, and it opens once it is in the replica
    /// if this session is still on screen.
    MoveContext {
        session_id: SessionId,
        context: ContextId,
    },
    /// Narrow the open session's timeline to one context (`None`: the whole
    /// session). This device only, kept until the session closes; where
    /// messages go does not change.
    ViewContext {
        session_id: SessionId,
        context: Option<ContextId>,
    },
    /// Show the timeline of the subagent an `Agent` call of the open
    /// session runs (`None`: back to the main agent's). This device only,
    /// kept until another screen shows; messages still go to the main
    /// agent. Ignored for a call that is not a subagent's in that session.
    /// [`Action::Back`] steps out to the subagent it runs under, then to
    /// the main timeline.
    ViewSubagent {
        session_id: SessionId,
        call: Option<CallId>,
    },
    /// Name the session, or with a blank `name` restore its default title.
    /// The core normalises the name as the server will (control characters
    /// stripped, trimmed, cut to 80 chars). It shows at once, marked by the
    /// view's `rename` until its effect is in the replica.
    RenameSession {
        session_id: SessionId,
        name: String,
    },
    /// Move the session to the archived list (`true`) or back (`false`).
    /// Absolute, never a toggle, so a resend cannot flip it twice. It moves
    /// at once; a message sent to it later brings it back on every device.
    /// Archiving does not stop the agent.
    SetSessionArchived {
        session_id: SessionId,
        archived: bool,
    },
    /// Remove the git worktree the session runs in and delete its branch on the
    /// server. Refused there while a turn runs, when the worktree has changes or
    /// when its branch is not merged. Nothing changes here until
    /// `WorktreeRemoved` is in the replica.
    RemoveWorktree {
        session_id: SessionId,
    },
    /// Ask the session's agent to run in `mode`. The agent is started for
    /// it if it is not running; the session view's
    /// [`agent`](crate::SessionView::agent) shows the switch until the
    /// agent answers, then the mode it runs in or its refusal.
    SetPermissionMode {
        session_id: SessionId,
        mode: PermissionMode,
    },
    /// Turn Skywave's safety check on or off for the session; in effect once
    /// the server logs it.
    SetSafetyCheck {
        session_id: SessionId,
        on: bool,
    },
    /// Tell the server the safety check judged shell call `call` wrong
    /// (`judgment`), with an optional note; the server keeps it for
    /// improving the check.
    SafetyCheckFeedback {
        session_id: SessionId,
        call: CallId,
        judgment: SafetyJudgment,
        note: Option<String>,
    },
    /// Trust shell commands starting with `words` (a program, then literal
    /// leading words) in every session, or stop (`on: false`); logged in
    /// `session_id`; in effect once the server logs it.
    SetSafetyRule {
        session_id: SessionId,
        words: Vec<String>,
        on: bool,
    },
    /// Ask the session's agent to stop its background `task` (one the
    /// view's [`work`](crate::SessionView::work) lists). The session view's
    /// [`task_stops`](crate::SessionView::task_stops) shows it until the
    /// task is gone or the agent refuses. Schedules cannot be stopped this
    /// way.
    StopTask {
        session_id: SessionId,
        task: TaskId,
    },
    /// Ask the session's agent to run `model`: the
    /// [`id`](crate::ModelChoice::id) of one the view's
    /// [`models`](crate::AgentView::models) offers, or a name. Normalised as
    /// the server will (control characters stripped, trimmed, cut to 80
    /// chars); a blank one is a no-op. Shown as for a mode.
    SetModel {
        session_id: SessionId,
        model: String,
    },
    /// Ask the session's agent to run at reasoning effort `effort`, one of
    /// the view's [`efforts`](crate::AgentView::efforts). A no-op for an
    /// unknown session. Shown as for a mode.
    SetEffort {
        session_id: SessionId,
        effort: Effort,
    },
    /// Delete archived sessions from this device only, all or none, to free
    /// space and drop their content here; they stay on the server and other
    /// devices. They are gone at once, with their drafts and read marks, and
    /// their events and blobs (files too) are deleted after, a step at a time
    /// ([`Core::purge_step`](crate::Core::purge_step)). They never come back:
    /// later events for them are skipped, approvals in them do not alert here.
    /// One whose row is not [`deletable`](crate::SessionRow::deletable) is left
    /// out. If one is open, its list shows instead.
    DeleteSessionsLocally {
        session_ids: Vec<SessionId>,
    },
    /// Delete the session on the server and every device
    /// ([`CommandKind::DeleteSession`](skywave_proto::CommandKind::DeleteSession)):
    /// irreversible. A no-op unless the session's row is
    /// [`deletable_everywhere`](crate::SessionRow::deletable_everywhere).
    DeleteSessionEverywhere {
        session_id: SessionId,
    },
    /// Show the session and load its events. On the session already shown
    /// with its events loaded it changes nothing: what of it shows (a
    /// subagent's view) stays, and the events are not read again.
    OpenSession(SessionId),
    /// The session's page is gone: while it is the session shown, the active
    /// list shows instead. Anywhere else it changes nothing, so a leave that
    /// comes after another screen opened leaves that one alone.
    LeaveSession(SessionId),
    /// Open the session of the next approval in
    /// [`Attention::approvals`](crate::Attention::approvals) outside the
    /// open session: the oldest, or, when the open session has one, the
    /// first after that, wrapping round, so repeating it cycles. A no-op
    /// when there is none.
    OpenNextApproval,
    /// The user has seen the open session through `through`: its newest
    /// item was on screen. Only ever moves forward, never past the session's
    /// newest event, and only for the open session. Heads mark sparingly
    /// (every mark is a durable write) and never move the session view's
    /// `unread_from` with it.
    MarkRead {
        session_id: SessionId,
        through: Seq,
    },
    /// Show the session's workdir, on its changes
    /// ([`Screen::Workdir`](crate::Screen::Workdir)). A no-op for an
    /// unknown session.
    OpenWorkdir {
        session_id: SessionId,
    },
    /// Show the session's particulars
    /// ([`Screen::SessionInfo`](crate::Screen::SessionInfo)): its usage,
    /// the agent's settings, every subagent it ran and the agent account's
    /// usage limits, asked for on opening only when none are stored. Back
    /// returns to the session. A no-op for an unknown session.
    OpenSessionInfo {
        session_id: SessionId,
    },
    /// Show another pane of the workdir on screen. A pane whose read has no
    /// stored answer asks the server once (offline it fails at once); a
    /// stored one shows until [`Action::RefreshWorkdir`]. A diff or file
    /// pane whose content is not downloaded asks for it: opening it is the
    /// request, whatever the blob policy.
    ShowWorkdir(WorkdirPane),
    /// Read again what the workdir pane on screen shows (a diff: the
    /// changes). Offline it fails at once, and is not queued.
    RefreshWorkdir,
    /// Download a file of the session's workdir, whatever pane is on screen:
    /// the server is asked for the file as it is now, unless that download is
    /// already in flight (then nothing is asked). Once the answer carries the
    /// content as a blob, the blob is downloaded whatever is on screen. A no-op
    /// for an unknown session. Its state is [`WorkdirView::downloads`](crate::WorkdirView::downloads).
    DownloadWorkdirFile {
        session_id: SessionId,
        path: String,
    },
    /// Cancel a download of the session's workdir file
    /// ([`Action::DownloadWorkdirFile`]): while the server is asked, the ask
    /// is dropped and shows as failed, `cancelled`; while its content
    /// downloads, that stops as [`Action::StopBlobDownload`] does, keeping
    /// what it got. A no-op otherwise.
    CancelWorkdirDownload {
        session_id: SessionId,
        path: String,
    },
    /// Transcribe the recording at `recording`, a file the head recorded
    /// (under [`recording_dir`](crate::transcription::recording_dir), say),
    /// for the session's composer (D69). From here the core owns the file
    /// and removes it when the transcription ends. The engine stages it on
    /// the server and asks for its words, trying again over a bad link until
    /// the server answers. A transcription that is over (failed or ready) is
    /// replaced; while one is under way, or for an unknown session, the
    /// recording is only removed. Its state is
    /// [`SessionView::transcription`](crate::SessionView::transcription).
    Transcribe {
        session_id: SessionId,
        recording: PathBuf,
    },
    /// Try the session's failed transcription again, with the same
    /// recording. A no-op unless it failed.
    RetryTranscription {
        session_id: SessionId,
    },
    /// End the session's transcription: a ready one the head has put into
    /// its composer, or one the person gives up on (one under way stops).
    /// Its recording is removed. A no-op without one.
    EndTranscription {
        session_id: SessionId,
    },
    /// Push a device file into the session's workdir at `path`: it is read,
    /// uploaded unless the server holds it, and written there. `replace` is the
    /// sha256 of the file now at `path` (from a `WriteFileResult::Exists`), when
    /// the user chose to replace it; `None` writes only where no file is.
    /// Nothing happens while a push to the same path is in flight, or for an
    /// unknown session. Its state is [`WorkdirView::pushes`](crate::WorkdirView::pushes).
    PushWorkdirFile {
        session_id: SessionId,
        source: PathBuf,
        path: String,
        replace: Option<ContentHash>,
    },
    /// Cancel the push into the session's workdir `path` while it uploads.
    /// Stopped before its write is sent, it ends `PushOutcome::Cancelled`
    /// (nothing written; pushing again resumes the upload); once the write is
    /// sent it ends as it ends. A no-op unless it is pushing.
    CancelWorkdirPush {
        session_id: SessionId,
        path: String,
    },
    /// Fetch a blob's content (e.g. to expand a tool output).
    DownloadBlob(BlobId),
    /// Stop blob's download, asked for or under way, keeping what it got: it
    /// shows as not downloaded, only the `Eager` policy, set again or
    /// restored at start, asks for it again on its own, and
    /// [`Action::DownloadBlob`] resumes it. A no-op otherwise.
    StopBlobDownload(BlobId),
    /// Delete a blob from the server and from every device. Queued in the
    /// outbox like any command, offline too, and discardable until the
    /// server takes it. `BlobId` is the blob a view shows
    /// ([`BlobView::id`](crate::BlobView::id)): after a crop that is the
    /// crop's, not the event's original.
    DeleteBlob(BlobId),
    /// Crop a blob to the lines of its content `keep` names, on the server
    /// and on every device. Only a tool's or a shell run's output. Queued and discardable as
    /// [`Action::DeleteBlob`], and for the same `blob`. Sent while the
    /// crop page of `blob` shows, the page is left once it is queued, as
    /// [`Action::Back`] leaves it.
    CropBlob {
        blob: BlobId,
        keep: Vec<LineSpan>,
    },
    /// Show the page choosing which lines of `blob` to keep
    /// ([`Screen::Crop`](crate::Screen::Crop)), from the item or storage row
    /// naming it: `blob` as [`Action::CropBlob`] names it, the `session`
    /// and what it `holds`, and the `title` the page shows. Downloads
    /// nothing. Back returns to the session on screen, or to the storage
    /// screen or session list if it was opened there.
    OpenCrop {
        blob: BlobId,
        session: SessionId,
        holds: BlobUse,
        title: String,
    },
    /// The crop page's selection, stored as given. A no-op elsewhere.
    SetCropKeep(Vec<LineSpan>),
    SetBlobPolicy(BlobPolicy),
    /// The permission mode this device's new sessions start in; `None`: the
    /// agent's own.
    SetDefaultMode(Option<PermissionMode>),
    /// Whether this device's new sessions start with the safety check on.
    SetDefaultSafetyCheck(bool),
    /// While the link is `Reconnecting`, skip the rest of the wait and
    /// reconnect now. The attempt count and `offline_since` carry on.
    /// After a rejection a server-side fix may clear
    /// ([`LinkRejection::can_retry`](crate::LinkRejection::can_retry):
    /// `ProtocolMismatch`, `ServerChanged`, `NameMismatch`), connect again.
    RetryNow,
    /// After `Rejected(HistoryLost)`, start the replica over from the
    /// server's log: the replicated log, cursor, sessions, outbox (queued
    /// commands too) and blobs go; settings, drafts, composer modes,
    /// snippets and read marks stay. Then connect again. Ignored in any
    /// other link state.
    ResetReplica,
    Navigate(Route),
    /// The session a page of the head's own lies over, or `None` once none
    /// does. While it is the open one it stays open and loaded, but the user
    /// does not see it: its approvals wait elsewhere, and a long shell run
    /// that ends there alerts. In memory only. The GUI's session page sends
    /// it: its close covers its session, its open uncovers it.
    CoverSession(Option<SessionId>),
    /// Go back from the screen shown: a subagent's timeline to the one of
    /// the agent that launched it, a workdir file to its directory, a diff
    /// to the changes, a directory to its parent, the changes or the
    /// workdir itself to the session, a session to the list it is on, the
    /// archived list, settings and re-pairing to the active list, the crop
    /// page to where it was opened. A no-op
    /// where [`Core::can_go_back`](crate::Core::can_go_back) is
    /// false (the active list, pairing an unpaired device): there back
    /// leaves the app, which is the head's to do.
    Back,
}

/// Screens reachable without a parameter; a session opens with
/// [`Action::OpenSession`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The active sessions.
    SessionList,
    /// The archived sessions, shown as a
    /// [`ListKind::Archived`](crate::ListKind::Archived) session list.
    ArchivedSessions,
    /// Every session, shown as a [`ListKind::All`](crate::ListKind::All)
    /// session list.
    AllSessions,
    Settings,
    Pairing,
    /// Cost and tokens totalled across sessions, from the replica alone.
    Usage,
    /// What the server's data takes on its disk: opening it asks the
    /// server for its report.
    Storage,
    /// The usage limits of the account the server's agent runs as: the
    /// stored answer, asked for on opening only when none is stored. Back
    /// returns to the session it was opened from, if any.
    UsageLimits,
    /// Every approval this device can answer, from every session, oldest
    /// first.
    Approvals,
}

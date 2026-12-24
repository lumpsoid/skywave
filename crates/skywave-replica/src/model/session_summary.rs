use chrono::{DateTime, Utc};
use skywave_proto::{
    AgentSettings, AgentWork, ApprovalId, ContextId, Seq, SessionId, SessionState, Worktree,
};

use super::SessionUsage;

/// Longest [`SessionSummary::first_prompt`] kept, in chars. The store's
/// backfill migration cuts at the same length, and the server cuts a shell
/// run's `command_line` to it.
pub(crate) const FIRST_PROMPT_MAX_CHARS: usize = skywave_proto::limits::FIRST_PROMPT_MAX_CHARS;

/// What the session list needs to know about one session.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSummary {
    pub id: SessionId,
    /// Server directory the session runs in (D14). `None` only if the
    /// session's events arrived without its `SessionCreated`, which a
    /// contiguous log replayed from seq 1 never does.
    pub workdir: Option<String>,
    /// Last state the server recorded for the agent.
    pub state: SessionState,
    /// Approvals requested and not yet resolved or cancelled, oldest first.
    pub pending_approvals: Vec<ApprovalId>,
    /// Time of the session's newest event.
    pub last_activity: DateTime<Utc>,
    /// Seq of the session's newest event.
    pub last_seq: Seq,
    /// Seq of the session's newest `UserMessage`, else of its first seen
    /// event: the session list's order. The agent's own activity does not
    /// move it, so a session moves up only when someone writes to it.
    pub last_message_seq: Seq,
    /// The agent was stopped on request and no message has come since.
    pub stopped: bool,
    /// How many of the session's events are [notable](crate::engine::projection::is_notable): what
    /// unread counts subtract a read mark from.
    pub notable: u64,
    /// The name the newest `SessionRenamed` gave it; `None` for the default
    /// title.
    pub name: Option<String>,
    /// First line of the session's first message, at most
    /// [`FIRST_PROMPT_MAX_CHARS`]; the default title's first choice.
    pub first_prompt: Option<String>,
    /// Hidden from the active list, as the log's last
    /// [`archived_effect`](skywave_proto::EventKind::archived_effect) left it: archived by
    /// `SessionArchived`, back with the next message.
    pub archived: bool,
    /// What the session's turns took, as their agent reported it; `None`
    /// until a turn reports anything.
    pub usage: Option<SessionUsage>,
    /// The agent's permission mode and model, folded with
    /// [`AgentSettings::apply`].
    pub agent: AgentSettings,
    /// The agent's background tasks and schedules, folded with
    /// [`AgentWork::apply`]: each set as its last event left it.
    pub work: AgentWork,
    /// The session's current context: its first (which has the session's
    /// id) until a `ContextStarted` or `ContextSwitched` names another.
    pub context: ContextId,
    /// The session adopted an outside conversation (`SessionCreated` from
    /// `SessionOrigin::Agent`) and its `ImportFinished` is not in the
    /// replica yet: an import too long for one pull is still arriving.
    pub importing: bool,
    /// The agent's id of the outside conversation the session adopted (its
    /// `SessionCreated` came from `SessionOrigin::Agent`): what the
    /// conversation picker's `continued_in` looks up.
    pub adopted: Option<String>,
    /// The git worktree the session runs in, from its `SessionCreated`.
    pub worktree: Option<Worktree>,
    /// The session's worktree was removed (`WorktreeRemoved`); its work is refused.
    pub worktree_removed: bool,
    /// Skywave's safety check is on: the newest `SafetyCheckSet`.
    pub safety_check: bool,
}

impl SessionSummary {
    /// A session this device asked for that is not logged yet: its page
    /// shows, and messages queue for it.
    pub fn creating(id: SessionId, workdir: String) -> Self {
        SessionSummary {
            id,
            workdir: Some(workdir),
            state: SessionState::Idle,
            pending_approvals: Vec::new(),
            last_activity: DateTime::<Utc>::UNIX_EPOCH,
            last_seq: Seq::ZERO,
            last_message_seq: Seq::ZERO,
            stopped: false,
            notable: 0,
            name: None,
            first_prompt: None,
            archived: false,
            usage: None,
            agent: AgentSettings::default(),
            work: AgentWork::default(),
            context: ContextId::first_of(id),
            importing: false,
            adopted: None,
            worktree: None,
            worktree_removed: false,
            safety_check: false,
        }
    }

    /// The approval the session is blocked on, if any (the oldest one).
    pub fn pending_approval(&self) -> Option<ApprovalId> {
        self.pending_approvals.first().copied()
    }

    /// Whether the agent is working for the idle alert: a turn, a pending
    /// approval or a task that is not ambient. Schedules and ambient tasks
    /// are not work.
    pub fn busy(&self) -> bool {
        matches!(self.state, SessionState::AgentWorking)
            || !self.pending_approvals.is_empty()
            || self.work.tasks.iter().any(|task| !task.ambient)
    }

    /// What to call the session wherever it is shown: its name, else the
    /// [default title](Self::default_title).
    pub fn title(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.default_title())
    }

    /// The title of an unnamed session: the first line of its first
    /// message, whole (each head fits it to its room), else the last
    /// component of its directory, else the end of its id.
    pub fn default_title(&self) -> String {
        if let Some(prompt) = self.first_prompt.as_deref()
            && let Some(line) = first_line(prompt, usize::MAX)
        {
            return line;
        }
        self.workdir
            .as_deref()
            .and_then(|dir| dir.trim_end_matches('/').rsplit('/').next())
            .filter(|name| !name.is_empty())
            .map_or_else(
                || self.id.0.simple().to_string()[24..].to_owned(),
                str::to_owned,
            )
    }
}

/// The first line of `text` with leading blank lines skipped, trimmed and
/// cut to `max` chars; `None` if `text` is blank.
pub(crate) fn first_line(text: &str, max: usize) -> Option<String> {
    let line = text.trim_start().lines().next()?.trim_end();
    Some(line.chars().take(max).collect())
}

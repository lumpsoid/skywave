//! The Shell tab's runs as the session page shows them: every label final and
//! the tail cut, so a head lays them out and decides nothing.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use skywave_present::blob_actions::run_target;
use skywave_present::format::{
    outgoing_label, queued_label, shell_end_label, took_label, when_marker,
};
use skywave_present::output::{
    OUTPUT_SHOW_BYTES, WholeOutput, lines_before, output_download, output_lines, output_text,
    whole_output,
};
use skywave_present::sections::deleted_note;
use skywave_present::text::{clean_line, clean_text};
use skywave_replica::{
    Action, BlobId, BlobState, CommandId, FullView, SessionId, ShellEnd, ShellRun, ShellRunState,
    ShellView,
};

use crate::pieces::{BlobFacts, BlobTargetView};

/// Most lines of a run's tail its row shows; what it leaves out is counted in
/// [`ShellRunRow::tail_note`].
pub(super) const SHELL_TAIL_LINES: usize = 8;

/// One shell run as the Shell tab shows it, oldest first; every label is final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellRunRow {
    /// The run's id: what its intents name it by.
    pub key: CommandId,
    /// As written, with its line breaks; tabs as spaces, other control
    /// characters dropped.
    pub command: String,
    /// The condition it runs on: `if ok ✓`, `if failed ✗`; `None` for one that
    /// always runs.
    pub when_label: Option<String>,
    pub state: ShellRunKind,
    /// How it stands: `queued 14:02:11`, `failed: …`, `running since 14:02:11`
    /// (UTC), `exit 1 · 3.2s`, `skipped: previous failed`; ` · stopping` once a
    /// stop of a run not over is on its way or logged.
    pub state_label: String,
    /// `by <device>` for another device's run; `None` for this device's.
    pub by_label: Option<String>,
    /// The last [`SHELL_TAIL_LINES`] lines of the output's tail (running) or
    /// preview (finished), ANSI stripped; empty before any output.
    pub tail: String,
    /// What `tail` leaves out: `… 12 earlier lines`; `None` when it shows all.
    pub tail_note: Option<String>,
    /// The whole output, once finished, when the preview does not hold it.
    pub output: Option<BlobFacts>,
    /// What became of a whole output the server no longer keeps: `Deleted by
    /// laptop`; the preview is then all there is.
    pub output_note: Option<String>,
    /// The output blob and what may be done to it: delete, crop, or this
    /// device's own pending delete or crop of it.
    pub target: Option<BlobTargetView>,
    /// Its whole output shows, until it is collapsed.
    pub expanded: bool,
    /// While `expanded`: the whole output, ANSI stripped, tabs as spaces and
    /// other control characters dropped; of a huge one, its newest 512 KiB.
    /// `None` until a blob is here, or when it can't be read (`whole_note`
    /// says why).
    pub whole: Option<String>,
    /// What `whole` leaves out and why, e.g. `… 1200 earlier lines not shown`.
    pub whole_note: Option<String>,
    /// `Discard` and `EditQueued` take it back.
    pub discardable: bool,
    /// Its own stop does something: it is waiting or running, no stop is on
    /// its way, and it was not refused.
    pub can_stop: bool,
}

/// Where a run is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellRunKind {
    /// This device's run not in the log yet.
    Pending,
    /// This device's run refused, or undeliverable: it will never run.
    Refused,
    /// Logged, waiting for its turn.
    Queued,
    Running,
    /// Exited 0.
    Succeeded,
    /// Exited otherwise, killed, lost, or could not start.
    Failed,
    /// A stop ended it.
    Stopped,
    /// Its condition did not match; it never started.
    Skipped,
}

/// What the page holds of one session's shell runs besides the replica's: which
/// show their whole output, and the outputs [`ShellRuns::follow`] read for
/// them, so a file is read once and not on every screen. A downloaded blob's
/// file does not change.
#[derive(Debug)]
pub(super) struct ShellRuns {
    expanded: HashSet<CommandId>,
    read: HashMap<BlobId, Result<String, String>>,
}

impl ShellRuns {
    /// Runs, none expanded.
    pub(super) fn new() -> Self {
        Self {
            expanded: HashSet::new(),
            read: HashMap::new(),
        }
    }

    /// Reads the whole output of each expanded run of `shell` whose blob is
    /// here and was not read yet, before a screen of it.
    pub(super) fn follow(&mut self, shell: &ShellView) {
        for run in shell
            .runs
            .iter()
            .filter(|run| self.expanded.contains(&run.run))
        {
            if let WholeOutput::Blob(blob) = whole_output(run)
                && let BlobState::Available { path } = &blob.state
            {
                self.read.entry(blob.id).or_insert_with(|| {
                    read_output(path)
                        .map(|text| clean_text(&text))
                        .map_err(|error| format!("cannot read {}: {error}", path.display()))
                });
            }
        }
    }

    /// Every run of `shell`, `session`'s, oldest first; the expanded ones
    /// with their whole output. Reads no file: what [`ShellRuns::follow`]
    /// read shows.
    pub(super) fn rows(&self, session: SessionId, shell: &ShellView) -> Vec<ShellRunRow> {
        shell
            .runs
            .iter()
            .map(|run| {
                let mut row = row(run, session);
                if self.expanded.contains(&run.run) {
                    row.expanded = true;
                    (row.whole, row.whole_note) = self.whole(run);
                }
                row
            })
            .collect()
    }

    /// Shows the whole output of `shell`'s run `run`, with the download it
    /// needs, asked again even if asked before: expanding again is how a
    /// failed one is retried.
    pub(super) fn expand(&mut self, run: CommandId, shell: &ShellView) -> Option<Action> {
        self.expanded.insert(run);
        output_download(shell.runs.iter().find(|r| r.run == run)?)
    }

    /// Shows run `run` with its tail only again.
    pub(super) fn collapse(&mut self, run: CommandId) {
        self.expanded.remove(&run);
    }

    /// An expanded run's `whole` and `whole_note`.
    fn whole(&self, run: &ShellRun) -> (Option<String>, Option<String>) {
        let earlier = |text: &str, why: Option<&str>| {
            let n = lines_before(run, text);
            let why = why.map(|why| format!(" · {why}")).unwrap_or_default();
            (n > 0).then(|| format!("… {n} earlier lines not shown{why}"))
        };
        match whole_output(run) {
            WholeOutput::Here(text) => (Some(clean_text(text)), None),
            WholeOutput::Partial { text, note } => (
                Some(clean_text(text)),
                Some(earlier(text, Some(&note)).unwrap_or_else(|| note.into_owned())),
            ),
            WholeOutput::Blob(blob) => match &blob.state {
                BlobState::Available { .. } => match self.read.get(&blob.id) {
                    Some(Ok(text)) => (Some(text.clone()), earlier(text, None)),
                    Some(Err(error)) => (None, Some(error.clone())),
                    // Not read yet: shown as before it came.
                    None => (None, None),
                },
                BlobState::NotDownloaded { .. }
                | BlobState::Requested { .. }
                | BlobState::Downloading { .. }
                | BlobState::Failed { .. } => (None, None),
            },
        }
    }
}

/// What one run's own stop does, as present's `shell_stop` would for it: this
/// device's run the server never saw is taken back, any other waiting or
/// running run stopped. `None` for a run that is over, already stopping, or
/// refused, or one `shell` does not have.
pub(super) fn run_stop(session: SessionId, shell: &ShellView, run: CommandId) -> Option<Action> {
    let run = shell.runs.iter().find(|r| r.run == run)?;
    let live = matches!(
        run.state,
        ShellRunState::Pending | ShellRunState::Queued | ShellRunState::Running
    );
    if !live || run.stopping || run.refused() {
        return None;
    }
    let waiting = run.state != ShellRunState::Running;
    Some(if waiting && run.by.me && run.discardable {
        Action::Discard(run.run)
    } else {
        Action::StopShell {
            session_id: session,
            run: run.run,
        }
    })
}

/// The output at `path` as it shows whole: its last [`OUTPUT_SHOW_BYTES`],
/// through [`output_text`].
fn read_output(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let cut = size > OUTPUT_SHOW_BYTES;
    if cut {
        file.seek(SeekFrom::Start(size - OUTPUT_SHOW_BYTES))?;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(output_text(&bytes, cut))
}

/// One run of `session`, collapsed.
fn row(run: &ShellRun, session: SessionId) -> ShellRunRow {
    let waiting = matches!(run.state, ShellRunState::Pending | ShellRunState::Queued);
    let finished = matches!(run.state, ShellRunState::Finished(_));
    let (state, mut state_label) = state(run);
    if run.stopping && !finished {
        state_label.push_str(" · stopping");
    }
    let (tail, tail_note) = tail(run);
    ShellRunRow {
        key: run.run,
        command: clean_text(&run.command),
        when_label: when_marker(run.when).map(str::to_owned),
        state,
        state_label,
        by_label: (!run.by.me).then(|| format!("by {}", clean_line(&run.by.label()))),
        tail,
        tail_note,
        output: run
            .output
            .as_ref()
            .and_then(FullView::blob)
            .map(BlobFacts::of),
        output_note: match &run.output {
            Some(FullView::Deleted { by }) => Some(deleted_note(by)),
            Some(FullView::Blob(_) | FullView::Inline(_) | FullView::Lost) | None => None,
        },
        target: run_target(run, session).as_ref().map(BlobTargetView::of),
        expanded: false,
        whole: None,
        whole_note: None,
        discardable: run.discardable,
        can_stop: (waiting || run.state == ShellRunState::Running)
            && !run.stopping
            && !run.refused(),
    }
}

/// The last [`SHELL_TAIL_LINES`] lines of `run`'s tail or preview, and what
/// they leave out of the output's lines so far.
fn tail(run: &ShellRun) -> (String, Option<String>) {
    let text = clean_text(&run.tail_or_preview);
    let lines: Vec<&str> = text
        .strip_suffix('\n')
        .unwrap_or(&text)
        .split('\n')
        .collect();
    let lines = if text.is_empty() { Vec::new() } else { lines };
    let shown = &lines[lines.len().saturating_sub(SHELL_TAIL_LINES)..];
    let all = (output_lines(run) as usize).max(lines.len());
    let hidden = all - shown.len();
    let note = (hidden > 0).then(|| format!("… {hidden} earlier lines"));
    (shown.join("\n"), note)
}

/// How the run stands: waiting (and since when), running (and since when), or
/// how it ended (and what it took). No label counts: a running run says when
/// it started.
fn state(run: &ShellRun) -> (ShellRunKind, String) {
    match &run.state {
        ShellRunState::Pending | ShellRunState::Queued => {
            if let Some(outgoing) = run.outgoing.as_ref().filter(|_| run.refused()) {
                return (ShellRunKind::Refused, outgoing_label(outgoing));
            }
            let kind = if run.state == ShellRunState::Pending {
                ShellRunKind::Pending
            } else {
                ShellRunKind::Queued
            };
            (
                kind,
                queued_label(run).unwrap_or_else(|| "queued".to_owned()),
            )
        }
        ShellRunState::Running => {
            let label = match run.started_at {
                Some(since) => format!("running since {}", since.format("%H:%M:%S")),
                None => "running".to_owned(),
            };
            (ShellRunKind::Running, label)
        }
        ShellRunState::Finished(end) => {
            let kind = match end {
                ShellEnd::Exited { code: 0 } => ShellRunKind::Succeeded,
                ShellEnd::Stopped => ShellRunKind::Stopped,
                ShellEnd::Skipped => ShellRunKind::Skipped,
                ShellEnd::Exited { .. }
                | ShellEnd::Signalled { .. }
                | ShellEnd::Lost
                | ShellEnd::NotStarted { .. } => ShellRunKind::Failed,
            };
            let mut label = clean_line(&shell_end_label(end, run.when));
            if let Some((started, finished)) = run.started_at.zip(run.finished_at) {
                let took = (finished - started).to_std().unwrap_or_default();
                label.push_str(&format!(" · {}", took_label(took)));
            }
            (kind, label)
        }
    }
}

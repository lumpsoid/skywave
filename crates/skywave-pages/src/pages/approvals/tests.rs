use skywave_proto::{
    CommandKind, ContextId, Event, EventBatch, EventKind, RuleScope, RuleSuggestion,
};
use skywave_replica::{DeviceId, PairedCredentials, PairedLink, Seam, Seq};

use super::*;
use crate::pieces::AlwaysAllow;

/// A paired, online core with no engine, on its session list, and the page
/// closed.
struct Fixture {
    _dir: tempfile::TempDir,
    core: Core,
    seam: Seam,
    page: ApprovalsPage,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let seam = core.seam();
        let credentials = PairedCredentials {
            device_id: DeviceId::new(),
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: "CA".into(),
        };
        seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
            .unwrap();
        seam.set_link(PairedLink::Online { latency_ms: 5 });
        Fixture {
            _dir: dir,
            core,
            seam,
            page: ApprovalsPage::default(),
        }
    }

    fn log(&self, session: SessionId, kind: EventKind) {
        let event = Event {
            session_id: session,
            at: chrono::Utc::now(),
            command_id: None,
            context: ContextId::first_of(session),
            kind,
        };
        self.seam
            .apply_events(&EventBatch {
                from: Seq(self.seam.cursor().unwrap().0 + 1),
                events: vec![event],
            })
            .unwrap();
    }

    fn session(&self, workdir: &str) -> SessionId {
        let session = SessionId::new();
        let created = EventKind::SessionCreated {
            workdir: workdir.into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        self.log(session, created);
        session
    }

    /// `session` waits on the shell command `command`, offering one rule.
    fn asks(&self, session: SessionId, id: ApprovalId, command: &str) {
        let asked = EventKind::ApprovalRequested {
            id,
            call: None,
            tool: "Bash".into(),
            summary: format!("$ {command}"),
            input: None,
            suggestions: vec![RuleSuggestion {
                label: "Bash(git:*)".into(),
                scope: RuleScope::Project,
            }],
            shell: Some(command.into()),
        };
        self.log(session, asked);
    }

    fn call<T>(&mut self, op: impl FnOnce(&mut ApprovalsPage, ApprovalsModules<'_>) -> T) -> T {
        op(
            &mut self.page,
            ApprovalsModules {
                core: &mut self.core,
            },
        )
    }

    fn open(&mut self) -> ApprovalsScreen {
        self.page.open(1, &self.core)
    }

    /// What this device queued, in order.
    fn queued(&self) -> Vec<CommandKind> {
        let pending = self.seam.pending_outbox().unwrap();
        pending
            .into_iter()
            .map(|entry| entry.command.kind)
            .collect()
    }
}

fn waiting(screen: &ApprovalsScreen) -> Vec<ApprovalId> {
    screen.items.iter().map(|item| item.approval).collect()
}

fn here(item: &Item) -> &ApprovalAsk {
    match &item.ask {
        Ask::Here(prompt) => prompt,
        other => panic!("expected a prompt, got {other:?}"),
    }
}

fn two_ids() -> [ApprovalId; 2] {
    let mut ids = [ApprovalId::new(), ApprovalId::new()];
    ids.sort();
    ids
}

#[test]
fn it_lists_every_session_s_approvals_oldest_first_and_follows_the_log() {
    let mut f = Fixture::new();
    let [older, newer] = two_ids();
    let (a, b) = (f.session("/srv/a"), f.session("/srv/b"));
    let nothing = f.open();
    assert_eq!(nothing.empty_label, Some("Nothing waits for you"));
    f.asks(a, newer, "git status");
    let shown = f.open();
    assert_eq!(waiting(&shown), [newer]);
    assert_eq!(shown.empty_label, None);
    let prompt = here(&shown.items[0]);
    assert_eq!(prompt.title, "$ git status");
    assert_eq!(prompt.commands, [["git", "status"]]);
    // The label and the answers the session page's Now strip offers.
    assert!(prompt.can_answer);
    assert_eq!(prompt.rules, ["Bash(git:*) (project)"]);
    assert_eq!(
        prompt.always.as_ref().map(AlwaysAllow::label),
        Some("Always allow Bash(git:*) (project)")
    );
    assert_eq!(prompt.answer, None);
    assert_eq!(f.page.synced(&f.core), None);

    f.asks(b, older, "make\nmake test");
    let shown = f.page.synced(&f.core).unwrap();
    assert_eq!(waiting(&shown), [older, newer]);
    assert_eq!(shown.items[0].session, b);
    let preview = here(&shown.items[0]).preview.clone().unwrap();
    let lines: Vec<&str> = preview.lines.iter().map(|line| &*line.text).collect();
    assert_eq!(lines, ["make test"]);
}

#[test]
fn a_question_is_answered_in_its_session() {
    let mut f = Fixture::new();
    let session = f.session("/srv/a");
    let id = ApprovalId::new();
    let asked = EventKind::QuestionAsked {
        id,
        call: None,
        questions: Vec::new(),
    };
    f.log(session, asked);
    let shown = f.open();
    assert!(matches!(shown.items[0].ask, Ask::InSession { .. }));
    let same = f.call(|page, modules| page.resolve(id, Decision::Deny, None, modules));
    assert_eq!(same, Ok(Some(shown)));
    assert_eq!(f.queued(), []);
}

#[test]
fn an_answer_goes_once_and_a_late_tap_changes_nothing() {
    let mut f = Fixture::new();
    let session = f.session("/srv/a");
    let id = ApprovalId::new();
    f.asks(session, id, "git status");
    let shown = f.open();
    let mut approve = |rule| {
        f.call(|page, modules| page.resolve(id, Decision::Approve, rule, modules))
            .unwrap()
            .unwrap()
    };
    assert_eq!(approve(Some(1)), shown, "no such rule");
    assert_eq!(waiting(&approve(Some(0))), []);
    assert_eq!(waiting(&approve(None)), []);
    let answer = CommandKind::ResolveApproval {
        id,
        decision: Decision::Approve,
        rule: Some(0),
    };
    assert_eq!(f.queued(), [answer]);
}

#[test]
fn trusting_queues_each_rule_then_approves() {
    let mut f = Fixture::new();
    let session = f.session("/srv/a");
    let id = ApprovalId::new();
    f.asks(session, id, "git status");
    let shown = f.open();
    let mut trust = |rules: &[&[&str]]| {
        let rules = rules
            .iter()
            .map(|words| words.iter().map(|word| (*word).to_owned()).collect())
            .collect();
        f.call(|page, modules| page.trust_and_approve(id, rules, modules))
            .unwrap()
            .unwrap()
    };
    assert_eq!(trust(&[]), shown);
    assert_eq!(trust(&[&["git"], &["rm"]]), shown, "rm is not offered");
    assert_eq!(waiting(&trust(&[&["git"]])), []);
    let rule = CommandKind::SetSafetyRule {
        session_id: session,
        words: vec!["git".into()],
        on: true,
    };
    let approve = CommandKind::ResolveApproval {
        id,
        decision: Decision::Approve,
        rule: None,
    };
    assert_eq!(f.queued(), [rule, approve]);
}

#[test]
fn a_refused_approval_saves_none_of_its_rules() {
    let mut f = Fixture::new();
    let session = f.session("/srv/a");
    let id = ApprovalId::new();
    f.asks(session, id, "git status");
    let shown = f.open();
    // The rule's write would succeed on its own; only the approval's fails.
    f.core
        .db()
        .lock()
        .execute_batch(
            "CREATE TEMP TRIGGER refuse_approval BEFORE INSERT ON outbox
             WHEN NEW.command LIKE '%\"type\":\"resolve_approval\"%'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let rules = vec![vec!["git".to_owned()]];
    let failed = f.call(|page, modules| page.trust_and_approve(id, rules, modules));
    assert_eq!(
        failed,
        Err(ApprovalsPageError::NotSaved {
            session: shown.items[0].session_title.clone()
        })
    );
    assert_eq!(f.queued(), []);
    assert_eq!(f.open(), shown);
}

#[test]
fn an_answer_that_can_not_be_saved_says_so_and_still_waits() {
    let mut f = Fixture::new();
    let session = f.session("/srv/a");
    let id = ApprovalId::new();
    f.asks(session, id, "git status");
    let shown = f.open();
    f.core.db().refuse_writes().unwrap();
    let failed = f.call(|page, modules| page.resolve(id, Decision::Deny, None, modules));
    assert_eq!(
        failed,
        Err(ApprovalsPageError::NotSaved {
            session: shown.items[0].session_title.clone()
        })
    );
    assert_eq!(f.open(), shown);
}

#[test]
fn a_late_close_changes_nothing_and_a_closed_page_answers_nothing() {
    let mut f = Fixture::new();
    let session = f.session("/srv/a");
    let id = ApprovalId::new();
    f.open();
    f.page.open(2, &f.core);
    f.page.close(1);
    f.asks(session, id, "git status");
    assert!(f.page.synced(&f.core).is_some());

    f.page.close(2);
    let answer = f.call(|page, modules| page.resolve(id, Decision::Deny, None, modules));
    assert_eq!(answer, Ok(None));
    assert_eq!(f.queued(), []);
}

#[test]
fn a_link_that_did_not_open_says_why_while_open() {
    let mut f = Fixture::new();
    f.open();
    assert_eq!(
        f.page.link_not_opened(None),
        Err(LinkNotOpened::NoApp.into())
    );
    f.page.close(1);
    assert_eq!(f.page.link_not_opened(Some("denied".into())), Ok(None));
}

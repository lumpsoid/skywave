//! `Core` end to end without a network: actions and engine notifications
//! (through the `Seam`) in, what it shows out, all persisted.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "an integration test: a failed step fails the test"
)]

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};

use chrono::{TimeZone, Utc};
use skywave_proto::{
    ApprovalId, BlobId, BlobRef, CallId, CommandId, CommandKind, CommandResult, ContextId,
    Decision, DeviceId, Event, EventBatch, EventKind, Full, RejectReason, Seq, SessionId, ToolCall,
    ToolDisplay, ToolKind, ToolResult,
};
use skywave_replica::{
    Action, AppScreenView, Ask, Attention, BlobState, BlobStatus, CaptureFormat, ComposerMode,
    ContentHash, Core, CoreError, Delivery, DeviceRef, DeviceScanStep, Draft, Entry, FailReason,
    Fingerprint, FullView, ImageType, Link, OutboxStatus, Outgoing, OwnerRequest, PairUri,
    PairedCredentials, PairedLink, PairingStatus, Pause, Purge, Query, Request, Route, RunWhen,
    Screen, ScreenAction, ScreenDevice, ScreenImage, ScreenOutcome, ScreenRequestState, ScreenShot,
    Seam, SearchStep, ServerAddress, SessionView, SettingsView, ShellAlert, ShellEnd, ShellRun,
    ShellRunState, ShellView, Storage, Store, StoreError, TimelineItem,
};
use skywave_replica::{AttachedFile, AttachedImage};
use skywave_replica::{
    HitKind, ItemHit, SEARCH_HEAD_BYTES, SEARCH_HITS_MAX, SEARCH_STEP_HEAD_BYTES, SessionsFound,
};

fn assert_owned_snapshot<T: Clone + Send + Sync + 'static>() {}

fn addr(text: &str) -> ServerAddress {
    ServerAddress::parse(text).unwrap()
}

/// The address the device's pairing connects to.
fn current_address(seam: &Seam) -> ServerAddress {
    seam.pairing().unwrap().addresses.current().clone()
}

#[test]
fn the_screen_is_owned_clone_and_send() {
    assert_owned_snapshot::<Screen>();
    assert_owned_snapshot::<Core>();
    assert_owned_snapshot::<Seam>();
}

fn credentials() -> PairedCredentials {
    PairedCredentials {
        device_id: DeviceId::new(),
        device_key_pem: "KEY".into(),
        device_cert_pem: "CERT".into(),
        ca_cert_pem: "CA".into(),
    }
}

/// `requests` only ask to connect, with the pairing as `seam`'s core has it.
#[track_caller]
fn assert_connects(requests: &[Request], seam: &Seam) {
    let [Request::Connect(server)] = requests else {
        panic!("expected one Connect, got {requests:?}");
    };
    assert_eq!(Some(&server.pairing), seam.pairing().as_ref());
}

fn drain(requests: &Receiver<Request>) -> Vec<Request> {
    let mut out = Vec::new();
    loop {
        match requests.try_recv() {
            Ok(request) => out.push(request),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => return out,
        }
    }
}

/// A core over `dir` paired through the seam, with its request channel.
fn paired_core(dir: &Path) -> (Core, Seam, Receiver<Request>, DeviceId) {
    let mut core = Core::open_detached(dir).unwrap();
    let seam = core.seam();
    let requests = seam.take_requests().unwrap();
    core.dispatch(Action::Pair {
        address: "srv:7443".into(),
        code: "123456".into(),
        fingerprint: "ab:cd".into(),
    })
    .unwrap();
    let creds = credentials();
    let device = creds.device_id;
    seam.pairing_succeeded(&addr("srv:7443"), creds).unwrap();
    drain(&requests);
    (core, seam, requests, device)
}

fn event(session_id: SessionId, minute: u32, kind: EventKind) -> Event {
    Event {
        session_id,
        at: Utc.with_ymd_and_hms(2026, 10, 29, 11, minute, 0).unwrap(),
        command_id: kind.logged_by_command().then(skywave_proto::CommandId::new),
        context: ContextId::first_of(session_id),
        kind,
    }
}

fn session_view(screen: &Screen) -> &SessionView {
    match screen {
        Screen::Session(session) => session,
        other => panic!("expected the session screen, got {other:?}"),
    }
}

#[test]
fn pairing_runs_through_the_seam_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open_detached(dir.path()).unwrap();
    assert!(matches!(core.screen(), Screen::Pairing(_)));
    assert_eq!(core.link_facts().link, Link::Unpaired);

    let seam = core.seam();
    let requests = seam.take_requests().unwrap();
    assert!(seam.take_requests().is_none(), "one receiver");
    assert!(seam.pairing().is_none());

    let fingerprint = Fingerprint::of_der(b"ca");
    let pair = Action::Pair {
        address: "srv:7443".into(),
        code: "ABCDE12345".into(),
        fingerprint: fingerprint.to_string(),
    };
    core.dispatch(pair.clone()).unwrap();
    assert_eq!(
        drain(&requests),
        vec![Request::Pair(PairUri {
            address: addr("srv:7443"),
            code: "ABCDE12345".parse().unwrap(),
            fingerprint,
        })]
    );
    // Nothing to retry while unpaired, even mid-pairing.
    core.dispatch(Action::RetryNow).unwrap();
    assert!(drain(&requests).is_empty());
    assert_eq!(core.link_facts().link, Link::Unpaired);
    let pairing_status = |screen: Screen| match screen {
        Screen::Pairing(pairing) => pairing.status,
        other => panic!("expected pairing, got {other:?}"),
    };
    assert_eq!(
        pairing_status(core.screen()),
        PairingStatus::InProgress {
            address: addr("srv:7443")
        }
    );

    seam.pairing_failed("wrong code");
    assert_eq!(
        pairing_status(core.screen()),
        PairingStatus::Failed {
            address: "srv:7443".into(),
            reason: "wrong code".into(),
        }
    );

    core.dispatch(pair).unwrap();
    let creds = credentials();
    let device = creds.device_id;
    seam.pairing_succeeded(&addr("srv:7443"), creds).unwrap();
    assert!(matches!(drain(&requests).last(), Some(Request::Connect(_))));
    assert_eq!(core.link_facts().link, Link::Connecting);
    assert!(matches!(core.screen(), Screen::SessionList(_)));
    assert_eq!(seam.pairing().unwrap().credentials.device_id, device);
    drop((core, seam));

    // Cold start: paired, address remembered, straight to the session list.
    let core = Core::open_detached(dir.path()).unwrap();
    assert!(matches!(core.screen(), Screen::SessionList(_)));
    let seam = core.seam();
    assert_eq!(seam.pairing().unwrap().credentials.device_id, device);
    assert_eq!(current_address(&seam), addr("srv:7443"));
}

fn settings_view(core: &mut Core) -> SettingsView {
    core.dispatch(Action::Navigate(Route::Settings)).unwrap();
    match core.screen() {
        Screen::Settings(view) => view,
        other => panic!("expected settings, got {other:?}"),
    }
}

#[test]
fn a_new_server_address_reconnects_keeps_the_pairing_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, device) = paired_core(dir.path());
    core.dispatch(Action::CreateSession {
        session_id: SessionId::new(),
        workdir: "/srv/a".into(),
        conversation: None,
        worktree: None,
    })
    .unwrap();
    drain(&requests);

    core.dispatch(Action::SetServerAddress {
        address: " 10.0.0.7:7443 ".into(),
    })
    .unwrap();
    assert_connects(&drain(&requests), &seam);
    let settings = settings_view(&mut core);
    assert_eq!(settings.server_address, Some(addr("10.0.0.7:7443")));
    assert_eq!(settings.device_id, Some(device));
    drop((core, seam));

    let mut core = Core::open_detached(dir.path()).unwrap();
    let settings = settings_view(&mut core);
    assert_eq!(settings.server_address, Some(addr("10.0.0.7:7443")));
    assert_eq!(settings.device_id, Some(device), "no re-pairing");
    core.dispatch(Action::Navigate(Route::SessionList)).unwrap();
    match core.screen() {
        Screen::SessionList(list) => assert_eq!(list.creating.len(), 1, "the outbox is kept"),
        other => panic!("expected the session list, got {other:?}"),
    }
}

/// Pairing again with the same server at a new address keeps the one it
/// leaves among the others, across a restart; pairing with another server
/// drops them.
#[test]
fn pairing_again_keeps_the_left_address_until_another_server() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, _) = paired_core(dir.path());
    core.dispatch(Action::SetServerAddress {
        address: "vpn:7443".into(),
    })
    .unwrap();
    let same_ca = credentials();
    let device = same_ca.device_id;
    seam.pairing_succeeded(&addr("lan:7443"), same_ca).unwrap();
    drop((core, seam));

    let mut core = Core::open_detached(dir.path()).unwrap();
    let seam = core.seam();
    let pairing = seam.pairing().unwrap();
    assert_eq!(pairing.credentials.device_id, device);
    assert_eq!(pairing.addresses.current(), &addr("lan:7443"));
    assert_eq!(
        pairing.addresses.others(),
        [addr("srv:7443"), addr("vpn:7443")]
    );
    assert_eq!(
        settings_view(&mut core).other_addresses,
        [addr("srv:7443"), addr("vpn:7443")]
    );

    let other_ca = PairedCredentials {
        ca_cert_pem: "ANOTHER CA".into(),
        ..credentials()
    };
    seam.pairing_succeeded(&addr("lan:7443"), other_ca).unwrap();
    assert!(seam.pairing().unwrap().addresses.others().is_empty());
    assert!(settings_view(&mut core).other_addresses.is_empty());
}

#[test]
fn settings_show_the_pinned_server_fingerprint_also_after_restart() {
    let key = rcgen::KeyPair::generate().unwrap();
    let ca = rcgen::CertificateParams::new(Vec::new())
        .unwrap()
        .self_signed(&key)
        .unwrap();
    let expected = Fingerprint::of_der(ca.der());

    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open_detached(dir.path()).unwrap();
    let seam = core.seam();
    let credentials = PairedCredentials {
        ca_cert_pem: ca.pem(),
        ..credentials()
    };
    seam.pairing_succeeded(&addr("srv:7443"), credentials)
        .unwrap();
    assert_eq!(settings_view(&mut core).server_fingerprint, Some(expected));
    drop((core, seam));

    let mut core = Core::open_detached(dir.path()).unwrap();
    let settings = settings_view(&mut core);
    assert_eq!(settings.server_fingerprint, Some(expected));
    assert_eq!(
        settings.server_fingerprint.unwrap().to_string(),
        expected.to_string(),
        "the colon-separated form skywaved prints"
    );
}

#[test]
fn a_pinned_pem_without_a_certificate_has_no_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, _seam, _requests, _device) = paired_core(dir.path());
    assert_eq!(settings_view(&mut core).server_fingerprint, None);
}

#[test]
fn offline_send_is_persisted_first_and_appears_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, device) = paired_core(dir.path());
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![event(
            sid,
            0,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )],
    })
    .unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    seam.set_link(PairedLink::Reconnecting {
        attempt: 1,
        retry_at: chrono::Utc::now() + chrono::TimeDelta::seconds(2),
        offline_since: chrono::Utc::now(),
        reason: skywave_replica::LinkFailure::Unreachable,
    });

    core.dispatch(Action::SendMessage {
        session_id: sid,
        text: "fix the build".into(),
    })
    .unwrap();
    assert_eq!(drain(&requests), vec![]);
    let owner: Vec<_> = seam.take_owner_requests().unwrap().try_iter().collect();
    assert_eq!(owner, [OwnerRequest::OutboxChanged]);
    // By the time the owner hears of it, it is on disk.
    let on_disk = Store::open(dir.path()).unwrap().pending_outbox().unwrap();
    assert_eq!(on_disk.len(), 1);
    let command = on_disk[0].command.clone();
    assert_eq!(
        command.kind,
        CommandKind::SendMessage {
            session_id: sid,
            context: ContextId::first_of(sid),
            text: "fix the build".into(),
            attachments: Vec::new(),
        }
    );
    let view = core.screen();
    assert_eq!(core.link_facts().queued, 1);
    let timeline = &session_view(&view).timeline;
    // Row 0 is the session's creation.
    let queued = delivery(&timeline[1]);
    assert_eq!((queued.tries, queued.first_sent_at), (0, None));
    assert_eq!(
        timeline[1..],
        vec![TimelineItem::Pending {
            command_id: command.id,
            context: ContextId::first_of(sid),
            text: "fix the build".into(),
            images: Vec::new(),
            files: Vec::new(),
            outgoing: Outgoing::Queued,
            discardable: true,
            delivery: Some(queued),
        }]
    );

    // Reconnect: the sender drains the outbox.
    seam.set_link(PairedLink::Online { latency_ms: 80 });
    let pending = seam.pending_outbox().unwrap();
    assert_eq!(pending.len(), 1);
    assert!(seam.command_sending(command.id).unwrap());
    assert!(matches!(
        session_view(&core.screen()).timeline[1],
        TimelineItem::Pending {
            outgoing: Outgoing::Sending,
            ..
        }
    ));
    seam.command_result(command.id, &CommandResult::Accepted { seq: Seq(2) })
        .unwrap();
    seam.apply_events(&EventBatch {
        from: Seq(2),
        events: vec![Event {
            command_id: Some(command.id),
            ..event(
                sid,
                1,
                EventKind::UserMessage {
                    device_id: device,
                    text: "fix the build".into(),
                    attachments: Vec::new(),
                },
            )
        }],
    })
    .unwrap();
    let live = core.screen();
    assert_eq!(core.link_facts().queued, 0);
    let timeline = &session_view(&live).timeline;
    // Sent once, answered after; all by this device's clock.
    let done = delivery(&timeline[1]);
    let (Some(sent), Some(answered)) = (done.first_sent_at, done.answered_at) else {
        panic!("sent and answered: {done:?}");
    };
    assert_eq!(done.tries, 1);
    assert!(done.queued_at <= sent && sent <= answered);
    assert_eq!(
        timeline[1..],
        vec![TimelineItem::Logged {
            parent: None,
            seq: Seq(2),
            at: event(sid, 1, EventKind::TurnInterrupted).at,
            context: ContextId::first_of(sid),
            entry: Entry::UserMessage {
                command_id: command.id,
                text: "fix the build".into(),
                images: Vec::new(),
                from: DeviceRef {
                    id: device,
                    name: None,
                    me: true,
                },
                outgoing: Some(Outgoing::Accepted(Seq(2))),
                delivery: Some(done),
            },
        }]
    );
    drop((core, seam));

    // Cold start renders the same thing from the replica alone.
    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(core.screen(), live);
    assert_eq!(core.link_facts().link, Link::Connecting);
}

#[test]
fn a_late_answer_leaves_an_undeliverable_command_failed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, _device) = paired_core(dir.path());
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![event(
            sid,
            0,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )],
    })
    .unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    core.dispatch(Action::SendMessage {
        session_id: sid,
        text: "hi".into(),
    })
    .unwrap();
    let command = seam.pending_outbox().unwrap()[0].command.id;
    assert!(seam.command_sending(command).unwrap());
    seam.command_undeliverable(command).unwrap();
    let failed = Outgoing::Failed(FailReason::Undeliverable);
    let outgoing = |screen: &Screen| match &session_view(screen).timeline[..] {
        [_created, TimelineItem::Pending { outgoing, .. }] => *outgoing,
        other => panic!("a creation, then one pending message: {other:?}"),
    };
    assert_eq!(outgoing(&core.screen()), failed);
    assert_eq!(core.link_facts().queued, 0, "given up on, not queued");

    seam.command_result(command, &CommandResult::Accepted { seq: Seq(2) })
        .unwrap();
    let live = core.screen();
    assert_eq!(outgoing(&live), failed);
    assert_eq!(core.link_facts().queued, 0);
    let stored = Store::open(dir.path()).unwrap().outbox().unwrap();
    assert_eq!(stored[0].status, OutboxStatus::Undeliverable);
    drop((core, seam));

    // The replica alone shows the same.
    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(core.screen(), live);
}

/// An own message's delivery, pending or logged.
fn delivery(item: &TimelineItem) -> Delivery {
    match item {
        TimelineItem::Pending {
            delivery: Some(delivery),
            ..
        }
        | TimelineItem::Logged {
            entry:
                Entry::UserMessage {
                    delivery: Some(delivery),
                    ..
                },
            ..
        } => *delivery,
        other => panic!("expected an own message with its delivery, got {other:?}"),
    }
}

#[test]
fn draft_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, _) = paired_core(dir.path());
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![event(
            sid,
            0,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )],
    })
    .unwrap();
    core.dispatch(Action::SaveDraft {
        session_id: sid,
        mode: ComposerMode::Agent,
        text: "half a thöught".into(),
        cursor: 6,
        when: RunWhen::Always,
    })
    .unwrap();
    assert_eq!(drain(&requests), vec![], "drafts never reach the engine");
    drop((core, seam));

    let draft = Some(Draft {
        text: "half a thöught".into(),
        cursor: 6,
        when: RunWhen::Always,
    });
    let mut core = Core::open_detached(dir.path()).unwrap();
    let Screen::SessionList(list) = core.screen() else {
        panic!("expected the session list");
    };
    assert!(list.sessions[0].has_draft);
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(session_view(&core.screen()).draft, draft);

    // A send that cannot be stored keeps the draft, in the view and on disk.
    let send = Action::SendMessage {
        session_id: sid,
        text: "half a thöught".into(),
    };
    let conn = rusqlite::Connection::open(dir.path().join(skywave_replica::DB_FILE)).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON outbox BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
    )
    .unwrap();
    assert!(core.dispatch(send.clone()).is_err());
    assert_eq!(session_view(&core.screen()).draft, draft);
    assert_eq!(Store::open(dir.path()).unwrap().drafts().unwrap().len(), 1);

    conn.execute_batch("DROP TRIGGER full").unwrap();
    core.dispatch(send).unwrap();
    assert_eq!(session_view(&core.screen()).draft, None);
    drop(core);
    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(
        session_view(&core.screen()).draft,
        None,
        "sent with the message"
    );
}

#[test]
fn draft_images_survive_a_restart_and_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _, _) = paired_core(dir.path());
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![event(
            sid,
            0,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )],
    })
    .unwrap();
    let image = AttachedImage {
        sha256: ContentHash::of(b"a picture"),
        media_type: ImageType::Png,
        size: 9,
        width: 2,
        height: 2,
    };
    core.dispatch(Action::Attach {
        session_id: sid,
        image: image.clone(),
    })
    .unwrap();
    drop((core, seam));

    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(
        session_view(&core.screen()).draft_images,
        vec![image.clone()]
    );

    // A blank message with the image goes, and takes the draft's images.
    core.dispatch(Action::SendMessage {
        session_id: sid,
        text: " ".into(),
    })
    .unwrap();
    assert!(session_view(&core.screen()).draft_images.is_empty());
    let queued = Store::open(dir.path()).unwrap().pending_outbox().unwrap();
    assert_eq!(queued.len(), 1);
    let CommandKind::SendMessage { attachments, .. } = &queued[0].command.kind else {
        panic!("expected a message: {:?}", queued[0].command.kind);
    };
    assert_eq!(attachments, &vec![image.sha256]);

    // Taken back, the image is the draft's again, across a restart too.
    core.dispatch(Action::EditQueued(queued[0].command.id))
        .unwrap();
    assert_eq!(
        session_view(&core.screen()).draft_images,
        vec![image.clone()]
    );
    drop(core);

    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(session_view(&core.screen()).draft_images, vec![image]);
}

#[test]
fn draft_files_survive_a_restart_and_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _, _) = paired_core(dir.path());
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![event(
            sid,
            0,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )],
    })
    .unwrap();
    // The head copies the picked file into the attachments first.
    let source = dir.path().join("notes.txt");
    std::fs::write(&source, b"some notes").unwrap();
    let (sha256, size) = skywave_replica::store_attachment_file(dir.path(), &source).unwrap();
    let file = AttachedFile {
        sha256,
        name: "notes.txt".into(),
        size,
        replace: None,
    };
    core.dispatch(Action::AttachFile {
        session_id: sid,
        file: file.clone(),
    })
    .unwrap();
    drop((core, seam));

    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(session_view(&core.screen()).draft_files, vec![file.clone()]);

    // A blank message with the file goes, names it in its text, and takes
    // the draft's files.
    core.dispatch(Action::SendMessage {
        session_id: sid,
        text: " ".into(),
    })
    .unwrap();
    assert!(session_view(&core.screen()).draft_files.is_empty());
    let queued = Store::open(dir.path()).unwrap().pending_outbox().unwrap();
    assert_eq!(queued.len(), 1);
    let CommandKind::SendMessage { text, .. } = &queued[0].command.kind else {
        panic!("expected a message: {:?}", queued[0].command.kind);
    };
    assert_eq!(text, "Attached file: ./notes.txt");
    let names: Vec<AttachedFile> = queued[0].files.iter().map(|f| f.file.clone()).collect();
    assert_eq!(names, vec![file.clone()]);

    // Taken back, the file is the draft's again, across a restart too.
    core.dispatch(Action::EditQueued(queued[0].command.id))
        .unwrap();
    assert_eq!(session_view(&core.screen()).draft_files, vec![file.clone()]);
    drop(core);

    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(session_view(&core.screen()).draft_files, vec![file]);
}

#[test]
fn pairing_with_another_server_drops_the_old_sessions_from_the_view() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, _) = paired_core(dir.path());
    let created = |id, minute| {
        event(
            id,
            minute,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )
    };
    let old = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            created(old, 0),
            event(
                old,
                1,
                EventKind::AgentMessage {
                    parent: None,
                    text: "hi".into(),
                    full: None,
                },
            ),
        ],
    })
    .unwrap();
    core.dispatch(Action::SaveDraft {
        session_id: old,
        mode: ComposerMode::Agent,
        text: "unsent".into(),
        cursor: 0,
        when: RunWhen::Always,
    })
    .unwrap();
    let rows = |core: &Core| match core.screen() {
        Screen::SessionList(list) => list
            .sessions
            .iter()
            .map(|row| (row.id, row.has_draft, row.unread))
            .collect::<Vec<_>>(),
        other => panic!("expected the session list, got {other:?}"),
    };
    assert_eq!(rows(&core), vec![(old, true, 1)]);
    core.dispatch(Action::OpenSession(old)).unwrap();

    // Another CA is another server.
    let creds = PairedCredentials {
        ca_cert_pem: "ANOTHER CA".into(),
        ..credentials()
    };
    seam.pairing_succeeded(&addr("other:7443"), creds).unwrap();
    assert_connects(&drain(&requests), &seam);
    assert_eq!(rows(&core), vec![], "nothing of the old server shows");

    // The new server's log starts at seq 1; only its sessions show.
    let new = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![created(new, 2)],
    })
    .unwrap();
    assert_eq!(rows(&core), vec![(new, false, 0)]);
    drop((core, seam));
    let core = Core::open_detached(dir.path()).unwrap();
    assert_eq!(rows(&core), vec![(new, false, 0)], "and after a restart");
}

#[test]
fn gap_is_refused_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, _) = paired_core(dir.path());
    let before = core.screen();
    let err = seam
        .apply_events(&EventBatch {
            from: Seq(5),
            events: vec![event(
                SessionId::new(),
                0,
                EventKind::SessionCreated {
                    workdir: "/srv/x".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            )],
        })
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Store(StoreError::Gap {
            cursor: Seq::ZERO,
            from: Seq(5)
        })
    ));
    assert_eq!(core.screen(), before);
    assert_eq!(seam.cursor().unwrap(), Seq::ZERO);
}

#[test]
fn blob_progress_is_persisted_and_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, _) = paired_core(dir.path());
    let sid = SessionId::new();
    let blob = BlobRef {
        id: BlobId::new(),
        size: 9000,
        sha256: skywave_proto::ContentHash::of(b""),
    };
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(
                sid,
                0,
                EventKind::SessionCreated {
                    workdir: "/srv/a".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            ),
            event(
                sid,
                1,
                EventKind::ToolResult(ToolResult {
                    call: None,
                    is_error: false,
                    status: None,
                    preview: "log".into(),
                    lines: 1,
                    output: Some(Full::Blob(blob.clone())),
                }),
            ),
        ],
    })
    .unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    core.dispatch(Action::DownloadBlob(blob.id)).unwrap();
    assert_eq!(drain(&requests), vec![Request::DownloadBlob(blob.id)]);

    let output_state = |core: &Core| match &session_view(&core.screen()).timeline[1] {
        TimelineItem::Logged {
            entry:
                Entry::ToolResult {
                    output: Some(FullView::Blob(blob)),
                    ..
                },
            ..
        } => blob.state.clone(),
        other => panic!("expected the tool result, got {other:?}"),
    };
    assert_eq!(output_state(&core), BlobState::Requested { size: 9000 });
    let partial = seam.data_dir().join("blobs").join("partial");
    seam.blob_status(
        blob.id,
        BlobStatus::Downloading {
            got: 1000,
            path: partial.clone(),
        },
    )
    .unwrap();
    assert_eq!(
        output_state(&core),
        BlobState::Downloading {
            got: 1000,
            size: 9000,
            // A detached core has no link.
            paused: Some(Pause::Offline),
        }
    );
    assert!(
        seam.blob_status(BlobId::new(), BlobStatus::NotDownloaded)
            .is_err()
    );
    drop((core, seam));

    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(
        output_state(&core),
        BlobState::Downloading {
            got: 1000,
            size: 9000,
            // A detached core has no link.
            paused: Some(Pause::Offline),
        }
    );
}

#[test]
fn an_approval_no_core_alerted_on_alerts_once_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, _) = paired_core(dir.path());
    let sid = SessionId::new();
    let (news, answered, resolved) = (ApprovalId::new(), ApprovalId::new(), ApprovalId::new());
    let requested = |minute, id| {
        event(
            sid,
            minute,
            EventKind::ApprovalRequested {
                id,
                call: None,
                tool: "Bash".into(),
                summary: "ls".into(),
                input: None,
                suggestions: Vec::new(),
                shell: None,
            },
        )
    };
    // Pulled while never online: nobody was alerted.
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(
                sid,
                0,
                EventKind::SessionCreated {
                    workdir: "/srv/a".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            ),
            requested(1, news),
            requested(2, answered),
            requested(3, resolved),
        ],
    })
    .unwrap();
    core.dispatch(Action::ResolveApproval {
        id: answered,
        decision: Decision::Deny,
        rule: None,
    })
    .unwrap();
    assert_eq!(core.attention().alerts, 0);
    drop((core, seam));

    let ids = |attention: &Attention| attention.approvals.iter().map(|a| a.id).collect::<Vec<_>>();
    let core = Core::open_detached(dir.path()).unwrap();
    let seam = core.seam();
    assert_eq!(core.attention().alerts, 0, "nothing before online");
    seam.set_link(PairedLink::CatchingUp {
        have: Seq(4),
        server: Seq(5),
    });
    seam.apply_events(&EventBatch {
        from: Seq(5),
        events: vec![event(
            sid,
            4,
            EventKind::ApprovalResolved {
                id: resolved,
                decision: Decision::Approve,
                by: DeviceId::new(),
                rule: None,
            },
        )],
    })
    .unwrap();
    assert_eq!(core.attention().alerts, 0, "nor while catching up");
    seam.set_link(PairedLink::Online { latency_ms: 5 });
    let attention = core.attention();
    assert_eq!(attention.alerts, 1, "one alert, for the news only");
    assert_eq!(ids(&attention), vec![news]);
    drop((core, seam));

    // Alerted on: a later start stays quiet.
    let core = Core::open_detached(dir.path()).unwrap();
    core.seam().set_link(PairedLink::Online { latency_ms: 5 });
    let attention = core.attention();
    assert_eq!(attention.alerts, 0);
    assert_eq!(ids(&attention), vec![news]);
}

#[test]
fn deleted_session_stays_gone_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, _) = paired_core(dir.path());
    let (gone, kept) = (SessionId::new(), SessionId::new());
    let blob = BlobRef {
        id: BlobId::new(),
        size: 3,
        sha256: skywave_proto::ContentHash::of(b""),
    };
    let created = |id, minute| {
        event(
            id,
            minute,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )
    };
    let archived = EventKind::SessionArchived {
        archived: true,
        by: DeviceId::new(),
    };
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            created(gone, 0),
            created(kept, 1),
            event(
                gone,
                2,
                EventKind::ToolResult(ToolResult {
                    call: None,
                    is_error: false,
                    status: None,
                    preview: "log".into(),
                    lines: 1,
                    output: Some(Full::Blob(blob.clone())),
                }),
            ),
            event(gone, 3, archived.clone()),
        ],
    })
    .unwrap();
    // Downloaded, and a stale part file besides.
    let blobs = skywave_replica::blob_dir(dir.path());
    std::fs::create_dir_all(&blobs).unwrap();
    let (done, part) = (
        blobs.join(blob.id.0.to_string()),
        blobs.join(format!("{}.part", blob.id.0)),
    );
    std::fs::write(&done, "abc").unwrap();
    std::fs::write(&part, "a").unwrap();
    seam.blob_status(blob.id, BlobStatus::Available { path: done.clone() })
        .unwrap();
    core.dispatch(Action::SaveDraft {
        session_id: gone,
        mode: ComposerMode::Agent,
        text: "unsent".into(),
        cursor: 0,
        when: RunWhen::Always,
    })
    .unwrap();

    core.dispatch(Action::Navigate(Route::ArchivedSessions))
        .unwrap();
    core.dispatch(Action::DeleteSessionsLocally {
        session_ids: vec![gone],
    })
    .unwrap();
    assert_eq!(drain(&requests), [], "its blob goes with its events");
    assert_eq!(core.purge_step().unwrap(), Purge::Done);
    assert_eq!(drain(&requests), [Request::BlobsPurged(vec![blob.id])]);
    assert!(!done.exists() && !part.exists(), "its files are gone");
    let listed = |core: &Core| match core.screen() {
        Screen::SessionList(list) => (list.sessions.len(), list.other_count),
        other => panic!("expected the session list, got {other:?}"),
    };
    assert_eq!(listed(&core), (0, 1));

    // The log goes on: the session is used elsewhere, which would bring it
    // back. The cursor moves; the session stays gone.
    let again = |seam: &Seam, from| {
        seam.apply_events(&EventBatch {
            from: Seq(from),
            events: vec![event(gone, 10, archived.clone())],
        })
        .unwrap()
    };
    assert_eq!(again(&seam, 5).cursor, Seq(5));
    assert_eq!(listed(&core), (0, 1));
    drop((core, seam));

    let mut core = Core::open_detached(dir.path()).unwrap();
    let seam = core.seam();
    assert_eq!(again(&seam, 6).cursor, Seq(6));
    core.dispatch(Action::Navigate(Route::ArchivedSessions))
        .unwrap();
    assert_eq!(listed(&core), (0, 1));
    core.dispatch(Action::OpenSession(gone)).unwrap();
    assert_eq!(listed(&core), (0, 1), "it does not open");
    let store = Store::open(dir.path()).unwrap();
    assert!(store.session_events(gone).unwrap().is_empty());
    assert_eq!(store.blob(blob.id).unwrap(), None);
    assert!(
        !store
            .load()
            .unwrap()
            .drafts
            .keys()
            .any(|(id, _)| *id == gone)
    );
}

/// Between the ack of this device's switch and the pull of its event, the
/// replica still names the old context: a message sent then goes to the
/// switch's context all the same, or the server would refuse it.
#[test]
fn a_message_after_an_acked_switch_not_yet_pulled_goes_to_the_switch_context() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, me) = paired_core(dir.path());
    let sid = SessionId::new();
    let first = ContextId::first_of(sid);
    let later = ContextId::new();
    let elsewhere = DeviceId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(
                sid,
                0,
                EventKind::SessionCreated {
                    workdir: "/srv/a".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            ),
            Event {
                context: later,
                ..event(
                    sid,
                    1,
                    EventKind::ContextStarted {
                        by: elsewhere,
                        name: "velvet walrus".into(),
                    },
                )
            },
        ],
    })
    .unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    let sent_to = |core: &mut Core, text: &str| {
        core.dispatch(Action::SendMessage {
            session_id: sid,
            text: text.into(),
        })
        .unwrap();
        let outbox = seam.pending_outbox().unwrap();
        match &outbox.last().unwrap().command.kind {
            CommandKind::SendMessage {
                context, text: t, ..
            } if t == text => *context,
            other => panic!("expected the message, got {other:?}"),
        }
    };
    // The control: before the switch, messages go to the newer context.
    assert_eq!(session_view(&core.screen()).context, later);
    assert_eq!(sent_to(&mut core, "before"), later);

    core.dispatch(Action::SwitchContext {
        session_id: sid,
        context: first,
    })
    .unwrap();
    let switch = seam
        .pending_outbox()
        .unwrap()
        .into_iter()
        .find(|e| matches!(e.command.kind, CommandKind::SwitchContext { .. }))
        .unwrap()
        .command
        .id;
    assert!(seam.command_sending(switch).unwrap());
    seam.command_result(switch, &CommandResult::Accepted { seq: Seq(4) })
        .unwrap();
    // Acked at seq 4, the replica at seq 2: the window.
    assert_eq!(seam.cursor().unwrap(), Seq(2));
    let view = session_view(&core.screen()).clone();
    assert_eq!(view.context, first);
    assert_eq!(view.switch, Some(Outgoing::Accepted(Seq(4))));
    assert_eq!(sent_to(&mut core, "in the window"), first);

    // Pulled: the replica says the same, and the switch is settled.
    seam.apply_events(&EventBatch {
        from: Seq(3),
        events: vec![
            Event {
                command_id: Some(skywave_proto::CommandId::new()),
                context: later,
                ..event(
                    sid,
                    2,
                    EventKind::UserMessage {
                        device_id: elsewhere,
                        text: "x".into(),
                        attachments: Vec::new(),
                    },
                )
            },
            Event {
                command_id: Some(switch),
                context: first,
                ..event(sid, 3, EventKind::ContextSwitched { by: me })
            },
        ],
    })
    .unwrap();
    let view = session_view(&core.screen()).clone();
    assert_eq!((view.context, view.switch), (first, None));
    assert_eq!(sent_to(&mut core, "after"), first);
}

/// Moving the current context through the core: the clear and the move go
/// out in that order, and the new session opens, loaded from the store,
/// only once the move's own event is pulled, the pull split between the
/// new session and the move.
#[test]
fn a_moved_context_opens_its_new_session_once_the_move_is_pulled() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, me) = paired_core(dir.path());
    let sid = SessionId::new();
    let start = ContextId::first_of(sid);
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(
                sid,
                0,
                EventKind::SessionCreated {
                    workdir: "/srv/a".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            ),
            event(
                sid,
                1,
                EventKind::UserMessage {
                    device_id: DeviceId::new(),
                    text: "fix it".into(),
                    attachments: Vec::new(),
                },
            ),
            event(
                sid,
                2,
                EventKind::SessionStateChanged(skywave_proto::SessionState::AgentWorking),
            ),
        ],
    })
    .unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    core.dispatch(Action::MoveContext {
        session_id: sid,
        context: start,
    })
    .unwrap();
    let outbox = seam.pending_outbox().unwrap();
    let [clear, moved] = &outbox[..] else {
        panic!("expected a clear and a move: {outbox:?}");
    };
    let CommandKind::ClearContext {
        context: fresh,
        name,
        ..
    } = clear.command.kind.clone()
    else {
        panic!("expected the clear first, got {clear:?}");
    };
    assert_eq!(
        moved.command.kind,
        CommandKind::MoveContext {
            session_id: sid,
            context: start,
            name: "start".into(),
        }
    );
    let (clear, moved) = (clear.command.id, moved.command.id);
    for (command, seq) in [(clear, Seq(4)), (moved, Seq(6))] {
        assert!(seam.command_sending(command).unwrap());
        seam.command_result(command, &CommandResult::Accepted { seq })
            .unwrap();
    }

    let new = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(4),
        events: vec![
            Event {
                command_id: Some(clear),
                context: fresh,
                ..event(sid, 3, EventKind::ContextStarted { by: me, name })
            },
            Event {
                command_id: None,
                ..event(
                    new,
                    4,
                    EventKind::SessionCreated {
                        workdir: "/srv/a".into(),
                        context_name: "start".into(),
                        from: Some(skywave_proto::SessionOrigin::Context(
                            skywave_proto::ContextRef {
                                session: sid,
                                context: start,
                            },
                        )),
                        worktree: None,
                    },
                )
            },
        ],
    })
    .unwrap();
    assert_eq!(
        session_view(&core.screen()).id,
        sid,
        "the move is not in yet"
    );

    seam.apply_events(&EventBatch {
        from: Seq(6),
        events: vec![Event {
            command_id: Some(moved),
            context: start,
            ..event(sid, 5, EventKind::ContextMoved { to: new, by: me })
        }],
    })
    .unwrap();
    let view = session_view(&core.screen()).clone();
    assert_eq!(view.id, new);
    assert!(
        matches!(
            view.timeline.first(),
            Some(TimelineItem::Logged {
                entry: Entry::MovedFrom { from, name },
                ..
            }) if from.id == sid && from.title.as_deref() == Some("fix it") && name == "start"
        ),
        "{:?}",
        view.timeline
    );
}

/// The messages of `timeline`, with the `Agent` call each belongs to.
fn messages(timeline: &[TimelineItem]) -> Vec<(Option<skywave_proto::CallId>, String)> {
    timeline
        .iter()
        .filter_map(|item| match item {
            TimelineItem::Logged {
                parent,
                entry: Entry::AgentMessage { text, .. },
                ..
            } => Some((*parent, text.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_claude_subagents_steps_are_logged_under_its_call_and_kept_off_the_main_timeline() {
    use skywave_proto::{AgentSettings, AgentWork, Command, CommandId, CommandResult};
    use skywaved::agent::EventMapper;
    use skywaved::agent::claude_code::protocol::Protocol;
    use skywaved::{EventLog, Storage};

    // The daemon: the `subagent` recording through the Claude Code
    // protocol and the event mapper into a log.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let workdir = root.join("project");
    std::fs::create_dir_all(&workdir).unwrap();
    let mut storage = Storage::open(tmp.path().join("data")).unwrap();
    let log = EventLog::open(&storage.db, vec![root]).unwrap();
    let create = Command {
        id: CommandId::new(),
        kind: CommandKind::CreateSession {
            session_id: SessionId::new(),
            workdir: workdir.to_str().unwrap().to_owned(),
            conversation: None,
            worktree: None,
            mode: None,
            safety_check: false,
        },
    };
    let CommandResult::Accepted { .. } = log
        .handle(&mut storage.db, DeviceId::new(), &create)
        .unwrap()
    else {
        panic!("session not created");
    };
    let sid = log.read(&storage.db, Seq::ZERO, 1).unwrap().events[0].session_id;
    let mut mapper = EventMapper::new(
        sid,
        ContextId::first_of(sid),
        AgentSettings::default(),
        AgentWork::default(),
    );
    let recording = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../skywaved/tests/fixtures/claude-code/subagent.ndjson"),
    )
    .unwrap();
    let mut protocol = Protocol::new(uuid::Uuid::new_v4(), false);
    let mut events = protocol.start().events;
    // The `uuid` the protocol gave each message, by the recorded one.
    let mut ours = std::collections::HashMap::new();
    for line in recording.lines().filter(|l| !l.trim().is_empty()) {
        let record: serde_json::Value = serde_json::from_str(line).unwrap();
        let mut msg = record["msg"].clone();
        match record["dir"].as_str().unwrap() {
            "in" if msg["type"] == "user" => {
                let text = msg["message"]["content"].as_str().unwrap().to_owned();
                let out = protocol.send_message(text);
                ours.insert(msg["uuid"].clone(), out.writes[0]["uuid"].clone());
                events.extend(out.events);
            }
            "out" => {
                // The CLI names our messages by the ids we gave them.
                if let Some(id) = ours.get(&msg["command_uuid"]) {
                    msg["command_uuid"] = id.clone();
                }
                events.extend(protocol.on_line(&msg.to_string()).events);
            }
            // The protocol answers the CLI's hook calls itself. The
            // subagent's Write approval was answered by the recording's
            // head; this test is about where the steps land, not the answer.
            _ => {}
        }
    }
    for event in events {
        mapper.apply(&log, &mut storage, event).unwrap();
    }
    let batch = log.read(&storage.db, Seq::ZERO, 1000).unwrap();
    let logged: Vec<(Option<skywave_proto::CallId>, String)> = batch
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::AgentMessage { parent, text, .. } => Some((*parent, text.clone())),
            _ => None,
        })
        .collect();
    let agent_call = batch
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::ToolCall(call) if call.name == "Agent" => call.call,
            _ => None,
        })
        .expect("the Agent call");
    assert!(
        logged.contains(&(Some(agent_call), "WRITTEN".to_owned())),
        "{logged:?}"
    );

    // The client: the log through the core.
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, _) = paired_core(dir.path());
    seam.apply_events(&batch).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    let main = messages(&session_view(&core.screen()).timeline);
    // Positive control: the main agent's own text is on the main timeline.
    assert!(main.contains(&(None, "NOTED".to_owned())), "{main:?}");
    assert!(main.iter().all(|(parent, _)| parent.is_none()), "{main:?}");
    assert!(!main.iter().any(|(_, text)| text == "WRITTEN"), "{main:?}");
    // The subagent's own view has it.
    core.dispatch(Action::ViewSubagent {
        session_id: sid,
        call: Some(agent_call),
    })
    .unwrap();
    assert_eq!(
        messages(&session_view(&core.screen()).timeline),
        [(Some(agent_call), "WRITTEN".to_owned())]
    );
}

/// A core over `dir` paired, with one session `sid` in its replica, open.
fn core_with_session(dir: &Path) -> (Core, Seam, Receiver<Request>, SessionId) {
    let (mut core, seam, requests, _) = paired_core(dir);
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![event(
            sid,
            0,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )],
    })
    .unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    (core, seam, requests, sid)
}

/// The shell runs queued in the replica, in send order: (id, command, when).
fn queued_runs(dir: &Path) -> Vec<(skywave_proto::CommandId, String, RunWhen)> {
    Store::open(dir)
        .unwrap()
        .pending_outbox()
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.command.kind {
            CommandKind::RunShell { command, when, .. } => Some((e.command.id, command, when)),
            _ => None,
        })
        .collect()
}

fn run_shell(session_id: SessionId, command: &str, when: RunWhen) -> Action {
    Action::RunShell {
        session_id,
        command: command.into(),
        when,
    }
}

#[test]
fn a_shell_run_is_queued_as_the_head_wrote_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, sid) = core_with_session(dir.path());
    let owner = seam.take_owner_requests().unwrap();

    // Blank, or for an unknown session: nothing is queued.
    core.dispatch(run_shell(sid, " \n\t", RunWhen::OnSuccess))
        .unwrap();
    core.dispatch(run_shell(SessionId::new(), "ls", RunWhen::Always))
        .unwrap();
    assert_eq!(drain(&requests), vec![]);
    assert_eq!(owner.try_iter().count(), 0);
    assert!(queued_runs(dir.path()).is_empty());

    // The text and the condition go out verbatim, untrimmed.
    core.dispatch(run_shell(sid, "  make test \n", RunWhen::OnFailure))
        .unwrap();
    assert_eq!(drain(&requests), vec![]);
    let asked: Vec<_> = owner.try_iter().collect();
    assert_eq!(asked, [OwnerRequest::OutboxChanged]);
    let runs = queued_runs(dir.path());
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (runs[0].1.as_str(), runs[0].2),
        ("  make test \n", RunWhen::OnFailure)
    );
    let stored = Store::open(dir.path()).unwrap().pending_outbox().unwrap();
    assert!(matches!(
        stored[0].command.kind,
        CommandKind::RunShell { session_id, .. } if session_id == sid
    ));

    // A stop is queued as asked for, naming the run.
    core.dispatch(Action::StopShell {
        session_id: sid,
        run: runs[0].0,
    })
    .unwrap();
    let stored = Store::open(dir.path()).unwrap().pending_outbox().unwrap();
    assert!(matches!(
        stored[1].command.kind,
        CommandKind::StopShell { session_id, run } if session_id == sid && run == runs[0].0
    ));
}

#[test]
fn offline_runs_keep_their_order_and_go_back_into_the_shell_draft() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, sid) = core_with_session(dir.path());
    let agent_draft = Draft {
        text: "a message".into(),
        cursor: 2,
        when: RunWhen::Always,
    };
    core.dispatch(Action::SaveDraft {
        session_id: sid,
        mode: ComposerMode::Agent,
        text: agent_draft.text.clone(),
        cursor: agent_draft.cursor,
        when: RunWhen::Always,
    })
    .unwrap();
    for (command, when) in [
        ("cargo build", RunWhen::Always),
        ("cargo test", RunWhen::OnSuccess),
        ("git status", RunWhen::OnFailure),
    ] {
        core.dispatch(run_shell(sid, command, when)).unwrap();
    }
    let runs = queued_runs(dir.path());
    let texts = |runs: &[(skywave_proto::CommandId, String, RunWhen)]| {
        runs.iter().map(|r| r.1.clone()).collect::<Vec<_>>()
    };
    assert_eq!(texts(&runs), ["cargo build", "cargo test", "git status"]);

    core.dispatch(Action::Discard(runs[0].0)).unwrap();
    let left = queued_runs(dir.path());
    assert_eq!(texts(&left), ["cargo test", "git status"]);

    // The shell draft gets the run's text and condition; the agent draft
    // stays as it was.
    core.dispatch(Action::SaveDraft {
        session_id: sid,
        mode: ComposerMode::Shell,
        text: "ls".into(),
        cursor: 2,
        when: RunWhen::Always,
    })
    .unwrap();
    let rev = session_view(&core.screen()).draft_rev;
    core.dispatch(Action::EditQueued(left[0].0)).unwrap();
    let shell_draft = Draft {
        text: "cargo test\nls".into(),
        cursor: "cargo test".len(),
        when: RunWhen::OnSuccess,
    };
    let view = core.screen();
    let view = session_view(&view);
    assert_eq!(view.shell_draft, Some(shell_draft.clone()));
    assert_eq!(view.draft, Some(agent_draft.clone()));
    assert!(view.draft_rev > rev, "heads refill their composer");
    assert_eq!(texts(&queued_runs(dir.path())), ["git status"]);

    // On disk too.
    drop((core, seam));
    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    let view = core.screen();
    assert_eq!(session_view(&view).shell_draft, Some(shell_draft));
    assert_eq!(session_view(&view).draft, Some(agent_draft));
}

#[test]
fn drafts_per_mode_and_the_composer_mode_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, sid) = core_with_session(dir.path());
    assert_eq!(session_view(&core.screen()).mode, ComposerMode::Agent);
    let save = |mode, text: &str, when| Action::SaveDraft {
        session_id: sid,
        mode,
        text: text.into(),
        cursor: 1,
        when,
    };
    core.dispatch(save(ComposerMode::Agent, "hello", RunWhen::OnFailure))
        .unwrap();
    core.dispatch(save(ComposerMode::Shell, "ls -l", RunWhen::OnSuccess))
        .unwrap();
    core.dispatch(Action::SetComposerMode {
        session_id: sid,
        mode: ComposerMode::Shell,
    })
    .unwrap();
    assert_eq!(drain(&requests), vec![], "all of it stays on this device");
    drop((core, seam));

    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    let view = core.screen();
    let view = session_view(&view);
    assert_eq!(view.mode, ComposerMode::Shell);
    let draft = |text: &str, when| {
        Some(Draft {
            text: text.into(),
            cursor: 1,
            when,
        })
    };
    assert_eq!(
        view.draft,
        draft("hello", RunWhen::Always),
        "an agent draft runs on no condition"
    );
    assert_eq!(view.shell_draft, draft("ls -l", RunWhen::OnSuccess));

    // A shell draft with a condition picked before typing is kept blank;
    // a blank one with none goes.
    core.dispatch(save(ComposerMode::Shell, "", RunWhen::OnFailure))
        .unwrap();
    assert_eq!(
        session_view(&core.screen()).shell_draft,
        Some(Draft {
            text: String::new(),
            cursor: 0,
            when: RunWhen::OnFailure,
        })
    );
    core.dispatch(save(ComposerMode::Shell, " ", RunWhen::Always))
        .unwrap();
    assert_eq!(session_view(&core.screen()).shell_draft, None);

    // Back to the agent, kept too.
    core.dispatch(Action::SetComposerMode {
        session_id: sid,
        mode: ComposerMode::Agent,
    })
    .unwrap();
    drop(core);
    let mut core = Core::open_detached(dir.path()).unwrap();
    core.dispatch(Action::OpenSession(sid)).unwrap();
    assert_eq!(session_view(&core.screen()).mode, ComposerMode::Agent);
}

#[test]
fn snippets_of_both_kinds_with_the_same_text_coexist() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, sid) = core_with_session(dir.path());
    for kind in [
        ComposerMode::Agent,
        ComposerMode::Shell,
        ComposerMode::Shell,
    ] {
        core.dispatch(Action::SaveSnippet {
            name: String::new(),
            text: "make test".into(),
            kind,
        })
        .unwrap();
    }
    drop((core, seam));
    let mut core = Core::open_detached(dir.path()).unwrap();
    let mut kinds = Vec::new();
    for mode in [ComposerMode::Agent, ComposerMode::Shell] {
        core.dispatch(Action::SetComposerMode {
            session_id: sid,
            mode,
        })
        .unwrap();
        let composer = core.session_composer(sid).unwrap();
        kinds.extend(
            composer
                .snippets
                .iter()
                .map(|s| (s.text.clone(), s.kind == ComposerMode::Shell)),
        );
    }
    kinds.sort();
    assert_eq!(
        kinds,
        [
            ("make test".to_owned(), false),
            ("make test".to_owned(), true)
        ],
        "one per kind"
    );
}

/// A paired core with one session `sid` in its replica, open, and a log to
/// feed it shell events with.
struct ShellLog {
    core: Core,
    seam: Seam,
    dir: tempfile::TempDir,
    sid: SessionId,
    me: DeviceId,
    next: u64,
}

impl ShellLog {
    fn new() -> ShellLog {
        let dir = tempfile::tempdir().unwrap();
        let (core, seam, _requests, me) = paired_core(dir.path());
        let sid = SessionId::new();
        let mut log = ShellLog {
            core,
            seam,
            dir,
            sid,
            me,
            next: 1,
        };
        log.batch(vec![(
            0,
            None,
            EventKind::SessionCreated {
                workdir: "/srv/a".into(),
                context_name: "start".into(),
                from: None,
                worktree: None,
            },
        )]);
        log.core.dispatch(Action::OpenSession(sid)).unwrap();
        log
    }

    /// Delivers `events` as one batch: each at that many seconds past noon,
    /// logged by the command named with it.
    fn batch(&mut self, events: Vec<(i64, Option<CommandId>, EventKind)>) {
        let from = Seq(self.next);
        self.next += events.len() as u64;
        let noon = Utc.with_ymd_and_hms(2026, 10, 29, 12, 0, 0).unwrap();
        let events = events
            .into_iter()
            .map(|(secs, command_id, kind)| Event {
                session_id: self.sid,
                at: noon + chrono::Duration::seconds(secs),
                command_id,
                context: ContextId::first_of(self.sid),
                kind,
            })
            .collect();
        self.seam
            .apply_events(&EventBatch { from, events })
            .unwrap();
    }

    /// Queues a run from this device and returns its id.
    fn run(&mut self, command: &str) -> CommandId {
        self.core
            .dispatch(run_shell(self.sid, command, RunWhen::Always))
            .unwrap();
        queued_runs(self.dir.path()).last().unwrap().0
    }

    fn shell(&self) -> ShellView {
        session_view(&self.core.screen()).shell.clone()
    }

    fn attention(&self) -> Attention {
        self.core.attention()
    }
}

fn requested(command: &str, by: DeviceId) -> EventKind {
    EventKind::ShellRequested {
        command: command.into(),
        when: RunWhen::Always,
        by,
    }
}

fn started(run: CommandId, cwd: &str) -> EventKind {
    EventKind::ShellStarted {
        run,
        cwd: cwd.into(),
    }
}

/// A finish with no output that started at `started_at` seconds past noon.
fn finished(
    run: CommandId,
    by: DeviceId,
    started_at: Option<i64>,
    command_line: &str,
    end: ShellEnd,
) -> EventKind {
    let noon = Utc.with_ymd_and_hms(2026, 10, 29, 12, 0, 0).unwrap();
    EventKind::ShellFinished {
        run,
        by,
        started_at: started_at.map(|s| noon + chrono::Duration::seconds(s)),
        command_line: command_line.into(),
        end,
        cwd: None,
        preview: String::new(),
        lines: 0,
        output: None,
        truncated: false,
    }
}

fn run_of(shell: &ShellView, run: CommandId) -> &ShellRun {
    shell
        .runs
        .iter()
        .find(|r| r.run == run)
        .expect("the run is shown")
}

#[test]
fn shell_history_follows_the_log() {
    let mut log = ShellLog::new();
    let me = log.me;
    log.batch(vec![
        (1, None, requested("ls", me)),
        (2, None, requested("make", me)),
    ]);
    assert_eq!(
        *log.core.session_composer(log.sid).unwrap().shell_history,
        vec!["make", "ls"]
    );

    log.batch(vec![(3, None, requested("ls", me))]);
    assert_eq!(
        *log.core.session_composer(log.sid).unwrap().shell_history,
        vec!["ls", "make"]
    );

    // Reopened, the list is loaded from the log. The seam holds a core handle
    // too, and with it the data dir's lock.
    drop(log.seam);
    drop(log.core);
    let reopened = Core::open_detached(log.dir.path()).unwrap();
    assert_eq!(
        *reopened.session_composer(log.sid).unwrap().shell_history,
        vec!["ls", "make"]
    );
}

#[test]
fn shell_runs_fold_from_the_log_and_this_devices_outbox() {
    let mut log = ShellLog::new();
    let other = DeviceId::new();
    let me = log.me;
    let noon = Utc.with_ymd_and_hms(2026, 10, 29, 12, 0, 0).unwrap();
    let at = |s: i64| noon + chrono::Duration::seconds(s);
    assert_eq!(log.shell(), ShellView::default(), "nothing yet");

    // This device's runs: one logged, one sent without an answer, one
    // refused and one still queued here.
    let logged = log.run("make test");
    let sending = log.run("cargo build");
    let refused = log.run("bad");
    let queued = log.run("ls");
    log.seam.command_sending(logged).unwrap();
    log.seam
        .command_result(logged, &CommandResult::Accepted { seq: Seq(2) })
        .unwrap();
    log.batch(vec![(1, Some(logged), requested("make test", me))]);
    log.seam.command_sending(refused).unwrap();
    log.seam
        .command_result(
            refused,
            &CommandResult::Rejected {
                reason: RejectReason::BadShellCommand,
            },
        )
        .unwrap();
    log.seam.command_sending(sending).unwrap();

    // Another device's run, started, with output coming in.
    let theirs = CommandId::new();
    log.batch(vec![
        (2, Some(theirs), requested("sleep 30", other)),
        (3, None, started(theirs, "/srv/a")),
        (
            4,
            None,
            EventKind::ShellOutput {
                run: theirs,
                tail: "one".into(),
                lines: 1,
                bytes: 4,
            },
        ),
    ]);
    let shell = log.shell();
    let order: Vec<CommandId> = shell.runs.iter().map(|r| r.run).collect();
    assert_eq!(
        order,
        [logged, theirs, sending, refused, queued],
        "logged in log order, then this device's in send order"
    );
    assert_eq!(shell.cwd.as_deref(), Some("/srv/a"));

    let mine = run_of(&shell, logged);
    assert_eq!(mine.state, ShellRunState::Queued);
    assert_eq!(mine.requested_at, Some(at(1)));
    assert_eq!(mine.outgoing, Some(Outgoing::Accepted(Seq(2))));
    assert!(!mine.discardable);
    assert!(mine.by.me);

    let run = run_of(&shell, theirs);
    assert_eq!(run.state, ShellRunState::Running);
    assert_eq!(run.started_at, Some(at(3)));
    assert_eq!((run.tail_or_preview.as_str(), run.lines), ("one", 1));
    assert_eq!(
        (run.by.id, run.by.me, run.outgoing),
        (other, false, None),
        "another device's"
    );
    assert!(!run.stopping);

    let run = run_of(&shell, sending);
    assert_eq!(
        (&run.state, run.outgoing, run.discardable),
        (&ShellRunState::Pending, Some(Outgoing::Sending), true)
    );
    assert!(run.delivery.is_some());
    let run = run_of(&shell, refused);
    assert_eq!(
        (&run.state, run.outgoing, run.discardable),
        (
            &ShellRunState::Pending,
            Some(Outgoing::Failed(FailReason::Rejected(
                RejectReason::BadShellCommand
            ))),
            true
        ),
        "a refused run stays in sight to take back"
    );
    let run = run_of(&shell, queued);
    assert_eq!(
        (&run.state, run.outgoing, run.discardable, run.by.me),
        (&ShellRunState::Pending, Some(Outgoing::Queued), true, true)
    );

    // The tail follows the newest output; another device's stop is logged.
    log.batch(vec![
        (
            5,
            None,
            EventKind::ShellOutput {
                run: theirs,
                tail: "one\ntwo".into(),
                lines: 2,
                bytes: 8,
            },
        ),
        (
            6,
            Some(CommandId::new()),
            EventKind::ShellStopRequested {
                run: theirs,
                by: other,
            },
        ),
    ]);
    let shell = log.shell();
    let run = run_of(&shell, theirs);
    assert_eq!((run.tail_or_preview.as_str(), run.lines), ("one\ntwo", 2));
    assert!(run.stopping, "a logged stop");
    assert!(!run_of(&shell, logged).stopping);

    // This device's stop on its way counts; a refused one does not.
    log.core
        .dispatch(Action::StopShell {
            session_id: log.sid,
            run: logged,
        })
        .unwrap();
    log.core
        .dispatch(Action::StopShell {
            session_id: log.sid,
            run: sending,
        })
        .unwrap();
    let stops: Vec<CommandId> = log
        .seam
        .pending_outbox()
        .unwrap()
        .into_iter()
        .filter(|e| matches!(e.command.kind, CommandKind::StopShell { .. }))
        .map(|e| e.command.id)
        .collect();
    log.seam.command_sending(stops[1]).unwrap();
    log.seam
        .command_result(
            stops[1],
            &CommandResult::Rejected {
                reason: RejectReason::UnknownRun,
            },
        )
        .unwrap();
    let shell = log.shell();
    assert!(run_of(&shell, logged).stopping, "own stop queued");
    assert!(!run_of(&shell, sending).stopping, "own stop refused");

    // Finished: the preview, the blob and the cwd it ended in.
    let blob = BlobRef {
        id: BlobId::new(),
        size: 9000,
        sha256: skywave_proto::ContentHash::of(b""),
    };
    log.batch(vec![(
        40,
        None,
        EventKind::ShellFinished {
            run: theirs,
            by: other,
            started_at: Some(at(3)),
            command_line: "sleep 30".into(),
            end: ShellEnd::Stopped,
            cwd: Some("/srv/b".into()),
            preview: "two".into(),
            lines: 900,
            output: Some(blob.clone()),
            truncated: true,
        },
    )]);
    let shell = log.shell();
    let run = run_of(&shell, theirs);
    assert_eq!(run.state, ShellRunState::Finished(ShellEnd::Stopped));
    assert_eq!(run.finished_at, Some(at(40)));
    assert_eq!((run.tail_or_preview.as_str(), run.lines), ("two", 900));
    assert_eq!(
        run.output
            .as_ref()
            .and_then(FullView::blob)
            .map(|b| (b.id, b.state.clone())),
        Some((blob.id, BlobState::NotDownloaded { size: 9000 }))
    );
    assert!(run.truncated);
    assert_eq!(shell.cwd.as_deref(), Some("/srv/b"), "where it ended");

    // A later start says where the next run is.
    log.batch(vec![(41, None, started(logged, "/srv/a"))]);
    assert_eq!(log.shell().cwd.as_deref(), Some("/srv/a"));

    // The shell view is session-wide: narrowing the timeline leaves it.
    let before = log.shell();
    log.core
        .dispatch(Action::ViewContext {
            session_id: log.sid,
            context: Some(ContextId::first_of(log.sid)),
        })
        .unwrap();
    assert_eq!(log.shell(), before);
}

#[test]
fn every_shell_end_shows_as_its_run_finished() {
    let mut log = ShellLog::new();
    let other = DeviceId::new();
    let ends = [
        ShellEnd::Exited { code: 0 },
        ShellEnd::Exited { code: 2 },
        ShellEnd::Signalled { signal: 9 },
        ShellEnd::Stopped,
        ShellEnd::Skipped,
        ShellEnd::Lost,
        ShellEnd::NotStarted {
            reason: "no shell".into(),
        },
    ];
    let mut runs = Vec::new();
    for (i, end) in ends.iter().enumerate() {
        let run = CommandId::new();
        let s = i as i64 * 10;
        // A skipped run never starts; the rest do.
        let start = (*end != ShellEnd::Skipped).then_some(s + 1);
        let mut events = vec![(s, Some(run), requested("x", other))];
        if let Some(start) = start {
            events.push((start, None, started(run, "/srv/a")));
        }
        events.push((s + 2, None, finished(run, other, start, "x", end.clone())));
        log.batch(events);
        runs.push(run);
    }
    let shell = log.shell();
    let states: Vec<ShellRunState> = runs
        .iter()
        .map(|run| run_of(&shell, *run).state.clone())
        .collect();
    let expected: Vec<ShellRunState> = ends.into_iter().map(ShellRunState::Finished).collect();
    assert_eq!(states, expected);
    let skipped = run_of(&shell, runs[4]);
    assert_eq!(skipped.started_at, None, "a skipped run never started");
}

#[test]
fn shell_commands_are_newest_first_without_repeats() {
    let mut log = ShellLog::new();
    let other = DeviceId::new();
    let me = log.me;
    let (a, b, c) = (CommandId::new(), CommandId::new(), CommandId::new());
    log.batch(vec![
        (0, Some(a), requested("ls", other)),
        (1, Some(b), requested("make", me)),
        (2, Some(c), requested("make", other)),
    ]);
    log.run("ls");
    log.run("cargo test");
    assert_eq!(log.shell().commands(), ["cargo test", "ls", "make", "ls"]);
}

#[test]
fn a_long_run_of_this_device_alerts_once_wherever_it_finished() {
    let mut log = ShellLog::new();
    let me = log.me;
    let title = session_view(&log.core.screen()).title.clone();
    assert_eq!(log.attention().shell_alerts, 0);

    // Away from the session, catching up; the request and the start come
    // in an earlier batch than the finish.
    log.core.dispatch(Action::Back).unwrap();
    log.seam.set_link(PairedLink::CatchingUp {
        have: Seq(1),
        server: Seq(9),
    });
    let run = CommandId::new();
    log.batch(vec![
        (0, Some(run), requested("make test\nmake lint", me)),
        (1, None, started(run, "/srv/a")),
    ]);
    assert_eq!(log.attention().shell_alerts, 0, "not finished yet");
    log.batch(vec![(
        13,
        None,
        finished(run, me, Some(1), "make test", ShellEnd::Exited { code: 1 }),
    )]);
    let attention = log.attention();
    assert_eq!(attention.shell_alerts, 1, "12 s");
    assert_eq!(
        attention.last_shell,
        Some(ShellAlert {
            session_id: log.sid,
            title,
            command_line: "make test".into(),
            end: ShellEnd::Exited { code: 1 },
        })
    );
    log.seam.set_link(PairedLink::Online { latency_ms: 5 });
    assert_eq!(log.attention().shell_alerts, 1, "once");

    // Too short, another device's, never started: no alert.
    let other = DeviceId::new();
    let (short, theirs, skipped) = (CommandId::new(), CommandId::new(), CommandId::new());
    log.batch(vec![
        (20, Some(short), requested("ls", me)),
        (21, None, started(short, "/srv/a")),
        (
            24,
            None,
            finished(short, me, Some(21), "ls", ShellEnd::Exited { code: 0 }),
        ),
        (30, Some(theirs), requested("sleep 12", other)),
        (31, None, started(theirs, "/srv/a")),
        (
            43,
            None,
            finished(
                theirs,
                other,
                Some(31),
                "sleep 12",
                ShellEnd::Exited { code: 0 },
            ),
        ),
        (50, Some(skipped), requested("deploy", me)),
        (
            90,
            None,
            finished(skipped, me, None, "deploy", ShellEnd::Skipped),
        ),
    ]);
    assert_eq!(log.attention().shell_alerts, 1);

    // On screen in shell mode: no alert. In agent mode it does.
    log.core.dispatch(Action::OpenSession(log.sid)).unwrap();
    log.core
        .dispatch(Action::SetComposerMode {
            session_id: log.sid,
            mode: ComposerMode::Shell,
        })
        .unwrap();
    let watched = CommandId::new();
    log.batch(vec![
        (100, Some(watched), requested("make", me)),
        (101, None, started(watched, "/srv/a")),
        (
            120,
            None,
            finished(watched, me, Some(101), "make", ShellEnd::Exited { code: 0 }),
        ),
    ]);
    assert_eq!(log.attention().shell_alerts, 1, "watched in shell mode");
    log.core
        .dispatch(Action::SetComposerMode {
            session_id: log.sid,
            mode: ComposerMode::Agent,
        })
        .unwrap();
    let unwatched = CommandId::new();
    log.batch(vec![
        (130, Some(unwatched), requested("make", me)),
        (131, None, started(unwatched, "/srv/a")),
        (
            141,
            None,
            finished(
                unwatched,
                me,
                Some(131),
                "make",
                ShellEnd::Exited { code: 0 },
            ),
        ),
    ]);
    assert_eq!(
        log.attention().shell_alerts,
        2,
        "open in agent mode, exactly 10 s"
    );
}

#[test]
fn a_long_run_alerts_in_shell_mode_once_a_page_lies_over_its_session() {
    let mut log = ShellLog::new();
    let me = log.me;
    log.core.dispatch(Action::OpenSession(log.sid)).unwrap();
    log.core
        .dispatch(Action::SetComposerMode {
            session_id: log.sid,
            mode: ComposerMode::Shell,
        })
        .unwrap();
    let run = |log: &mut ShellLog, start: i64| {
        let run = CommandId::new();
        let end = ShellEnd::Exited { code: 0 };
        log.batch(vec![
            (start, Some(run), requested("make", me)),
            (start + 1, None, started(run, "/srv/a")),
            (
                start + 20,
                None,
                finished(run, me, Some(start + 1), "make", end),
            ),
        ]);
        log.attention().shell_alerts
    };
    assert_eq!(run(&mut log, 0), 0, "in view");
    log.core
        .dispatch(Action::CoverSession(Some(log.sid)))
        .unwrap();
    assert_eq!(run(&mut log, 100), 1);
    log.core.dispatch(Action::CoverSession(None)).unwrap();
    assert_eq!(run(&mut log, 200), 1, "in view again");
}

/// A [`ShellLog`]'s core, open session and log, fed with app screen events.
struct ScreenLog {
    log: ShellLog,
}

impl ScreenLog {
    fn new() -> ScreenLog {
        ScreenLog {
            log: ShellLog::new(),
        }
    }

    /// Queues `action` for the session from this device and returns its id.
    fn send(&mut self, action: ScreenAction) -> CommandId {
        self.log
            .core
            .dispatch(Action::Screen {
                session_id: self.log.sid,
                action,
            })
            .unwrap();
        self.log
            .seam
            .pending_outbox()
            .unwrap()
            .into_iter()
            .filter(|e| matches!(e.command.kind, CommandKind::Screen { .. }))
            .map(|e| e.command.id)
            .next_back()
            .unwrap()
    }

    fn batch(&mut self, events: Vec<(i64, Option<CommandId>, EventKind)>) {
        self.log.batch(events);
    }

    fn screen(&self) -> AppScreenView {
        session_view(&self.log.core.screen()).app_screen.clone()
    }
}

/// A capture of `device`, as the request names it.
fn capture_of(device: &str) -> ScreenAction {
    ScreenAction::Capture {
        device: device.into(),
        full: false,
    }
}

fn fresh_blob(size: u64) -> BlobRef {
    BlobRef {
        id: BlobId::new(),
        size,
        sha256: skywave_proto::ContentHash::of(b""),
    }
}

/// A capture's image, kept as `blob`, of `width` by `height` pixels on a
/// screen of the same size.
fn screen_image(blob: BlobRef, width: u32, height: u32) -> ScreenImage {
    ScreenImage {
        image: blob,
        format: CaptureFormat::Jpeg,
        width,
        height,
        screen_width: width,
        screen_height: height,
        pixels: skywave_proto::ContentHash::of(b""),
    }
}

fn screen_requested(action: ScreenAction, by: DeviceId) -> EventKind {
    EventKind::ScreenRequested { action, by }
}

fn screen_done(
    request: CommandId,
    by: DeviceId,
    outcome: ScreenOutcome,
    pruned: Vec<BlobId>,
) -> EventKind {
    EventKind::ScreenDone {
        request,
        by,
        outcome,
        pruned,
    }
}

#[test]
fn screen_requests_fold_from_the_log_and_this_devices_outbox() {
    let mut log = ScreenLog::new();
    let other = DeviceId::new();
    assert_eq!(log.screen(), AppScreenView::default(), "nothing yet");

    // This device's request is only in its outbox, queued.
    let mine = log.send(capture_of("emulator-5554"));
    let shown = log.screen();
    let request = shown.requests.iter().find(|r| r.request == mine).unwrap();
    assert_eq!(request.state, ScreenRequestState::Pending);
    assert_eq!(request.outgoing, Some(Outgoing::Queued));
    assert!(request.discardable);
    assert!(request.by.me);

    // Another device lists the attached devices; the listing answers it.
    let listed = CommandId::new();
    log.batch(vec![
        (
            1,
            Some(listed),
            screen_requested(ScreenAction::Devices, other),
        ),
        (
            2,
            None,
            screen_done(
                listed,
                other,
                ScreenOutcome::Devices {
                    devices: vec![ScreenDevice {
                        serial: "emulator-5554".into(),
                        state: "device".into(),
                        model: Some("Pixel_7".into()),
                    }],
                },
                vec![],
            ),
        ),
    ]);
    let shown = log.screen();
    assert_eq!(
        shown
            .devices
            .iter()
            .map(|d| d.serial.as_str())
            .collect::<Vec<_>>(),
        ["emulator-5554"]
    );
    let request = shown.requests.iter().find(|r| r.request == listed).unwrap();
    assert!(matches!(
        request.state,
        ScreenRequestState::Done(ScreenOutcome::Devices { .. })
    ));
    assert!(request.finished_at.is_some());
    assert!(!request.by.me);
}

#[test]
fn a_capture_waiting_in_the_outbox_takes_the_next_ones() {
    let mut log = ScreenLog::new();
    let pending = |log: &ScreenLog| {
        log.log
            .seam
            .pending_outbox()
            .unwrap()
            .into_iter()
            .filter(|e| matches!(e.command.kind, CommandKind::Screen { .. }))
            .count()
    };

    let first = log.send(capture_of("emulator-5554"));
    assert_eq!(pending(&log), 1);
    assert_eq!(
        log.send(capture_of("emulator-5554")),
        first,
        "a capture still waiting takes the next one"
    );
    assert_eq!(pending(&log), 1);

    let other = log.send(capture_of("emulator-5556"));
    assert_ne!(other, first, "another device is not covered");
    assert_eq!(pending(&log), 2);

    let full = log.send(ScreenAction::Capture {
        device: "emulator-5554".into(),
        full: true,
    });
    assert_ne!(full, first, "a partial capture does not cover a full one");
    assert_eq!(pending(&log), 3);

    log.send(capture_of("emulator-5554"));
    assert_eq!(
        pending(&log),
        3,
        "a full capture waiting covers a partial one"
    );

    // Only captures coalesce: a tap queues every time.
    let tap = ScreenAction::Tap {
        device: "emulator-5554".into(),
        aim: first,
        x: 1,
        y: 1,
    };
    log.send(tap.clone());
    log.send(tap);
    assert_eq!(pending(&log), 5, "a tap is not coalesced");
}

#[test]
fn a_settled_capture_lets_the_next_one_queue() {
    let mut log = ScreenLog::new();
    let pending = |log: &ScreenLog| {
        log.log
            .seam
            .pending_outbox()
            .unwrap()
            .into_iter()
            .filter(|e| matches!(e.command.kind, CommandKind::Screen { .. }))
            .count()
    };

    let first = log.send(capture_of("emulator-5554"));
    log.log.seam.command_sending(first).unwrap();
    log.log
        .seam
        .command_result(first, &CommandResult::Accepted { seq: Seq(2) })
        .unwrap();
    assert_eq!(pending(&log), 0, "a settled capture leaves the outbox");

    let next = log.send(capture_of("emulator-5554"));
    assert_ne!(next, first, "a settled capture does not cover the next one");
    assert_eq!(pending(&log), 1, "the next capture is queued again");
}

#[test]
fn the_latest_capture_is_each_devices_last_image() {
    let mut log = ScreenLog::new();
    let other = DeviceId::new();
    let (c1, c2, c3, c4) = (
        CommandId::new(),
        CommandId::new(),
        CommandId::new(),
        CommandId::new(),
    );
    log.batch(vec![
        (1, Some(c1), screen_requested(capture_of("a"), other)),
        (
            2,
            None,
            screen_done(
                c1,
                other,
                ScreenOutcome::Done {
                    shot: ScreenShot::Image(screen_image(fresh_blob(9000), 1080, 2400)),
                },
                vec![],
            ),
        ),
        (3, Some(c2), screen_requested(capture_of("b"), other)),
        (
            4,
            None,
            screen_done(
                c2,
                other,
                ScreenOutcome::Done {
                    shot: ScreenShot::Image(screen_image(fresh_blob(9000), 1080, 2400)),
                },
                vec![],
            ),
        ),
        // A capture of "a" that came out unchanged keeps its latest.
        (5, Some(c3), screen_requested(capture_of("a"), other)),
        (
            6,
            None,
            screen_done(
                c3,
                other,
                ScreenOutcome::Done {
                    shot: ScreenShot::Unchanged { capture: c1 },
                },
                vec![],
            ),
        ),
    ]);
    let shown = log.screen();
    assert_eq!(shown.latest("a").map(|c| c.capture), Some(c1));

    // A new image of "a" replaces its latest and keeps "b" where it was.
    log.batch(vec![
        (7, Some(c4), screen_requested(capture_of("a"), other)),
        (
            8,
            None,
            screen_done(
                c4,
                other,
                ScreenOutcome::Done {
                    shot: ScreenShot::Image(screen_image(fresh_blob(9000), 720, 1280)),
                },
                vec![],
            ),
        ),
    ]);
    let shown = log.screen();
    let a = shown.latest("a").unwrap();
    assert_eq!(a.capture, c4);
    assert_eq!((a.width, a.height), (720, 1280));
    assert_eq!(shown.latest("b").map(|c| c.capture), Some(c2));
    assert_eq!(shown.captures.len(), 2);
    assert_eq!(
        shown
            .captures
            .iter()
            .map(|c| c.device.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    // The image's download was asked for at once, in an open session: it
    // shows as requested, not as not downloaded.
    assert_eq!(
        a.content.blob().map(|b| b.state.clone()),
        Some(BlobState::Requested { size: 9000 })
    );
}

#[test]
fn a_stale_refusal_leaves_the_input_discardable() {
    let mut log = ScreenLog::new();
    let tapped = log.send(ScreenAction::Tap {
        device: "a".into(),
        aim: CommandId::new(),
        x: 1,
        y: 2,
    });
    log.log.seam.command_sending(tapped).unwrap();
    log.log
        .seam
        .command_result(
            tapped,
            &CommandResult::Rejected {
                reason: RejectReason::ScreenStale,
            },
        )
        .unwrap();

    let shown = log.screen();
    let request = shown.requests.iter().find(|r| r.request == tapped).unwrap();
    assert_eq!(
        request.outgoing,
        Some(Outgoing::Failed(FailReason::Rejected(
            RejectReason::ScreenStale
        )))
    );
    assert!(request.refused());
    assert!(request.discardable);

    // Taking it back removes it from the requests.
    log.log.core.dispatch(Action::Discard(tapped)).unwrap();
    assert!(log.screen().requests.iter().all(|r| r.request != tapped));
}

#[test]
fn pruned_captures_are_deleted() {
    let mut log = ScreenLog::new();
    let other = DeviceId::new();
    let (c1, c2, c3) = (CommandId::new(), CommandId::new(), CommandId::new());
    let first = fresh_blob(9000);
    let second = fresh_blob(9000);
    log.batch(vec![
        (1, Some(c1), screen_requested(capture_of("a"), other)),
        (
            2,
            None,
            screen_done(
                c1,
                other,
                ScreenOutcome::Done {
                    shot: ScreenShot::Image(screen_image(first.clone(), 1080, 2400)),
                },
                vec![],
            ),
        ),
        // The newer capture prunes the first one's blob.
        (3, Some(c2), screen_requested(capture_of("a"), other)),
        (
            4,
            None,
            screen_done(
                c2,
                other,
                ScreenOutcome::Done {
                    shot: ScreenShot::Image(screen_image(second, 1080, 2400)),
                },
                vec![first.id],
            ),
        ),
    ]);
    assert_eq!(log.screen().latest("a").map(|c| c.capture), Some(c2));

    // The pruned blob is gone for good: a later capture naming it shows it
    // deleted, not as a blob to fetch.
    log.batch(vec![
        (5, Some(c3), screen_requested(capture_of("b"), other)),
        (
            6,
            None,
            screen_done(
                c3,
                other,
                ScreenOutcome::Done {
                    shot: ScreenShot::Image(screen_image(first.clone(), 1080, 2400)),
                },
                vec![],
            ),
        ),
    ]);
    let content = log.screen().latest("b").unwrap().content.clone();
    assert!(
        matches!(content, FullView::Deleted { .. }),
        "got {content:?}"
    );
}

#[test]
fn the_open_sessions_latest_capture_is_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, requests, sid) = core_with_session(dir.path());
    drain(&requests);
    let other = DeviceId::new();
    let image = fresh_blob(9000);
    let request = CommandId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 29, 12, 0, 0).unwrap();
    let event = |command_id: Option<CommandId>, kind: EventKind| Event {
        session_id: sid,
        at,
        command_id,
        context: ContextId::first_of(sid),
        kind,
    };
    seam.apply_events(&EventBatch {
        from: Seq(2),
        events: vec![
            event(Some(request), screen_requested(capture_of("a"), other)),
            event(
                None,
                screen_done(
                    request,
                    other,
                    ScreenOutcome::Done {
                        shot: ScreenShot::Image(screen_image(image.clone(), 1080, 2400)),
                    },
                    vec![],
                ),
            ),
        ],
    })
    .unwrap();
    let asked = |requests: &Receiver<Request>| {
        drain(requests)
            .iter()
            .filter(|r| matches!(r, Request::DownloadBlob(id) if *id == image.id))
            .count()
    };
    assert_eq!(asked(&requests), 1, "the open session's latest capture");

    // Another change asks for it no more.
    core.dispatch(Action::SendMessage {
        session_id: sid,
        text: "look".into(),
    })
    .unwrap();
    assert_eq!(asked(&requests), 0, "asked once");
}

#[test]
fn a_closed_sessions_capture_is_not_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let (_core, seam, requests, _) = core_with_session(dir.path());
    drain(&requests);
    let closed = SessionId::new();
    let other = DeviceId::new();
    let image = fresh_blob(9000);
    let request = CommandId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 29, 12, 0, 0).unwrap();
    let event = |session_id: SessionId, command_id: Option<CommandId>, kind: EventKind| Event {
        session_id,
        at,
        command_id,
        context: ContextId::first_of(session_id),
        kind,
    };
    // A second session is created and left closed; its capture lands there.
    seam.apply_events(&EventBatch {
        from: Seq(2),
        events: vec![
            event(
                closed,
                None,
                EventKind::SessionCreated {
                    workdir: "/srv/b".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            ),
            event(
                closed,
                Some(request),
                screen_requested(capture_of("a"), other),
            ),
            event(
                closed,
                None,
                screen_done(
                    request,
                    other,
                    ScreenOutcome::Done {
                        shot: ScreenShot::Image(screen_image(image.clone(), 1080, 2400)),
                    },
                    vec![],
                ),
            ),
        ],
    })
    .unwrap();
    let asked = drain(&requests)
        .iter()
        .filter(|r| matches!(r, Request::DownloadBlob(id) if *id == image.id))
        .count();
    assert_eq!(asked, 0, "only the open session's captures are asked for");
}

/// What [`replica_to_reset`] stored: the log it applied, its session and
/// blob, and the device it paired as.
struct ToReset {
    dir: tempfile::TempDir,
    log: EventBatch,
    sid: SessionId,
    blob: BlobId,
    device: DeviceId,
}

/// A paired replica with one archived session whose tool output is a
/// downloaded blob, a draft for that session and a snippet; closed.
fn replica_to_reset() -> ToReset {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, device) = paired_core(dir.path());
    let sid = SessionId::new();
    let blob = BlobRef {
        id: BlobId::new(),
        size: 3,
        sha256: skywave_proto::ContentHash::of(b""),
    };
    let log = EventBatch {
        from: Seq(1),
        events: vec![
            event(
                sid,
                0,
                EventKind::SessionCreated {
                    workdir: "/srv/a".into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            ),
            event(
                sid,
                1,
                EventKind::ToolResult(ToolResult {
                    call: None,
                    is_error: false,
                    status: None,
                    preview: "log".into(),
                    lines: 1,
                    output: Some(Full::Blob(blob.clone())),
                }),
            ),
            event(
                sid,
                2,
                EventKind::SessionArchived {
                    archived: true,
                    by: DeviceId::new(),
                },
            ),
        ],
    };
    seam.apply_events(&log).unwrap();
    let file = skywave_replica::blob_dir(dir.path()).join(blob.id.0.to_string());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "abc").unwrap();
    seam.blob_status(blob.id, BlobStatus::Available { path: file })
        .unwrap();
    core.dispatch(Action::SaveDraft {
        session_id: sid,
        mode: ComposerMode::Agent,
        text: "unsent".into(),
        cursor: 0,
        when: RunWhen::Always,
    })
    .unwrap();
    core.dispatch(Action::SaveSnippet {
        name: String::new(),
        text: "make test".into(),
        kind: ComposerMode::Shell,
    })
    .unwrap();
    drop((core, seam));
    ToReset {
        dir,
        log,
        sid,
        blob: blob.id,
        device,
    }
}

fn sql(dir: &Path, statements: &str) {
    rusqlite::Connection::open(dir.join(skywave_replica::DB_FILE))
        .unwrap()
        .execute_batch(statements)
        .unwrap();
}

/// How many events of session `id` the database in `dir` holds, a deleted
/// session's too, which no read of the replica gives.
fn events_held(dir: &Path, id: SessionId) -> i64 {
    rusqlite::Connection::open(dir.join(skywave_replica::DB_FILE))
        .unwrap()
        .query_row(
            "SELECT count(*) FROM events WHERE session_id = ?1",
            [id.0.to_string()],
            |row| row.get(0),
        )
        .unwrap()
}

fn unreadable_reason(dir: &Path) -> String {
    match Core::open_detached(dir) {
        Err(CoreError::ReplicaUnreadable { reason }) => reason,
        Err(other) => panic!("expected an unreadable replica, got {other}"),
        Ok(_) => panic!("expected an unreadable replica, but it opened"),
    }
}

#[test]
fn a_replica_of_another_protocol_version_is_reset_keeping_what_is_this_devices() {
    let r = replica_to_reset();
    let dir = r.dir.path();
    let blob_file = skywave_replica::blob_dir(dir).join(r.blob.0.to_string());
    // Positive control: as written, it opens.
    drop(Core::open_detached(dir).unwrap());

    let other = skywave_replica::PROTOCOL_VERSION + 1;
    sql(dir, &format!("UPDATE protocol_stamp SET version = {other}"));
    let reason = unreadable_reason(dir);
    assert!(
        reason.contains(&format!("protocol version {other}")),
        "{reason}"
    );
    assert!(blob_file.exists(), "refused untouched");

    // Not beside an open core.
    sql(
        dir,
        &format!(
            "UPDATE protocol_stamp SET version = {}",
            skywave_replica::PROTOCOL_VERSION
        ),
    );
    let open = Core::open_detached(dir).unwrap();
    assert!(matches!(
        Core::reset_replica(dir),
        Err(CoreError::Lock(skywave_replica::LockError::InUse { .. }))
    ));
    drop(open);
    sql(dir, &format!("UPDATE protocol_stamp SET version = {other}"));

    Core::reset_replica(dir).unwrap();
    assert!(!blob_file.exists(), "the blob files go");
    let store = Store::open(dir).unwrap();
    let kept = store.load().unwrap();
    assert_eq!(kept.cursor, Seq::ZERO);
    assert!(kept.sessions.is_empty() && kept.blobs.is_empty() && kept.outbox.is_empty());
    assert!(store.session_events(r.sid).unwrap().is_empty());
    assert_eq!(kept.drafts.len(), 1, "drafts stay");
    assert_eq!(kept.snippets.len(), 1, "snippets stay");
    drop(store);

    // It opens paired, and syncs the log again from the start.
    let mut core = Core::open_detached(dir).unwrap();
    let seam = core.seam();
    assert_eq!(seam.pairing().unwrap().credentials.device_id, r.device);
    assert_eq!(current_address(&seam), addr("srv:7443"));
    assert_eq!(seam.apply_events(&r.log).unwrap().cursor, Seq(3));
    core.dispatch(Action::Navigate(Route::ArchivedSessions))
        .unwrap();
    let Screen::SessionList(list) = core.screen() else {
        panic!("expected the session list");
    };
    assert_eq!(list.sessions.len(), 1);
    assert_eq!(list.sessions[0].id, r.sid);
    assert!(list.sessions[0].has_draft, "its draft is back with it");
    assert_eq!(
        seam.blob(r.blob).unwrap().map(|b| b.status),
        Some(BlobStatus::NotDownloaded)
    );
}

#[test]
fn a_stored_row_that_no_longer_decodes_makes_the_replica_unreadable() {
    let r = replica_to_reset();
    let dir = r.dir.path();
    sql(dir, "UPDATE sessions SET state = '\"no_such_state\"'");
    let reason = unreadable_reason(dir);
    assert!(!reason.is_empty());
    Core::reset_replica(dir).unwrap();
    let core = Core::open_detached(dir).unwrap();
    assert_eq!(
        core.seam().pairing().unwrap().credentials.device_id,
        r.device
    );
}

#[test]
fn a_setting_this_build_cannot_read_is_dropped_in_place_and_the_rest_kept() {
    let r = replica_to_reset();
    let dir = r.dir.path();
    sql(
        dir,
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('blob_policy', 'sometimes');
         INSERT OR REPLACE INTO settings (key, value) VALUES ('from_a_newer_build', 'x');
         INSERT OR REPLACE INTO server_facts (id, shell_enabled, bypass_allowed, login_expires,
             agent_login_offered, agent_logged_out) VALUES (1, 1, 1, 'never', 0, 0);",
    );
    unreadable_reason(dir);
    Core::reset_replica(dir).unwrap();
    let core = Core::open_detached(dir).unwrap();
    let seam = core.seam();
    let settings = seam.settings().unwrap();
    assert_eq!(current_address(&seam), addr("srv:7443"));
    assert_eq!(settings.blob_policy, skywave_replica::BlobPolicy::default());
    assert_eq!(
        settings.server,
        skywave_replica::ServerFacts::default(),
        "the server's word goes with the replica"
    );
    drop((core, seam));
    let store = Store::open(dir).unwrap();
    let kept = store.load().unwrap();
    assert_eq!(kept.drafts.len(), 1, "reset in place: drafts stay");
    assert_eq!(kept.snippets.len(), 1, "reset in place: snippets stay");
    let other: String = rusqlite::Connection::open(dir.join(skywave_replica::DB_FILE))
        .unwrap()
        .query_row(
            "SELECT value FROM settings WHERE key = 'from_a_newer_build'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(other, "x", "a newer build's key stays");
}

#[test]
fn a_replica_that_cannot_be_reset_in_place_is_created_again_with_its_settings() {
    // A newer schema: nothing of it can be trusted but the plain settings,
    // and of those only what this build reads.
    let r = replica_to_reset();
    let dir = r.dir.path();
    sql(
        dir,
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('blob_policy', 'sometimes');
         PRAGMA user_version = 999;",
    );
    // A new database a crashed reset left behind, and its hot journal.
    std::fs::write(dir.join("core.db.new"), b"half").unwrap();
    std::fs::write(dir.join("core.db.new-journal"), b"half").unwrap();
    unreadable_reason(dir);
    Core::reset_replica(dir).unwrap();
    assert!(!dir.join("core.db.new").exists() && !dir.join("core.db.new-journal").exists());
    let core = Core::open_detached(dir).unwrap();
    let seam = core.seam();
    assert_eq!(seam.pairing().unwrap().credentials.device_id, r.device);
    assert_eq!(current_address(&seam), addr("srv:7443"));
    drop((core, seam));
    assert!(Store::open(dir).unwrap().drafts().unwrap().is_empty());

    // Not a database at all: created again from nothing.
    std::fs::write(dir.join(skywave_replica::DB_FILE), b"not sqlite").unwrap();
    for wal in ["core.db-wal", "core.db-shm"] {
        let _ = std::fs::remove_file(dir.join(wal));
    }
    unreadable_reason(dir);
    Core::reset_replica(dir).unwrap();
    let core = Core::open_detached(dir).unwrap();
    assert_eq!(
        core.seam().pairing().unwrap().credentials.device_id,
        r.device
    );
}

#[test]
fn a_session_with_an_event_that_no_longer_decodes_can_be_deleted() {
    let r = replica_to_reset();
    let dir = r.dir.path();
    // The tool result, which names the blob, no longer decodes.
    sql(
        dir,
        "UPDATE events SET event = '{\"bogus\": 1}' WHERE seq = 2",
    );
    let mut core = Core::open_detached(dir).unwrap();
    let requests = core.seam().take_requests().unwrap();
    core.dispatch(Action::OpenSession(r.sid)).unwrap_err();
    core.dispatch(Action::Navigate(Route::ArchivedSessions))
        .unwrap();
    core.dispatch(Action::DeleteSessionsLocally {
        session_ids: vec![r.sid],
    })
    .unwrap();
    assert_eq!(core.purge_step().unwrap(), Purge::Done);
    // Its blob is unknown without the event: it stays, until a reset.
    assert_eq!(drain(&requests), []);
    assert_eq!(events_held(dir, r.sid), 0);
    let store = Store::open(dir).unwrap();
    assert!(store.session(r.sid).unwrap().is_none());
    assert!(store.session_events(r.sid).unwrap().is_empty());
    assert!(store.load().unwrap().deleted.contains(&r.sid));
}

/// A log of two sessions, each in a "fox" workdir: the first of `events` messages and one tool output,
/// archived, with a shell run and a turn's usage; the second of a "fox"
/// message and a shell run of its own.
fn a_long_session_and_another(
    seam: &Seam,
    device: DeviceId,
    events: usize,
) -> (SessionId, SessionId, BlobId) {
    let (gone, kept) = (SessionId::new(), SessionId::new());
    let blob = BlobRef {
        id: BlobId::new(),
        size: 3,
        sha256: ContentHash::of(b"abc"),
    };
    let message = |text: &str| EventKind::UserMessage {
        device_id: device,
        text: text.into(),
        attachments: Vec::new(),
    };
    let mut log = vec![event(gone, 0, created("/srv/fox-gone"))];
    log.extend((0..events).map(|_| event(gone, 1, message("a fox"))));
    log.extend([
        event(
            gone,
            2,
            EventKind::ToolResult(ToolResult {
                call: None,
                is_error: false,
                status: None,
                preview: "log".into(),
                lines: 1,
                output: Some(Full::Blob(blob.clone())),
            }),
        ),
        event(gone, 3, requested("ls gone", device)),
        event(
            gone,
            4,
            EventKind::TurnUsage(skywave_proto::TurnUsage::default()),
        ),
        event(
            gone,
            5,
            EventKind::SessionArchived {
                archived: true,
                by: device,
            },
        ),
        event(kept, 6, created("/srv/fox-kept")),
        event(kept, 7, message("a fox")),
        event(kept, 8, requested("ls kept", device)),
    ]);
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: log,
    })
    .unwrap();
    (gone, kept, blob.id)
}

/// What the owner was asked to purge, of all it was asked.
fn purges(owner: &Receiver<OwnerRequest>) -> usize {
    owner
        .try_iter()
        .filter(|request| *request == OwnerRequest::PurgeDeleted)
        .count()
}

#[test]
fn a_purge_cut_off_by_a_restart_is_finished() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, me) = paired_core(dir.path());
    let owner = seam.take_owner_requests().unwrap();
    // More than two steps' worth.
    let (gone, kept, blob) = a_long_session_and_another(&seam, me, 1_200);
    let held = events_held(dir.path(), kept);
    core.dispatch(Action::DeleteSessionsLocally {
        session_ids: vec![gone],
    })
    .unwrap();
    assert_eq!(purges(&owner), 1);
    let whole = events_held(dir.path(), gone);
    assert_eq!(core.purge_step().unwrap(), Purge::More);
    assert_eq!(purges(&owner), 1, "a step asks for the next");
    let left = events_held(dir.path(), gone);
    assert!(0 < left && left < whole, "{left} of {whole}");
    drop((core, seam));

    // Who opens it without an owner is asked for nothing.
    let detached = Core::open_detached(dir.path()).unwrap();
    assert_eq!(purges(&detached.seam().take_owner_requests().unwrap()), 0);
    drop(detached);

    let (sender, owner) = std::sync::mpsc::channel();
    let (core, _start) = Core::open(
        dir.path(),
        |_| {},
        move |ask| {
            let _ = sender.send(ask);
        },
    )
    .unwrap();
    let mut steps = 0;
    while purges(&owner) == 1 {
        let _ = core.purge_step().unwrap();
        steps += 1;
    }
    assert!(steps > 1, "{steps} steps");
    assert_eq!(events_held(dir.path(), gone), 0);
    assert_eq!(core.seam().blob(blob).unwrap(), None);
    assert_eq!(events_held(dir.path(), kept), held, "the other one's stay");
    drop(core);

    // With nothing left, the start's one step is the last.
    let (sender, owner) = std::sync::mpsc::channel();
    let (core, _start) = Core::open(
        dir.path(),
        |_| {},
        move |ask| {
            let _ = sender.send(ask);
        },
    )
    .unwrap();
    assert_eq!(purges(&owner), 1);
    assert_eq!(core.purge_step().unwrap(), Purge::Done);
    assert_eq!(purges(&owner), 0);
}

#[test]
fn sessions_deleted_during_a_purge_join_its_one_chain_of_steps() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, me) = paired_core(dir.path());
    let owner = seam.take_owner_requests().unwrap();
    let (first, second, _) = a_long_session_and_another(&seam, me, 600);
    let from = Seq(seam.cursor().unwrap().0 + 1);
    seam.apply_events(&EventBatch {
        from,
        events: vec![event(
            second,
            9,
            EventKind::SessionArchived {
                archived: true,
                by: me,
            },
        )],
    })
    .unwrap();
    for id in [first, second] {
        core.dispatch(Action::DeleteSessionsLocally {
            session_ids: vec![id],
        })
        .unwrap();
    }
    assert_eq!(purges(&owner), 1, "one step for both");
    assert_eq!(core.purge_step().unwrap(), Purge::More);
    assert_eq!(purges(&owner), 1);
    while core.purge_step().unwrap() == Purge::More {
        assert_eq!(purges(&owner), 1);
    }
    assert_eq!(purges(&owner), 0);
    assert_eq!(events_held(dir.path(), first), 0);
    assert_eq!(events_held(dir.path(), second), 0);
}

#[test]
fn a_deleted_session_shows_nowhere_before_its_events_are_purged() {
    let dir = tempfile::tempdir().unwrap();
    let (mut core, seam, _requests, me) = paired_core(dir.path());
    let (gone, kept, _) = a_long_session_and_another(&seam, me, 3);
    // Read before the delete: a storage report, and a search halfway.
    let before = device_storage(&core);
    let mut under_way = core.search(Query::new("fox"), None);
    assert_eq!(core.search_step(&mut under_way), SearchStep::More);
    // Positive control: all of it shows the session until then.
    let shown = where_shown(&core, gone, kept, &before);
    assert_eq!(
        shown,
        ["info", "search", "storage", "usage", "shell history"]
    );

    core.dispatch(Action::DeleteSessionsLocally {
        session_ids: vec![gone],
    })
    .unwrap();

    assert!(events_held(dir.path(), gone) > 0, "not purged yet");
    assert_eq!(where_shown(&core, gone, kept, &before), [""; 0]);
    let after = device_storage(&core);
    assert_eq!(where_shown(&core, gone, kept, &after), [""; 0]);
    let found = loop {
        if let SearchStep::Done(found) = core.search_step(&mut under_way) {
            break found;
        }
    };
    let hits: Vec<_> = found.hits.iter().map(|hit| hit.session).collect();
    assert_eq!(
        hits,
        [kept, kept],
        "its name and its message, of one session"
    );

    drop((core, seam));
    let core = Core::open_detached(dir.path()).unwrap();
    assert!(events_held(dir.path(), gone) > 0, "not purged yet");
    let after = device_storage(&core);
    assert_eq!(where_shown(&core, gone, kept, &after), [""; 0]);
}

/// This device's storage report, read to its end.
fn device_storage(core: &Core) -> Storage {
    let mut storage = Storage::default();
    let req = storage
        .open(false)
        .into_iter()
        .find_map(|ask| match ask {
            Ask::Owner(OwnerRequest::DeviceStorage { req }) => Some(req),
            _ => None,
        })
        .unwrap();
    loop {
        let scan = storage.device_scan(req).unwrap();
        if let DeviceScanStep::Done(report) = core.device_scan_step(scan).unwrap() {
            storage.device_read(req, Ok(report));
            return storage;
        }
    }
}

/// Every place that shows session `id` of [`a_long_session_and_another`], the
/// other one being `kept`, given the storage report `storage`.
fn where_shown(
    core: &Core,
    id: SessionId,
    kept: SessionId,
    storage: &Storage,
) -> Vec<&'static str> {
    let device = core.storage_view(storage).device.unwrap();
    let usage = core.usage();
    let history = core.session_composer(kept).unwrap().shell_history;
    [
        ("info", core.session_info(id).unwrap().is_some()),
        (
            "search",
            search(core, "fox", None)
                .hits
                .iter()
                .any(|hit| hit.session == id),
        ),
        ("storage", device.sessions.iter().any(|s| s.session == id)),
        (
            "usage",
            usage.turns.iter().any(|turn| turn.session_id == id)
                || usage.sessions.iter().any(|session| session.id == id),
        ),
        (
            "shell history",
            history.iter().any(|command| command == "ls gone"),
        ),
    ]
    .into_iter()
    .filter_map(|(place, shown)| shown.then_some(place))
    .collect()
}

fn created(workdir: &str) -> EventKind {
    EventKind::SessionCreated {
        workdir: workdir.into(),
        context_name: "start".into(),
        from: None,
        worktree: None,
    }
}

/// Session `a` with a "fox" message and a "fox" tool call, and session `b`
/// with a "fox" reply and a reply that does not match.
fn two_sessions_with_fox(seam: &Seam, device: DeviceId) -> (SessionId, SessionId) {
    let (a, b) = (SessionId::new(), SessionId::new());
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(a, 0, created("/srv/a")),
            event(b, 0, created("/srv/b")),
            event(
                a,
                1,
                EventKind::UserMessage {
                    device_id: device,
                    text: "a fox asked".into(),
                    attachments: Vec::new(),
                },
            ),
            event(
                a,
                2,
                EventKind::ToolCall(ToolCall {
                    call: None,
                    parent: None,
                    name: "Bash".into(),
                    display: ToolDisplay {
                        kind: ToolKind::Other,
                        title: "grep fox".into(),
                        detail: None,
                        body: None,
                    },
                    input: None,
                }),
            ),
            event(
                b,
                3,
                EventKind::AgentMessage {
                    parent: None,
                    text: "the fox ran".into(),
                    full: None,
                },
            ),
            event(
                b,
                4,
                EventKind::AgentMessage {
                    parent: None,
                    text: "nothing here".into(),
                    full: None,
                },
            ),
        ],
    })
    .unwrap();
    (a, b)
}

/// Searches as the search page's holder does: a step at a time, until done.
fn search(core: &Core, text: &str, scope: Option<SessionId>) -> SessionsFound {
    search_steps(core, text, scope).1
}

/// [`search`], and how many steps it took.
fn search_steps(core: &Core, text: &str, scope: Option<SessionId>) -> (usize, SessionsFound) {
    let mut search = core.search(Query::new(text), scope);
    for steps in 1.. {
        if let SearchStep::Done(found) = core.search_step(&mut search) {
            return (steps, found);
        }
    }
    unreachable!("a search ends")
}

#[test]
fn a_search_takes_a_step_per_session() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, device) = paired_core(dir.path());
    let (a, _) = two_sessions_with_fox(&seam, device);
    assert_eq!(search_steps(&core, "fox", None).0, 2);
    assert_eq!(search_steps(&core, "fox", Some(a)).0, 1);
    assert_eq!(
        search_steps(&core, "", None).0,
        1,
        "an empty query searches nothing"
    );
}

#[test]
fn a_session_with_more_outputs_than_a_step_reads_goes_on_in_the_next_step() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, _device) = paired_core(dir.path());
    let sid = SessionId::new();
    // One output past what a step reads; the first and the last say "fox".
    let heads = SEARCH_STEP_HEAD_BYTES / SEARCH_HEAD_BYTES as usize + 1;
    let blobs: Vec<BlobRef> = (0..heads)
        .map(|_| BlobRef {
            id: BlobId::new(),
            size: SEARCH_HEAD_BYTES,
            sha256: ContentHash::of(b"output"),
        })
        .collect();
    let mut events = vec![event(sid, 0, created("/srv/a"))];
    for (n, blob) in (1..).zip(&blobs) {
        events.push(event(
            sid,
            n,
            EventKind::ToolResult(ToolResult {
                call: None,
                is_error: false,
                status: None,
                preview: "log".into(),
                lines: 1,
                output: Some(Full::Blob(blob.clone())),
            }),
        ));
    }
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events,
    })
    .unwrap();
    for (n, blob) in blobs.iter().enumerate() {
        let last = if n == 0 || n == heads - 1 {
            "a fox"
        } else {
            "hay"
        };
        let mut head = "hay\n".repeat(SEARCH_HEAD_BYTES as usize / 4);
        head.truncate(SEARCH_HEAD_BYTES as usize - last.len());
        head.push_str(last);
        let file = skywave_replica::blob_dir(dir.path()).join(blob.id.0.to_string());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, head).unwrap();
        seam.blob_status(blob.id, BlobStatus::Available { path: file })
            .unwrap();
    }

    let (steps, found) = search_steps(&core, "fox", Some(sid));

    assert_eq!(steps, 2);
    let at: Vec<_> = found
        .hits
        .iter()
        .map(|hit| hit.item.as_ref().map(|item| (item.at, item.output)))
        .collect();
    let minute = |n| Some((Utc.with_ymd_and_hms(2026, 10, 29, 11, n, 0).unwrap(), true));
    assert_eq!(
        at,
        [minute(heads as u32), minute(1)],
        "both, newest first, as in one pass"
    );
    assert_eq!(found.cut, 0);
}

#[test]
fn search_finds_items_across_sessions_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, device) = paired_core(dir.path());
    let (a, b) = two_sessions_with_fox(&seam, device);
    let found = search(&core, "fox", None);
    assert_eq!(found.hits.len(), 3, "{found:?}");
    assert!(!found.more);
    assert_eq!(
        found.hits.iter().map(|hit| hit.session).collect::<Vec<_>>(),
        [b, a, a]
    );
    let items: Vec<&ItemHit> = found
        .hits
        .iter()
        .map(|hit| hit.item.as_ref().expect("an item hit"))
        .collect();
    let at = |minute| Utc.with_ymd_and_hms(2026, 10, 29, 11, minute, 0).unwrap();
    assert_eq!(
        items.iter().map(|item| item.at).collect::<Vec<_>>(),
        [at(3), at(2), at(1)]
    );
    assert_eq!(
        items
            .iter()
            .map(|item| item.kind.clone())
            .collect::<Vec<_>>(),
        [
            HitKind::AgentMessage,
            HitKind::Tool {
                name: "Bash".into()
            },
            HitKind::UserMessage,
        ]
    );
    assert!(
        items
            .iter()
            .all(|item| item.line.contains("fox") && !item.output)
    );
}

#[test]
fn search_finds_a_session_by_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, device) = paired_core(dir.path());
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(sid, 0, created("/srv/a")),
            event(
                sid,
                1,
                EventKind::SessionRenamed {
                    name: Some("fox hunt".into()),
                    by: device,
                },
            ),
        ],
    })
    .unwrap();
    let found = search(&core, "fox", None);
    // The session hit comes first. The rename is also a timeline item that
    // names the session, so it is an item hit after the session hit.
    assert_eq!(found.hits.len(), 2, "{found:?}");
    assert_eq!(found.hits[0].item, None);
    assert_eq!(found.hits[0].title, "fox hunt");
    assert_eq!(
        found.hits[1].item.as_ref().map(|item| item.kind.clone()),
        Some(HitKind::Other)
    );
}

#[test]
fn an_unnamed_session_is_not_a_session_hit() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, device) = paired_core(dir.path());
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(sid, 0, created("/srv/a")),
            event(
                sid,
                1,
                EventKind::UserMessage {
                    device_id: device,
                    text: "a fox".into(),
                    attachments: Vec::new(),
                },
            ),
        ],
    })
    .unwrap();
    // The session's title is its first prompt, so the prompt is the only hit.
    let found = search(&core, "fox", None);
    assert_eq!(found.hits.len(), 1, "{found:?}");
    assert_eq!(
        found.hits[0].item.as_ref().map(|item| item.kind.clone()),
        Some(HitKind::UserMessage)
    );
}

#[test]
fn a_scoped_search_skips_other_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, device) = paired_core(dir.path());
    let (a, _b) = two_sessions_with_fox(&seam, device);
    let found = search(&core, "fox", Some(a));
    assert_eq!(found.hits.len(), 2, "{found:?}");
    assert!(
        found
            .hits
            .iter()
            .all(|hit| hit.session == a && hit.item.is_some())
    );
}

#[test]
fn search_skips_subagent_items() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, _device) = paired_core(dir.path());
    let sid = SessionId::new();
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(sid, 0, created("/srv/a")),
            event(
                sid,
                1,
                EventKind::AgentMessage {
                    parent: Some(CallId::new()),
                    text: "a fox in a subagent".into(),
                    full: None,
                },
            ),
            event(
                sid,
                2,
                EventKind::AgentMessage {
                    parent: None,
                    text: "a fox here".into(),
                    full: None,
                },
            ),
        ],
    })
    .unwrap();
    // The main timeline's message is found; the subagent's is not.
    let found = search(&core, "fox", None);
    assert_eq!(found.hits.len(), 1, "{found:?}");
    assert_eq!(
        found.hits[0].item.as_ref().map(|item| item.line.as_str()),
        Some("a fox here")
    );
}

#[test]
fn an_empty_query_finds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, device) = paired_core(dir.path());
    two_sessions_with_fox(&seam, device);
    assert_eq!(search(&core, "", None), SessionsFound::default());
}

#[test]
fn search_stops_at_its_hit_limit() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, device) = paired_core(dir.path());
    let sid = SessionId::new();
    let mut events = vec![event(sid, 0, created("/srv/a"))];
    let base = Utc.with_ymd_and_hms(2026, 10, 29, 11, 0, 0).unwrap();
    for i in 0..=SEARCH_HITS_MAX {
        let text = match i {
            0 => "fox oldest".to_owned(),
            SEARCH_HITS_MAX => "fox newest".to_owned(),
            n => format!("fox {n}"),
        };
        let mut message = event(
            sid,
            1,
            EventKind::UserMessage {
                device_id: device,
                text,
                attachments: Vec::new(),
            },
        );
        // Seconds: an hour has fewer than 201 minutes, and `event` takes minutes.
        message.at = base + chrono::TimeDelta::seconds(i as i64);
        events.push(message);
    }
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events,
    })
    .unwrap();
    let found = search(&core, "fox", None);
    assert_eq!(found.hits.len(), SEARCH_HITS_MAX);
    assert!(found.more);
    let lines: Vec<&str> = found
        .hits
        .iter()
        .filter_map(|hit| hit.item.as_ref())
        .map(|item| item.line.as_str())
        .collect();
    assert!(lines.contains(&"fox newest"), "{lines:?}");
    assert!(!lines.contains(&"fox oldest"), "{lines:?}");
}

#[test]
fn a_long_line_is_cut_round_its_match() {
    let dir = tempfile::tempdir().unwrap();
    let (core, seam, _requests, device) = paired_core(dir.path());
    let sid = SessionId::new();
    let text = format!("{}fox{}", "a".repeat(5000), "b".repeat(5000));
    seam.apply_events(&EventBatch {
        from: Seq(1),
        events: vec![
            event(sid, 0, created("/srv/a")),
            event(
                sid,
                1,
                EventKind::UserMessage {
                    device_id: device,
                    text,
                    attachments: Vec::new(),
                },
            ),
        ],
    })
    .unwrap();
    let found = search(&core, "fox", None);
    assert_eq!(found.hits.len(), 1, "{found:?}");
    let line = found.hits[0].item.as_ref().map(|item| item.line.as_str());
    let line = line.unwrap_or_default();
    assert!(line.starts_with('…'), "{line}");
    assert!(line.ends_with('…'), "{line}");
    assert!(line.contains("fox"), "{line}");
    assert!(
        line.len() <= 2048 + 2 * '…'.len_utf8(),
        "{} bytes",
        line.len()
    );
}

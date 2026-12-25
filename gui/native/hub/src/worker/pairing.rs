//! The pairing page's mapping: intents to calls of its controller, and its
//! screen to [`PairingShown`].

use skywave_pages::pages::pairing::{
    Attempt, Filled, PairedWith, PairingField, PairingModules, PairingPage, PairingScreen,
    Problems, Typed,
};

use super::forward::PageIntent;
use super::{Out, Shared};
use crate::signals::{
    PairedWithView, PairingAttemptView, PairingFieldView, PairingFilledView, PairingIntent,
    PairingProblemsView, PairingShown,
};

impl PageIntent for PairingIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            PairingIntent::Open { epoch, .. } => Some(*epoch),
            PairingIntent::Close { .. }
            | PairingIntent::Submit { .. }
            | PairingIntent::Pasted { .. }
            | PairingIntent::Scanned { .. } => None,
        }
    }
}

/// Answers one pairing intent with the page's screen, or its failure. Nothing
/// while the page is closed.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut PairingPage,
    intent: PairingIntent,
) -> Vec<Out> {
    let core = &shared.core;
    let screen = match intent {
        PairingIntent::Open { epoch: _, visit } => Ok(Some(page.open(visit, core))),
        PairingIntent::Close { visit } => {
            page.close(visit);
            Ok(None)
        }
        PairingIntent::Submit {
            rev,
            address,
            code,
            fingerprint,
        } => {
            let typed = Typed {
                address,
                code,
                fingerprint,
            };
            Ok(page.submit(rev, &typed, modules(shared)))
        }
        PairingIntent::Pasted { field, text } => Ok(page.pasted(field.into(), &text, core)),
        PairingIntent::Scanned { text } => page.scanned(&text, core),
    };
    let shown = match screen {
        Ok(screen) => screen.map(shown),
        Err(error) => Some(PairingShown::Failed {
            message: error.to_string(),
        }),
    };
    shown.map(Out::Pairing).into_iter().collect()
}

/// The pairing screen after the replica changed, for a follow; `None` while
/// closed.
pub(crate) fn refresh(shared: &Shared, page: &mut PairingPage) -> Option<Out> {
    page.synced(&shared.core).map(shown).map(Out::Pairing)
}

fn modules(shared: &mut Shared) -> PairingModules<'_> {
    PairingModules {
        core: &mut shared.core,
    }
}

fn shown(screen: PairingScreen) -> PairingShown {
    match screen {
        PairingScreen::Form(form) => PairingShown::Form {
            paired: form.paired.map(PairedWithView::from),
            filled: form.filled.into(),
            problems: form.problems.into(),
            attempt: form.attempt.into(),
        },
        PairingScreen::Paired => PairingShown::Paired,
    }
}

impl From<PairingFieldView> for PairingField {
    fn from(field: PairingFieldView) -> PairingField {
        match field {
            PairingFieldView::Address => PairingField::Address,
            PairingFieldView::Code => PairingField::Code,
            PairingFieldView::Fingerprint => PairingField::Fingerprint,
        }
    }
}

impl From<PairedWith> for PairedWithView {
    fn from(paired: PairedWith) -> PairedWithView {
        PairedWithView {
            device: paired.device,
            server: paired.server,
        }
    }
}

impl From<Filled> for PairingFilledView {
    fn from(filled: Filled) -> PairingFilledView {
        PairingFilledView {
            address: filled.address,
            code: filled.code,
            fingerprint: filled.fingerprint,
            rev: filled.rev,
        }
    }
}

impl From<Problems> for PairingProblemsView {
    fn from(problems: Problems) -> PairingProblemsView {
        PairingProblemsView {
            address: problems.address,
            code: problems.code,
            fingerprint: problems.fingerprint,
        }
    }
}

impl From<Attempt> for PairingAttemptView {
    fn from(attempt: Attempt) -> PairingAttemptView {
        match attempt {
            Attempt::None => PairingAttemptView::None,
            Attempt::InProgress { label } => PairingAttemptView::InProgress { label },
            Attempt::Failed { label } => PairingAttemptView::Failed { label },
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_replica::{
        DeviceId, Fingerprint, PairError, Paired, PairedCredentials, Request as CoreRequest,
        SyncReport,
    };

    use super::super::Request;
    use super::super::tests::Synced;
    use super::*;

    const OPEN: PairingIntent = PairingIntent::Open { epoch: 0, visit: 1 };

    fn pairing(synced: &mut Synced, intent: PairingIntent) -> Vec<Out> {
        synced.worker.answer(Request::Pairing(intent))
    }

    fn ended(outcome: Result<Paired, PairError>) -> Request {
        Request::Sync(SyncReport::Pairing(outcome))
    }

    fn link() -> String {
        let fingerprint = Fingerprint::of_der(b"ca").to_hex();
        format!("skywave://pair?addr=host%3A7443&code=ABCDE12345&fp={fingerprint}")
    }

    /// The parts of the one form in `outs`.
    fn form(outs: Vec<Out>) -> (PairingFilledView, PairingProblemsView, PairingAttemptView) {
        match <[Out; 1]>::try_from(outs) {
            Ok(
                [
                    Out::Pairing(PairingShown::Form {
                        filled,
                        problems,
                        attempt,
                        ..
                    }),
                ],
            ) => (filled, problems, attempt),
            other => panic!("expected the form, got {other:?}"),
        }
    }

    /// A paired worker with the page open and a link pasted: the form filled.
    fn filled() -> (Synced, PairingFilledView) {
        let mut synced = Synced::new();
        pairing(&mut synced, OPEN);
        let pasted = PairingIntent::Pasted {
            field: PairingFieldView::Address,
            text: link(),
        };
        let (filled, ..) = form(pairing(&mut synced, pasted));
        synced.requests.try_iter().for_each(drop);
        (synced, filled)
    }

    fn submit(filled: PairingFilledView) -> PairingIntent {
        PairingIntent::Submit {
            rev: filled.rev,
            address: filled.address,
            code: filled.code,
            fingerprint: filled.fingerprint,
        }
    }

    #[test]
    fn opening_goes_out_whole() {
        let mut synced = Synced::new();
        let stored = synced.replica.core.seam().pairing().unwrap();
        let shown = PairingShown::Form {
            paired: Some(PairedWithView {
                device: stored.credentials.device_id.0.to_string(),
                server: "srv:7443".into(),
            }),
            filled: PairingFilledView {
                address: "srv:7443".into(),
                code: String::new(),
                fingerprint: String::new(),
                rev: 1,
            },
            problems: PairingProblemsView {
                address: None,
                code: None,
                fingerprint: None,
            },
            attempt: PairingAttemptView::None,
        };
        assert_eq!(pairing(&mut synced, OPEN), [Out::Pairing(shown)]);
    }

    #[test]
    fn a_malformed_link_is_refused_under_the_field_it_was_pasted_in() {
        let mut synced = Synced::new();
        pairing(&mut synced, OPEN);
        for field in [
            PairingFieldView::Address,
            PairingFieldView::Code,
            PairingFieldView::Fingerprint,
        ] {
            let pasted = PairingIntent::Pasted {
                field,
                text: "skywave://pair?addr=x".into(),
            };
            let (_, problems, _) = form(pairing(&mut synced, pasted));
            let refused = [
                problems.address.is_some(),
                problems.code.is_some(),
                problems.fingerprint.is_some(),
            ];
            let expected = [
                field == PairingFieldView::Address,
                field == PairingFieldView::Code,
                field == PairingFieldView::Fingerprint,
            ];
            assert_eq!(refused, expected, "{field:?}");
        }
    }

    #[test]
    fn a_bad_scan_goes_out_as_failed_and_a_good_one_fills_the_form() {
        let mut synced = Synced::new();
        pairing(&mut synced, OPEN);
        let scanned = |text: String| PairingIntent::Scanned { text };
        let outs = pairing(&mut synced, scanned("https://example.com".into()));
        assert!(
            matches!(&outs[..], [Out::Pairing(PairingShown::Failed { .. })]),
            "{outs:?}"
        );
        let (filled, ..) = form(pairing(&mut synced, scanned(link())));
        assert_eq!(filled.address, "host:7443");
    }

    #[test]
    fn an_attempt_reaches_the_engine_and_its_end_the_page() {
        let (mut synced, filled) = filled();
        let (.., attempt) = form(pairing(&mut synced, submit(filled.clone())));
        assert!(matches!(attempt, PairingAttemptView::InProgress { .. }));
        let asked: Vec<_> = synced.requests.try_iter().collect();
        assert!(
            matches!(&asked[..], [CoreRequest::Pair(to)] if to.code.as_str() == filled.code),
            "{asked:?}"
        );

        let refused = synced.worker.answer(ended(Err(PairError::CodeRejected)));
        let (.., attempt) = form(refused);
        assert!(matches!(attempt, PairingAttemptView::Failed { .. }));

        pairing(&mut synced, submit(filled));
        let paired = ended(Ok(Paired {
            address: "host:7443".parse().unwrap(),
            credentials: PairedCredentials {
                device_id: DeviceId::new(),
                device_key_pem: "KEY".into(),
                device_cert_pem: "CERT".into(),
                ca_cert_pem: "CA".into(),
            },
        }));
        assert_eq!(
            synced.worker.answer(paired),
            [Out::Pairing(PairingShown::Paired)]
        );
    }

    #[test]
    fn a_closed_page_answers_nothing() {
        let (mut synced, filled) = filled();
        let close = PairingIntent::Close { visit: 1 };
        assert_eq!(pairing(&mut synced, close), []);
        assert_eq!(pairing(&mut synced, submit(filled)), []);
        let refused = ended(Err(PairError::CodeRejected));
        assert_eq!(synced.worker.answer(refused), []);
        assert_eq!(synced.requests.try_iter().count(), 0);
    }
}

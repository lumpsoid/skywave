//! One page's Dart channel into the worker's queue.
//!
//! The hub can fail and open the core again while Dart lives on, and what a
//! page sent before it knew was meant for the worker that failed. Channels
//! are ordered only within themselves, so each carries its own marker: a
//! page's `Open` names the last failure Dart saw (`HubFailed::epoch`, 0
//! before any), and a forward drops its channel's intents until an `Open` of
//! the epoch it was started for.

use rinf::{DartSignalPack, SignalReceiver};
use tokio::sync::mpsc::UnboundedSender;

use super::Request;

/// The intents of one page.
pub(crate) trait PageIntent {
    /// The epoch the page's `Open` carries; `None` for every other intent.
    fn opened_at(&self) -> Option<u32>;
}

/// Hands every intent of one page to the worker, in order, from the page's
/// first `Open` of `epoch` on. Started afresh for each worker, over the same
/// receiver, so what was sent meanwhile is not lost. Cancel-safe. Ends once
/// the worker or the channel is gone.
pub(crate) async fn forward<I: PageIntent>(
    intents: &SignalReceiver<DartSignalPack<I>>,
    epoch: u32,
    worker: UnboundedSender<Request>,
    wrap: fn(I) -> Request,
) {
    let mut open = false;
    while let Some(DartSignalPack {
        message: intent, ..
    }) = intents.recv().await
    {
        if let Some(opened_at) = intent.opened_at() {
            open = opened_at == epoch;
        }
        if !open {
            tracing::debug!(epoch, "page intent for a failed worker dropped");
            continue;
        }
        if worker.send(wrap(intent)).is_err() {
            // The hub's loop fails the hub for it; this says what was lost.
            let page = std::any::type_name::<I>();
            tracing::error!(page, "the worker is gone; page intent dropped");
            return;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use rinf::{SignalSender, signal_channel};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use super::super::probe::ProbeIntent;
    use super::*;

    fn send(dart: &SignalSender<DartSignalPack<ProbeIntent>>, intents: &[ProbeIntent]) {
        for intent in intents {
            dart.send(DartSignalPack {
                message: *intent,
                binary: Vec::new(),
            });
        }
    }

    /// Forwards what waits on `intents` to a worker of `epoch`.
    async fn forwarded(
        intents: &SignalReceiver<DartSignalPack<ProbeIntent>>,
        epoch: u32,
    ) -> Vec<ProbeIntent> {
        let (queue, mut requests) = unbounded_channel();
        tokio::select! {
            biased;
            () = forward(intents, epoch, queue, Request::Probe) => panic!("the channel ended"),
            // Polled only once the forward waits for more.
            () = std::future::ready(()) => {}
        }
        drain(&mut requests)
    }

    fn drain(requests: &mut UnboundedReceiver<Request>) -> Vec<ProbeIntent> {
        std::iter::from_fn(|| requests.try_recv().ok())
            .map(|request| match request {
                Request::Probe(intent) => intent,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn intents_pass_in_order_from_the_open_on() {
        let (dart, intents) = signal_channel();
        send(
            &dart,
            &[
                ProbeIntent::Add,
                ProbeIntent::Open { epoch: 0 },
                ProbeIntent::Add,
                ProbeIntent::Close,
            ],
        );
        assert_eq!(
            forwarded(&intents, 0).await,
            [
                ProbeIntent::Open { epoch: 0 },
                ProbeIntent::Add,
                ProbeIntent::Close
            ]
        );
    }

    /// The worker of epoch 0 failed, then the one of epoch 1: only what
    /// follows an `Open` that saw both reaches the third.
    #[tokio::test(flavor = "current_thread")]
    async fn intents_for_a_failed_worker_are_dropped_until_an_open_of_this_epoch() {
        let (dart, intents) = signal_channel();
        send(
            &dart,
            &[
                ProbeIntent::Open { epoch: 0 },
                ProbeIntent::Add,
                ProbeIntent::Open { epoch: 1 },
                ProbeIntent::Add,
            ],
        );
        assert_eq!(forwarded(&intents, 2).await, []);
        send(&dart, &[ProbeIntent::Open { epoch: 2 }, ProbeIntent::Add]);
        assert_eq!(
            forwarded(&intents, 2).await,
            [ProbeIntent::Open { epoch: 2 }, ProbeIntent::Add]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn it_ends_once_the_worker_is_gone() {
        let (dart, intents) = signal_channel();
        send(&dart, &[ProbeIntent::Open { epoch: 0 }]);
        let (queue, requests) = unbounded_channel();
        drop(requests);
        forward(&intents, 0, queue, Request::Probe).await;
    }
}

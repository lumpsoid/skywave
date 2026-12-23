//! The thread that delivers the core's snapshots, `skywave-deliver`. The core
//! runs nothing itself. It goes with `Core::subscribe`, once no page needs
//! the [`ViewState`](skywave_replica::ViewState).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread::{self, JoinHandle};

use skywave_replica::Core;

use crate::panics::panic_message;

/// A running delivery thread. It holds a handle to the core until
/// [`stop`](DeliveryThread::stop).
pub(crate) struct DeliveryThread {
    core: Core,
    thread: JoinHandle<()>,
}

impl DeliveryThread {
    /// Starts delivering `core`'s snapshots. A panic outside a callback ends
    /// it and is told to `failed`.
    pub(crate) fn start(
        core: &Core,
        failed: impl FnOnce(String) + Send + 'static,
    ) -> std::io::Result<DeliveryThread> {
        let deliverer = core.deliver_apart();
        let thread = thread::Builder::new()
            .name("skywave-deliver".into())
            .spawn(move || {
                if let Err(panic) = catch_unwind(AssertUnwindSafe(|| deliverer.run())) {
                    let reason = panic_message(panic.as_ref());
                    failed(format!("the delivery thread panicked: {reason}"));
                }
            })?;
        Ok(DeliveryThread {
            core: core.clone(),
            thread,
        })
    }

    /// Waits for a callback in progress, then ends the thread and lets go of
    /// the core.
    pub(crate) fn stop(self) {
        self.core.stop_delivery();
        if self.thread.join().is_err() {
            tracing::error!("the delivery thread panicked");
        }
    }
}

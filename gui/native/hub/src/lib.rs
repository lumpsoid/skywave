//! The rinf bridge between the page controllers (`skywave-pages`) and the
//! Flutter GUI (`ARCH-CORE-HEAD.md`): maps each page's intents to its
//! controller and its screens to signals. It holds no business logic. Entry
//! point of the Rust side of the app, and its composition root.
//!
//! - [`signals`]: the Dart contract, and so the crate's one public module:
//!   rinf exports its types to Dart.
//! - `intents`, `views`: lossless conversions the pages' mappings share.
//! - `run`: the hub task's `select!` loop, and catching its panics;
//!   `boot`: opening the core and closing it.
//! - `worker`: the thread that owns every page, one request at a time.
//! - `lifecycle`: what the app leaving and returning to the screen does to
//!   the core, per platform.

#![cfg_attr(not(test), warn(clippy::disallowed_methods))]

mod boot;
mod intents;
mod lifecycle;
mod logging;
mod panics;
mod run;
pub mod signals;
mod views;
mod worker;

#[doc(hidden)]
pub use worker::shown_bytes;

use rinf::{dart_shutdown, write_interface};
use tokio::sync::oneshot;

write_interface!();

/// Runs until Dart shuts down (app exit, or a hot restart, which starts a
/// fresh `main`), then stops the hub task and waits for it to close the
/// core.
#[expect(
    clippy::disallowed_methods,
    reason = "tokio's macro makes the future in an async block"
)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    logging::init();
    let (stop, stopped) = oneshot::channel();
    let hub = tokio::spawn(run::boot_then_run(stopped));
    dart_shutdown().await;
    tracing::info!("dart shut down; closing");
    let _ = stop.send(());
    if let Err(err) = hub.await {
        tracing::error!("hub task ended abnormally: {err}");
    }
}

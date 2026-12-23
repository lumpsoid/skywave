//! The rinf bridge between `skywave-replica` and the Flutter GUI: turns Dart
//! signals into core actions and core snapshots into Rust signals. It holds
//! no business logic: what the head decides is skywave-present's, driven
//! the way the TUI drives it. Entry point of the Rust side of the app.
//!
//! - [`signals`]: the Dart contract.
//! - `head`: snapshots, intents and results in; signals and actions out.
//! - `link`, `screen`, `timeline`, `search`, `clip`, `intents`: the
//!   mapping, one feature each.
//! - `notify`: system notification ids, one per session.
//! - `run`: the hub task's `select!` loop, and catching its panics;
//!   `boot`, `dispatcher`: opening the core and dispatching to it in order.
//! - `worker`: the thread that runs the pages that left the head, one
//!   request at a time (`ARCH-CORE-HEAD.md`).
//! - `lifecycle`: what the app leaving and returning to the screen does to
//!   the core, per platform.
//! - `prefs`: the head's own preferences, in a file beside the core's data.

mod app_screen;
mod attach;
mod boot;
mod chat;
mod clip;
mod crop;
mod delivery;
pub mod dispatcher;
mod global_search;
mod head;
mod intents;
mod item_row;
mod lifecycle;
mod link;
mod logging;
mod notify;
mod panics;
mod prefs;
mod run;
mod screen;
mod search;
mod shell;
mod signals;
mod timeline;
mod workdir;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no page has moved onto the worker yet")
)]
mod worker;

use rinf::{dart_shutdown, write_interface};
use tokio::sync::oneshot;

write_interface!();

/// Runs until Dart shuts down (app exit, or a hot restart, which starts a
/// fresh `main`), then stops the hub task and waits for it to close the
/// core.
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

use rinf::DartSignal;
use serde::Deserialize;

/// Where the app went, or what Kotlin reported of the background service:
/// reported, not decided, as the hub knows what each means on this
/// platform (`lifecycle.rs`). One channel, as their order matters (the app
/// going off screen before it comes back), and nothing answers them. Of no
/// page, and not fenced by the hub's epoch: a report is a fact about the
/// app, not an answer to what a failed hub showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, DartSignal)]
pub enum LifecycleIntent {
    /// The app went off screen (hidden or paused).
    Backgrounded,
    /// The app is on screen again (shown or resumed).
    Foregrounded,
    /// Kotlin's definitive report on the background service: `running`
    /// once `startForeground` succeeded, not once the service stopped or
    /// the system refused it.
    BackgroundService { running: bool },
}

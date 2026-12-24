use rinf::RustSignal;
use serde::Serialize;

/// What the preferences ask of Android's stay-connected service (D21), on
/// no page's channel: a command, not state. Dart carries it out and keeps
/// nothing. Asked, not assumed: Kotlin reports the outcome back as
/// `LifecycleIntent::BackgroundService`, and only that report holds the link.
/// A struct, not a fieldless enum: rinf gives a fieldless enum no stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, RustSignal)]
pub struct BackgroundServiceShown {
    /// Start it (starting a running service starts nothing, but Kotlin
    /// reports again), or stop it.
    pub run: bool,
}

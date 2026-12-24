use rinf::RustSignal;
use serde::Serialize;

/// Something for Dart to do once: a command, not state. Dart performs it
/// and keeps nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, RustSignal)]
pub enum PlatformEffect {
    /// Start (`run`) or stop the Android stay-connected service. Asked,
    /// not assumed: Kotlin reports the outcome back as
    /// `GuiIntent::BackgroundService`, and only that report holds the link.
    BackgroundService { run: bool },
}

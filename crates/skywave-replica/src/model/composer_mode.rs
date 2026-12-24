/// What a session's composer writes on this device: a message to the agent
/// or a shell command for the server. Never synced (D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ComposerMode {
    #[default]
    Agent,
    Shell,
}

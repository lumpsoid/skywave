use skywave_proto::RunWhen;

/// A message or shell command being written on this device, kept in the
/// local store and never synced (D5). A session has one per
/// [`ComposerMode`](super::ComposerMode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub text: String,
    /// Position in `text`, counted in Unicode scalar values (`char`s), so it
    /// means the same on both sides of the FFI.
    pub cursor: usize,
    /// The condition the shell command runs on once sent. Only a shell
    /// draft has one; an agent draft's is always [`RunWhen::Always`].
    pub when: RunWhen,
}

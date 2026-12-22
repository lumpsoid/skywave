use super::{ComposerMode, SnippetId};

/// A prompt saved on this device to use again in any session, kept in the
/// local store and never synced (D5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub id: SnippetId,
    /// What the user called it; `None` shows its text's first line.
    pub name: Option<String>,
    pub text: String,
    /// The composer it is for: a prompt or a shell command. A text is
    /// saved once per kind.
    pub kind: ComposerMode,
    /// Orders snippets by when they were last saved or used: higher is
    /// later.
    pub used: u64,
}

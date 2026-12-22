use uuid::Uuid;

/// Identifies a [`Snippet`](super::Snippet); made on this device and never sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SnippetId(pub Uuid);

impl SnippetId {
    /// A fresh, time-ordered (UUIDv7) id.
    pub fn new() -> SnippetId {
        SnippetId(Uuid::now_v7())
    }
}

impl Default for SnippetId {
    fn default() -> SnippetId {
        SnippetId::new()
    }
}

impl From<Uuid> for SnippetId {
    fn from(uuid: Uuid) -> SnippetId {
        SnippetId(uuid)
    }
}

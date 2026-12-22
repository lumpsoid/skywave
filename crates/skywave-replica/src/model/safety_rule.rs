use skywave_proto::SessionId;

/// A shell command prefix the safety check trusts (`on`), as the newest
/// `SafetyRuleSet` for its `words` left it. Kept in every session's replica,
/// off rules included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyRule {
    pub words: Vec<String>,
    pub on: bool,
    /// The session the newest `SafetyRuleSet` was logged in; a removal is
    /// sent there.
    pub session_id: SessionId,
}

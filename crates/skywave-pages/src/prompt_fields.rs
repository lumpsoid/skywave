//! The fields of a prompt that starts a session on the server: its workdir,
//! and optionally a conversation from outside Skywave to continue and a branch
//! to run in a worktree of. The session list's prompt for a new session and
//! the session page's prompt that recreates a refused one share them.
//!
//! The fields are the user's. A page writes into them only by a fill, which
//! hands out a new `rev`: an edit made on an older one was typed into a text
//! that is gone, and changes nothing.

/// The three fields, the `rev` they were last filled at, and whether a blank
/// workdir was refused since.
#[derive(Debug)]
pub(crate) struct PromptFields {
    workdir: String,
    conversation: String,
    worktree: String,
    rev: u32,
    /// Accept found the workdir blank, and it was not edited since.
    refused_blank: bool,
}

/// What the fields hold when accepted: what a create sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub(crate) workdir: String,
    pub(crate) conversation: String,
    pub(crate) worktree: String,
}

/// One of the three fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptField {
    Workdir,
    Conversation,
    Worktree,
}

impl PromptFields {
    /// The fields filled with these values at `rev`, a new one.
    pub(crate) fn filled(rev: u32, workdir: &str, conversation: &str, worktree: &str) -> Self {
        Self {
            workdir: typed(workdir),
            conversation: typed(conversation),
            worktree: typed(worktree),
            rev,
            refused_blank: false,
        }
    }

    pub(crate) fn workdir(&self) -> &str {
        &self.workdir
    }

    pub(crate) fn conversation(&self) -> &str {
        &self.conversation
    }

    pub(crate) fn worktree(&self) -> &str {
        &self.worktree
    }

    /// The fill the fields were last given; an edit names it.
    pub(crate) fn rev(&self) -> u32 {
        self.rev
    }

    /// Accept found the workdir blank, and it was not edited since: the page
    /// says so under the field.
    pub(crate) fn refused_blank(&self) -> bool {
        self.refused_blank
    }

    /// Writes `workdir` into its field at `rev`, a new one.
    pub(crate) fn fill_workdir(&mut self, rev: u32, workdir: String) {
        self.rev = rev;
        self.workdir = workdir;
        self.refused_blank = false;
    }

    /// Takes `text` as the user typed it into `field`, filled at `rev`. False,
    /// and nothing changes, for an edit of an older fill.
    pub(crate) fn edit(&mut self, field: PromptField, rev: u32, text: &str) -> bool {
        if rev != self.rev {
            return false;
        }
        let text = typed(text);
        match field {
            PromptField::Workdir => {
                self.workdir = text;
                self.refused_blank = false;
            }
            PromptField::Conversation => self.conversation = text,
            PromptField::Worktree => self.worktree = text,
        }
        true
    }

    /// What the fields hold, to create with; `None` for a blank workdir, which
    /// is then refused until it is edited.
    pub(crate) fn accept(&mut self) -> Option<Accepted> {
        if self.workdir.trim().is_empty() {
            self.refused_blank = true;
            return None;
        }
        Some(Accepted {
            workdir: self.workdir.clone(),
            conversation: self.conversation.clone(),
            worktree: self.worktree.clone(),
        })
    }
}

/// What a field holds of `text`: one line, as pasted text may not be.
fn typed(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_of_an_older_fill_changes_nothing() {
        let mut fields = PromptFields::filled(2, "/srv", "", "");
        assert!(!fields.edit(PromptField::Workdir, 1, "/late"));
        assert_eq!(fields.workdir(), "/srv");
        assert!(fields.edit(PromptField::Worktree, 2, "feat/x\u{7}"));
        assert_eq!(
            fields.worktree(),
            "feat/x",
            "one line, no control characters"
        );
    }

    #[test]
    fn a_blank_workdir_is_refused_until_it_is_edited() {
        let mut fields = PromptFields::filled(1, "  ", "abc", "");
        assert_eq!(fields.accept(), None);
        assert!(fields.refused_blank());
        assert!(fields.edit(PromptField::Conversation, 1, "def"));
        assert!(fields.refused_blank(), "another field leaves the refusal");
        assert!(fields.edit(PromptField::Workdir, 1, "/srv"));
        assert!(!fields.refused_blank());
        assert_eq!(
            fields.accept(),
            Some(Accepted {
                workdir: "/srv".into(),
                conversation: "def".into(),
                worktree: String::new(),
            })
        );
    }
}

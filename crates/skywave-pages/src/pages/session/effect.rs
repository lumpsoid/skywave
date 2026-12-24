//! What a row action asks of the head once: text to copy, a file to open, a
//! row to scroll to, or only why it did nothing. It stays in the screen until
//! the user's next intent on the page, numbered so a screen sent again does
//! it no second time.

use std::path::PathBuf;

use super::timeline::RowKey;

/// What the user's last Copy, Open or Show in chat on a row came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowEffect {
    /// Grows with each effect given while the page is open, so a screen sent
    /// again does it no second time. The head counts anew after each `Open`.
    pub number: u32,
    /// The row it was asked on: where its note shows, or where to scroll.
    pub key: RowKey,
    pub kind: RowEffectKind,
}

/// What the head does for a [`RowEffect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowEffectKind {
    /// Put `text` on the clipboard, and say `note` (`copied 4.0 KiB`).
    Copy { text: String, note: String },
    /// Open the file at `path` with the platform's viewer.
    Open { path: PathBuf },
    /// Scroll to the row, which now shows.
    Reveal,
    /// Nothing to do but say why: `not downloaded yet`, `downloading 4.0 KiB ·
    /// copy again when it is here`, `too large to copy (…)`.
    Note(String),
}

/// The effects the page gave while open.
#[derive(Debug, Default)]
pub(super) struct Effects {
    given: u32,
    last: Option<RowEffect>,
    /// `last` went out in the answer to the intent that gave it.
    answered: bool,
}

impl Effects {
    /// Takes `kind`, on the row `key`, as the effect of the intent being
    /// answered, numbered after the last one.
    pub(super) fn give(&mut self, key: RowKey, kind: RowEffectKind) {
        self.given += 1;
        self.last = Some(RowEffect {
            number: self.given,
            key,
            kind,
        });
        self.answered = false;
    }

    /// An intent of the user's is answered: the effect it gave stays, one an
    /// earlier intent gave goes.
    pub(super) fn answer(&mut self) {
        if self.answered {
            self.last = None;
        }
        self.answered = true;
    }

    /// The effect the screen carries now.
    pub(super) fn last(&self) -> Option<&RowEffect> {
        self.last.as_ref()
    }
}

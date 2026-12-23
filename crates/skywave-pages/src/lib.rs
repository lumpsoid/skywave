//! The GUI's page controllers (`ARCH-CORE-HEAD.md` C2, D72). Each page of
//! [`pages`] keeps its state, runs the story of each user intent on it and
//! answers with the whole screen. The hub maps signals to these calls; no
//! rule is there or in Dart.
//!
//! Two shared concepts, which more than one page uses: [`link`], what is said
//! of the link, and [`preferences`], what the user chose on this device.

pub mod link;
pub mod pages;
pub mod preferences;
mod text;

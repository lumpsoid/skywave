//! The GUI's page controllers (`ARCH-CORE-HEAD.md` C2, D72). Each page of
//! [`pages`] keeps its state, runs the story of each user intent on it and
//! answers with the whole screen. The hub maps signals to these calls; no
//! rule is there or in Dart.
//!
//! Three shared concepts, which more than one page uses: [`link`], what is said
//! of the link, [`preferences`], what the user chose on this device, and
//! [`usage_limits`], the limits of the agent's account. One concept belongs to
//! no page: [`alerts`], the system notifications. [`pieces`] are what
//! several pages' screens show alike.

pub mod alerts;
pub mod link;
pub mod pages;
pub mod pieces;
pub mod preferences;
mod prompt_fields;
mod text;
pub mod usage_limits;

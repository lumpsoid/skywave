//! The head: core's latest snapshot plus what the GUI head keeps itself
//! (what was sent to Dart). Snapshots, intents and
//! dispatch results go in; signals for Dart and actions for the dispatcher
//! come out, in order. No rinf here: the loop in `run` sends what comes out.

use skywave_replica::{Action, ViewState};

use crate::dispatcher::{Dispatched, Tag};
use crate::signals::{GuiIntent, ScreenUpdate};

use crate::{intents, screen};

/// Something a step asks for, in the order it must happen.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Screen(ScreenUpdate),
    /// Hand `action` to the dispatcher with `tag`.
    Dispatch(Tag, Action),
}

/// What Dart was sent last, so only changes go out.
#[derive(Debug, Default)]
struct Sent {
    screen: Option<ScreenUpdate>,
}

/// The GUI head's state. See the module docs.
#[derive(Debug, Default)]
pub struct Head {
    view: Option<ViewState>,
    next_tag: Tag,
    sent: Sent,
}

impl Head {
    /// A snapshot from the core.
    pub fn on_view(&mut self, view: ViewState) -> Vec<Out> {
        let mut out = Vec::new();
        self.view = Some(view);
        self.publish(&mut out);
        out
    }

    /// A GUI intent.
    pub fn on_intent(&mut self, intent: GuiIntent) -> Vec<Out> {
        let mut out = Vec::new();
        // Dart sends only `Back` this way, which no page shows: a refusal is
        // logged, and the pages report their own failures (C10).
        if let Err(text) = self.intent(intent, &mut out) {
            tracing::warn!(%text, "intent refused");
        }
        self.publish(&mut out);
        out
    }

    /// The result of a dispatched action.
    pub fn on_dispatched(&mut self, done: Dispatched) -> Vec<Out> {
        let mut out = Vec::new();
        if let Err(error) = done.result {
            tracing::warn!(%error, "dispatch failed");
        }
        self.publish(&mut out);
        out
    }

    fn intent(&mut self, intent: GuiIntent, out: &mut Vec<Out>) -> Result<(), String> {
        match intent {
            GuiIntent::AppReady => {
                self.sent = Sent::default();
            }
            GuiIntent::Act { action } => {
                let action = intents::action(action)?;
                self.dispatch(action, out);
            }
            // The hub task's, which keeps it from every head.
            GuiIntent::HubFailedSeen { .. } => {}
        }
        Ok(())
    }

    fn dispatch(&mut self, action: Action, out: &mut Vec<Out>) {
        self.next_tag += 1;
        out.push(Out::Dispatch(self.next_tag, action));
    }

    /// Sends Dart what changed since it was last sent.
    fn publish(&mut self, out: &mut Vec<Out>) {
        let Some(view) = &self.view else {
            return;
        };
        let shown = screen::update(view);
        if self.sent.screen.as_ref() != Some(&shown) {
            self.sent.screen = Some(shown.clone());
            out.push(Out::Screen(shown));
        }
    }
}

#[cfg(test)]
#[path = "head_tests.rs"]
mod tests;

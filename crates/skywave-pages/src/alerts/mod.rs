//! The alerts (D64, D72): which system notifications the replica's attention
//! asks for, and which to take down. It runs after every change to the
//! replica, with or without a page open, and keeps the watchers and the ids it
//! posted under. The hub sends what it answers on its own signal; Dart posts
//! or takes down the notification and keeps nothing.

mod ids;
#[cfg(test)]
mod tests;

use skywave_present::policy::{AlertWatcher, IdleWatcher, ShellAlertWatcher};
use skywave_replica::{Attention, SessionId};

use crate::preferences::NotificationSwitches;
use ids::NotificationIds;

/// A system notification's id: one per session and kind, the same in every
/// process. Always positive, so a negative id is free for a notification of
/// no session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotificationId(pub i32);

/// Which alert of a session a notification is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    /// An approval is waiting: `approval needed · <title>`.
    Approval,
    /// A long shell run of this device's finished: `make test · exit 1 ·
    /// <title>`.
    Shell,
    /// The session's agent went from working to idle: `agent idle · <title>`.
    Idle,
}

/// What the system notifications must do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notification {
    /// Show it, replacing the one with the same `id`. `title` is the
    /// session's, sanitised (may be empty); `body` the line to show; a tap
    /// opens `session`.
    Post {
        id: NotificationId,
        kind: AlertKind,
        title: String,
        body: String,
        session: SessionId,
    },
    /// Take it down if it is up: its session no longer waits on an approval,
    /// its idle session works again, the session is gone, or the app that
    /// [`stopped`] was opened again.
    Dismiss { id: NotificationId },
    /// Show that the app stopped, replacing the one with the same `id`. Of
    /// no session: a tap opens the app.
    Stopped {
        id: NotificationId,
        title: String,
        body: String,
    },
}

/// The notification saying the app stopped off screen: negative, apart from
/// every session's, and not -1, the background service's
/// (`StayConnectedService.NOTIFICATION_ID`).
const STOPPED: NotificationId = NotificationId(-2);

/// That an internal error stopped the app in the background, for when it
/// failed off screen again and gave up restarting itself. Opening it
/// restarts it.
pub fn stopped() -> Notification {
    Notification::Stopped {
        id: STOPPED,
        title: "Skywave stopped".to_owned(),
        body: "An internal error stopped it in the background. Open it to restart.".to_owned(),
    }
}

/// Takes [`stopped`]'s notification down, if it is up: the app opened again.
pub fn restarted() -> Notification {
    Notification::Dismiss { id: STOPPED }
}

/// The alerts since the worker started: what the replica counted that was
/// seen, and the id each session's notifications go by.
#[derive(Debug, Default)]
pub struct Alerts {
    /// `None` until the first change is seen: the approvals it already
    /// counts need no alert.
    approvals: Option<AlertWatcher>,
    /// From 0, not from the first change: a run that finished in a catch-up
    /// before it is still news.
    shell: ShellAlertWatcher,
    /// From 0, like `shell`.
    idle: IdleWatcher,
    ids: NotificationIds,
}

impl Alerts {
    /// What the replica's `attention` now asks of the system notifications,
    /// in order. The first call alerts on no approval it already counts.
    /// `switches` stop only posts: a dismissal always goes, so a notification
    /// shown before a switch went off still comes down.
    #[must_use]
    pub fn synced(
        &mut self,
        attention: &Attention,
        switches: NotificationSwitches,
    ) -> Vec<Notification> {
        let mut out = Vec::new();
        match &mut self.approvals {
            None => self.approvals = Some(AlertWatcher::new(attention)),
            Some(approvals) => {
                let update = approvals.observe(attention);
                for session in update.cleared {
                    out.push(self.dismiss(session, AlertKind::Approval));
                }
                // An alert whose approvals were all answered by the same
                // change names no session: nothing is left to show.
                if let Some(alert) = update.alert
                    && let Some(session) = alert.session_id
                    && posts(switches, AlertKind::Approval)
                {
                    let body = alert.notice();
                    let title = alert.title.unwrap_or_default();
                    out.push(self.post(session, AlertKind::Approval, title, body));
                }
            }
        }
        if let Some(notice) = self.shell.observe(attention)
            && let Some(last) = &attention.last_shell
            && posts(switches, AlertKind::Shell)
        {
            let body = notice.notice();
            out.push(self.post(last.session_id, AlertKind::Shell, notice.title, body));
        }
        let update = self.idle.observe(attention);
        for session in update.cleared {
            out.push(self.dismiss(session, AlertKind::Idle));
        }
        if posts(switches, AlertKind::Idle) {
            for notice in update.notices {
                let body = notice.notice();
                out.push(self.post(notice.session_id, AlertKind::Idle, notice.title, body));
            }
        }
        out
    }

    fn post(
        &mut self,
        session: SessionId,
        kind: AlertKind,
        title: String,
        body: String,
    ) -> Notification {
        Notification::Post {
            id: self.ids.id(session, kind),
            kind,
            title,
            body,
            session,
        }
    }

    fn dismiss(&mut self, session: SessionId, kind: AlertKind) -> Notification {
        Notification::Dismiss {
            id: self.ids.id(session, kind),
        }
    }
}

/// Whether `switches` let an alert of `kind` become a notification.
fn posts(switches: NotificationSwitches, kind: AlertKind) -> bool {
    switches.all
        && match kind {
            AlertKind::Approval => switches.approvals,
            AlertKind::Shell => switches.shell,
            AlertKind::Idle => switches.idle,
        }
}

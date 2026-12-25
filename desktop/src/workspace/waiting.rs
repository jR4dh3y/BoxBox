//! A location opened before its provider answered: a server's drive, a
//! Google account or an rclone location. The window waits for one at a
//! time, the one clicked last, so an earlier choice that answers later
//! never takes the pane. Going anywhere drops it.

use super::{PaneTarget, Workspace};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Opening {
    /// A drive, or a folder inside one such as a favorite; None for the server's first drive.
    Server { server: String, drive: Option<String> },
    /// A Google account's My Drive, by connection id.
    GoogleDrive(String),
    /// An rclone location, by its id.
    Rclone(String),
}

pub(crate) struct Waiting {
    pub opening: Opening,
    pub pane: PaneTarget,
}

impl Workspace {
    /// Opens `opening` in the active pane once its provider answers, in place of any earlier choice.
    pub(crate) fn wait_to_open(&mut self, opening: Opening) {
        self.waiting = Some(Waiting { opening, pane: self.active_pane });
    }

    /// What waits, when `wanted` says it is what just answered; it no longer waits.
    pub(crate) fn take_waiting(&mut self, wanted: impl FnOnce(&Opening) -> bool) -> Option<Waiting> {
        self.waiting.take_if(|waiting| wanted(&waiting.opening))
    }

    pub(crate) fn is_waiting(&self, opening: &Opening) -> bool {
        self.waiting.as_ref().is_some_and(|waiting| waiting.opening == *opening)
    }
}

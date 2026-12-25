//! A location a pane opens once its provider answers: a server's drive
//! while the server connects, a Google account's My Drive while Google
//! does, an rclone location while rclone answers, or a bucket while it
//! checks its key. A pane waits for its latest choice only, so an earlier
//! choice that answers first does not open.

use std::collections::HashMap;

use super::PaneTarget;

/// What a pane waits to open.
#[derive(Debug)]
pub(crate) enum PendingOpen {
    /// A drive, or a folder inside one such as a favorite; `None` for the server's first drive.
    ServerDrive { server: String, drive: Option<String> },
    GoogleDrive { connection: String },
    Rclone { id: String },
    Bucket { id: String },
}

/// Each pane's one pending open.
#[derive(Default)]
pub(crate) struct PendingOpens(HashMap<PaneTarget, PendingOpen>);

impl PendingOpens {
    /// `pane` waits for `open` now, instead of what it waited for before.
    pub fn wait(&mut self, pane: PaneTarget, open: PendingOpen) {
        self.0.insert(pane, open);
    }

    /// `pane` went somewhere else, or closed.
    pub fn forget(&mut self, pane: PaneTarget) {
        self.0.remove(&pane);
    }

    /// Whether a pane waits for this drive of `server`.
    pub fn opens_server_drive(&self, server: &str, drive: &str) -> bool {
        self.0.values().any(|open| matches!(open, PendingOpen::ServerDrive { server: waiting, drive: Some(name) } if waiting == server && name == drive))
    }

    /// Takes the panes still waiting for `server`, with the drive each waits for.
    pub fn take_server_drives(&mut self, server: &str) -> Vec<(PaneTarget, Option<String>)> {
        self.take(|open| match open {
            PendingOpen::ServerDrive { server: waiting, drive } if waiting == server => Some(drive.clone()),
            _ => None,
        })
    }

    /// Takes the panes still waiting for the Google account `connection`.
    pub fn take_google_drive(&mut self, connection: &str) -> Vec<PaneTarget> {
        let taken = self.take(|open| matches!(open, PendingOpen::GoogleDrive { connection: waiting } if waiting == connection).then_some(()));
        taken.into_iter().map(|(pane, ())| pane).collect()
    }

    /// Takes the panes still waiting for the rclone location `id`.
    pub fn take_rclone(&mut self, id: &str) -> Vec<PaneTarget> {
        let taken = self.take(|open| matches!(open, PendingOpen::Rclone { id: waiting } if waiting == id).then_some(()));
        taken.into_iter().map(|(pane, ())| pane).collect()
    }

    /// Takes the panes still waiting for the bucket `id`.
    pub fn take_bucket(&mut self, id: &str) -> Vec<PaneTarget> {
        let taken = self.take(|open| matches!(open, PendingOpen::Bucket { id: waiting } if waiting == id).then_some(()));
        taken.into_iter().map(|(pane, ())| pane).collect()
    }

    fn take<T>(&mut self, answered: impl Fn(&PendingOpen) -> Option<T>) -> Vec<(PaneTarget, T)> {
        let mut taken = Vec::new();
        self.0.retain(|pane, open| match answered(open) {
            Some(value) => {
                taken.push((*pane, value));
                false
            }
            None => true,
        });
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_waits_for_its_latest_choice_only() {
        let mut opens = PendingOpens::default();
        let (first, second) = (PaneTarget(0), PaneTarget(1));
        opens.wait(first, PendingOpen::ServerDrive { server: "nas".into(), drive: Some("media".into()) });
        opens.wait(second, PendingOpen::ServerDrive { server: "nas".into(), drive: None });
        assert!(opens.opens_server_drive("nas", "media"));
        // The first pane's next click replaces its server drive.
        opens.wait(first, PendingOpen::GoogleDrive { connection: "drive-1".into() });
        assert!(!opens.opens_server_drive("nas", "media"));
        assert_eq!(opens.take_server_drives("nas"), [(second, None)]);
        assert!(opens.take_server_drives("nas").is_empty(), "taken once");
        assert!(opens.take_google_drive("drive-2").is_empty());
        assert_eq!(opens.take_google_drive("drive-1"), [first]);
        opens.wait(first, PendingOpen::GoogleDrive { connection: "drive-1".into() });
        opens.forget(first);
        assert!(opens.take_google_drive("drive-1").is_empty());
    }
}

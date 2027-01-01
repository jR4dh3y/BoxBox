//! Google Drive remotes that rclone on this computer already has. BoxBox
//! asks rclone itself, through one `rclone rcd` on loopback (`rcd`): which
//! remotes are Google Drives (`detect`), and their folders and files by
//! Drive ID (`drive`, a second Drive engine). It never reads rclone's config
//! file, keeps no token, and never creates, changes or removes a remote.
//! Nothing goes through a BoxBox server.

pub(crate) mod detect;
pub(crate) mod drive;
pub(crate) mod rcd;
mod trust;
#[cfg(test)]
pub(crate) mod fake;
#[cfg(all(test, target_os = "linux"))]
mod live_test;

/// rclone keeps its settings encrypted, and BoxBox does not ask for the password.
#[derive(Debug)]
pub(crate) struct Locked;

impl std::fmt::Display for Locked {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("rclone’s settings on this computer are locked with a password.")
    }
}

impl std::error::Error for Locked {}

/// The location was removed from BoxBox, so its engine sends nothing more.
#[derive(Debug)]
pub(crate) struct Removed;

impl std::fmt::Display for Removed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This location was removed from BoxBox.")
    }
}

impl std::error::Error for Removed {}

/// rclone no longer has the remote a location opens.
#[derive(Debug)]
pub(crate) struct NotInRclone;

impl std::fmt::Display for NotInRclone {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("rclone on this computer no longer has this Google Drive.")
    }
}

impl std::error::Error for NotInRclone {}

//! The Overview: every drive the window can open, in one list that the cards,
//! the table, the sidebar and the status bar share. This computer's drives and
//! devices come first, then each paired server's drives, as if they were local,
//! then each Google Drive this computer signs in to itself, then each bucket
//! it reaches itself.

use std::sync::Arc;

use gpui::{Context, Window};

use crate::api::bucket::ROOT as BUCKET_ROOT;
use crate::api::drive::MY_DRIVE;
use crate::api::{Api, DriveStats, MountPoint};
use crate::components::skeleton::Wait;
use crate::components::{DriveInfo, DriveState, Usage};
use crate::devices::{Kind, State, Volume};
use crate::pane::Load;
use crate::settings_state::{BucketConnection, DriveConnection, RcloneLocation, ServerConnection};
use crate::workspace::buckets::{self, BucketState};
use crate::workspace::google_drive::{self, DIRECT_LABEL};
use crate::workspace::rclone_drives::{self, RcloneState};
use crate::workspace::servers::{RememberedDrive, ServerState};
use crate::workspace::Workspace;

/// The window's own provider, whose drives and places the sidebar always shows.
pub(crate) struct Home {
    pub api: Arc<Api>,
    pub roots: Load<Vec<MountPoint>>,
    pub drives: Load<Vec<DriveStats>>,
}

impl Home {
    pub fn new(api: Arc<Api>) -> Self {
        Self { api, roots: Load::Loading, drives: Load::Loading }
    }
}

#[derive(Clone)]
pub(crate) enum Storage {
    /// A drive of the window's own provider.
    Drive(DriveStats),
    /// A disk, phone or share the system reports.
    Volume(Volume),
    /// A drive on a paired server.
    ServerDrive { server: ServerConnection, api: Arc<Api>, drive: DriveStats },
    /// A saved server whose drives are not known: connecting, unpaired or offline,
    /// with the server's own words when it gave any.
    Server { server: ServerConnection, status: &'static str, reason: Option<String> },
    /// A drive a server had at the last run, in its place until the server
    /// answers, or with the reason it did not.
    Remembered { server: ServerConnection, drive: RememberedDrive, status: &'static str, reason: Option<String>, wait: Wait },
    /// My Drive of a Google account signed in on this computer, with its
    /// space once Google has reported it.
    GoogleDrive { account: DriveConnection, api: Arc<Api>, drive: Option<DriveStats> },
    /// A Google account whose drive is not open: connecting, signed out or
    /// unreachable, with Google's words when it gave any.
    GoogleAccount { account: DriveConnection, status: &'static str, reason: Option<String> },
    /// A Google Drive remote of rclone's, open as a location, with its space
    /// once rclone has reported it.
    RcloneDrive { location: RcloneLocation, api: Arc<Api>, drive: Option<DriveStats> },
    /// A location whose remote is not open: connecting, gone from rclone,
    /// or unreachable, with the reason.
    RcloneLocation { location: RcloneLocation, status: &'static str, reason: Option<String> },
    /// An S3-compatible bucket whose key is read; `reason` says why it did not answer the last check.
    Bucket { bucket: BucketConnection, api: Arc<Api>, reason: Option<String> },
    /// A bucket being checked, or with no key here.
    BucketPending { bucket: BucketConnection, status: &'static str, reason: Option<String> },
}

pub(crate) fn volume_glyph(volume: &Volume) -> &'static str {
    match (&volume.state, volume.kind) {
        (State::Locked, _) => "lock",
        (_, Kind::Disk) => "hard-drive",
        (_, Kind::Phone) => "smartphone",
        (_, Kind::Network) => "globe",
    }
}

/// A server's drive that rclone mounts there, which can be any cloud.
const RCLONE: &str = "fuse.rclone";

fn usage(drive: &DriveStats) -> DriveState {
    DriveState::Usage(Usage { total: drive.total_bytes, used: drive.used_bytes, free: drive.free_bytes, pct: drive.used_pct })
}

impl Storage {
    /// The server a drive's files pass through on their way, for a cloud
    /// drive a server mounts with rclone. It is not called Google Drive:
    /// rclone reaches many clouds.
    pub(crate) fn via(&self) -> Option<&str> {
        match self {
            Storage::ServerDrive { server, drive, .. } if drive.fs_type.as_deref() == Some(RCLONE) => Some(&server.name),
            Storage::Remembered { server, drive, .. } if drive.fs_type.as_deref() == Some(RCLONE) => Some(&server.name),
            _ => None,
        }
    }

    /// How the drive's files travel, where that matters: straight from
    /// Google, or through a server that must be online.
    pub(crate) fn route(&self) -> Option<String> {
        match self {
            Storage::GoogleDrive { .. } | Storage::GoogleAccount { .. } | Storage::RcloneDrive { .. } | Storage::RcloneLocation { .. } => Some(google_drive::DIRECT_ROUTE.into()),
            Storage::Bucket { .. } | Storage::BucketPending { .. } => Some(buckets::ROUTE.into()),
            _ => self.via().map(|server| format!("Your files pass through {server}. It needs to be online.")),
        }
    }

    /// `name` with the server its files pass through, when they do.
    pub(crate) fn routed(&self, name: &str) -> String {
        match self.via() {
            Some(server) => format!("{name} · Via {server}"),
            None => name.to_string(),
        }
    }

    pub fn info(&self) -> DriveInfo {
        match self {
            Storage::Drive(drive) => DriveInfo {
                name: drive.display_name().to_string().into(),
                glyph: "hard-drive",
                state: usage(drive),
                read_only: drive.read_only,
                origin: None,
                device: drive.device.clone(),
                fs_type: drive.fs_type.clone(),
            },
            Storage::Volume(volume) => {
                let status = |status: &'static str| DriveState::Status { status: status.into(), size: volume.size };
                let (state, read_only) = match &volume.state {
                    State::Mounted { space: Some(space), read_only, .. } if space.total > 0 => {
                        let used = space.total.saturating_sub(space.free);
                        let pct = used as f64 * 100. / space.total as f64;
                        (DriveState::Usage(Usage { total: space.total, used, free: space.free, pct }), *read_only)
                    }
                    State::Mounted { read_only, .. } => (status("Connected"), *read_only),
                    State::Unmounted => (status("Not mounted"), false),
                    State::Locked => (status("Encrypted"), false),
                };
                DriveInfo {
                    name: volume.name.clone().into(),
                    glyph: volume_glyph(volume),
                    state,
                    read_only,
                    origin: None,
                    device: volume.device.clone(),
                    fs_type: volume.fs_type.clone(),
                }
            }
            Storage::ServerDrive { server, drive, .. } => DriveInfo {
                name: self.routed(drive.display_name()).into(),
                glyph: "server",
                state: usage(drive),
                read_only: drive.read_only,
                origin: Some(server.name.clone().into()),
                device: drive.device.clone(),
                fs_type: drive.fs_type.clone(),
            },
            Storage::Server { server, status, .. } => DriveInfo {
                name: server.name.clone().into(),
                glyph: "server",
                state: DriveState::Status { status: (*status).into(), size: None },
                read_only: false,
                origin: None,
                device: Some(server.url.clone()),
                fs_type: None,
            },
            Storage::Remembered { server, drive, status, wait, .. } => DriveInfo {
                name: self.routed(drive.display_name()).into(),
                glyph: "server",
                state: DriveState::Pending { status: (*status).into(), wait: *wait },
                read_only: false,
                origin: Some(server.name.clone().into()),
                device: drive.device.clone(),
                fs_type: drive.fs_type.clone(),
            },
            Storage::GoogleDrive { account, api, drive } => DriveInfo {
                name: DIRECT_LABEL.into(),
                glyph: "cloud",
                // No usage to draw before Google reports the space, or for an account without a limit.
                state: match drive {
                    Some(drive) if drive.total_bytes > 0 => usage(drive),
                    _ => DriveState::Status { status: "Connected".into(), size: None },
                },
                // Copies come in, once the person allows it.
                read_only: !api.capabilities().takes_copies(),
                origin: Some(account.account_email.clone().into()),
                device: None,
                fs_type: None,
            },
            Storage::GoogleAccount { account, status, .. } => DriveInfo {
                name: DIRECT_LABEL.into(),
                glyph: "cloud",
                state: DriveState::Status { status: (*status).into(), size: None },
                read_only: false,
                origin: Some(account.account_email.clone().into()),
                device: None,
                fs_type: None,
            },
            Storage::RcloneDrive { location, api, drive } => DriveInfo {
                name: rclone_drives::label(&location.remote).into(),
                glyph: "cloud",
                state: match drive {
                    Some(drive) if drive.total_bytes > 0 => usage(drive),
                    _ => DriveState::Status { status: "Connected".into(), size: None },
                },
                read_only: !api.capabilities().writable,
                origin: Some(rclone_drives::THROUGH.into()),
                device: None,
                fs_type: None,
            },
            Storage::RcloneLocation { location, status, .. } => DriveInfo {
                name: rclone_drives::label(&location.remote).into(),
                glyph: "cloud",
                state: DriveState::Status { status: (*status).into(), size: None },
                read_only: false,
                origin: Some(rclone_drives::THROUGH.into()),
                device: None,
                fs_type: None,
            },
            Storage::Bucket { bucket, reason, .. } => bucket_info(bucket, if reason.is_some() { "Can’t connect" } else { "Connected" }),
            Storage::BucketPending { bucket, status, .. } => bucket_info(bucket, status),
        }
    }

    /// Whether the pane is on this entry: the same provider, at or under its drive.
    pub fn holds(&self, workspace: &Workspace, api: &Arc<Api>, path: &str) -> bool {
        let under = |root: &str| path == root || path.starts_with(&format!("{root}/"));
        match self {
            Storage::Drive(drive) => Arc::ptr_eq(api, &workspace.home.api) && under(&drive.name),
            Storage::ServerDrive { api: server, drive, .. } => Arc::ptr_eq(api, server) && under(&drive.name),
            Storage::GoogleDrive { api: account, .. } | Storage::RcloneDrive { api: account, .. } => Arc::ptr_eq(api, account) && under(MY_DRIVE),
            // A check makes a new `Api`; panes keep the one they opened with.
            Storage::Bucket { api: bucket, .. } => api.identity() == bucket.identity() && under(BUCKET_ROOT),
            Storage::Volume(_) | Storage::Server { .. } | Storage::Remembered { .. } | Storage::GoogleAccount { .. } | Storage::RcloneLocation { .. } | Storage::BucketPending { .. } => false,
        }
    }
}

impl Workspace {
    /// This computer's drives, its disks, phones and shares, then each saved
    /// server's drives: as the server listed them, as they were at the last run
    /// while it does not answer, or one entry for a server with none to show.
    /// None until this computer's drives load.
    pub(crate) fn storage(&self) -> Option<Vec<Storage>> {
        let Load::Loaded(drives) = &self.home.drives else { return None };
        let local = self.home.api.is_local();
        let mut storage: Vec<Storage> = drives.iter().cloned().map(Storage::Drive).collect();
        if local {
            storage.extend(self.devices.volumes().cloned().map(Storage::Volume));
        }
        for server in &self.desktop_settings.connections {
            let (status, reason, wait) = match self.servers.state(&server.id) {
                Some(ServerState::Ready { api, drives }) if !drives.is_empty() => {
                    storage.extend(drives.iter().map(|drive| Storage::ServerDrive { server: server.clone(), api: api.clone(), drive: drive.clone() }));
                    continue;
                }
                Some(ServerState::Ready { .. }) => ("No drives shared", None, Wait::Stopped),
                Some(ServerState::Connecting { since }) => ("Connecting…", None, Wait::Since(*since)),
                None => ("Connecting…", None, Wait::Stopped),
                Some(ServerState::NeedsPairing(reason)) => ("Not paired", Some(reason.clone()), Wait::Stopped),
                Some(ServerState::Offline(reason)) => ("Can’t reach the server", Some(reason.clone()), Wait::Stopped),
            };
            let remembered = self.servers.remembered(&server.id);
            let ready = matches!(self.servers.state(&server.id), Some(ServerState::Ready { .. }));
            if remembered.is_empty() || ready {
                storage.push(Storage::Server { server: server.clone(), status, reason });
                continue;
            }
            storage.extend(remembered.iter().map(|drive| {
                // The one the user opened says it is on its way.
                let status = if self.pending_opens.opens_server_drive(&server.id, &drive.name) { "Opening…" } else { status };
                Storage::Remembered { server: server.clone(), drive: drive.clone(), status, reason: reason.clone(), wait }
            }));
        }
        for account in &self.desktop_settings.google_drives {
            let (status, reason) = match self.google_drives.state(&account.id) {
                Some(google_drive::DriveState::Ready { api, drive }) => {
                    storage.push(Storage::GoogleDrive { account: account.clone(), api: api.clone(), drive: drive.clone() });
                    continue;
                }
                Some(google_drive::DriveState::Connecting(_)) | None => ("Connecting…", None),
                Some(google_drive::DriveState::SignedOut(reason)) => ("Signed out", Some(reason.clone())),
                Some(google_drive::DriveState::Offline(reason)) => ("Can’t reach Google", Some(reason.clone())),
            };
            storage.push(Storage::GoogleAccount { account: account.clone(), status, reason });
        }
        for location in &self.desktop_settings.rclone_drives {
            let (status, reason) = match self.rclone.state(&location.id) {
                Some(RcloneState::Ready { api, drive }) => {
                    storage.push(Storage::RcloneDrive { location: location.clone(), api: api.clone(), drive: drive.clone() });
                    continue;
                }
                Some(RcloneState::Connecting) | None => ("Connecting…", None),
                Some(RcloneState::Missing(reason)) => ("Unavailable", Some(reason.clone())),
                Some(RcloneState::Offline(reason)) => ("Can’t reach Google", Some(reason.clone())),
            };
            storage.push(Storage::RcloneLocation { location: location.clone(), status, reason });
        }
        for bucket in &self.desktop_settings.buckets {
            let pending = |status, reason| Storage::BucketPending { bucket: bucket.clone(), status, reason };
            storage.push(match self.buckets.state(&bucket.id) {
                Some(BucketState::Connected(api)) => Storage::Bucket { bucket: bucket.clone(), api: api.clone(), reason: None },
                Some(BucketState::Unreachable { api, reason }) => Storage::Bucket { bucket: bucket.clone(), api: api.clone(), reason: Some(reason.clone()) },
                Some(BucketState::Checking(_)) | None => pending("Connecting…", None),
                Some(BucketState::NoKey(reason)) => pending("Needs its secret access key", Some(reason.clone())),
            });
        }
        Some(storage)
    }

    pub(crate) fn open_storage(&mut self, storage: Storage, window: &mut Window, cx: &mut Context<Self>) {
        match storage {
            Storage::Drive(drive) => {
                let home = self.home.api.clone();
                self.navigate_to(self.active_pane, home, drive.name, cx);
            }
            Storage::Volume(volume) => self.open_volume(volume, window, cx),
            Storage::ServerDrive { api, drive, .. } => self.navigate_to(self.active_pane, api, drive.name, cx),
            Storage::Server { server, .. } => self.connect_server(server, true, cx),
            // Opens when the server answers, or tries a failed one again.
            Storage::Remembered { server, drive, .. } => self.open_server_drive_when_ready(server, Some(drive.name), cx),
            Storage::GoogleDrive { api, .. } | Storage::RcloneDrive { api, .. } => self.navigate_to(self.active_pane, api, MY_DRIVE.to_string(), cx),
            Storage::GoogleAccount { account, .. } => self.open_google_drive(account, cx),
            Storage::RcloneLocation { location, .. } => self.open_rclone_drive(location, cx),
            Storage::Bucket { api, .. } => self.navigate_to(self.active_pane, api, BUCKET_ROOT.to_string(), cx),
            Storage::BucketPending { bucket, .. } => self.open_bucket(bucket, cx),
        }
    }
}

/// A bucket's card: "〈bucket〉 · S3", its provider, and its endpoint.
fn bucket_info(bucket: &BucketConnection, status: &str) -> DriveInfo {
    DriveInfo {
        name: bucket.label().into(),
        glyph: "database",
        state: DriveState::Status { status: status.to_string().into(), size: None },
        read_only: false,
        origin: Some(bucket.service.kind().name().into()),
        device: bucket.host(),
        fs_type: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server_drive(fs_type: Option<&str>) -> Storage {
        let server = ServerConnection { id: "nas".into(), name: "nas".into(), url: "http://nas:8080".into() };
        let drive = DriveStats { name: "cloud".into(), label: None, device: None, fs_type: fs_type.map(str::to_string), total_bytes: 100, free_bytes: 60, used_bytes: 40, used_pct: 40., read_only: false };
        Storage::ServerDrive { server, api: Arc::new(Api::new("http://nas:8080", None)), drive }
    }

    #[test]
    fn a_servers_rclone_drive_is_labelled_by_the_server_it_passes_through() {
        let rclone = server_drive(Some("fuse.rclone"));
        assert_eq!(rclone.info().name.to_string(), "cloud · Via nas");
        assert_eq!(rclone.route().as_deref(), Some("Your files pass through nas. It needs to be online."));
        assert!(!rclone.info().name.contains("Google"), "rclone reaches many clouds");
        let disk = server_drive(Some("ext4"));
        assert_eq!((disk.info().name.to_string(), disk.route()), ("cloud".to_string(), None));
    }
}

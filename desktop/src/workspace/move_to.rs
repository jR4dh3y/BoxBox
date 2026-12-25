//! The item menu's Move To: this computer's places and drives, its mounted
//! volumes, every paired server's drives, and every bucket that answered, as
//! Dolphin's Move To lists them.
//! Picking one moves the selection there through the normal transfer, so a
//! taken name asks, the job shows progress, and an original leaves only once
//! its copy is in place. Items of a read-only provider, such as Google Drive,
//! get Copy To instead, which lists the same places.

use std::sync::Arc;

use gpui::{Context, SharedString};

use super::drag_drop::accepts;
use super::operations::{same_provider, ClipboardEntry, ClipboardMode, FileClipboard, PaneTarget};
use super::overview::Storage;
use super::Workspace;
use crate::api::{Api, FileInfo, RootKind};
use crate::components::MenuItem;

/// A folder Move To offers, on this computer or a server.
pub(crate) struct MoveDestination {
    pub label: String,
    pub icon: &'static str,
    pub api: Arc<Api>,
    pub folder: String,
}

impl Workspace {
    /// Whether `name` in `self.home` is known to sit on a read-only drive or volume.
    fn home_root_read_only(&self, name: &str) -> bool {
        let drive_read_only = |drive_name: &str| match &self.home.drives {
            crate::pane::Load::Loaded(drives) => drives.iter().any(|drive| drive.name == drive_name && drive.read_only),
            _ => false,
        };
        if drive_read_only(name) {
            return true;
        }
        if let Some(holder) = self.home.api.place_parent(name).and_then(|parent| parent.split('/').next().map(str::to_string)) {
            if drive_read_only(&holder) {
                return true;
            }
        }
        if self.home.api.is_local() {
            if let Some(real) = self.home.api.lexical_path(name) {
                let deepest = self
                    .devices
                    .volumes()
                    .filter_map(|volume| match &volume.state {
                        crate::devices::State::Mounted { point, read_only, .. } if real.starts_with(point) => Some((point.components().count(), *read_only)),
                        _ => None,
                    })
                    .max_by_key(|(depth, _)| *depth);
                if matches!(deepest, Some((_, true))) {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn move_destinations(&self) -> Vec<MoveDestination> {
        let home = &self.home.api;
        let mut destinations = Vec::new();
        if let crate::pane::Load::Loaded(roots) = &self.home.roots {
            // Places first, as in the sidebar; Recent and Network are listings.
            let places = roots.iter().filter(|root| root.kind == RootKind::Place && root.name != crate::local::RECENT && root.name != crate::local::NETWORK);
            let drives = roots.iter().filter(|root| root.kind == RootKind::Drive);
            for root in places.chain(drives) {
                if self.home_root_read_only(&root.name) {
                    continue;
                }
                let label = self.drive_names.name(&super::drive_names::DriveKey::root(home, &root.name), root.display_name()).to_string();
                let icon = if root.kind == RootKind::Place { "folder" } else { "hard-drive" };
                destinations.push(MoveDestination { label, icon, api: home.clone(), folder: root.name.clone() });
            }
        }
        if home.is_local() {
            for volume in self.devices.volumes() {
                let crate::devices::State::Mounted { point, read_only: false, .. } = &volume.state else {
                    continue;
                };
                if let Some(folder) = home.virtual_path(point) {
                    destinations.push(MoveDestination { label: self.volume_name(volume).to_string(), icon: super::overview::volume_glyph(volume), api: home.clone(), folder });
                }
            }
        }
        for entry in self.storage().unwrap_or_default() {
            match &entry {
                Storage::ServerDrive { server, api, drive } if !drive.read_only => {
                    let label = format!("{} on {}", self.drive_info(&entry).name, server.name);
                    destinations.push(MoveDestination { label, icon: "server", api: api.clone(), folder: drive.name.clone() });
                }
                Storage::Bucket { api, reason: None, .. } => {
                    let label = self.drive_info(&entry).name.to_string();
                    destinations.push(MoveDestination { label, icon: "database", api: api.clone(), folder: crate::api::bucket::ROOT.to_string() });
                }
                _ => {}
            }
        }
        destinations
    }

    /// The "Move To" submenu for the selected items, or "Copy To" when their
    /// provider keeps its originals; `None` when they can go nowhere.
    pub(crate) fn move_to_menu(&self, target: PaneTarget, items: &[FileInfo], read_only: bool, cx: &mut Context<Self>) -> Option<MenuItem> {
        let source = self.pane_by_id(target.0)?.api.clone();
        if items.is_empty() {
            return None;
        }
        let moving = source.capabilities().writable;
        let (label, glyph, mode) = match moving {
            true => ("Move To", "folder-input", ClipboardMode::Cut),
            false => ("Copy To", "copy", ClipboardMode::Copy),
        };
        // A copy leaves the read-only folder as it is.
        let blocked = if moving { read_only } else { self.operation_status.is_busy() };
        let entries: Vec<MenuItem> = self
            .move_destinations()
            .into_iter()
            .enumerate()
            .map(|(index, destination)| {
                let allowed = accepts(items, same_provider(&source, &destination.api), &destination.folder, moving);
                let (items, source) = (items.to_vec(), source.clone());
                MenuItem::action(("move-to", index), destination.label)
                    .icon(destination.icon)
                    .disabled(blocked || !allowed)
                    .on_select(cx.listener(move |this, _, _, cx| {
                        this.close_menus();
                        let entries = items.iter().map(|item| ClipboardEntry { api: source.clone(), item: item.clone() }).collect();
                        let clipboard = FileClipboard { mode, entries };
                        this.start_transfer(target, clipboard, destination.api.clone(), destination.folder.clone(), cx);
                    }))
            })
            .collect();
        if entries.is_empty() {
            return None;
        }
        let id: SharedString = "move-to".into();
        let open = self.open_submenu.as_ref() == Some(&id);
        Some(MenuItem::submenu(id, label, entries, open).icon(glyph))
    }
}

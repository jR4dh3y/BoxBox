//! Validate a reviewed operation against current grants, local permissions and file metadata.

use std::{collections::HashMap, sync::Arc};

use super::{lookup::covers, Api, Command, FileClipboard, FileInfo, RemoteAccessEntry, Run};
use crate::api::ProviderId;
use crate::transfer::same_provider;
use crate::workspace::operations::ClipboardMode;

const CHANGED: &str = "An item changed or disappeared. Check the selection and try again.";
const UNREACHABLE: &str = "Can’t verify access. Check your connection and try again.";
const READ_ONLY: &str = "This location is read-only or unavailable.";

#[derive(Clone, Copy)]
pub(super) enum Permission { View, Download, Edit, Upload, Delete, Manage }

impl Permission {
    pub(super) fn check(self, grants: &[RemoteAccessEntry], path: &str) -> Result<(), &'static str> {
        let allowed = grants.iter().filter(|grant| covers(grant, path)).any(|grant| {
            let caps = &grant.capabilities;
            match self {
                Self::View => caps.view,
                Self::Download => caps.download,
                Self::Edit => caps.edit,
                Self::Upload => caps.upload,
                Self::Delete => caps.delete,
                Self::Manage => caps.manage,
            }
        });
        if allowed { return Ok(()); }
        Err(match self {
            Self::View => "You no longer have access to this location.",
            Self::Download => "You don’t have permission to download these items.",
            Self::Edit => "You don’t have permission to edit here.",
            Self::Upload => "You don’t have permission to add files here.",
            Self::Delete => "You don’t have permission to remove these items.",
            Self::Manage => "You don’t have permission to share this item.",
        })
    }
}

impl Command {
    fn permission(self) -> Permission {
        match self {
            Self::Delete => Permission::Delete,
            Self::Rename | Self::Cut | Self::NewFolder => Permission::Edit,
            Self::NewFile => Permission::Upload,
            Self::Download | Self::Copy | Self::QuickLook => Permission::Download,
            Self::Share => Permission::Manage,
            _ => Permission::View,
        }
    }

    pub(super) fn check_grants(self, grants: &[RemoteAccessEntry], api: &Api, folder: &str, items: &[FileInfo], clipboard: Option<&FileClipboard>) -> Result<(), &'static str> {
        if self == Self::Paste {
            let clipboard = clipboard.ok_or("Copy or cut items first.")?;
            for entry in &clipboard.entries {
                if same_provider(&entry.api, api) {
                    // Copies and renames on one server require an editable destination.
                    Permission::Edit.check(grants, folder)?;
                    let action = if clipboard.mode == ClipboardMode::Cut { Self::Cut } else { Self::Copy };
                    action.check_item(grants, &entry.item)?;
                } else {
                    Permission::Upload.check(grants, folder)?;
                    if entry.item.is_dir { Permission::Edit.check(grants, folder)?; }
                }
            }
            return Ok(());
        }
        if self.for_folder() {
            return self.permission().check(grants, folder);
        }
        for item in items { self.check_item(grants, item)?; }
        Ok(())
    }

    fn check_item(self, grants: &[RemoteAccessEntry], item: &FileInfo) -> Result<(), &'static str> {
        self.permission().check(grants, &item.path)?;
        if self == Self::Cut {
            Permission::Delete.check(grants, &item.path)?;
        } else if self == Self::Reveal {
            let parent = item.path.rsplit_once('/').map_or("", |(parent, _)| parent);
            Permission::View.check(grants, parent).map_err(|_| "You don’t have access to the containing folder.")?;
        }
        Ok(())
    }
}

fn writable(api: &Api, path: &str) -> Result<(), &'static str> {
    let real = api.local_path(path).ok().flatten().ok_or(READ_ONLY)?;
    if crate::local::writable(&real) { Ok(()) } else { Err(READ_ONLY) }
}

fn unchanged(expected: &FileInfo, actual: &FileInfo) -> Result<(), &'static str> {
    if expected.path == actual.path && expected.is_dir == actual.is_dir && expected.mod_time == actual.mod_time && expected.size == actual.size {
        Ok(())
    } else {
        Err(CHANGED)
    }
}

fn check_sources(api: &Api, items: &[FileInfo], write: bool, run: &Run) -> Result<(), &'static str> {
    if write && !api.is_local() {
        for batch in items.chunks(128) {
            if run.stopped() { return Err(CHANGED); }
            let paths: Vec<_> = batch.iter().map(|item| item.path.as_str()).collect();
            let Some(current) = api.server_entries(&paths).map_err(|_| UNREACHABLE)? else {
                return check_listings(api, items, run);
            };
            if current.len() != batch.len() { return Err(CHANGED); }
            for (expected, actual) in batch.iter().zip(&current) {
                unchanged(expected, actual)?;
            }
        }
        return Ok(());
    }
    if !api.is_local() { return Ok(()); }
    let mut checked = std::collections::HashSet::new();
    for item in items {
        if run.stopped() { return Err(CHANGED); }
        unchanged(item, &api.stat(&item.path).map_err(|_| CHANGED)?)?;
        if write {
            let parent = item.path.rsplit_once('/').ok_or(CHANGED)?.0;
            if checked.insert(parent) { writable(api, parent)?; }
        }
    }
    Ok(())
}

/// Buckets and older servers can still check a selection with one listing per folder.
fn check_listings(api: &Api, items: &[FileInfo], run: &Run) -> Result<(), &'static str> {
    let mut folders: HashMap<&str, Vec<&FileInfo>> = HashMap::new();
    for item in items {
        let parent = item.path.rsplit_once('/').ok_or(CHANGED)?.0;
        folders.entry(parent).or_default().push(item);
    }
    for (parent, expected) in folders {
        if run.stopped() { return Err(CHANGED); }
        let listed = api.list(parent).map_err(|_| UNREACHABLE)?;
        let by_path: HashMap<_, _> = listed.iter().map(|item| (item.path.as_str(), item)).collect();
        for item in expected {
            unchanged(item, by_path.get(item.path.as_str()).ok_or(CHANGED)?)?;
        }
    }
    Ok(())
}

pub(super) fn verify(api: &Arc<Api>, folder: &str, command: Command, items: &[FileInfo], clipboard: Option<&FileClipboard>, run: &Run) -> Result<(), &'static str> {
    if matches!(api.identity(), ProviderId::Server { .. }) {
        let grants = api.my_access().map_err(|_| UNREACHABLE)?;
        command.check_grants(&grants, api, folder, items, clipboard)?;
    }
    if !command.for_folder() {
        return check_sources(api, items, matches!(command, Command::Rename | Command::Cut | Command::Delete | Command::Compress), run);
    }
    if api.is_local() && command != Command::Pin { writable(api, folder)?; }
    if command != Command::Paste { return Ok(()); }
    let clipboard = clipboard.ok_or("Copy or cut items first.")?;
    let cut = clipboard.mode == ClipboardMode::Cut;
    let mut sources = HashMap::new();
    for entry in &clipboard.entries {
        let (_, files) = sources.entry(Arc::as_ptr(&entry.api)).or_insert_with(|| (&entry.api, Vec::new()));
        files.push(entry.item.clone());
    }
    for (_, (source, files)) in sources {
        if run.stopped() { return Err(CHANGED); }
        if !same_provider(source, api) && matches!(source.identity(), ProviderId::Server { .. }) {
            let grants = source.my_access().map_err(|_| UNREACHABLE)?;
            for item in &files {
                Permission::Download.check(&grants, &item.path)?;
                if cut { Permission::Delete.check(&grants, &item.path)?; }
            }
        }
        check_sources(source, &files, cut, run)?;
    }
    Ok(())
}

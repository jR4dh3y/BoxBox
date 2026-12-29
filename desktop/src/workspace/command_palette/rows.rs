//! Results retain provider identity. A saved path alone never authorizes navigation.

use std::sync::Arc;

use gpui::Context;

use super::super::{favorites::FavoriteProvider, overview::Storage, ViewMode};
use super::{Api, Command, FileInfo, Load, Palette, Workspace};
use crate::api::RootKind;
use crate::format::file_icon;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope { All, Files, Places, Actions }

impl Scope {
    pub const ALL: [Self; 4] = [Self::All, Self::Files, Self::Places, Self::Actions];

    pub fn label(self) -> &'static str {
        match self { Self::All => "All", Self::Files => "Files", Self::Places => "Places", Self::Actions => "Actions" }
    }
}

#[derive(Clone)]
pub(crate) enum Target {
    File(FileInfo),
    Folder(Arc<Api>, String),
    Device(Box<Storage>),
    Command(Command),
    Retry,
}

pub(crate) struct Row {
    pub label: String,
    pub group: &'static str,
    pub glyph: &'static str,
    pub detail: String,
    pub shortcut: &'static str,
    pub reason: Option<&'static str>,
    pub target: Target,
}

impl Row {
    pub(super) fn new(label: impl Into<String>, group: &'static str, glyph: &'static str, target: Target) -> Self {
        Self { label: label.into(), group, glyph, detail: String::new(), shortcut: "", reason: None, target }
    }

    fn matches(&self, query: &str) -> bool {
        if query.is_empty() { return true; }
        let keywords = match &self.target {
            Target::Command(command) => command.keywords(),
            Target::Device(_) => "storage drive device server",
            Target::Retry | Target::File(_) => return true,
            Target::Folder(_, path) => path,
        };
        let text = format!("{} {} {} {} {keywords}", self.label, self.group, self.detail, self.shortcut).to_lowercase();
        query.split_whitespace().all(|term| text.contains(term))
    }
}

impl Workspace {
    pub(crate) fn palette_path(&self, path: &str) -> String {
        let pane = self.pane();
        let display = pane.api.display_path(path);
        let Load::Loaded(roots) = &pane.roots else { return display };
        let name = path.split('/').next().unwrap_or_default();
        let Some(root) = roots.iter().find(|root| root.name == name) else { return display };
        let label = self.root_name(&pane.api, root);
        display.strip_prefix(name).map_or_else(|| display.clone(), |tail| format!("{label}{tail}"))
    }

    fn palette_places(&self, palette: &Palette, rows: &mut Vec<Row>, commands: Vec<Row>) {
        let api = &self.pane().api;
        let home = &self.home.api;
        rows.insert(0, Row::new("Overview", "Places", "layout-dashboard", Target::Folder(home.clone(), String::new())));
        if let Load::Loaded(roots) = &self.home.roots {
            for root in roots.iter().filter(|r| r.kind == RootKind::Place) {
                let label = self.root_name(home, root);
                let glyph = if root.name == "recent" { "history" } else { crate::ui::place_icon(&root.name) };
                rows.push(Row::new(label, "Places", glyph, Target::Folder(home.clone(), root.name.clone())));
            }
        }
        if let Load::Loaded(access) = &palette.access {
            for grant in access.iter().filter(|grant| grant.is_dir && grant.capabilities.view && grant.path.contains('/')) {
                let mut row = Row::new(&grant.name, "Places", "folder", Target::Folder(api.clone(), grant.path.clone()));
                row.detail = grant.path.clone();
                row.reason = (!grant.available).then_some("Unavailable. Reconnect the drive and retry.");
                rows.push(row);
            }
        }
        rows.extend(commands);
        for storage in self.storage().unwrap_or_default() {
            let info = self.drive_info(&storage);
            let origin = info.origin.as_ref().map_or("", |s| s.as_ref());
            let status = info.state.status().map_or("", |s| s.as_ref());
            let retry = matches!(storage, Storage::Server { .. } | Storage::Remembered { .. } | Storage::GoogleAccount { .. } | Storage::RcloneLocation { .. } | Storage::BucketPending { .. })
                && !matches!(status, "Connecting…" | "Opening…" | "No drives shared");
            let detail = [origin, status, if retry { "Reconnect" } else if info.read_only { "Read-only" } else { "" }]
                .into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            let mut row = Row::new(info.name.to_string(), "Devices", info.glyph, Target::Device(Box::new(storage)));
            row.detail = detail;
            rows.push(row);
        }
        let favorite_provider = FavoriteProvider::for_api(api);
        let mut visited = std::collections::HashSet::new();
        let visible = |path: &str| {
            !path.is_empty() && palette.permitted(path, api)
                && (self.pane().show_hidden_files || !path.split('/').any(|part| part.starts_with('.')))
                && matches!(&self.pane().roots, Load::Loaded(roots) if roots.iter().any(|root|
                    path == root.name || path.strip_prefix(&root.name).is_some_and(|rest| rest.starts_with('/'))))
        };
        for favorite in &self.favorites.entries {
            if Some(&favorite.provider) != favorite_provider.as_ref() || !visible(&favorite.path) { continue; }
            visited.insert(favorite.path.as_str());
            let mut row = Row::new(&favorite.name, "Saved views", "star", Target::Folder(api.clone(), favorite.path.clone()));
            row.detail = format!("Favorite · {}", api.display_path(&favorite.path));
            rows.push(row);
        }
        for (path, mode) in self.folder_views.saved(api, &self.preferences) {
            if !visible(path) || !visited.insert(path) { continue; }
            let (view, glyph) = match mode {
                Some(ViewMode::Grid) => ("Grid", "layout-grid"),
                Some(ViewMode::List) => ("List", "list"),
                None => ("Saved sort", "list"),
            };
            let display = api.display_path(path);
            let mut row = Row::new(display.rsplit('/').next().unwrap_or(path), "Saved views", glyph, Target::Folder(api.clone(), path.to_string()));
            row.detail = format!("{view} · {display}");
            rows.push(row);
        }
    }

    pub(super) fn rebuild_palette(&mut self, cx: &mut Context<Self>) {
        let Some(palette) = &self.command_palette else { return };
        let (scope, query) = (palette.scope, palette.query.as_str());
        let mut rows = Vec::new();
        if !matches!(scope, Scope::Actions | Scope::Places) {
            let api = &self.pane().api;
            for item in palette.results.iter().take(super::lookup::LIMIT) {
                if !palette.permitted(&item.path, api) { continue; }
                let mut row = Row::new(&item.name, "Files", file_icon(&item.name, item.is_dir), Target::File(item.clone()));
                if let Some((parent, _)) = item.path.rsplit_once('/') {
                    row.detail = self.palette_path(parent);
                    if let Some(twin) = api.twin(&item.path) {
                        row.detail = format!("{} · {}", twin.hint(item), row.detail);
                    }
                }
                rows.push(row);
            }
        }
        let commands = self.palette_commands(palette);
        let show_selection = !palette.selected.is_empty() || !query.is_empty() || scope == Scope::Actions;
        let mut selection = Vec::new();
        let mut actions = Vec::new();
        let mut unavailable = Vec::new();
        let mut places = Vec::new();
        for row in commands {
            if row.group == "Places" {
                if matches!(scope, Scope::All | Scope::Places) { places.push(row); }
                continue;
            }
            if !matches!(scope, Scope::All | Scope::Actions) || (row.group == "Selection" && !show_selection) { continue; }
            if row.reason.is_some() { unavailable.push(row); }
            else if row.group == "Selection" { selection.push(row); }
            else { actions.push(row); }
        }
        if matches!(scope, Scope::All | Scope::Places) {
            self.palette_places(palette, &mut rows, places);
        }
        if query.is_empty() && palette.selected.is_empty() {
            unavailable.sort_by_key(|row| row.group == "Selection");
        }
        let mut first = Vec::new();
        let mut rest = Vec::new();
        for row in selection.into_iter().chain(rows).chain(actions).chain(unavailable) {
            if !row.matches(query) { continue; }
            if !query.is_empty() && (row.label.to_lowercase().starts_with(query) || matches!(row.target, Target::File(_))
                || matches!(&row.target, Target::Command(command) if command.keywords().split_whitespace().any(|keyword| keyword == query))) {
                first.push(row);
            } else {
                rest.push(row);
            }
        }
        first.extend(rest);
        // Retry lives in the alert, but remains reachable with the result navigation keys.
        if palette.error.is_some() {
            first.push(Row::new("Retry", "Connection", "refresh-cw", Target::Retry));
        }
        let palette = self.command_palette.as_mut().unwrap();
        if let Some(previous) = palette.rows.get(palette.cursor).filter(|_| palette.moved) {
            palette.cursor = first.iter().position(|r| r.group == previous.group && r.label == previous.label && r.detail == previous.detail).unwrap_or(0);
        }
        palette.rows = first;
        if palette.moved { palette.scroll_to_cursor(); }
        cx.notify();
    }
}

//! Native desktop File shelf: collects items across folders (local or remote server),
//! deduplicates by `(ProviderId, path)`, rechecks at execution, retains failures for retry,
//! and clears a server's entries immediately when that server's paired identity is revoked or disconnected.

use std::collections::HashSet;

use crate::api::{Api, FileInfo, ProviderId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShelfItem {
    pub provider: ProviderId,
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub source_folder: String,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfTransferMode {
    Copy,
    Move,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShelfExecutionSummary {
    pub succeeded: usize,
    pub failed: usize,
    pub errors: Vec<String>,
}

#[derive(Default)]
pub struct Shelf {
    items: Vec<ShelfItem>,
}

fn parent_folder(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent.to_string(),
        None => path.to_string(),
    }
}

fn is_descendant_or_self(source: &str, dest_folder: &str) -> bool {
    let s = source.trim_matches('/');
    let d = dest_folder.trim_matches('/');
    d == s || d.starts_with(&format!("{s}/"))
}

impl Shelf {
    pub fn items(&self) -> &[ShelfItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds items to the shelf, deduplicating by `(provider, path)`.
    /// Returns how many new items were added.
    pub fn add(&mut self, provider: ProviderId, files: &[FileInfo]) -> usize {
        let mut seen: HashSet<(ProviderId, String)> = self
            .items
            .iter()
            .map(|item| (item.provider.clone(), item.path.clone()))
            .collect();
        let mut added = 0;
        for file in files {
            let key = (provider.clone(), file.path.clone());
            if !seen.insert(key) {
                continue;
            }
            self.items.push(ShelfItem {
                provider: provider.clone(),
                path: file.path.clone(),
                name: file.name.clone(),
                is_dir: file.is_dir,
                size: file.size,
                source_folder: parent_folder(&file.path),
                error: None,
            });
            added += 1;
        }
        added
    }

    pub fn remove(&mut self, provider: &ProviderId, path: &str) {
        self.items
            .retain(|item| !(&item.provider == provider && item.path == path));
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Removes only items belonging to `provider` (for example after a remote server
    /// revokes this paired client or switches credentials). Local OS and cloud items stay intact.
    pub fn clear_provider(&mut self, provider: &ProviderId) {
        self.items.retain(|item| &item.provider != provider);
    }

    /// Executes copy or move for shelved items on `dest_api` into `dest_folder`.
    /// Rechecks each item via `dest_api.stat`, explains unsupported combinations, removes
    /// succeeded items, and retains failures with their reason for retry.
    pub fn execute_on_provider(
        &mut self,
        dest_api: &Api,
        mode: ShelfTransferMode,
        dest_folder: &str,
    ) -> ShelfExecutionSummary {
        let dest_provider = dest_api.identity();
        let mut summary = ShelfExecutionSummary::default();
        let mut retained = Vec::with_capacity(self.items.len());

        for mut item in std::mem::take(&mut self.items) {
            if item.provider != dest_provider {
                let reason = format!(
                    "“{}” belongs to another location; copy or move it within its own server or use cross-provider transfer.",
                    item.name
                );
                item.error = Some(reason.clone());
                summary.failed += 1;
                summary.errors.push(reason);
                retained.push(item);
                continue;
            }
            if dest_folder.is_empty() {
                let reason = "Open a destination folder before running shelf transfer.".to_string();
                item.error = Some(reason.clone());
                summary.failed += 1;
                summary.errors.push(reason);
                retained.push(item);
                continue;
            }
            if item.is_dir && is_descendant_or_self(&item.path, dest_folder) {
                let reason = format!(
                    "Cannot {} “{}” into itself or one of its subfolders.",
                    if mode == ShelfTransferMode::Move { "move" } else { "copy" },
                    item.name
                );
                item.error = Some(reason.clone());
                summary.failed += 1;
                summary.errors.push(reason);
                retained.push(item);
                continue;
            }
            if mode == ShelfTransferMode::Move && item.source_folder == dest_folder {
                let reason = format!("“{}” is already in this folder.", item.name);
                item.error = Some(reason.clone());
                summary.failed += 1;
                summary.errors.push(reason);
                retained.push(item);
                continue;
            }

            // Recheck live existence & access right before execution.
            if let Err(err) = dest_api.stat(&item.path) {
                let reason = format!("{err:#}");
                item.error = Some(reason.clone());
                summary.failed += 1;
                summary.errors.push(reason);
                retained.push(item);
                continue;
            }

            let target_path = format!("{}/{}", dest_folder.trim_end_matches('/'), item.name);
            let result = match mode {
                ShelfTransferMode::Copy => dest_api.copy(&item.path, &target_path),
                ShelfTransferMode::Move => dest_api.rename(&item.path, &target_path).map(|_| ()),
            };
            match result {
                Ok(()) => summary.succeeded += 1,
                Err(err) => {
                    let reason = format!("{err:#}");
                    item.error = Some(reason.clone());
                    summary.failed += 1;
                    summary.errors.push(reason);
                    retained.push(item);
                }
            }
        }

        self.items = retained;
        summary
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Hidden;

    fn sample(name: &str, path: &str, is_dir: bool) -> FileInfo {
        FileInfo {
            name: name.into(),
            path: path.into(),
            size: if is_dir { 0 } else { 42 },
            is_dir,
            hidden: Hidden::No,
            mod_time: None,
        }
    }

    #[test]
    fn deduplicates_by_provider_and_clears_only_revoked_server() {
        let server_a = ProviderId::Server { url: "https://a.example".into() };
        let server_b = ProviderId::Server { url: "https://b.example".into() };
        let mut shelf = Shelf::default();

        assert_eq!(
            shelf.add(
                server_a.clone(),
                &[
                    sample("pic.jpg", "Media/Photos/pic.jpg", false),
                    sample("pic.jpg", "Media/Photos/pic.jpg", false),
                ]
            ),
            1
        );
        assert_eq!(shelf.add(ProviderId::Local, &[sample("local.txt", "Home/local.txt", false)]), 1);
        assert_eq!(shelf.add(server_b.clone(), &[sample("pic.jpg", "Media/Photos/pic.jpg", false)]), 1);
        assert_eq!(shelf.len(), 3);

        // Revoking server A clears ONLY server A's shelf items; local OS and server B stay intact.
        shelf.clear_provider(&server_a);
        assert_eq!(shelf.len(), 2);
        assert!(shelf.items().iter().all(|item| item.provider != server_a));
    }

    #[test]
    fn refuses_moving_folder_into_itself_and_retains_item_for_retry() {
        let root = std::env::temp_dir().join(format!("boxbox-shelf-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Photos/Sub")).unwrap();
        let api = Api::local_with_root(root.clone()).unwrap();
        let mut shelf = Shelf::default();
        shelf.add(ProviderId::Local, &[sample("Photos", "Photos", true)]);

        let res = shelf.execute_on_provider(&api, ShelfTransferMode::Move, "Photos/Sub");
        assert_eq!(res.succeeded, 0);
        assert_eq!(res.failed, 1);
        assert_eq!(shelf.len(), 1);
        assert!(shelf.items()[0].error.as_deref().unwrap_or("").contains("into itself"));

        let _ = std::fs::remove_dir_all(&root);
    }
}

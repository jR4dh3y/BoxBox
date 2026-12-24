//! The item menu's Extract and Extract to… for an archive on this computer,
//! as Nautilus and Thunar offer them. Extract writes beside the archive;
//! Extract to… asks the desktop's folder chooser where. Either runs as a job
//! with progress and Cancel (`local/extract.rs` does the work).

use std::sync::Arc;

use gpui::{Context, PathPromptOptions};

use super::operations::PaneTarget;
use super::Workspace;
use crate::api::{Api, FileInfo};
use crate::components::MenuItem;
use crate::format::Kind;

/// Whether `item` is an archive the menu offers to extract: one `Kind` knows,
/// another format libarchive reads, or a file in a compression it undoes
/// (`.zst`, `.lz`, `.lzma`, `.Z`), which also covers `.tar.zst` and the like.
pub(crate) fn extractable(item: &FileInfo) -> bool {
    if item.is_dir {
        return false;
    }
    let lower = item.name.to_ascii_lowercase();
    Kind::of(&item.name, false) == Kind::Archive
        || [
            ".tar", ".tgz", ".tbz2", ".txz", ".tzst", ".tlz", ".iso", ".cpio", ".cab", ".lha", ".lzh", ".ar", ".xar", ".jar", ".apk", ".cbz", ".cbr", ".zst", ".lz",
            ".lzma", ".z",
        ]
        .iter()
        .any(|suffix| lower.ends_with(suffix) && lower.len() > suffix.len())
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

impl Workspace {
    /// Extract and Extract to… for a single archive, or nothing. `read_only`
    /// covers the archive's folder and a running operation; Extract to… writes
    /// elsewhere, so only the operation holds it back.
    pub(crate) fn extract_entries(&self, target: PaneTarget, items: &[FileInfo], read_only: bool, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let [item] = items else { return Vec::new() };
        if !extractable(item) || !crate::local::extract::available() {
            return Vec::new();
        }
        let Some(api) = self.pane_by_id(target.0).map(|pane| pane.api.clone()) else { return Vec::new() };
        let (here, chosen, api_here) = (item.clone(), item.clone(), api.clone());
        vec![
            MenuItem::action("context-extract", "Extract").icon("package-open").disabled(read_only).on_select(cx.listener(move |this, _, _, cx| {
                this.close_menus();
                let folder = parent(&here.path).to_string();
                this.extract(api_here.clone(), here.clone(), folder, cx);
            })),
            MenuItem::action("context-extract-to", "Extract to…").icon("folder-output").disabled(self.operation_status.is_busy()).on_select(cx.listener(move |this, _, _, cx| {
                this.close_menus();
                this.extract_to(api.clone(), chosen.clone(), cx);
            })),
        ]
    }

    /// Asks where, then extracts there with the provider the archive came
    /// from; a folder BoxBox does not show is refused.
    fn extract_to(&mut self, api: Arc<Api>, item: FileInfo, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Extract Here".into()) });
        cx.spawn(async move |this, cx| {
            let chosen = paths.await;
            this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else { return };
                    match api.virtual_path(&path) {
                        Some(folder) => this.extract(api, item, folder, cx),
                        None => this.report(Err(format!("BoxBox cannot write to {}", path.display())), cx),
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => this.report(Err(format!("Could not choose a folder: {error:#}")), cx),
                Err(error) => this.report(Err(format!("The folder chooser failed: {error}")), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Extracts `item` into `folder` as a job, unless another operation runs,
    /// which may have started while the folder chooser was open.
    pub(crate) fn extract(&mut self, api: Arc<Api>, item: FileInfo, folder: String, cx: &mut Context<Self>) {
        if self.operation_status.is_busy() {
            self.notify(crate::components::ToastKind::Error, format!("Could not extract {}: another operation is running", item.name), cx);
            return;
        }
        let generation = self.begin_operation(format!("Extracting {}…", item.name));
        let label = self.folder_label(&api, &folder);
        let (job, progress) = self.start_job(item.name.clone(), label, false, cx);
        let worker: Arc<Api> = api.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { progress.scope(|| worker.extract(&item.path, &folder)) }).await;
            this.update(cx, |this, cx| {
                this.refresh_provider(api, cx);
                this.finish_transfer(job, generation, result.map(|_| ()), cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> FileInfo {
        FileInfo { name: name.into(), path: format!("home/{name}"), size: 1, is_dir: false, hidden: crate::api::Hidden::No, mod_time: None }
    }

    #[test]
    fn archives_are_known_by_their_names() {
        for name in ["a.zip", "b.tar.gz", "c.7z", "d.RAR", "e.tgz", "f.iso", "g.tar", "h.log.gz", "src.tar.zst", "dump.sql.zst", "i.lz", "j.lzma", "k.Z"] {
            assert!(extractable(&file(name)), "{name}");
        }
        for name in ["notes.txt", "photo.jpg", "zip", ".z", "a.7z.txt"] {
            assert!(!extractable(&file(name)), "{name}");
        }
    }
}

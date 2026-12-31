//! Smart folders and collections, wherever they are kept: this computer's
//! in `library.json`, a paired server's through its API. The Library page
//! lists them as cards; their own pages list their items. Saving and every
//! request run off the UI thread.

use std::sync::Arc;

use gpui::Context;

use super::Workspace;
use crate::api::Api;
use crate::catalog::store::Library;
use crate::catalog::{Collection, Query};

/// This computer's library as it was read, or not yet read.
#[derive(Default)]
pub(crate) enum LocalLibrary {
    #[default]
    Reading,
    Read(Library),
    Failed(String),
}

impl LocalLibrary {
    pub fn get(&self) -> Option<&Library> {
        match self {
            Self::Reading | Self::Failed(_) => None,
            Self::Read(library) => Some(library),
        }
    }
}

/// What a saved item is, on whichever provider holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Saved {
    SmartFolder { id: String, name: String },
    Collection { id: String, name: String },
}

impl Saved {
    pub fn id(&self) -> &str {
        match self {
            Self::SmartFolder { id, .. } | Self::Collection { id, .. } => id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::SmartFolder { name, .. } | Self::Collection { name, .. } => name,
        }
    }

    pub fn is_smart_folder(&self) -> bool {
        matches!(self, Self::SmartFolder { .. })
    }
}

impl Workspace {
    /// Reads this computer's library once, at launch.
    pub(crate) fn load_library(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let library = cx.background_executor().spawn(async { Library::load() }).await;
            this.update(cx, |this, cx| {
                this.library = match library {
                    Ok(library) => LocalLibrary::Read(library),
                    Err(error) => LocalLibrary::Failed(format!("Could not load the library: {error}")),
                };
                this.library_changed(&this.home.api.clone(), cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Changes this computer's library and saves it.
    pub(crate) fn change_library<T>(&mut self, change: impl FnOnce(&mut Library) -> T, cx: &mut Context<Self>) -> Option<T> {
        let LocalLibrary::Read(library) = &mut self.library else {
            let message = match &self.library {
                LocalLibrary::Failed(error) => error.clone(),
                _ => "The library is still loading.".into(),
            };
            self.report(Err(message), cx);
            return None;
        };
        let result = change(library);
        let bytes = library.encode();
        self.persist(&crate::persist::LIBRARY, bytes, cx, |this, result, cx| {
            if let Err(error) = result {
                this.report(Err(format!("Could not save the library: {error}")), cx);
            }
        });
        cx.notify();
        Some(result)
    }

    /// Follows renames BoxBox made on this computer: collections keep
    /// their files. Each move is (old path, new path).
    pub(crate) fn follow_moves(&mut self, moves: &[(String, String)], cx: &mut Context<Self>) {
        let Some(library) = self.library.get() else { return };
        if library.collections.is_empty() {
            return;
        }
        self.change_library(|library| library.follow_moves(moves), cx);
    }

    /// Saves a smart folder for `query` on `api`, then opens it.
    pub(crate) fn save_smart_folder(&mut self, api: Arc<Api>, name: String, query: Query, cx: &mut Context<Self>) {
        if api.is_local() {
            if let Some(folder) = self.change_library(|library| library.add_smart_folder(name, query), cx) {
                self.notify(crate::components::ToastKind::Success, format!("Saved {}", folder.name), cx);
                self.library_changed(&api, cx);
            }
            return;
        }
        cx.spawn(async move |this, cx| {
            let saving = api.clone();
            let result = cx
                .background_executor()
                .spawn(async move { saving.create_smart_folder(&name, &query) })
                .await;
            this.update(cx, |this, cx| match result {
                Ok(folder) => {
                    this.notify(crate::components::ToastKind::Success, format!("Saved {}", folder.name), cx);
                    this.library_changed(&api, cx);
                }
                Err(error) => this.report(Err(format!("Could not save the smart folder: {error:#}")), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Adds `paths` of `api` to a collection, a new one when `to` is `None`.
    pub(crate) fn add_to_collection(
        &mut self,
        api: Arc<Api>,
        to: Option<Collection>,
        new_name: Option<String>,
        paths: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let count = paths.len();
        let noun = if count == 1 { "item" } else { "items" };
        if api.is_local() {
            let name = match (&to, new_name) {
                (Some(collection), _) => {
                    let id = collection.id.clone();
                    if self
                        .change_library(|library| library.add_to_collection(&id, paths), cx)
                        .flatten()
                        .is_none()
                    {
                        return;
                    }
                    collection.name.clone()
                }
                (None, Some(name)) => {
                    if self
                        .change_library(|library| library.add_collection(name.clone(), paths), cx)
                        .is_none()
                    {
                        return;
                    }
                    name
                }
                (None, None) => return,
            };
            self.notify(crate::components::ToastKind::Success, format!("Added {count} {noun} to {name}"), cx);
            self.library_changed(&api, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let adding = api.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    match (to, new_name) {
                        (Some(collection), _) => adding.add_to_collection(&collection.id, &paths).map(|()| collection.name),
                        (None, Some(name)) => adding.create_collection(&name, &paths).map(|collection| collection.name),
                        (None, None) => Ok(String::new()),
                    }
                })
                .await;
            this.update(cx, |this, cx| match result {
                Ok(name) => {
                    this.notify(crate::components::ToastKind::Success, format!("Added {count} {noun} to {name}"), cx);
                    this.library_changed(&api, cx);
                }
                Err(error) => this.report(Err(format!("Could not add to the collection: {error:#}")), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Renames or deletes a saved item, then shows the change.
    pub(crate) fn change_saved(&mut self, api: Arc<Api>, saved: Saved, rename: Option<String>, cx: &mut Context<Self>) {
        let id = saved.id().to_string();
        if api.is_local() {
            let changed = match rename.clone() {
                Some(name) => self.change_library(|library| library.rename(&id, name), cx),
                None => self.change_library(|library| library.delete(&id), cx),
            };
            if changed == Some(true) {
                self.saved_changed(&api, &saved, rename, cx);
            }
            return;
        }
        let smart = saved.is_smart_folder();
        cx.spawn(async move |this, cx| {
            let (changing, name) = (api.clone(), rename.clone());
            let result = cx
                .background_executor()
                .spawn(async move {
                    match name {
                        Some(name) => changing.rename_saved(smart, &id, &name),
                        None => changing.delete_saved(smart, &id),
                    }
                })
                .await;
            this.update(cx, |this, cx| match result {
                Ok(()) => this.saved_changed(&api, &saved, rename, cx),
                Err(error) => this.report(Err(format!("Could not change {}: {error:#}", saved.name())), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Takes `paths` out of a collection.
    pub(crate) fn remove_from_collection(&mut self, api: Arc<Api>, id: String, paths: Vec<String>, cx: &mut Context<Self>) {
        if api.is_local() {
            self.change_library(|library| library.remove_from_collection(&id, &paths), cx);
            self.library_changed(&api, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let removing = api.clone();
            let result = cx
                .background_executor()
                .spawn(async move { removing.remove_from_collection(&id, &paths) })
                .await;
            this.update(cx, |this, cx| match result {
                Ok(()) => this.library_changed(&api, cx),
                Err(error) => this.report(Err(format!("Could not remove from the collection: {error:#}")), cx),
            })
            .ok();
        })
        .detach();
    }
}

use super::operations::{DialogKind, OperationDialog, PaneTarget};
use gpui::Window;

pub(crate) enum LibraryAction {
    Smart(Arc<Api>, Query),
    NewSmart(Arc<Api>, gpui::Entity<crate::components::TextField>),
    Collect(Arc<Api>, Vec<String>, Vec<Collection>),
    Rename(Arc<Api>, Saved),
}

impl LibraryAction {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Smart(..) => "Save smart folder",
            Self::NewSmart(..) => "New smart folder",
            Self::Collect(_, paths, _) if paths.is_empty() => "New collection",
            Self::Collect(..) => "Add to collection",
            Self::Rename(..) => "Rename",
        }
    }

    pub fn initial(&self) -> String {
        match self {
            Self::Rename(_, saved) => saved.name().to_owned(),
            Self::Smart(_, query) => query.text.clone(),
            Self::NewSmart(..) | Self::Collect(..) => String::new(),
        }
    }
}

impl Workspace {
    pub(crate) fn library_dialog(&mut self, target: PaneTarget, action: LibraryAction, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog(
            OperationDialog {
                target_id: target.0,
                kind: DialogKind::Library(action),
            },
            window,
            cx,
        );
    }

    pub(crate) fn choose_collection(&mut self, target: PaneTarget, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(api) = self.pane_by_id(target.0).map(|pane| pane.api.clone()) else {
            return;
        };
        let mut choices = Vec::new();
        if !paths.is_empty() {
            if api.is_local() {
                if let Some(library) = self.library.get() {
                    choices.extend(library.collections.iter().map(|item| item.summary()));
                }
            } else {
                let reading = api.clone();
                let reading_api = api.clone();
                cx.spawn(async move |this, cx| {
                    let result = cx.background_executor().spawn(async move { reading.collections() }).await;
                    this.update(cx, |this, cx| {
                        let Some(OperationDialog {
                            kind: DialogKind::Library(LibraryAction::Collect(api, _, choices)),
                            ..
                        }) = &mut this.operation_dialog
                        else {
                            return;
                        };
                        if !Arc::ptr_eq(api, &reading_api) {
                            return;
                        }
                        match result {
                            Ok(items) => *choices = items,
                            Err(error) => this.dialog_error = Some(error.to_string()),
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
        self.library_dialog(target, LibraryAction::Collect(api, paths, choices), window, cx);
    }

    pub(crate) fn submit_library(&mut self, action: &LibraryAction, name: String, cx: &mut Context<Self>) {
        match action {
            LibraryAction::NewSmart(api, words) => {
                let query = Query {
                    text: words.read(cx).text().trim().to_owned(),
                    ..Default::default()
                };
                self.save_smart_folder(api.clone(), name, query, cx)
            }
            LibraryAction::Smart(api, query) => self.save_smart_folder(api.clone(), name, query.clone(), cx),
            LibraryAction::Rename(api, saved) => self.change_saved(api.clone(), saved.clone(), Some(name), cx),
            LibraryAction::Collect(api, paths, _) => self.add_to_collection(api.clone(), None, Some(name), paths.clone(), cx),
        }
    }
}

//! `FileContextMenu.svelte` (items from `utils/fileContextMenu.ts`).

use gpui::{anchored, div, prelude::*, px, AnyElement, Context, MouseButton, Window};

use super::{icon, TextScale};
use crate::components::{Button, ButtonSize, ButtonVariant, ContextMenu, MenuItem, Tooltip};
use crate::theme::{c, BORDER_PRIMARY, BORDER_SECONDARY, DANGER, SURFACE_ELEVATED, SURFACE_PRIMARY, SURFACE_SECONDARY, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::workspace::Workspace;

type Action = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

impl Workspace {
    fn menu_item(&self, id: &'static str, label: &'static str, icon: &'static str, action: Action, cx: &mut Context<Self>) -> MenuItem {
        MenuItem::action(id, label).icon(icon).on_select(cx.listener(move |this, _, window, cx| {
            // Actions read the menu's selection, so it closes afterwards.
            action(this, window, cx);
            this.context_menu = None;
            cx.notify();
        }))
    }

    /// Keeps which submenu the pointer opened, for the next frame.
    pub(crate) fn submenu_listener(&self, cx: &mut Context<Self>) -> impl Fn(Option<gpui::SharedString>, &mut Window, &mut gpui::App) + 'static {
        let workspace = cx.entity().downgrade();
        move |id, _, cx| {
            workspace
                .update(cx, |this, cx| {
                    if this.open_submenu != id {
                        this.open_submenu = id;
                        cx.notify();
                    }
                })
                .ok();
        }
    }

    pub(crate) fn render_context_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(menu) = &self.context_menu else { return div().into_any_element() };
        let Some(pane) = self.pane_by_id(menu.target_id) else { return div().into_any_element() };
        let local = pane.api.is_local();
        let can = pane.api.capabilities();
        let read_only = self.read_only(crate::workspace::operations::PaneTarget(pane.id)) || self.operation_status.is_busy();
        let no_copies = !self.takes_copies(crate::workspace::operations::PaneTarget(pane.id)) || self.operation_status.is_busy();
        let can_create = !pane.path.is_empty();
        let can_paste = self.file_clipboard.is_some();
        let items = &menu.items;
        let items_empty = items.is_empty();
        let single = items.len() == 1;
        let single_folder = single && items[0].is_dir;
        let single_file = single && !items[0].is_dir;
        #[cfg(target_os = "linux")]
        if menu.extras.pending() {
            return div().into_any_element();
        }
        #[cfg(windows)]
        if menu.windows.pending() {
            return div().into_any_element();
        }

        // Opening comes first, as in Thunar and Nautilus.
        let mut entries = Vec::new();
        if !items_empty {
            if single_folder {
                entries.push(self.menu_item("context-open", "Open", "folder-open", |this, _, cx| {
                    if let Some((target, mut items)) = this.context_selection() {
                        this.activate_item(target, items.remove(0), cx);
                    }
                }, cx));
            }
            if single_file && can.download {
                entries.push(self.menu_item("context-quick-look", "Quick Look", "eye", |this, window, cx| this.context_quick_look(window, cx), cx).shortcut("Space"));
            }
            // A provider's item also opens on its website.
            if single && pane.api.web_link(&items[0].path).is_some() {
                entries.push(self.menu_item("context-open-web", "Open in Google Drive", "external-link", |this, _, cx| {
                    if let Some((target, items)) = this.context_selection() {
                        if let (Some(api), [item]) = (this.pane_by_id(target.0).map(|pane| pane.api.clone()), items.as_slice()) {
                            this.open_on_web(&api, item, cx);
                        }
                    }
                }, cx));
            }
            #[cfg(target_os = "linux")]
            if single_file && local {
                entries.extend(self.open_with_entries(&menu.extras, cx));
                entries.extend(self.extract_entries(crate::workspace::operations::PaneTarget(pane.id), items, read_only, cx));
            }
            // The Shell's own `openas` row is left out of its commands for this one.
            #[cfg(windows)]
            if single_file && local {
                entries.push(self.menu_item("context-open-with", "Open With…", "app-window", |this, window, cx| this.context_open_with(window, cx), cx));
                entries.extend(self.extract_entries(crate::workspace::operations::PaneTarget(pane.id), items, read_only, cx));
            }
            let folders = items.iter().filter(|item| item.is_dir).count();
            if folders > 0 {
                entries.push(self.menu_item(
                    "context-new-tab",
                    if folders == 1 { "Open in New Tab" } else { "Open in New Tabs" },
                    "plus",
                    |this, _, cx| {
                        if let Some((target, items)) = this.context_selection() {
                            this.open_folders_in_tabs(target, items, cx);
                        }
                    },
                    cx,
                ));
            }
        }
        // Here, or in the open folder for empty space when it is on this computer.
        let terminal = local && (single_folder || (items_empty && pane.real_path.is_some()));
        if terminal {
            entries.push(self.menu_item("context-terminal", "Open in Terminal", "square-terminal", |this, _, cx| this.context_open_terminal(cx), cx));
        }
        if !entries.is_empty() {
            entries.push(MenuItem::Separator);
        }
        // A provider that takes nothing offers nothing that changes it.
        if can.writable {
            entries.extend([
                self.menu_item("context-file", "New File", "file-plus", |this, window, cx| this.context_create_file(window, cx), cx)
                    .disabled(read_only || !can_create),
                self.menu_item("context-folder", "New Folder", "folder-plus", |this, window, cx| this.context_create_folder(window, cx), cx)
                    .disabled(read_only || !can_create),
            ]);
            if items_empty {
                entries.extend(self.template_menu(crate::workspace::operations::PaneTarget(pane.id), |this| this.context_menu = None, cx));
            }
            entries.push(MenuItem::Separator);
        }
        let paste = can.takes_copies().then(|| {
            self.menu_item("context-paste", "Paste", "clipboard-paste", |this, window, cx| this.context_paste(window, cx), cx)
                .shortcut("Ctrl+V")
                .disabled(no_copies || !can_paste)
        });
        #[cfg(target_os = "linux")]
        let actions = self.custom_action_entries(&menu.extras, terminal, cx);
        #[cfg(not(target_os = "linux"))]
        let actions: Vec<MenuItem> = Vec::new();
        if items.is_empty() {
            entries.extend(paste);
            if !actions.is_empty() {
                entries.push(MenuItem::Separator);
                entries.extend(actions);
            }
        } else {
            if can.download {
                entries.push(self.menu_item("context-copy", "Copy", "copy", |this, _, cx| this.context_copy(cx), cx).shortcut("Ctrl+C"));
            }
            if can.writable {
                entries.push(
                    self.menu_item("context-cut", "Cut", "scissors", |this, _, cx| this.context_cut(cx), cx).shortcut("Ctrl+X").disabled(read_only),
                );
            }
            if can.download || can.writable {
                entries.push(self.menu_item(
                    "context-add-to-shelf",
                    "Add to shelf",
                    "package",
                    |this, _, cx| this.add_context_selection_to_shelf(cx),
                    cx,
                ));
            }
            entries.extend(paste);
            if can.writable || can.download {
                entries.extend(self.move_to_menu(crate::workspace::operations::PaneTarget(pane.id), items, read_only, cx));
            }
            if single_folder {
                if crate::workspace::favorites::FavoriteProvider::for_api(&pane.api).is_some() {
                    let pinned = self.context_favorite_index().is_some();
                    entries.push(self.menu_item(
                        "context-favorite",
                        if pinned { "Unpin from Favorites" } else { "Pin to Favorites" },
                        if pinned { "pin-off" } else { "pin" },
                        |this, _, cx| this.context_toggle_favorite(cx),
                        cx,
                    ));
                }
                if self.folder_looks_shown() {
                    entries.push(self.menu_item("context-customize", "Customize Folder…", "palette", |this, window, cx| this.context_customize_folder(window, cx), cx));
                }
            }
            if local {
                entries.push(MenuItem::Separator);
                entries.push(
                    self.menu_item("context-compress", "Compress", "archive", |this, _, cx| {
                        if let Some((target, items)) = this.context_selection() {
                            this.compress(target, items, cx);
                        }
                    }, cx)
                    .disabled(read_only),
                );
                entries.extend(self.send_to_menu(crate::workspace::operations::PaneTarget(pane.id), items, cx));
                entries.extend(actions);
            }
            if can.writable {
                entries.push(MenuItem::Separator);
                entries.push(
                    self.menu_item("context-rename", "Rename", "pencil", |this, window, cx| this.context_rename(window, cx), cx)
                        .shortcut("F2")
                        .disabled(read_only || !single),
                );
                if can.hide {
                    let hidden = crate::api::HiddenChange::of(items);
                    let (label, glyph) = match hidden {
                        crate::api::HiddenChange::Hide(_) => ("Hide", "eye-off"),
                        crate::api::HiddenChange::Unhide(_) => ("Unhide", "eye"),
                    };
                    entries.push(
                        self.menu_item("context-hide", label, glyph, |this, _, cx| this.context_change_hidden(cx), cx)
                            // Unhide is greyed out for a dot name, which only a rename shows again.
                            .disabled(read_only || hidden.paths().is_empty()),
                    );
                }
                entries.push(
                    self.menu_item(
                        "context-delete",
                        if can.trash { "Move to Trash" } else { "Delete" },
                        "trash-2",
                        |this, window, cx| this.context_delete(window, cx),
                        cx,
                    )
                    .shortcut("Del")
                    .disabled(read_only),
                );
            }
            if !matches!(entries.last(), None | Some(MenuItem::Separator)) {
                entries.push(MenuItem::Separator);
            }
            // A server sends a file, or a folder as its ZIP archive.
            if pane.api.server_url().is_some() {
                let has_folder = items.iter().any(|item| item.is_dir);
                entries.push(
                    self.menu_item(
                        "context-download",
                        if single_folder { "Download as ZIP" } else { "Download" },
                        "download",
                        |this, _, cx| this.context_download(cx),
                        cx,
                    )
                    .disabled(has_folder && !single_folder),
                );
            }
            if can.shares {
                entries.push(
                    self.menu_item(
                        "context-share",
                        if single_file { "Share file…" } else { "Share folder…" },
                        "share-2",
                        |this, window, cx| this.context_share(window, cx),
                        cx,
                    )
                    .disabled(!single),
                );
            }
            entries.push(self.menu_item("context-properties", "Properties", "info", |this, _, cx| this.context_properties(cx), cx).shortcut("Alt+Enter"));
        }
        // The Shell's commands come first; a Shell submenu replaces BoxBox's rows while open.
        #[cfg(windows)]
        let entries = {
            let mut windows = self.windows_context_entries(&menu.windows, cx);
            if windows.is_empty() {
                entries
            } else {
                if menu.windows.depth() == 0 {
                    windows.push(MenuItem::Separator);
                    windows.extend(entries);
                }
                windows
            }
        };
        let panel = ContextMenu::new(entries).on_submenu(self.submenu_listener(cx));
        div()
            .id("context-dismiss")
            .occlude()
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.context_menu = None;
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| {
                this.context_menu = None;
                cx.notify();
            }))
            .child(
                anchored().position(menu.position).snap_to_window_with_margin(crate::components::MENU_MARGIN).child(
                    div()
                        .id("file-context-menu")
                        .debug_selector(|| "file-context-menu".into())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(panel),
                ),
            )
            .into_any_element()
    }

    pub(crate) fn render_shelf_tray(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.shelf.len();
        let disabled = self.trash_open || self.operation_status.is_busy() || !self.takes_copies(self.active_pane);
        let dest = if self.trash_open { "" } else { &self.pane().path };
        let items = self.shelf.items().iter().enumerate().map(|(idx, item)| {
            let provider = item.provider.clone();
            let path = item.path.clone();
            let glyph = if item.is_dir { "folder" } else { "file" };
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(6.))
                .when(idx > 0, |row| row.border_t_1().border_color(c(BORDER_SECONDARY)))
                .child(icon(glyph, 15., c(TEXT_SECONDARY)))
                .child(
                    div()
                        .id(("shelf-path", idx))
                        .flex_1()
                        .min_w_0()
                        .tooltip(Tooltip::text(path.clone()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_xs_tw()
                                .text_color(c(TEXT_MUTED))
                                .when(item.source_folder != item.path, |row| {
                                    row.child(div().flex_none().max_w(gpui::relative(0.4)).truncate().child(item.source_folder.clone()))
                                        .child("/")
                                })
                                .child(div().flex_1().min_w_0().truncate().text_color(c(TEXT_PRIMARY)).child(item.name.clone())),
                        )
                        .when_some(item.error.clone(), |col, msg| col.child(div().text_xs_tw().text_color(c(DANGER)).child(msg))),
                )
                .when(count > 1, |row| {
                    row.child(
                        div()
                            .id(("shelf-remove", idx))
                            .debug_selector(move || format!("shelf-remove-{idx}"))
                            .cursor_pointer()
                            .p(px(4.))
                            .rounded(px(4.))
                            .tooltip(Tooltip::text("Remove from shelf"))
                            .hover(|style| style.bg(c(SURFACE_ELEVATED)))
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_shelf_item(provider.clone(), path.clone(), cx)))
                            .child(icon("x", 13., c(TEXT_SECONDARY))),
                    )
                })
        });
        div()
            .debug_selector(|| "shelf-tray".into())
            .w_full()
            .max_h(px(340.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(c(BORDER_PRIMARY))
            .bg(c(SURFACE_SECONDARY))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .py(px(6.))
                    .child(div().text_13().text_color(c(TEXT_PRIMARY)).child(format!("Shelf ({count})")))
                    .child(
                        Button::new("shelf-clear").label(if count > 1 { "Clear all" } else { "Clear" })
                            .variant(ButtonVariant::Ghost).size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| this.clear_shelf(cx))),
                    ),
            )
            .child(div().id("shelf-items").min_h_0().mx(px(8.)).rounded(px(8.)).bg(c(SURFACE_PRIMARY)).overflow_y_scroll().children(items))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(8.))
                    .child(
                        div()
                            .id("shelf-target")
                            .debug_selector(|| "shelf-target".into())
                            .flex_1()
                            .min_w_0()
                            .text_xs_tw()
                            .text_color(c(TEXT_SECONDARY))
                            .truncate()
                            .when(!dest.is_empty(), |el| el.tooltip(Tooltip::text(dest.to_owned())))
                            .child(if dest.is_empty() { "Open a folder".to_string() } else { format!("To {}", dest.rsplit('/').next().unwrap_or(dest)) }),
                    )
                    .child(Button::new("shelf-copy-to").label("Copy").icon("copy").size(ButtonSize::Sm).variant(ButtonVariant::Secondary)
                        .disabled(disabled)
                        .on_click(cx.listener(|this, _, _, cx| this.execute_shelf(crate::shelf::ShelfTransferMode::Copy, cx))))
                    .child(Button::new("shelf-move-to").label("Move").icon("folder-input").size(ButtonSize::Sm)
                        .disabled(disabled || self.read_only(self.active_pane))
                        .on_click(cx.listener(|this, _, _, cx| this.execute_shelf(crate::shelf::ShelfTransferMode::Move, cx)))),
            )
            .into_any_element()
    }
}

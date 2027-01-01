//! Switching commands keeps the draft until the user chooses a different action.

use gpui::{Context, Focusable, KeyDownEvent, Window};

use super::operations::{DialogKind, OperationDialog, PaneTarget};
use super::Workspace;
use crate::components::InputEvent;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameCommand {
    Folder,
    File,
    Rename,
}

impl NameCommand {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Folder => "New folder",
            Self::File => "New file",
            Self::Rename => "Rename",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::Folder => "folder-plus",
            Self::File => "file-plus",
            Self::Rename => "pencil",
        }
    }
}

pub(crate) struct Picker {
    previous: Box<DialogKind>,
    draft: String,
    pub(crate) active: usize,
}

impl Workspace {
    pub(crate) fn name_commands(&self, cx: &Context<Self>) -> Vec<NameCommand> {
        let Some(dialog) = &self.operation_dialog else { return Vec::new() };
        let query = self.dialog_field.read(cx).text().trim().to_lowercase();
        let single = self.pane_by_id(dialog.target_id).is_some_and(|pane| pane.selected.len() == 1);
        [NameCommand::Folder, NameCommand::File, NameCommand::Rename]
            .into_iter()
            .filter(|cmd| (*cmd != NameCommand::Rename || single) && cmd.label().to_lowercase().contains(&query))
            .collect()
    }

    pub(crate) fn toggle_name_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut dialog) = self.operation_dialog.take() else { return };
        let text = match dialog.kind {
            DialogKind::Picker(picker) => {
                dialog.kind = *picker.previous;
                picker.draft
            }
            previous => {
                let draft = self.dialog_field.read(cx).text().to_owned();
                dialog.kind = DialogKind::Picker(Picker { previous: Box::new(previous), draft, active: 0 });
                String::new()
            }
        };
        self.operation_dialog = Some(dialog);
        let end = text.len();
        self.dialog_field.update(cx, |field, cx| field.set_text(text, 0..end, cx));
        self.dialog_field.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(crate) fn choose_name_command(&mut self, command: NameCommand, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.operation_dialog else { return };
        let target_id = dialog.target_id;
        let DialogKind::Picker(picker) = &dialog.kind else { return };
        if picker.previous.name_command() == Some(command) {
            self.toggle_name_commands(window, cx);
            return;
        }
        if !self.ensure_writable(PaneTarget(target_id), cx) {
            return;
        }
        let Some(pane) = self.pane_by_id(target_id) else { return };
        let kind = match command {
            NameCommand::Rename => {
                let mut items = pane.selected_items();
                if items.len() != 1 {
                    return;
                }
                DialogKind::Rename(Box::new(items.remove(0)))
            }
            _ => DialogKind::New { folder: command == NameCommand::Folder, parent: pane.path.clone() },
        };
        self.open_dialog(OperationDialog { target_id, kind }, window, cx);
    }

    pub(crate) fn name_command_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let Some(dialog) = &self.operation_dialog else { return };
        if key.key == "k" && key.modifiers.control && (dialog.kind.name_command().is_some() || matches!(dialog.kind, DialogKind::Picker(_))) {
            self.toggle_name_commands(window, cx);
            cx.stop_propagation();
        } else if matches!(dialog.kind, DialogKind::Picker(_)) && matches!(key.key.as_str(), "up" | "down") {
            let n = self.name_commands(cx).len();
            if n > 0 {
                if let Some(OperationDialog { kind: DialogKind::Picker(picker), .. }) = &mut self.operation_dialog {
                    picker.active = (picker.active + if key.key == "up" { n - 1 } else { 1 }) % n;
                    cx.notify();
                }
            }
            cx.stop_propagation();
        }
    }

    pub(super) fn picker_input(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(OperationDialog { kind: DialogKind::Picker(picker), .. }) = &mut self.operation_dialog else { return false };
        let active = picker.active;
        match event {
            InputEvent::Cancel => self.toggle_name_commands(window, cx),
            InputEvent::Changed => {
                picker.active = 0;
                cx.notify();
            }
            InputEvent::Submit => {
                if let Some(&command) = self.name_commands(cx).get(active) {
                    self.choose_name_command(command, window, cx);
                }
            }
        }
        true
    }
}

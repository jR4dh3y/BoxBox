//! Text in Quick Look: GPUI Kit's code editor, read-only, as plain text. It
//! numbers the lines, finds (Ctrl+F), selects and copies, and wraps on
//! demand. Colours are left to the file's own editor, a key away. Quick Look keeps the keyboard until the text
//! is clicked or searched, so the arrow keys still step through the folder;
//! Escape hands the keyboard back.

use gpui::{div, prelude::*, px, App, AnyElement, Context, Entity, Focusable as _, Hsla, SharedString, Window};
use gpui_component::input::{Editor, EditorState, Search};

use super::text::Text;
use super::view::{kept, placed};
use super::{Content, QuickLook, TEXT_SIZE};
use crate::theme::*;

/// The sheet is no wider than this, so lines stay readable in a wide window.
const SHEET_MAX: f32 = 1040.;

pub(crate) struct TextView {
    /// The file's text until the editor holds it; the editor needs a window.
    pending: Option<String>,
    editor: Option<Entity<EditorState>>,
    pub(super) line_count: usize,
    /// Whether the file goes on past what is shown.
    pub(super) truncated: bool,
    pub(super) size: f32,
    pub(super) wrap: bool,
    /// The lines, for the workspace's tests.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) lines: Vec<SharedString>,
}

impl TextView {
    pub(super) fn new(text: Text) -> Self {
        Self {
            pending: Some(text.lines.iter().map(|line| line.as_ref()).collect::<Vec<&str>>().join("\n")),
            editor: None,
            line_count: text.lines.len(),
            truncated: text.truncated,
            size: TEXT_SIZE,
            wrap: false,
            #[cfg(all(test, target_os = "linux"))]
            lines: text.lines,
        }
    }

    /// Makes the editor once there is a window to make it in.
    pub(super) fn follow(&mut self, window: &mut Window, cx: &mut App) {
        let Some(text) = self.pending.take() else { return };
        ensure_installed(cx);
        self.editor = Some(cx.new(|cx| EditorState::new(window, cx).soft_wrap(false).default_value(text)));
    }

}

struct ReaderFonts {
    sans: SharedString,
    mono: SharedString,
}

impl gpui::Global for ReaderFonts {}

/// Installs GPUI Kit on first text preview instead of at app launch, then
/// reapplies Quick Look's keys so Escape still leaves the editor.
fn ensure_installed(cx: &mut App) {
    if cx.has_global::<gpui_component::Theme>() {
        return;
    }
    install(cx);
    if let Some(fonts) = cx.try_global::<ReaderFonts>() {
        let (sans, mono) = (fonts.sans.clone(), fonts.mono.clone());
        apply_fonts(sans, mono, cx);
    }
    super::bind_keys(cx);
}

/// GPUI Kit with its look made BoxBox's: its dark theme with this app's
/// surfaces and text colours, so the editor sits in Quick Look like the rest.
fn install(cx: &mut App) {
    gpui_component::init(cx);
    gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
    let color = |hex: u32| Hsla::from(c(hex));
    let theme = gpui_component::Theme::global_mut(cx);
    theme.mono_font_size = px(TEXT_SIZE);
    theme.colors.background = color(SURFACE_PRIMARY);
    theme.colors.foreground = color(TEXT_PRIMARY);
    theme.colors.muted_foreground = color(TEXT_MUTED);
    theme.colors.border = color(BORDER_SECONDARY);
    theme.colors.selection = color(SELECTION);
    let mut highlight = (*theme.highlight_theme).clone();
    highlight.style.editor_background = Some(color(SURFACE_PRIMARY));
    highlight.style.editor_foreground = Some(color(TEXT_PRIMARY));
    highlight.style.editor_line_number = Some(color(TEXT_DISABLED));
    highlight.style.editor_active_line_number = Some(color(TEXT_SECONDARY));
    theme.highlight_theme = std::sync::Arc::new(highlight);
}

fn apply_fonts(sans: SharedString, mono: SharedString, cx: &mut App) {
    let theme = gpui_component::Theme::global_mut(cx);
    theme.font_family = sans;
    theme.mono_font_family = mono;
}

/// The fonts the desktop resolves, kept for the editor once Quick Look installs it.
pub(crate) fn use_fonts(sans: SharedString, mono: SharedString, cx: &mut App) {
    cx.set_global(ReaderFonts { sans: sans.clone(), mono: mono.clone() });
    if cx.has_global::<gpui_component::Theme>() {
        apply_fonts(sans, mono, cx);
    }
}

impl QuickLook {
    fn text_view(&mut self) -> Option<&mut TextView> {
        match &mut self.content {
            Content::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Whether the text or its Find has the keyboard: something inside Quick
    /// Look does, other than Quick Look itself.
    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        matches!(&self.content, Content::Text(_)) && self.focus.contains_focused(window, cx) && !self.focus.is_focused(window)
    }

    /// Whether lines wrap and the text has the keyboard, for the workspace's tests.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn reading(&self, window: &Window, cx: &App) -> Option<(bool, bool)> {
        let Content::Text(text) = &self.content else { return None };
        Some((text.wrap, self.typing(window, cx)))
    }

    /// Ctrl+F or `/`: the editor's own Find, with the keyboard in it.
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activity(cx);
        let Some(editor) = self.text_view().and_then(|text| text.editor.clone()) else { return };
        editor.focus_handle(cx).focus(window, cx);
        window.dispatch_action(Box::new(Search), cx);
    }

    /// Escape in the text hands the keyboard back, so the arrow keys step
    /// through the folder again; returns whether the text had it.
    pub(super) fn leave_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.typing(window, cx) {
            return false;
        }
        self.focus.focus(window, cx);
        cx.notify();
        true
    }

    pub(super) fn toggle_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activity(cx);
        let Some(text) = self.text_view() else { return };
        text.wrap = !text.wrap;
        let (wrap, editor) = (text.wrap, text.editor.clone());
        if let Some(editor) = editor {
            editor.update(cx, |editor, cx| editor.set_soft_wrap(wrap, window, cx));
        }
        cx.notify();
    }

    /// The file as a sheet in the middle of the stage. Its lines run under the
    /// band, which fades while the pointer rests, so the sheet is never empty there.
    pub(super) fn text(&self, text: &TextView, cx: &mut Context<Self>) -> AnyElement {
        let stage = self.stage;
        let width = f32::from(stage.size.width).min(SHEET_MAX);
        let sheet = gpui::Bounds::new(stage.origin + gpui::point(px((f32::from(stage.size.width) - width) / 2.), px(0.)), gpui::size(px(width), stage.size.height));
        let body = match &text.editor {
            Some(editor) => Editor::new(editor).readonly(true).bordered(false).h_full().text_size(px(text.size)).into_any_element(),
            None => div().into_any_element(),
        };
        let panel = kept(placed(sheet))
            .rounded(px(10.))
            .border_1()
            .border_color(c(BORDER_SECONDARY))
            .bg(c(SURFACE_PRIMARY))
            .shadow_2xl()
            .overflow_hidden()
            .pt(px(10.))
            .child(body);
        crate::components::motion::enter_from(("quick-look-body", self.generation as usize), panel, crate::components::motion::MENU, (0., 0.), cx)
    }
}

//! The editable text inside `Input`: a single line with IME, selection,
//! clipboard and mouse support. Adapted from GPUI 0.2's `examples/input.rs`
//! (Apache-2.0) by way of PR #226, and scrolled so the caret stays in view.
//! A field can hold atoms: runs of text it keeps whole and draws as chips,
//! such as the tokens of a rename pattern; the caret steps over an atom and
//! a deletion that touches one takes all of it.

use std::ops::Range;

use gpui::{
    actions, div, fill, point, prelude::*, px, relative, size, App, Bounds, Context,
    CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style,
    TextRun, UTF16Selection, UnderlineStyle, Window,
};
use unicode_segmentation::*;

use crate::theme::*;

const BULLET: char = '•';

pub fn bind_keys(cx: &mut App) {
    let context = Some("TextField");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("ctrl-a", SelectAll, context),
        KeyBinding::new("ctrl-left", WordLeft, context),
        KeyBinding::new("ctrl-right", WordRight, context),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, context),
        KeyBinding::new("shift-home", SelectHome, context),
        KeyBinding::new("shift-end", SelectEnd, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("ctrl-v", Paste, context),
        KeyBinding::new("ctrl-c", Copy, context),
        KeyBinding::new("ctrl-x", Cut, context),
        KeyBinding::new("enter", Submit, context),
        KeyBinding::new("escape", Cancel, context),
    ]);
}

actions!(
    text_field,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        WordLeft,
        WordRight,
        DeleteWordLeft,
        ShowCharacterPalette,
        Paste,
        Cut,
        Copy,
        Submit,
        Cancel,
    ]
);

pub struct TextField {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    /// Shows bullets instead of the text, for secrets. Copy and cut are off.
    masked: bool,
    /// How far the line is scrolled left to keep the caret visible.
    scroll_x: Pixels,
    /// Runs kept whole, in order and apart.
    atoms: Vec<Atom>,
}

/// A run of the text the field keeps whole, known to its owner by `id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Atom {
    pub range: Range<usize>,
    pub id: u32,
}

/// The field's text as its owner reads it: plain text between atoms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    Atom { id: u32, label: String },
}

/// Emitted on Enter, Escape and every edit.
pub enum InputEvent {
    Submit,
    Cancel,
    Changed,
}

impl EventEmitter<InputEvent> for TextField {}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: SharedString::default(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            scroll_x: px(0.),
            masked: false,
            atoms: Vec::new(),
        }
    }

    /// The text as plain runs and atoms, in order.
    pub fn segments(&self) -> Vec<Segment> {
        let mut segments = Vec::new();
        let mut at = 0;
        for atom in &self.atoms {
            if atom.range.start > at {
                segments.push(Segment::Text(self.content[at..atom.range.start].to_string()));
            }
            segments.push(Segment::Atom { id: atom.id, label: self.content[atom.range.clone()].to_string() });
            at = atom.range.end;
        }
        if at < self.content.len() {
            segments.push(Segment::Text(self.content[at..].to_string()));
        }
        segments
    }

    /// Place the caret before the final extension token.
    pub fn set_segments(&mut self, segments: Vec<Segment>, cx: &mut Context<Self>) {
        let mut content = String::new();
        let mut atoms = Vec::new();
        for segment in segments {
            match segment {
                Segment::Text(text) => content.push_str(&text),
                Segment::Atom { id, label } => {
                    let start = content.len();
                    content.push_str(&label);
                    atoms.push(Atom { range: start..content.len(), id });
                }
            }
        }
        let end = atoms.last().map_or(content.len(), |atom| atom.range.start);
        self.set_text(content, end..end, cx);
        self.atoms = atoms;
    }

    /// Puts an atom at the caret, in place of any selection.
    pub fn insert_atom(&mut self, id: u32, label: &str, cx: &mut Context<Self>) {
        let range = self.widen(self.selected_range.clone());
        self.splice(range.clone(), label);
        self.atoms.push(Atom { range: range.start..range.start + label.len(), id });
        self.atoms.sort_by_key(|atom| atom.range.start);
        let end = range.start + label.len();
        self.selected_range = end..end;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// Writes `label` in place of the atom `id`'s text.
    pub fn relabel_atom(&mut self, id: u32, label: &str, cx: &mut Context<Self>) {
        let Some(range) = self.atoms.iter().find(|atom| atom.id == id).map(|atom| atom.range.clone()) else { return };
        if self.content[range.clone()] == *label {
            return;
        }
        let caret = self.cursor_offset();
        self.splice(range.clone(), label);
        self.atoms.push(Atom { range: range.start..range.start + label.len(), id });
        self.atoms.sort_by_key(|atom| atom.range.start);
        let shifted = if caret >= range.end { caret + label.len() - range.len() } else { caret.min(range.start) };
        self.selected_range = shifted..shifted;
        cx.notify();
    }

    /// The atom under `offset`, strictly inside it.
    fn atom_around(&self, offset: usize) -> Option<&Atom> {
        self.atoms.iter().find(|atom| atom.range.start < offset && offset < atom.range.end)
    }

    /// `range` grown to hold whole every atom it cuts into.
    fn widen(&self, range: Range<usize>) -> Range<usize> {
        let (mut start, mut end) = (range.start, range.end);
        if range.is_empty() {
            let at = self.atom_around(start).map_or(start, |atom| atom.range.end);
            return at..at;
        }
        for atom in &self.atoms {
            if atom.range.start < start && start < atom.range.end {
                start = atom.range.start;
            }
            if atom.range.start < end && end < atom.range.end {
                end = atom.range.end;
            }
        }
        start..end
    }

    /// Replaces `range` with `text`, moving the atoms after it and dropping
    /// those inside it.
    fn splice(&mut self, range: Range<usize>, text: &str) {
        self.content = (self.content[..range.start].to_owned() + text + &self.content[range.end..]).into();
        let removed = range.len();
        self.atoms.retain(|atom| atom.range.end <= range.start || atom.range.start >= range.end);
        for atom in &mut self.atoms {
            if atom.range.start >= range.end {
                atom.range = atom.range.start - removed + text.len()..atom.range.end - removed + text.len();
            }
        }
    }

    /// `offset` moved to the near edge of an atom it falls inside.
    fn snap(&self, offset: usize, forward: bool) -> usize {
        match self.atom_around(offset) {
            Some(atom) if forward => atom.range.end,
            Some(atom) => atom.range.start,
            None => offset,
        }
    }

    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }

    /// A byte offset in the text as one in the drawn line, which differs while masked.
    fn to_display(&self, offset: usize) -> usize {
        if self.masked { self.content[..offset].chars().count() * BULLET.len_utf8() } else { offset }
    }

    fn from_display(&self, index: usize) -> usize {
        if !self.masked {
            return index;
        }
        let chars = index / BULLET.len_utf8();
        self.content.char_indices().nth(chars).map_or(self.content.len(), |(offset, _)| offset)
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Replaces the text and selects `selection` (byte range, clamped).
    pub fn set_text(
        &mut self,
        text: impl Into<SharedString>,
        selection: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        self.reset();
        self.atoms.clear();
        self.content = text.into();
        let end = selection.end.min(self.content.len());
        self.selected_range = selection.start.min(end)..end;
        cx.notify();
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Submit);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Cancel);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx)
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.previous_word(self.cursor_offset()), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.next_word(self.cursor_offset()), cx);
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_word(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;

        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = crate::clipboard::read_text(cx) {
            self.replace_text_in_range(None, &text.replace("\n", " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            crate::clipboard::copy_text(self.content[self.selected_range.clone()].to_string(), cx);
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            crate::clipboard::copy_text(self.content[self.selected_range.clone()].to_string(), cx);
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }

        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let index = self.from_display(line.closest_index_for_x(position.x - bounds.left() + self.scroll_x));
        match self.atom_around(index) {
            Some(atom) if index - atom.range.start < atom.range.end - index => atom.range.start,
            Some(atom) => atom.range.end,
            None => index,
        }
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    /// The start of the word before `offset`; path separators and dots split words.
    fn previous_word(&self, offset: usize) -> usize {
        self.snap(self.previous_word_in_text(offset), false)
    }

    fn previous_word_in_text(&self, offset: usize) -> usize {
        self.content
            .split_word_bound_indices()
            .rev()
            .find_map(|(idx, word)| (idx < offset && word.chars().any(char::is_alphanumeric)).then_some(idx))
            .unwrap_or(0)
    }

    fn next_word(&self, offset: usize) -> usize {
        self.snap(self.next_word_in_text(offset), true)
    }

    fn next_word_in_text(&self, offset: usize) -> usize {
        self.content
            .split_word_bound_indices()
            .find_map(|(idx, word)| {
                let end = idx + word.len();
                (end > offset && word.chars().any(char::is_alphanumeric)).then_some(end)
            })
            .unwrap_or(self.content.len())
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        let previous = self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0);
        self.snap(previous, false)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        let next = self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len());
        self.snap(next, true)
    }

    fn reset(&mut self) {
        self.content = "".into();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.last_bounds = None;
        self.is_selecting = false;
        self.scroll_x = px(0.);
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = self.widen(range);

        self.splice(range.clone(), new_text);
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.marked_range.take();
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = self.widen(range);

        self.splice(range.clone(), new_text);
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .map(|new_range| new_range.start + range.start..new_range.end + range.end)
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());

        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() - self.scroll_x + last_layout.x_for_index(self.to_display(range.start)),
                bounds.top(),
            ),
            point(
                bounds.left() - self.scroll_x + last_layout.x_for_index(self.to_display(range.end)),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;

        let utf8_index = self.from_display(last_layout.index_for_x(point.x - line_point.x + self.scroll_x)?);
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct TextElement {
    input: Entity<TextField>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    /// The chips drawn behind atoms.
    chips: Vec<PaintQuad>,
    scroll_x: Pixels,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();

        let content_is_placeholder = content.is_empty();
        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), c(TEXT_MUTED).into())
        } else if input.masked {
            (BULLET.to_string().repeat(content.chars().count()).into(), style.color)
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // Composition is underlined in plain text only; masked runs would not line up.
        let runs = if !input.atoms.is_empty() && !input.masked && !content_is_placeholder && input.marked_range.is_none() {
            let mut runs = Vec::new();
            let mut at = 0;
            for atom in &input.atoms {
                if atom.range.start > at {
                    runs.push(TextRun { len: atom.range.start - at, ..run.clone() });
                }
                runs.push(TextRun { len: atom.range.len(), color: c(TEXT_PRIMARY).into(), ..run.clone() });
                at = atom.range.end;
            }
            if at < display_text.len() {
                runs.push(TextRun { len: display_text.len() - at, ..run.clone() });
            }
            runs
        } else if let Some(marked_range) = input.marked_range.as_ref().filter(|_| !input.masked && !content_is_placeholder) {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        // Scroll just enough to keep the caret inside the field.
        let cursor_pos = line.x_for_index(input.to_display(cursor));
        let width = bounds.size.width;
        let mut scroll_x = input.scroll_x;
        if cursor_pos - scroll_x > width - px(1.) {
            scroll_x = cursor_pos - width + px(1.);
        }
        if cursor_pos < scroll_x {
            scroll_x = cursor_pos;
        }
        scroll_x = scroll_x.min((line.width - width + px(1.)).max(px(0.))).max(px(0.));
        let left = bounds.left() - scroll_x;
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(left + cursor_pos, bounds.top()),
                        size(px(1.), bounds.bottom() - bounds.top()),
                    ),
                    style.color,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(left + line.x_for_index(input.to_display(selected_range.start)), bounds.top()),
                        point(
                            left + line.x_for_index(input.to_display(selected_range.end)),
                            bounds.bottom(),
                        ),
                    ),
                    c(SELECTION),
                )),
                None,
            )
        };
        let chips = match input.masked || content_is_placeholder {
            true => Vec::new(),
            false => input
                .atoms
                .iter()
                .map(|atom| {
                    let (start, end) = (line.x_for_index(atom.range.start), line.x_for_index(atom.range.end));
                    fill(Bounds::from_corners(point(left + start, bounds.top() + px(1.)), point(left + end, bounds.bottom() - px(1.))), c(ACCENT_MUTED)).corner_radii(px(3.))
                })
                .collect(),
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
            chips,
            scroll_x,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let Some(line) = prepaint.line.take() else { return };
        let scroll_x = prepaint.scroll_x;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for chip in prepaint.chips.drain(..) {
                window.paint_quad(chip);
            }
            if let Some(selection) = prepaint.selection.take() {
                window.paint_quad(selection)
            }
            let origin = point(bounds.left() - scroll_x, bounds.top());
            if let Err(error) = line.paint(origin, window.line_height(), gpui::TextAlign::Left, None, window, cx) {
                log::warn!("Could not paint text field: {error}");
            }
            if focus_handle.is_focused(window) {
                if let Some(cursor) = prepaint.cursor.take() {
                    window.paint_quad(cursor);
                }
            }
        });
        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll_x;
        });
    }
}

impl Render for TextField {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .key_context("TextField")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .child(TextElement { input: cx.entity() }),
            )
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

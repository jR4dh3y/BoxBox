//! Text in Quick Look, shown as a reader: coloured lines beside their numbers,
//! which stay put while the text scrolls sideways, wrapped to the window or
//! not. Find (Ctrl+F) marks every match and steps through them. The mouse
//! selects text as in an editor: drag, double-click a word, triple-click or
//! click a line's number for the line, Shift to extend. Ctrl+C copies the
//! selection, or all the text when nothing is selected. Only the rows on
//! screen are laid out.

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    div, point, prelude::*, px, size, uniform_list, AnyElement, Bounds, ClipboardItem, Context, Entity, HighlightStyle, Hsla, ListHorizontalSizingBehavior,
    MouseButton, MouseDownEvent, Pixels, ScrollStrategy, SharedString, StyledText, Subscription, UniformListScrollHandle, Window,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::syntax::{self, Span};
use super::text::Text;
use super::view::{kept, placed};
use super::{Content, QuickLook, TEXT_SIZE};
use crate::components::{InputEvent, TextField};
use crate::theme::*;

/// The sheet is no wider than this, so lines stay readable in a wide window.
const SHEET_MAX: f32 = 1040.;
/// Room left and right of the text, and inside the line numbers.
const TEXT_LEFT: f32 = 14.;
const TEXT_RIGHT: f32 = 24.;
const NUMBER_PAD: f32 = 12.;
const TOP: f32 = 10.;
/// More matches than this are not marked; the count says so.
const MATCH_LIMIT: usize = 10_000;

/// Part of a line: the whole of it, or a row of it when lines wrap.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    line: usize,
    range: Range<usize>,
}

/// A match of the Find query: its line, and where in it, in bytes.
type Match = (usize, Range<usize>);

/// What the workspace's tests read of the text: Find's match count and current one, wrapping, rows.
#[cfg(all(test, target_os = "linux"))]
pub(crate) type Reading = (Option<(usize, Option<usize>)>, bool, usize);

pub(crate) struct TextView {
    pub(super) lines: Arc<Vec<SharedString>>,
    spans: Arc<Vec<Vec<Span>>>,
    /// Whether the file goes on past what is shown.
    pub(super) truncated: bool,
    scroll: UniformListScrollHandle,
    pub(super) size: f32,
    /// The longest line, which sets how far the text scrolls sideways.
    widest: usize,
    pub(super) wrap: bool,
    /// The rows wrapped lines are cut into, and the columns they were cut for.
    rows: Option<(usize, Arc<Vec<Row>>)>,
    pub(super) find: Option<Find>,
    selection: Option<Selection>,
    /// A character's width in the text's font at `size`, as of the last frame.
    advance: f32,
    /// The line to bring to the top once the lines are cut again.
    keep_top: Option<usize>,
}

/// A place in the text: a line, and a byte in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Spot {
    line: usize,
    at: usize,
}

#[derive(Clone, Copy, Debug)]
struct Selection {
    anchor: Spot,
    head: Spot,
    /// The left button is still down, so moving the mouse extends it.
    dragging: bool,
}

impl Selection {
    fn ordered(&self) -> (Spot, Spot) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    /// The selected bytes of `line`, which is `length` long.
    fn in_line(&self, line: usize, length: usize) -> Option<Range<usize>> {
        let (start, end) = self.ordered();
        if line < start.line || line > end.line || start == end {
            return None;
        }
        let from = if line == start.line { start.at } else { 0 };
        let to = if line == end.line { end.at } else { length };
        Some(from.min(length)..to.min(length))
    }
}

/// Where Page Up and Down, Home and End take the text.
#[derive(Clone, Copy)]
pub(super) enum TextScroll {
    Pages(f32),
    Start,
    End,
}

pub(crate) struct Find {
    field: Entity<TextField>,
    matches: Arc<Vec<Match>>,
    current: Option<usize>,
    _changes: Subscription,
}

impl Find {
    /// "3 of 12", "No results", or nothing while the query is empty.
    pub(super) fn count(&self, query_empty: bool) -> Option<String> {
        if query_empty {
            return None;
        }
        Some(match (self.matches.len(), self.current) {
            (0, _) => "No results".into(),
            (count, Some(current)) if count >= MATCH_LIMIT => format!("{} of {count}+", current + 1),
            (count, Some(current)) => format!("{} of {count}", current + 1),
            (count, None) => format!("{count} found"),
        })
    }
}

/// The sheet's size and the text's measures in a stage, as drawn.
struct Measures {
    sheet: Bounds<Pixels>,
    line_height: f32,
    gutter: f32,
    /// Characters a wrapped row holds.
    columns: usize,
}

impl TextView {
    pub(super) fn new(text: Text) -> Self {
        Self {
            lines: Arc::new(text.lines),
            spans: Arc::new(text.spans),
            truncated: text.truncated,
            scroll: UniformListScrollHandle::new(),
            size: TEXT_SIZE,
            widest: text.widest,
            wrap: false,
            rows: None,
            find: None,
            selection: None,
            advance: TEXT_SIZE * 0.6,
            keep_top: None,
        }
    }

    fn measures(&self, stage: Bounds<Pixels>) -> Measures {
        let width = f32::from(stage.size.width).min(SHEET_MAX);
        let sheet = Bounds::new(stage.origin + point(px((f32::from(stage.size.width) - width) / 2.), px(0.)), size(px(width), stage.size.height));
        let digits = self.lines.len().max(1).to_string().len() as f32;
        let gutter = (digits * self.advance + NUMBER_PAD * 2.).ceil();
        let room = width - gutter - 1. - TEXT_LEFT - TEXT_RIGHT;
        Measures { sheet, line_height: (self.size * 1.6).round(), gutter, columns: (room / self.advance.max(1.)).floor().max(8.) as usize }
    }

    /// Measures the font and cuts the lines again when the room for them changed.
    pub(super) fn follow(&mut self, stage: Bounds<Pixels>, font: &gpui::Font, window: &mut Window) {
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(font);
        if let Ok(advance) = text_system.advance(font_id, px(self.size), 'm') {
            self.advance = f32::from(advance.width);
        }
        if !self.wrap {
            self.rows = None;
        } else {
            let columns = self.measures(stage).columns;
            if self.rows.as_ref().is_none_or(|(cut, _)| *cut != columns) {
                self.rows = Some((columns, Arc::new(wrap(&self.lines, columns))));
            }
        }
        if let Some(line) = self.keep_top.take() {
            self.scroll.scroll_to_item_strict(self.row_of(line, 0), ScrollStrategy::Top);
        }
    }

    fn row_count(&self) -> usize {
        self.rows.as_ref().map_or(self.lines.len(), |(_, rows)| rows.len())
    }

    /// The row holding byte `at` of `line`.
    fn row_of(&self, line: usize, at: usize) -> usize {
        match &self.rows {
            None => line,
            Some((_, rows)) => rows.partition_point(|row| row.line < line || (row.line == line && row.range.end <= at && !row.range.is_empty())).min(rows.len().saturating_sub(1)),
        }
    }

    /// The line at the top of the screen.
    fn top_line(&self) -> usize {
        let offset = self.scroll.0.borrow().base_handle.offset();
        let row = ((-f32::from(offset.y) - TOP).max(0.) / (self.size * 1.6).round()) as usize;
        match &self.rows {
            None => row.min(self.lines.len().saturating_sub(1)),
            Some((_, rows)) => rows.get(row).map_or(0, |row| row.line),
        }
    }

    /// The place under `position`, from the list's bounds and scroll.
    fn spot_at(&self, position: gpui::Point<Pixels>, measures: &Measures) -> Spot {
        let base = self.scroll.0.borrow().base_handle.clone();
        let (bounds, offset) = (base.bounds(), base.offset());
        let y = f32::from(position.y - bounds.top() - offset.y) - TOP;
        let row = ((y / measures.line_height).floor().max(0.) as usize).min(self.row_count().saturating_sub(1));
        let (line, part) = match &self.rows {
            Some((_, rows)) => (rows[row].line, rows[row].range.clone()),
            None => (row, 0..self.lines.get(row).map_or(0, |line| line.len())),
        };
        let x = f32::from(position.x - bounds.left() - offset.x) - measures.gutter - 1. - TEXT_LEFT;
        let column = (x / self.advance.max(1.)).round().max(0.) as usize;
        let text = self.lines.get(line).map_or("", |line| line.as_ref());
        let mut width = 0;
        let mut at = part.end;
        for (index, char) in text[part.clone()].char_indices() {
            let wide = char.width().unwrap_or(0);
            if width + wide.div_ceil(2) > column {
                at = part.start + index;
                break;
            }
            width += wide;
        }
        Spot { line, at }
    }

    /// The word around `spot`, for a double-click.
    fn word_at(&self, spot: Spot) -> (Spot, Spot) {
        let text = self.lines.get(spot.line).map_or("", |line| line.as_ref());
        let is_word = |char: char| char.is_alphanumeric() || char == '_';
        let start = text[..spot.at].char_indices().rev().take_while(|(_, char)| is_word(*char)).last().map_or(spot.at, |(index, _)| index);
        let end = text[spot.at..].char_indices().find(|(_, char)| !is_word(*char)).map_or(text.len(), |(index, _)| spot.at + index);
        (Spot { line: spot.line, at: start }, Spot { line: spot.line, at: end })
    }

    fn line_end(&self, line: usize) -> Spot {
        Spot { line, at: self.lines.get(line).map_or(0, |line| line.len()) }
    }

    /// Finds `query` in every line: ASCII letters match either case unless the
    /// query has a capital, as editors' smart case does.
    fn search(&mut self, query: &str) {
        let top = self.top_line();
        let Some(find) = &mut self.find else { return };
        let fold = !query.chars().any(char::is_uppercase);
        let mut matches = Vec::new();
        if !query.is_empty() {
            'lines: for (index, line) in self.lines.iter().enumerate() {
                for range in occurrences(line, query, fold) {
                    matches.push((index, range));
                    if matches.len() == MATCH_LIMIT {
                        break 'lines;
                    }
                }
            }
        }
        // The first match from the top of the screen down.
        find.current = (!matches.is_empty()).then(|| matches.iter().position(|(line, _)| *line >= top).unwrap_or(0));
        find.matches = Arc::new(matches);
    }

    /// Steps to the next or previous match and scrolls it into view.
    fn step_match(&mut self, forward: bool, measures: &Measures) {
        let Some(find) = &mut self.find else { return };
        let count = find.matches.len();
        if count == 0 {
            return;
        }
        find.current = Some(match find.current {
            Some(current) if forward => (current + 1) % count,
            Some(current) => (current + count - 1) % count,
            None => 0,
        });
        self.reveal_match(measures);
    }

    fn reveal_match(&mut self, measures: &Measures) {
        let Some((line, range)) = self.find.as_ref().and_then(|find| find.matches.get(find.current?).cloned()) else { return };
        let row = self.row_of(line, range.start);
        self.scroll.scroll_to_item_strict(row, ScrollStrategy::Center);
        if self.wrap {
            return;
        }
        // Sideways, the match is brought to the middle when it is off screen.
        let base = self.scroll.0.borrow().base_handle.clone();
        let offset = base.offset();
        let text = &self.lines[line];
        let x = measures.gutter + 1. + TEXT_LEFT + UnicodeWidthStr::width(&text[..range.start]) as f32 * self.advance;
        let end = x + UnicodeWidthStr::width(&text[range.clone()]) as f32 * self.advance;
        let width = f32::from(measures.sheet.size.width);
        let shown = -f32::from(offset.x);
        if x - measures.gutter < shown + TEXT_LEFT || end > shown + width - TEXT_RIGHT {
            let to = (x - measures.gutter - width / 3.).max(0.);
            base.set_offset(point(px(-to), offset.y));
        }
    }

    /// What Ctrl+C copies: the selection, or all of the text.
    fn copied(&self) -> String {
        let Some(selection) = self.selection.filter(|selection| selection.anchor != selection.head) else {
            return self.lines.iter().map(|line| line.as_ref()).collect::<Vec<&str>>().join("\n");
        };
        let (start, end) = selection.ordered();
        (start.line..=end.line.min(self.lines.len().saturating_sub(1)))
            .filter_map(|line| selection.in_line(line, self.lines[line].len()).map(|range| &self.lines[line][range]))
            .collect::<Vec<&str>>()
            .join("\n")
    }
}

/// Where `query` is in `line`, in bytes. ASCII letters match either case when `fold`.
fn occurrences(line: &str, query: &str, fold: bool) -> Vec<Range<usize>> {
    let (bytes, query) = (line.as_bytes(), query.as_bytes());
    let mut found = Vec::new();
    let mut at = 0;
    while at + query.len() <= bytes.len() {
        let here = &bytes[at..at + query.len()];
        let equal = if fold { here.eq_ignore_ascii_case(query) } else { here == query };
        if equal && line.is_char_boundary(at) {
            found.push(at..at + query.len());
            at += query.len().max(1);
        } else {
            at += 1;
        }
    }
    found
}

/// Cuts lines into rows of at most `columns` characters, after a space where
/// the row has one, as editors' soft wrap does.
fn wrap(lines: &[SharedString], columns: usize) -> Vec<Row> {
    let mut rows = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        let (mut start, mut width, mut space) = (0, 0, None);
        for (at, char) in line.char_indices() {
            let wide = char.width().unwrap_or(0);
            if width + wide > columns && width > 0 {
                let cut = space.filter(|space| *space > start).unwrap_or(at);
                rows.push(Row { line: index, range: start..cut });
                start = cut;
                width = UnicodeWidthStr::width(&line[cut..at]);
                space = None;
            }
            width += wide;
            if char == ' ' {
                space = Some(at + 1);
            }
        }
        rows.push(Row { line: index, range: start..line.len() });
    }
    rows
}

/// The runs a row is drawn in: its colours, the Find marks over them, and
/// the selection over both. A row of an empty line shows its one space.
fn runs(spans: &[Span], marks: &[(Range<usize>, Hsla)], selected: Option<Range<usize>>, row: &Range<usize>) -> Vec<(Range<usize>, HighlightStyle)> {
    let row = if row.is_empty() && selected.as_ref().is_some_and(|selected| selected.end > selected.start) { row.start..row.start + 1 } else { row.clone() };
    let row = &row;
    let overlapping = |range: &Range<usize>| range.end > row.start && range.start < row.end;
    let spans: Vec<&Span> = spans.iter().filter(|(range, _)| overlapping(range)).collect();
    let marks: Vec<&(Range<usize>, Hsla)> = marks.iter().filter(|(range, _)| overlapping(range)).collect();
    let selected = selected.filter(overlapping);
    if spans.is_empty() && marks.is_empty() && selected.is_none() {
        return Vec::new();
    }
    let mut cuts: Vec<usize> = vec![row.start, row.end];
    for range in spans.iter().map(|(range, _)| range).chain(marks.iter().map(|(range, _)| range)).chain(selected.iter()) {
        cuts.push(range.start.clamp(row.start, row.end));
        cuts.push(range.end.clamp(row.start, row.end));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let (mut span, mut mark) = (0, 0);
    let mut runs = Vec::new();
    for pair in cuts.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        while span < spans.len() && spans[span].0.end <= start {
            span += 1;
        }
        while mark < marks.len() && marks[mark].0.end <= start {
            mark += 1;
        }
        let token = spans.get(span).filter(|(range, _)| range.start <= start).map(|(_, token)| *token);
        let in_selection = selected.as_ref().is_some_and(|selected| selected.start <= start && end <= selected.end);
        let background = if in_selection { Some(Hsla::from(c(SELECTION))) } else { marks.get(mark).filter(|(range, _)| range.start <= start).map(|(_, color)| *color) };
        if token.is_none() && background.is_none() {
            continue;
        }
        let mut style = token.map(syntax::style).unwrap_or_default();
        style.background_color = background;
        runs.push((start - row.start..end - row.start, style));
    }
    runs
}

impl QuickLook {
    /// Find's matches and the current one, whether lines wrap, and the rows, for the workspace's tests.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn reading(&self) -> Option<Reading> {
        let Content::Text(text) = &self.content else { return None };
        Some((text.find.as_ref().map(|find| (find.matches.len(), find.current)), text.wrap, text.row_count()))
    }

    /// Whether Find's field has the keyboard, which Quick Look then leaves it.
    pub(super) fn typing(&self, window: &Window, cx: &gpui::App) -> bool {
        matches!(&self.content, Content::Text(TextView { find: Some(find), .. }) if find.field.read(cx).is_focused(window))
    }

    fn text_view(&mut self) -> Option<&mut TextView> {
        match &mut self.content {
            Content::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Ctrl+F: shows Find, or selects its query when it shows.
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activity(cx);
        let Content::Text(text) = &mut self.content else { return };
        match &text.find {
            Some(find) => {
                let field = find.field.clone();
                field.update(cx, |field, cx| {
                    let query = field.text().to_string();
                    field.set_text(query.clone(), 0..query.len(), cx);
                });
                gpui::Focusable::focus_handle(&field, cx).focus(window, cx);
            }
            None => {
                let field = cx.new(|cx| TextField::new("Find in file", cx));
                let changes = cx.subscribe_in(&field, window, |this, field, event: &InputEvent, window, cx| match event {
                    InputEvent::Changed => {
                        let query = field.read(cx).text().to_string();
                        let stage = this.stage;
                        if let Some(text) = this.text_view() {
                            text.search(&query);
                            let measures = text.measures(stage);
                            text.reveal_match(&measures);
                        }
                        cx.notify();
                    }
                    InputEvent::Submit => this.find_step(true, cx),
                    InputEvent::Cancel => {
                        this.close_find(window, cx);
                    }
                });
                gpui::Focusable::focus_handle(&field, cx).focus(window, cx);
                text.find = Some(Find { field, matches: Arc::default(), current: None, _changes: changes });
            }
        }
        cx.notify();
    }

    pub(super) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.activity(cx);
        let stage = self.stage;
        let Some(text) = self.text_view() else { return };
        let measures = text.measures(stage);
        text.step_match(forward, &measures);
        cx.notify();
    }

    /// Hides Find; returns whether it showed, so Escape closes it before Quick Look.
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(text) = self.text_view() else { return false };
        if text.find.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        cx.notify();
        true
    }

    pub(super) fn toggle_wrap(&mut self, cx: &mut Context<Self>) {
        self.activity(cx);
        let Some(text) = self.text_view() else { return };
        // The line at the top stays there, placed once the lines are cut again.
        text.keep_top = Some(text.top_line());
        text.wrap = !text.wrap;
        text.rows = None;
        text.scroll.0.borrow().base_handle.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(super) fn copy_text(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.text_view() else { return };
        let copied = text.copied();
        cx.write_to_clipboard(ClipboardItem::new_string(copied));
    }

    /// A click on a line's number selects the line; with Shift, the lines to it.
    fn select_line(&mut self, line: usize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.activity(cx);
        // Ctrl+C then copies the text, not Find's query; Find stays open.
        self.focus.focus(window, cx);
        let Some(text) = self.text_view() else { return };
        let (start, end) = (Spot { line, at: 0 }, text.line_end(line));
        text.selection = Some(match text.selection {
            Some(selection) if extend => {
                let head = if start < selection.anchor { start } else { end };
                Selection { head, dragging: false, ..selection }
            }
            _ => Selection { anchor: start, head: end, dragging: false },
        });
        cx.notify();
    }

    /// A press on the text: places, extends or, clicked twice or three
    /// times, selects a word or a line.
    pub(super) fn press_text(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let stage = self.stage;
        let Some(text) = self.text_view() else { return };
        let measures = text.measures(stage);
        let spot = text.spot_at(event.position, &measures);
        text.selection = Some(match (event.click_count, text.selection) {
            (2, _) => {
                let (anchor, head) = text.word_at(spot);
                Selection { anchor, head, dragging: false }
            }
            (count, _) if count >= 3 => Selection { anchor: Spot { line: spot.line, at: 0 }, head: text.line_end(spot.line), dragging: false },
            (_, Some(selection)) if event.modifiers.shift => Selection { head: spot, dragging: true, ..selection },
            _ => Selection { anchor: spot, head: spot, dragging: true },
        });
        cx.notify();
    }

    /// The pointer moved with the button down: the selection follows it.
    pub(super) fn drag_text(&mut self, event: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        let stage = self.stage;
        let Some(text) = self.text_view() else { return };
        let Some(selection) = text.selection.filter(|selection| selection.dragging) else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            text.selection = Some(Selection { dragging: false, ..selection });
            return;
        }
        let measures = text.measures(stage);
        let head = text.spot_at(event.position, &measures);
        if head != selection.head {
            text.selection = Some(Selection { head, ..selection });
            cx.notify();
        }
    }

    pub(super) fn release_text(&mut self) {
        if let Some(selection) = self.text_view().and_then(|text| text.selection.as_mut()) {
            selection.dragging = false;
        }
    }

    pub(super) fn select_all_text(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.text_view() else { return };
        let last = text.lines.len().saturating_sub(1);
        text.selection = Some(Selection { anchor: Spot { line: 0, at: 0 }, head: text.line_end(last), dragging: false });
        cx.notify();
    }

    /// Page Up and Down, Home and End, for text; returns whether text is shown.
    pub(super) fn scroll_text(&mut self, to: TextScroll, cx: &mut Context<Self>) -> bool {
        let stage = self.stage;
        let Some(text) = self.text_view() else { return false };
        match to {
            TextScroll::Pages(pages) => {
                let base = text.scroll.0.borrow().base_handle.clone();
                let offset = base.offset();
                let page = f32::from(stage.size.height) * 0.9;
                base.set_offset(point(offset.x, (offset.y - px(page * pages)).min(px(0.))));
            }
            TextScroll::Start => text.scroll.scroll_to_item(0, ScrollStrategy::Top),
            TextScroll::End => {
                // As far as it goes, which the list clamps to its end.
                let base = text.scroll.0.borrow().base_handle.clone();
                base.set_offset(point(base.offset().x, px(-1e9)));
            }
        }
        self.activity(cx);
        cx.notify();
        true
    }

    /// A sheet of numbered lines that scrolls both ways, or down only while wrapped.
    pub(super) fn text(&self, text: &TextView, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let measures = text.measures(self.stage);
        let Measures { sheet, line_height, gutter, .. } = measures;
        let lines = text.lines.clone();
        let spans = text.spans.clone();
        let rows = text.rows.as_ref().map(|(_, rows)| rows.clone());
        let (matches, current) = text.find.as_ref().map_or((Arc::default(), None), |find| (find.matches.clone(), find.current));
        let current_line = current.and_then(|current| matches.get(current)).map(|(line, _)| *line);
        let selection = text.selection;
        let scroll = text.scroll.clone();
        let this = cx.entity().downgrade();
        let accent = self.style.accent;
        let count = text.row_count();
        // Blank rows after the last let it rise above the band. Padding would
        // instead keep every row out of the band's height, even mid-file,
        // leaving the sheet's bottom empty once the band fades.
        let tail = (super::band::height(true) / line_height).ceil() as usize;
        let mut list = uniform_list("quick-look-text", count + tail, move |range, _, _| {
            // The numbers are drawn where the sheet's left edge is, however far the text scrolled.
            let scrolled = -f32::from(scroll.0.borrow().base_handle.offset().x);
            range
                .map(|index| {
                    if index >= count {
                        return div().h(px(line_height));
                    }
                    let (line, part) = match &rows {
                        Some(rows) => (rows[index].line, rows[index].range.clone()),
                        None => (index, 0..lines[index].len()),
                    };
                    let first = part.start == 0;
                    let shown = lines[line].get(part.clone()).unwrap_or("");
                    let first_match = matches.partition_point(|(at, _)| *at < line);
                    let marks: Vec<(Range<usize>, Hsla)> = matches[first_match..]
                        .iter()
                        .enumerate()
                        .take_while(|(_, (at, _))| *at == line)
                        .map(|(offset, (_, range))| {
                            let on = current == Some(first_match + offset);
                            (range.clone(), Hsla::from(alpha(WARNING, if on { 0.75 } else { 0.3 })))
                        })
                        .collect();
                    let selected = selection.and_then(|selection| selection.in_line(line, lines[line].len()));
                    // An empty line in a selection shows as its one space.
                    let selected = selected.map(|range| if lines[line].is_empty() && selection.is_some_and(|selection| selection.ordered().1.line > line) { 0..1 } else { range });
                    let styled = runs(&spans[line], &marks, selected.clone(), &part);
                    let words: SharedString = if shown.is_empty() { " ".into() } else { shown.to_string().into() };
                    let in_selection = selected.is_some();
                    let number = {
                        let this = this.clone();
                        div()
                            .id(("quick-look-line", index))
                            .absolute()
                            .top_0()
                            .left(px(scrolled))
                            .w(px(gutter))
                            .h_full()
                            .pr(px(NUMBER_PAD))
                            .flex()
                            .items_center()
                            .justify_end()
                            .bg(c(SURFACE_SECONDARY))
                            .border_r_1()
                            .border_color(c(BORDER_SECONDARY))
                            .text_color(c(if in_selection || current_line == Some(line) { TEXT_SECONDARY } else { TEXT_DISABLED }))
                            .cursor_pointer()
                            .when(first, |number| number.child(SharedString::from((line + 1).to_string())))
                            .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.update(cx, |this, cx| this.select_line(line, event.modifiers.shift, window, cx)).ok();
                            })
                    };
                    div()
                        .relative()
                        .h(px(line_height))
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .when(current_line == Some(line), |row| row.bg(alpha(accent, 0.07)))
                        .child(div().flex_none().pl(px(gutter + 1. + TEXT_LEFT)).pr(px(TEXT_RIGHT)).child(StyledText::new(words).with_highlights(styled)))
                        .child(number)
                })
                .collect()
        })
        .track_scroll(&text.scroll)
        .size_full()
        .pt(px(TOP));
        list = if text.wrap {
            list.with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::FitList)
        } else {
            let mut list = list.with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained).with_width_from_item(Some(text.widest));
            list.style().overflow.x = Some(gpui::Overflow::Scroll);
            list
        };
        // The numbers' column runs the sheet's full height, below the last line too.
        let gutter_column = div().absolute().top_0().bottom_0().left_0().w(px(gutter)).bg(c(SURFACE_SECONDARY)).border_r_1().border_color(c(BORDER_SECONDARY));
        let panel = kept(placed(sheet))
            .rounded(px(10.))
            .border_1()
            .border_color(c(BORDER_SECONDARY))
            .bg(c(SURFACE_PRIMARY))
            .shadow_2xl()
            .overflow_hidden()
            .font_family(self.style.mono.clone())
            .text_size(px(text.size))
            .line_height(px(line_height))
            .text_color(c(TEXT_PRIMARY))
            .cursor(gpui::CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| this.press_text(event, window, cx)))
            .child(gutter_column)
            .child(list)
            .children(text.find.as_ref().map(|find| self.find_bar(find, window, cx)));
        crate::components::motion::enter_from(("quick-look-body", self.generation as usize), panel, crate::components::motion::MENU, (0., 0.), cx)
    }

    /// Find's field, count and steps, at the sheet's top right as editors put it.
    fn find_bar(&self, find: &Find, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (focused, empty) = {
            let field = find.field.read(cx);
            (field.is_focused(window), field.text().is_empty())
        };
        let count = find.count(empty);
        let none = !empty && find.matches.is_empty();
        let step = |id: &'static str, glyph: &'static str, forward: bool, cx: &mut Context<Self>| {
            div()
                .id(id)
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|style| style.bg(c(SURFACE_TERTIARY)))
                .child(crate::ui::icon(glyph, 15., c(TEXT_SECONDARY)))
                .on_click(cx.listener(move |this, _, _, cx| this.find_step(forward, cx)))
        };
        div()
            .key_context("QuickLookFind")
            .absolute()
            .top(px(10.))
            .right(px(16.))
            .w(px(380.))
            .p(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(c(BORDER_PRIMARY))
            .bg(c(SURFACE_ELEVATED))
            .shadow_lg()
            .font_family(self.style.sans.clone())
            .text_size(px(13.))
            .line_height(px(19.5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex_1().min_w_0().child(crate::components::Input::new("").focused(focused).invalid(none).editor(find.field.clone())))
            .child(div().flex_none().min_w(px(72.)).text_right().text_xs().text_color(c(if none { DANGER } else { TEXT_MUTED })).children(count))
            .child(step("quick-look-find-previous", "chevron-up", false, cx))
            .child(step("quick-look-find-next", "chevron-down", true, cx))
            .child(
                div()
                    .id("quick-look-find-close")
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|style| style.bg(c(SURFACE_TERTIARY)))
                    .child(crate::ui::icon("x", 15., c(TEXT_SECONDARY)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_find(window, cx);
                    })),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_matches_either_case_unless_the_query_has_a_capital() {
        assert_eq!(occurrences("Box box BOX", "box", true), [0..3, 4..7, 8..11]);
        assert_eq!(occurrences("Box box BOX", "Box", false), occurrences("Box", "Box", false));
        assert_eq!(occurrences("aaaa", "aa", true), [0..2, 2..4], "matches do not overlap");
        let found = occurrences("é box", "box", true);
        assert_eq!((found.len(), found.first()), (1, Some(&(3..6))), "offsets are bytes on character boundaries");
    }

    #[test]
    fn lines_wrap_after_a_space_and_keep_their_text() {
        let lines: Vec<SharedString> = vec!["one two three".into(), "".into(), "abcdefghij".into(), "漢漢漢".into()];
        let rows = wrap(&lines, 8);
        let text = |row: &Row| &lines[row.line][row.range.clone()];
        assert_eq!(rows.iter().map(text).collect::<Vec<&str>>(), ["one two ", "three", "", "abcdefgh", "ij", "漢漢漢"]);
        assert_eq!(wrap(&lines[3..], 4).iter().map(|row| row.range.clone()).collect::<Vec<_>>(), [0..6, 6..9], "wide characters take two columns");
    }

    #[test]
    fn a_rows_runs_are_its_colours_with_the_marks_over_them() {
        let spans: Vec<Span> = vec![(0..2, syntax::Token::Keyword), (3..8, syntax::Token::String)];
        let mark = Hsla::default();
        let runs = runs(&spans, &[(4..6, mark)], None, &(1..8));
        let ranges: Vec<Range<usize>> = runs.iter().map(|(range, _)| range.clone()).collect();
        assert_eq!(ranges, [0..1, 2..3, 3..5, 5..7], "relative to the row, split where the mark starts and ends");
        assert!(runs[2].1.background_color.is_some() && runs[2].1.color.is_some());
        assert!(runs[3].1.background_color.is_none());
    }
}

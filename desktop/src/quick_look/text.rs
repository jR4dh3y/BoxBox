//! Text files for Quick Look: the start of the file, as lines, with the
//! Details panel's first lines coloured for their language.

use std::io::Read;
use std::path::Path;

use anyhow::Result;
use gpui::SharedString;

use super::colours::{self, Span};

/// Read from the start; a log of gigabytes shows its first part.
const MAX_BYTES: u64 = 1 << 20;
const MAX_LINES: usize = 50_000;
/// Longer lines are cut, as editors refuse to lay out a minified file as one line.
const MAX_LINE_CHARS: usize = 4_000;
/// A NUL in the first bytes marks a binary file, as `grep` and Git decide.
const SNIFF_BYTES: usize = 8 << 10;
const TAB: &str = "    ";
/// The lines the Details panel shows.
pub(crate) const PREVIEW_LINES: usize = 40;

pub(crate) struct Text {
    pub(crate) lines: Vec<SharedString>,
    /// The first `PREVIEW_LINES` lines' colours.
    pub(crate) spans: Vec<Vec<Span>>,
    /// Whether the file goes on past what is shown.
    pub(crate) truncated: bool,
    /// The line that sets the width, in a monospace font's columns: CJK and
    /// other wide characters take two.
    pub(crate) widest: usize,
}

/// The file as text, or `None` when it is not text. `known` is for types that
/// are text by name, which may hold a stray invalid byte.
pub(crate) fn read(path: &Path, known: bool, language: &str) -> Result<Option<Text>> {
    let mut bytes = Vec::new();
    let file = super::content::open_regular(path)?;
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    let cut = bytes.len() as u64 > MAX_BYTES;
    bytes.truncate(MAX_BYTES as usize);
    Ok(decode(&bytes, known, cut).map(|text| {
        let mut text = split(&text, cut);
        text.spans = colours::of(language, &text.lines, PREVIEW_LINES);
        text
    }))
}

fn decode(bytes: &[u8], known: bool, cut: bool) -> Option<String> {
    if let Some(units) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some(utf16(units, u16::from_le_bytes));
    }
    if let Some(units) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some(utf16(units, u16::from_be_bytes));
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if bytes[..bytes.len().min(SNIFF_BYTES)].contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_owned()),
        // Cut in the middle of a character by the read limit.
        Err(error) if cut && error.error_len().is_none() => Some(String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned()),
        Err(_) if known => Some(String::from_utf8_lossy(bytes).into_owned()),
        Err(_) => None,
    }
}

fn utf16(units: &[u8], read: fn([u8; 2]) -> u16) -> String {
    char::decode_utf16(units.chunks_exact(2).map(|pair| read([pair[0], pair[1]]))).map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

fn split(text: &str, cut: bool) -> Text {
    let mut lines = Vec::new();
    let mut truncated = cut;
    // A final newline ends the last line; it does not start another.
    let text = if cut { text } else { text.strip_suffix('\n').unwrap_or(text) };
    for line in text.split('\n') {
        if lines.len() == MAX_LINES {
            truncated = true;
            break;
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut shown: String = line.chars().take(MAX_LINE_CHARS).collect::<String>().replace('\t', TAB);
        if line.chars().nth(MAX_LINE_CHARS).is_some() {
            shown.push('…');
        }
        lines.push(SharedString::from(shown));
    }
    let widest = lines.iter().enumerate().max_by_key(|(_, line)| unicode_width::UnicodeWidthStr::width(line.as_ref())).map_or(0, |(index, _)| index);
    Text { lines, spans: Vec::new(), truncated, widest }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_their_text_and_tabs_become_spaces() {
        let text = split(&decode(b"one\r\n\ttwo\n", false, false).unwrap(), false);
        assert_eq!(text.lines.iter().map(|line| line.as_ref()).collect::<Vec<&str>>(), ["one", "    two"]);
        assert!(!text.truncated);
    }

    #[test]
    fn the_widest_line_counts_wide_characters_twice() {
        let text = split(&format!("{}\n{}", "a".repeat(100), "漢".repeat(80)), false);
        assert_eq!(text.widest, 1);
        assert_eq!(split("ab\nabc\na", false).widest, 1);
    }

    #[test]
    fn binary_files_are_not_text_but_utf16_is() {
        assert!(decode(b"\x7fELF\x02\x01\x01\x00\x00", false, false).is_none());
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0], false, false).as_deref(), Some("hi"));
        assert!(decode(b"caf\xe9 au lait", false, false).is_none());
        assert_eq!(decode(b"caf\xe9", true, false).as_deref(), Some("caf\u{FFFD}"));
    }

    #[test]
    fn a_character_cut_by_the_limit_is_dropped() {
        assert_eq!(decode("añ".as_bytes().split_last().unwrap().1, false, true).as_deref(), Some("a"));
    }

    #[test]
    fn long_files_and_lines_are_cut() {
        let many = "x\n".repeat(MAX_LINES + 5);
        let text = split(&many, false);
        assert_eq!(text.lines.len(), MAX_LINES);
        assert!(text.truncated);
        let long = split(&"y".repeat(MAX_LINE_CHARS + 1), false);
        assert_eq!(long.lines[0].chars().count(), MAX_LINE_CHARS + 1);
        assert!(long.lines[0].ends_with('…'));
        // Exactly the limit, ending in a newline: nothing is left out, and a blank last line stays.
        let full = split(&"x\n".repeat(MAX_LINES), false);
        assert_eq!((full.lines.len(), full.truncated), (MAX_LINES, false));
        let blank_end = split("a\n\n", false);
        assert_eq!(blank_end.lines.iter().map(|line| line.as_ref()).collect::<Vec<&str>>(), ["a", ""]);
    }
}

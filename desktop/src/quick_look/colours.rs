//! Colours for the Details panel's first lines of a text file, from the same
//! tree-sitter grammars and theme as Quick Look's editor, worked out off the
//! UI thread while the file loads.

use std::ops::Range;

use gpui::{HighlightStyle, SharedString};
use gpui_component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_component::input::Rope;

/// Part of a line, in bytes, and how it is coloured.
pub(crate) type Span = (Range<usize>, HighlightStyle);

/// The editor's name for the language `name` is in, from its extension, as
/// GPUI Kit names its grammars; a name it has no grammar for shows plain.
pub(crate) fn language(name: &str) -> SharedString {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "makefile" | "gnumakefile" => return "make".into(),
        "cmakelists.txt" => return "cmake".into(),
        ".bashrc" | ".bash_profile" | ".zshrc" | ".profile" | "pkgbuild" => return "bash".into(),
        _ => {}
    }
    let extension = lower.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension {
        "h" => "c",
        "cc" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "mjs" | "cjs" | "jsx" => "javascript",
        "mts" | "cts" => "typescript",
        "htm" | "xhtml" | "svg" | "xml" => "html",
        "bash" | "zsh" | "ksh" | "env" => "bash",
        "patch" => "diff",
        "mk" => "make",
        "exs" => "elixir",
        other => other,
    }
    .to_string()
    .into()
}

/// Each of the first `count` lines' colours, in `language`; none for a language without a grammar.
pub(crate) fn of(language: &str, lines: &[SharedString], count: usize) -> Vec<Vec<Span>> {
    let lines = &lines[..count.min(lines.len())];
    let text = lines.iter().map(|line| line.as_ref()).collect::<Vec<&str>>().join("\n");
    let mut highlighter = SyntaxHighlighter::new(language);
    let rope = Rope::from_str(&text);
    // With no timeout the parse runs to its end.
    highlighter.update(None, &rope, None);
    let theme = HighlightTheme::default_dark();
    let styles = highlighter.styles(&(0..text.len()), &*theme);
    let mut spans = vec![Vec::new(); lines.len()];
    let mut start = 0;
    for (index, line) in lines.iter().enumerate() {
        let end = start + line.len();
        for (range, style) in &styles {
            if *style == HighlightStyle::default() || range.end <= start || range.start >= end {
                continue;
            }
            spans[index].push((range.start.max(start) - start..range.end.min(end) - start, *style));
        }
        start = end + 1;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::language;

    #[test]
    fn a_files_name_picks_its_grammar() {
        assert_eq!(language("main.RS"), "rs");
        assert_eq!(language("Makefile"), "make");
        assert_eq!(language("view.h"), "c");
        assert_eq!(language("notes"), "");
    }

    #[test]
    fn code_is_coloured_by_line_and_plain_text_is_not() {
        let lines: Vec<gpui::SharedString> = vec!["fn main() {".into(), "    let x = 1; // one".into(), "}".into()];
        let spans = super::of("rust", &lines, 2);
        assert_eq!(spans.len(), 2);
        assert!(spans[0].iter().any(|(range, _)| &lines[0][range.clone()] == "fn"), "{:?}", spans[0]);
        assert!(spans[1].iter().all(|(range, _)| range.end <= lines[1].len()));
        assert!(super::of("text", &lines, 3).iter().all(Vec::is_empty));
    }
}

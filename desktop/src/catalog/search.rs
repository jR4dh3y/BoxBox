//! Why a search result matched, and how much of the folder the answer
//! covers: a server's `GET /api/v1/search` fields, and the same facts for
//! this computer's index.

use std::collections::HashMap;

use serde::Deserialize;

/// What a result matched by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Name,
    /// Words inside the file.
    Text,
    /// Similarity to the search, from the processor's search model.
    Meaning,
    #[serde(other)]
    Other,
}

/// Where the matching words came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Text,
    Pdf,
    /// A recording's title, artist and album.
    Tags,
    /// Words a reading model found in a picture or a scan.
    Ocr,
    /// Words spoken in a recording.
    Speech,
    /// The photo, video frame or sound itself.
    Media,
    #[serde(other)]
    Other,
}

/// A stretch of a snippet, marked where the search's words are.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default, rename = "match")]
    pub matched: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    #[serde(rename = "kind")]
    pub by: By,
    #[serde(default)]
    pub source: Option<Source>,
    /// A PDF page or slide, from 1.
    #[serde(default)]
    pub page: Option<u32>,
    /// A moment in a recording.
    #[serde(default)]
    pub at_ms: Option<u64>,
    #[serde(default)]
    pub snippet: Vec<Span>,
}

impl Match {
    pub fn name() -> Self {
        Self { by: By::Name, source: None, page: None, at_ms: None, snippet: Vec::new() }
    }

    /// Words inside a file, with the snippet the index gave.
    pub fn words(snippet: Vec<Span>) -> Self {
        Self { by: By::Text, source: Some(Source::Text), page: None, at_ms: None, snippet }
    }

    /// The snippet as plain text.
    pub fn snippet_text(&self) -> String {
        self.snippet.iter().map(|span| span.text.as_str()).collect()
    }

    /// Where in the file the words are, in plain words: "Page 3", "At 1:05".
    pub fn place(&self) -> Option<String> {
        if let Some(page) = self.page {
            return Some(format!("Page {page}"));
        }
        let at = self.at_ms? / 1000;
        Some(format!("At {}:{:02}", at / 60, at % 60))
    }
}

/// How much of the searched folder the catalog answered for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Coverage {
    /// The whole folder is indexed and scanned.
    Catalog,
    /// Only part of it is; the rest answered by names.
    Partial,
    /// None of it: names only, from a scan.
    #[default]
    Names,
}

/// Whether search by meaning took part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Meaning {
    On,
    /// No processor, or paused.
    #[default]
    Off,
    /// The processor did not answer.
    Unavailable,
    /// The monthly limit is reached.
    Limit,
}

/// What a search found beyond the files: why each matched, and how far
/// the answer reaches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub kinds: HashMap<String, super::Kind>,
    pub durations: HashMap<String, u64>,
    /// Why each result matched, by path; a result without one matched by name.
    pub matches: HashMap<String, Match>,
    pub coverage: Coverage,
    /// Indexed folders inside the searched one still being read.
    pub indexing: Vec<String>,
    pub meaning: Meaning,
}

impl Found {
    pub fn kind(&self, file:&crate::api::FileInfo) -> super::Kind {
        self.kinds.get(&file.path).copied().unwrap_or_else(||super::Kind::of_name(&file.name,file.is_dir))
    }

    /// A walk's answer: names only.
    pub fn names() -> Self {
        Self::default()
    }

    /// Whether `path` matched by what it holds rather than its name.
    pub fn by_contents(&self, path: &str) -> bool {
        self.matches.get(path).is_some_and(|found| found.by != By::Name)
    }
}

/// Splits a snippet marked with `start` and `end` around the matched words,
/// as an index writes it.
pub fn marked_spans(text: &str, start: &str, end: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find(start) {
        if open > 0 {
            spans.push(Span { text: rest[..open].to_string(), matched: false });
        }
        let after = &rest[open + start.len()..];
        let (inside, tail) = match after.find(end) {
            Some(close) => (&after[..close], &after[close + end.len()..]),
            None => (after, ""),
        };
        if !inside.is_empty() {
            spans.push(Span { text: inside.to_string(), matched: true });
        }
        rest = tail;
    }
    if !rest.is_empty() {
        spans.push(Span { text: rest.to_string(), matched: false });
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_match_reads_the_servers_fields() {
        let body = r#"{"kind":"text","source":"pdf","page":3,"snippet":[{"text":"Carris "},{"text":"tram","match":true},{"text":" 28"}]}"#;
        let found: Match = serde_json::from_str(body).unwrap();
        assert_eq!((found.by, found.source, found.page), (By::Text, Some(Source::Pdf), Some(3)));
        assert_eq!(found.snippet_text(), "Carris tram 28");
        assert!(found.snippet[1].matched && !found.snippet[0].matched);
        assert_eq!(found.place().as_deref(), Some("Page 3"));
        let spoken: Match = serde_json::from_str(r#"{"kind":"text","source":"speech","atMs":65000}"#).unwrap();
        assert_eq!(spoken.place().as_deref(), Some("At 1:05"));
        let future: Match = serde_json::from_str(r#"{"kind":"vibes","source":"aura"}"#).unwrap();
        assert_eq!((future.by, future.source), (By::Other, Some(Source::Other)));
    }

    #[test]
    fn an_index_snippet_splits_at_its_marks() {
        let spans = marked_spans("The <b>tram</b> ticket <b>from</b>", "<b>", "</b>");
        let shape: Vec<(&str, bool)> = spans.iter().map(|span| (span.text.as_str(), span.matched)).collect();
        assert_eq!(shape, [("The ", false), ("tram", true), (" ticket ", false), ("from", true)]);
        assert_eq!(marked_spans("plain", "<b>", "</b>").len(), 1);
    }
}

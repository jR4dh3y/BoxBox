//! Drive API v3's query language (`files.list`'s `q`), built from a typed
//! search. Only this file writes it, and every value goes in as a literal.

use chrono::SecondsFormat;

use crate::api::drive::search::{Kind, Query, Within};

const FOLDER: &str = "application/vnd.google-apps.folder";

/// The `q` for `query`.
pub(crate) fn build(query: &Query) -> String {
    let mut terms: Vec<String> = query
        .words
        .iter()
        .map(|word| {
            let word = literal(word);
            match query.within {
                Within::Names => format!("name contains {word}"),
                // `name` matches the start of a word in the name, `fullText`
                // whole words in the name, the description and the contents.
                Within::NamesAndContents => format!("(name contains {word} or fullText contains {word})"),
            }
        })
        .collect();
    if let Some(kind) = query.kind {
        terms.push(kind_term(kind));
    }
    let time = |time: &chrono::DateTime<chrono::Utc>| literal(&time.to_rfc3339_opts(SecondsFormat::Secs, true));
    if let Some(after) = &query.modified_after {
        terms.push(format!("modifiedTime > {}", time(after)));
    }
    if let Some(before) = &query.modified_before {
        terms.push(format!("modifiedTime < {}", time(before)));
    }
    if query.owned_by_me {
        terms.push("'me' in owners".into());
    }
    if let Some(parent) = &query.parent {
        terms.push(format!("{} in parents", literal(parent)));
    }
    terms.push("trashed = false".into());
    terms.join(" and ")
}

/// Drive's own Shared with me list.
pub(crate) const SHARED_WITH_ME: &str = "sharedWithMe = true and trashed = false";

/// A string literal: single quotes around the text, with `\` and `'` escaped.
pub(crate) fn literal(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for letter in text.chars() {
        if matches!(letter, '\\' | '\'') {
            quoted.push('\\');
        }
        quoted.push(letter);
    }
    quoted.push('\'');
    quoted
}

/// The MIME types a kind covers: Google's own format and the usual files.
fn kind_term(kind: Kind) -> String {
    let exactly: &[&str] = match kind {
        Kind::Folders => &[FOLDER],
        Kind::Documents => &[
            "application/vnd.google-apps.document",
            "application/msword",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "application/vnd.oasis.opendocument.text",
            "application/rtf",
        ],
        Kind::Spreadsheets => &[
            "application/vnd.google-apps.spreadsheet",
            "application/vnd.ms-excel",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "application/vnd.oasis.opendocument.spreadsheet",
            "text/csv",
        ],
        Kind::Presentations => &[
            "application/vnd.google-apps.presentation",
            "application/vnd.ms-powerpoint",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "application/vnd.oasis.opendocument.presentation",
        ],
        Kind::Pdfs => &["application/pdf"],
        Kind::Images => return format!("mimeType contains {}", literal("image/")),
        Kind::Videos => return format!("mimeType contains {}", literal("video/")),
        Kind::Audio => return format!("mimeType contains {}", literal("audio/")),
    };
    match exactly {
        [one] => format!("mimeType = {}", literal(one)),
        many => format!("({})", many.iter().map(|mime| format!("mimeType = {}", literal(mime))).collect::<Vec<_>>().join(" or ")),
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;

    fn words(words: &[&str]) -> Query {
        Query { words: words.iter().map(|word| word.to_string()).collect(), ..Query::default() }
    }

    #[test]
    fn words_match_names_and_contents_or_names_only() {
        assert_eq!(build(&words(&["tax"])), "(name contains 'tax' or fullText contains 'tax') and trashed = false");
        assert_eq!(
            build(&words(&["tax", "2024"])),
            "(name contains 'tax' or fullText contains 'tax') and (name contains '2024' or fullText contains '2024') and trashed = false",
            "every word must match"
        );
        assert_eq!(build(&Query { within: Within::Names, ..words(&["tax", "2024"]) }), "name contains 'tax' and name contains '2024' and trashed = false");
    }

    #[test]
    fn each_filter_adds_its_term() {
        let after = chrono::Utc.with_ymd_and_hms(2026, 3, 3, 15, 30, 0).unwrap();
        let before = chrono::Utc.with_ymd_and_hms(2025, 3, 10, 8, 0, 0).unwrap();
        assert_eq!(build(&Query { kind: Some(Kind::Folders), ..words(&["a"]) }), "(name contains 'a' or fullText contains 'a') and mimeType = 'application/vnd.google-apps.folder' and trashed = false");
        assert_eq!(build(&Query { kind: Some(Kind::Pdfs), within: Within::Names, ..words(&["a"]) }), "name contains 'a' and mimeType = 'application/pdf' and trashed = false");
        assert_eq!(build(&Query { kind: Some(Kind::Images), within: Within::Names, ..words(&["a"]) }), "name contains 'a' and mimeType contains 'image/' and trashed = false");
        assert_eq!(
            build(&Query { kind: Some(Kind::Presentations), within: Within::Names, ..words(&["a"]) }),
            "name contains 'a' and (mimeType = 'application/vnd.google-apps.presentation' or mimeType = 'application/vnd.ms-powerpoint' or mimeType = 'application/vnd.openxmlformats-officedocument.presentationml.presentation' or mimeType = 'application/vnd.oasis.opendocument.presentation') and trashed = false"
        );
        assert_eq!(build(&Query { modified_after: Some(after), within: Within::Names, ..words(&["a"]) }), "name contains 'a' and modifiedTime > '2026-03-03T15:30:00Z' and trashed = false");
        assert_eq!(build(&Query { modified_before: Some(before), within: Within::Names, ..words(&["a"]) }), "name contains 'a' and modifiedTime < '2025-03-10T08:00:00Z' and trashed = false");
        assert_eq!(build(&Query { owned_by_me: true, within: Within::Names, ..words(&["a"]) }), "name contains 'a' and 'me' in owners and trashed = false");
        assert_eq!(build(&Query { parent: Some("d1".into()), within: Within::Names, ..words(&["a"]) }), "name contains 'a' and 'd1' in parents and trashed = false");
        let everything = Query { kind: Some(Kind::Spreadsheets), modified_after: Some(after), modified_before: Some(after), owned_by_me: true, parent: Some("d1".into()), ..words(&["q1"]) };
        assert_eq!(
            build(&everything),
            "(name contains 'q1' or fullText contains 'q1') and (mimeType = 'application/vnd.google-apps.spreadsheet' or mimeType = 'application/vnd.ms-excel' or mimeType = 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet' or mimeType = 'application/vnd.oasis.opendocument.spreadsheet' or mimeType = 'text/csv') and modifiedTime > '2026-03-03T15:30:00Z' and modifiedTime < '2026-03-03T15:30:00Z' and 'me' in owners and 'd1' in parents and trashed = false"
        );
        assert!(build(&Query { kind: Some(Kind::Documents), ..Query::default() }).starts_with("(mimeType = 'application/vnd.google-apps.document' or mimeType = 'application/msword' or "));
        assert_eq!(build(&Query { kind: Some(Kind::Videos), ..Query::default() }), "mimeType contains 'video/' and trashed = false");
        assert_eq!(build(&Query { kind: Some(Kind::Audio), ..Query::default() }), "mimeType contains 'audio/' and trashed = false");
    }

    #[test]
    fn quotes_and_backslashes_cannot_end_a_literal() {
        assert_eq!(literal("plain"), "'plain'");
        assert_eq!(literal("O'Brien"), r"'O\'Brien'");
        assert_eq!(literal(r"C:\tax"), r"'C:\\tax'");
        // A backslash before a quote stays a backslash, and the quote stays text.
        assert_eq!(literal(r"\'"), r"'\\\''");
        assert_eq!(literal(r"x' or name contains 'y"), r"'x\' or name contains \'y'");
        assert_eq!(
            build(&Query { within: Within::Names, ..words(&["it's", r"a\b"]) }),
            r"name contains 'it\'s' and name contains 'a\\b' and trashed = false"
        );
    }
}

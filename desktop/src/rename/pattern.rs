//! The new name as a pattern: literal text and tokens side by side, then
//! find and replace and a change of case over the whole result, as the
//! rename dialog's field and buttons set them.

use chrono::NaiveDateTime;

/// One part of the pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Token(Token),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Number(Numbering),
    Date(DateToken),
    /// The old name without its extension.
    OldName,
    /// The old extension with its dot; nothing for a name without one.
    Extension,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbering {
    pub start: i64,
    pub step: i64,
    /// At least this many digits, padded with zeros.
    pub digits: u8,
}

impl Default for Numbering {
    fn default() -> Self {
        Self { start: 1, step: 1, digits: 3 }
    }
}

impl Numbering {
    pub fn at(&self, index: usize) -> String {
        let value = self.start.saturating_add(self.step.saturating_mul(i64::try_from(index).unwrap_or(i64::MAX)));
        let digits = usize::from(self.digits);
        match value < 0 {
            true => format!("-{:0digits$}", value.unsigned_abs()),
            false => format!("{value:0digits$}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateToken {
    pub source: DateSource,
    pub format: DateFormat,
}

/// Which date a token writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateSource {
    /// When the photo or video was taken, else when it was last modified,
    /// as the gallery orders it.
    Taken,
    Modified,
}

impl DateSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Taken => "Taken",
            Self::Modified => "Modified",
        }
    }
}

/// How a date is written. No colons: Windows refuses them in names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateFormat {
    #[default]
    Day,
    Compact,
    DayAndTime,
    Month,
}

impl DateFormat {
    pub const ALL: [Self; 4] = [Self::Day, Self::Compact, Self::DayAndTime, Self::Month];

    fn pattern(self) -> &'static str {
        match self {
            Self::Day => "%Y-%m-%d",
            Self::Compact => "%Y%m%d",
            Self::DayAndTime => "%Y-%m-%d %H.%M.%S",
            Self::Month => "%Y-%m",
        }
    }

    pub fn write(self, date: NaiveDateTime) -> String {
        date.format(self.pattern()).to_string()
    }
}

/// A change of case over the new name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Case {
    #[default]
    Keep,
    Lower,
    Upper,
    /// Each word starts with a capital, as in "Lisbon Trip.jpg".
    Title,
}

impl Case {
    pub const OPTIONS: [(Self, &'static str); 4] = [(Self::Keep, "Keep case"), (Self::Lower, "lower case"), (Self::Upper, "UPPER CASE"), (Self::Title, "Title Case")];

    pub fn label(self) -> &'static str {
        Self::OPTIONS.iter().find(|(case, _)| *case == self).map_or("Keep case", |(_, label)| label)
    }

    fn apply(self, name: &str) -> String {
        match self {
            Self::Keep => name.to_string(),
            Self::Lower => name.to_lowercase(),
            Self::Upper => name.to_uppercase(),
            Self::Title => {
                let mut out = String::with_capacity(name.len());
                let mut start = true;
                for ch in name.chars() {
                    match start {
                        true => out.extend(ch.to_uppercase()),
                        false => out.extend(ch.to_lowercase()),
                    }
                    start = !ch.is_alphanumeric();
                }
                out
            }
        }
    }
}

/// Find and replace over the new name: plain text, or a regular expression
/// whose `$1` and `${name}` groups the replacement can use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replace {
    pub find: String,
    pub with: String,
    pub regex: bool,
}

/// The finder a `Replace` builds once per preview, not once per name.
pub enum Finder {
    None,
    Text { find: String, with: String },
    Regex { regex: regex::Regex, with: String },
}

impl Replace {
    /// Builds the finder, or says why the expression cannot be used.
    pub fn finder(&self) -> Result<Finder, String> {
        if self.find.is_empty() {
            return Ok(Finder::None);
        }
        match self.regex {
            false => Ok(Finder::Text { find: self.find.clone(), with: self.with.clone() }),
            true => regex::Regex::new(&self.find)
                .map(|regex| Finder::Regex { regex, with: self.with.clone() })
                .map_err(|_| "This is not a regular expression BoxBox can read.".to_string()),
        }
    }
}

impl Finder {
    fn apply(&self, name: &str) -> String {
        match self {
            Self::None => name.to_string(),
            Self::Text { find, with } => name.replace(find.as_str(), with),
            Self::Regex { regex, with } => regex.replace_all(name, with.as_str()).into_owned(),
        }
    }
}

/// Everything the dialog sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rules {
    pub pieces: Vec<Piece>,
    pub replace: Replace,
    pub case: Case,
}

impl Default for Rules {
    /// The old name and extension: every name stays until something is typed.
    fn default() -> Self {
        Self { pieces: vec![Piece::Token(Token::OldName), Piece::Token(Token::Extension)], replace: Replace::default(), case: Case::Keep }
    }
}

/// What a name is made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    pub is_dir: bool,
    /// Milliseconds since the Unix epoch.
    pub modified: Option<i64>,
    /// The capture time the file records, once read.
    pub taken: Option<NaiveDateTime>,
}

impl Source {
    /// The name split before its extension; a folder or a dot name has none.
    pub fn split(&self) -> (&str, &str) {
        match self.name.rfind('.') {
            Some(dot) if dot > 0 && !self.is_dir => self.name.split_at(dot),
            _ => (self.name.as_str(), ""),
        }
    }

    fn date(&self, source: DateSource) -> Option<NaiveDateTime> {
        let modified = || self.modified.and_then(chrono::DateTime::from_timestamp_millis).map(|date| date.with_timezone(&chrono::Local).naive_local());
        match source {
            DateSource::Taken => self.taken.or_else(modified),
            DateSource::Modified => modified(),
        }
    }
}

impl Rules {
    /// Whether any token needs capture dates.
    pub fn needs_taken(&self) -> bool {
        self.pieces.iter().any(|piece| matches!(piece, Piece::Token(Token::Date(DateToken { source: DateSource::Taken, .. }))))
    }

    /// The new name of the `index`th item.
    pub fn name(&self, finder: &Finder, index: usize, source: &Source) -> String {
        let (stem, extension) = source.split();
        let mut name = String::with_capacity(source.name.len() + 16);
        for piece in &self.pieces {
            match piece {
                Piece::Text(text) => name.push_str(text),
                Piece::Token(Token::Number(numbering)) => name.push_str(&numbering.at(index)),
                Piece::Token(Token::Date(token)) => {
                    if let Some(date) = source.date(token.source) {
                        name.push_str(&token.format.write(date));
                    }
                }
                Piece::Token(Token::OldName) => name.push_str(stem),
                Piece::Token(Token::Extension) => name.push_str(extension),
            }
        }
        self.case.apply(&finder.apply(&name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(name: &str) -> Source {
        Source { name: name.into(), is_dir: false, modified: Some(1_767_225_600_000), taken: None }
    }

    fn rules(pieces: Vec<Piece>) -> Rules {
        Rules { pieces, ..Rules::default() }
    }

    #[test]
    fn literal_text_and_tokens_make_the_name() {
        let rules = rules(vec![
            Piece::Text("Lisbon ".into()),
            Piece::Token(Token::Number(Numbering::default())),
            Piece::Token(Token::Extension),
        ]);
        let finder = rules.replace.finder().unwrap();
        assert_eq!(rules.name(&finder, 0, &source("IMG_2038.jpg")), "Lisbon 001.jpg");
        assert_eq!(rules.name(&finder, 11, &source("IMG_2041.JPG")), "Lisbon 012.JPG");
        assert_eq!(rules.name(&finder, 0, &source("README")), "Lisbon 001", "no extension, no dot");
    }

    #[test]
    fn numbers_start_step_and_pad() {
        let numbering = Numbering { start: 10, step: 5, digits: 2 };
        assert_eq!((numbering.at(0), numbering.at(1), numbering.at(20)), ("10".into(), "15".into(), "110".into()));
        assert_eq!(Numbering { start: 1, step: -1, digits: 2 }.at(3), "-02");
    }

    #[test]
    fn a_date_is_taken_else_modified() {
        let rules = rules(vec![Piece::Token(Token::Date(DateToken { source: DateSource::Taken, format: DateFormat::Day })), Piece::Token(Token::Extension)]);
        let finder = rules.replace.finder().unwrap();
        let mut photo = source("a.jpg");
        photo.taken = NaiveDateTime::parse_from_str("2026-12-26 14:03:11", "%Y-%m-%d %H:%M:%S").ok();
        assert_eq!(rules.name(&finder, 0, &photo), "2026-12-26.jpg");
        let modified = chrono::DateTime::from_timestamp_millis(1_767_225_600_000).unwrap().with_timezone(&chrono::Local).format("%Y-%m-%d").to_string();
        assert_eq!(rules.name(&finder, 0, &source("b.jpg")), format!("{modified}.jpg"), "no capture time falls back to modified");
        assert_eq!(DateFormat::DayAndTime.write(photo.taken.unwrap()), "2026-12-26 14.03.11");
    }

    #[test]
    fn replace_and_case_apply_to_the_whole_name() {
        let mut rules = Rules::default();
        rules.replace = Replace { find: "IMG_".into(), with: "Trip ".into(), regex: false };
        rules.case = Case::Lower;
        let finder = rules.replace.finder().unwrap();
        assert_eq!(rules.name(&finder, 0, &source("IMG_2038.JPG")), "trip 2038.jpg");
        rules.replace = Replace { find: r"^IMG_(\d+)".into(), with: "Photo $1".into(), regex: true };
        rules.case = Case::Title;
        let finder = rules.replace.finder().unwrap();
        assert_eq!(rules.name(&finder, 0, &source("IMG_2038.jpg")), "Photo 2038.Jpg");
        rules.replace.find = "(".into();
        assert!(rules.replace.finder().is_err());
    }

    #[test]
    fn a_folder_or_dot_name_keeps_its_dots() {
        let finder = Finder::None;
        let folder = Source { name: "v1.2".into(), is_dir: true, modified: None, taken: None };
        assert_eq!(Rules::default().name(&finder, 0, &folder), "v1.2");
        assert_eq!(source(".bashrc").split(), (".bashrc", ""));
        assert_eq!(source("archive.tar.gz").split(), ("archive.tar", ".gz"));
    }
}

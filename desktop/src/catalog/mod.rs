//! What a catalog knows of files: their kind and capture date, the gallery's
//! queries and months, smart folders and collections. A paired server keeps
//! its own catalog (`docs/api-library.md`); this computer answers the same
//! questions from the system's index or a walk (`local/index/`). Parsed at
//! the boundary into these types, which the rest trusts.

pub mod results;
pub mod search;
pub mod store;

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::api::FileInfo;

/// What a file is, as the catalog sorts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Pdf,
    Document,
    Text,
    Archive,
    #[serde(other)]
    Other,
}

impl Kind {
    /// The kind a name suggests, for files no index has read.
    pub fn of_name(name: &str, is_dir: bool) -> Self {
        if is_dir {
            return Self::Folder;
        }
        match crate::format::Kind::of(name, false) {
            crate::format::Kind::Image => Self::Image,
            crate::format::Kind::Video => Self::Video,
            crate::format::Kind::Audio => Self::Audio,
            crate::format::Kind::Pdf => Self::Pdf,
            crate::format::Kind::Document | crate::format::Kind::Sheet | crate::format::Kind::Slides => Self::Document,
            crate::format::Kind::Code | crate::format::Kind::Script | crate::format::Kind::Text | crate::format::Kind::Config | crate::format::Kind::Web | crate::format::Kind::Data => Self::Text,
            crate::format::Kind::Archive | crate::format::Kind::Package | crate::format::Kind::Disc => Self::Archive,
            _ => Self::Other,
        }
    }
}

/// A file with what the catalog read from it: a search result, a gallery
/// photo, a smart folder's or a collection's item.
#[derive(Clone, Debug)]
pub struct Item {
    pub file: FileInfo,
    pub kind: Kind,
    /// What the gallery groups by: the capture time, else the modified
    /// time, as a wall clock without a zone.
    pub date: Option<NaiveDateTime>,
    /// The capture time the file itself records.
    pub taken: Option<NaiveDateTime>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireItem {
    #[serde(flatten)]
    file: FileInfo,
    #[serde(default)]
    kind: Option<Kind>,
    #[serde(default, deserialize_with = "wall_clock")]
    date: Option<NaiveDateTime>,
    #[serde(default, deserialize_with = "wall_clock")]
    taken_at: Option<NaiveDateTime>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    duration_ms: Option<u64>,
}

impl<'de> Deserialize<'de> for Item {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = WireItem::deserialize(deserializer)?;
        let kind = wire.kind.unwrap_or_else(|| Kind::of_name(&wire.file.name, wire.file.is_dir));
        Ok(Self { kind, date: wire.date, taken: wire.taken_at, width: wire.width, height: wire.height, duration_ms: wire.duration_ms, file: wire.file })
    }
}

impl Item {
    /// A file no index has read: its kind from its name, dated by its
    /// modified time.
    pub fn of_file(file: FileInfo) -> Self {
        let kind = Kind::of_name(&file.name, file.is_dir);
        let date = file.mod_time.and_then(local_clock);
        Self { file, kind, date, taken: None, width: None, height: None, duration_ms: None }
    }
}

/// Milliseconds since the epoch on this computer's clock.
pub fn local_clock(millis: i64) -> Option<NaiveDateTime> {
    chrono::DateTime::from_timestamp_millis(millis).map(|date| date.with_timezone(&chrono::Local).naive_local())
}

/// `2026-12-26T14:03:11`, with or without fractions or a zone; a zone is
/// dropped, as the server's wall clocks have none.
pub fn parse_wall_clock(text: &str) -> Option<NaiveDateTime> {
    if let Ok(date) = chrono::DateTime::parse_from_rfc3339(text) {
        return Some(date.naive_local());
    }
    NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").ok().or_else(|| NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S").ok())
}

fn wall_clock<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<NaiveDateTime>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.as_deref().and_then(parse_wall_clock))
}

/// Days a query keeps, by the date the gallery groups by or by modified time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DateRange {
    Days {
        #[serde(rename = "lastDays")]
        last_days: u32,
    },
    Between {
        #[serde(default, skip_serializing_if = "Option::is_none", with = "day")]
        from: Option<NaiveDate>,
        #[serde(default, skip_serializing_if = "Option::is_none", with = "day")]
        to: Option<NaiveDate>,
    },
}

/// A calendar day as the server writes it: `2026-12-31`.
mod day {
    use chrono::NaiveDate;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(day: &Option<NaiveDate>, serializer: S) -> Result<S::Ok, S::Error> {
        match day {
            Some(day) => serializer.serialize_str(&day.format("%Y-%m-%d").to_string()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<NaiveDate>, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?;
        Ok(text.filter(|text| !text.is_empty()).and_then(|text| NaiveDate::parse_from_str(&text, "%Y-%m-%d").ok()))
    }
}

impl DateRange {
    /// Whether `date` falls in the range, counted from `today`.
    pub fn holds(&self, date: NaiveDateTime, today: NaiveDate) -> bool {
        let day = date.date();
        match self {
            Self::Days { last_days } => today.signed_duration_since(day).num_days() < i64::from(*last_days) && day <= today,
            Self::Between { from, to } => from.is_none_or(|from| day >= from) && to.is_none_or(|to| day <= to),
        }
    }
}

/// A query of the catalog: what the gallery and a smart folder list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    /// Folders to list from; empty means every indexed folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<DateRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<DateRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_hidden: bool,
}

impl Query {
    /// Photos and videos, as the gallery's All shows them.
    pub fn media(kinds: &[Kind], scope: Vec<String>) -> Self {
        Self { kinds: kinds.to_vec(), scope, ..Self::default() }
    }

    /// Whether `item` answers this query's non-text filters (scope, kinds,
    /// hidden, extensions and dates), used when search already matched `text`.
    pub fn holds_filters(&self, item: &Item, today: NaiveDate) -> bool {
        let file = &item.file;
        let below = |scope: &String| file.path.strip_prefix(scope.as_str()).is_some_and(|rest| rest.starts_with('/'));
        (self.scope.is_empty() || self.scope.iter().any(below))
            && (self.kinds.is_empty() || self.kinds.contains(&item.kind))
            && (self.include_hidden || !file.is_hidden())
            && (self.extensions.is_empty() || self.extensions.iter().any(|extension| crate::local::sniff::extension(&file.name) == extension.to_lowercase()))
            && self.date.as_ref().is_none_or(|range| item.date.is_some_and(|date| range.holds(date, today)))
            && self.modified.as_ref().is_none_or(|range| file.mod_time.and_then(local_clock).is_some_and(|date| range.holds(date, today)))
    }

    /// Whether `item` answers this query by what is known of it here,
    /// for this computer's walk.
    pub fn holds(&self, item: &Item, today: NaiveDate) -> bool {
        self.holds_filters(item, today)
            && (self.text.trim().is_empty() || crate::search::Query::parse(&self.text).rank(&item.file.name).is_some())
    }
}

/// One page of a query, and where the next starts.
#[derive(Clone, Debug, Deserialize)]
pub struct Page {
    pub items: Vec<Item>,
    #[serde(default)]
    pub next: Option<String>,
}

/// A month on the gallery's rail, with how many files it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    pub year: i32,
    pub month: u32,
    pub count: usize,
}

#[derive(Deserialize)]
struct WireMonth {
    month: String,
    count: usize,
}

#[derive(Deserialize)]
pub(crate) struct Timeline {
    months: Vec<WireMonth>,
}

impl Timeline {
    /// The months newest first; one the server wrote another way is left out.
    pub fn months(self) -> Vec<Month> {
        let mut months: Vec<Month> = self
            .months
            .into_iter()
            .filter_map(|wire| {
                let (year, month) = wire.month.split_once('-')?;
                let (year, month) = (year.parse().ok()?, month.parse().ok()?);
                (1..=12).contains(&month).then_some(Month { year, month, count: wire.count })
            })
            .collect();
        months.sort_by(|left, right| (right.year, right.month).cmp(&(left.year, left.month)));
        months
    }
}

/// How far an indexed folder is read.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FolderState {
    Indexing {
        #[serde(default)]
        seen: u64,
    },
    Ready,
    Paused,
    Unavailable {
        #[serde(default)]
        reason: String,
    },
    #[serde(other)]
    Unknown,
}

impl FolderState {
    /// The state as Settings writes it, and whether it is a problem.
    pub fn word(&self) -> (String, bool) {
        match self {
            Self::Indexing { seen } if *seen > 0 => (format!("Indexing, {seen} found"), false),
            Self::Indexing { .. } => ("Indexing".into(), false),
            Self::Ready => ("Ready".into(), false),
            Self::Paused => ("Paused".into(), false),
            Self::Unavailable { reason } if reason.is_empty() => ("Unavailable".into(), true),
            Self::Unavailable { reason } => (format!("Unavailable: {reason}"), true),
            Self::Unknown => (String::new(), false),
        }
    }
}

/// An indexed folder an account can see, by its own path, for the gallery's
/// folder choice (`GET /api/v1/library/folders`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LibraryFolder {
    pub path: String,
    pub name: String,
    pub state: FolderState,
}

/// A saved query that updates as files change. A server says how many
/// files it holds and sends the first four as its cover; this computer
/// counts them when the Library opens, and keeps only the query.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartFolder {
    pub id: String,
    pub name: String,
    pub query: Query,
    #[serde(default, skip_serializing)]
    pub count: usize,
    #[serde(default, skip_serializing)]
    pub cover: Vec<Item>,
}

impl PartialEq for SmartFolder {
    fn eq(&self, other: &Self) -> bool {
        (&self.id, &self.name, &self.query) == (&other.id, &other.name, &other.query)
    }
}

/// Files someone picked, from any folder.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub name: String,
    /// Every item, those gone included.
    #[serde(default)]
    pub count: usize,
    /// Up to four items it holds, newest added first.
    #[serde(default)]
    pub cover: Vec<Item>,
}

/// A collection's items, and those gone or no longer open to the account.
#[derive(Clone, Debug, Deserialize)]
pub struct CollectionItems {
    pub items: Vec<Item>,
    #[serde(default)]
    pub missing: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_carries_what_the_catalog_read() {
        let body = r#"{"name":"IMG_2041.jpg","path":"home/Pictures/Lisbon/IMG_2041.jpg","size":3184211,"isDir":false,
            "modTime":"2026-12-27T09:12:44Z","permissions":"-rw-r--r--","mimeType":"image/jpeg","kind":"image",
            "date":"2026-12-26T14:03:11","takenAt":"2026-12-26T14:03:11","width":3000,"height":4000,"camera":"Google Pixel 9"}"#;
        let item: Item = serde_json::from_str(body).unwrap();
        assert_eq!(item.kind, Kind::Image);
        assert_eq!(item.file.path, "home/Pictures/Lisbon/IMG_2041.jpg");
        assert_eq!(item.date.unwrap().to_string(), "2026-12-26 14:03:11");
        assert_eq!((item.width, item.height), (Some(3000), Some(4000)));
        let bare: Item = serde_json::from_str(r#"{"name":"clip.webm","path":"m/clip.webm","size":1,"isDir":false,"kind":"hologram"}"#).unwrap();
        assert_eq!(bare.kind, Kind::Other, "an unknown kind is Other");
        assert!(bare.date.is_none());
    }

    #[test]
    fn a_query_writes_the_servers_shape() {
        let query = Query {
            kinds: vec![Kind::Image, Kind::Video],
            scope: vec!["home/Pictures".into()],
            date: Some(DateRange::Between { from: NaiveDate::from_ymd_opt(2026, 12, 1), to: NaiveDate::from_ymd_opt(2026, 12, 31) }),
            ..Query::default()
        };
        assert_eq!(serde_json::to_string(&query).unwrap(), r#"{"scope":["home/Pictures"],"kinds":["image","video"],"date":{"from":"2026-12-01","to":"2026-12-31"}}"#);
        let days: Query = serde_json::from_str(r#"{"date":{"lastDays":30}}"#).unwrap();
        assert_eq!(days.date, Some(DateRange::Days { last_days: 30 }));
    }

    #[test]
    fn library_folders_say_how_far_they_are_read() {
        let body = r#"{"folders":[{"path":"pictures","name":"pictures","state":{"kind":"ready"}},
            {"path":"docs","name":"docs","state":{"kind":"indexing","seen":4200}},
            {"path":"nas","name":"nas","state":{"kind":"unavailable","reason":"The folder is missing"}},
            {"path":"new","name":"new","state":{"kind":"sideways"}}]}"#;
        #[derive(Deserialize)]
        struct Folders {
            folders: Vec<LibraryFolder>,
        }
        let words: Vec<(String, bool)> = serde_json::from_str::<Folders>(body).unwrap().folders.iter().map(|folder| folder.state.word()).collect();
        assert_eq!(words, [("Ready".into(), false), ("Indexing, 4200 found".into(), false), ("Unavailable: The folder is missing".into(), true), (String::new(), false)]);
    }

    #[test]
    fn saved_items_carry_their_count_and_cover() {
        let body = r#"{"smartFolders":[{"id":"9f1c","name":"December photos","query":{"kinds":["image"]},"count":214,
            "cover":[{"name":"a.jpg","path":"home/a.jpg","size":1,"isDir":false,"kind":"image"}],"createdAt":"x","updatedAt":"y"}]}"#;
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Listed {
            smart_folders: Vec<SmartFolder>,
        }
        let folder = &serde_json::from_str::<Listed>(body).unwrap().smart_folders[0];
        assert_eq!((folder.count, folder.cover.len()), (214, 1));
        assert!(!serde_json::to_string(folder).unwrap().contains("cover"), "a saved query keeps no cover");
        let collection: Collection = serde_json::from_str(r#"{"id":"4be0","name":"Wedding picks","count":2}"#).unwrap();
        assert!(collection.cover.is_empty());
    }

    #[test]
    fn the_timeline_is_newest_first() {
        let timeline: Timeline = serde_json::from_str(r#"{"months":[{"month":"2026-11","count":88},{"month":"2026-12","count":214},{"month":"bad","count":1}]}"#).unwrap();
        assert_eq!(timeline.months(), [Month { year: 2026, month: 12, count: 214 }, Month { year: 2026, month: 11, count: 88 }]);
    }

    #[test]
    fn a_query_holds_what_this_computer_knows() {
        let file = |path: &str| FileInfo { name: path.rsplit('/').next().unwrap().into(), path: path.into(), size: 1, is_dir: false, hidden: crate::api::Hidden::No, mod_time: Some(1_767_225_600_000) };
        let today = NaiveDate::from_ymd_opt(2026, 1, 10).unwrap();
        let photo = Item::of_file(file("home/Pictures/a.jpg"));
        let query = Query::media(&[Kind::Image], vec!["home/Pictures".into()]);
        assert!(query.holds(&photo, today));
        assert!(!query.holds(&Item::of_file(file("home/Pictures/a.mp3")), today));
        assert!(!query.holds(&Item::of_file(file("home/Picturesque/a.jpg")), today), "a scope is a folder, not a prefix");
        let recent = Query { date: Some(DateRange::Days { last_days: 30 }), ..Query::default() };
        assert!(recent.holds(&photo, today));
        assert!(!recent.holds(&photo, NaiveDate::from_ymd_opt(2026, 6, 1).unwrap()));
        let named = Query { text: "a.j".into(), ..Query::default() };
        assert!(named.holds(&photo, today));
    }
}

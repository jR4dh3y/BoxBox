//! A Google Drive search as the person sets it up (`Filters`, in plain
//! words) and as an engine runs it (`Query`, a page at a time). Drive
//! answers from what it already knows: names, contents and metadata.

use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone, Utc};

use super::DriveFile;
use crate::api::FileInfo;

/// Where the words are looked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Within {
    #[default]
    NamesAndContents,
    Names,
}

impl Within {
    pub const OPTIONS: [Self; 2] = [Self::NamesAndContents, Self::Names];

    pub fn label(self) -> &'static str {
        match self {
            Self::NamesAndContents => "Names and contents",
            Self::Names => "Names only",
        }
    }
}

/// The kinds of file Drive's own type filter offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Folders,
    Documents,
    Spreadsheets,
    Presentations,
    Pdfs,
    Images,
    Videos,
    Audio,
}

impl Kind {
    pub const OPTIONS: [Self; 8] = [Self::Folders, Self::Documents, Self::Spreadsheets, Self::Presentations, Self::Pdfs, Self::Images, Self::Videos, Self::Audio];

    pub fn label(self) -> &'static str {
        match self {
            Self::Folders => "Folders",
            Self::Documents => "Documents",
            Self::Spreadsheets => "Spreadsheets",
            Self::Presentations => "Presentations",
            Self::Pdfs => "PDFs",
            Self::Images => "Images",
            Self::Videos => "Videos",
            Self::Audio => "Audio",
        }
    }
}

/// When the files last changed, counted back from the moment the search is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Modified {
    Today,
    Week,
    Month,
    Year,
    Older,
}

impl Modified {
    pub const OPTIONS: [Self; 5] = [Self::Today, Self::Week, Self::Month, Self::Year, Self::Older];

    /// The menu's words.
    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Week => "Last 7 days",
            Self::Month => "Last 30 days",
            Self::Year => "Last 12 months",
            Self::Older => "Over a year ago",
        }
    }

    /// The chip's words, which stand alone.
    pub fn chip(self) -> &'static str {
        match self {
            Self::Today => "Modified today",
            Self::Week => "Modified in the last 7 days",
            Self::Month => "Modified in the last 30 days",
            Self::Year => "Modified in the last 12 months",
            Self::Older => "Modified over a year ago",
        }
    }

    /// Changed after, and before, these moments.
    fn bounds(self, now: DateTime<Local>) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
        let ago = |days| Some((now - Duration::days(days)).with_timezone(&Utc));
        match self {
            // Local midnight; a day without one (a DST jump) starts at the first valid local instant.
            Self::Today => (Some(start_of_day(now.date_naive(), &Local).unwrap_or(now).with_timezone(&Utc)), None),
            Self::Week => (ago(7), None),
            Self::Month => (ago(30), None),
            Self::Year => (ago(365), None),
            Self::Older => (None, ago(365)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Owner {
    #[default]
    Anyone,
    Me,
}

impl Owner {
    pub const OPTIONS: [Self; 2] = [Self::Anyone, Self::Me];

    pub fn label(self) -> &'static str {
        match self {
            Self::Anyone => "Any owner",
            Self::Me => "Owned by me",
        }
    }
}

/// Where Drive looks. Drive's parent filter matches only the items directly
/// in a folder, so a folder search never reaches its subfolders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scope {
    #[default]
    Everywhere,
    ThisFolder,
}

impl Scope {
    pub const OPTIONS: [Self; 2] = [Self::Everywhere, Self::ThisFolder];

    pub fn label(self) -> &'static str {
        match self {
            Self::Everywhere => "All of Google Drive",
            Self::ThisFolder => "This folder only (not subfolders)",
        }
    }
}

/// What the person chose beside the words. The defaults narrow nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Filters {
    pub scope: Scope,
    pub within: Within,
    pub kind: Option<Kind>,
    pub modified: Option<Modified>,
    pub owner: Owner,
}

impl Filters {
    /// The engine's query for `text`, with `folder` the ID a folder-only
    /// search keeps to and `now` the moment the date filter counts from.
    pub fn query(&self, text: &str, folder: Option<&str>, now: DateTime<Local>) -> Query {
        let (modified_after, modified_before) = self.modified.map_or((None, None), |modified| modified.bounds(now));
        Query {
            words: text.split_whitespace().map(str::to_string).collect(),
            within: self.within,
            kind: self.kind,
            modified_after,
            modified_before,
            owned_by_me: self.owner == Owner::Me,
            parent: match self.scope {
                Scope::Everywhere => None,
                Scope::ThisFolder => folder.map(str::to_string),
            },
        }
    }
}

/// One search as an engine runs it: every word must match, and every filter
/// that is set. Trashed items never match.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Query {
    pub words: Vec<String>,
    pub within: Within,
    pub kind: Option<Kind>,
    pub modified_after: Option<DateTime<Utc>>,
    pub modified_before: Option<DateTime<Utc>>,
    pub owned_by_me: bool,
    /// Only what is directly in this folder, by its Drive ID.
    pub parent: Option<String>,
}

/// One page of an engine's matches, and where the next page starts.
pub(crate) struct Page {
    pub files: Vec<DriveFile>,
    pub next: Option<String>,
}

/// One page of results as BoxBox lists them, and where the next starts.
pub(crate) struct Results {
    pub items: Vec<FileInfo>,
    pub next: Option<String>,
}

/// The first valid instant of `date` in `tz`: local midnight, or the start of
/// a forward DST jump when midnight is skipped (as in Chile or Cuba).
fn start_of_day<Tz: TimeZone>(date: NaiveDate, tz: &Tz) -> Option<DateTime<Tz>> {
    let start = date.and_hms_opt(0, 0, 0)?;
    (0..24 * 60).find_map(|minutes| tz.from_local_datetime(&(start + Duration::minutes(minutes))).earliest())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, MappedLocalTime, NaiveDateTime};

    /// A time zone whose clock springs forward from 00:00 to 01:00 on one date.
    #[derive(Clone, Copy)]
    struct SkippedMidnight;

    impl TimeZone for SkippedMidnight {
        type Offset = FixedOffset;
        fn from_offset(offset: &Self::Offset) -> Self {
            let _ = offset;
            Self
        }
        fn offset_from_local_date(&self, _: &NaiveDate) -> MappedLocalTime<Self::Offset> {
            MappedLocalTime::Single(FixedOffset::west_opt(3 * 3600).unwrap())
        }
        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> MappedLocalTime<Self::Offset> {
            if local.time() < chrono::NaiveTime::from_hms_opt(1, 0, 0).unwrap() {
                MappedLocalTime::None
            } else {
                MappedLocalTime::Single(FixedOffset::west_opt(3 * 3600).unwrap())
            }
        }
        fn offset_from_utc_date(&self, _: &NaiveDate) -> Self::Offset {
            FixedOffset::west_opt(3 * 3600).unwrap()
        }
        fn offset_from_utc_datetime(&self, _: &NaiveDateTime) -> Self::Offset {
            FixedOffset::west_opt(3 * 3600).unwrap()
        }
    }

    #[test]
    fn skipped_midnight_starts_at_the_clock_jump() {
        let date = NaiveDate::from_ymd_opt(2026, 9, 6).unwrap();
        let started = start_of_day(date, &SkippedMidnight).unwrap();
        assert_eq!(started.naive_local(), date.and_hms_opt(1, 0, 0).unwrap());
    }

    #[test]
    fn filters_become_a_query_counted_from_now() {
        let now = Local.with_ymd_and_hms(2026, 3, 10, 15, 30, 0).unwrap();
        let utc = |time: DateTime<Local>| Some(time.with_timezone(&Utc));
        let plain = Filters::default().query("  tax   2024 ", Some("d1"), now);
        assert_eq!(plain, Query { words: vec!["tax".into(), "2024".into()], ..Query::default() }, "the folder is not used unless asked");
        let narrow = Filters { scope: Scope::ThisFolder, within: Within::Names, kind: Some(Kind::Pdfs), modified: Some(Modified::Week), owner: Owner::Me }.query("tax", Some("d1"), now);
        assert_eq!(narrow.parent.as_deref(), Some("d1"));
        assert_eq!((narrow.within, narrow.kind, narrow.owned_by_me), (Within::Names, Some(Kind::Pdfs), true));
        assert_eq!((narrow.modified_after, narrow.modified_before), (utc(now - Duration::days(7)), None));
        let at = |modified| Filters { modified: Some(modified), ..Filters::default() }.query("x", None, now);
        assert_eq!(at(Modified::Today).modified_after, utc(Local.with_ymd_and_hms(2026, 3, 10, 0, 0, 0).unwrap()));
        assert_eq!(at(Modified::Year).modified_after, utc(now - Duration::days(365)));
        assert_eq!((at(Modified::Older).modified_after, at(Modified::Older).modified_before), (None, utc(now - Duration::days(365))));
    }

    #[test]
    fn the_defaults_narrow_nothing_and_say_so() {
        let filters = Filters::default();
        assert_eq!((filters.scope.label(), filters.within.label(), filters.owner.label()), ("All of Google Drive", "Names and contents", "Any owner"));
        assert_eq!(Scope::ThisFolder.label(), "This folder only (not subfolders)");
        assert!(filters.kind.is_none() && filters.modified.is_none());
    }
}

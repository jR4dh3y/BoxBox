//! Items that share a name in one folder, as Drive allows. Neither is
//! renamed; each gets what tells it apart from the others.

use std::collections::HashMap;

/// What tells an item apart from others with its name in its folder, beside
/// its modified time and size, which the hint always shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Twin {
    /// Its owner, when the same-named items have different ones.
    pub owner: Option<String>,
    /// The end of its ID, when time, size and owner all match another's.
    pub id: Option<String>,
    /// Which of its modified time and size the hint shows first.
    pub lead: Lead,
}

/// The one of an item's modified time and size that differs from its
/// twins', when only one does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lead {
    Time,
    Size,
}

impl Twin {
    /// The small hint beside the name, what tells it apart first, since a
    /// tile shows only its start: "ID …a1b2 · Ann · 2 Jan 2026, 14:03 · 12 KB".
    pub(crate) fn hint(&self, item: &crate::api::FileInfo) -> String {
        let mut parts: Vec<String> = self.id.iter().map(|id| format!("ID …{id}")).chain(self.owner.clone()).collect();
        let mut facts = shown(item.mod_time, (!item.is_dir).then_some(item.size));
        if self.lead == Lead::Size {
            facts.reverse();
        }
        parts.extend(facts);
        parts.join(" · ")
    }
}

/// The modified time and a file's size as the hint shows them: to the
/// minute, and rounded.
fn shown(modified: Option<i64>, size: Option<u64>) -> Vec<String> {
    let mut parts = vec![crate::format::full_date(modified)];
    parts.extend(size.map(crate::format::file_size));
    parts
}

/// One listed item, as far as telling it apart goes.
pub(super) struct Entry<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub modified: Option<i64>,
    /// `None` for a folder, whose hint has no size.
    pub size: Option<u64>,
    pub owner: &'a str,
}

/// The shortest end of an ID shown.
const SHORT_ID: usize = 4;

/// Each item that shares its name with another, by ID.
pub(super) fn twins(entries: &[Entry<'_>]) -> HashMap<String, Twin> {
    let mut by_name: HashMap<&str, Vec<&Entry<'_>>> = HashMap::new();
    for entry in entries {
        by_name.entry(entry.name).or_default().push(entry);
    }
    let mut twins = HashMap::new();
    for group in by_name.values().filter(|group| group.len() > 1) {
        let owners_differ = group.iter().any(|entry| entry.owner != group[0].owner);
        // Compared as they read: two copies uploaded within a minute look alike.
        let hints: Vec<Vec<String>> = group.iter().map(|entry| shown(entry.modified, entry.size)).collect();
        for (entry, hint) in group.iter().zip(&hints) {
            let alike: Vec<&str> = group
                .iter()
                .zip(&hints)
                .filter(|(other, other_hint)| other.id != entry.id && *other_hint == hint && other.owner == entry.owner)
                .map(|(other, _)| other.id)
                .collect();
            let owner = owners_differ.then(|| entry.owner.to_string()).filter(|owner| !owner.is_empty());
            let id = (!alike.is_empty()).then(|| short_id(entry.id, &alike));
            // The size leads when every twin reads the same time.
            let same_time = hints.iter().all(|other| other[0] == hint[0]);
            let lead = if same_time && entry.size.is_some() { Lead::Size } else { Lead::Time };
            twins.insert(entry.id.to_string(), Twin { owner, id, lead });
        }
    }
    twins
}

/// The shortest end of `id`, from `SHORT_ID` characters, that no ID in `others` ends in.
fn short_id(id: &str, others: &[&str]) -> String {
    // Drive IDs are ASCII, so every byte is a character boundary.
    (SHORT_ID.min(id.len())..=id.len())
        .map(|length| &id[id.len() - length..])
        .find(|end| !others.iter().any(|other| other.ends_with(end)))
        .unwrap_or(id)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2 Jan 2026, 03:04:05 UTC.
    const MINUTE: i64 = 1_767_323_045_000;

    fn entry<'a>(id: &'a str, name: &'a str, modified: i64, size: u64, owner: &'a str) -> Entry<'a> {
        Entry { id, name, modified: Some(modified), size: Some(size), owner }
    }

    #[test]
    fn same_names_get_what_tells_them_apart() {
        let entries = [
            entry("aaaa1111", "report.pdf", 1, 10, "Ann"),
            entry("bbbb2222", "report.pdf", 1 + 60_000, 10, "Ann"),
            entry("cccc3333", "notes.txt", 1, 10, "Ann"),
            entry("dddd4444", "plan.pdf", 1, 10, "Ann"),
            entry("eeee4444", "plan.pdf", 1, 10, "Bo"),
            entry("ffff9999", "copy.txt", 1, 10, "Ann"),
            entry("gggg9999", "copy.txt", 1, 10, "Ann"),
        ];
        let twins = twins(&entries);
        assert_eq!(twins["aaaa1111"], Twin { owner: None, id: None, lead: Lead::Time }, "the time tells them apart");
        assert!(!twins.contains_key("cccc3333"), "a name of its own needs no hint");
        assert_eq!(twins["eeee4444"], Twin { owner: Some("Bo".into()), id: None, lead: Lead::Size }, "the owner differs");
        assert_eq!(twins["dddd4444"].owner.as_deref(), Some("Ann"));
        // Everything matches, and the last four letters too, so the end grows.
        assert_eq!(twins["ffff9999"], Twin { owner: None, id: Some("f9999".into()), lead: Lead::Size });
        assert_eq!(twins["gggg9999"].id.as_deref(), Some("g9999"));
    }

    #[test]
    fn copies_that_read_alike_get_their_ids() {
        // Two uploads of one file 20 seconds apart, and two sizes that both read 1.91 MB.
        let entries = [
            entry("upload-1", "scan.pdf", MINUTE, 2_000_000, "Ann"),
            entry("upload-2", "scan.pdf", MINUTE + 20_000, 2_000_000, "Ann"),
            entry("photo-1", "photo.jpg", MINUTE, 2_000_000, "Ann"),
            entry("photo-2", "photo.jpg", MINUTE, 2_000_100, "Ann"),
        ];
        let found = twins(&entries);
        for id in ["upload-1", "upload-2", "photo-1", "photo-2"] {
            assert_eq!(found[id].id.as_deref(), Some(&id[id.len() - 4..]), "{id}");
        }
        let file = |entry: &Entry<'_>| crate::api::FileInfo { name: entry.name.into(), path: format!("my-drive/{}", entry.id), size: entry.size.unwrap(), is_dir: false, hidden: crate::api::Hidden::No, mod_time: entry.modified };
        let hints: Vec<String> = entries.iter().map(|entry| found[entry.id].hint(&file(entry))).collect();
        assert_ne!(hints[0], hints[1]);
        assert!(hints[0].starts_with("ID …ad-1 · ") && hints[1].starts_with("ID …ad-2 · "), "{hints:?}");
        // A folder's hint has no size, so a folder and a file of its name differ by that.
        let folder = Entry { id: "folder-1", name: "photo.jpg", modified: Some(MINUTE), size: None, owner: "Ann" };
        let mixed = twins(&[folder, entry("photo-1", "photo.jpg", MINUTE, 0, "Ann")]);
        assert_eq!((mixed["folder-1"].id.as_deref(), mixed["photo-1"].id.as_deref()), (None, None));
    }

    #[test]
    fn the_hint_leads_with_what_tells_it_apart() {
        let item = crate::api::FileInfo { name: "a".into(), path: "my-drive/x".into(), size: 2048, is_dir: false, hidden: crate::api::Hidden::No, mod_time: Some(MINUTE) };
        let twin = |owner: Option<&str>, id: Option<&str>, lead| Twin { owner: owner.map(Into::into), id: id.map(Into::into), lead };
        let time = crate::format::full_date(Some(MINUTE));
        assert_eq!(twin(Some("Bo"), Some("a1b2"), Lead::Time).hint(&item), format!("ID …a1b2 · Bo · {time} · 2 KB"));
        assert_eq!(twin(Some("Bo"), None, Lead::Size).hint(&item), format!("Bo · 2 KB · {time}"));
        assert_eq!(twin(None, None, Lead::Size).hint(&item), format!("2 KB · {time}"), "the same time: the size first");
        assert_eq!(twin(None, None, Lead::Time).hint(&item), format!("{time} · 2 KB"));

        // Worked out from the folder: time first where it differs, size where only it does.
        let found = twins(&[entry("one", "a.pdf", MINUTE, 10, "Ann"), entry("two", "a.pdf", MINUTE, 5_000, "Ann"), entry("three", "b.pdf", MINUTE, 10, "Ann"), entry("four", "b.pdf", MINUTE + 120_000, 10, "Ann")]);
        assert_eq!((found["one"].lead, found["three"].lead), (Lead::Size, Lead::Time));
    }
}

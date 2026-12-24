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
}

impl Twin {
    /// The small hint beside the name: "2 Jan 2026, 14:03 · 12 KB · Ann · ID …a1b2".
    pub(crate) fn hint(&self, item: &crate::api::FileInfo) -> String {
        let mut parts = vec![crate::format::full_date(item.mod_time)];
        if !item.is_dir {
            parts.push(crate::format::file_size(item.size));
        }
        parts.extend(self.owner.clone());
        parts.extend(self.id.as_ref().map(|id| format!("ID …{id}")));
        parts.join(" · ")
    }
}

/// One listed item, as far as telling it apart goes.
pub(super) struct Entry<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub modified: Option<i64>,
    pub size: u64,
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
        for entry in group {
            let alike: Vec<&str> = group
                .iter()
                .filter(|other| other.id != entry.id && other.modified == entry.modified && other.size == entry.size && other.owner == entry.owner)
                .map(|other| other.id)
                .collect();
            let owner = owners_differ.then(|| entry.owner.to_string()).filter(|owner| !owner.is_empty());
            let id = (!alike.is_empty()).then(|| short_id(entry.id, &alike));
            twins.insert(entry.id.to_string(), Twin { owner, id });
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

    fn entry<'a>(id: &'a str, name: &'a str, modified: i64, size: u64, owner: &'a str) -> Entry<'a> {
        Entry { id, name, modified: Some(modified), size, owner }
    }

    #[test]
    fn same_names_get_what_tells_them_apart() {
        let entries = [
            entry("aaaa1111", "report.pdf", 1, 10, "Ann"),
            entry("bbbb2222", "report.pdf", 2, 10, "Ann"),
            entry("cccc3333", "notes.txt", 1, 10, "Ann"),
            entry("dddd4444", "plan.pdf", 1, 10, "Ann"),
            entry("eeee4444", "plan.pdf", 1, 10, "Bo"),
            entry("ffff9999", "copy.txt", 1, 10, "Ann"),
            entry("gggg9999", "copy.txt", 1, 10, "Ann"),
        ];
        let twins = twins(&entries);
        assert_eq!(twins["aaaa1111"], Twin { owner: None, id: None }, "the time tells them apart");
        assert!(!twins.contains_key("cccc3333"), "a name of its own needs no hint");
        assert_eq!(twins["eeee4444"], Twin { owner: Some("Bo".into()), id: None }, "the owner differs");
        assert_eq!(twins["dddd4444"].owner.as_deref(), Some("Ann"));
        // Everything matches, and the last four letters too, so the end grows.
        assert_eq!(twins["ffff9999"], Twin { owner: None, id: Some("f9999".into()) });
        assert_eq!(twins["gggg9999"].id.as_deref(), Some("g9999"));
    }

    #[test]
    fn the_hint_names_time_size_owner_and_id() {
        let item = crate::api::FileInfo { name: "a".into(), path: "my-drive/x".into(), size: 2048, is_dir: false, hidden: crate::api::Hidden::No, mod_time: None };
        let twin = Twin { owner: Some("Bo".into()), id: Some("a1b2".into()) };
        assert_eq!(twin.hint(&item), "— · 2 KB · Bo · ID …a1b2");
    }
}

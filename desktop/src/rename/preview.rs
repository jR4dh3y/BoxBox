//! Every new name before anything changes, with what stops it: a name
//! another item keeps, two items meeting at one name, a name the system
//! refuses, and a word for an extension that does not match the contents.
//! A name another item of the batch gives up is free, so swaps and shifted
//! numbers work, as they do on a server.

use std::collections::{HashMap, HashSet};

use super::pattern::{Finder, Rules, Source};

/// One item to rename, with what is known of it so far.
#[derive(Clone, Debug)]
pub struct Item {
    pub path: String,
    pub source: Source,
    /// What its first bytes say it is, once read.
    pub content: Option<Content>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    /// How the type reads in a sentence, such as "a JPEG image".
    pub name: String,
    /// Its usual extensions, best first.
    pub extensions: Vec<String>,
}

impl Item {
    /// The folder the item is in, which keeps it.
    pub fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(folder, _)| folder)
    }
}

/// Why an item is not renamed, or the word shown beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Another entry keeps the name.
    Taken,
    /// Two items would get the same name.
    Duplicate,
    /// The system refuses the name, with why.
    Invalid(String),
    /// The account cannot rename it, as a server says.
    Denied,
    /// It is gone.
    Missing,
    /// The extension names another type than the contents: "a JPEG image".
    Mismatch(String),
}

/// How a problem's word is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Danger,
    Warning,
}

impl Problem {
    pub fn word(&self) -> String {
        match self {
            Self::Taken => "Name taken".into(),
            Self::Duplicate => "Same as another".into(),
            Self::Invalid(_) => "Invalid".into(),
            Self::Denied => "Not allowed".into(),
            Self::Missing => "Gone".into(),
            Self::Mismatch(name) => crate::local::sniff::problem(name),
        }
    }

    /// The reason behind the word, for its tooltip.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Invalid(reason) => Some(reason),
            _ => None,
        }
    }

    /// Whether it keeps the item from being renamed. A mismatch only warns.
    pub fn blocks(&self) -> bool {
        !matches!(self, Self::Mismatch(_))
    }

    pub fn tone(&self) -> Tone {
        if self.blocks() { Tone::Danger } else { Tone::Warning }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: String,
    pub old: String,
    pub new: String,
    pub problem: Option<Problem>,
}

impl Row {
    /// Whether Rename changes this item.
    pub fn renames(&self) -> bool {
        self.new != self.old && !self.problem.as_ref().is_some_and(Problem::blocks)
    }
}

/// What the dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub rows: Vec<Row>,
    /// Why the pattern itself cannot be used, as a regular expression that
    /// does not parse; then nothing is renamed.
    pub broken: Option<String>,
}

impl Preview {
    pub fn renames(&self) -> usize {
        if self.broken.is_some() || self.rows.iter().any(|row| row.problem.as_ref().is_some_and(Problem::blocks)) {
            return 0;
        }
        self.rows.iter().filter(|row| row.renames()).count()
    }

    /// The moves Rename sends, as (path, new name), in the batch's order.
    pub fn moves(&self) -> Vec<(String, String)> {
        if self.broken.is_some() || self.rows.iter().any(|row| row.problem.as_ref().is_some_and(Problem::blocks)) {
            return Vec::new();
        }
        self.rows.iter().filter(|row| row.renames()).map(|row| (row.path.clone(), row.new.clone())).collect()
    }

    /// The footer's sentence: what is wrong, by kind when there is one kind,
    /// else how many rows have a problem.
    pub fn summary(&self) -> Option<(String, Tone)> {
        if let Some(broken) = &self.broken {
            return Some((broken.clone(), Tone::Danger));
        }
        let problems: Vec<&Problem> = self.rows.iter().filter_map(|row| row.problem.as_ref()).collect();
        let first = problems.first()?;
        let tone = if problems.iter().any(|problem| problem.blocks()) { Tone::Danger } else { Tone::Warning };
        let same = problems.iter().all(|problem| std::mem::discriminant(*problem) == std::mem::discriminant(*first));
        let count = problems.len();
        let one = count == 1;
        let text = match (same, first) {
            (true, Problem::Taken) if one => "1 name is taken".to_string(),
            (true, Problem::Taken) => format!("{count} names are taken"),
            (true, Problem::Duplicate) => format!("{count} names are the same"),
            (true, Problem::Invalid(_)) if one => "1 name cannot be used".to_string(),
            (true, Problem::Invalid(_)) => format!("{count} names cannot be used"),
            (true, Problem::Denied) if one => "1 item cannot be renamed here".to_string(),
            (true, Problem::Denied) => format!("{count} items cannot be renamed here"),
            (true, Problem::Missing) if one => "1 item is gone".to_string(),
            (true, Problem::Missing) => format!("{count} items are gone"),
            (true, Problem::Mismatch(_)) if one => "1 extension does not match its contents".to_string(),
            (true, Problem::Mismatch(_)) => format!("{count} extensions do not match their contents"),
            (false, _) => format!("{count} problems"),
        };
        Some((text, tone))
    }
}

/// The names in each folder the batch touches, as last listed; a folder
/// left out is not checked here, as a server checks it itself.
pub type Siblings = HashMap<String, HashSet<String>>;

/// How names compare where the items live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names {
    /// Linux filesystems and servers: `a.txt` and `A.txt` are two names.
    Exact,
    /// Windows: one name.
    IgnoreCase,
}

impl Names {
    fn key(self, name: &str) -> String {
        match self {
            Self::Exact => name.to_string(),
            Self::IgnoreCase => name.to_lowercase(),
        }
    }
}

/// The preview of `rules` over `items`, in their order. `checked` holds what
/// the provider itself said of some items, such as a server's dry run, and
/// `validate` says why the system refuses a name.
pub fn preview(items: &[Item], rules: &Rules, siblings: &Siblings, names: Names, checked: &HashMap<String, Problem>, validate: &dyn Fn(&str) -> Option<String>) -> Preview {
    let finder = match rules.replace.finder() {
        Ok(finder) => finder,
        Err(broken) => {
            let rows = items.iter().map(|item| Row { path: item.path.clone(), old: item.source.name.clone(), new: item.source.name.clone(), problem: None }).collect();
            return Preview { rows, broken: Some(broken) };
        }
    };
    let mut rows: Vec<Row> = items.iter().enumerate().map(|(index, item)| row(rules, &finder, index, item, validate, checked)).collect();
    mark_duplicates(items, &mut rows, names);
    mark_taken(items, &mut rows, siblings, names);
    for (item, row) in items.iter().zip(&mut rows) {
        if row.problem.is_none() {
            if let Some(content) = &item.content {
                if crate::local::sniff::mismatched(&row.new, &content.extensions) {
                    row.problem = Some(Problem::Mismatch(content.name.clone()));
                }
            }
        }
    }
    Preview { rows, broken: None }
}

fn row(rules: &Rules, finder: &Finder, index: usize, item: &Item, validate: &dyn Fn(&str) -> Option<String>, checked: &HashMap<String, Problem>) -> Row {
    let new = rules.name(finder, index, &item.source);
    let problem = match checked.get(&item.path) {
        Some(problem) => Some(problem.clone()),
        None if new == item.source.name => None,
        None => validate(&new).map(Problem::Invalid),
    };
    Row { path: item.path.clone(), old: item.source.name.clone(), new, problem }
}

/// Two items of one folder ending at one name: both are marked, unless one
/// of them keeps its own name, which then holds it.
fn mark_duplicates(items: &[Item], rows: &mut [Row], names: Names) {
    let mut ends: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (index, (item, row)) in items.iter().zip(rows.iter()).enumerate() {
        let end = if row.renames() { &row.new } else { &row.old };
        ends.entry((item.folder().to_string(), names.key(end))).or_default().push(index);
    }
    for meeting in ends.values().filter(|meeting| meeting.len() > 1) {
        for &index in meeting {
            if rows[index].renames() {
                rows[index].problem = Some(Problem::Duplicate);
            }
        }
    }
}

/// A name another entry keeps. An item that stays where it is keeps its
/// name, which may stop another; so this runs until nothing changes.
fn mark_taken(items: &[Item], rows: &mut [Row], siblings: &Siblings, names: Names) {
    loop {
        let given_up: HashSet<(String, String)> = items
            .iter()
            .zip(rows.iter())
            .filter(|(_, row)| row.renames())
            .map(|(item, row)| (item.folder().to_string(), names.key(&row.old)))
            .collect();
        let mut changed = false;
        for (item, row) in items.iter().zip(rows.iter_mut()) {
            if !row.renames() {
                continue;
            }
            let folder = item.folder();
            let key = names.key(&row.new);
            let kept_by_sibling = siblings.get(folder).is_some_and(|listed| listed.iter().any(|name| names.key(name) == key));
            if kept_by_sibling && !given_up.contains(&(folder.to_string(), key)) {
                row.problem = Some(Problem::Taken);
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pattern::{Numbering, Piece, Replace, Token};
    use super::*;

    fn item(path: &str) -> Item {
        let name = path.rsplit('/').next().unwrap().to_string();
        Item { path: path.into(), source: Source { name, is_dir: false, modified: None, taken: None }, content: None }
    }

    fn numbered(prefix: &str) -> Rules {
        Rules { pieces: vec![Piece::Text(prefix.into()), Piece::Token(Token::Number(Numbering::default())), Piece::Token(Token::Extension)], ..Rules::default() }
    }

    fn siblings(folder: &str, names: &[&str]) -> Siblings {
        HashMap::from([(folder.to_string(), names.iter().map(|name| name.to_string()).collect())])
    }

    fn none(_: &str) -> Option<String> {
        None
    }

    fn words(preview: &Preview) -> Vec<Option<String>> {
        preview.rows.iter().map(|row| row.problem.as_ref().map(Problem::word)).collect()
    }

    #[test]
    fn the_mockup_batch_flags_what_it_should() {
        let mut items: Vec<Item> = ["IMG_2038.jpg", "IMG_2041.jpg", "IMG_2044.png", "VID_2033.mp4", "notes.txt"].iter().map(|name| item(&format!("home/Pictures/{name}"))).collect();
        items[2].content = Some(Content { name: "a JPEG image".into(), extensions: vec!["jpg".into(), "jpeg".into()] });
        let listed = siblings("home/Pictures", &["IMG_2038.jpg", "IMG_2041.jpg", "IMG_2044.png", "VID_2033.mp4", "notes.txt", "Lisbon 005.txt"]);
        let preview = preview(&items, &numbered("Lisbon "), &listed, Names::Exact, &HashMap::new(), &none);
        let new: Vec<&str> = preview.rows.iter().map(|row| row.new.as_str()).collect();
        assert_eq!(new, ["Lisbon 001.jpg", "Lisbon 002.jpg", "Lisbon 003.png", "Lisbon 004.mp4", "Lisbon 005.txt"]);
        assert_eq!(words(&preview), [None, None, Some("Is a JPEG".into()), None, Some("Name taken".into())]);
        assert_eq!(preview.renames(), 0);
        assert!(preview.moves().is_empty());
        assert_eq!(preview.summary().unwrap().0, "2 problems");
    }

    #[test]
    fn swapping_and_shifting_names_is_free() {
        let items = vec![item("a/1.txt"), item("a/2.txt")];
        let swap = Rules { replace: Replace { find: r"^(\d)".into(), with: "x$1".into(), regex: true }, ..Rules::default() };
        let listed = siblings("a", &["1.txt", "2.txt", "x1.txt"]);
        // x1.txt is taken by an item outside the batch.
        let blocked = preview(&items, &swap, &listed, Names::Exact, &HashMap::new(), &none);
        assert_eq!(words(&blocked), [Some("Name taken".into()), None]);
        // Shifting 1→2 and 2→3: 2.txt is given up by the second item.
        let shift = Rules { pieces: vec![Piece::Token(Token::Number(Numbering { start: 2, step: 1, digits: 1 })), Piece::Token(Token::Extension)], ..Rules::default() };
        let shifted = preview(&items, &shift, &siblings("a", &["1.txt", "2.txt"]), Names::Exact, &HashMap::new(), &none);
        assert_eq!(words(&shifted), [None, None]);
        assert_eq!(shifted.moves(), [("a/1.txt".to_string(), "2.txt".to_string()), ("a/2.txt".to_string(), "3.txt".to_string())]);
    }

    #[test]
    fn an_item_that_stays_holds_its_name() {
        // b cannot move (c.txt is kept by an outsider), so a may not take b's name.
        let items = vec![item("f/a.txt"), item("f/b.txt")];
        let mut rows = vec![
            Row { path: items[0].path.clone(), old: "a.txt".into(), new: "b.txt".into(), problem: None },
            Row { path: items[1].path.clone(), old: "b.txt".into(), new: "c.txt".into(), problem: None },
        ];
        mark_taken(&items, &mut rows, &siblings("f", &["a.txt", "b.txt", "c.txt"]), Names::Exact);
        let preview = Preview { rows, broken: None };
        assert_eq!(words(&preview), [Some("Name taken".into()), Some("Name taken".into())]);
        assert_eq!(preview.renames(), 0);
    }

    #[test]
    fn a_name_the_system_refuses_is_invalid() {
        let items = vec![item("f/a.txt")];
        let empty = Rules { pieces: Vec::new(), ..Rules::default() };
        let refuse = |name: &str| name.is_empty().then(|| "Enter a name.".to_string());
        let preview = preview(&items, &empty, &HashMap::new(), Names::Exact, &HashMap::new(), &refuse);
        assert_eq!(words(&preview), [Some("Invalid".into())]);
        assert_eq!(preview.rows[0].problem.as_ref().and_then(Problem::reason), Some("Enter a name."));
    }

    #[test]
    fn two_items_meeting_at_one_name_are_both_marked() {
        let items = vec![item("p/one.jpg"), item("p/two.jpg"), item("q/three.jpg")];
        let fixed = Rules { pieces: vec![Piece::Text("same".into()), Piece::Token(Token::Extension)], ..Rules::default() };
        let preview = preview(&items, &fixed, &HashMap::new(), Names::Exact, &HashMap::new(), &none);
        assert_eq!(words(&preview), [Some("Same as another".into()), Some("Same as another".into()), None], "another folder is another name");
        assert_eq!(preview.summary().unwrap().0, "2 names are the same");
    }

    #[test]
    fn case_matters_only_where_names_ignore_it() {
        let items = vec![item("w/A.txt"), item("w/b.txt")];
        let upper = Rules { case: super::super::pattern::Case::Upper, ..Rules::default() };
        let listed = siblings("w", &["A.txt", "b.txt", "B.TXT"]);
        assert_eq!(words(&preview(&items, &upper, &listed, Names::Exact, &HashMap::new(), &none)), [None, Some("Name taken".into())]);
        let windows = siblings("w", &["A.txt", "b.txt"]);
        let preview = preview(&items, &upper, &windows, Names::IgnoreCase, &HashMap::new(), &none);
        assert_eq!(words(&preview), [None, None], "b.txt gives up its own name to B.TXT");
        assert_eq!(preview.renames(), 2);
    }

    #[test]
    fn a_broken_expression_renames_nothing() {
        let items = vec![item("a/x.txt")];
        let rules = Rules { replace: Replace { find: "[".into(), with: String::new(), regex: true }, ..Rules::default() };
        let preview = preview(&items, &rules, &HashMap::new(), Names::Exact, &HashMap::new(), &none);
        assert_eq!(preview.renames(), 0);
        assert!(preview.summary().is_some_and(|(_, tone)| tone == Tone::Danger));
    }

    #[test]
    fn what_the_provider_said_wins() {
        let items = vec![item("s/a.txt")];
        let checked = HashMap::from([("s/a.txt".to_string(), Problem::Denied)]);
        let preview = preview(&items, &numbered("n"), &HashMap::new(), Names::Exact, &checked, &none);
        assert_eq!(words(&preview), [Some("Not allowed".into())]);
        assert_eq!(preview.renames(), 0);
    }
}

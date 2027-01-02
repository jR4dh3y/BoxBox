//! Renaming many items at once, as Thunar's bulk renamer does: a pattern
//! of text and tokens, a preview that catches collisions and misnamed
//! contents before anything changes, and a batch that renames every item
//! or none where the provider can promise that.

pub mod pattern;
pub mod preview;

use std::collections::HashMap;

use serde::Deserialize;

use preview::Problem;

/// How a provider renames a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Batch {
    /// Every item or none: this computer, through temporary names, and a
    /// server, which does the same on its side.
    AllOrNothing,
    /// One after another, as a bucket copies each key: one that fails
    /// stops the rest, and those before it keep their new names.
    OneByOne,
}

impl Batch {
    pub fn of(capabilities: &crate::api::Capabilities) -> Self {
        if capabilities.copy_then_delete { Self::OneByOne } else { Self::AllOrNothing }
    }
}

/// A server refused the batch (`409`): nothing was renamed, and each item
/// it names says why.
#[derive(Debug)]
pub struct Refused(pub HashMap<String, Problem>);

impl std::fmt::Display for Refused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Nothing was renamed: the server refused {} of the names", self.0.len())
    }
}

impl std::error::Error for Refused {}

/// A one-by-one batch stopped: the moves made before it, and why.
#[derive(Debug)]
pub struct Partial {
    pub done: Vec<(String, String)>,
    pub reason: String,
}

impl std::fmt::Display for Partial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Renamed {} of the items, then stopped: {}", self.done.len(), self.reason)
    }
}

impl std::error::Error for Partial {}

/// A server batch stopped during apply: `remaining` lists any items that could
/// not be restored (`(original_path, current_path)`), and `message` explains
/// what happened.
#[derive(Debug, PartialEq, Eq)]
pub struct Stopped {
    pub remaining: Vec<(String, String)>,
    pub message: String,
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.remaining.is_empty() {
            return write!(formatter, "{}", self.message);
        }
        let paths: Vec<String> = self
            .remaining
            .iter()
            .map(|(old, current)| format!("{old} -> {current}"))
            .collect();
        write!(formatter, "{} Remaining paths: {}", self.message, paths.join(", "))
    }
}

impl std::error::Error for Stopped {}

/// `POST /api/v1/rename`'s per-item word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ready,
    Renamed,
    Unchanged,
    Taken,
    Duplicate,
    Invalid,
    Denied,
    Missing,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemStatus {
    pub path: String,
    #[serde(default)]
    pub new_path: String,
    pub status: Status,
    #[serde(default)]
    pub message: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Answer {
    pub items: Vec<ItemStatus>,
    #[serde(default)]
    pub renamed: usize,
}

impl Answer {
    /// What blocks each item, by path; items that would rename are left out.
    pub fn problems(&self) -> HashMap<String, Problem> {
        self.items
            .iter()
            .filter_map(|item| {
                let problem = match item.status {
                    Status::Taken => Problem::Taken,
                    Status::Duplicate => Problem::Duplicate,
                    Status::Invalid => Problem::Invalid(if item.message.is_empty() { "The server cannot use this name.".into() } else { item.message.clone() }),
                    Status::Denied => Problem::Denied,
                    Status::Missing => Problem::Missing,
                    Status::Ready | Status::Renamed | Status::Unchanged | Status::Failed | Status::Unknown => return None,
                };
                Some((item.path.clone(), problem))
            })
            .collect()
    }

    /// Runtime failure details when the server stopped during apply (`Status::Failed`),
    /// preserving any remaining paths that could not be restored.
    pub fn stopped(&self) -> Option<Stopped> {
        let failed: Vec<&ItemStatus> =
            self.items.iter().filter(|item| item.status == Status::Failed).collect();
        if failed.is_empty() {
            return None;
        }
        let remaining: Vec<(String, String)> = failed
            .iter()
            .filter(|item| !item.new_path.is_empty() && item.new_path != item.path)
            .map(|item| (item.path.clone(), item.new_path.clone()))
            .collect();
        let message = failed
            .iter()
            .find(|item| {
                !item.message.is_empty()
                    && (item.new_path.is_empty() || item.new_path == item.path)
            })
            .or_else(|| failed.iter().find(|item| !item.message.is_empty()))
            .map(|item| item.message.clone())
            .unwrap_or_else(|| {
                if remaining.is_empty() {
                    "Renaming stopped, and every item kept its old name.".into()
                } else {
                    "Renaming stopped, and some items could not be restored to their old names.".into()
                }
            });
        Some(Stopped { remaining, message })
    }
}

/// `POST /api/v1/content-types`: what each file's first bytes are.
#[derive(Clone, Debug, Deserialize)]
pub struct ContentTypes {
    pub items: Vec<ContentType>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentType {
    pub path: String,
    #[serde(rename = "type", default)]
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

impl ContentTypes {
    /// Each file the server could name, by path.
    pub fn contents(self) -> HashMap<String, preview::Content> {
        self.items
            .into_iter()
            .filter(|item| !item.name.is_empty() && !item.extensions.is_empty())
            .map(|item| (item.path, preview::Content { name: item.name, extensions: item.extensions }))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_names_each_problem() {
        let body = r#"{"items":[
            {"path":"home/a.jpg","name":"b.jpg","newPath":"home/b.jpg","status":"taken"},
            {"path":"home/c.jpg","name":"d.jpg","newPath":"home/d.jpg","status":"ready"},
            {"path":"home/e.jpg","name":"bad/name","status":"invalid","message":"A name cannot contain /"},
            {"path":"home/f.jpg","name":"g.jpg","status":"denied"},
            {"path":"home/h.jpg","name":"i.jpg","status":"somethingnew"}
        ],"renamed":0}"#;
        let answer: Answer = serde_json::from_str(body).unwrap();
        let problems = answer.problems();
        assert_eq!(problems.get("home/a.jpg"), Some(&Problem::Taken));
        assert_eq!(problems.get("home/e.jpg"), Some(&Problem::Invalid("A name cannot contain /".into())));
        assert_eq!(problems.get("home/f.jpg"), Some(&Problem::Denied));
        assert!(!problems.contains_key("home/c.jpg") && !problems.contains_key("home/h.jpg"));
    }

    #[test]
    fn a_failed_rollback_preserves_remaining_paths() {
        let body = r#"{"items":[
            {"path":"home/a.jpg","name":"b.jpg","newPath":"home/.boxbox-rename-abc123","status":"failed","message":"Could not restore this item; it remains at .boxbox-rename-abc123."},
            {"path":"home/b.jpg","name":"a.jpg","newPath":"home/b.jpg","status":"failed","message":"Renaming stopped here, and some items could not be restored to their old names."}
        ],"renamed":0}"#;
        let answer: Answer = serde_json::from_str(body).unwrap();
        let stopped = answer.stopped().expect("failed items produce Stopped");
        assert_eq!(
            stopped.remaining,
            vec![("home/a.jpg".to_string(), "home/.boxbox-rename-abc123".to_string())]
        );
        let rendered = stopped.to_string();
        assert!(rendered.contains("home/.boxbox-rename-abc123"), "{rendered}");
        assert!(rendered.contains("could not be restored"), "{rendered}");
    }

    #[test]
    fn content_types_keep_what_the_server_named() {
        let body = r#"{"items":[
            {"path":"home/IMG_2044.png","type":"a JPEG image","mimeType":"image/jpeg","extensions":["jpg","jpeg"],"mismatch":true},
            {"path":"home/notes.txt"}
        ]}"#;
        let contents = serde_json::from_str::<ContentTypes>(body).unwrap().contents();
        assert_eq!(contents.len(), 1);
        assert_eq!(contents["home/IMG_2044.png"].name, "a JPEG image");
    }
}

//! A paired server's catalog: search with why each result matched, the
//! gallery's queries and months, smart folders, collections, bulk renames
//! and content checks (`docs/api-library.md`). Owners set indexing and
//! processing in the server's web app: a paired computer may not. Every
//! path the server sends is checked before the window sees it.

use std::collections::HashMap;

use anyhow::{Context as _, Result};
use serde::Deserialize;
use serde_json::json;

use super::{encode_component, handle_result, read_limited, validate_remote_path, RemoteApi, MAX_JSON_BYTES};
use crate::api::FileInfo;
use crate::catalog::search::{Coverage, Found, Match, Meaning};
use crate::catalog::{Collection, CollectionItems, Item, Month, Page, Query, SmartFolder, Timeline};
use crate::rename::{Answer, ContentTypes, Refused};

/// What the server's content check reads at most in one request.
const CONTENT_CHECKS: usize = 2000;
/// What one rename request holds at most.
const RENAMES: usize = 5000;

#[derive(Deserialize)]
struct WireResult {
    kind: Option<crate::catalog::Kind>,
    #[serde(rename="durationMs")]
    duration_ms: Option<u64>,
    #[serde(flatten)]
    file: FileInfo,
    #[serde(default, rename = "match")]
    found: Option<Match>,
}

/// `GET /search`: the server echoes the request so a response can be matched to it.
#[derive(Deserialize)]
struct SearchResponse {
    path: String,
    query: String,
    results: Vec<WireResult>,
    count: usize,
    /// Absent from servers before 0.8, which match one piece of text.
    #[serde(default)]
    coverage: Option<Coverage>,
    #[serde(default)]
    indexing: Vec<String>,
    #[serde(default)]
    meaning: Option<Meaning>,
}

/// A searched folder's results with why each matched.
pub(crate) struct Searched {
    pub items: Vec<FileInfo>,
    pub found: Found,
    /// Whether the server reads `q` as words, as from 0.8 on.
    pub words: bool,
}

/// An entry's path names it and stays inside the folder asked about.
fn safe_entry(file: &FileInfo, below: Option<&str>) -> bool {
    let name_ok = !matches!(file.name.as_str(), "" | "." | "..") && !file.name.contains(['/', '\0']);
    let path_ok = validate_remote_path(&file.path).is_ok() && file.path.rsplit('/').next() == Some(file.name.as_str());
    let inside = below.is_none_or(|folder| file.path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/')));
    name_ok && path_ok && inside
}

fn safe_items(items: Vec<Item>) -> Result<Vec<Item>> {
    for item in &items {
        anyhow::ensure!(safe_entry(&item.file, None), "invalid item {:?}", item.file.path);
    }
    Ok(items)
}

fn parse_search(response: SearchResponse, path: &str, query: &str) -> Result<Searched> {
    anyhow::ensure!(response.path == path && response.query == query, "search response does not match the request");
    anyhow::ensure!(response.count == response.results.len(), "invalid search response");
    let prefix = path.trim_end_matches('/');
    let mut found = Found { coverage: response.coverage.unwrap_or_default(), meaning: response.meaning.unwrap_or_default(), ..Found::default() };
    found.indexing = response.indexing.into_iter().filter(|folder| validate_remote_path(folder).is_ok()).collect();
    let mut items = Vec::with_capacity(response.results.len());
    for result in response.results {
        anyhow::ensure!(safe_entry(&result.file, Some(prefix)), "invalid search result {:?}", result.file.path);
        if let Some(kind) = result.kind {found.kinds.insert(result.file.path.clone(),kind);}
        if let Some(ms) = result.duration_ms {found.durations.insert(result.file.path.clone(),ms);}
        if let Some(matched) = result.found {
            found.matches.insert(result.file.path.clone(), matched);
        }
        items.push(result.file);
    }
    Ok(Searched { items, found, words: response.coverage.is_some() })
}

impl RemoteApi {
    /// `GET /search` for `text` below `path`.
    pub(in crate::api) fn find(&self, path: &str, text: &str) -> Result<Searched> {
        validate_remote_path(path)?;
        let endpoint = format!("/search?path={}&q={}", encode_component(path), encode_component(text));
        parse_search(self.get::<SearchResponse>(&endpoint)?, path, text)
    }

    /// `POST /library/query`: one page of cataloged files.
    pub(in crate::api) fn library_query(&self, query: &Query, cursor: Option<&str>, limit: usize) -> Result<Page> {
        let body = json!({ "query": query, "cursor": cursor.unwrap_or_default(), "limit": limit.clamp(1, 500) });
        let page: Page = self.mutate_json("POST", "/library/query", body)?;
        Ok(Page { items: safe_items(page.items)?, next: page.next.filter(|next| !next.is_empty()) })
    }

    /// `POST /library/timeline`: the query's files per month, newest first.
    pub(in crate::api) fn timeline(&self, query: &Query) -> Result<Vec<Month>> {
        let timeline: Timeline = self.mutate_json("POST", "/library/timeline", json!({ "query": query }))?;
        Ok(timeline.months())
    }

    /// `GET /library/folders`: the indexed folders this account can see.
    pub(in crate::api) fn library_folders(&self) -> Result<Vec<crate::catalog::LibraryFolder>> {
        #[derive(Deserialize)]
        struct Folders {
            folders: Vec<crate::catalog::LibraryFolder>,
        }
        let folders: Folders = self.get("/library/folders")?;
        Ok(folders.folders.into_iter().filter(|folder| validate_remote_path(&folder.path).is_ok()).collect())
    }

    pub(in crate::api) fn smart_folders(&self) -> Result<Vec<SmartFolder>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Listed {
            smart_folders: Vec<SmartFolder>,
        }
        Ok(self.get::<Listed>("/smart-folders")?.smart_folders)
    }

    pub(in crate::api) fn create_smart_folder(&self, name: &str, query: &Query) -> Result<SmartFolder> {
        self.mutate_json("POST", "/smart-folders", json!({ "name": name, "query": query }))
    }

    pub(in crate::api) fn smart_folder_items(&self, id: &str, cursor: Option<&str>) -> Result<Page> {
        let mut endpoint = format!("/smart-folders/{}/items?limit=500", encode_component(id));
        if let Some(cursor) = cursor {
            endpoint.push_str(&format!("&cursor={}", encode_component(cursor)));
        }
        let page: Page = self.get(&endpoint)?;
        Ok(Page { items: safe_items(page.items)?, next: page.next.filter(|next| !next.is_empty()) })
    }

    pub(in crate::api) fn collections(&self) -> Result<Vec<Collection>> {
        #[derive(Deserialize)]
        struct Listed {
            collections: Vec<Collection>,
        }
        Ok(self.get::<Listed>("/collections")?.collections)
    }

    pub(in crate::api) fn create_collection(&self, name: &str, paths: &[String]) -> Result<Collection> {
        paths.iter().try_for_each(|path| validate_remote_path(path))?;
        #[derive(Deserialize)]
        struct Created {
            collection: Collection,
        }
        // Older answers are the collection itself.
        let value: serde_json::Value = self.mutate_json("POST", "/collections", json!({ "name": name, "paths": paths }))?;
        match serde_json::from_value::<Created>(value.clone()) {
            Ok(created) => Ok(created.collection),
            Err(_) => serde_json::from_value(value).context("invalid collection from BoxBox server"),
        }
    }

    pub(in crate::api) fn collection_items(&self, id: &str) -> Result<CollectionItems> {
        let listed: CollectionItems = self.get(&format!("/collections/{}/items", encode_component(id)))?;
        Ok(CollectionItems { items: safe_items(listed.items)?, missing: listed.missing.into_iter().filter(|path| validate_remote_path(path).is_ok()).collect() })
    }

    pub(in crate::api) fn add_to_collection(&self, id: &str, paths: &[String]) -> Result<()> {
        paths.iter().try_for_each(|path| validate_remote_path(path))?;
        for chunk in paths.chunks(1000) {
            self.mutate_empty("POST", &format!("/collections/{}/items", encode_component(id)), Some(json!({ "paths": chunk })))?;
        }
        Ok(())
    }

    pub(in crate::api) fn remove_from_collection(&self, id: &str, paths: &[String]) -> Result<()> {
        for chunk in paths.chunks(1000) {
            self.mutate_empty("POST", &format!("/collections/{}/items/remove", encode_component(id)), Some(json!({ "paths": chunk })))?;
        }
        Ok(())
    }

    /// Renames a smart folder or a collection, which `kind` names in the route.
    pub(in crate::api) fn rename_saved(&self, kind: Saved, id: &str, name: &str) -> Result<()> {
        self.mutate_empty("PATCH", &format!("/{}/{}", kind.route(), encode_component(id)), Some(json!({ "name": name })))
    }

    pub(in crate::api) fn delete_saved(&self, kind: Saved, id: &str) -> Result<()> {
        self.mutate_empty("DELETE", &format!("/{}/{}", kind.route(), encode_component(id)), None)
    }

    /// `POST /rename`: every item or none. A refusal (`409`) names each item's problem.
    pub(in crate::api) fn rename_batch(&self, moves: &[(String, String)], dry_run: bool) -> Result<Answer> {
        anyhow::ensure!(moves.len() <= RENAMES, "A server renames at most {RENAMES} items at once.");
        moves.iter().try_for_each(|(path, _)| validate_remote_path(path))?;
        let items: Vec<_> = moves.iter().map(|(path, name)| json!({ "path": path, "name": name })).collect();
        let request = self.request("POST", "/rename")?;
        match request.send_json(json!({ "items": items, "dryRun": dry_run })) {
            Err(ureq::Error::Status(409, response)) => {
                let bytes = read_limited(response, MAX_JSON_BYTES, "server response")?;
                let answer: Answer = serde_json::from_slice(&bytes).context("invalid rename answer from BoxBox server")?;
                if let Some(stopped) = answer.stopped() {
                    return Err(stopped.into());
                }
                Err(Refused(answer.problems()).into())
            }
            result => {
                let bytes = read_limited(handle_result(result)?, MAX_JSON_BYTES, "server response")?;
                serde_json::from_slice(&bytes).context("invalid rename answer from BoxBox server")
            }
        }
    }

    /// `POST /content-types`, a request per 2,000 files.
    pub(in crate::api) fn content_types(&self, paths: &[String]) -> Result<HashMap<String, crate::rename::preview::Content>> {
        let mut contents = HashMap::new();
        for chunk in paths.chunks(CONTENT_CHECKS) {
            let answer: ContentTypes = self.mutate_json("POST", "/content-types", json!({ "paths": chunk }))?;
            contents.extend(answer.contents());
        }
        Ok(contents)
    }
}

/// A server's saved items, by their routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Saved {
    SmartFolder,
    Collection,
}

impl Saved {
    fn route(self) -> &'static str {
        match self {
            Self::SmartFolder => "smart-folders",
            Self::Collection => "collections",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(body: &str) -> SearchResponse {
        serde_json::from_str(body).unwrap()
    }

    #[test]
    fn a_search_keeps_why_each_result_matched() {
        let body = r#"{"path":"home","query":"tram ticket","results":[
            {"name":"Receipts December.pdf","path":"home/Documents/Receipts December.pdf","size":1,"isDir":false,"kind":"pdf","date":"2026-12-20T09:30:00",
             "match":{"kind":"text","source":"pdf","page":3,"snippet":[{"text":"tram","match":true}]}},
            {"name":"tram ticket.jpg","path":"home/tram ticket.jpg","size":2,"isDir":false,"match":{"kind":"name"}}],
            "count":2,"coverage":"partial","indexing":["home/Pictures"],"meaning":"limit"}"#;
        let searched = parse_search(response(body), "home", "tram ticket").unwrap();
        assert!(searched.words);
        assert_eq!(searched.items.len(), 2);
        assert_eq!(searched.found.coverage, Coverage::Partial);
        assert_eq!(searched.found.meaning, Meaning::Limit);
        assert_eq!(searched.found.indexing, ["home/Pictures"]);
        assert!(searched.found.by_contents("home/Documents/Receipts December.pdf"));
        assert!(!searched.found.by_contents("home/tram ticket.jpg"));
    }

    #[test]
    fn an_old_server_answers_names_only() {
        let body = r#"{"path":"home","query":"cat","count":1,"results":[{"name":"cat.png","path":"home/pets/cat.png","size":5,"isDir":false}]}"#;
        let searched = parse_search(response(body), "home", "cat").unwrap();
        assert!(!searched.words);
        assert_eq!(searched.found, Found::names());
    }

    #[test]
    fn results_stay_below_the_searched_folder() {
        for (path, name) in [("", "cat.txt"), ("other/cat.txt", "cat.txt"), ("home-x/cat.txt", "cat.txt"), ("home/../cat.txt", "cat.txt"), ("home/dog.txt", "cat.txt")] {
            let body = format!(r#"{{"path":"home","query":"cat","count":1,"results":[{{"name":"{name}","path":"{path}","size":1,"isDir":false}}]}}"#);
            assert!(parse_search(response(&body), "home", "cat").is_err(), "{path}");
        }
        let body = r#"{"path":"home","query":"cat","count":2,"results":[]}"#;
        assert!(parse_search(response(body), "home", "cat").is_err(), "a miscount is refused");
        let echo = r#"{"path":"home","query":"dog","count":0,"results":[]}"#;
        assert!(parse_search(response(echo), "home", "cat").is_err(), "an answer to another request is refused");
    }

    #[test]
    fn catalog_items_with_unsafe_paths_are_refused() {
        let item = |path: &str| -> Item { serde_json::from_value(json!({ "name": path.rsplit('/').next().unwrap(), "path": path, "size": 1, "isDir": false })).unwrap() };
        assert!(safe_items(vec![item("home/a.jpg")]).is_ok());
        assert!(safe_items(vec![item("home/../etc/passwd")]).is_err());
        assert!(safe_items(vec![item("/abs.jpg")]).is_err());
    }
}

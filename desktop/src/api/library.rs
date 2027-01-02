//! The catalog through any provider: a paired server answers from its own,
//! this computer from the system's index or a walk (`local/library.rs`).
//! Google Drive and buckets have none.

use std::collections::HashMap;

use anyhow::{bail, Result};

use super::http::library::Saved;
use super::{Api, Provider};
use crate::catalog::{Collection, CollectionItems, Item, LibraryFolder, Month, Page, Query, SmartFolder};
use crate::rename::preview::Content;
use crate::rename::Answer;

const NO_CATALOG: &str = "This location has no gallery, smart folders or collections";
const SERVER_ONLY: &str = "Only a BoxBox server keeps these";

impl Api {
    /// Whether the provider answers gallery queries and keeps smart folders and collections.
    pub fn has_library(&self) -> bool {
        matches!(self.provider, Provider::Local(_) | Provider::Remote(_))
    }

    /// The indexed folders the gallery can keep to.
    pub fn library_folders(&self) -> Result<Vec<LibraryFolder>> {
        let _span = crate::profile::span("api.library_folders");
        match &self.provider {
            Provider::Local(local) => Ok(local.library_folders()),
            Provider::Remote(remote) => remote.library_folders(),
            Provider::Drive(_) | Provider::Bucket(_) => bail!(NO_CATALOG),
        }
    }

    /// One page of the files `query` names, newest first. This computer
    /// answers in one page.
    pub fn catalog_query(&self, query: &Query, cursor: Option<&str>) -> Result<Page> {
        let _span = crate::profile::span("api.catalog_query");
        match &self.provider {
            Provider::Local(local) => Ok(Page { items: local.catalog_query(query)?, next: None }),
            Provider::Remote(remote) => remote.library_query(query, cursor, 500),
            Provider::Drive(_) | Provider::Bucket(_) => bail!(NO_CATALOG),
        }
    }

    /// The query's files per month, newest first, where the provider counts
    /// them without listing them all; `None` where the items must be counted.
    pub fn timeline(&self, query: &Query) -> Result<Option<Vec<Month>>> {
        match &self.provider {
            Provider::Remote(remote) => remote.timeline(query).map(Some),
            Provider::Local(_) => Ok(None),
            Provider::Drive(_) | Provider::Bucket(_) => bail!(NO_CATALOG),
        }
    }

    /// The items at `paths`, and the paths that are gone, for this
    /// computer's collections.
    pub fn items_at(&self, paths: &[String]) -> Result<(Vec<Item>, Vec<String>)> {
        match &self.provider {
            Provider::Local(local) => Ok(local.items_at(paths)),
            _ => bail!("Collections on this computer hold this computer's files"),
        }
    }

    fn server(&self) -> Result<&super::http::RemoteApi> {
        match &self.provider {
            Provider::Remote(remote) => Ok(remote),
            _ => bail!(SERVER_ONLY),
        }
    }

    pub fn smart_folders(&self) -> Result<Vec<SmartFolder>> {
        self.server()?.smart_folders()
    }

    pub fn create_smart_folder(&self, name: &str, query: &Query) -> Result<SmartFolder> {
        self.server()?.create_smart_folder(name, query)
    }

    pub fn smart_folder_items(&self, id: &str, cursor: Option<&str>) -> Result<Page> {
        self.server()?.smart_folder_items(id, cursor)
    }

    pub fn collections(&self) -> Result<Vec<Collection>> {
        self.server()?.collections()
    }

    pub fn create_collection(&self, name: &str, paths: &[String]) -> Result<Collection> {
        self.server()?.create_collection(name, paths)
    }

    pub fn collection_items(&self, id: &str) -> Result<CollectionItems> {
        self.server()?.collection_items(id)
    }

    pub fn add_to_collection(&self, id: &str, paths: &[String]) -> Result<()> {
        self.server()?.add_to_collection(id, paths)
    }

    pub fn remove_from_collection(&self, id: &str, paths: &[String]) -> Result<()> {
        self.server()?.remove_from_collection(id, paths)
    }

    pub fn rename_saved(&self, smart_folder: bool, id: &str, name: &str) -> Result<()> {
        self.server()?.rename_saved(if smart_folder { Saved::SmartFolder } else { Saved::Collection }, id, name)
    }

    pub fn delete_saved(&self, smart_folder: bool, id: &str) -> Result<()> {
        self.server()?.delete_saved(if smart_folder { Saved::SmartFolder } else { Saved::Collection }, id)
    }

    /// What blocks each of `moves`, as the provider checks it before a
    /// batch: a server's dry run; this computer and buckets check nothing
    /// beyond the preview's own rules.
    pub fn check_renames(&self, moves: &[(String, String)]) -> Result<HashMap<String, crate::rename::preview::Problem>> {
        match &self.provider {
            Provider::Remote(remote) if !moves.is_empty() => match remote.rename_batch(moves, true) {
                Ok(answer) => Ok(answer.problems()),
                Err(error) => match error.downcast::<crate::rename::Refused>() {
                    Ok(refused) => Ok(refused.0),
                    Err(error) => Err(error),
                },
            },
            _ => Ok(HashMap::new()),
        }
    }

    /// Renames each `(path, name)` in its own folder: all or none on this
    /// computer and on a server, one after another in a bucket. A server's
    /// refusal is `rename::Refused`; a bucket that stops part way is
    /// `rename::Partial`.
    pub fn rename_many(&self, moves: &[(String, String)]) -> Result<()> {
        let _span = crate::profile::span("api.rename_many").with(|| moves.len().to_string());
        match &self.provider {
            Provider::Local(local) => local.rename_many(moves).map(|_| ()),
            Provider::Remote(remote) => remote.rename_batch(moves, false).map(|_: Answer| ()),
            Provider::Bucket(bucket) => {
                let mut done = Vec::new();
                for (path, name) in moves {
                    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
                    if let Err(error) = bucket.rename(path, &format!("{folder}/{name}")) {
                        return Err(crate::rename::Partial { done, reason: format!("{error:#}") }.into());
                    }
                    done.push((path.clone(), name.clone()));
                }
                Ok(())
            }
            Provider::Drive(_) => bail!(super::DRIVE_READ_ONLY),
        }
    }

    /// What each file's first bytes are, where the provider can say without
    /// fetching the file: this computer reads them, a server checks them.
    pub fn content_types(&self, paths: &[String]) -> Result<HashMap<String, Content>> {
        match &self.provider {
            Provider::Local(local) => Ok(local.content_types(paths)),
            Provider::Remote(remote) => remote.content_types(paths),
            Provider::Drive(_) | Provider::Bucket(_) => Ok(HashMap::new()),
        }
    }

    /// When each photo or video at `paths` was taken: read from the files
    /// here, from the catalog on a server.
    pub fn capture_dates(&self, paths: &[String]) -> HashMap<String, chrono::NaiveDateTime> {
        match &self.provider {
            Provider::Local(local) => local.capture_dates(paths),
            Provider::Remote(remote) => {
                let folders: Vec<String> = {
                    let mut folders: Vec<String> = paths.iter().filter_map(|path| path.rsplit_once('/').map(|(folder, _)| folder.to_string())).collect();
                    folders.sort();
                    folders.dedup();
                    folders
                };
                let wanted: std::collections::HashSet<&String> = paths.iter().collect();
                let query = Query { scope: folders, kinds: vec![crate::catalog::Kind::Image, crate::catalog::Kind::Video], ..Query::default() };
                let mut dates = HashMap::new();
                let mut cursor: Option<String> = None;
                // A folder far bigger than the batch is not read to its end.
                for _ in 0..20 {
                    let Ok(page) = remote.library_query(&query, cursor.as_deref(), 500) else { break };
                    for item in page.items {
                        if let (true, Some(taken)) = (wanted.contains(&item.file.path), item.taken) {
                            dates.insert(item.file.path, taken);
                        }
                    }
                    match page.next {
                        Some(next) if dates.len() < paths.len() => cursor = Some(next),
                        _ => break,
                    }
                }
                dates
            }
            Provider::Drive(_) | Provider::Bucket(_) => HashMap::new(),
        }
    }
}

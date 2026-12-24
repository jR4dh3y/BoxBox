//! Google's Drive API v3 as a Drive engine: the requests, and Drive's JSON
//! parsed into `DriveFile`s at the boundary.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use serde::Deserialize;

use super::session::Session;
use super::{query, read_json};
use crate::api::drive::search::{Page, Query};
use crate::api::drive::{DriveEngine, DriveFile, Quota, Shortcut};

/// Only what BoxBox uses of each item.
const FILE_FIELDS: &str = "id,name,mimeType,size,modifiedTime,webViewLink,owners(displayName,emailAddress),capabilities(canDownload),shortcutDetails(targetId,targetMimeType),parents";
const PAGE_SIZE: &str = "1000";
/// A search page: a screenful or two, so the first results come quickly.
const SEARCH_PAGE_SIZE: &str = "100";
/// A folder that keeps sending pages past this many is not a real one.
const MAX_PAGES: usize = 1000;

pub(crate) struct DriveV3 {
    /// The account's one sign-in, which every engine for it shares.
    session: Arc<Session>,
    agent: ureq::Agent,
}

impl DriveV3 {
    pub(crate) fn new(session: Arc<Session>) -> Self {
        Self { session, agent: super::agent() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.session.endpoints().drive)
    }

    /// One page of `files.list` for the query `q`.
    fn page(&self, q: &str, size: &str, page: Option<&str>) -> Result<Page> {
        let fields = format!("nextPageToken,files({FILE_FIELDS})");
        let response = self.session.send(|| {
            let request = self.agent.get(&self.url("/files")).query("q", q).query("fields", &fields).query("pageSize", size).query("spaces", "drive");
            match page {
                Some(token) => request.query("pageToken", token),
                None => request,
            }
        })?;
        let listed: WireList = read_json(response)?;
        Ok(Page { files: listed.files.into_iter().map(DriveFile::from).collect(), next: listed.next_page_token.filter(|token| !token.is_empty()) })
    }

    /// Every page of `files.list` for the query `q`.
    fn all(&self, q: &str) -> Result<Vec<DriveFile>> {
        let mut files = Vec::new();
        let mut page: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let listed = self.page(q, PAGE_SIZE, page.as_deref())?;
            files.extend(listed.files);
            match listed.next {
                Some(next) => page = Some(next),
                None => return Ok(files),
            }
        }
        anyhow::bail!("Google Drive kept sending more pages of this folder")
    }
}

impl DriveEngine for DriveV3 {
    fn list(&self, folder: &str) -> Result<Vec<DriveFile>> {
        self.all(&format!("'{folder}' in parents and trashed = false"))
    }

    fn shared_with_me(&self) -> Result<Vec<DriveFile>> {
        self.all(query::SHARED_WITH_ME)
    }

    fn search(&self, search: &Query, page: Option<&str>) -> Result<Page> {
        self.page(&query::build(search), SEARCH_PAGE_SIZE, page)
    }

    fn get(&self, id: &str) -> Result<DriveFile> {
        let response = self.session.send(|| self.agent.get(&self.url(&format!("/files/{id}"))).query("fields", FILE_FIELDS))?;
        Ok(read_json::<WireFile>(response)?.into())
    }

    fn quota(&self) -> Result<Quota> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct About {
            storage_quota: WireQuota,
        }
        #[derive(Deserialize)]
        struct WireQuota {
            #[serde(default)]
            limit: Option<String>,
            #[serde(default)]
            usage: Option<String>,
        }
        let response = self.session.send(|| self.agent.get(&self.url("/about")).query("fields", "storageQuota(limit,usage)"))?;
        let about: About = read_json(response)?;
        let number = |text: Option<String>| text.map(|text| text.parse::<u64>()).transpose().context("Google Drive sent a storage quota BoxBox cannot read");
        Ok(Quota { limit: number(about.storage_quota.limit)?, usage: number(about.storage_quota.usage)?.unwrap_or(0) })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireList {
    #[serde(default)]
    next_page_token: Option<String>,
    #[serde(default)]
    files: Vec<WireFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireFile {
    id: String,
    name: String,
    mime_type: String,
    /// An int64 as text; folders and Google Docs have none.
    #[serde(default, deserialize_with = "number_text")]
    size: Option<u64>,
    #[serde(default)]
    modified_time: Option<String>,
    #[serde(default)]
    web_view_link: Option<String>,
    #[serde(default)]
    owners: Vec<WireOwner>,
    #[serde(default)]
    capabilities: Option<WireCapabilities>,
    #[serde(default)]
    shortcut_details: Option<WireShortcut>,
    /// The folder it is in, when this account can see it.
    #[serde(default)]
    parents: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOwner {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    email_address: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCapabilities {
    can_download: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireShortcut {
    target_id: String,
    #[serde(default)]
    target_mime_type: Option<String>,
}

fn number_text<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    text.map(|text| text.parse().map_err(serde::de::Error::custom)).transpose()
}

impl From<WireFile> for DriveFile {
    fn from(file: WireFile) -> Self {
        DriveFile {
            id: file.id,
            name: file.name,
            size: file.size,
            modified: file.modified_time.as_deref().and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok()).map(|time| time.timestamp_millis()),
            web_view_link: file.web_view_link,
            owners: file.owners.into_iter().filter_map(|owner| owner.display_name.or(owner.email_address)).collect(),
            // Drive leaves capabilities out only when they were not asked for.
            can_download: file.capabilities.is_none_or(|capabilities| capabilities.can_download),
            shortcut: file.shortcut_details.map(|shortcut| Shortcut { target_id: shortcut.target_id, target_mime_type: shortcut.target_mime_type }),
            // Drive gives an item one parent.
            parent: file.parents.into_iter().next(),
            mime_type: file.mime_type,
        }
    }
}

//! Google's Drive API v3 as a Drive engine: the requests, and Drive's JSON
//! parsed into `DriveFile`s at the boundary. Uploads are in `upload`.

mod upload;
#[cfg(test)]
mod upload_test;

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result};
use serde::Deserialize;

use super::session::Session;
use super::{query, read_json, Rejected, Scope};
use crate::api::drive::search::{Page, Query};
use crate::api::drive::{Bytes, DriveEngine, DriveFile, Gone, Offers, Quota, Shortcut, UploadTo};
use crate::api::{Unavailable, Upload, WebOnly};

/// Only what BoxBox uses of each item.
const FILE_FIELDS: &str = "id,name,mimeType,size,modifiedTime,webViewLink,thumbnailLink,resourceKey,owners(displayName,emailAddress),capabilities(canDownload),shortcutDetails(targetId,targetMimeType,targetResourceKey),parents";
const PAGE_SIZE: &str = "1000";
/// A search page: a screenful or two, so the first results come quickly.
const SEARCH_PAGE_SIZE: &str = "100";
/// A folder that keeps sending pages past this many is not a real one.
const MAX_PAGES: usize = 1000;
/// A thumbnail is a small picture; one larger than this is refused.
const MAX_THUMBNAIL_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) struct DriveV3 {
    /// The account's one sign-in, which every engine for it shares.
    session: Arc<Session>,
    agent: ureq::Agent,
    /// The resource key of each item that has one, by ID, as listings gave
    /// them. An item shared by link may need its key to be reached.
    resource_keys: Mutex<HashMap<String, String>>,
    /// IDs Google gave for items not made yet, so a create sent twice makes one.
    fresh_ids: Mutex<Vec<String>>,
}

impl DriveV3 {
    pub(crate) fn new(session: Arc<Session>) -> Self {
        Self { session, agent: super::agent(), resource_keys: Mutex::default(), fresh_ids: Mutex::default() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.session.endpoints().drive)
    }

    /// One page of `files.list` for the query `q`; `folder` is the folder it
    /// lists or searches in, whose resource key goes with it.
    fn page(&self, q: &str, folder: Option<&str>, size: &str, page: Option<&str>) -> Result<Page> {
        let fields = format!("nextPageToken,files({FILE_FIELDS})");
        let response = self.session.send(|| {
            let request = self.agent.get(&self.url("/files")).query("q", q).query("fields", &fields).query("pageSize", size).query("spaces", "drive");
            let request = match folder {
                Some(folder) => self.keyed(request, folder),
                None => request,
            };
            match page {
                Some(token) => request.query("pageToken", token),
                None => request,
            }
        })?;
        let listed: WireList = read_json(response)?;
        self.learn(&listed.files);
        Ok(Page { files: listed.files.into_iter().map(DriveFile::from).collect(), next: listed.next_page_token.filter(|token| !token.is_empty()) })
    }

    /// Every page of `files.list` for the query `q`.
    fn all(&self, q: &str, folder: Option<&str>) -> Result<Vec<DriveFile>> {
        let mut files = Vec::new();
        let mut page: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let listed = self.page(q, folder, PAGE_SIZE, page.as_deref())?;
            files.extend(listed.files);
            match listed.next {
                Some(next) => page = Some(next),
                None => return Ok(files),
            }
        }
        anyhow::bail!("Google Drive kept sending more pages of this folder")
    }

    /// `request` about `id`, with the item's resource key when it has one.
    fn keyed(&self, request: ureq::Request, id: &str) -> ureq::Request {
        let keys = self.resource_keys.lock().unwrap_or_else(PoisonError::into_inner);
        match keys.get(id) {
            Some(key) => request.set("X-Goog-Drive-Resource-Keys", &format!("{id}/{key}")),
            None => request,
        }
    }

    /// Keeps the resource keys an answer brings, for the item and a shortcut's target.
    fn learn(&self, files: &[WireFile]) {
        let mut keys = self.resource_keys.lock().unwrap_or_else(PoisonError::into_inner);
        for file in files {
            if let Some(key) = file.resource_key.as_ref().filter(|key| valid_key(key)) {
                keys.insert(file.id.clone(), key.clone());
            }
            if let Some(shortcut) = &file.shortcut_details {
                if let Some(key) = shortcut.target_resource_key.as_ref().filter(|key| valid_key(key)) {
                    keys.insert(shortcut.target_id.clone(), key.clone());
                }
            }
        }
    }

    /// Whether the token may go to `link`: Drive's own origin, or Google's
    /// picture hosts over https. The link comes from Drive's answer.
    fn thumbnail_host(&self, link: &url::Url) -> bool {
        let drive = url::Url::parse(&self.session.endpoints().drive).ok();
        if drive.is_some_and(|drive| drive.origin() == link.origin()) {
            return true;
        }
        let host = link.host_str().unwrap_or_default();
        link.scheme() == "https" && ["googleusercontent.com", "google.com"].iter().any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
    }
}

/// A download's bytes that stop coming once the session stops: Google
/// refused the sign-in, or the account was disconnected mid-download.
struct Watched<R> {
    inner: R,
    session: Arc<Session>,
}

impl<R: Read> Read for Watched<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if let Some(stopped) = self.session.stopped() {
            return Err(std::io::Error::other(stopped));
        }
        self.inner.read(buffer)
    }
}

/// Resource keys are short tokens of URL-safe characters, so one is safe in a header.
fn valid_key(key: &str) -> bool {
    (1..=256).contains(&key.len()) && key.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// Drive's refusals of an item's bytes that trying again does not change.
fn unavailable(error: anyhow::Error) -> anyhow::Error {
    let reason = error.downcast_ref::<Rejected>().and_then(|rejected| rejected.failure.code.clone());
    match reason.as_deref() {
        Some("exportSizeLimitExceeded") => Unavailable::WebOnly(WebOnly::TooLargeToExport).into(),
        Some("cannotDownloadFile" | "cannotExportFile") => Unavailable::WebOnly(WebOnly::DownloadOff).into(),
        _ => error,
    }
}

/// A 404, or a 403 that is not a rate limit: this account cannot reach the item.
fn gone(error: anyhow::Error) -> anyhow::Error {
    match error.downcast_ref::<Rejected>() {
        Some(rejected) if rejected.status == 404 || (rejected.status == 403 && !rejected.failure.code.as_deref().is_some_and(|code| code.ends_with("LimitExceeded"))) => {
            Gone(rejected.to_string()).into()
        }
        _ => error,
    }
}

/// A Drive thumbnail link asks for its size with a trailing `=s<pixels>`.
fn sized(link: &str, edge: u32) -> String {
    match link.rsplit_once("=s") {
        Some((base, size)) if !size.is_empty() && size.bytes().all(|byte| byte.is_ascii_digit()) => format!("{base}=s{edge}"),
        _ => link.to_string(),
    }
}

impl DriveEngine for DriveV3 {
    fn list(&self, folder: &str) -> Result<Vec<DriveFile>> {
        self.all(&format!("'{folder}' in parents and trashed = false"), Some(folder))
    }

    fn named(&self, folder: &str, name: &str) -> Result<Vec<DriveFile>> {
        self.all(&format!("'{folder}' in parents and name = {} and trashed = false", query::literal(name)), Some(folder))
    }

    fn shared_with_me(&self) -> Result<Vec<DriveFile>> {
        self.all(query::SHARED_WITH_ME, None)
    }

    fn search(&self, search: &Query, page: Option<&str>) -> Result<Page> {
        self.page(&query::build(search), search.parent.as_deref(), SEARCH_PAGE_SIZE, page)
    }

    fn create_folder(&self, parent: &str, name: &str) -> Result<DriveFile> {
        self.make_folder(parent, name)
    }

    fn upload(&self, source: &Path, to: UploadTo<'_>) -> Result<DriveFile> {
        self.upload_file(source, to)
    }

    fn get(&self, id: &str) -> Result<DriveFile> {
        let response = self.session.send(|| self.keyed(self.agent.get(&self.url(&format!("/files/{id}"))).query("fields", FILE_FIELDS), id)).map_err(gone)?;
        let file: WireFile = read_json(response)?;
        self.learn(std::slice::from_ref(&file));
        Ok(file.into())
    }

    fn open(&self, id: &str, export: Option<&str>, _: &std::path::Path) -> Result<Bytes> {
        let response = self
            .session
            .send(|| {
                let request = match export {
                    Some(mime_type) => self.agent.get(&self.url(&format!("/files/{id}/export"))).query("mimeType", mime_type),
                    None => self.agent.get(&self.url(&format!("/files/{id}"))).query("alt", "media"),
                };
                self.keyed(request, id)
            })
            .map_err(|error| match error.downcast_ref::<Rejected>() {
                Some(rejected) if rejected.status == 404 => Gone(rejected.to_string()).into(),
                _ => unavailable(error),
            })?;
        Ok(Bytes::Stream(Box::new(Watched { inner: response.into_reader(), session: self.session.clone() })))
    }

    fn thumbnail(&self, link: &str, edge: u32) -> Result<Vec<u8>> {
        let link = url::Url::parse(&sized(link, edge)).context("Google Drive sent a thumbnail link BoxBox cannot read")?;
        anyhow::ensure!(self.thumbnail_host(&link), "Google Drive sent a thumbnail link to another site");
        let response = self.session.send(|| self.agent.get(link.as_str()))?;
        let mut bytes = Vec::new();
        response.into_reader().take(MAX_THUMBNAIL_BYTES + 1).read_to_end(&mut bytes).context("cannot read the thumbnail")?;
        anyhow::ensure!(bytes.len() as u64 <= MAX_THUMBNAIL_BYTES, "the thumbnail is larger than 8 MB");
        Ok(bytes)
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

    fn offers(&self) -> Offers {
        let upload = match self.session.scope() {
            Some(Scope::Write) => Upload::Yes,
            Some(Scope::Read) | None => Upload::AfterConsent,
        };
        Offers { thumbnails: true, search: true, upload }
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

#[derive(Debug, Deserialize)]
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
    thumbnail_link: Option<String>,
    #[serde(default)]
    resource_key: Option<String>,
    #[serde(default)]
    owners: Vec<WireOwner>,
    #[serde(default)]
    capabilities: Option<WireCapabilities>,
    #[serde(default)]
    shortcut_details: Option<WireShortcut>,
    /// The folder it is in, when this account can see it.
    #[serde(default)]
    parents: Vec<String>,
    /// Asked for only after an upload, to confirm what arrived.
    #[serde(default)]
    md5_checksum: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOwner {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    email_address: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCapabilities {
    can_download: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireShortcut {
    target_id: String,
    #[serde(default)]
    target_mime_type: Option<String>,
    #[serde(default)]
    target_resource_key: Option<String>,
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
            thumbnail_link: file.thumbnail_link,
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

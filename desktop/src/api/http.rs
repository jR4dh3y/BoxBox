use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;

use anyhow::{bail, Context as _, Result};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{
    encode_component, encode_path, parse_directory, DriveStats, DriveStatsResponse,
    FileInfo, FileList, MountPoint, RemoteAccessEntry, RemoteDirectShare, RemoteIdentity,
    RemoteTrashRestoreConflict, RootsResponse, SharePermissions, ShareSummary,
    TrashItem,
};

pub(crate) mod library;

const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
const MAX_ERROR_BYTES: usize = 64 * 1024;
const MAX_THUMBNAIL_BYTES: usize = 32 * 1024 * 1024;
const UPLOAD_CHUNK_SIZE: usize = 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const COPY_POLL_INTERVAL: Duration = Duration::from_millis(250);
const COPY_TIMEOUT: Duration = Duration::from_secs(30 * 60);
static NEXT_UPLOAD_ID: AtomicU64 = AtomicU64::new(1);

pub(super) struct RemoteApi {
    server_url: Option<String>,
    api_base: Option<String>,
    agent: ureq::Agent,
    job_agent: ureq::Agent,
    token: Option<String>,
}

impl RemoteApi {
    pub(super) fn new(base: &str, token: Option<String>) -> Self {
        let server_url = validate_server_url(base).ok();
        let api_base = server_url
            .as_ref()
            .map(|url| format!("{}/api/v1", url.trim_end_matches('/')));
        Self {
            server_url,
            api_base,
            // An unreachable server otherwise waits on the system's TCP timeout,
            // about two minutes, with its drives shown as connecting.
            agent: ureq::AgentBuilder::new().timeout_connect(CONNECT_TIMEOUT).build(),
            job_agent: ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(30))
                .build(),
            token,
        }
    }

    pub(super) fn server_url(&self) -> Option<&str> {
        self.server_url.as_deref()
    }

    /// `POST /connect/redeem`: trades a pairing code for this computer's credential.
    pub(super) fn redeem(&self, code: &str, client_name: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Redemption {
            credential: String,
        }
        let redemption: Redemption = self.mutate_json("POST", "/connect/redeem", json!({ "code": code, "clientName": client_name }))?;
        Ok(redemption.credential)
    }

    /// `DELETE /connect/client`: the server forgets this computer.
    pub(super) fn revoke_self(&self) -> Result<()> {
        self.mutate_empty("DELETE", "/connect/client", None)
    }

    /// `GET /auth/me`: returns the paired account identity and role on this server.
    pub(super) fn me(&self) -> Result<RemoteIdentity> {
        self.get("/auth/me")
    }

    /// `GET /people/my-access`: lists effective folder/file rights for this paired account.
    pub(super) fn my_access(&self) -> Result<Vec<RemoteAccessEntry>> {
        #[derive(Deserialize)]
        struct Response {
            entries: Vec<RemoteAccessEntry>,
        }
        Ok(self.get::<Response>("/people/my-access")?.entries)
    }

    /// `GET /shares/with-me`: lists items directly shared with this paired account.
    pub(super) fn shared_with_me(&self) -> Result<Vec<RemoteDirectShare>> {
        #[derive(Deserialize)]
        struct Response {
            items: Vec<RemoteDirectShare>,
        }
        Ok(self.get::<Response>("/shares/with-me")?.items)
    }

    /// `POST /storage/rescan`: atomically rescans authorized storage roots (owner only).
    pub(super) fn rescan_storage(&self) -> Result<()> {
        self.mutate_empty("POST", "/storage/rescan", Some(json!({})))
    }

    /// `GET /trash`: lists bounded server Trash items visible to this paired account.
    pub(super) fn trash(&self) -> Result<Vec<TrashItem>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct WireTrashItem {
            id: String,
            name: String,
            original_path: String,
            deleted_at: String,
            is_dir: bool,
        }
        #[derive(Deserialize)]
        struct Response {
            items: Vec<WireTrashItem>,
        }
        let items = self.get::<Response>("/trash")?.items;
        Ok(items
            .into_iter()
            .map(|item| TrashItem {
                id: item.id,
                name: item.name,
                original_path: item.original_path,
                deleted_at: item.deleted_at,
                is_dir: item.is_dir,
                can_restore: true,
            })
            .collect())
    }

    pub(super) fn trash_has_items(&self) -> bool {
        self.trash().map(|items| !items.is_empty()).unwrap_or(false)
    }

    /// `POST /trash`: moves a server path into bounded server Trash.
    pub(super) fn move_to_trash(&self, path: &str) -> Result<TrashItem> {
        validate_remote_path(path)?;
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct WireTrashItem {
            id: String,
            name: String,
            original_path: String,
            deleted_at: String,
            is_dir: bool,
        }
        #[derive(Deserialize)]
        struct Unavailable {
            reason: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct MoveResponse {
            #[serde(default)]
            items: Vec<WireTrashItem>,
            #[serde(default)]
            recovery_unavailable: Vec<Unavailable>,
        }
        let resp: MoveResponse =
            self.mutate_json("POST", "/trash", json!({ "paths": [path] }))?;
        if let Some(item) = resp.items.into_iter().next() {
            return Ok(TrashItem {
                id: item.id,
                name: item.name,
                original_path: item.original_path,
                deleted_at: item.deleted_at,
                is_dir: item.is_dir,
                can_restore: true,
            });
        }
        if let Some(unavail) = resp.recovery_unavailable.into_iter().next() {
            return Err(anyhow::Error::new(crate::api::RecoveryUnavailable {
                reason: unavail.reason,
            }));
        }
        bail!("Could not move item to server Trash")
    }

    /// `POST /trash/restore`: restores an item from server Trash with explicit conflict mode.
    pub(super) fn restore_trash(
        &self,
        id: &str,
        conflict: RemoteTrashRestoreConflict,
    ) -> Result<()> {
        let mode = match conflict {
            RemoteTrashRestoreConflict::Fail => "fail",
            RemoteTrashRestoreConflict::KeepBoth => "keep_both",
            RemoteTrashRestoreConflict::Replace => "replace",
        };
        self.mutate_empty(
            "POST",
            "/trash/restore",
            Some(json!({ "id": id, "conflict": mode })),
        )
    }

    /// `DELETE /trash/{id}`: permanently deletes one server Trash item.
    pub(super) fn delete_trash(&self, id: &str) -> Result<()> {
        let endpoint = format!("/trash/{}", encode_component(id));
        self.mutate_empty("DELETE", &endpoint, None)
    }

    /// `POST /trash/empty`: permanently deletes all server Trash items visible to this account.
    pub(super) fn empty_trash(&self) -> Result<usize> {
        #[derive(Deserialize)]
        struct EmptyResponse {
            removed: usize,
        }
        Ok(self
            .mutate_json::<EmptyResponse>("POST", "/trash/empty", json!({}))?
            .removed)
    }

    pub(super) fn roots(&self) -> Result<Vec<MountPoint>> {
        Ok(self.get::<RootsResponse>("/files/")?.roots)
    }

    pub(super) fn drives(&self) -> Result<Vec<DriveStats>> {
        Ok(self.get::<DriveStatsResponse>("/files/stats")?.drives)
    }

    pub(super) fn list(&self, path: &str) -> Result<Vec<FileInfo>> {
        validate_remote_path(path)?;
        let endpoint = format!("/files/list/{}", encode_path(path));
        parse_directory(self.get::<FileList>(&endpoint)?)
    }

    /// Older servers reject the entriesOnly field on a Properties request.
    pub(super) fn entries(&self, paths: &[&str]) -> Result<Option<Vec<FileInfo>>> {
        #[derive(Deserialize)]
        struct Response {
            items: Vec<FileInfo>,
        }
        for path in paths {
            validate_remote_path(path)?;
        }
        let result = self.request("POST", "/files")?.send_json(json!({ "paths": paths, "entriesOnly": true }));
        if matches!(result, Err(ureq::Error::Status(400 | 404 | 405, _))) {
            return Ok(None);
        }
        let response: Response = self.decode_json(handle_result(result)?)?;
        Ok(Some(response.items))
    }

    /// A single shared file need not grant access to list its parent.
    pub(super) fn file_info(&self, path: &str) -> Result<FileInfo> {
        validate_remote_path(path)?;
        let item: FileInfo = self.get(&format!("/files/{}", encode_path(path)))?;
        if item.is_dir || item.path != path {
            bail!("The server returned a different file");
        }
        Ok(item)
    }

    /// The server is asked for the query's plain words; patterns with `*`
    /// and `?` are matched here. A server before 0.8 matches one piece of
    /// text anywhere in the name, so it is asked again for the longest word.
    /// Name matches are ranked here as a walk's are; matches by contents or
    /// meaning follow them in the server's order.
    pub(super) fn search(&self, request: &crate::search::Request) -> Result<(Vec<FileInfo>, crate::catalog::search::Found)> {
        let path = request.path;
        validate_remote_path(path)?;
        let (Some(words), Some(broadest)) = (request.query.plain_words(), request.query.broadest_filter()) else {
            bail!("Search needs a word without * or ? on a server");
        };
        let mut searched = self.find(path, &words)?;
        if !searched.words && words != broadest {
            searched = self.find(path, broadest)?;
        }
        let found = searched.found;
        let (by_contents, by_name): (Vec<FileInfo>, Vec<FileInfo>) = searched.items.into_iter().partition(|item| found.by_contents(&item.path));
        let mut items = crate::search::rank_listed(by_name, request);
        items.extend(by_contents.into_iter().filter(|item| crate::search::visible(item, request) && request.query.matches_globs(&item.name)));
        Ok((items, found))
    }

    pub(super) fn create_directory(&self, parent: &str, name: &str) -> Result<FileInfo> {
        validate_remote_path(parent)?;
        validate_file_name(name)?;
        let endpoint = format!("/files/{}", encode_path(parent));
        self.mutate_json(
            "POST",
            &endpoint,
            json!({ "type": "directory", "name": name }),
        )
    }

    pub(super) fn create_file(
        &self,
        parent: &str,
        name: &str,
        content: &str,
    ) -> Result<FileInfo> {
        validate_remote_path(parent)?;
        validate_file_name(name)?;
        let endpoint = format!("/files/{}", encode_path(parent));
        self.mutate_json(
            "POST",
            &endpoint,
            json!({ "type": "file", "name": name, "content": content }),
        )
    }

    pub(super) fn rename(&self, old_path: &str, new_path: &str) -> Result<FileInfo> {
        validate_remote_path(old_path)?;
        validate_remote_path(new_path)?;
        let endpoint = format!("/files/{}", encode_path(old_path));
        self.mutate_json("PUT", &endpoint, json!({ "newPath": new_path }))
    }

    /// Lists the entry in its folder's `.hidden` on the server, or takes it out.
    pub(super) fn set_hidden(&self, path: &str, hidden: bool) -> Result<()> {
        validate_remote_path(path)?;
        let endpoint = format!("/files/{}", encode_path(path));
        self.mutate_json::<FileInfo>("PATCH", &endpoint, json!({ "hidden": hidden })).map(|_| ())
    }

    pub(super) fn delete(&self, path: &str, confirm: bool) -> Result<()> {
        validate_remote_path(path)?;
        let endpoint = format!(
            "/files/{}?confirm={confirm}",
            encode_path(path)
        );
        self.mutate_empty("DELETE", &endpoint, None)
    }

    pub(super) fn remove_empty_directory(&self, path: &str) -> Result<()> {
        validate_remote_path(path)?;
        let endpoint = format!("/empty-directories/{}", encode_path(path));
        self.mutate_empty("DELETE", &endpoint, None)
    }

    pub(super) fn download(&self, item: &FileInfo, dir: &Path, limit: Option<u64>) -> Result<PathBuf> {
        validate_remote_path(&item.path)?;
        validate_file_name(&item.name)?;
        #[cfg(windows)]
        crate::windows::validate_name(&item.name)?;
        let (route, name) = if item.is_dir {
            ("/stream/archive", format!("{}.zip", item.name))
        } else {
            ("/stream/download", item.name.clone())
        };
        let endpoint = format!("{route}/{}", encode_path(&item.path));
        let response = self.call("GET", &endpoint, None)?;
        let target = dir.join(name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&target)
            .with_context(|| {
                format!(
                    "cannot create {} without overwriting an existing file",
                    target.display()
                )
            })?;
        // In chunks, so a cancelled transfer stops mid-file.
        let mut reader = response.into_reader();
        let copied = crate::progress::attempt(|| -> Result<()> {
            let mut buffer = vec![0u8; 1024 * 1024];
            let mut written = 0u64;
            loop {
                crate::progress::check()?;
                let read = reader.read(&mut buffer)?;
                if read == 0 {
                    return Ok(());
                }
                written += read as u64;
                if limit.is_some_and(|limit| written > limit) {
                    anyhow::bail!("the file is larger than {}", crate::format::file_size(limit.unwrap_or_default()));
                }
                std::io::Write::write_all(&mut file, &buffer[..read])?;
                crate::progress::advance(read as u64);
            }
        });
        if let Err(error) = copied {
            drop(file);
            let _ = fs::remove_file(&target);
            return Err(error).with_context(|| format!("cannot download {}", item.path));
        }
        Ok(target)
    }

    pub(super) fn thumbnail(&self, path: &str, width: u32, height: u32) -> Result<Vec<u8>> {
        validate_remote_path(path)?;
        let endpoint = format!(
            "/stream/thumbnail/{}?width={width}&height={height}",
            encode_path(path)
        );
        let response = self.call("GET", &endpoint, None)?;
        read_limited(response, MAX_THUMBNAIL_BYTES, "thumbnail")
    }

    pub(super) fn copy(&self, source: &str, destination: &str) -> Result<()> {
        validate_remote_path(source)?;
        validate_remote_path(destination)?;
        let mut job: JobStatus = self.mutate_json_with_agent(
            &self.job_agent,
            "POST",
            "/jobs",
            json!({ "type": "copy", "sourcePath": source, "destPath": destination }),
        )?;
        anyhow::ensure!(!job.id.is_empty(), "server returned a copy job without an id");
        let deadline = Instant::now() + COPY_TIMEOUT;
        loop {
            match job.state {
                JobState::Completed => return Ok(()),
                JobState::Failed => anyhow::bail!(
                    "copy failed: {}",
                    job.error.unwrap_or_else(|| "server reported an unspecified error".into())
                ),
                JobState::Cancelled => anyhow::bail!("copy was cancelled on the server"),
                JobState::Pending | JobState::Running => {}
            }
            let now = Instant::now();
            // The user's Cancel, between polls: the server's job stops too.
            if let Err(cancelled) = crate::progress::check() {
                if let Err(error) = self.cancel_job(&job.id) {
                    log::warn!("the server did not cancel copy job {}: {error:#}", job.id);
                }
                return Err(cancelled);
            }
            if now >= deadline {
                match self.cancel_job(&job.id) {
                    Ok(()) => anyhow::bail!(
                        "copy did not finish before the 30-minute timeout; server cancellation was requested"
                    ),
                    Err(error) => anyhow::bail!(
                        "copy did not finish before the 30-minute timeout; cancellation request failed: {error:#}"
                    ),
                }
            }
            thread::sleep(COPY_POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
            let endpoint = format!("/jobs/{}", encode_component(&job.id));
            job = self.get_with_agent(&self.job_agent, &endpoint)?;
        }
    }

    /// `DELETE /jobs/{id}`: asks the server to stop a job.
    fn cancel_job(&self, id: &str) -> Result<()> {
        let endpoint = format!("/jobs/{}", encode_component(id));
        self.mutate_empty_with_agent(&self.job_agent, "DELETE", &endpoint, None)
    }

    pub(super) fn import_file(&self, source: &Path, parent: &str) -> Result<FileInfo> {
        validate_remote_path(parent)?;
        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .context("import source must have a valid UTF-8 file name")?;
        validate_file_name(name)?;
        let metadata = fs::symlink_metadata(source)
            .with_context(|| format!("cannot inspect import source {}", source.display()))?;
        anyhow::ensure!(
            !metadata.file_type().is_symlink(),
            "symbolic links cannot be imported"
        );
        let target = join_remote_path(parent, name);
        self.import_path(source, &target)?;
        Ok(file_info_from_metadata(name, &target, &metadata))
    }

    pub(super) fn list_shares(&self) -> Result<Vec<ShareSummary>> {
        Ok(self.get::<ShareListResponse>("/shares")?.shares)
    }

    pub(super) fn create_share(
        &self,
        path: &str,
        permissions: SharePermissions,
        expires_in_seconds: Option<i64>,
    ) -> Result<ShareSummary> {
        validate_remote_path(path)?;
        if let Some(seconds) = expires_in_seconds {
            anyhow::ensure!(
                seconds > 0,
                "share expiry must be a positive number of seconds"
            );
        }
        let mut request = json!({ "path": path, "permissions": permissions });
        if let Some(seconds) = expires_in_seconds {
            request["expiresInSeconds"] = json!(seconds);
        }
        let created: CreatedShare = self.mutate_json("POST", "/shares", request)?;
        Ok(ShareSummary {
            id: created.id,
            token: created.token,
            url: created.url,
            file_name: created.file_name,
            path: path.to_owned(),
            permissions: created.permissions,
            max_upload_bytes: created.max_upload_bytes,
            is_folder: created.is_folder,
            created_at: created.created_at,
            expires_at: created.expires_at,
        })
    }

    pub(super) fn update_share(
        &self,
        id: &str,
        permissions: SharePermissions,
        max_upload_bytes: Option<i64>,
    ) -> Result<ShareSummary> {
        anyhow::ensure!(!id.is_empty(), "share id is required");
        let endpoint = format!("/shares/{}", encode_component(id));
        let mut request = json!({ "permissions": permissions });
        if let Some(bytes) = max_upload_bytes {
            request["maxUploadBytes"] = json!(bytes);
        }
        self.mutate_json("PATCH", &endpoint, request)
    }

    pub(super) fn revoke_share(&self, id: &str) -> Result<()> {
        anyhow::ensure!(!id.is_empty(), "share id is required");
        let endpoint = format!("/shares/{}", encode_component(id));
        self.mutate_empty("DELETE", &endpoint, None)
    }

    fn import_path(&self, source: &Path, target: &str) -> Result<()> {
        let metadata = fs::symlink_metadata(source)
            .with_context(|| format!("cannot inspect import source {}", source.display()))?;
        anyhow::ensure!(
            !metadata.file_type().is_symlink(),
            "symbolic links cannot be imported"
        );
        if metadata.is_dir() {
            self.create_upload_directory(target)?;
            for entry in fs::read_dir(source)
                .with_context(|| format!("cannot read import directory {}", source.display()))?
            {
                let entry = entry.with_context(|| {
                    format!("cannot read import directory {}", source.display())
                })?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("import source contains a non-UTF-8 file name"))?;
                validate_file_name(&name)?;
                self.import_path(&entry.path(), &join_remote_path(target, &name))?;
            }
            return Ok(());
        }
        anyhow::ensure!(
            metadata.is_file(),
            "import source is not a regular file or directory"
        );
        self.upload_file(source, target, metadata.len())
    }

    fn create_upload_directory(&self, path: &str) -> Result<()> {
        let endpoint = format!("/stream/upload/{}", encode_path(path));
        let headers = [("X-Create-Only", "true"), ("X-Upload-Type", "directory")];
        let response = self.call_bytes("POST", &endpoint, &headers, &[])?;
        let result: UploadResponse = self.decode_json(response)?;
        anyhow::ensure!(result.complete, "server did not complete directory creation");
        Ok(())
    }

    fn upload_file(&self, source: &Path, target: &str, size: u64) -> Result<()> {
        let total_size =
            i64::try_from(size).context("file is too large for the server upload protocol")?;
        let chunk_size = UPLOAD_CHUNK_SIZE as i64;
        let total_chunks = if total_size == 0 {
            1
        } else {
            1 + (total_size - 1) / chunk_size
        };
        let checksum = checksum_file(source)?;
        let checksum_header = format!("sha256:{checksum}");
        let upload_id = new_upload_id();
        let endpoint = format!("/stream/upload/{}", encode_path(target));
        let chunks_header = total_chunks.to_string();
        let chunk_size_header = chunk_size.to_string();
        let total_size_header = total_size.to_string();
        let mut file = File::open(source)
            .with_context(|| format!("cannot open import source {}", source.display()))?;
        let mut buffer = vec![0u8; UPLOAD_CHUNK_SIZE];

        crate::progress::attempt(|| -> Result<()> {
            for index in 0..total_chunks {
                crate::progress::check()?;
                let offset = index * chunk_size;
                let bytes_this_chunk = (total_size - offset).min(chunk_size) as usize;
                file.read_exact(&mut buffer[..bytes_this_chunk])
                    .with_context(|| format!("cannot read import source {}", source.display()))?;
                if index == total_chunks - 1 {
                    let mut extra = [0u8; 1];
                    anyhow::ensure!(
                        file.read(&mut extra)? == 0,
                        "import source changed while it was being uploaded"
                    );
                }

                let index_header = index.to_string();
                let headers = [
                    ("Content-Type", "application/octet-stream"),
                    ("X-Upload-ID", upload_id.as_str()),
                    ("X-Chunk-Index", index_header.as_str()),
                    ("X-Total-Chunks", chunks_header.as_str()),
                    ("X-Chunk-Size", chunk_size_header.as_str()),
                    ("X-Total-Size", total_size_header.as_str()),
                    ("X-Create-Only", "true"),
                    ("X-Checksum", checksum_header.as_str()),
                ];
                let header_count = if index == total_chunks - 1 { 8 } else { 7 };
                let response = self.call_bytes(
                    "POST",
                    &endpoint,
                    &headers[..header_count],
                    &buffer[..bytes_this_chunk],
                )?;
                let result: UploadResponse = self.decode_json(response)?;
                crate::progress::advance(bytes_this_chunk as u64);
                if index == total_chunks - 1 {
                    anyhow::ensure!(result.complete, "server did not complete file upload");
                }
            }
            Ok(())
        })
    }

    fn get<T: DeserializeOwned>(&self, endpoint: &str) -> Result<T> {
        self.get_with_agent(&self.agent, endpoint)
    }

    fn get_with_agent<T: DeserializeOwned>(
        &self,
        agent: &ureq::Agent,
        endpoint: &str,
    ) -> Result<T> {
        let response = self.call_with_agent(agent, "GET", endpoint, None)?;
        self.decode_json(response)
    }

    fn mutate_json<T: DeserializeOwned>(
        &self,
        method: &str,
        endpoint: &str,
        body: Value,
    ) -> Result<T> {
        self.mutate_json_with_agent(&self.agent, method, endpoint, body)
    }

    fn mutate_json_with_agent<T: DeserializeOwned>(
        &self,
        agent: &ureq::Agent,
        method: &str,
        endpoint: &str,
        body: Value,
    ) -> Result<T> {
        let response = self.call_with_agent(agent, method, endpoint, Some(body))?;
        self.decode_json(response)
    }

    fn mutate_empty(
        &self,
        method: &str,
        endpoint: &str,
        body: Option<Value>,
    ) -> Result<()> {
        self.mutate_empty_with_agent(&self.agent, method, endpoint, body)
    }

    fn mutate_empty_with_agent(
        &self,
        agent: &ureq::Agent,
        method: &str,
        endpoint: &str,
        body: Option<Value>,
    ) -> Result<()> {
        let response = self.call_with_agent(agent, method, endpoint, body)?;
        let _ = read_limited(response, MAX_JSON_BYTES, "server response")?;
        Ok(())
    }

    fn decode_json<T: DeserializeOwned>(&self, response: ureq::Response) -> Result<T> {
        let bytes = read_limited(response, MAX_JSON_BYTES, "server response")?;
        serde_json::from_slice(&bytes).context("invalid JSON response from BoxBox server")
    }

    fn call(
        &self,
        method: &str,
        endpoint: &str,
        body: Option<Value>,
    ) -> Result<ureq::Response> {
        self.call_with_agent(&self.agent, method, endpoint, body)
    }

    fn call_with_agent(
        &self,
        agent: &ureq::Agent,
        method: &str,
        endpoint: &str,
        body: Option<Value>,
    ) -> Result<ureq::Response> {
        let request = self.request_with_agent(agent, method, endpoint)?;
        let result = match body {
            Some(body) => request.send_json(body),
            None => request.call(),
        };
        handle_result(result)
    }

    fn call_bytes(
        &self,
        method: &str,
        endpoint: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<ureq::Response> {
        let mut request = self.request(method, endpoint)?;
        for &(name, value) in headers {
            request = request.set(name, value);
        }
        handle_result(request.send_bytes(body))
    }

    fn request(&self, method: &str, endpoint: &str) -> Result<ureq::Request> {
        self.request_with_agent(&self.agent, method, endpoint)
    }

    fn request_with_agent(
        &self,
        agent: &ureq::Agent,
        method: &str,
        endpoint: &str,
    ) -> Result<ureq::Request> {
        let base = self.api_base.as_deref().ok_or_else(|| {
            anyhow::anyhow!(
                "BOXBOX_URL must be an http(s) URL without credentials, query, or fragment"
            )
        })?;
        let url = format!("{base}{endpoint}");
        let mut request = agent.request(method, &url);
        if let Some(token) = &self.token {
            request = request.set("Authorization", &format!("Bearer {token}"));
        }
        Ok(request)
    }
}

fn handle_result(
    result: std::result::Result<ureq::Response, ureq::Error>,
) -> Result<ureq::Response> {
    match result {
        Ok(response) => Ok(response),
        Err(ureq::Error::Status(code, response)) => {
            let body =
                read_limited(response, MAX_ERROR_BYTES, "error response").unwrap_or_default();
            let message = std::str::from_utf8(&body)
                .ok()
                .and_then(super::server_message)
                .unwrap_or_else(|| format!("HTTP {code}"));
            if code == 401 {
                return Err(super::Unauthorized(message).into());
            }
            anyhow::bail!(message)
        }
        Err(ureq::Error::Transport(_)) => anyhow::bail!("cannot reach BoxBox server"),
    }
}

fn read_limited(response: ureq::Response, max_bytes: usize, label: &str) -> Result<Vec<u8>> {
    let limit = u64::try_from(max_bytes).unwrap_or(u64::MAX).saturating_add(1);
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(limit)
        .read_to_end(&mut bytes)
        .with_context(|| format!("cannot read {label}"))?;
    anyhow::ensure!(
        bytes.len() <= max_bytes,
        "{label} exceeds the {max_bytes}-byte limit"
    );
    Ok(bytes)
}

fn validate_server_url(base: &str) -> Result<String> {
    let value = base.trim_end_matches('/');
    let (scheme, remainder) = value
        .split_once("://")
        .context("BOXBOX_URL must include an http(s) scheme")?;
    anyhow::ensure!(
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"),
        "BOXBOX_URL must use http or https"
    );
    anyhow::ensure!(
        !value.contains(['?', '#'])
            && !value.chars().any(|character| character.is_control() || character.is_whitespace()),
        "BOXBOX_URL cannot contain a query, fragment, or whitespace"
    );
    let authority = remainder.split('/').next().unwrap_or_default();
    anyhow::ensure!(!authority.is_empty(), "BOXBOX_URL must include a host");
    anyhow::ensure!(
        !authority.contains('@'),
        "BOXBOX_URL must not contain user credentials"
    );
    Ok(value.to_owned())
}

fn validate_remote_path(path: &str) -> Result<()> {
    if path.is_empty() {
        return Ok(());
    }
    anyhow::ensure!(
        !path.starts_with('/')
            && !path.ends_with('/')
            && !path.contains('\\')
            && !path.contains('\0'),
        "invalid remote path"
    );
    for segment in path.split('/') {
        anyhow::ensure!(
            !matches!(segment, "" | "." | "..") && !segment.chars().any(char::is_control),
            "invalid remote path"
        );
    }
    ensure_no_escape(path)
}

fn validate_file_name(name: &str) -> Result<()> {
    anyhow::ensure!(
        !matches!(name, "" | "." | "..")
            && !name.contains(['/', '\\', '\0'])
            && !name.chars().any(char::is_control),
        "unsafe file name"
    );
    ensure_no_escape(name)
}

/// The server decodes a path once more after the HTTP layer, so `a%20b` would
/// name `a b` there: a different file. Such names are refused rather than sent.
fn ensure_no_escape(text: &str) -> Result<()> {
    let escaped = text
        .as_bytes()
        .windows(3)
        .any(|window| window[0] == b'%' && window[1].is_ascii_hexdigit() && window[2].is_ascii_hexdigit());
    anyhow::ensure!(!escaped, "{text:?} contains a %-escape, which a BoxBox server would read as another name");
    Ok(())
}

fn join_remote_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

fn checksum_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)
        .with_context(|| format!("cannot open import source {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; UPLOAD_CHUNK_SIZE];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("cannot read import source {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut output = String::with_capacity(64);
    for byte in digest {
        write!(&mut output, "{byte:02x}").expect("writing to a string cannot fail");
    }
    Ok(output)
}

fn new_upload_id() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = NEXT_UPLOAD_ID.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}-{:x}", std::process::id(), timestamp, counter)
}

fn file_info_from_metadata(name: &str, path: &str, metadata: &fs::Metadata) -> FileInfo {
    let mod_time = metadata.modified().ok().and_then(super::mod_time);
    FileInfo {
        name: name.to_owned(),
        path: path.to_owned(),
        size: if metadata.is_file() { metadata.len() } else { 0 },
        is_dir: metadata.is_dir(),
        hidden: crate::api::Hidden::No,
        mod_time,
    }
}

#[derive(Deserialize)]
struct ShareListResponse {
    shares: Vec<ShareSummary>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatedShare {
    id: String,
    token: String,
    url: String,
    file_name: String,
    permissions: super::SharePermissions,
    max_upload_bytes: i64,
    is_folder: bool,
    created_at: String,
    #[serde(default, deserialize_with = "super::deserialize_expiry")]
    expires_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct JobStatus {
    id: String,
    state: JobState,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum JobState {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}
#[derive(Debug, Deserialize)]
struct UploadResponse {
    complete: bool,
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::mpsc;

    use super::*;

    /// A server whose copy job never finishes; sends each request line it gets.
    fn endless_copy_server() -> (String, mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (requests, received) = mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut length = 0;
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    header.clear();
                }
                reader.by_ref().take(length).read_to_end(&mut Vec::new()).unwrap();
                let body = if line.starts_with("DELETE") { "" } else { r#"{"id":"j1","state":"running"}"# };
                // Reported before the reply, so the client cannot finish first.
                if requests.send(line.trim().to_string()).is_err() {
                    return;
                }
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        (url, received)
    }

    #[test]
    fn names_the_server_would_decode_again_are_refused() {
        assert!(validate_file_name("report%20.txt").is_err());
        assert!(validate_remote_path("media/100%2f/a.txt").is_err());
        assert!(validate_file_name("100% done.txt").is_ok());
        assert!(validate_file_name("50%.txt").is_ok());
    }

    #[test]
    fn cancel_stops_a_server_copy_and_its_job() {
        let (url, requests) = endless_copy_server();
        let remote = RemoteApi::new(&url, None);
        let progress = crate::progress::Progress::default();
        let cancel = progress.clone();
        let copy = thread::spawn(move || progress.scope(|| remote.copy("media/a", "media/b")));
        assert!(requests.recv().unwrap().starts_with("POST /api/v1/jobs "));
        assert!(requests.recv().unwrap().starts_with("GET /api/v1/jobs/j1 "), "it polls the job");
        cancel.cancel();
        let error = copy.join().unwrap().expect_err("a cancelled copy fails");
        assert_eq!(error.to_string(), "Cancelled");
        let asked: Vec<String> = requests.try_iter().collect();
        assert!(asked.iter().any(|line| line.starts_with("DELETE /api/v1/jobs/j1 ")), "the server's job was cancelled: {asked:?}");
    }

    #[test]
    fn remote_v07_identity_access_shared_and_trash_roundtrip() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            for _ in 0..7 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                reader.read_line(&mut req_line).unwrap();
                let mut length = 0;
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    header.clear();
                }
                let mut req_body = vec![0u8; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let (status, body) = if req_line.starts_with("GET /api/v1/auth/me ") {
                    ("200 OK", r#"{"username":"sam","displayName":"Sam Patel","role":"member","serverName":"Home Lab"}"#)
                } else if req_line.starts_with("GET /api/v1/people/my-access ") {
                    ("200 OK", r#"{"username":"sam","role":"member","entries":[{"path":"Media/Photos","mountName":"Media","name":"Photos","isDir":true,"level":"view","source":"Folder grant","available":true}]}"#)
                } else if req_line.starts_with("GET /api/v1/shares/with-me ") {
                    ("200 OK", r#"{"items":[{"id":"ds1","path":"Media/Photos","name":"Photos","isDir":true,"recipient":"sam","grantedBy":"mira","level":"view","available":true}]}"#)
                } else if req_line.starts_with("POST /api/v1/trash ") || req_line.starts_with("GET /api/v1/trash ") {
                    ("200 OK", r#"{"items":[{"id":"t1","mountName":"Media","originalPath":"Media/Photos/beach.jpg","name":"beach.jpg","isDir":false,"size":17,"deletedBy":"sam","deletedAt":"2026-12-25T10:00:00Z","expiresAt":"2027-01-24T10:00:00Z"}]}"#)
                } else if req_line.starts_with("POST /api/v1/trash/restore ") {
                    ("409 Conflict", r#"{"error":"An item already exists at the original location.","code":"TRASH_CONFLICT"}"#)
                } else if req_line.starts_with("POST /api/v1/trash/empty ") {
                    ("200 OK", r#"{"removed":1}"#)
                } else {
                    ("404 Not Found", r#"{"error":"not found"}"#)
                };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });

        let api = crate::api::Api::new(&url, Some("boxbox_client_test".into()));
        let me = api.remote_identity().unwrap().unwrap();
        assert_eq!(me.username, "sam");
        assert_eq!(me.role, "member");
        assert_eq!(api.my_access().unwrap().len(), 1);
        assert_eq!(api.shared_with_me().unwrap().len(), 1);
        let moved = api.move_to_trash("Media/Photos/beach.jpg").unwrap();
        assert_eq!(moved.id, "t1");
        assert_eq!(api.trash().unwrap().len(), 1);
        assert!(api.restore_trash("t1").is_err(), "conflict must never silently overwrite");
        assert_eq!(api.empty_trash().unwrap(), 1);
        handle.join().unwrap();
    }
}

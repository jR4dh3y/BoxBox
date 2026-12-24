//! Reads a server's share links for the Shared and Expiry columns. Each folder
//! load asks again, so a link made or ended elsewhere shows up on the next one.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, Task};

use super::Workspace;
use crate::api::Api;
use crate::components::{Column, Table};
use crate::share_status::ShareStatuses;

/// Numbers reads in the order they start, so the newest one wins.
static READS: AtomicU64 = AtomicU64::new(0);

struct ExpiryTimer {
    api: Arc<Api>,
    read: u64,
    _task: Task<()>,
}

/// The providers being read, each with whether another read was asked for
/// while it ran, plus one expiry timer per provider. Panes on one server share
/// both its read and its expiry schedule.
#[derive(Default)]
pub(crate) struct ShareReads {
    running: Vec<(Arc<Api>, bool)>,
    expiry: Vec<ExpiryTimer>,
    #[cfg(test)]
    pub(crate) clock_offset_ms: i64,
}

impl ShareReads {
    /// Whether a read of `api` may start now; otherwise one more is queued.
    fn start(&mut self, api: &Arc<Api>) -> bool {
        match self.running.iter_mut().find(|(running, _)| Arc::ptr_eq(running, api)) {
            Some((_, again)) => {
                *again = true;
                false
            }
            None => {
                self.running.push((api.clone(), false));
                true
            }
        }
    }

    /// Ends `api`'s read and says whether another was asked for meanwhile.
    fn finish(&mut self, api: &Arc<Api>) -> bool {
        let Some(index) = self.running.iter().position(|(running, _)| Arc::ptr_eq(running, api)) else { return false };
        self.running.swap_remove(index).1
    }

    /// Replaces `api`'s expiry timer unless a newer read already installed one.
    /// Dropping the replaced `Task` cancels the old timer immediately.
    fn set_expiry(&mut self, api: Arc<Api>, read: u64, task: Task<()>) {
        if let Some(entry) = self.expiry.iter_mut().find(|entry| Arc::ptr_eq(&entry.api, &api)) {
            if entry.read > read {
                return;
            }
            entry.read = read;
            entry._task = task;
        } else {
            self.expiry.push(ExpiryTimer { api, read, _task: task });
        }
    }

    fn clear_expiry_if(&mut self, api: &Arc<Api>, read: u64) {
        if let Some(index) = self.expiry.iter().position(|entry| Arc::ptr_eq(&entry.api, api) && entry.read <= read) {
            self.expiry.swap_remove(index);
        }
    }

    fn clear_expiry(&mut self, api: &Arc<Api>) {
        if let Some(index) = self.expiry.iter().position(|entry| Arc::ptr_eq(&entry.api, api)) {
            self.expiry.swap_remove(index);
        }
    }

    fn clock_offset_ms(&self) -> i64 {
        #[cfg(test)]
        {
            self.clock_offset_ms
        }
        #[cfg(not(test))]
        {
            0
        }
    }

    fn now_millis(&self) -> i64 {
        chrono::Utc::now().timestamp_millis().saturating_add(self.clock_offset_ms())
    }
}

impl Workspace {
    /// Whether the folder lists show a share column.
    pub(crate) fn shows_share_columns(&self) -> bool {
        let columns = self.preferences.columns(Table::Files).columns(Table::Files);
        columns.contains(&Column::Shared) || columns.contains(&Column::Expiry)
    }

    /// Reads `api`'s links off the UI thread and gives them to every pane on it.
    /// This computer has no share links, so a local provider is left alone.
    pub(crate) fn load_share_status(&mut self, api: Arc<Api>, cx: &mut Context<Self>) {
        if !api.capabilities().shares || !self.shows_share_columns() || !self.share_reads.start(&api) {
            return;
        }
        let read_id = READS.fetch_add(1, Ordering::Relaxed) + 1;
        let clock_offset_ms = self.share_reads.clock_offset_ms();
        cx.spawn(async move |this, cx| {
            let request = api.clone();
            let statuses = cx
                .background_executor()
                .spawn(async move {
                    // Claiming links that may be gone is worse than showing none.
                    match request.list_shares() {
                        Ok(shares) => crate::share_status::statuses(&shares, chrono::Utc::now().timestamp_millis().saturating_add(clock_offset_ms)),
                        Err(error) => {
                            log::debug!("cannot read share links: {error:#}");
                            ShareStatuses::default()
                        }
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.apply_share_status(api.clone(), read_id, statuses, cx);
                if this.share_reads.finish(&api) {
                    this.load_share_status(api, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn apply_share_status(&mut self, api: Arc<Api>, read_id: u64, mut statuses: ShareStatuses, cx: &mut Context<Self>) {
        let now = self.share_reads.now_millis();
        statuses.expire(now);
        let next_wait = statuses.next_expiry_wait(now);
        let shared = Arc::new(statuses);
        let mut applied = false;
        let mut has_provider_pane = false;
        for id in self.all_pane_ids() {
            if let Some(pane) = self.pane_mut_by_id(id).filter(|pane| Arc::ptr_eq(&pane.api, &api)) {
                has_provider_pane = true;
                if pane.set_shares(api.clone(), read_id, shared.clone()) {
                    applied = true;
                }
            }
        }
        if applied {
            self.schedule_share_expiry(api, read_id, shared, next_wait, cx);
            cx.notify();
        } else if !has_provider_pane {
            self.share_reads.clear_expiry(&api);
        }
    }

    fn schedule_share_expiry(&mut self, api: Arc<Api>, read_id: u64, shared: Arc<ShareStatuses>, wait: Option<Duration>, cx: &mut Context<Self>) {
        let Some(delay) = wait else {
            self.share_reads.clear_expiry_if(&api, read_id);
            return;
        };
        let target_api = api.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                this.expire_share_status(target_api, read_id, shared, cx);
            })
            .ok();
        });
        self.share_reads.set_expiry(api, read_id, task);
    }

    fn expire_share_status(&mut self, api: Arc<Api>, read_id: u64, shared: Arc<ShareStatuses>, cx: &mut Context<Self>) {
        let still_current = self.all_pane_ids().into_iter().any(|id| self.pane_by_id(id).is_some_and(|pane| pane.has_shares_read(&api, read_id)));
        if !still_current {
            self.share_reads.clear_expiry_if(&api, read_id);
            return;
        }
        let now = self.share_reads.now_millis();
        let next_shared = if shared.next_expiry().is_some_and(|deadline| deadline <= now) {
            let mut updated = (*shared).clone();
            if updated.expire(now) {
                let updated = Arc::new(updated);
                for id in self.all_pane_ids() {
                    if let Some(pane) = self.pane_mut_by_id(id).filter(|pane| pane.has_shares_read(&api, read_id)) {
                        pane.set_shares(api.clone(), read_id, updated.clone());
                    }
                }
                cx.notify();
                updated
            } else {
                shared
            }
        } else {
            shared
        };
        let next_wait = next_shared.next_expiry_wait(now);
        self.schedule_share_expiry(api, read_id, next_shared, next_wait, cx);
    }

    /// Reads the links of every server a pane shows, once each.
    pub(crate) fn load_all_share_status(&mut self, cx: &mut Context<Self>) {
        let mut apis: Vec<Arc<Api>> = Vec::new();
        for id in self.all_pane_ids() {
            let Some(pane) = self.pane_by_id(id) else { continue };
            if !apis.iter().any(|api| Arc::ptr_eq(api, &pane.api)) {
                apis.push(pane.api.clone());
            }
        }
        for api in apis {
            self.load_share_status(api, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Mutex;

    use gpui::{Entity, TestAppContext, VisualTestContext};

    use super::super::{bind_keys, parity_test::TestConfig, startup, Fonts};
    use super::*;
    use crate::components::ColumnLayout;
    use crate::share_status::ShareStatus;

    #[test]
    fn a_provider_has_one_read_and_queues_one_more() {
        let (one, two) = (Arc::new(Api::new("http://127.0.0.1:1", None)), Arc::new(Api::new("http://127.0.0.1:2", None)));
        let mut reads = ShareReads::default();
        assert!(reads.start(&one));
        assert!(reads.start(&two), "another server reads at the same time");
        assert!(!reads.start(&one) && !reads.start(&one));
        assert!(reads.finish(&one), "the asks during the read queue one more");
        assert!(!reads.finish(&two));
        assert!(reads.start(&one));
    }

    struct MockServer {
        url: String,
        shares_body: Arc<Mutex<String>>,
        shares_hits: Arc<AtomicUsize>,
        search_fail: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = std::net::TcpStream::connect(self.url.trim_start_matches("http://"));
        }
    }

    impl MockServer {
        fn start(initial_shares: String) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let shares_body = Arc::new(Mutex::new(initial_shares));
            let shares_hits = Arc::new(AtomicUsize::new(0));
            let search_fail = Arc::new(AtomicBool::new(false));
            let stop = Arc::new(AtomicBool::new(false));
            let (body_ref, hits_ref, fail_ref, stop_ref) = (shares_body.clone(), shares_hits.clone(), search_fail.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop_ref.load(Ordering::SeqCst) {
                    let Ok((mut stream, _)) = listener.accept() else { break };
                    if stop_ref.load(Ordering::SeqCst) {
                        break;
                    }
                    let mut request = String::new();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    if reader.read_line(&mut request).is_err() {
                        continue;
                    }
                    while reader.read_line(&mut request).is_ok_and(|read| read > 2) {}
                    let target = request.split_whitespace().nth(1).unwrap_or("");
                    let (status, body) = if target.starts_with("/api/v1/shares") {
                        hits_ref.fetch_add(1, Ordering::SeqCst);
                        ("200 OK", body_ref.lock().unwrap().clone())
                    } else if target.starts_with("/api/v1/search") {
                        if fail_ref.load(Ordering::SeqCst) {
                            ("500 Internal Server Error", r#"{"error":"search failed"}"#.to_string())
                        } else {
                            (
                                "200 OK",
                                r#"{"path":"media","query":"report","results":[{"name":"report.txt","path":"media/report.txt","size":12,"isDir":false,"hidden":false,"modTime":"2026-12-01T00:00:00Z"}],"count":1}"#.to_string(),
                            )
                        }
                    } else if target.starts_with("/api/v1/files/list/") {
                        (
                            "200 OK",
                            r#"{"path":"media","items":[{"name":"report.txt","size":12,"isDir":false,"hidden":false,"modTime":"2026-12-01T00:00:00Z"}]}"#.to_string(),
                        )
                    } else if target.starts_with("/api/v1/files/stats") {
                        ("200 OK", r#"{"drives":[]}"#.to_string())
                    } else if target.starts_with("/api/v1/files/") {
                        ("200 OK", r#"{"roots":[]}"#.to_string())
                    } else {
                        ("404 Not Found", r#"{"error":"not found"}"#.to_string())
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            Self { url, shares_body, shares_hits, search_fail, stop }
        }
    }

    fn share_json(id: &str, path: &str, expires_at: Option<&str>) -> String {
        let expires = match expires_at {
            Some(ts) => format!(r#","expiresAt":"{ts}""#),
            None => String::new(),
        };
        format!(
            r#"{{"id":"{id}","token":"tok-{id}","url":"/s/tok-{id}","fileName":"report.txt","path":"{path}","permissions":{{"view":true,"download":false,"upload":false,"delete":false,"manage":false}},"maxUploadBytes":0,"isFolder":false,"createdAt":"2026-12-01T00:00:00Z"{expires}}}"#
        )
    }

    fn open_workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext, TestConfig) {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("boxbox-share-status-{}-{stamp}", std::process::id()));
        let folder = root.join("files");
        let config = TestConfig::new(root);
        std::fs::create_dir_all(&folder).unwrap();
        let api = Api::local_with_root(folder).unwrap();
        cx.update(bind_keys);
        cx.update(crate::components::text_field_bind_keys);
        // These run on the real filesystem and system services, whose threads wake the app.
        cx.executor().allow_parking();
        let (view, cx) = cx.add_window_view(|window, cx| {
            Workspace::new(
                startup::Startup::deferred(api, "home"),
                Fonts { sans: "sans-serif".into(), mono: "monospace".into() },
                window,
                cx,
            )
        });
        cx.run_until_parked();
        (view, cx, config)
    }

    fn wait_for(cx: &mut gpui::VisualTestContext, mut ready: impl FnMut(&mut gpui::VisualTestContext) -> bool) {
        for _ in 0..200 {
            cx.run_until_parked();
            if ready(cx) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for background server response");
    }

    #[gpui::test]
    fn completed_search_refreshes_share_status_for_searched_provider(cx: &mut TestAppContext) {
        let (view, cx, _config) = open_workspace(cx);
        let server_a = MockServer::start(r#"{"shares":[]}"#.into());
        let server_b = MockServer::start(r#"{"shares":[]}"#.into());
        let api_a = Arc::new(Api::new(&server_a.url, None));
        let api_b = Arc::new(Api::new(&server_b.url, None));

        view.update(cx, |workspace, cx| {
            let layout = ColumnLayout::new(Table::Files).toggled(Table::Files, Column::Shared).toggled(Table::Files, Column::Expiry);
            workspace.resize_columns(Table::Files, layout, cx);
            workspace.navigate_to(workspace.active_pane, api_a.clone(), "media".into(), cx);
        });
        wait_for(cx, |_| server_a.shares_hits.load(Ordering::SeqCst) >= 1);
        let pane_a = view.read_with(cx, |workspace, _| workspace.active_pane.0);

        // Open a second tab on server B so server B is the active provider while server A sits behind it.
        view.update(cx, |workspace, cx| workspace.open_tab_with(api_b.clone(), "media".into(), cx));
        wait_for(cx, |_| server_b.shares_hits.load(Ordering::SeqCst) >= 1);
        let hits_a_before = server_a.shares_hits.load(Ordering::SeqCst);
        let hits_b_before = server_b.shares_hits.load(Ordering::SeqCst);

        // Another client creates a share on server A while the folder is open.
        *server_a.shares_body.lock().unwrap() = format!(r#"{{"shares":[{}]}}"#, share_json("s1", "media/report.txt", None));

        // Run a search on server A's background pane; its completion must refresh server A, not active server B.
        view.update(cx, |workspace, cx| {
            workspace.pane_mut_by_id(pane_a).unwrap().set_search_input("report".into());
            workspace.run_search(pane_a, cx);
        });
        wait_for(cx, |cx| {
            view.read_with(cx, |workspace, _| {
                workspace.pane_by_id(pane_a).unwrap().share_status("media/report.txt") == Some(&ShareStatus { links: 1, expires_at: None })
            })
        });
        assert!(server_a.shares_hits.load(Ordering::SeqCst) > hits_a_before, "server A's shares must refresh after search succeeds");
        assert_eq!(server_b.shares_hits.load(Ordering::SeqCst), hits_b_before, "active server B must not be refreshed by server A's search");

        // A failed search must not trigger another share read.
        let hits_a_after_success = server_a.shares_hits.load(Ordering::SeqCst);
        server_a.search_fail.store(true, Ordering::SeqCst);
        view.update(cx, |workspace, cx| {
            workspace.pane_mut_by_id(pane_a).unwrap().set_search_input("report2".into());
            workspace.run_search(pane_a, cx);
        });
        wait_for(cx, |cx| {
            view.read_with(cx, |workspace, _| matches!(workspace.pane_by_id(pane_a).unwrap().search, crate::pane::Search::Failed(_)))
        });
        assert_eq!(server_a.shares_hits.load(Ordering::SeqCst), hits_a_after_success, "a failed search must not re-read shares");
    }

    #[gpui::test]
    fn workspace_share_status_updates_at_individual_expiry_deadlines(cx: &mut TestAppContext) {
        let (view, cx, _config) = open_workspace(cx);
        let base = chrono::Utc::now();
        let t1 = base + chrono::Duration::seconds(10);
        let t2 = base + chrono::Duration::seconds(30);
        let t1_rfc = t1.to_rfc3339();
        let t2_rfc = t2.to_rfc3339();
        let t2_ms = t2.timestamp_millis();
        let shares = format!(
            r#"{{"shares":[{},{},{},{}]}}"#,
            share_json("a1", "media/a.txt", Some(&t1_rfc)),
            share_json("a2", "media/a.txt", Some(&t2_rfc)),
            share_json("b1", "media/b.txt", Some(&t1_rfc)),
            share_json("b2", "media/b.txt", None),
        );
        let server = MockServer::start(shares);
        let api = Arc::new(Api::new(&server.url, None));

        view.update(cx, |workspace, cx| {
            let layout = ColumnLayout::new(Table::Files).toggled(Table::Files, Column::Shared).toggled(Table::Files, Column::Expiry);
            workspace.resize_columns(Table::Files, layout, cx);
            workspace.navigate_to(workspace.active_pane, api.clone(), "media".into(), cx);
        });
        wait_for(cx, |cx| {
            view.read_with(cx, |workspace, _| {
                workspace.pane().share_status("media/a.txt") == Some(&ShareStatus { links: 2, expires_at: Some(t2_ms) })
                    && workspace.pane().share_status("media/b.txt") == Some(&ShareStatus { links: 2, expires_at: None })
            })
        });
        let hits = server.shares_hits.load(Ordering::SeqCst);

        // First deadline passes: both paths drop from 2 links to 1 without re-querying the server.
        view.update(cx, |workspace, _| workspace.share_reads.clock_offset_ms += 10_000);
        cx.executor().advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        view.read_with(cx, |workspace, _| {
            assert_eq!(workspace.pane().share_status("media/a.txt"), Some(&ShareStatus { links: 1, expires_at: Some(t2_ms) }));
            assert_eq!(workspace.pane().share_status("media/b.txt"), Some(&ShareStatus { links: 1, expires_at: None }));
        });
        assert_eq!(server.shares_hits.load(Ordering::SeqCst), hits, "expiry recomputes locally without another /shares read");

        // Second deadline passes: path a clears, path b keeps its never-expiring link, and no timer remains.
        view.update(cx, |workspace, _| workspace.share_reads.clock_offset_ms += 20_000);
        cx.executor().advance_clock(Duration::from_secs(20));
        cx.run_until_parked();
        view.read_with(cx, |workspace, _| {
            assert!(workspace.pane().share_status("media/a.txt").is_none());
            assert_eq!(workspace.pane().share_status("media/b.txt"), Some(&ShareStatus { links: 1, expires_at: None }));
            assert!(workspace.share_reads.expiry.is_empty(), "timer must clear once no finite deadlines remain");
        });
        assert_eq!(server.shares_hits.load(Ordering::SeqCst), hits);
    }
}

//! Google Drive remotes that rclone on this computer already has, used as
//! locations. rclone keeps the sign-in and BoxBox keeps the remote's name;
//! the rest is asked of rclone each time, and nothing in rclone is changed.
//! Looking for rclone and asking it block (a program starts, Google
//! answers), so both run off the UI thread, and only when wanted: at launch
//! when a location is saved, else when the Google Drive screen opens.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use anyhow::Result;
use gpui::Context;

use crate::api::drive::MY_DRIVE;
use crate::api::{Api, DriveStats, ProviderId};
use crate::rclone::detect::{self, Found, Remote};
use crate::rclone::drive::RcloneEngine;
use crate::rclone::rcd::{Launch, Program, Rcd};
use crate::rclone::NotInRclone;
use crate::settings_state::RcloneLocation;
use crate::workspace::pending_open::PendingOpen;
use crate::workspace::Workspace;

pub(crate) enum RcloneState {
    Connecting,
    /// `drive` is its space, once rclone has reported it.
    Ready { api: Arc<Api>, drive: Option<DriveStats> },
    /// rclone no longer offers the remote as a Google Drive: rclone itself
    /// went or got too old, its settings were locked, or the remote changed.
    Missing(String),
    /// rclone or Google could not be reached.
    Offline(String),
}

/// How long after launch saved locations connect, and the first launch's
/// card looks for rclone: past the first frames.
pub(crate) const AFTER_LAUNCH: std::time::Duration = std::time::Duration::from_secs(1);

/// How rclone is found: on this computer, or a test's fake.
pub(crate) type Finder = Arc<dyn Fn() -> Option<Box<dyn Launch>> + Send + Sync>;

/// rclone once looked for: one server that every location and look shares.
/// Whichever needs it first looks, off the UI thread, and the others wait
/// for that look, so two never start two servers.
type Slot = Arc<OnceLock<Option<Arc<Rcd>>>>;

pub(crate) struct RcloneDrives {
    rcd: Slot,
    /// What the last look found; none before the first.
    found: Option<Found>,
    looking: bool,
    states: HashMap<String, RcloneState>,
    /// Each location's switch that stops its engine once it is removed.
    removed: HashMap<String, Arc<AtomicBool>>,
    refreshing: HashSet<String>,
    pub(crate) finder: Finder,
}

impl Default for RcloneDrives {
    fn default() -> Self {
        // Tests find no rclone unless they bring one.
        let finder: Finder = match cfg!(test) {
            true => Arc::new(|| None),
            false => Arc::new(|| detect::program().map(|program| Box::new(Program(program)) as Box<dyn Launch>)),
        };
        Self { rcd: Slot::default(), found: None, looking: false, states: HashMap::new(), removed: HashMap::new(), refreshing: HashSet::new(), finder }
    }
}

/// What `name · Direct` reads like for a remote: it is reached from this computer.
pub(crate) fn label(remote: &str) -> String {
    format!("{remote} · Direct")
}

/// Where such a location comes from, beside its name.
pub(crate) const THROUGH: &str = "Google Drive through rclone";

impl RcloneDrives {
    pub fn state(&self, id: &str) -> Option<&RcloneState> {
        self.states.get(id)
    }

    /// What the last look for rclone found.
    pub fn found(&self) -> Option<&Found> {
        self.found.as_ref()
    }

    /// The remotes found that no location uses yet.
    pub fn offered(&self, saved: &[RcloneLocation]) -> Vec<Remote> {
        match &self.found {
            Some(Found::Remotes(remotes)) => remotes.iter().filter(|remote| !saved.iter().any(|location| location.remote == remote.name)).cloned().collect(),
            _ => Vec::new(),
        }
    }

    pub fn busy(&self) -> bool {
        !self.refreshing.is_empty() || self.states.values().any(|state| matches!(state, RcloneState::Connecting))
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn rcd(&self) -> Option<Arc<Rcd>> {
        self.rcd.get().cloned().flatten()
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn looking(&self) -> bool {
        self.looking
    }

    /// rclone, when nothing uses it.
    fn unused(&self) -> Option<Arc<Rcd>> {
        let used = self.looking || self.states.values().any(|state| matches!(state, RcloneState::Connecting | RcloneState::Ready { .. }));
        self.rcd.get().cloned().flatten().filter(|_| !used)
    }

    /// Looked for again next time when the last look found no rclone, in
    /// case it is installed meanwhile.
    fn forget_missing_rclone(&mut self) {
        if matches!(self.rcd.get(), Some(None)) {
            self.rcd = Slot::default();
        }
    }

    /// Drops the cached rclone path when nothing uses it, so the next Open,
    /// Refresh or Google Drive screen finds an upgraded or reinstalled binary.
    fn forget_unused_rclone(&mut self) -> Option<Arc<Rcd>> {
        let rcd = self.unused()?;
        self.rcd = Slot::default();
        Some(rcd)
    }
}

/// rclone, found by this look or the one in progress. Blocks.
fn rclone(slot: &Slot, finder: &Finder) -> Option<Arc<Rcd>> {
    slot.get_or_init(|| finder().map(|launch| Arc::new(Rcd::new(launch)))).clone()
}

fn gone(remote: &str) -> String {
    format!("rclone on this computer no longer has “{remote}” as a Google Drive.")
}

/// A location once rclone has said what it has: open with its space, which
/// also proves rclone can reach Google with it, or why not. Blocks.
fn open(found: &Result<Found>, rcd: &Arc<Rcd>, location: &RcloneLocation, removed: &Arc<AtomicBool>) -> RcloneState {
    let remote = match found {
        Err(error) => return RcloneState::Offline(format!("rclone did not answer: {error:#}")),
        Ok(Found::Nothing) => return RcloneState::Missing("rclone on this computer can’t open Google Drive any more.".into()),
        Ok(Found::Locked) => return RcloneState::Missing(crate::rclone::Locked.to_string()),
        Ok(Found::Remotes(remotes)) => match remotes.iter().find(|remote| remote.name == location.remote) {
            Some(remote) => remote.clone(),
            None => return RcloneState::Missing(gone(&location.remote)),
        },
    };
    let engine = RcloneEngine::new(rcd.clone(), remote.clone(), removed.clone());
    let api = Arc::new(Api::rclone_drive(location.id.clone(), remote.name, Box::new(engine)));
    match api.drives() {
        Ok(mut drives) => RcloneState::Ready { drive: drives.pop(), api },
        Err(error) => RcloneState::Offline(format!("{error:#}")),
    }
}

/// Looks rclone up, then opens each location's remote on a thread of its
/// own, so a slow or rate-limited account holds up no other. Each state is
/// sent as it comes. What rclone has, when it said, is returned. Blocks.
fn connect(slot: &Slot, finder: &Finder, locations: Vec<(RcloneLocation, Arc<AtomicBool>)>, opened: &async_channel::Sender<(String, RcloneState)>) -> Option<Found> {
    let Some(rcd) = rclone(slot, finder) else {
        for (location, _) in locations {
            let _ = opened.send_blocking((location.id, RcloneState::Missing("rclone is not on this computer any more.".into())));
        }
        return Some(Found::Nothing);
    };
    let found = Arc::new(detect::detect(&rcd));
    for (location, removed) in locations {
        let (id, failed) = (location.id.clone(), opened.clone());
        let (rcd, found, opened) = (rcd.clone(), found.clone(), opened.clone());
        let spawned = std::thread::Builder::new().name("rclone location".into()).spawn(move || {
            let state = open(&found, &rcd, &location, &removed);
            let _ = opened.send_blocking((location.id, state));
        });
        if let Err(error) = spawned {
            let _ = failed.send_blocking((id, RcloneState::Offline(format!("BoxBox could not start a thread: {error}"))));
        }
    }
    found.as_ref().as_ref().ok().cloned()
}

impl Workspace {
    /// Stops rclone while nothing uses it, off the UI thread, which a start
    /// in progress would hold up; it starts again when asked.
    fn stop_unused_rclone(&mut self, cx: &mut Context<Self>) {
        if let Some(rcd) = self.rclone.unused() {
            cx.background_executor().spawn(async move { rcd.stop() }).detach();
        }
    }

    /// Opens each saved location in the background, once the window has
    /// shown its first folder: starting rclone forks this process, and the
    /// copied pages would slow the first frames. Without a saved location,
    /// nothing looks for rclone at launch.
    pub(crate) fn connect_rclone_drives(&mut self, cx: &mut Context<Self>) {
        if self.desktop_settings.rclone_drives.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AFTER_LAUNCH).await;
            this.update(cx, |this, cx| {
                // Not the ones opened meanwhile.
                let waiting = this.desktop_settings.rclone_drives.iter().filter(|location| !this.rclone.states.contains_key(&location.id)).cloned().collect();
                this.connect_rclone(waiting, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Looks for rclone and its Google Drive remotes in the background, for
    /// the Google Drive screen. Nothing shows until it answers, and nothing
    /// at all when there is no rclone BoxBox can use.
    pub(crate) fn look_for_rclone(&mut self, cx: &mut Context<Self>) {
        if self.rclone.looking {
            return;
        }
        self.rclone.looking = true;
        let (slot, finder) = (self.rclone.rcd.clone(), self.rclone.finder.clone());
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { rclone(&slot, &finder).map_or(Ok(Found::Nothing), |rcd| detect::detect(&rcd)) })
                .await;
            this.update(cx, |this, cx| {
                this.rclone.looking = false;
                let failed = found.is_err();
                let found = found.unwrap_or_else(|error| {
                    log::info!("rclone did not say what it has: {error:#}");
                    Found::Nothing
                });
                // Nothing BoxBox can use, or the cached executable failed (e.g. upgraded
                // and old version folder removed): re-discover next time when unused.
                if failed || found == Found::Nothing {
                    if let Some(old) = this.rclone.forget_unused_rclone() {
                        cx.background_executor().spawn(async move { old.stop() }).detach();
                    }
                }
                this.rclone.forget_missing_rclone();
                this.rclone.found = Some(found);
                this.stop_unused_rclone(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn connect_rclone(&mut self, locations: Vec<RcloneLocation>, cx: &mut Context<Self>) {
        let locations: Vec<(RcloneLocation, Arc<AtomicBool>)> = locations
            .into_iter()
            .filter(|location| !matches!(self.rclone.states.get(&location.id), Some(RcloneState::Connecting)))
            .map(|location| {
                let removed = self.rclone.removed.entry(location.id.clone()).or_default().clone();
                (location, removed)
            })
            .collect();
        if locations.is_empty() {
            return;
        }
        for (location, _) in &locations {
            self.rclone.states.insert(location.id.clone(), RcloneState::Connecting);
        }
        cx.notify();
        let (slot, finder) = (self.rclone.rcd.clone(), self.rclone.finder.clone());
        cx.spawn(async move |this, cx| {
            let (sender, opened) = async_channel::unbounded();
            let found = cx.background_executor().spawn(async move { connect(&slot, &finder, locations, &sender) }).await;
            this.update(cx, |this, cx| {
                this.rclone.forget_missing_rclone();
                if found.is_some() {
                    this.rclone.found = found;
                }
                cx.notify();
            })
            .ok();
            while let Ok((id, state)) = opened.recv().await {
                if this.update(cx, |this, cx| this.rclone_opened(id, state, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// One location's remote opened, or did not.
    fn rclone_opened(&mut self, id: String, state: RcloneState, cx: &mut Context<Self>) {
        // Not removed, or opened again, meanwhile.
        let location = self.desktop_settings.rclone_drives.iter().find(|location| location.id == id).cloned();
        if let Some(location) = location.filter(|_| matches!(self.rclone.states.get(&id), Some(RcloneState::Connecting))) {
            let waiting = self.pending_opens.take_rclone(&id);
            match &state {
                RcloneState::Ready { api, .. } => {
                    for pane in waiting {
                        self.navigate_to(pane, api.clone(), MY_DRIVE.to_string(), cx);
                    }
                }
                RcloneState::Missing(reason) | RcloneState::Offline(reason) if !waiting.is_empty() => {
                    self.report(Err(format!("Could not open {}: {reason}", label(&location.remote))), cx);
                }
                _ => {}
            }
            let failed = matches!(state, RcloneState::Missing(_) | RcloneState::Offline(_));
            self.rclone.states.insert(id, state);
            // If the cached rclone binary failed (e.g. removed by an upgrade) and
            // nothing else uses it, drop the cached path so the next attempt re-discovers it.
            if failed {
                if let Some(old) = self.rclone.forget_unused_rclone() {
                    cx.background_executor().spawn(async move { old.stop() }).detach();
                }
            }
        }
        self.stop_unused_rclone(cx);
        cx.notify();
    }

    /// Makes a remote rclone has a location and opens it in the active pane.
    pub(crate) fn use_rclone_remote(&mut self, remote: Remote, cx: &mut Context<Self>) {
        let location = match self.desktop_settings.rclone_drives.iter().find(|location| location.remote == remote.name) {
            Some(location) => location.clone(),
            None => {
                let location = RcloneLocation { id: crate::settings_state::new_connection_id(), remote: remote.name };
                self.desktop_settings.rclone_drives.push(location.clone());
                self.save_desktop_settings(cx);
                location
            }
        };
        self.open_rclone_drive(location, cx);
    }

    /// Opens a location in the active pane: now when rclone has answered,
    /// else once it does.
    pub(crate) fn open_rclone_drive(&mut self, location: RcloneLocation, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.settings_panel.dialog = None;
        match self.rclone.states.get(&location.id) {
            Some(RcloneState::Ready { api, .. }) => {
                let api = api.clone();
                self.navigate_to(self.active_pane, api, MY_DRIVE.to_string(), cx);
            }
            Some(RcloneState::Connecting) => self.pending_opens.wait(self.active_pane, PendingOpen::Rclone { id: location.id }),
            Some(RcloneState::Missing(_) | RcloneState::Offline(_)) | None => {
                self.pending_opens.wait(self.active_pane, PendingOpen::Rclone { id: location.id.clone() });
                self.connect_rclone(vec![location], cx);
            }
        }
        cx.notify();
    }

    /// Refresh on the Overview: each open location reports its space again,
    /// and the others are looked for again.
    pub(crate) fn refresh_rclone_drives(&mut self, cx: &mut Context<Self>) {
        let mut again = Vec::new();
        for location in self.desktop_settings.rclone_drives.clone() {
            match self.rclone.states.get(&location.id) {
                Some(RcloneState::Ready { api, .. }) => {
                    let api = api.clone();
                    self.refresh_rclone_space(location.id, api, cx);
                }
                Some(RcloneState::Missing(_) | RcloneState::Offline(_)) | None => again.push(location),
                Some(RcloneState::Connecting) => {}
            }
        }
        if !again.is_empty() {
            self.connect_rclone(again, cx);
        }
    }

    fn refresh_rclone_space(&mut self, id: String, api: Arc<Api>, cx: &mut Context<Self>) {
        if !self.rclone.refreshing.insert(id.clone()) {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asking = api.clone();
            let result = cx.background_executor().spawn(async move { asking.drives() }).await;
            this.update(cx, |this, cx| {
                this.rclone.refreshing.remove(&id);
                cx.notify();
                // Removed, or opened again, meanwhile.
                if !matches!(this.rclone.states.get(&id), Some(RcloneState::Ready { api: now, .. }) if Arc::ptr_eq(now, &api)) {
                    return;
                }
                match result {
                    Ok(mut drives) => {
                        this.rclone.states.insert(id, RcloneState::Ready { api, drive: drives.pop() });
                    }
                    // Removed from rclone since it opened.
                    Err(error) if error.downcast_ref::<NotInRclone>().is_some() => {
                        let remote = this.desktop_settings.rclone_drives.iter().find(|location| location.id == id).map(|location| location.remote.clone()).unwrap_or_default();
                        this.rclone.states.insert(id, RcloneState::Missing(gone(&remote)));
                    }
                    Err(error) => log::info!("rclone did not report the space: {error:#}"),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Takes a location out of BoxBox. Its remote stays in rclone as it was,
    /// and its files stay in Google Drive; every `Api` made for it stops at
    /// once, wherever it is still held.
    pub(crate) fn remove_rclone_drive(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.desktop_settings.rclone_drives.iter().position(|location| location.id == id) else { return };
        self.desktop_settings.rclone_drives.remove(index);
        self.save_desktop_settings(cx);
        if let Some(removed) = self.rclone.removed.remove(id) {
            removed.store(true, Ordering::Relaxed);
        }
        self.rclone.states.remove(id);
        self.rclone.refreshing.remove(id);
        self.pending_opens.take_rclone(id);
        self.leave_provider(&ProviderId::GoogleDrive { connection: id.to_string() }, cx);
        self.stop_unused_rclone(cx);
        cx.notify();
    }
}

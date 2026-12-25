//! rclone's Google Drive remotes through the rendered window, against a
//! fake rclone and a paired BoxBox server that records every request. The
//! Google Drive screen lists the remotes; Use opens one as a location; the
//! second of two same-named files is copied out with its own bytes and a
//! Doc arrives as `Plan.docx`; Remove from BoxBox takes it away and leaves
//! rclone as it was; and the server hears none of it. Without rclone the
//! screen shows nothing of it, and with an encrypted config one plain line.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::features_test::{open, settle, wait_for_transfers};
use super::google_drive::DIRECT_ROUTE;
use super::overview::Storage;
use super::parity_test::click;
use super::rclone_drives::RcloneState;
use super::servers::ServerState;
use super::{SettingsSection, Workspace};
use crate::api::ProviderId;
use crate::pane::Move;
use crate::rclone::detect::Found;
use crate::rclone::fake::{FakeRclone, SECOND_REPORT};
use crate::settings_state::{RcloneLocation, ServerConnection};
use crate::transfer::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};

/// What rclone may be asked: nothing that creates, changes or removes a remote.
const READS: [&str; 10] = ["core/pid", "core/version", "config/providers", "config/listremotes", "config/get", "operations/list", "operations/about", "backend/command", "job/status", "job/stop"];

/// The window finds `rclone` where it would look for the real one.
pub(super) fn find(view: &Entity<Workspace>, cx: &mut VisualTestContext, rclone: &FakeRclone) {
    let rclone = rclone.clone();
    view.update(cx, |workspace, _| workspace.rclone.finder = Arc::new(move || Some(rclone.launcher())));
}

pub(super) fn wait_for(view: &Entity<Workspace>, cx: &mut VisualTestContext, what: &str, done: impl Fn(&Workspace) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(cx);
        if view.read_with(cx, |workspace, _| done(workspace)) {
            return;
        }
        assert!(Instant::now() < deadline, "waited for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Settings → Connections → Add Google Drive, once rclone has been asked.
fn google_drive_screen(view: &Entity<Workspace>, cx: &mut VisualTestContext) {
    view.update(cx, |workspace, cx| workspace.open_google_sign_in(None, cx));
    wait_for(view, cx, "the look for rclone", |workspace| !workspace.rclone.looking() && workspace.rclone.found().is_some());
}

fn select(view: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) {
    let index = view.read_with(cx, |workspace, _| workspace.pane().items.iter().position(|item| item.path == path)).unwrap_or_else(|| panic!("{path} is listed"));
    view.update(cx, |workspace, cx| {
        workspace.pane_mut().move_cursor(index, Move::Select);
        cx.notify();
    });
    settle(cx);
}

/// Copies `path` from the location with Ctrl+C and pastes it into this computer's home.
fn copy_home(view: &Entity<Workspace>, cx: &mut VisualTestContext, api: &Arc<crate::api::Api>, path: &str) {
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api.clone(), "my-drive".into(), cx));
    settle(cx);
    select(view, cx, path);
    cx.simulate_keystrokes("ctrl-c");
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, workspace.home.api.clone(), "home".into(), cx));
    settle(cx);
    cx.simulate_keystrokes("ctrl-v");
    wait_for_transfers(view, cx);
}

fn location(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> RcloneLocation {
    view.read_with(cx, |workspace, _| workspace.desktop_settings.rclone_drives.first().cloned()).expect("a location is saved")
}

#[gpui::test]
fn a_remote_rclone_has_opens_as_a_location_without_asking_the_server(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    view.update(cx, |workspace, _| {
        workspace.desktop_settings.connections.push(ServerConnection { id: "nas".into(), name: "nas".into(), url: boxbox.url.clone() });
        workspace.servers.set("nas", ServerState::Ready { api: boxbox.api(), drives: Vec::new() });
    });
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    assert_eq!(rclone.launches(), 0, "nothing asks rclone before the Google Drive screen opens");

    // The screen lists both Google Drive remotes, and not the S3 one.
    google_drive_screen(&view, cx);
    assert!(cx.debug_bounds("rclone-remotes").is_some(), "Already connected on this computer");
    assert!(cx.debug_bounds("rclone-use-0").is_some() && cx.debug_bounds("rclone-use-1").is_some() && cx.debug_bounds("rclone-use-2").is_none());
    rclone.wait_stopped();
    assert_eq!(rclone.stopped_on(), ["rclone stop"], "rclone stops once it has said what it has, off the UI thread");

    // Use Personal Drive: it is saved by name and opens here.
    click(cx, "rclone-use-0");
    wait_for(&view, cx, "the location to open", |workspace| workspace.pane().path == "my-drive" && !workspace.pane().items.is_empty());
    let saved = location(&view, cx);
    assert_eq!(saved.remote, "Personal Drive");
    let api = view.read_with(cx, |workspace, _| {
        assert!(!workspace.settings_open, "Settings closed for the location");
        assert_eq!(workspace.pane().api.identity(), ProviderId::GoogleDrive { connection: saved.id.clone() });
        assert_eq!(workspace.breadcrumbs(workspace.active_pane).into_iter().map(|crumb| crumb.label).collect::<Vec<_>>(), ["Personal Drive"]);
        let paths: Vec<&str> = workspace.pane().items.iter().filter(|item| item.name == "report.txt").map(|item| item.path.as_str()).collect();
        assert_eq!(paths.len(), 2, "two files with one name stay two: {paths:?}");
        workspace.pane().api.clone()
    });

    // The sidebar and the Overview call it Personal Drive · Direct, with the Direct line.
    let entry = view.read_with(cx, |workspace, _| workspace.storage().unwrap().into_iter().find(|entry| matches!(entry, Storage::RcloneDrive { .. }))).expect("on the Overview");
    assert_eq!(entry.info().name.to_string(), "Personal Drive · Direct");
    assert_eq!(entry.route().as_deref(), Some(DIRECT_ROUTE));
    assert!(entry.info().read_only);

    // The second report.txt is copied out with its own bytes, and the Doc as Plan.docx.
    copy_home(&view, cx, &api, "my-drive/dupB");
    assert_eq!(std::fs::read(fixture.root.join("report.txt")).unwrap(), SECOND_REPORT);
    copy_home(&view, cx, &api, "my-drive/gDoc1");
    assert_eq!(std::fs::read(fixture.root.join("Plan.docx")).unwrap(), b"PK fake docx of Plan");

    // The screen now offers only the remote not in use.
    google_drive_screen(&view, cx);
    assert!(cx.debug_bounds("rclone-use-0").is_some() && cx.debug_bounds("rclone-use-1").is_none());

    // Remove from BoxBox, from Settings → Connections: the location goes, rclone stays as it was.
    view.update(cx, |workspace, cx| {
        workspace.settings_panel.dialog = None;
        workspace.settings_section = SettingsSection::Connections;
        workspace.navigate_to(workspace.active_pane, api.clone(), "my-drive".into(), cx);
    });
    settle(cx);
    click(cx, Box::leak(format!("rclone-remove-{}", saved.id).into_boxed_str()));
    settle(cx);
    click(cx, "settings-rclone-remove-confirm");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(workspace.desktop_settings.rclone_drives.is_empty());
        assert!(workspace.rclone.state(&saved.id).is_none());
        assert_ne!(workspace.pane().api.identity(), ProviderId::GoogleDrive { connection: saved.id.clone() }, "its pane left it");
    });
    assert!(api.list("my-drive").is_err(), "a held provider sends nothing more");
    assert!(rclone.paths().iter().all(|path| READS.contains(&path.as_str())), "{:?}", rclone.paths());
    assert!(rclone.calls().iter().filter(|call| call.path == "backend/command").all(|call| call.input["command"] == "copyid"));
    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
    // Use and Remove saved the settings file, which every test in the process shares: leave no server in it.
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.connections.clear();
        workspace.save_desktop_settings(cx);
    });
    settle(cx);
}

#[gpui::test]
fn without_rclone_the_google_drive_screen_shows_nothing_of_it(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    google_drive_screen(&view, cx);
    assert_eq!(view.read_with(cx, |workspace, _| workspace.rclone.found().cloned()), Some(Found::Nothing));
    assert!(cx.debug_bounds("google-advanced").is_some(), "the screen is open");
    assert!(cx.debug_bounds("rclone-remotes").is_none());

    // An rclone too old shows nothing either, and is stopped off the UI thread.
    let old = FakeRclone::new();
    old.set_version([1, 66, 0]);
    find(&view, cx, &old);
    google_drive_screen(&view, cx);
    assert_eq!(view.read_with(cx, |workspace, _| workspace.rclone.found().cloned()), Some(Found::Nothing));
    assert!(cx.debug_bounds("rclone-remotes").is_none());
    old.wait_stopped();
    assert_eq!(old.stopped_on(), ["rclone stop"]);
}

#[gpui::test]
fn an_encrypted_rclone_config_is_one_plain_line(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let rclone = FakeRclone::new();
    rclone.lock();
    find(&view, cx, &rclone);
    google_drive_screen(&view, cx);
    assert_eq!(view.read_with(cx, |workspace, _| workspace.rclone.found().cloned()), Some(Found::Locked));
    assert!(cx.debug_bounds("rclone-remotes").is_some(), "it says why");
    assert!(cx.debug_bounds("rclone-use-0").is_none(), "and offers nothing");
}

#[gpui::test]
fn a_saved_location_connects_in_the_background_and_survives_rclone_dying(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    let saved = RcloneLocation { id: "rclone-1".into(), remote: "work".into() };
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.rclone_drives.push(saved.clone());
        workspace.connect_rclone_drives(cx);
    });
    // Not during the first frames: a second after launch.
    settle(cx);
    assert_eq!(rclone.launches(), 0);
    cx.executor().advance_clock(Duration::from_secs(1));
    wait_for(&view, cx, "the location to connect", |workspace| matches!(workspace.rclone.state("rclone-1"), Some(RcloneState::Ready { .. })));
    view.update(cx, |workspace, cx| workspace.open_rclone_drive(saved.clone(), cx));
    wait_for(&view, cx, "the shared drive's listing", |workspace| workspace.pane().items.iter().any(|item| item.name == "team.txt"));
    assert!(view.read_with(cx, |workspace, _| workspace.rclone.rcd().is_some_and(|rcd| rcd.running())), "rclone keeps running for its location");

    // rclone dies: the next listing starts it again.
    rclone.kill();
    view.update(cx, |workspace, cx| workspace.navigate(String::new(), cx));
    settle(cx);
    view.update(cx, |workspace, cx| workspace.open_rclone_drive(saved.clone(), cx));
    wait_for(&view, cx, "the listing after rclone died", |workspace| workspace.pane().path == "my-drive" && workspace.pane().items.iter().any(|item| item.name == "team.txt"));
    assert_eq!(rclone.launches(), 2);

    // The remote leaves rclone: Refresh says so, in plain words.
    rclone.set_remotes(vec![("Personal Drive", serde_json::json!({"type": "drive"}))]);
    view.update(cx, |workspace, cx| workspace.refresh_rclone_drives(cx));
    wait_for(&view, cx, "the remote to be missed", |workspace| matches!(workspace.rclone.state("rclone-1"), Some(RcloneState::Missing(_))));
    let entry = view.read_with(cx, |workspace, _| workspace.storage().unwrap().into_iter().find(|entry| matches!(entry, Storage::RcloneLocation { .. }))).unwrap();
    match entry {
        Storage::RcloneLocation { status, reason, .. } => assert_eq!((status, reason.as_deref()), ("Unavailable", Some("rclone on this computer no longer has “work” as a Google Drive."))),
        _ => unreachable!(),
    }
}

#[gpui::test]
fn a_location_connecting_while_the_screen_looks_shares_one_rclone(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    let saved = RcloneLocation { id: "rclone-1".into(), remote: "work".into() };
    // Both ask for rclone before either has it.
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.rclone_drives.push(saved.clone());
        workspace.open_rclone_drive(saved.clone(), cx);
        workspace.open_google_sign_in(None, cx);
    });
    wait_for(&view, cx, "the look and the location", |workspace| !workspace.rclone.looking() && matches!(workspace.rclone.state("rclone-1"), Some(RcloneState::Ready { .. })));
    assert_eq!(rclone.launches(), 1, "one rclone for both");
    assert!(view.read_with(cx, |workspace, _| workspace.rclone.rcd().is_some_and(|rcd| rcd.running())));
    assert!(rclone.alive());
}

#[gpui::test]
fn removing_the_last_location_during_a_copy_leaves_rclone_stopped(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    let saved = RcloneLocation { id: "rclone-1".into(), remote: "Personal Drive".into() };
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.rclone_drives.push(saved.clone());
        workspace.open_rclone_drive(saved.clone(), cx);
    });
    wait_for(&view, cx, "the location to open", |workspace| workspace.pane().path == "my-drive" && !workspace.pane().items.is_empty());
    let launched = rclone.launches();

    // A slow copy of the second report.txt is under way.
    rclone.set_chunk_pause(Duration::from_millis(300));
    select(&view, cx, "my-drive/dupB");
    cx.simulate_keystrokes("ctrl-c");
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, workspace.home.api.clone(), "home".into(), cx));
    settle(cx);
    cx.simulate_keystrokes("ctrl-v");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !rclone.paths().iter().any(|path| path == "job/status") {
        assert!(Instant::now() < deadline, "the copy started");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Remove from BoxBox: nothing uses rclone now, so it stops, and the copy ends without starting it again.
    view.update(cx, |workspace, cx| workspace.remove_rclone_drive(&saved.id, cx));
    wait_for_transfers(&view, cx);
    rclone.wait_stopped();
    assert_eq!(rclone.launches(), launched, "nothing started rclone again");
    assert!(!fixture.root.join("report.txt").exists());
    assert!(view.read_with(cx, |workspace, _| workspace.rclone.rcd().is_some_and(|rcd| !rcd.running())));
}

#[gpui::test]
fn one_slow_account_holds_up_no_other_location(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    // work's account is slow to answer, as a rate-limited one is.
    rclone.hold("work");
    let personal = RcloneLocation { id: "rclone-1".into(), remote: "Personal Drive".into() };
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.rclone_drives.extend([personal.clone(), RcloneLocation { id: "rclone-2".into(), remote: "work".into() }]);
        workspace.connect_rclone_drives(cx);
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    wait_for(&view, cx, "Personal Drive to connect", |workspace| matches!(workspace.rclone.state("rclone-1"), Some(RcloneState::Ready { .. })));
    assert!(view.read_with(cx, |workspace, _| matches!(workspace.rclone.state("rclone-2"), Some(RcloneState::Connecting))), "work still waits for its account");
    // Personal Drive opens at once, while work waits.
    view.update(cx, |workspace, cx| workspace.open_rclone_drive(personal.clone(), cx));
    wait_for(&view, cx, "Personal Drive's listing", |workspace| workspace.pane().items.iter().any(|item| item.name == "report.txt"));
    rclone.release("work");
    wait_for(&view, cx, "work to connect", |workspace| matches!(workspace.rclone.state("rclone-2"), Some(RcloneState::Ready { .. })));
    assert_eq!(rclone.launches(), 1);
}

#[gpui::test]
fn the_last_click_wins_when_an_earlier_choice_answers_first(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let nas = ServerConnection { id: "slow-nas".into(), name: "slow nas".into(), url: boxbox.url.clone() };
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    rclone.hold("Personal Drive");
    let saved = RcloneLocation { id: "rclone-1".into(), remote: "Personal Drive".into() };
    let home = view.update(cx, |workspace, cx| {
        workspace.desktop_settings.connections.push(nas.clone());
        workspace.desktop_settings.rclone_drives.push(saved.clone());
        // Already what it will list, so its answer writes no file other tests read.
        workspace.servers.set_remembered(std::collections::HashMap::from([(nas.id.clone(), Vec::new())]));
        // A click on the server, which is slow to answer, then on the rclone location.
        workspace.servers.set(&nas.id, ServerState::Connecting { since: Instant::now() });
        workspace.open_server_drive_when_ready(nas.clone(), None, cx);
        workspace.open_rclone_drive(saved.clone(), cx);
        workspace.pane().api.identity()
    });
    settle(cx);

    // The server answers first: the pane does not go to it.
    view.update(cx, |workspace, cx| workspace.server_answered(nas.clone(), boxbox.api(), Vec::new(), cx));
    settle(cx);
    assert_eq!(view.read_with(cx, |workspace, _| workspace.pane().api.identity()), home, "the earlier click did not take the pane");

    // Then the rclone location, which the pane opens.
    rclone.release("Personal Drive");
    wait_for(&view, cx, "the rclone location to open", |workspace| workspace.pane().path == "my-drive" && !workspace.pane().items.is_empty());
    assert_eq!(view.read_with(cx, |workspace, _| workspace.pane().api.identity()), ProviderId::GoogleDrive { connection: saved.id.clone() });
}

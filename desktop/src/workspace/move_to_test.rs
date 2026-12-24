//! Moving between this computer and a paired server through the rendered
//! window: the item menu's Move To, drops on the sidebar's drives, and files
//! from another app.

use std::fs;
use std::sync::Arc;

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

use super::features_test::{drag, menu_on, names, open, settle, wait_for_transfers};
use super::jobs::JobState;
use super::parity_test::click;
use super::servers::ServerState;
use super::Workspace;
use crate::api::Api;
use crate::settings_state::{SavedConnection, ServerConnection};
use crate::transfer::server_moves_test::{Behaviour, FakeServer};

/// Pairs the window with `server`, whose one drive is `media`.
fn pair(view: &Entity<Workspace>, cx: &mut VisualTestContext, server: &FakeServer) -> Arc<Api> {
    let api = server.api();
    let drive = crate::api::DriveStats { name: "media".into(), label: None, device: None, fs_type: None, total_bytes: 100, free_bytes: 60, used_bytes: 40, used_pct: 40., read_only: false };
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.connections.push(SavedConnection::Server(ServerConnection { id: "nas".into(), name: "nas".into(), url: server.url.clone() }));
        workspace.servers.set("nas", ServerState::Ready { api: api.clone(), drives: vec![drive] });
        cx.notify();
    });
    settle(cx);
    api
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn row_of(view: &Entity<Workspace>, cx: &mut VisualTestContext, name: &str) -> &'static str {
    let index = names(view, cx).iter().position(|listed| listed == name).unwrap_or_else(|| panic!("{name} is not listed"));
    leak(format!("row-0-{index}"))
}

/// Opens the item menu on `name` and picks the Move To entry labelled `label`.
fn move_to(view: &Entity<Workspace>, cx: &mut VisualTestContext, name: &str, label: &str) {
    let row = row_of(view, cx, name);
    menu_on(cx, row);
    let index = view.read_with(cx, |workspace, _| workspace.move_destinations().iter().position(|destination| destination.label == label));
    let index = index.unwrap_or_else(|| panic!("Move To has no {label}"));
    let submenu = cx.debug_bounds("move-to").unwrap().center();
    cx.simulate_mouse_move(submenu, None, Modifiers::default());
    click(cx, leak(format!("move-to-{index}")));
}

fn jobs_done(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |workspace, _| !workspace.jobs.is_empty() && workspace.jobs.iter().all(|job| matches!(job.state, JobState::Done)))
}

#[gpui::test]
fn move_to_sends_a_file_to_a_server_and_brings_it_back(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt", "keep.txt"]);
    let server = FakeServer::start(&[], Behaviour::Works);
    let api = pair(&view, cx, &server);

    move_to(&view, cx, "a.txt", "media on nas");
    wait_for_transfers(&view, cx);
    assert!(jobs_done(&view, cx));
    assert_eq!(server.file("a.txt").as_deref(), Some(&b"a.txt"[..]));
    assert!(!fixture.root.join("a.txt").exists());
    assert!(fixture.root.join(".local/share/Trash/files/a.txt").is_file(), "the original went to Trash after the upload");
    assert!(fixture.root.join("keep.txt").is_file());

    // Back from the server: its original is deleted for good, so it asks first.
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api.clone(), "media".into(), cx));
    cx.run_until_parked();
    move_to(&view, cx, "a.txt", "Home");
    view.read_with(cx, |workspace, _| assert!(workspace.confirm.is_some(), "a move off a server asks"));
    assert_eq!(server.file("a.txt").as_deref(), Some(&b"a.txt"[..]), "nothing moves before the answer");
    click(cx, "confirm-accept");
    wait_for_transfers(&view, cx);
    assert_eq!(fs::read_to_string(fixture.root.join("a.txt")).unwrap(), "a.txt");
    assert_eq!(server.file("a.txt"), None);
    let requests = server.requests();
    let downloaded = requests.iter().position(|line| line.starts_with("GET /api/v1/stream/download/media/a.txt")).unwrap();
    let deleted = requests.iter().position(|line| line.starts_with("DELETE /api/v1/files/media/a.txt")).unwrap();
    assert!(downloaded < deleted, "deleted only after the download: {requests:?}");
}

#[gpui::test]
fn move_to_keeps_the_original_when_the_server_refuses_it(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let server = FakeServer::start(&[], Behaviour::RefusesUploads);
    pair(&view, cx, &server);
    move_to(&view, cx, "a.txt", "media on nas");
    for _ in 0..300 {
        cx.run_until_parked();
        if view.read_with(cx, |workspace, _| workspace.transfer_question.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    view.read_with(cx, |workspace, _| {
        let pending = workspace.transfer_question.as_ref().expect("the failure is asked about");
        assert!(matches!(&pending.question, crate::transfer::Question::Failed { error, .. } if error.contains("the disk is full")));
    });
    settle(cx);
    click(cx, "transfer-skip");
    wait_for_transfers(&view, cx);
    assert_eq!(fs::read_to_string(fixture.root.join("a.txt")).unwrap(), "a.txt");
    assert_eq!(server.file("a.txt"), None);
}

#[gpui::test]
fn sidebar_drives_take_drops_from_this_computer_and_the_server(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let server = FakeServer::start(&[("b.txt", "from the server")], Behaviour::Works);
    let api = pair(&view, cx, &server);

    // Onto the server's drive in the sidebar. Across filesystems a plain drop copies.
    let row = row_of(&view, cx, "a.txt");
    drag(cx, row, "sidebar-server-0");
    wait_for_transfers(&view, cx);
    assert_eq!(server.file("a.txt").as_deref(), Some(&b"a.txt"[..]));
    assert!(fixture.root.join("a.txt").is_file());

    // From the server's folder onto this computer's Home drive, which takes drops
    // while the pane is on the server.
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api.clone(), "media".into(), cx));
    cx.run_until_parked();
    let row = row_of(&view, cx, "b.txt");
    drag(cx, row, "sidebar-drive-1");
    wait_for_transfers(&view, cx);
    assert!(jobs_done(&view, cx));
    assert_eq!(fs::read_to_string(fixture.root.join("b.txt")).unwrap(), "from the server");
    assert!(server.file("b.txt").is_some());
}

#[gpui::test]
fn files_and_folders_from_another_app_upload_to_a_server(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &[]);
    let server = FakeServer::start(&[], Behaviour::Works);
    let api = pair(&view, cx, &server);
    let outside = std::env::temp_dir().join(format!("boxbox-outside-{}", std::process::id()));
    fs::create_dir_all(outside.join("album")).unwrap();
    fs::write(outside.join("song.flac"), "music").unwrap();
    fs::write(outside.join("album/cover.jpg"), "picture").unwrap();
    // Where a drop from another app ends once the hover target is known.
    let files = crate::os_clipboard::Files { op: crate::os_clipboard::FileOp::Copy, paths: vec![outside.join("song.flac"), outside.join("album")] };
    view.update(cx, |workspace, cx| workspace.receive_files(workspace.active_pane, api, "media".into(), files, cx));
    wait_for_transfers(&view, cx);
    assert_eq!(server.file("song.flac").as_deref(), Some(&b"music"[..]));
    assert!(server.file("album/").is_some(), "the folder was made");
    assert_eq!(server.file("album/cover.jpg").as_deref(), Some(&b"picture"[..]));
    assert!(outside.join("song.flac").is_file(), "a drop from another app copies");
    let _ = fs::remove_dir_all(outside);
}

#[gpui::test]
fn move_to_omits_known_read_only_local_drives_and_volumes(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["Desktop/", "ro_usb/", "rw_usb/"]);
    let volume = |id: &str, name: &str, point: std::path::PathBuf, read_only: bool| crate::devices::Volume {
        id: id.into(),
        key: id.into(),
        name: name.into(),
        kind: crate::devices::Kind::Disk,
        state: crate::devices::State::Mounted { point, space: None, read_only },
        source: crate::devices::Source::Block { object: format!("/org/freedesktop/UDisks2/block_devices/{id}"), crypto: None },
        device: Some(format!("/dev/{id}")),
        fs_type: Some("ext4".into()),
        size: Some(100),
        ejectable: true,
    };

    // Read-only mounted volumes are omitted while writable ones stay.
    view.update(cx, |workspace, cx| {
        workspace.devices.set_disks(vec![
            volume("ro1", "Read-Only USB", fixture.root.join("ro_usb"), true),
            volume("rw1", "Writable USB", fixture.root.join("rw_usb"), false),
        ]);
        cx.notify();
    });
    let labels = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        view.read_with(cx, |workspace, _| workspace.move_destinations().into_iter().map(|d| d.label).collect::<Vec<_>>())
    };
    let initial = labels(&view, cx);
    assert!(initial.iter().any(|l| l == "Home"), "{initial:?}");
    assert!(initial.iter().any(|l| l == "Desktop"), "{initial:?}");
    assert!(initial.iter().any(|l| l == "Writable USB"), "{initial:?}");
    assert!(!initial.iter().any(|l| l == "Read-Only USB"), "{initial:?}");

    // Marking a mounted local drive (including Home) read-only in home.drives omits it and places inside it.
    view.update(cx, |workspace, cx| {
        workspace.home.roots = crate::pane::Load::Loaded(vec![
            crate::api::MountPoint { name: "home".into(), label: Some("Home".into()), kind: crate::api::RootKind::Drive },
            crate::api::MountPoint { name: "desktop".into(), label: Some("Desktop".into()), kind: crate::api::RootKind::Place },
            crate::api::MountPoint { name: "archive".into(), label: Some("Archive".into()), kind: crate::api::RootKind::Drive },
        ]);
        workspace.home.drives = crate::pane::Load::Loaded(vec![
            crate::api::DriveStats { name: "home".into(), label: Some("Home".into()), device: None, fs_type: None, total_bytes: 100, free_bytes: 50, used_bytes: 50, used_pct: 50., read_only: true },
            crate::api::DriveStats { name: "archive".into(), label: Some("Archive".into()), device: None, fs_type: None, total_bytes: 100, free_bytes: 50, used_bytes: 50, used_pct: 50., read_only: true },
        ]);
        cx.notify();
    });
    let after_ro_drives = labels(&view, cx);
    assert!(!after_ro_drives.iter().any(|l| l == "Home"), "read-only Home drive must be omitted: {after_ro_drives:?}");
    assert!(!after_ro_drives.iter().any(|l| l == "Desktop"), "place inside read-only Home drive must be omitted: {after_ro_drives:?}");
    assert!(!after_ro_drives.iter().any(|l| l == "Archive"), "read-only local drive must be omitted: {after_ro_drives:?}");

    // Even if home.drives says writable, a read-only mounted volume covering Home omits Home and its places.
    view.update(cx, |workspace, cx| {
        workspace.home.drives = crate::pane::Load::Loaded(vec![
            crate::api::DriveStats { name: "home".into(), label: Some("Home".into()), device: None, fs_type: None, total_bytes: 100, free_bytes: 50, used_bytes: 50, used_pct: 50., read_only: false },
        ]);
        workspace.devices.set_disks(vec![volume("ro_home", "Home Partition", fixture.root.clone(), true)]);
        cx.notify();
    });
    let after_ro_home_volume = labels(&view, cx);
    assert!(!after_ro_home_volume.iter().any(|l| l == "Home"), "Home on read-only mounted volume must be omitted: {after_ro_home_volume:?}");
    assert!(!after_ro_home_volume.iter().any(|l| l == "Desktop"), "Desktop on read-only mounted volume must be omitted: {after_ro_home_volume:?}");
}

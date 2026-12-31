//! A bucket through the rendered window, while a paired BoxBox server
//! records every request and hears none of it: added from Settings, where
//! the test refuses wrong keys in plain words; browsed by prefix; files
//! copied in (a large one in parts) and out byte for byte; a taken name
//! asked about; a folder made; a deletion that says it is final; and the
//! bucket removed from BoxBox. A bucket whose key is gone asks for it again.
//! Files from another app come in through the transfer, which asks about a
//! taken name. A bucket keeps one `Api` through Refresh, which stops
//! everywhere once it is removed, and a Save that ends after Remove keeps
//! nothing. One Add bucket makes one bucket, whatever provider is picked
//! while it runs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::buckets::tests::FakeKeyring;
use super::buckets::{BucketState, ROUTE};
use super::features_test::{names, open, settle, wait_for_transfers};
use super::jobs::JobState;
use super::parity_test::click;
use super::servers::ServerState;
use super::{overview, PaneTarget, Workspace};
use crate::api::{ProviderId, Replace};
use crate::s3::fake::{FakeS3, KEY_ID, SECRET};
use crate::s3::service::Kind;
use crate::s3::Service;
use crate::settings_state::{BucketConnection, BucketTest, ServerConnection, SettingsDialog};
use crate::transfer::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};
use crate::transfer::{KeepBoth, Question};
use crate::ui::SettingsField;

/// Settles until `done`, while threads outside the app (the fake, a transfer) work.
fn wait_for(view: &Entity<Workspace>, cx: &mut VisualTestContext, what: &str, done: impl Fn(&Workspace) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        settle(cx);
        if view.read_with(cx, |workspace, _| done(workspace)) {
            return;
        }
        assert!(Instant::now() < deadline, "waited for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn fill(view: &Entity<Workspace>, cx: &mut VisualTestContext, fields: &[(SettingsField, &str)]) {
    view.update(cx, |workspace, cx| {
        for (field, text) in fields {
            let text = text.to_string();
            workspace.settings_field(*field).clone().update(cx, |field, cx| field.set_text(text, 0..0, cx));
        }
    });
}

/// The settings file is shared by the tests in a process, so what a test
/// saved goes before the next one starts.
fn forget_settings(view: &Entity<Workspace>, cx: &mut VisualTestContext) {
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings = crate::settings_state::DesktopSettings::default();
        workspace.save_desktop_settings(cx);
    });
    settle(cx);
}

fn testing(workspace: &Workspace) -> bool {
    matches!(&workspace.settings_panel.dialog, Some(SettingsDialog::Bucket(dialog)) if matches!(dialog.test, BucketTest::Running { .. }))
}

fn error(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |workspace, _| workspace.settings_panel.error.clone())
}

/// Gives the keys back to the folder, as a click on it would.
fn focus_files(view: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.update(|window, app| {
        let handle = view.read(app).focus_handle.clone();
        window.focus(&handle, app);
    });
    settle(cx);
}

fn select(view: &Entity<Workspace>, cx: &mut VisualTestContext, paths: &[&str]) {
    view.update(cx, |workspace, cx| {
        workspace.pane_mut().selected = paths.iter().map(|path| path.to_string()).collect();
        cx.notify();
    });
    settle(cx);
}

/// Opens `path` in the bucket saved as `bucket`, or on this computer.
fn go(view: &Entity<Workspace>, cx: &mut VisualTestContext, bucket: Option<&str>, path: &str) {
    view.update(cx, |workspace, cx| {
        let api = match bucket.map(|id| workspace.buckets.state(id)) {
            Some(Some(BucketState::Connected(api))) => api.clone(),
            Some(_) => panic!("the bucket is connected"),
            None => workspace.home.api.clone(),
        };
        workspace.navigate_to(workspace.active_pane, api, path.into(), cx);
    });
    settle(cx);
    focus_files(view, cx);
}

/// The fake's bucket, saved as `b1`.
fn saved(s3: &FakeS3) -> BucketConnection {
    BucketConnection {
        id: "b1".into(),
        service: Service::Other { endpoint: format!("http://{}", s3.addr), region: String::new() },
        bucket: "photos".into(),
        folder: String::new(),
        access_key_id: KEY_ID.into(),
    }
}

/// Copies `paths` from one place with Ctrl+C and pastes them into another.
fn copy(view: &Entity<Workspace>, cx: &mut VisualTestContext, from: (Option<&str>, &str), paths: &[&str], to: (Option<&str>, &str)) {
    go(view, cx, from.0, from.1);
    select(view, cx, paths);
    cx.simulate_keystrokes("ctrl-c");
    go(view, cx, to.0, to.1);
    cx.simulate_keystrokes("ctrl-v");
}

#[gpui::test]
fn a_bucket_is_added_browsed_and_written_without_asking_the_server(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let large: Vec<u8> = (0..9 * 1024 * 1024 + 5).map(|index: u32| (index % 253) as u8).collect();
    std::fs::write(fixture.root.join("large.bin"), &large).unwrap();
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let s3 = FakeS3::start();
    s3.put("2024/", b"");
    s3.put("2024/beach.jpg", b"jpeg bytes");
    s3.put("notes.txt", b"bucket notes");
    let keyring = Arc::new(FakeKeyring::default());
    view.update(cx, |workspace, cx| {
        workspace.buckets.keyring = keyring.clone();
        workspace.desktop_settings.connections.push(ServerConnection { id: "nas".into(), name: "nas".into(), url: boxbox.url.clone() });
        workspace.servers.set("nas", ServerState::Ready { api: boxbox.api(), drives: Vec::new() });
        cx.notify();
    });

    // Settings → Connections → Add bucket: Amazon S3 asks for a region, MinIO for its address.
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "buckets-add");
    settle(cx);
    assert!(cx.debug_bounds("settings-bucket-region").is_some() && cx.debug_bounds("settings-bucket-endpoint").is_none());
    click(cx, "bucket-service");
    settle(cx);
    click(cx, "bucket-service-4");
    settle(cx);
    assert!(cx.debug_bounds("settings-bucket-endpoint").is_some() && cx.debug_bounds("settings-bucket-account").is_none());
    let endpoint = format!("http://{}", s3.addr);
    fill(&view, cx, &[(SettingsField::BucketEndpoint, &endpoint), (SettingsField::BucketName, "photos"), (SettingsField::BucketKeyId, KEY_ID), (SettingsField::BucketSecret, "not the secret")]);

    // The test refuses wrong keys in plain words, and keeps nothing.
    click(cx, "bucket-test");
    wait_for(&view, cx, "the test", |workspace| !testing(workspace));
    assert_eq!(error(&view, cx).as_deref(), Some("The access key ID or the secret access key is wrong. Check them in your storage provider’s dashboard."));
    fill(&view, cx, &[(SettingsField::BucketSecret, SECRET)]);
    click(cx, "bucket-test");
    wait_for(&view, cx, "the test", |workspace| !testing(workspace));
    assert_eq!(error(&view, cx), None);
    assert!(cx.debug_bounds("bucket-tested").is_some(), "the dialog says it connected");
    assert!(keyring.log.lock().unwrap().is_empty() && view.read_with(cx, |workspace, _| workspace.desktop_settings.buckets.is_empty()), "a test keeps nothing");
    // Typing in a field makes that pass old: it was for the values before.
    view.update(cx, |workspace, cx| {
        workspace.pending_field_focus = Some(SettingsField::BucketName);
        cx.notify();
    });
    settle(cx);
    cx.simulate_input("x");
    settle(cx);
    assert!(cx.debug_bounds("bucket-tested").is_none(), "no longer says it connected");
    view.read_with(cx, |workspace, _| assert!(matches!(&workspace.settings_panel.dialog, Some(SettingsDialog::Bucket(dialog)) if matches!(dialog.test, BucketTest::Idle))));
    fill(&view, cx, &[(SettingsField::BucketName, "photos")]);

    // Add bucket tests again, keeps the secret in the keyring and the rest in settings, and opens it.
    click(cx, "bucket-add");
    wait_for(&view, cx, "the bucket to open", |workspace| workspace.settings_panel.dialog.is_none() && workspace.pane().path == "bucket");
    let saved = view.read_with(cx, |workspace, _| workspace.desktop_settings.buckets.clone());
    assert_eq!(saved.len(), 1);
    let bucket = saved[0].clone();
    assert_eq!((bucket.service.clone(), bucket.bucket.as_str(), bucket.access_key_id.as_str(), bucket.label()), (Service::Other { endpoint: endpoint.clone(), region: String::new() }, "photos", KEY_ID, "photos · S3".to_string()));
    assert_eq!(keyring.items.lock().unwrap().get(&bucket.id).map(String::as_str), Some(SECRET));
    assert!(!serde_json::to_string(&saved).unwrap().contains(SECRET), "the secret is only in the keyring");
    let id = Some(bucket.id.as_str());
    assert_eq!(names(&view, cx), ["2024", "notes.txt"]);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.breadcrumbs(workspace.active_pane).into_iter().map(|crumb| crumb.label).collect::<Vec<_>>(), ["photos"]);
        assert_eq!(workspace.pane().api.identity(), ProviderId::Bucket { connection: bucket.id.clone() });
    });

    // The sidebar and the Overview name it, its provider and its endpoint, and how files travel.
    let entry = view.read_with(cx, |workspace, _| workspace.storage().unwrap().into_iter().find(|entry| matches!(entry, overview::Storage::Bucket { .. }))).expect("the bucket is on the Overview");
    let info = entry.info();
    assert_eq!((info.name.to_string(), info.origin.map(|origin| origin.to_string()), info.device), ("photos · S3".to_string(), Some("MinIO or another".to_string()), Some(s3.addr.to_string())));
    assert_eq!(entry.route().as_deref(), Some(ROUTE));
    assert!(view.read_with(cx, |workspace, _| entry.holds(workspace, &workspace.pane().api, "bucket")), "the sidebar row is lit");

    // A prefix opens as a folder.
    view.update(cx, |workspace, cx| workspace.navigate("bucket/2024".into(), cx));
    settle(cx);
    assert_eq!(names(&view, cx), ["beach.jpg"]);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.breadcrumbs(workspace.active_pane).into_iter().map(|crumb| crumb.label).collect::<Vec<_>>(), ["photos", "2024"]));

    // Copied in from this computer: a small file in one request, a large one in parts.
    copy(&view, cx, (None, "home"), &["home/a.txt", "home/large.bin"], (id, "bucket"));
    wait_for_transfers(&view, cx);
    assert_eq!(s3.object("a.txt").as_deref(), Some(&b"a.txt"[..]));
    assert!(s3.object("large.bin").as_deref() == Some(&large[..]), "the large file arrives whole");
    assert!(s3.lines().iter().any(|line| line.starts_with("PUT /photos/large.bin?partNumber=2&uploadId=")), "{:?}", s3.lines());
    assert!(s3.state().uploads.is_empty());
    assert_eq!(names(&view, cx), ["2024", "a.txt", "large.bin", "notes.txt"]);

    // A taken name asks, as anywhere else.
    copy(&view, cx, (None, "home"), &["home/a.txt"], (id, "bucket"));
    wait_for(&view, cx, "the question", |workspace| workspace.transfer_question().is_some());
    view.read_with(cx, |workspace, _| {
        let question = &workspace.transfer_question().unwrap().question;
        assert!(matches!(question, crate::transfer::Question::Conflict { name, .. } if name == "a.txt"), "{question:?}");
    });
    click(cx, "transfer-rename");
    wait_for_transfers(&view, cx);
    assert_eq!(s3.object("a (copy 1).txt").as_deref(), Some(&b"a.txt"[..]));

    // Copied out to this computer, byte for byte.
    copy(&view, cx, (id, "bucket"), &["bucket/notes.txt"], (None, "home"));
    wait_for_transfers(&view, cx);
    assert_eq!(std::fs::read(fixture.root.join("notes.txt")).unwrap(), b"bucket notes");

    // New Folder makes an empty object ending in a slash.
    go(&view, cx, id, "bucket");
    cx.simulate_keystrokes("ctrl-shift-n t r i p s enter");
    wait_for(&view, cx, "the folder", |workspace| workspace.pane().items.iter().any(|item| item.path == "bucket/trips"));
    assert_eq!(s3.object("trips/").as_deref(), Some(&b""[..]));

    // A move inside the bucket is a copy, then a deletion, and says so first.
    select(&view, cx, &["bucket/a (copy 1).txt"]);
    cx.simulate_keystrokes("ctrl-x");
    go(&view, cx, id, "bucket/trips");
    cx.simulate_keystrokes("ctrl-v");
    wait_for(&view, cx, "the question", |workspace| workspace.confirm.is_some());
    view.read_with(cx, |workspace, _| assert_eq!(workspace.confirm.as_ref().unwrap().ask.heading(), "Move by copying?"));
    click(cx, "confirm-accept");
    wait_for_transfers(&view, cx);
    assert_eq!((s3.object("trips/a (copy 1).txt").as_deref(), s3.object("a (copy 1).txt")), (Some(&b"a.txt"[..]), None));
    go(&view, cx, id, "bucket");

    // A deletion says it is final before it happens.
    select(&view, cx, &["bucket/notes.txt"]);
    cx.simulate_keystrokes("delete");
    view.read_with(cx, |workspace, _| {
        let confirm = workspace.confirm.as_ref().expect("a deletion asks first");
        assert_eq!(confirm.ask.heading(), "Delete “notes.txt”?");
        assert!(matches!(&confirm.ask, super::confirm::Ask::Explained { message, .. } if message == "Buckets have no Trash, so deleted items are gone for good."));
    });
    click(cx, "confirm-accept");
    wait_for(&view, cx, "the deletion", |workspace| !workspace.operation_status.is_busy() && !workspace.pane().items.iter().any(|item| item.path == "bucket/notes.txt"));
    assert_eq!(s3.object("notes.txt"), None);

    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());

    // Remove from BoxBox forgets the bucket and its secret; the files stay in it.
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    let remove: &'static str = Box::leak(format!("bucket-remove-{}", bucket.id).into_boxed_str());
    click(cx, remove);
    settle(cx);
    click(cx, "settings-bucket-remove-confirm");
    wait_for(&view, cx, "the keyring", |_| keyring.log.lock().unwrap().iter().any(|line| line == &format!("delete {}", bucket.id)));
    view.read_with(cx, |workspace, _| {
        assert!(workspace.desktop_settings.buckets.is_empty() && workspace.buckets.state(&bucket.id).is_none());
        assert_ne!(workspace.pane().api.identity(), ProviderId::Bucket { connection: bucket.id.clone() }, "the pane left the bucket");
        assert!(workspace.pane().history().0.iter().chain(workspace.pane().history().1.iter()).all(|place| place.api.identity() != ProviderId::Bucket { connection: bucket.id.clone() }));
    });
    assert!(s3.object("a.txt").is_some(), "the files stay in the bucket");
    forget_settings(&view, cx);
}

#[gpui::test]
fn a_bucket_whose_secret_is_gone_asks_for_it_again(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let s3 = FakeS3::start();
    s3.put("notes.txt", b"bucket notes");
    let keyring = Arc::new(FakeKeyring::default());
    let bucket = saved(&s3);
    view.update(cx, |workspace, cx| {
        workspace.buckets.keyring = keyring.clone();
        workspace.desktop_settings.buckets.push(bucket.clone());
        workspace.connect_buckets(cx);
    });
    wait_for(&view, cx, "the check", |workspace| matches!(workspace.buckets.state("b1"), Some(BucketState::NoKey(_))));
    let pending = view.read_with(cx, |workspace, _| workspace.storage().unwrap().into_iter().find(|entry| matches!(entry, overview::Storage::BucketPending { .. }))).unwrap();
    assert!(matches!(pending.info().state, crate::components::DriveState::Status { status, .. } if status == "Needs its secret access key"));

    // Opening it brings the dialog back, filled in but for the secret.
    view.update(cx, |workspace, cx| workspace.open_bucket(bucket.clone(), cx));
    settle(cx);
    view.read_with(cx, |workspace, cx| {
        assert!(matches!(&workspace.settings_panel.dialog, Some(SettingsDialog::Bucket(dialog)) if dialog.editing.as_deref() == Some("b1")));
        assert_eq!(workspace.settings_field(SettingsField::BucketName).read(cx).text(), "photos");
        assert_eq!(workspace.settings_field(SettingsField::BucketSecret).read(cx).text(), "");
        assert!(workspace.settings_panel.error.as_deref().is_some_and(|error| error.starts_with("The secret access key is not saved on this computer.")));
    });
    fill(&view, cx, &[(SettingsField::BucketSecret, SECRET)]);
    click(cx, "bucket-add");
    wait_for(&view, cx, "the bucket to open", |workspace| workspace.pane().path == "bucket");
    assert_eq!(names(&view, cx), ["notes.txt"]);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.desktop_settings.buckets, std::slice::from_ref(&bucket), "the same bucket, not a second one");
        assert!(matches!(workspace.buckets.state("b1"), Some(BucketState::Connected(_))));
        assert_eq!(workspace.active_pane, PaneTarget(workspace.pane().id));
    });
    assert_eq!(keyring.items.lock().unwrap().get("b1").map(String::as_str), Some(SECRET));
    forget_settings(&view, cx);
}

#[gpui::test]
fn files_from_another_app_go_through_the_transfer_and_a_taken_name_asks(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let s3 = FakeS3::start();
    s3.put("a.txt", b"already there");
    let keyring = Arc::new(FakeKeyring::default());
    keyring.items.lock().unwrap().insert("b1".into(), SECRET.into());
    view.update(cx, |workspace, cx| {
        workspace.buckets.keyring = keyring.clone();
        workspace.desktop_settings.buckets.push(saved(&s3));
        workspace.connect_buckets(cx);
    });
    wait_for(&view, cx, "the check", |workspace| matches!(workspace.buckets.state("b1"), Some(BucketState::Connected(_))));
    go(&view, cx, Some("b1"), "bucket");
    let api = view.read_with(cx, |workspace, _| workspace.pane().api.clone());
    let files = crate::os_clipboard::Files { op: crate::os_clipboard::FileOp::Copy, paths: vec![fixture.root.join("a.txt")] };
    view.update(cx, |workspace, cx| workspace.receive_files(workspace.active_pane, api.clone(), "bucket".into(), files, cx));
    wait_for(&view, cx, "the question", |workspace| workspace.transfer_question().is_some());
    // A key is unique, so Keep both renames, as on this computer, and Replace deletes first.
    view.read_with(cx, |workspace, _| {
        let question = &workspace.transfer_question().unwrap().question;
        assert!(matches!(question, Question::Conflict { keep_both: KeepBoth::Rename(name), replace: Some(Replace::Delete), .. } if name == "a (copy 1).txt"), "{question:?}");
    });
    click(cx, "transfer-rename");
    wait_for_transfers(&view, cx);
    assert_eq!(s3.object("a (copy 1).txt").as_deref(), Some(&b"a.txt"[..]));
    assert_eq!(s3.object("a.txt").as_deref(), Some(&b"already there"[..]), "nothing was overwritten");
    forget_settings(&view, cx);
}

#[gpui::test]
fn a_bucket_keeps_one_api_that_stops_everywhere_once_removed(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let s3 = FakeS3::start();
    s3.put("notes.txt", b"bucket notes");
    let keyring = Arc::new(FakeKeyring::default());
    keyring.items.lock().unwrap().insert("b1".into(), SECRET.into());
    view.update(cx, |workspace, cx| {
        workspace.buckets.keyring = keyring.clone();
        workspace.desktop_settings.buckets.push(saved(&s3));
        workspace.connect_buckets(cx);
    });
    wait_for(&view, cx, "the check", |workspace| matches!(workspace.buckets.state("b1"), Some(BucketState::Connected(_))));

    // A tab opened before the Overview's Refresh and one opened after share one Api.
    go(&view, cx, Some("b1"), "bucket");
    let first = view.read_with(cx, |workspace, _| workspace.pane().api.clone());
    view.update(cx, |workspace, cx| workspace.refresh_buckets(cx));
    wait_for(&view, cx, "the refresh", |workspace| !workspace.buckets.busy());
    assert_eq!(s3.lines().iter().filter(|line| line.contains("max-keys=1")).count(), 2, "Refresh asked the bucket again: {:?}", s3.lines());
    cx.simulate_keystrokes("ctrl-t");
    settle(cx);
    go(&view, cx, Some("b1"), "bucket");
    assert!(view.read_with(cx, |workspace, _| Arc::ptr_eq(&workspace.pane().api, &first)));
    // So a copy pasted in the second tab shows in the first.
    select(&view, cx, &["bucket/notes.txt"]);
    cx.simulate_keystrokes("ctrl-c ctrl-v");
    wait_for_transfers(&view, cx);
    assert!(s3.object("notes (copy 1).txt").is_some());
    wait_for(&view, cx, "the first tab", |workspace| workspace.tabs[0].items.iter().any(|item| item.name == "notes (copy 1).txt"));

    // Cut in the bucket, then Remove from BoxBox: the Api every tab and the
    // clipboard held stops, so the paste fails in plain words and deletes nothing.
    select(&view, cx, &["bucket/notes.txt"]);
    cx.simulate_keystrokes("ctrl-x");
    view.update(cx, |workspace, cx| workspace.remove_bucket("b1", cx));
    settle(cx);
    let heard = s3.lines().len();
    let removed = "This bucket was removed from BoxBox on this computer.";
    assert_eq!(first.list("bucket").unwrap_err().to_string(), removed);
    go(&view, cx, None, "home");
    cx.simulate_keystrokes("ctrl-v");
    wait_for(&view, cx, "the question", |workspace| workspace.confirm.is_some());
    click(cx, "confirm-accept");
    wait_for_transfers(&view, cx);
    view.read_with(cx, |workspace, _| {
        let failed: Vec<&str> = workspace.jobs.iter().filter_map(|job| match &job.state {
            JobState::Failed(message) => Some(message.as_str()),
            _ => None,
        }).collect();
        assert!(matches!(failed.as_slice(), [message] if message.ends_with(removed)), "{failed:?}");
    });
    assert_eq!(s3.lines().len(), heard, "nothing reached the bucket after it was removed: {:?}", &s3.lines()[heard..]);
    assert!(s3.object("notes.txt").is_some() && !fixture.root.join("notes.txt").exists());
    forget_settings(&view, cx);
}

#[gpui::test]
fn a_save_that_ends_after_remove_keeps_nothing(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let s3 = FakeS3::start();
    let keyring = Arc::new(FakeKeyring::default());
    let bucket = saved(&s3);
    view.update(cx, |workspace, cx| {
        workspace.buckets.keyring = keyring.clone();
        workspace.desktop_settings.buckets.push(bucket.clone());
        workspace.connect_buckets(cx);
    });
    wait_for(&view, cx, "the check", |workspace| matches!(workspace.buckets.state("b1"), Some(BucketState::NoKey(_))));
    view.update(cx, |workspace, cx| workspace.open_bucket(bucket.clone(), cx));
    settle(cx);
    fill(&view, cx, &[(SettingsField::BucketSecret, SECRET)]);
    // Save, close the dialog, and Remove from BoxBox before the bucket answers.
    view.update(cx, |workspace, cx| {
        workspace.test_bucket(true, cx);
        workspace.settings_panel.dialog = None;
        workspace.remove_bucket("b1", cx);
    });
    wait_for(&view, cx, "the save's test", |_| s3.lines().iter().any(|line| line.contains("max-keys=1")));
    wait_for(&view, cx, "the removal", |_| keyring.log.lock().unwrap().iter().any(|line| line == "delete b1"));
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(workspace.desktop_settings.buckets.is_empty(), "the bucket did not come back");
        assert!(workspace.buckets.state("b1").is_none());
    });
    assert_eq!(*keyring.log.lock().unwrap(), ["delete b1"], "the Save kept no secret");
    assert!(keyring.items.lock().unwrap().is_empty());
    forget_settings(&view, cx);
}

#[gpui::test]
fn one_add_bucket_makes_one_bucket_whatever_is_picked_meanwhile(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let s3 = FakeS3::start();
    let keyring = Arc::new(FakeKeyring::default());
    view.update(cx, |workspace, cx| {
        workspace.buckets.keyring = keyring.clone();
        cx.notify();
    });
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "buckets-add");
    settle(cx);
    click(cx, "bucket-service");
    settle(cx);
    click(cx, "bucket-service-4");
    settle(cx);
    let endpoint = format!("http://{}", s3.addr);
    fill(&view, cx, &[(SettingsField::BucketEndpoint, &endpoint), (SettingsField::BucketName, "photos"), (SettingsField::BucketKeyId, KEY_ID), (SettingsField::BucketSecret, SECRET)]);
    let dialog = |workspace: &Workspace| match &workspace.settings_panel.dialog {
        Some(SettingsDialog::Bucket(dialog)) => Some((dialog.service, matches!(dialog.test, BucketTest::Running { .. }), dialog.test.saving())),
        _ => None,
    };

    // A plain test drops its result when another provider is picked, as when a field is typed in.
    view.update(cx, |workspace, cx| {
        workspace.test_bucket(false, cx);
        workspace.choose_bucket_service(Kind::Other, cx);
        assert_eq!(dialog(workspace), Some((Kind::Other, true, false)), "the provider shown changes nothing");
        workspace.choose_bucket_service(Kind::Aws, cx);
        assert_eq!(dialog(workspace), Some((Kind::Aws, false, false)));
        workspace.choose_bucket_service(Kind::Other, cx);
    });
    settle(cx);
    assert!(cx.debug_bounds("bucket-tested").is_none() && error(&view, cx).is_none(), "the dropped test says nothing");

    // Add bucket, then before the bucket answers: the provider picked again,
    // another provider, and Add bucket once more. The Save keeps its values and runs once.
    view.update(cx, |workspace, cx| {
        workspace.test_bucket(true, cx);
        for kind in [Kind::Other, Kind::Aws, Kind::R2] {
            workspace.choose_bucket_service(kind, cx);
            assert_eq!(dialog(workspace), Some((Kind::Other, true, true)), "{kind:?} while saving");
        }
        workspace.test_bucket(true, cx);
    });
    wait_for(&view, cx, "the bucket to open", |workspace| workspace.settings_panel.dialog.is_none() && workspace.pane().path == "bucket");
    let saved = view.read_with(cx, |workspace, _| workspace.desktop_settings.buckets.clone());
    assert_eq!(saved.len(), 1, "one bucket: {saved:?}");
    assert_eq!(*keyring.log.lock().unwrap(), [format!("store {}", saved[0].id)]);
    assert_eq!(s3.lines().iter().filter(|line| line.contains("max-keys=1")).count(), 2, "the dropped test and one Save asked the bucket: {:?}", s3.lines());

    // On screen, a Save under way shows the provider it uses, and the picker does not open.
    view.update(cx, |workspace, cx| {
        workspace.open_bucket_dialog(None, None, cx);
        if let Some(SettingsDialog::Bucket(dialog)) = &mut workspace.settings_panel.dialog {
            dialog.test = BucketTest::Running { attempt: u64::MAX, saving: true };
        }
        cx.notify();
    });
    settle(cx);
    click(cx, "bucket-service");
    settle(cx);
    assert!(cx.debug_bounds("bucket-service-0").is_none(), "the provider list stays closed");
    view.update(cx, |workspace, cx| {
        workspace.settings_panel.dialog = None;
        cx.notify();
    });
    forget_settings(&view, cx);
}

#[gpui::test]
fn compact_bucket_dialog_keeps_each_providers_fields_and_actions(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    view.update(cx, |workspace, cx| workspace.open_bucket_dialog(None, None, cx));
    cx.simulate_resize(gpui::size(gpui::px(640.), gpui::px(400.)));
    for (kind, _) in Kind::OPTIONS {
        view.update(cx, |workspace, cx| workspace.choose_bucket_service(kind, cx));
        settle(cx);
        let panel = cx.debug_bounds("modal-panel").unwrap();
        assert_eq!(cx.debug_bounds("settings-bucket-account").is_some(), kind == Kind::R2);
        assert_eq!(cx.debug_bounds("settings-bucket-region").is_some(), kind != Kind::R2);
        assert_eq!(cx.debug_bounds("settings-bucket-endpoint").is_some(), kind == Kind::Other);
        let test = cx.debug_bounds("bucket-test").unwrap();
        let add = cx.debug_bounds("bucket-add").unwrap();
        assert!(cx.debug_bounds("settings-bucket-secret").unwrap().bottom() <= test.top(), "{kind:?} needs scrolling to see the secret");
        assert!(test.right() < add.left() && add.bottom() <= panel.bottom());
        assert!(panel.bottom() <= gpui::px(400.));
    }
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.debug_bounds("bucket-add").is_none());
}

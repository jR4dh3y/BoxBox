//! A fresh profile opens into files. Add location is available on demand.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::features_test::{names, open, open_on, settle};
use super::google_drive::tests::{endpoints, FakeKeyring};
use super::google_drive::OAuthConfig;
use super::parity_test::{click, TestConfig};
use super::rclone_drives::AFTER_LAUNCH;
use super::rclone_drives_test::{find, wait_for};
use super::starting_point::Choice;
use super::{SettingsSection, Workspace};
use crate::google::fake::{FakeServer, Reply};
use crate::google::Client;
use crate::rclone::fake::FakeRclone;
use crate::settings_state::{BucketDialog, GoogleSignIn, RcloneLocation, SettingsDialog};

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

/// Builds without BoxBox's own Google client offer no Connect Google Drive.
fn set_built_in(view: &Entity<Workspace>, cx: &mut VisualTestContext, google: &FakeServer, built_in: Option<Client>) {
    view.update(cx, |workspace, cx| {
        workspace.google_drives.config = OAuthConfig { endpoints: endpoints(google), built_in, keyring: Arc::new(FakeKeyring::default()) };
        cx.notify();
    });
    settle(cx);
}

/// A profile an earlier BoxBox saved a server and a Google account in.
fn upgraded(path: PathBuf) -> TestConfig {
    let config = TestConfig::new(path);
    let earlier = br#"{"accent":"green",
        "connections":[{"id":"a1","name":"nas","url":"http://127.0.0.1:9"}],
        "google_drives":[{"id":"g1","account_email":"ann@example.com","client_id":"own-client"}]}"#;
    crate::persist::atomic_write(crate::persist::DESKTOP_SETTINGS.path(), earlier).unwrap();
    config
}

#[gpui::test]
fn first_launch_opens_files_without_a_dialog(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    settle(cx);
    assert_eq!(names(&view, cx), ["a.txt"]);
    assert!(!shown(cx, "starting-point"));
    cx.simulate_keystrokes("ctrl-shift-n");
    settle(cx);
    view.read_with(cx, |workspace, _| assert!(workspace.operation_dialog.is_some()));
}

#[gpui::test]
fn add_location_fits_the_smallest_window_when_drive_becomes_available(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    set_built_in(&view, cx, &google, None);
    cx.simulate_resize(gpui::size(gpui::px(640.), gpui::px(400.)));
    settle(cx);
    click(cx, "sidebar-add-location");
    settle(cx);
    let compact = cx.debug_bounds("modal-panel").unwrap();
    let built_in = Client { id: "boxbox.apps.googleusercontent.com".into(), secret: "secret".into() };
    set_built_in(&view, cx, &google, Some(built_in));
    let server = cx.debug_bounds("starting-server").unwrap();
    let drive = cx.debug_bounds("starting-google").unwrap();
    let bucket = cx.debug_bounds("starting-bucket").unwrap();
    let panel = cx.debug_bounds("modal-panel").unwrap();
    assert!(server.bottom() <= drive.top() && drive.bottom() <= bucket.top());
    assert!(bucket.bottom() <= panel.bottom(), "all choices fit the minimum window");
    assert_eq!(panel.size.width, compact.size.width);
    assert!(panel.size.height > compact.size.height);
    cx.simulate_keystrokes("up space");
    settle(cx);
    assert!(shown(cx, "settings-bucket-name"));
}

#[gpui::test]
fn the_keyboard_reaches_every_choice(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    set_built_in(&view, cx, &google, Some(Client { id: "boxbox.apps.googleusercontent.com".into(), secret: "secret".into() }));
    click(cx, "sidebar-add-location");
    settle(cx);
    let highlighted = |cx: &mut VisualTestContext| view.read_with(cx, |workspace, _| workspace.starting_point.and_then(|open| open.highlighted));
    // Enter takes nothing until the keyboard is on a choice.
    cx.simulate_keystrokes("enter");
    assert!(shown(cx, "starting-point"));
    cx.simulate_keystrokes("tab");
    assert_eq!(highlighted(cx), Some(Choice::Server));
    cx.simulate_keystrokes("tab");
    assert_eq!(highlighted(cx), Some(Choice::GoogleDrive));
    cx.simulate_keystrokes("down");
    assert_eq!(highlighted(cx), Some(Choice::Bucket));
    cx.simulate_keystrokes("down");
    assert_eq!(highlighted(cx), Some(Choice::Server), "round the end");
    cx.simulate_keystrokes("shift-tab up up");
    assert_eq!(highlighted(cx), Some(Choice::Server));
    // The folder behind keeps its selection.
    view.read_with(cx, |workspace, _| assert!(workspace.pane().selected.is_empty()));
    cx.simulate_keystrokes("enter");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.starting_point, None);
        assert!(matches!(workspace.settings_panel.dialog, Some(SettingsDialog::EditConnection { index: None })));
    });
}

#[gpui::test]
fn connect_google_drive_needs_a_built_in_client_and_a_cancel_leaves_local_browsing(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt", "docs/b.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    set_built_in(&view, cx, &google, None);
    click(cx, "sidebar-add-location");
    settle(cx);
    assert!(!shown(cx, "starting-google"), "a sign-in only Advanced could finish is not offered");
    let built_in = Client { id: "boxbox.apps.googleusercontent.com".into(), secret: "secret".into() };
    set_built_in(&view, cx, &google, Some(built_in));
    assert!(shown(cx, "starting-google"));

    click(cx, "starting-google");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.starting_point, None);
        assert!(workspace.settings_open);
        assert!(matches!(workspace.settings_panel.dialog, Some(SettingsDialog::GoogleDrive(GoogleSignIn::Choosing { advanced: false }))));
    });
    click(cx, "google-sign-in");
    settle(cx);
    let url = cx.opened_url().expect("Google's consent page opened in the browser");
    assert!(url.contains("client_id=boxbox.apps.googleusercontent.com"), "{url}");
    assert!(shown(cx, "google-waiting"));
    let redirect = url::Url::parse(&url).unwrap().query_pairs().find(|(key, _)| key == "redirect_uri").unwrap().1.into_owned();
    let address = redirect.trim_start_matches("http://").to_string();

    click(cx, "settings-dialog-cancel");
    settle(cx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::net::TcpStream::connect(&address).is_ok() {
        assert!(std::time::Instant::now() < deadline, "the listener closed");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(workspace.settings_panel.dialog.is_none());
        assert!(workspace.settings_panel.error.is_none(), "a cancel is not an error");
        assert!(workspace.desktop_settings.google_drives.is_empty());
    });
    assert!(google.lines().is_empty(), "nothing reached Google: {:?}", google.lines());

    // Local browsing goes on.
    click(cx, "close-settings");
    settle(cx);
    cx.simulate_keystrokes("ctrl-l h o m e / d o c s enter");
    settle(cx);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().path, "home/docs"));
    assert_eq!(names(&view, cx), ["b.txt"]);
    assert!(!shown(cx, "starting-point"));
}

#[gpui::test]
fn an_upgraded_profile_with_saved_connections_does_not_see_the_card(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open_on(cx, &["a.txt"], upgraded);
    assert!(!shown(cx, "starting-point"));
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.desktop_settings.connections.len(), 1);
        assert_eq!(workspace.desktop_settings.google_drives.len(), 1);
    });
    assert_eq!(names(&view, cx), ["a.txt"]);
}

#[gpui::test]
fn add_location_opens_connections_and_closes_from_the_header(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    click(cx, "sidebar-add-location");
    settle(cx);
    let close = cx.debug_bounds("starting-close").unwrap();
    let server = cx.debug_bounds("starting-server").unwrap();
    assert!(close.bottom() <= server.top(), "Close belongs above the providers");
    click(cx, "starting-close");
    settle(cx);
    assert!(!shown(cx, "starting-point"));

    click(cx, "sidebar-add-location");
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!shown(cx, "starting-point"), "Escape closes it too");

    click(cx, "sidebar-add-location");
    settle(cx);
    click(cx, "starting-server");
    settle(cx);
    view.read_with(cx, |workspace, _| assert!(matches!(workspace.settings_panel.dialog, Some(SettingsDialog::EditConnection { index: None }))));

    // S3-compatible storage opens Add bucket, empty.
    view.update(cx, |workspace, cx| {
        workspace.settings_open = false;
        workspace.settings_panel.dialog = None;
        cx.notify();
    });
    click(cx, "sidebar-add-location");
    settle(cx);
    click(cx, "starting-bucket");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.starting_point, None);
        assert!(workspace.settings_open && workspace.settings_section == SettingsSection::Connections);
        assert!(matches!(&workspace.settings_panel.dialog, Some(SettingsDialog::Bucket(BucketDialog { editing: None, .. }))));
    });
    assert!(shown(cx, "settings-bucket-region") && shown(cx, "settings-bucket-name"));
}

/// Whether the last look for rclone has answered.
fn looked(workspace: &Workspace) -> bool {
    !workspace.rclone.looking() && workspace.rclone.found().is_some()
}

#[gpui::test]
fn rclone_google_drives_offer_connect_google_drive_without_a_built_in_client(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    set_built_in(&view, cx, &google, None);
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    cx.executor().advance_clock(AFTER_LAUNCH);
    settle(cx);
    assert_eq!(rclone.launches(), 0, "a fresh profile has no saved remotes to connect");
    click(cx, "sidebar-add-location");
    wait_for(&view, cx, "the look for rclone", looked);
    assert_eq!(rclone.launches(), 1);
    assert!(shown(cx, "starting-google"), "rclone's Google Drives can be used with clicks alone");

    // It opens the Google Drive screen, which lists them; there is no Sign in with Google.
    click(cx, "starting-google");
    wait_for(&view, cx, "the screen's look for rclone", looked);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.starting_point, None);
        assert!(matches!(workspace.settings_panel.dialog, Some(SettingsDialog::GoogleDrive(GoogleSignIn::Choosing { advanced: false }))));
    });
    assert!(shown(cx, "rclone-use-0") && shown(cx, "rclone-use-1"));
    assert!(!shown(cx, "google-sign-in"));
    assert!(google.lines().is_empty(), "nothing reached Google: {:?}", google.lines());
}

#[gpui::test]
fn add_location_looks_for_rclone_and_offers_only_remotes_not_in_use(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    set_built_in(&view, cx, &google, None);
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    click(cx, "sidebar-add-location");
    wait_for(&view, cx, "the look for rclone", looked);
    assert_eq!(rclone.launches(), 1, "Add location looks at once");
    assert!(shown(cx, "starting-google"));
    click(cx, "starting-close");
    settle(cx);

    // Both Google Drives are locations already: nothing is left to connect with clicks.
    view.update(cx, |workspace, cx| {
        for (id, remote) in [("r1", "Personal Drive"), ("r2", "work")] {
            workspace.desktop_settings.rclone_drives.push(RcloneLocation { id: id.into(), remote: remote.into() });
        }
        cx.notify();
    });
    // Their sidebar rows move Add location down.
    settle(cx);
    click(cx, "sidebar-add-location");
    wait_for(&view, cx, "the second look for rclone", looked);
    assert!(shown(cx, "starting-point"));
    assert!(shown(cx, "starting-server") && !shown(cx, "starting-google"));
}

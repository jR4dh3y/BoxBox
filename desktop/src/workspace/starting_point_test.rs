//! "Choose a starting point" through the rendered window: a first launch
//! shows it once, each choice does what it says, a profile from an earlier
//! BoxBox never sees it, and Add location brings the choices back.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::features_test::{names, open, open_on, settle, Fixture};
use super::google_drive::tests::{endpoints, FakeKeyring};
use super::google_drive::OAuthConfig;
use super::parity_test::{click, TestConfig};
use super::rclone_drives::AFTER_LAUNCH;
use super::rclone_drives_test::{find, wait_for};
use super::starting_point::{Choice, StartingPointCard};
use super::{startup, Fonts, SettingsSection, Workspace};
use crate::api::Api;
use crate::google::fake::{FakeServer, Reply};
use crate::google::Client;
use crate::rclone::fake::FakeRclone;
use crate::settings_state::{BucketDialog, DesktopSettings, GoogleSignIn, RcloneLocation, SettingsDialog, StartingPoint};

fn card(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<StartingPointCard> {
    view.read_with(cx, |workspace, _| workspace.starting_point.map(|open| open.card))
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

/// A first launch, once the card it opens after its first frame is drawn.
fn first_launch<'a>(cx: &'a mut TestAppContext, files: &[&str]) -> (Entity<Workspace>, &'a mut VisualTestContext, Fixture) {
    let (view, cx, fixture) = open_on(cx, files, TestConfig::fresh);
    settle(cx);
    (view, cx, fixture)
}

/// What the next launch reads.
fn saved() -> StartingPoint {
    DesktopSettings::load().starting_point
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
    let config = TestConfig::fresh(path);
    let earlier = br#"{"accent":"green",
        "connections":[{"id":"a1","name":"nas","url":"http://127.0.0.1:9"}],
        "google_drives":[{"id":"g1","account_email":"ann@example.com","client_id":"own-client"}]}"#;
    crate::persist::atomic_write(crate::persist::DESKTOP_SETTINGS.path(), earlier).unwrap();
    config
}

#[gpui::test]
fn a_first_launch_shows_the_card_and_the_next_one_does_not(cx: &mut TestAppContext) {
    let (view, cx, fixture) = first_launch(cx, &["a.txt"]);
    assert_eq!(card(&view, cx), Some(StartingPointCard::FirstRun));
    assert!(shown(cx, "starting-local") && shown(cx, "starting-server") && shown(cx, "starting-skip"));
    assert!(!shown(cx, "starting-bucket"), "a bucket is added later, from Add location");
    assert_eq!(saved(), StartingPoint::Unanswered);
    // The folder is listed behind it.
    assert_eq!(names(&view, cx), ["a.txt"]);

    // Use local files: the card goes and the folder stays.
    click(cx, "starting-local");
    settle(cx);
    assert_eq!(card(&view, cx), None);
    assert!(!shown(cx, "starting-point"));
    view.read_with(cx, |workspace, _| {
        assert!(!workspace.settings_open);
        assert_eq!(workspace.pane().path, "home");
    });
    assert_eq!(names(&view, cx), ["a.txt"]);
    assert_eq!(saved(), StartingPoint::Answered);

    // The preferences the harness saved would keep the card away on their own.
    let _ = std::fs::remove_file(crate::persist::PREFERENCES.path());
    let api = Api::local_with_root(fixture.root.clone()).unwrap();
    let (next, cx) = cx.add_window_view(|window, cx| Workspace::new(startup::Startup::deferred(api, "home"), Fonts { sans: "sans-serif".into(), mono: "monospace".into() }, window, cx));
    cx.run_until_parked();
    assert_eq!(card(&next, cx), None, "answered once, for good");
    assert!(!shown(cx, "starting-point"));
}

#[gpui::test]
fn pair_a_boxbox_server_opens_the_add_server_dialog(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = first_launch(cx, &["a.txt"]);
    click(cx, "starting-server");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.starting_point, None);
        assert!(workspace.settings_open && workspace.settings_section == SettingsSection::Connections);
        assert!(matches!(workspace.settings_panel.dialog, Some(SettingsDialog::EditConnection { index: None })));
    });
    assert!(shown(cx, "settings-connection-name") && shown(cx, "settings-connection-code") && shown(cx, "settings-connection-save"));
    assert_eq!(saved(), StartingPoint::Answered);
}

#[gpui::test]
fn skip_for_now_puts_the_card_away(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = first_launch(cx, &["a.txt"]);
    click(cx, "starting-skip");
    settle(cx);
    assert_eq!(card(&view, cx), None);
    view.read_with(cx, |workspace, _| assert!(!workspace.settings_open));
    assert_eq!(saved(), StartingPoint::Answered);
}

#[gpui::test]
fn escape_counts_as_skip(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = first_launch(cx, &["a.txt"]);
    // The card holds the folder's keys.
    cx.simulate_keystrokes("ctrl-shift-n");
    view.read_with(cx, |workspace, _| assert!(workspace.operation_dialog.is_none()));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(card(&view, cx), None);
    view.read_with(cx, |workspace, _| assert!(!workspace.settings_open));
    assert_eq!(saved(), StartingPoint::Answered);
}

#[gpui::test]
fn the_keyboard_reaches_every_choice(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = first_launch(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    set_built_in(&view, cx, &google, Some(Client { id: "boxbox.apps.googleusercontent.com".into(), secret: "secret".into() }));
    let highlighted = |cx: &mut VisualTestContext| view.read_with(cx, |workspace, _| workspace.starting_point.and_then(|open| open.highlighted));
    // Enter takes nothing until the keyboard is on a choice.
    cx.simulate_keystrokes("enter");
    assert_eq!(card(&view, cx), Some(StartingPointCard::FirstRun));
    cx.simulate_keystrokes("tab");
    assert_eq!(highlighted(cx), Some(Choice::LocalFiles));
    cx.simulate_keystrokes("tab tab");
    assert_eq!(highlighted(cx), Some(Choice::GoogleDrive));
    cx.simulate_keystrokes("down");
    assert_eq!(highlighted(cx), Some(Choice::LocalFiles), "round the end");
    cx.simulate_keystrokes("shift-tab up");
    assert_eq!(highlighted(cx), Some(Choice::Server));
    // The folder behind keeps its selection.
    view.read_with(cx, |workspace, _| assert!(workspace.pane().selected.is_empty()));
    cx.simulate_keystrokes("enter");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.starting_point, None);
        assert!(matches!(workspace.settings_panel.dialog, Some(SettingsDialog::EditConnection { index: None })));
    });
    assert_eq!(saved(), StartingPoint::Answered);
}

#[gpui::test]
fn connect_google_drive_needs_a_built_in_client_and_a_cancel_leaves_local_browsing(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = first_launch(cx, &["a.txt", "docs/b.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    set_built_in(&view, cx, &google, None);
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
    assert_eq!(saved(), StartingPoint::Answered);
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
    assert_eq!(card(&view, cx), None);
}

#[gpui::test]
fn an_upgraded_profile_with_saved_connections_does_not_see_the_card(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open_on(cx, &["a.txt"], upgraded);
    assert_eq!(card(&view, cx), None);
    assert!(!shown(cx, "starting-point"));
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.desktop_settings.connections.len(), 1);
        assert_eq!(workspace.desktop_settings.google_drives.len(), 1);
    });
    assert_eq!(names(&view, cx), ["a.txt"]);
}

/// A settings file a case writes. Its path is resolved only once the test's
/// profile is in place: the first read fixes where the settings live.
#[derive(Clone, Copy)]
enum File {
    Preferences,
    Desktop,
}

#[test]
fn only_a_profile_without_settings_files_is_new() {
    let folder = std::env::temp_dir().join(format!("boxbox-first-run-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let cases = [
        ("no settings at all", None, StartingPoint::Unanswered),
        ("changed preferences only", Some((File::Preferences, r#"{"show_hidden_files":true}"#)), StartingPoint::Answered),
        ("desktop settings from before the card", Some((File::Desktop, r#"{"accent":"rose"}"#)), StartingPoint::Answered),
        ("unreadable desktop settings", Some((File::Desktop, "{not json")), StartingPoint::Answered),
        ("closed before answering", Some((File::Desktop, r#"{"starting_point":"unanswered"}"#)), StartingPoint::Unanswered),
        ("a saved server", Some((File::Desktop, r#"{"starting_point":"unanswered","connections":[{"id":"a1","name":"nas","url":"http://nas:8080"}]}"#)), StartingPoint::Answered),
        ("a saved Google account", Some((File::Desktop, r#"{"starting_point":"unanswered","google_drives":[{"id":"g1","account_email":"ann@example.com","client_id":"id"}]}"#)), StartingPoint::Answered),
        ("a saved rclone location", Some((File::Desktop, r#"{"starting_point":"unanswered","rclone_drives":[{"id":"r1","remote":"Personal Drive"}]}"#)), StartingPoint::Answered),
        ("a saved bucket", Some((File::Desktop, r#"{"starting_point":"unanswered","buckets":[{"id":"b1","service":{"kind":"r2","account_id":"0123abcd"},"bucket":"photos","folder":"","access_key_id":"AKID"}]}"#)), StartingPoint::Answered),
    ];
    for (profile, file, expected) in cases {
        let _config = TestConfig::fresh(folder.join("config"));
        if let Some((file, text)) = file {
            let store = match file {
                File::Preferences => &crate::persist::PREFERENCES,
                File::Desktop => &crate::persist::DESKTOP_SETTINGS,
            };
            crate::persist::atomic_write(store.path(), text.as_bytes()).unwrap();
        }
        let api = Api::local_with_root(folder.clone()).unwrap();
        assert_eq!(startup::Startup::deferred(api, "").desktop_settings.starting_point, expected, "{profile}");
    }
    let _ = std::fs::remove_dir_all(folder);
}

#[gpui::test]
fn add_location_reopens_the_choices_with_close(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    assert_eq!(card(&view, cx), None, "a profile that answered sees no card");
    click(cx, "sidebar-add-location");
    settle(cx);
    assert_eq!(card(&view, cx), Some(StartingPointCard::AddLocation));
    assert!(shown(cx, "starting-server") && shown(cx, "starting-close"));
    assert!(!shown(cx, "starting-local") && !shown(cx, "starting-skip"));
    click(cx, "starting-close");
    settle(cx);
    assert_eq!(card(&view, cx), None);

    click(cx, "sidebar-add-location");
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(card(&view, cx), None, "Escape closes it too");

    click(cx, "sidebar-add-location");
    settle(cx);
    click(cx, "starting-server");
    settle(cx);
    view.read_with(cx, |workspace, _| assert!(matches!(workspace.settings_panel.dialog, Some(SettingsDialog::EditConnection { index: None }))));
    assert_eq!(saved(), StartingPoint::Answered);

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
    let (view, cx, _fixture) = first_launch(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    set_built_in(&view, cx, &google, None);
    let rclone = FakeRclone::new();
    find(&view, cx, &rclone);
    // Starting rclone forks this process: not during the first frames.
    settle(cx);
    assert_eq!(rclone.launches(), 0, "nothing asks rclone before the launch delay");
    assert!(!shown(cx, "starting-google"));
    cx.executor().advance_clock(AFTER_LAUNCH);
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
    assert_eq!(saved(), StartingPoint::Answered);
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
    assert_eq!(card(&view, cx), Some(StartingPointCard::AddLocation));
    assert!(shown(cx, "starting-server") && !shown(cx, "starting-google"));
}

//! Google Drive through the rendered window: My Drive opens from the sidebar
//! and lists by ID while a paired BoxBox server hears nothing of it; a
//! folder completed in the path bar opens; Refresh shows a folder renamed in
//! Google Drive; the latest location clicked opens when an earlier one
//! answers first; a sign-in waiting on the browser can be cancelled, and one
//! is kept even when Google cannot report the space; a sign-in Google stops
//! accepting signs the account out; a connect that ends after a new sign-in
//! changes nothing; a cancelled sign-in that Google finishes later does not
//! bring a disconnected account back; signing in again while the keyring
//! takes the first sign-in saves the account once; Disconnect stops the
//! account everywhere; and Refresh asks for the space again.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::features_test::{names, notices, open, settle};
use super::google_drive::tests::{consent, endpoints, FakeKeyring, HeldStore, ID_TOKEN};
use super::google_drive::{DriveState, OAuthConfig, DIRECT_LABEL};
use super::parity_test::click;
use super::servers::ServerState;
use super::{overview, PaneTarget, Workspace};
use crate::api::drive::MY_DRIVE;
use crate::api::ProviderId;
use crate::google::fake::{FakeServer, Reply};
use crate::google::{Client, Endpoints, SIGN_IN_AGAIN};
use crate::pane::Listing;
use crate::settings_state::{DriveConnection, ServerConnection};
use crate::transfer::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};
use crate::ui::SettingsField;

const BUILT_IN: &str = "boxbox.apps.googleusercontent.com";

fn file(id: &str, name: &str, folder: bool) -> String {
    let mime = if folder { "application/vnd.google-apps.folder" } else { "text/plain" };
    format!(r#"{{"id":"{id}","name":"{name}","mimeType":"{mime}","size":"5","modifiedTime":"2026-01-02T03:04:05Z","webViewLink":"https://drive.google.com/file/d/{id}/view"}}"#)
}

/// My Drive's listing: Docs and two report.txt files, and Docs holding notes.txt.
fn listing(folder: Option<&str>) -> Option<Reply> {
    match folder? {
        "'root' in parents and trashed = false" => {
            Some(Reply::json(format!(r#"{{"files":[{},{},{}]}}"#, file("report-b", "report.txt", false), file("docs", "Docs", true), file("report-a", "report.txt", false))))
        }
        "'docs' in parents and trashed = false" => Some(Reply::json(format!(r#"{{"files":[{}]}}"#, file("notes", "notes.txt", false)))),
        _ => None,
    }
}

const NOT_FOUND: &str = r#"{"error":{"code":404,"message":"File not found."}}"#;
const REFUSED: &str = r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#;
const REVOKED: &str = r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#;

/// The tokens Google trades the browser's code for.
fn tokens() -> Reply {
    Reply::json(format!(r#"{{"access_token":"access-1","expires_in":3600,"refresh_token":"refresh-1","scope":"openid https://www.googleapis.com/auth/drive.readonly","id_token":"{ID_TOKEN}"}}"#))
}

/// Google with My Drive as `listing` has it.
fn google() -> FakeServer {
    FakeServer::start(|request| match request.path() {
        "/drive/v3/about" => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        "/drive/v3/files" => listing(request.query("q").as_deref()).unwrap_or_else(|| Reply::status(404, NOT_FOUND)),
        _ => Reply::status(404, NOT_FOUND),
    })
}

fn ann() -> DriveConnection {
    DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "id".into() }
}

/// Points sign-in at `endpoints` with a faked keyring, and returns the keyring.
fn fake_google(view: &Entity<Workspace>, cx: &mut VisualTestContext, endpoints: Endpoints, built_in: Option<Client>) -> Arc<FakeKeyring> {
    let keyring = Arc::new(FakeKeyring::default());
    let kept = keyring.clone();
    view.update(cx, |workspace, _| workspace.google_drives.config = OAuthConfig { endpoints, built_in, keyring: kept });
    keyring
}

/// `account` saved and signed in, its space not yet reported.
fn signed_in(view: &Entity<Workspace>, cx: &mut VisualTestContext, account: &DriveConnection) -> Arc<crate::api::Api> {
    view.update(cx, |workspace, _| {
        workspace.desktop_settings.google_drives.push(account.clone());
        let api = workspace.google_drives.test_sign_in(account);
        workspace.google_drives.set(&account.id, DriveState::Ready { api: api.clone(), drive: None });
        api
    })
}

fn built_in() -> Client {
    Client { id: BUILT_IN.into(), secret: "boxbox-secret".into() }
}

fn paths(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |workspace, _| workspace.pane().items.iter().map(|item| item.path.clone()).collect())
}

fn crumbs(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |workspace, _| workspace.breadcrumbs(workspace.active_pane).into_iter().map(|crumb| crumb.label).collect())
}

/// The account's entry on the Overview.
fn entry(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> overview::Storage {
    view.read_with(cx, |workspace, _| {
        workspace.storage().unwrap().into_iter().find(|entry| matches!(entry, overview::Storage::GoogleDrive { .. } | overview::Storage::GoogleAccount { .. }))
    })
    .expect("the account is on the Overview")
}

/// Settles until `done`, while a thread outside the app (the browser, the
/// sign-in) finishes.
fn wait_for(view: &Entity<Workspace>, cx: &mut VisualTestContext, what: &str, done: impl Fn(&Workspace) -> bool) {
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

/// Signs in with the built-in client through the dialog and Google's consent page.
fn sign_in_with_google(view: &Entity<Workspace>, cx: &mut VisualTestContext) {
    click(cx, "google-sign-in");
    settle(cx);
    let url = cx.opened_url().expect("Google's consent page opened in the browser");
    consent(&url).join().unwrap();
    wait_for(view, cx, "the sign-in", |workspace| workspace.settings_panel.dialog.is_none());
    settle(cx);
}

#[gpui::test]
fn my_drive_opens_and_lists_by_id_without_asking_the_server(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    // A paired BoxBox server that records every request it gets.
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = google();
    fake_google(&view, cx, endpoints(&google), None);
    let media = crate::api::DriveStats { name: "media".into(), label: None, device: None, fs_type: None, total_bytes: 100, free_bytes: 60, used_bytes: 40, used_pct: 40., read_only: false };
    view.update(cx, |workspace, _| {
        workspace.desktop_settings.connections.push(ServerConnection { id: "nas".into(), name: "nas".into(), url: boxbox.url.clone() });
        workspace.servers.set("nas", ServerState::Ready { api: boxbox.api(), drives: vec![media] });
    });
    let api = signed_in(&view, cx, &ann());
    let drive = api.drives().unwrap().remove(0);
    view.update(cx, |workspace, cx| {
        workspace.google_drives.set("drive-1", DriveState::Ready { api: api.clone(), drive: Some(drive) });
        workspace.navigate(String::new(), cx);
    });
    settle(cx);
    let info = entry(&view, cx).info();
    assert_eq!((info.name.to_string(), info.origin.map(|origin| origin.to_string())), (DIRECT_LABEL.to_string(), Some("ann@example.com".to_string())));
    assert!(info.read_only);

    // The sidebar row after the server's drive opens My Drive in this pane.
    click(cx, "sidebar-server-1");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.pane().path, "my-drive");
        assert_eq!(workspace.pane().api.identity(), ProviderId::GoogleDrive { connection: "drive-1".into() });
        assert_eq!(workspace.tabs.len(), 1);
    });
    assert_eq!(names(&view, cx), ["Docs", "report.txt", "report.txt"]);
    assert_eq!(paths(&view, cx), ["my-drive/docs", "my-drive/report-a", "my-drive/report-b"], "same names, two paths");
    assert_eq!(crumbs(&view, cx), ["My Drive"]);

    // Each of the two is selected on its own.
    cx.simulate_keystrokes("down down");
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().selected.iter().collect::<Vec<_>>(), ["my-drive/report-a"]));
    cx.simulate_keystrokes("down");
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().selected.iter().collect::<Vec<_>>(), ["my-drive/report-b"]));

    // A folder opens by ID, and the path bar and tab show its name.
    cx.simulate_keystrokes("home enter");
    settle(cx);
    assert_eq!(paths(&view, cx), ["my-drive/docs/notes"]);
    assert_eq!(crumbs(&view, cx), ["My Drive", "Docs"]);
    let back = view.read_with(cx, |workspace, _| workspace.pane().history().0.remove(0));
    assert_eq!(view.read_with(cx, |workspace, _| workspace.place_label(PaneTarget(workspace.pane().id), &back)), "My Drive");

    // Read-only: nothing is created, and a file opens in Google Drive.
    cx.simulate_keystrokes("ctrl-shift-n");
    view.read_with(cx, |workspace, _| assert!(workspace.operation_dialog.is_none()));
    assert!(notices(&view, cx).contains(&"This location is read-only or unavailable".to_string()));
    cx.simulate_keystrokes("down enter");
    settle(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://drive.google.com/file/d/notes/view"));
    cx.simulate_keystrokes("ctrl-c");
    assert!(notices(&view, cx).contains(&"Items here can be opened, but not copied".to_string()));

    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
    assert!(google.lines().iter().all(|line| line.starts_with("GET /drive/v3/")), "{:?}", google.lines());
}

#[gpui::test]
fn a_completed_drive_folder_opens_from_the_path_bar(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = google();
    fake_google(&view, cx, endpoints(&google), None);
    let api = signed_in(&view, cx, &ann());
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api, "my-drive/docs".into(), cx));
    settle(cx);
    let field = |view: &Entity<Workspace>, cx: &mut VisualTestContext| view.read_with(cx, |workspace, cx| workspace.location_field.read(cx).text().to_string());

    // Tab completes My Drive with a separator after it, and Enter opens it.
    cx.simulate_keystrokes("ctrl-l");
    cx.simulate_input("my-d");
    cx.simulate_keystrokes("tab");
    settle(cx);
    assert_eq!(field(&view, cx), "my-drive/");
    cx.simulate_keystrokes("enter");
    settle(cx);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().path, MY_DRIVE));
    assert_eq!(names(&view, cx), ["Docs", "report.txt", "report.txt"]);

    // Its one folder completes by ID, and opens the same way.
    cx.simulate_keystrokes("ctrl-l");
    cx.simulate_input("my-drive/");
    cx.simulate_keystrokes("tab");
    settle(cx);
    assert_eq!(field(&view, cx), "my-drive/docs/");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(paths(&view, cx), ["my-drive/docs/notes"]);
    assert_eq!(crumbs(&view, cx), ["My Drive", "Docs"]);

    // An empty segment inside a path is still refused.
    cx.simulate_keystrokes("ctrl-l");
    cx.simulate_input("my-drive//docs");
    cx.simulate_keystrokes("enter");
    settle(cx);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().path, "my-drive/docs"));
}

#[gpui::test]
fn refresh_shows_a_folder_renamed_in_google_drive(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let renamed = Arc::new(AtomicBool::new(false));
    let name = renamed.clone();
    let google = FakeServer::start(move |request| {
        let docs = if name.load(Ordering::SeqCst) { "Papers" } else { "Docs" };
        match (request.path(), request.query("q").as_deref()) {
            ("/drive/v3/files", Some("'root' in parents and trashed = false")) => Reply::json(format!(r#"{{"files":[{}]}}"#, file("docs", docs, true))),
            ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => Reply::json(format!(r#"{{"files":[{}]}}"#, file("notes", "notes.txt", false))),
            ("/drive/v3/files/docs", _) => Reply::json(file("docs", docs, true)),
            _ => Reply::status(404, NOT_FOUND),
        }
    });
    fake_google(&view, cx, endpoints(&google), None);
    let api = signed_in(&view, cx, &ann());
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api, MY_DRIVE.into(), cx));
    settle(cx);
    cx.simulate_keystrokes("down enter");
    settle(cx);
    let title = |view: &Entity<Workspace>, cx: &mut VisualTestContext| view.read_with(cx, |workspace, _| workspace.tab_title(workspace.active_pane));
    assert_eq!((crumbs(&view, cx), title(&view, cx)), (vec!["My Drive".to_string(), "Docs".to_string()], "Docs".to_string()));

    // Renamed in Google Drive, then Refresh inside it.
    renamed.store(true, Ordering::SeqCst);
    click(cx, "toolbar-refresh");
    settle(cx);
    assert_eq!((crumbs(&view, cx), title(&view, cx)), (vec!["My Drive".to_string(), "Papers".to_string()], "Papers".to_string()));
    assert_eq!(names(&view, cx), ["notes.txt"]);
    let lookups = google.lines().iter().filter(|line| line.starts_with("GET /drive/v3/files/docs?")).count();
    assert_eq!(lookups, 1, "only Refresh looked the folder up: {:?}", google.lines());
}

/// Opens the Overview entry `pick` finds, as a click on it does, without
/// letting what it starts run yet.
fn open_entry(view: &Entity<Workspace>, cx: &mut VisualTestContext, pick: impl Fn(&overview::Storage) -> bool) {
    let entry = view.read_with(cx, |workspace, _| workspace.storage().unwrap().into_iter().find(|entry| pick(entry))).expect("on the Overview");
    cx.update(|window, app| view.update(app, |workspace, cx| workspace.open_storage(entry, window, cx)));
}

#[gpui::test]
fn the_latest_location_clicked_opens_when_an_earlier_one_answers_first(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|request| match request.path() {
        "/token" if request.form("grant_type").as_deref() == Some("refresh_token") => Reply::json(r#"{"access_token":"access-1","expires_in":3600}"#),
        "/drive/v3/about" => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        "/drive/v3/files" => listing(request.query("q").as_deref()).unwrap_or_else(|| Reply::status(404, NOT_FOUND)),
        _ => Reply::status(404, NOT_FOUND),
    });
    let keyring = fake_google(&view, cx, endpoints(&google), None);
    keyring.items.lock().unwrap().insert("drive-1".into(), r#"{"refresh_token":"refresh","client_secret":"secret"}"#.into());
    let slow = ServerConnection { id: "slow".into(), name: "slow".into(), url: "http://127.0.0.1:9".into() };
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.connections.push(slow.clone());
        workspace.servers.set("slow", ServerState::Connecting { since: Instant::now() });
        workspace.desktop_settings.google_drives.push(ann());
        workspace.navigate(String::new(), cx);
    });
    settle(cx);

    // The server is clicked while it connects, then Ann's account.
    open_entry(&view, cx, |entry| matches!(entry, overview::Storage::Server { server, .. } if server.id == "slow"));
    open_entry(&view, cx, |entry| matches!(entry, overview::Storage::GoogleAccount { .. }));
    // The server answers first, and leaves the pane to the account.
    let media = crate::api::DriveStats { name: "media".into(), label: None, device: None, fs_type: None, total_bytes: 100, free_bytes: 60, used_bytes: 40, used_pct: 40., read_only: false };
    let server = Arc::new(crate::api::Api::new(&slow.url, None));
    view.update(cx, |workspace, cx| workspace.server_answered(slow.clone(), server, vec![media], cx));
    view.read_with(cx, |workspace, _| assert!(workspace.pane().is_at_root(), "the earlier click did not open"));
    wait_for(&view, cx, "Google to answer", |workspace| !workspace.pane().is_at_root());
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.pane().path, MY_DRIVE);
        assert_eq!(workspace.pane().api.identity(), ProviderId::GoogleDrive { connection: "drive-1".into() });
    });
    assert_eq!(names(&view, cx), ["Docs", "report.txt", "report.txt"]);

    // Leaves the settings file, which every test shares, as it was.
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.connections.clear();
        workspace.disconnect_google_drive("drive-1", cx);
    });
    settle(cx);
}

#[gpui::test]
fn a_cancelled_sign_in_stops_waiting_and_local_browsing_goes_on(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    fake_google(&view, cx, endpoints(&google), Some(built_in()));
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    assert!(cx.debug_bounds("google-advanced").is_some(), "Advanced is offered, folded");
    assert!(cx.debug_bounds("settings-google-client-id").is_none());
    click(cx, "google-sign-in");
    settle(cx);
    let url = cx.opened_url().expect("Google's consent page opened in the browser");
    assert!(url.starts_with(&format!("{}/auth?", google.url)) && url.contains(&format!("client_id={BUILT_IN}")), "{url}");
    assert!(cx.debug_bounds("google-waiting").is_some());
    let redirect = url::Url::parse(&url).unwrap().query_pairs().find(|(key, _)| key == "redirect_uri").unwrap().1.into_owned();
    let address = redirect.trim_start_matches("http://").to_string();

    click(cx, "settings-dialog-cancel");
    settle(cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::net::TcpStream::connect(&address).is_ok() {
        assert!(Instant::now() < deadline, "the listener closed");
        std::thread::sleep(Duration::from_millis(20));
    }
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(workspace.settings_panel.dialog.is_none());
        assert!(workspace.settings_panel.error.is_none(), "a cancel is not an error");
        assert!(workspace.desktop_settings.google_drives.is_empty());
    });
    assert!(google.lines().is_empty(), "nothing reached Google: {:?}", google.lines());

    click(cx, "close-settings");
    view.update(cx, |workspace, cx| workspace.navigate("home".into(), cx));
    settle(cx);
    assert_eq!(names(&view, cx), ["a.txt"]);
}

#[gpui::test]
fn without_a_built_in_client_only_advanced_signs_in(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    fake_google(&view, cx, endpoints(&google), None);
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    assert!(cx.debug_bounds("google-sign-in").is_none(), "no Sign in with Google without BoxBox's client");
    click(cx, "google-advanced");
    settle(cx);
    click(cx, "google-own-sign-in");
    assert_eq!(view.read_with(cx, |workspace, _| workspace.settings_panel.error.clone()).as_deref(), Some("Enter the client ID and the client secret."));
    view.update(cx, |workspace, cx| {
        for (field, text) in [(SettingsField::ClientId, "own-id"), (SettingsField::ClientSecret, "own-secret")] {
            workspace.settings_field(field).clone().update(cx, |field, cx| field.set_text(text, 0..0, cx));
        }
    });
    click(cx, "google-own-sign-in");
    settle(cx);
    let url = cx.opened_url().expect("signing in with the user's own client");
    assert!(url.contains("client_id=own-id"), "{url}");
    click(cx, "settings-dialog-cancel");
    settle(cx);
}

/// Signs in through the dialog while Google trades the code and lists My
/// Drive but fails to report its space; `earlier` is the same account,
/// signed in before with another client and since refused.
fn a_sign_in_without_the_space_is_kept(cx: &mut TestAppContext, earlier: Option<DriveConnection>) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|request| match request.path() {
        "/token" if request.form("code").as_deref() == Some("the-code") => tokens(),
        "/drive/v3/about" => Reply::status(500, r#"{"error":{"code":500,"message":"Backend Error"}}"#),
        "/drive/v3/files" if request.header("authorization") == Some("Bearer access-1") => listing(request.query("q").as_deref()).unwrap_or_else(|| Reply::status(404, NOT_FOUND)),
        _ => Reply::status(401, REFUSED),
    });
    let keyring = fake_google(&view, cx, endpoints(&google), Some(built_in()));
    if let Some(earlier) = &earlier {
        view.update(cx, |workspace, _| {
            workspace.desktop_settings.google_drives.push(earlier.clone());
            workspace.google_drives.set(&earlier.id, DriveState::SignedOut(SIGN_IN_AGAIN.into()));
        });
    }
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    sign_in_with_google(&view, cx);

    let saved = view.read_with(cx, |workspace, _| workspace.desktop_settings.google_drives.clone());
    let [account] = saved.as_slice() else { panic!("one account: {saved:?}") };
    if let Some(earlier) = &earlier {
        assert_eq!(account.id, earlier.id, "the same account keeps its connection");
    }
    assert_eq!((account.account_email.as_str(), account.client_id.as_str()), ("ann@example.com", BUILT_IN), "saved with the client its secret is for");
    assert_eq!(*keyring.log.lock().unwrap(), [format!("store {}", account.id)]);
    assert_eq!(keyring.kept(&account.id), Some(("refresh-1".into(), "boxbox-secret".into())));
    assert!(google.lines().iter().any(|line| line.starts_with("GET /drive/v3/about")), "the space was asked for: {:?}", google.lines());
    // My Drive opened; the account is connected, with no space to show.
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.pane().path, MY_DRIVE);
        assert!(matches!(workspace.google_drives.state(&account.id), Some(DriveState::Ready { drive: None, .. })));
        assert!(workspace.settings_panel.error.is_none(), "{:?}", workspace.settings_panel.error);
    });
    assert_eq!(names(&view, cx), ["Docs", "report.txt", "report.txt"]);
    match entry(&view, cx).info().state {
        crate::components::DriveState::Status { status, .. } => assert_eq!(status.as_ref(), "Connected"),
        _ => panic!("no space is drawn"),
    }

    // Leaves the settings file, which every test shares, as it was.
    view.update(cx, |workspace, cx| workspace.disconnect_google_drive(&account.id, cx));
    settle(cx);
}

#[gpui::test]
fn a_new_account_is_kept_when_google_cannot_report_its_space(cx: &mut TestAppContext) {
    a_sign_in_without_the_space_is_kept(cx, None);
}

#[gpui::test]
fn an_account_signed_in_again_is_kept_when_google_cannot_report_its_space(cx: &mut TestAppContext) {
    a_sign_in_without_the_space_is_kept(cx, Some(DriveConnection { client_id: "own-client".into(), ..ann() }));
}

#[gpui::test]
fn a_refresh_google_refuses_signs_the_account_out_until_it_signs_in_again(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    // My Drive listed with the first token; Google revokes it before Docs
    // opens, and refuses to renew it. A new sign-in gives access-1.
    let google = FakeServer::start(|request| {
        let bearer = request.header("authorization");
        let folder = request.query("q");
        match request.path() {
            "/token" if request.form("code").as_deref() == Some("the-code") => tokens(),
            "/token" => Reply::status(400, REVOKED),
            "/drive/v3/about" if matches!(bearer, Some("Bearer token" | "Bearer access-1")) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
            "/drive/v3/files" if bearer == Some("Bearer access-1") || (bearer == Some("Bearer token") && folder.as_deref() == Some("'root' in parents and trashed = false")) => {
                listing(folder.as_deref()).unwrap_or_else(|| Reply::status(404, NOT_FOUND))
            }
            _ => Reply::status(401, REFUSED),
        }
    });
    let keyring = fake_google(&view, cx, endpoints(&google), Some(built_in()));
    let api = signed_in(&view, cx, &ann());
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api.clone(), MY_DRIVE.into(), cx));
    settle(cx);
    assert_eq!(names(&view, cx), ["Docs", "report.txt", "report.txt"]);

    cx.simulate_keystrokes("down enter");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(matches!(&workspace.pane().listing, Listing::Failed(message) if message == SIGN_IN_AGAIN), "the folder says why");
        assert!(matches!(workspace.google_drives.state("drive-1"), Some(DriveState::SignedOut(reason)) if reason == SIGN_IN_AGAIN));
    });
    match entry(&view, cx) {
        overview::Storage::GoogleAccount { status, reason, .. } => assert_eq!((status, reason.as_deref()), ("Signed out", Some(SIGN_IN_AGAIN))),
        _ => panic!("the sidebar shows the account signed out"),
    }
    let asked = google.lines().len();
    assert_eq!(google.lines()[asked - 1], "POST /token", "one renewal was tried");
    // Nothing more goes to Google with the refused sign-in.
    assert!(api.list(MY_DRIVE).is_err());
    assert_eq!(google.lines().len(), asked);

    // Opening the account offers to sign in again, for the same connection.
    click(cx, "sidebar-server-0");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(workspace.settings_open);
        assert_eq!(workspace.settings_panel.error.as_deref(), Some(SIGN_IN_AGAIN));
    });
    assert!(cx.debug_bounds("google-sign-in").is_some(), "Sign in with Google is offered");
    sign_in_with_google(&view, cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.desktop_settings.google_drives.iter().map(|saved| saved.id.as_str()).collect::<Vec<_>>(), ["drive-1"]);
        assert!(matches!(workspace.google_drives.state("drive-1"), Some(DriveState::Ready { .. })));
        assert_eq!(workspace.pane().path, MY_DRIVE);
    });
    assert_eq!(*keyring.log.lock().unwrap(), ["store drive-1"]);
    // Places from before the refusal open again with the new sign-in.
    assert_eq!(api.list("my-drive/docs").unwrap().into_iter().map(|item| item.name).collect::<Vec<_>>(), ["notes.txt"]);

    view.update(cx, |workspace, cx| workspace.disconnect_google_drive("drive-1", cx));
    settle(cx);
}

#[gpui::test]
fn a_slow_connect_that_ends_after_a_new_sign_in_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    // The sign-in kept from before still works, with its own token and a fuller Drive.
    let google = FakeServer::start(|request| {
        let bearer = request.header("authorization");
        match request.path() {
            "/token" if request.form("code").as_deref() == Some("the-code") => tokens(),
            "/token" if request.form("refresh_token").as_deref() == Some("refresh-old") && request.form("client_id").as_deref() == Some("own-client") => {
                Reply::json(r#"{"access_token":"access-old","expires_in":3600}"#)
            }
            "/revoke" => Reply::json("{}"),
            "/drive/v3/about" if bearer == Some("Bearer access-old") => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"999"}}"#),
            "/drive/v3/about" if bearer == Some("Bearer access-1") => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
            "/drive/v3/files" if bearer == Some("Bearer access-1") => listing(request.query("q").as_deref()).unwrap_or_else(|| Reply::status(404, NOT_FOUND)),
            _ => Reply::status(401, REFUSED),
        }
    });
    let keyring = fake_google(&view, cx, endpoints(&google), Some(built_in()));
    // Saved with the person's own client, which the keyring is slow to hand over.
    keyring.items.lock().unwrap().insert("drive-1".into(), r#"{"refresh_token":"refresh-old","client_secret":"own-secret"}"#.into());
    let (stalled, unlocking) = mpsc::channel();
    *keyring.stall.lock().unwrap() = Some(("drive-1".into(), stalled));
    view.update(cx, |workspace, _| workspace.desktop_settings.google_drives.push(DriveConnection { client_id: "own-client".into(), ..ann() }));

    // Sign in with Google waits on the browser when the startup connect begins.
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    click(cx, "google-sign-in");
    settle(cx);
    let url = cx.opened_url().expect("Google's consent page opened in the browser");
    view.update(cx, |workspace, cx| workspace.connect_google_drives(cx));
    // The connect has read the keyring and waits on it when the browser answers.
    let unlock = unlocking.recv_timeout(Duration::from_secs(10)).expect("the connect reads the keyring");
    consent(&url).join().unwrap();
    wait_for(&view, cx, "the sign-in", |workspace| workspace.settings_panel.dialog.is_none());
    settle(cx);
    // Then the connect goes on, with the sign-in it read before, and answers.
    unlock.send(()).unwrap();
    let answered = |google: &FakeServer| google.with_requests(|requests| requests.iter().any(|request| request.path() == "/drive/v3/about" && request.header("authorization") == Some("Bearer access-old")));
    wait_for(&view, cx, "the connect to ask Google", |_| answered(&google));
    std::thread::sleep(Duration::from_millis(200));
    settle(cx);
    google.with_requests(|requests| {
        let grants: Vec<_> = requests.iter().filter(|request| request.path() == "/token").filter_map(|request| request.form("grant_type")).collect();
        assert_eq!(grants, ["authorization_code", "refresh_token"], "the connect asked Google after the new sign-in was kept");
        assert!(requests.iter().any(|request| request.path() == "/drive/v3/about" && request.header("authorization") == Some("Bearer access-old")), "and got its answer");
    });

    // The new sign-in's state, account and keyring entry stay.
    view.read_with(cx, |workspace, _| {
        let Some(DriveState::Ready { api, drive }) = workspace.google_drives.state("drive-1") else { panic!("still signed in") };
        assert!(Arc::ptr_eq(api, &workspace.pane().api), "the Api the sign-in opened My Drive with");
        assert_eq!(drive.as_ref().map(|drive| drive.used_bytes), Some(100), "the space the new sign-in reported");
        assert_eq!(workspace.desktop_settings.google_drives, [DriveConnection { client_id: BUILT_IN.into(), ..ann() }]);
    });
    assert_eq!(keyring.kept("drive-1"), Some(("refresh-1".into(), "boxbox-secret".into())));
    // Its session sends with the new sign-in.
    let api = view.read_with(cx, |workspace, _| workspace.pane().api.clone());
    assert_eq!(api.list("my-drive/docs").unwrap().into_iter().map(|item| item.name).collect::<Vec<_>>(), ["notes.txt"]);
    google.with_requests(|requests| {
        assert_eq!(requests.last().unwrap().header("authorization"), Some("Bearer access-1"));
        assert_eq!(requests.iter().filter(|request| request.header("authorization") == Some("Bearer access-old")).count(), 1, "only the connect's own question");
    });

    view.update(cx, |workspace, cx| workspace.disconnect_google_drive("drive-1", cx));
    settle(cx);
}

#[gpui::test]
fn a_sign_in_cancelled_while_google_trades_the_code_does_not_bring_a_disconnected_account_back(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    // Google's token endpoint answers only when the test lets it.
    let (arrived, trading) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (arrived, released) = (std::sync::Mutex::new(arrived), std::sync::Mutex::new(released));
    let oauth = FakeServer::start(move |request| match request.path() {
        "/token" => {
            arrived.lock().unwrap().send(()).unwrap();
            released.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
            tokens()
        }
        _ => Reply::status(404, NOT_FOUND),
    });
    let google = FakeServer::start(|request| match request.path() {
        "/revoke" => Reply::json("{}"),
        _ => Reply::status(401, REFUSED),
    });
    let endpoints = Endpoints { revoke: format!("{}/revoke", google.url), drive: format!("{}/drive/v3", google.url), ..endpoints(&oauth) };
    let keyring = fake_google(&view, cx, endpoints, Some(built_in()));
    keyring.items.lock().unwrap().insert("drive-1".into(), r#"{"refresh_token":"refresh","client_secret":"boxbox-secret"}"#.into());
    signed_in(&view, cx, &ann());

    // Ann signs in again; the browser is done and Google is trading the code.
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    click(cx, "google-sign-in");
    settle(cx);
    let browser = consent(&cx.opened_url().expect("Google's consent page opened in the browser"));
    trading.recv_timeout(Duration::from_secs(10)).expect("Google is trading the code");
    browser.join().unwrap();
    // The person cancels, then disconnects Ann; then Google answers.
    click(cx, "settings-dialog-cancel");
    settle(cx);
    view.update(cx, |workspace, cx| workspace.disconnect_google_drive("drive-1", cx));
    settle(cx);
    release.send(()).unwrap();
    let revoked = |google: &FakeServer| google.with_requests(|requests| requests.iter().filter_map(|request| request.form("token")).collect::<Vec<_>>());
    wait_for(&view, cx, "the new sign-in to be revoked", |_| revoked(&google).len() == 2);
    settle(cx);

    view.read_with(cx, |workspace, _| {
        assert!(workspace.desktop_settings.google_drives.is_empty(), "Ann came back: {:?}", workspace.desktop_settings.google_drives);
        assert!(workspace.google_drives.state("drive-1").is_none());
        assert!(workspace.settings_panel.error.is_none(), "{:?}", workspace.settings_panel.error);
    });
    assert_eq!(*keyring.log.lock().unwrap(), ["delete drive-1"], "only Disconnect touched the keyring");
    assert!(keyring.items.lock().unwrap().is_empty());
    assert_eq!(revoked(&google), ["refresh", "refresh-1"], "Disconnect's sign-in, then the new one");
    assert!(google.lines().iter().all(|line| line.starts_with("POST /revoke")), "nothing reached Google Drive: {:?}", google.lines());
}

/// Waits, while the window runs, for the faked keyring's next store.
fn next_store(cx: &mut VisualTestContext, stores: &mpsc::Receiver<HeldStore>) -> HeldStore {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(cx);
        if let Ok(store) = stores.try_recv() {
            return store;
        }
        assert!(Instant::now() < deadline, "waited for the keyring");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui::test]
fn signing_in_again_while_the_keyring_takes_the_first_sign_in_saves_the_account_once(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    // Each trade of the browser's code gives new tokens: the first, then the second.
    let trades = AtomicUsize::new(0);
    let google = FakeServer::start(move |request| match request.path() {
        "/token" if request.form("code").as_deref() == Some("the-code") => {
            let trade = trades.fetch_add(1, Ordering::SeqCst) + 1;
            Reply::json(format!(
                r#"{{"access_token":"access-{trade}","expires_in":3600,"refresh_token":"refresh-{trade}","scope":"openid https://www.googleapis.com/auth/drive.readonly","id_token":"{ID_TOKEN}"}}"#
            ))
        }
        "/revoke" => Reply::json("{}"),
        "/drive/v3/about" => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        "/drive/v3/files" => listing(request.query("q").as_deref()).unwrap_or_else(|| Reply::status(404, NOT_FOUND)),
        _ => Reply::status(404, NOT_FOUND),
    });
    let keyring = fake_google(&view, cx, endpoints(&google), Some(built_in()));
    let (stores, storing) = mpsc::channel();
    *keyring.held.lock().unwrap() = Some(stores);

    // Ann signs in, and the keyring is slow to take it.
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    click(cx, "google-sign-in");
    settle(cx);
    consent(&cx.opened_url().expect("Google's consent page opened in the browser")).join().unwrap();
    let (first, keep_first) = next_store(cx, &storing);

    // The person cancels, and signs in as Ann again before the keyring is done.
    click(cx, "settings-dialog-cancel");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    click(cx, "google-sign-in");
    settle(cx);
    consent(&cx.opened_url().expect("Google's consent page opened again")).join().unwrap();
    wait_for(&view, cx, "the second sign-in to be granted", |workspace| workspace.google_drives.keeping() == 2);
    std::thread::sleep(Duration::from_millis(100));
    settle(cx);
    assert!(storing.try_recv().is_err(), "the second waits until the keyring has the first");
    view.read_with(cx, |workspace, _| assert!(workspace.desktop_settings.google_drives.is_empty()));

    // The first is kept and waits in the sidebar; then the second goes in, under the same connection.
    keep_first.send(()).unwrap();
    let (second, keep_second) = next_store(cx, &storing);
    assert_eq!(second, first, "one connection for one account");
    let first_api = view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.desktop_settings.google_drives.len(), 1);
        match workspace.google_drives.state(&first) {
            Some(DriveState::Ready { api, .. }) => api.clone(),
            _ => panic!("the first sign-in is kept"),
        }
    });
    keep_second.send(()).unwrap();
    wait_for(&view, cx, "the second sign-in", |workspace| workspace.settings_panel.dialog.is_none());
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.desktop_settings.google_drives, [DriveConnection { id: first.clone(), account_email: "ann@example.com".into(), client_id: BUILT_IN.into() }]);
        assert_eq!(workspace.pane().path, MY_DRIVE, "the sign-in the dialog showed opens My Drive");
    });
    assert_eq!(*keyring.log.lock().unwrap(), [format!("store {first}"), format!("store {first}")]);
    assert_eq!(keyring.kept(&first), Some(("refresh-2".into(), "boxbox-secret".into())), "the keyring ends with the newest");
    // The first sign-in's `Api` sends with the second: the account has one session.
    first_api.list(MY_DRIVE).unwrap();
    google.with_requests(|requests| assert_eq!(requests.last().unwrap().header("authorization"), Some("Bearer access-2")));

    // Disconnect ends it for every `Api` made for Ann.
    let api = view.read_with(cx, |workspace, _| workspace.pane().api.clone());
    view.update(cx, |workspace, cx| workspace.disconnect_google_drive(&first, cx));
    settle(cx);
    view.read_with(cx, |workspace, _| assert!(workspace.desktop_settings.google_drives.is_empty() && workspace.google_drives.state(&first).is_none()));
    let asked = google.lines().len();
    assert!(first_api.list(MY_DRIVE).is_err() && api.list(MY_DRIVE).is_err());
    assert_eq!(google.lines().len(), asked, "nothing reached Google after Disconnect: {:?}", &google.lines()[asked..]);
    assert!(keyring.items.lock().unwrap().is_empty());
}

#[gpui::test]
fn cancelling_a_second_sign_in_while_it_waits_its_turn_keeps_the_first_and_revokes_the_second(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let trades = AtomicUsize::new(0);
    let google = FakeServer::start(move |request| match request.path() {
        "/token" if request.form("code").as_deref() == Some("the-code") => {
            let trade = trades.fetch_add(1, Ordering::SeqCst) + 1;
            Reply::json(format!(
                r#"{{"access_token":"access-{trade}","expires_in":3600,"refresh_token":"refresh-{trade}","scope":"openid https://www.googleapis.com/auth/drive.readonly","id_token":"{ID_TOKEN}"}}"#
            ))
        }
        "/revoke" => Reply::json("{}"),
        "/drive/v3/about" => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        "/drive/v3/files" => listing(request.query("q").as_deref()).unwrap_or_else(|| Reply::status(404, NOT_FOUND)),
        _ => Reply::status(404, NOT_FOUND),
    });
    let keyring = fake_google(&view, cx, endpoints(&google), Some(built_in()));
    let (stores, storing) = mpsc::channel();
    *keyring.held.lock().unwrap() = Some(stores);

    // Ann signs in, and the keyring holds the first store.
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    click(cx, "google-sign-in");
    settle(cx);
    consent(&cx.opened_url().expect("Google's consent page opened in the browser")).join().unwrap();
    let (first, keep_first) = next_store(cx, &storing);

    // The person cancels the first dialog, signs in again, then cancels the second while it waits its turn.
    click(cx, "settings-dialog-cancel");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    click(cx, "google-sign-in");
    settle(cx);
    consent(&cx.opened_url().expect("Google's consent page opened again")).join().unwrap();
    wait_for(&view, cx, "the second sign-in to wait its turn", |workspace| workspace.google_drives.keeping() == 2);
    click(cx, "settings-dialog-cancel");
    settle(cx);

    // Once the first finishes, the cancelled second is revoked and never stored.
    keep_first.send(()).unwrap();
    wait_for(&view, cx, "both sign-ins to finish", |workspace| workspace.google_drives.keeping() == 0);
    settle(cx);
    assert_eq!(*keyring.log.lock().unwrap(), [format!("store {first}")], "the cancelled second never touched the keyring");
    assert_eq!(keyring.kept(&first), Some(("refresh-1".into(), "boxbox-secret".into())));
    let revoked = google.with_requests(|requests| requests.iter().filter(|request| request.path() == "/revoke").filter_map(|request| request.form("token")).collect::<Vec<_>>());
    assert_eq!(revoked, ["refresh-2"]);
    let api = view.read_with(cx, |workspace, _| match workspace.google_drives.state(&first) {
        Some(DriveState::Ready { api, .. }) => api.clone(),
        _ => panic!("the first sign-in stays ready"),
    });
    api.list(MY_DRIVE).unwrap();
    google.with_requests(|requests| assert_eq!(requests.last().unwrap().header("authorization"), Some("Bearer access-1")));

    // Leaves the settings file, which every test shares, as it was.
    view.update(cx, |workspace, cx| workspace.disconnect_google_drive(&first, cx));
    settle(cx);
}

#[gpui::test]
fn disconnecting_stops_the_account_everywhere_even_when_google_cannot_revoke(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let drive = google();
    let oauth = FakeServer::start(|_| Reply::status(503, r#"{"error":"temporarily_unavailable"}"#));
    let endpoints = Endpoints { drive: format!("{}/drive/v3", drive.url), ..endpoints(&oauth) };
    let keyring = fake_google(&view, cx, endpoints, None);
    let api = signed_in(&view, cx, &ann());
    // Docs and My Drive in the first tab's history, which then goes to the Overview.
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api.clone(), MY_DRIVE.into(), cx));
    settle(cx);
    cx.simulate_keystrokes("down enter");
    settle(cx);
    assert_eq!(paths(&view, cx), ["my-drive/docs/notes"]);
    view.update(cx, |workspace, cx| workspace.navigate(String::new(), cx));
    settle(cx);
    // A second tab on My Drive, with Quick Look open on a file.
    view.update(cx, |workspace, cx| workspace.open_tab_with(api.clone(), MY_DRIVE.into(), cx));
    settle(cx);
    cx.simulate_keystrokes("down down space");
    settle(cx);
    assert!(view.read_with(cx, |workspace, _| workspace.quick_look.is_some()), "Quick Look is open");
    let asked = drive.lines().len();

    view.update(cx, |workspace, cx| workspace.disconnect_google_drive("drive-1", cx));
    settle(cx);
    let first = view.read_with(cx, |workspace, _| {
        assert!(workspace.quick_look.is_none(), "Quick Look closed");
        assert!(workspace.desktop_settings.google_drives.is_empty() && workspace.google_drives.state("drive-1").is_none());
        assert_eq!(workspace.pane().path, "", "the tab on My Drive is on the Overview");
        for pane in &workspace.tabs {
            let (back, forward) = pane.history();
            let on_drive: Vec<_> = back.iter().chain(&forward).filter(|place| matches!(place.api.identity(), ProviderId::GoogleDrive { .. })).map(|place| place.path.clone()).collect();
            assert!(on_drive.is_empty(), "tab {} still goes back to {on_drive:?}", pane.id);
        }
        PaneTarget(workspace.tabs[0].id)
    });
    // Google could not be reached to revoke it, and the keyring dropped it all the same.
    oauth.with_requests(|requests| {
        assert_eq!(requests.iter().map(|request| request.path()).collect::<Vec<_>>(), ["/revoke"]);
        assert_eq!(requests[0].form("token").as_deref(), Some("refresh"), "the sign-in held in memory");
    });
    assert_eq!(*keyring.log.lock().unwrap(), ["delete drive-1"]);

    // Back in the first tab passes My Drive by.
    view.update(cx, |workspace, cx| {
        workspace.activate_tab(0, cx);
        workspace.travel(first, true, 1, cx);
    });
    settle(cx);
    view.read_with(cx, |workspace, _| assert_eq!((workspace.pane().path.as_str(), workspace.pane().api.identity()), ("home", ProviderId::Local)));
    assert_eq!(names(&view, cx), ["a.txt"]);
    // An `Api` still held refuses without a request.
    assert!(api.list(MY_DRIVE).is_err());
    assert_eq!(drive.lines().len(), asked, "nothing reached Google Drive after Disconnect: {:?}", &drive.lines()[asked..]);
}

#[gpui::test]
fn refresh_on_the_overview_asks_google_for_the_space_again(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = asked.clone();
    // My Drive fills up between two refreshes; then Google stops accepting the sign-in.
    let google = FakeServer::start(move |request| match request.path() {
        "/drive/v3/about" => match counter.fetch_add(1, Ordering::SeqCst) {
            0 => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"400"}}"#),
            1 => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"500"}}"#),
            _ => Reply::status(401, REFUSED),
        },
        "/token" => Reply::status(400, REVOKED),
        _ => Reply::status(404, NOT_FOUND),
    });
    fake_google(&view, cx, endpoints(&google), None);
    signed_in(&view, cx, &ann());
    view.update(cx, |workspace, cx| workspace.navigate(String::new(), cx));
    settle(cx);
    let used = |view: &Entity<Workspace>, cx: &mut VisualTestContext| match entry(view, cx) {
        overview::Storage::GoogleDrive { drive, .. } => drive.map(|drive| drive.used_bytes),
        _ => panic!("the account is connected"),
    };
    assert_eq!(used(&view, cx), None);

    click(cx, "toolbar-refresh");
    view.read_with(cx, |workspace, _| assert!(workspace.refresh_turn(workspace.active_pane).is_some(), "the Refresh icon turns"));
    settle(cx);
    assert_eq!(used(&view, cx), Some(400));
    // One request at a time, so an older answer cannot land after a newer one.
    view.update(cx, |workspace, cx| {
        workspace.refresh_google_drives(cx);
        assert!(workspace.google_drives.busy(), "Google is asked for the space");
        workspace.refresh_google_drives(cx);
    });
    settle(cx);
    view.read_with(cx, |workspace, _| assert!(!workspace.google_drives.busy()));
    assert_eq!((asked.load(Ordering::SeqCst), used(&view, cx)), (2, Some(500)));

    // Refused, and not renewed: the account is signed out.
    click(cx, "toolbar-refresh");
    settle(cx);
    view.read_with(cx, |workspace, _| assert!(matches!(workspace.google_drives.state("drive-1"), Some(DriveState::SignedOut(reason)) if reason == SIGN_IN_AGAIN)));
    assert!(matches!(entry(&view, cx), overview::Storage::GoogleAccount { status: "Signed out", .. }));
    assert_eq!(google.lines()[2..].iter().map(|line| line.split('?').next().unwrap()).collect::<Vec<_>>(), ["GET /drive/v3/about", "POST /token"]);
}

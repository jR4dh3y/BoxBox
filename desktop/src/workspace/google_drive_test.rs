//! Google Drive through the rendered window: My Drive opens from the sidebar
//! and lists by ID while a paired BoxBox server hears nothing of it, and a
//! sign-in waiting on the browser can be cancelled.

use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::features_test::{names, notices, open, settle};
use super::google_drive::{self, DriveState, OAuthConfig, DIRECT_LABEL};
use super::parity_test::click;
use super::servers::ServerState;
use super::{overview, PaneTarget, Workspace};
use crate::api::ProviderId;
use crate::google::fake::{FakeServer, Reply};
use crate::google::{Client, Endpoints};
use crate::settings_state::{DriveConnection, SavedConnection, ServerConnection};
use crate::transfer::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};
use crate::ui::SettingsField;

fn file(id: &str, name: &str, folder: bool) -> String {
    let mime = if folder { "application/vnd.google-apps.folder" } else { "text/plain" };
    format!(r#"{{"id":"{id}","name":"{name}","mimeType":"{mime}","size":"5","modifiedTime":"2026-01-02T03:04:05Z","webViewLink":"https://drive.google.com/file/d/{id}/view"}}"#)
}

/// Google with My Drive holding Docs and two report.txt files, and Docs holding notes.txt.
fn google() -> FakeServer {
    FakeServer::start(|request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/about", _) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => {
            Reply::json(format!(r#"{{"files":[{},{},{}]}}"#, file("report-b", "report.txt", false), file("docs", "Docs", true), file("report-a", "report.txt", false)))
        }
        ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => Reply::json(format!(r#"{{"files":[{}]}}"#, file("notes", "notes.txt", false))),
        _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
    })
}

fn endpoints(google: &FakeServer) -> Endpoints {
    Endpoints { authorize: format!("{}/auth", google.url), token: format!("{}/token", google.url), revoke: format!("{}/revoke", google.url), drive: format!("{}/drive/v3", google.url) }
}

fn paths(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |workspace, _| workspace.pane().items.iter().map(|item| item.path.clone()).collect())
}

fn crumbs(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |workspace, _| workspace.breadcrumbs(workspace.active_pane).into_iter().map(|crumb| crumb.label).collect())
}

#[gpui::test]
fn my_drive_opens_and_lists_by_id_without_asking_the_server(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    // A paired BoxBox server that records every request it gets.
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = google();
    let account = DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "id".into() };
    let api = Arc::new(google_drive::drive_api(&account, google_drive::test_session(endpoints(&google))));
    let drive = api.drives().unwrap().remove(0);
    let media = crate::api::DriveStats { name: "media".into(), label: None, device: None, fs_type: None, total_bytes: 100, free_bytes: 60, used_bytes: 40, used_pct: 40., read_only: false };
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.connections.push(SavedConnection::Server(ServerConnection { id: "nas".into(), name: "nas".into(), url: boxbox.url.clone() }));
        workspace.servers.set("nas", ServerState::Ready { api: boxbox.api(), drives: vec![media] });
        workspace.desktop_settings.connections.push(SavedConnection::GoogleDrive(account.clone()));
        workspace.google_drives.set("drive-1", DriveState::Ready { api: api.clone(), drive });
        workspace.navigate(String::new(), cx);
    });
    settle(cx);
    let entry = view.read_with(cx, |workspace, _| workspace.storage().unwrap().into_iter().find(|entry| matches!(entry, overview::Storage::GoogleDrive { .. }))).expect("on the Overview");
    let info = entry.info();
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
fn a_cancelled_sign_in_stops_waiting_and_local_browsing_goes_on(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let google = FakeServer::start(|_| Reply::status(500, "{}"));
    let built_in = Client { id: "boxbox.apps.googleusercontent.com".into(), secret: "secret".into() };
    view.update(cx, |workspace, _| workspace.google_drives.config = OAuthConfig { endpoints: endpoints(&google), built_in: Some(built_in) });
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    assert!(cx.debug_bounds("google-advanced").is_some(), "Advanced is offered, folded");
    assert!(cx.debug_bounds("settings-google-client-id").is_none());
    click(cx, "google-sign-in");
    settle(cx);
    let url = cx.opened_url().expect("Google's consent page opened in the browser");
    assert!(url.starts_with(&format!("{}/auth?", google.url)) && url.contains("client_id=boxbox.apps.googleusercontent.com"), "{url}");
    assert!(cx.debug_bounds("google-waiting").is_some());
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
        assert_eq!(workspace.desktop_settings.google_drives().count(), 0);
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
    view.update(cx, |workspace, _| workspace.google_drives.config = OAuthConfig { endpoints: endpoints(&google), built_in: None });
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

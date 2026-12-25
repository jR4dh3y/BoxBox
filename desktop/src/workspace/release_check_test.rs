//! The v0.6 release check as one journey through the rendered window. The
//! home server is paired but unreachable. Google Drive opens from the
//! sidebar, a folder with two same-named files is browsed, a search finds
//! both, and the second, picked by its hint, is downloaded with its own
//! bytes. A second paired server records every request and hears none of
//! it. A Google sign-in is then cancelled, and the Overview and local
//! folders still open.

use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::drive_search_test::search_for;
use super::features_test::{names, open, settle, wait_for_transfers};
use super::google_drive::tests::FakeKeyring;
use super::google_drive_files_test::{connect, landed, select};
use super::overview::Storage;
use super::parity_test::click;
use super::servers::ServerState;
use super::Workspace;
use crate::api::drive::files_test::{entry, listing};
use crate::google::fake::{FakeServer, Reply};
use crate::google::Client;
use crate::settings_state::ServerConnection;
use crate::transfer::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};

const FOLDER: &str = "application/vnd.google-apps.folder";

/// My Drive (`0Aroot`) holds Docs, which holds two report.txt files alike
/// in time, size and owner, with different bytes.
fn google() -> FakeServer {
    let report = |id: &str| entry(id, "report.txt", "text/plain", r#","size":"7","parents":["docs"]"#);
    let docs = || entry("docs", "Docs", FOLDER, r#","parents":["0Aroot"]"#);
    FakeServer::start(move |request| {
        let media = request.query("alt").as_deref() == Some("media");
        match (request.path(), request.query("q").as_deref()) {
            ("/drive/v3/about", _) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
            ("/drive/v3/files/root", _) => Reply::json(entry("0Aroot", "My Drive", FOLDER, "")),
            ("/drive/v3/files/docs", _) => Reply::json(docs()),
            ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&[docs()]),
            ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => listing(&[report("report-a"), report("report-b")]),
            ("/drive/v3/files", Some(q)) if q.contains("'report'") => listing(&[report("report-a"), report("report-b")]),
            ("/drive/v3/files/report-a", _) if media => Reply::bytes("text/plain", &b"A bytes"[..]),
            ("/drive/v3/files/report-b", _) if media => Reply::bytes("text/plain", &b"B bytes"[..]),
            _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
        }
    })
}

fn paths(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |workspace, _| workspace.pane().items.iter().map(|item| item.path.clone()).collect())
}

/// What each row says under its name: where a result is, and what tells same-named items apart.
fn notes(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |workspace, _| {
        let pane = workspace.pane();
        pane.items.iter().map(|item| pane.item_note(item).unwrap_or_default()).collect()
    })
}

fn row(index: usize) -> &'static str {
    Box::leak(format!("row-0-{index}").into_boxed_str())
}

#[gpui::test]
fn release_check_drive_finds_and_downloads_the_right_twin_with_the_home_server_offline(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let saved = fixture.root.join("saved");
    std::fs::create_dir(&saved).unwrap();

    // 1. The home server is paired at a port nobody listens on. A second
    // paired server, with a drive that takes files, records every request.
    let closed = format!("http://{}", std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap());
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let media = crate::api::DriveStats { name: "media".into(), label: None, device: None, fs_type: None, total_bytes: 100, free_bytes: 60, used_bytes: 40, used_pct: 40., read_only: false };
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.connections.push(ServerConnection { id: "home-server".into(), name: "home server".into(), url: closed });
        workspace.servers.set("home-server", ServerState::Offline("cannot reach home server".into()));
        workspace.desktop_settings.connections.push(ServerConnection { id: "backup".into(), name: "backup".into(), url: boxbox.url.clone() });
        workspace.servers.set("backup", ServerState::Ready { api: boxbox.api(), drives: vec![media] });
        cx.notify();
    });
    let google = google();
    connect(&view, cx, &google);

    // 2. Google Drive opens from its sidebar row, after the servers' rows.
    let drive_row = view.read_with(cx, |workspace, _| {
        let mut rows = workspace.storage().unwrap().into_iter().filter(|entry| !matches!(entry, Storage::Drive(_) | Storage::Volume(_)));
        rows.position(|entry| matches!(entry, Storage::GoogleDrive { .. })).expect("Google Drive is in the sidebar")
    });
    click(cx, Box::leak(format!("sidebar-server-{drive_row}").into_boxed_str()));
    settle(cx);
    assert_eq!(view.read_with(cx, |workspace, _| workspace.pane().path.clone()), "my-drive");
    assert_eq!(names(&view, cx), ["Docs"]);

    // 3. Docs holds two report.txt files; the ends of their IDs tell them apart.
    select(&view, cx, "my-drive/docs");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(paths(&view, cx), ["my-drive/docs/report-a", "my-drive/docs/report-b"]);
    assert_eq!(names(&view, cx), ["report.txt", "report.txt"]);
    let browsed = notes(&view, cx);
    assert!(browsed[0].starts_with("ID …rt-a · 7 B · ") && browsed[1].starts_with("ID …rt-b · 7 B · "), "{browsed:?}");

    // 4. Back in My Drive, a search finds both, in Docs.
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert_eq!(view.read_with(cx, |workspace, _| workspace.pane().path.clone()), "my-drive");
    search_for(cx, "report");
    assert_eq!(paths(&view, cx), ["my-drive/docs/report-a", "my-drive/docs/report-b"]);

    // 5. The second is picked by its hint and downloaded to a folder on this computer.
    let found = notes(&view, cx);
    let second = found.iter().position(|note| note.starts_with("Docs · ID …rt-b · ")).unwrap_or_else(|| panic!("a result says ID …rt-b: {found:?}"));
    assert!(found[second].starts_with("Docs · "), "{found:?}");
    click(cx, row(second));
    settle(cx);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().selected.iter().collect::<Vec<_>>(), ["my-drive/docs/report-b"]));
    cx.simulate_keystrokes("ctrl-d");
    cx.simulate_path_prompt_response(|_| Some(vec![saved.clone()]));
    wait_for_transfers(&view, cx);

    // 6. The copy is the second file's bytes, and nothing else arrived.
    assert_eq!(landed(&view, cx, &saved.join("report.txt")), "B bytes");
    assert_eq!(std::fs::read(saved.join("report.txt")).unwrap(), b"B bytes");
    assert_eq!(std::fs::read_dir(&saved).unwrap().count(), 1);

    // 7. The paired BoxBox server heard nothing: no token, listing or byte
    // went to it. Google got every request, with the account's token, and
    // sent only the second file's bytes.
    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
    google.with_requests(|requests| {
        assert!(requests.iter().all(|request| request.path().starts_with("/drive/v3/") && request.header("authorization") == Some("Bearer token")));
        let bytes: Vec<&str> = requests.iter().filter(|request| request.query("alt").as_deref() == Some("media")).map(|request| request.path()).collect();
        assert_eq!(bytes, ["/drive/v3/files/report-b"]);
    });

    // 8. A Google sign-in is cancelled before Google answers, and nothing more reaches Google.
    view.update(cx, |workspace, _| {
        workspace.google_drives.config.built_in = Some(Client { id: "boxbox.apps.googleusercontent.com".into(), secret: "boxbox-secret".into() });
        workspace.google_drives.config.keyring = Arc::new(FakeKeyring::default());
    });
    let asked = google.lines().len();
    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    click(cx, "google-add");
    settle(cx);
    click(cx, "google-sign-in");
    settle(cx);
    let consent = cx.opened_url().expect("Google's consent page opened in the browser");
    assert!(consent.starts_with(&format!("{}/auth?", google.url)), "{consent}");
    click(cx, "settings-dialog-cancel");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(workspace.settings_panel.dialog.is_none() && workspace.settings_panel.error.is_none(), "a cancel is not an error");
        assert_eq!(workspace.desktop_settings.google_drives.len(), 1, "the connected account stays as it was");
    });
    assert_eq!(google.lines().len(), asked, "the cancelled sign-in sent Google nothing");
    click(cx, "close-settings");
    settle(cx);

    // The Overview opens with this computer's drive, the offline home server and Google Drive.
    click(cx, "sidebar-drive-0");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.pane().path, "", "the Overview");
        let storage = workspace.storage().unwrap();
        assert!(storage.iter().any(|entry| matches!(entry, Storage::Drive(drive) if drive.name == "home")), "this computer's drive");
        assert!(storage.iter().any(|entry| matches!(entry, Storage::Server { server, .. } if server.id == "home-server")), "the home server, offline");
        assert!(storage.iter().any(|entry| matches!(entry, Storage::GoogleDrive { .. })), "Google Drive");
    });

    // Local folders open as before, the download among them.
    click(cx, "sidebar-drive-1");
    settle(cx);
    assert_eq!(names(&view, cx), ["saved", "a.txt"], "folders first");
    select(&view, cx, "home/saved");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(names(&view, cx), ["report.txt"]);
    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
}

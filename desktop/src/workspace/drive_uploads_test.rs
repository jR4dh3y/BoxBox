//! Copies into Google Drive through the rendered window. The first paste
//! into a Drive BoxBox may only view asks to add files; allowing it in the
//! browser keeps the same connection, puts the new sign-in in the keyring
//! and copies; declining copies nothing and leaves the account read-only,
//! even when Google said yes before the Cancel landed. The question waits
//! in line with the transfers' own, and Escape answers the one on screen.
//! A file dragged onto the sidebar's Drive, and files from another app,
//! upload while a paired BoxBox server hears nothing of it.

use std::io::{Read as _, Write as _};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::drive_uploads::NOT_ALLOWED;
use super::features_test::{drag, names, notices, open, settle, wait_for_transfers};
use super::google_drive::tests::{consent, FakeKeyring, ID_TOKEN};
use super::google_drive::{DriveState, OAuthConfig};
use super::operations::{ClipboardEntry, ClipboardMode, FileClipboard};
use super::parity_test::click;
use super::servers::ServerState;
use super::Workspace;
use crate::api::drive::MY_DRIVE;
use crate::api::{Api, Upload};
use crate::google::fake::{Reply, Request};
use crate::google::fake_drive::{FakeDrive, FOLDER};
use crate::google::{Endpoints, Scope};
use crate::settings_state::{DriveConnection, ServerConnection};
use crate::transfer::Question;
use crate::transfer::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};

fn ann() -> DriveConnection {
    DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "id".into() }
}

/// Google's token endpoint after the consent page: the browser's code
/// trades for a sign-in that may add files.
fn token(request: &Request) -> Option<Reply> {
    (request.path() == "/token" && request.form("code").as_deref() == Some("the-code")).then(|| {
        Reply::json(format!(
            r#"{{"access_token":"write-token","expires_in":3600,"refresh_token":"refresh-write","scope":"openid https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/drive","id_token":"{ID_TOKEN}"}}"#
        ))
    })
}

/// As `token`, but the answer waits until the test sends on `answer`;
/// `trading` hears when the code arrives. Revokes are answered at once.
fn slow_token(trading: mpsc::Sender<()>, answer: mpsc::Receiver<()>) -> impl Fn(&Request) -> Option<Reply> + Send + 'static {
    move |request| match request.path() {
        "/revoke" => Some(Reply::json("{}")),
        _ => {
            let reply = token(request)?;
            trading.send(()).unwrap();
            answer.recv().unwrap();
            Some(reply)
        }
    }
}

/// The refresh tokens Google was asked to revoke, oldest first.
fn revoked(drive: &FakeDrive) -> Vec<String> {
    drive.server.with_requests(|requests| requests.iter().filter(|request| request.path() == "/revoke").filter_map(|request| request.form("token")).collect())
}

/// `ann` saved and signed in with `scope` on `drive`, with a faked keyring.
fn signed_in(view: &Entity<Workspace>, cx: &mut VisualTestContext, drive: &FakeDrive, scope: Scope) -> (Arc<Api>, Arc<FakeKeyring>) {
    let keyring = Arc::new(FakeKeyring::default());
    let kept = keyring.clone();
    let api = view.update(cx, |workspace, _| {
        workspace.google_drives.config = OAuthConfig { endpoints: Endpoints::fake(&drive.server.url), built_in: None, keyring: kept };
        workspace.desktop_settings.google_drives.push(ann());
        let api = workspace.google_drives.test_sign_in_as(&ann(), scope);
        workspace.google_drives.set("drive-1", DriveState::Ready { api: api.clone(), drive: None });
        api
    });
    (api, keyring)
}

/// Settles until `done`, while a thread outside the app finishes.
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

/// Copies a.txt from this computer's home and pastes it into My Drive.
fn paste_into_drive(view: &Entity<Workspace>, cx: &mut VisualTestContext, api: &Arc<Api>) {
    view.update(cx, |workspace, cx| {
        let home = workspace.home.api.clone();
        workspace.navigate_to(workspace.active_pane, home, "home".into(), cx);
    });
    settle(cx);
    view.update(cx, |workspace, _| workspace.pane_mut().selected = ["home/a.txt".to_string()].into_iter().collect());
    cx.simulate_keystrokes("ctrl-c");
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api.clone(), MY_DRIVE.into(), cx));
    settle(cx);
    cx.simulate_keystrokes("ctrl-v");
    wait_for(view, cx, "the question", |workspace| workspace.adding_files().is_some());
}

/// The browser: the person refuses on Google's page.
fn refuse(url: &str) {
    let url = url::Url::parse(url).unwrap();
    let value = |name: &str| url.query_pairs().find(|(key, _)| key == name).unwrap().1.into_owned();
    let (redirect, state) = (value("redirect_uri"), value("state"));
    let mut stream = std::net::TcpStream::connect(redirect.trim_start_matches("http://")).unwrap();
    write!(stream, "GET /?error=access_denied&state={state} HTTP/1.1\r\n\r\n").unwrap();
    stream.read_to_string(&mut String::new()).unwrap();
}

fn query(url: &str, name: &str) -> Option<String> {
    url::Url::parse(url).unwrap().query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

fn uploads(drive: &FakeDrive) -> Vec<String> {
    drive.server.lines().into_iter().filter(|line| line.contains("/upload/") || line.starts_with("POST /drive/v3/files")).collect()
}

#[gpui::test]
fn the_first_copy_into_drive_asks_to_add_files_then_copies(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let drive = FakeDrive::start_with(token);
    let (api, keyring) = signed_in(&view, cx, &drive, Scope::Read);
    assert_eq!(api.capabilities().upload, Upload::AfterConsent);
    paste_into_drive(&view, cx, &api);
    assert!(cx.debug_bounds("drive-consent-continue").is_some() && cx.debug_bounds("drive-consent-cancel").is_some());
    assert!(cx.debug_bounds("drive-consent-close").is_none(), "footer Cancel must not be duplicated by a header close button");
    assert!(cx.opened_url().is_none(), "the browser waits for Continue");
    assert!(uploads(&drive).is_empty(), "nothing is copied before the person allows it");

    click(cx, "drive-consent-continue");
    settle(cx);
    let url = cx.opened_url().expect("Google's consent page opened in the browser");
    assert!(query(&url, "scope").unwrap().split(' ').any(|scope| scope == "https://www.googleapis.com/auth/drive"), "{url}");
    assert_eq!((query(&url, "login_hint").as_deref(), query(&url, "client_id").as_deref()), (Some("ann@example.com"), Some("id")), "the same account, with its own client");
    assert!(cx.debug_bounds("drive-consent-continue").is_none(), "it waits on the browser");
    consent(&url).join().unwrap();
    wait_for(&view, cx, "the copy", |workspace| workspace.questions.is_empty());
    wait_for_transfers(&view, cx);

    let copied = drive.named("root", "a.txt");
    assert_eq!(copied.iter().map(|file| file.bytes.clone()).collect::<Vec<_>>(), [Some(b"a.txt".to_vec())]);
    // The same connection, its new sign-in kept in place of the old one.
    view.read_with(cx, |workspace, _| assert_eq!(workspace.desktop_settings.google_drives, [ann()]));
    assert_eq!(*keyring.log.lock().unwrap(), ["store drive-1"]);
    assert_eq!(keyring.kept("drive-1"), Some(("refresh-write".into(), "secret".into())));
    assert_eq!(api.capabilities().upload, Upload::Yes, "every Api for the account may add files now");
    assert_eq!(names(&view, cx), ["a.txt"]);

    // The next copy asks nothing.
    std::fs::write(fixture.root.join("b.txt"), "b bytes").unwrap();
    let files = crate::os_clipboard::Files { op: crate::os_clipboard::FileOp::Copy, paths: vec![fixture.root.join("b.txt")] };
    view.update(cx, |workspace, cx| workspace.receive_files(workspace.active_pane, api.clone(), MY_DRIVE.into(), files, cx));
    settle(cx);
    assert!(view.read_with(cx, |workspace, _| workspace.questions.is_empty()));
    wait_for_transfers(&view, cx);
    assert_eq!(drive.named("root", "b.txt").len(), 1);
}

#[gpui::test]
fn declining_copies_nothing_and_the_account_stays_read_only(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let drive = FakeDrive::start_with(token);
    let (api, keyring) = signed_in(&view, cx, &drive, Scope::Read);

    // Cancel in BoxBox: the browser does not open.
    paste_into_drive(&view, cx, &api);
    click(cx, "drive-consent-cancel");
    settle(cx);
    assert!(view.read_with(cx, |workspace, _| workspace.questions.is_empty()));
    assert!(cx.opened_url().is_none());
    assert!(notices(&view, cx).contains(&NOT_ALLOWED.to_string()), "{:?}", notices(&view, cx));

    // Refused on Google's page.
    view.update(cx, |workspace, _| workspace.notices = Default::default());
    paste_into_drive(&view, cx, &api);
    click(cx, "drive-consent-continue");
    settle(cx);
    refuse(&cx.opened_url().expect("Google's consent page opened"));
    wait_for(&view, cx, "the refusal", |workspace| workspace.questions.is_empty());
    assert!(notices(&view, cx).contains(&NOT_ALLOWED.to_string()), "{:?}", notices(&view, cx));

    assert!(uploads(&drive).is_empty(), "{:?}", drive.server.lines());
    assert!(drive.server.lines().iter().all(|line| !line.starts_with("POST /token")), "no code was traded");
    assert!(keyring.log.lock().unwrap().is_empty(), "the keyring keeps the sign-in it had");
    assert_eq!(api.capabilities().upload, Upload::AfterConsent);
    view.read_with(cx, |workspace, _| assert!(matches!(workspace.google_drives.state("drive-1"), Some(DriveState::Ready { .. }))));
    // It still browses.
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api.clone(), MY_DRIVE.into(), cx));
    settle(cx);
    assert!(names(&view, cx).is_empty());
    assert!(api.list(MY_DRIVE).is_ok());
}

#[gpui::test]
fn a_cancel_after_google_said_yes_keeps_nothing_and_revokes_it(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let (trading, traded) = mpsc::channel();
    let (answer, answered) = mpsc::channel();
    let drive = FakeDrive::start_with(slow_token(trading, answered));
    let (api, keyring) = signed_in(&view, cx, &drive, Scope::Read);
    let continue_in_browser = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        view.update(cx, |workspace, _| workspace.notices = Default::default());
        paste_into_drive(view, cx, &api);
        click(cx, "drive-consent-continue");
        settle(cx);
        let browser = consent(&cx.opened_url().expect("Google's consent page opened"));
        traded.recv_timeout(Duration::from_secs(10)).expect("the browser's code reached Google");
        browser
    };

    // Cancel while Google trades the code for a sign-in that may add files.
    let browser = continue_in_browser(&view, cx);
    click(cx, "drive-consent-cancel");
    answer.send(()).unwrap();
    browser.join().unwrap();
    wait_for(&view, cx, "the revoke", |_| revoked(&drive).len() == 1);
    assert!(notices(&view, cx).contains(&NOT_ALLOWED.to_string()), "{:?}", notices(&view, cx));

    // Cancel once Google answered, before the window heard: either the
    // sign-in's thread or the window sees the Cancel, and the yes is revoked.
    let browser = continue_in_browser(&view, cx);
    answer.send(()).unwrap();
    browser.join().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    view.update(cx, |workspace, cx| workspace.decline_adding_files(cx));
    wait_for(&view, cx, "the second revoke", |_| revoked(&drive).len() == 2);
    settle(cx);

    assert_eq!(revoked(&drive), ["refresh-write", "refresh-write"]);
    assert_eq!(drive.server.lines().iter().filter(|line| line.starts_with("POST /token")).count(), 2);
    assert!(keyring.log.lock().unwrap().is_empty(), "the keyring keeps the sign-in it had");
    assert_eq!(api.capabilities().upload, Upload::AfterConsent, "the account may still only view");
    view.read_with(cx, |workspace, _| assert!(workspace.questions.is_empty() && workspace.jobs.is_empty()));
    assert!(uploads(&drive).is_empty(), "{:?}", drive.server.lines());
}

#[gpui::test]
fn escape_declines_the_consent_on_top_and_the_question_behind_it_waits(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt", "dst/a.txt"]);
    let drive = FakeDrive::start_with(token);
    let (api, keyring) = signed_in(&view, cx, &drive, Scope::Read);
    let (home, item) = view.read_with(cx, |workspace, _| (workspace.home.api.clone(), workspace.pane().items.iter().find(|item| item.name == "a.txt").cloned().unwrap()));
    paste_into_drive(&view, cx, &api);

    // Another copy meets a taken name while the consent is on screen.
    view.update(cx, |workspace, cx| {
        let clipboard = FileClipboard { mode: ClipboardMode::Copy, entries: vec![ClipboardEntry { api: home.clone(), item }] };
        workspace.run_paste(workspace.active_pane, clipboard, home.clone(), "home/dst".into(), cx);
    });
    wait_for(&view, cx, "the copy's question", |workspace| workspace.questions.len() == 2);
    assert!(cx.debug_bounds("drive-consent").is_some() && cx.debug_bounds("transfer-question").is_none(), "the consent came first, so it stays on top");

    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(notices(&view, cx).contains(&NOT_ALLOWED.to_string()), "{:?}", notices(&view, cx));
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.questions.len(), 1);
        let pending = workspace.transfer_question().expect("the copy's question is on screen now");
        assert!(matches!(&pending.question, Question::Conflict { name, .. } if name == "a.txt"), "{:?}", pending.question);
        let job = workspace.jobs.iter().find(|job| job.id == pending.job).expect("its job");
        assert!(!job.progress.is_cancelled(), "Escape left the other copy alone");
    });
    assert!(cx.debug_bounds("transfer-question").is_some() && cx.debug_bounds("drive-consent").is_none());

    click(cx, "transfer-rename");
    wait_for_transfers(&view, cx);
    assert!(fixture.root.join("dst/a (copy 1).txt").is_file(), "the copy went on with its own answer");
    assert!(uploads(&drive).is_empty() && keyring.log.lock().unwrap().is_empty());
    assert_eq!(api.capabilities().upload, Upload::AfterConsent);
}

#[gpui::test]
fn a_drop_on_the_sidebars_drive_uploads_without_asking_the_server(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    // A paired BoxBox server that records every request it gets.
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let media = crate::api::DriveStats { name: "media".into(), label: None, device: None, fs_type: None, total_bytes: 100, free_bytes: 60, used_bytes: 40, used_pct: 40., read_only: false };
    view.update(cx, |workspace, _| {
        workspace.desktop_settings.connections.push(ServerConnection { id: "nas".into(), name: "nas".into(), url: boxbox.url.clone() });
        workspace.servers.set("nas", ServerState::Ready { api: boxbox.api(), drives: vec![media] });
    });
    let drive = FakeDrive::start();
    let (api, _) = signed_in(&view, cx, &drive, Scope::Write);
    view.update(cx, |workspace, cx| workspace.navigate("home".into(), cx));
    settle(cx);

    // The row of a.txt onto the account in the sidebar, after the server's drive.
    drag(cx, "row-0-0", "sidebar-server-1");
    wait_for_transfers(&view, cx);
    assert_eq!(drive.named("root", "a.txt").iter().map(|file| file.bytes.clone()).collect::<Vec<_>>(), [Some(b"a.txt".to_vec())]);
    assert!(fixture.root.join("a.txt").is_file(), "a drop onto another provider copies");

    // Files and a folder from another app, dropped into My Drive.
    let outside = std::env::temp_dir().join(format!("boxbox-outside-drive-{}", std::process::id()));
    std::fs::create_dir_all(outside.join("album")).unwrap();
    std::fs::write(outside.join("song.flac"), "music").unwrap();
    std::fs::write(outside.join("album/cover.jpg"), "picture").unwrap();
    let files = crate::os_clipboard::Files { op: crate::os_clipboard::FileOp::Copy, paths: vec![outside.join("song.flac"), outside.join("album")] };
    view.update(cx, |workspace, cx| workspace.receive_files(workspace.active_pane, api.clone(), MY_DRIVE.into(), files, cx));
    wait_for_transfers(&view, cx);
    assert_eq!(drive.named("root", "song.flac")[0].bytes.as_deref(), Some(&b"music"[..]));
    let album = drive.named("root", "album");
    assert_eq!(album.iter().map(|folder| folder.mime_type.as_str()).collect::<Vec<_>>(), [FOLDER]);
    assert_eq!(drive.named(&album[0].id, "cover.jpg")[0].bytes.as_deref(), Some(&b"picture"[..]));
    assert!(outside.join("song.flac").is_file(), "a drop from another app copies");
    let _ = std::fs::remove_dir_all(outside);

    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
    assert!(drive.server.lines().iter().all(|line| line.contains(" /drive/v3/") || line.contains(" /upload/drive/v3/")), "{:?}", drive.server.lines());
}

#[gpui::test]
fn two_queued_consents_only_ask_google_once(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt", "b.txt"]);
    let drive = FakeDrive::start_with(token);
    let (api, _keyring) = signed_in(&view, cx, &drive, Scope::Read);
    let (home, a, b) = view.read_with(cx, |workspace, _| {
        let items = &workspace.pane().items;
        (
            workspace.home.api.clone(),
            items.iter().find(|item| item.name == "a.txt").cloned().unwrap(),
            items.iter().find(|item| item.name == "b.txt").cloned().unwrap(),
        )
    });
    view.update(cx, |workspace, cx| {
        let pane = workspace.active_pane;
        let first = FileClipboard { mode: ClipboardMode::Copy, entries: vec![ClipboardEntry { api: home.clone(), item: a }] };
        let second = FileClipboard { mode: ClipboardMode::Copy, entries: vec![ClipboardEntry { api: home.clone(), item: b }] };
        workspace.ask_to_add_files(pane, first, api.clone(), MY_DRIVE.into(), cx);
        workspace.ask_to_add_files(pane, second, api.clone(), MY_DRIVE.into(), cx);
    });
    settle(cx);
    click(cx, "drive-consent-continue");
    settle(cx);
    let browser = consent(&cx.opened_url().expect("Google's consent page opened"));
    browser.join().unwrap();
    wait_for(&view, cx, "both files uploaded", |_| drive.named("root", "a.txt").len() == 1 && drive.named("root", "b.txt").len() == 1);
    wait_for_transfers(&view, cx);
    assert_eq!(drive.server.lines().iter().filter(|line| line.starts_with("POST /token")).count(), 1, "only asked Google once");
    view.read_with(cx, |workspace, _| assert!(workspace.questions.is_empty(), "no second consent prompt left behind"));
}

#[gpui::test]
fn a_consent_for_an_older_client_does_not_overwrite_a_newer_sign_in(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["a.txt"]);
    let (trading, traded) = mpsc::channel();
    let (answer, answered) = mpsc::channel();
    let drive = FakeDrive::start_with(slow_token(trading, answered));
    let (api, keyring) = signed_in(&view, cx, &drive, Scope::Read);
    paste_into_drive(&view, cx, &api);
    click(cx, "drive-consent-continue");
    settle(cx);
    let browser = consent(&cx.opened_url().expect("Google's consent page opened"));
    traded.recv_timeout(Duration::from_secs(10)).expect("the browser's code reached Google");

    // Meanwhile the user signs the same account in with a newer OAuth client.
    view.update(cx, |workspace, _| {
        workspace.desktop_settings.google_drives[0].client_id = "newer-client".into();
    });
    answer.send(()).unwrap();
    browser.join().unwrap();
    wait_for(&view, cx, "stale consent revoked", |_| revoked(&drive).len() == 1);
    settle(cx);
    assert_eq!(revoked(&drive), ["refresh-write"]);
    assert!(keyring.log.lock().unwrap().is_empty(), "older client did not overwrite the keyring");
    assert!(uploads(&drive).is_empty(), "stale consent did not run the upload");
}

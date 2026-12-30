//! Google Drive files through the rendered window: two files with one name
//! told apart and the right one copied out, Quick Look and the Details
//! panel on a picture, a Doc, a shortcut and what opens only in Drive, a
//! folder shortcut opened, and a Doc copied, and downloaded, as `Plan.docx`. A paired BoxBox server records every request
//! and hears none of it; the journey runs again with the server unreachable.

use std::sync::{Arc, OnceLock};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::features_test::{names, open, settle, wait_for_transfers};
use super::google_drive::DriveState;
use super::parity_test::click;
use super::servers::ServerState;
use super::{PaneTarget, Workspace};
use crate::api::drive::files_test::{entry, listing};
use crate::api::Api;
use crate::google::fake::{FakeServer, Reply};
use crate::google::Endpoints;
use crate::pane::Move;
use crate::settings_state::{DriveConnection, ServerConnection};
use crate::transfer::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};

const FOLDER: &str = "application/vnd.google-apps.folder";

/// A 3 × 2 PNG.
fn png() -> Vec<u8> {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(3, 2, image::Rgba([0, 120, 255, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    png
}

/// My Drive: two report.txt files that match in time, size and owner, a
/// picture, a Doc, a form, a PDF whose owner turned off downloading, the
/// folder Docs and a shortcut to it, and a shortcut named Paper to a PDF.
fn google() -> FakeServer {
    let url = Arc::new(OnceLock::<String>::new());
    let link = url.clone();
    let server = FakeServer::start(move |request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/about", _) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&[
            entry("report-a", "report.txt", "text/plain", r#","size":"7""#),
            entry("report-b", "report.txt", "text/plain", r#","size":"7""#),
            entry("photo", "photo.png", "image/png", &format!(r#","size":"70","thumbnailLink":"{}/thumb/photo=s220""#, link.get().unwrap())),
            entry("plan", "Plan", "application/vnd.google-apps.document", ""),
            entry("survey", "Survey", "application/vnd.google-apps.form", ""),
            entry("locked", "locked.pdf", "application/pdf", r#","size":"4","capabilities":{"canDownload":false}"#),
            entry("docs", "Docs", FOLDER, ""),
            entry("s-docs", "Docs link", "application/vnd.google-apps.shortcut", &format!(r#","shortcutDetails":{{"targetId":"docs","targetMimeType":"{FOLDER}"}}"#)),
            entry("s-paper", "Paper", "application/vnd.google-apps.shortcut", r#","shortcutDetails":{"targetId":"paper","targetMimeType":"application/pdf"}"#),
        ]),
        ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => listing(&[entry("notes", "notes.txt", "text/plain", r#","size":"5""#)]),
        ("/drive/v3/files/docs", _) => Reply::json(entry("docs", "Docs", FOLDER, "")),
        ("/drive/v3/files/notes", _) => Reply::bytes("text/plain", &b"notes"[..]),
        ("/drive/v3/files/paper", _) if request.query("alt").as_deref() == Some("media") => Reply::bytes("application/pdf", crate::quick_look::pdf::tests::sample(1)),
        ("/drive/v3/files/paper", _) => Reply::json(entry("paper", "paper.pdf", "application/pdf", r#","size":"900""#)),
        ("/drive/v3/files/report-a", _) => Reply::bytes("text/plain", &b"A bytes"[..]),
        ("/drive/v3/files/report-b", _) => Reply::bytes("text/plain", &b"B bytes"[..]),
        ("/drive/v3/files/photo", _) => Reply::bytes("image/png", png()),
        ("/drive/v3/files/plan/export", _) => match request.query("mimeType").as_deref() {
            Some("application/pdf") => Reply::bytes("application/pdf", crate::quick_look::pdf::tests::sample(1)),
            Some(mime_type) => Reply::bytes("application/octet-stream", format!("plan as {mime_type}").into_bytes()),
            None => Reply::status(400, "{}"),
        },
        (path, _) if path.starts_with("/thumb/photo=s") => Reply::bytes("image/png", png()),
        _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
    });
    url.set(server.url.clone()).unwrap();
    server
}

fn endpoints(google: &FakeServer) -> Endpoints {
    Endpoints::fake(&google.url)
}

fn index_of(view: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) -> usize {
    view.read_with(cx, |workspace, _| workspace.pane().items.iter().position(|item| item.path == path)).unwrap_or_else(|| panic!("{path} is listed"))
}

/// Puts the cursor on `path` alone and selects it.
pub(super) fn select(view: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) {
    let index = index_of(view, cx, path);
    view.update(cx, |workspace, cx| {
        workspace.pane_mut().move_cursor(index, Move::Select);
        cx.notify();
    });
    settle(cx);
}

/// What Quick Look shows for `path` once it has loaded.
pub(super) fn quick_look(view: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) -> String {
    select(view, cx, path);
    cx.simulate_keystrokes("space");
    let look = view.read_with(cx, |workspace, _| workspace.quick_look.clone()).expect("Space opens Quick Look");
    for _ in 0..500 {
        cx.run_until_parked();
        let shown = look.read_with(cx, |look, _| look.shown());
        if !shown.starts_with("loading") {
            return shown;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("Quick Look did not load {path}");
}

/// The whole of the selectable text `id`, as a double-click selects it.
fn selected_text(view: &Entity<Workspace>, cx: &mut VisualTestContext, id: &'static str) -> Option<String> {
    let at = cx.debug_bounds(id)?.center();
    cx.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: gpui::Modifiers::default(), click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: gpui::Modifiers::default(), click_count: 2 });
    view.read_with(cx, |workspace, _| workspace.text_selection.as_ref().and_then(|selection| selection.selected()).map(str::to_owned))
}

/// The file the transfers left at `path`, or what the window said instead.
pub(super) fn landed(view: &Entity<Workspace>, cx: &mut VisualTestContext, path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| {
        let said = view.read_with(cx, |workspace, _| {
            let notices: Vec<String> = workspace.notices.visible().iter().map(|notice| notice.message.clone()).collect();
            let jobs: Vec<String> = workspace
                .jobs
                .iter()
                .map(|job| match &job.state {
                    super::jobs::JobState::Failed(reason) => format!("{} failed: {reason}", job.title),
                    super::jobs::JobState::Running => format!("{} running", job.title),
                    super::jobs::JobState::Done => format!("{} done", job.title),
                    super::jobs::JobState::Cancelled => format!("{} cancelled", job.title),
                })
                .collect();
            format!("notices {notices:?}, jobs {jobs:?}")
        });
        panic!("{}: {error}; {said}", path.display())
    })
}

fn open_drive(view: &Entity<Workspace>, cx: &mut VisualTestContext, api: &Arc<Api>) {
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, api.clone(), "my-drive".into(), cx));
    settle(cx);
}

/// Copies `path` from Drive with Ctrl+C and pastes it into this computer's home.
fn copy_home(view: &Entity<Workspace>, cx: &mut VisualTestContext, api: &Arc<Api>, path: &str) {
    open_drive(view, cx, api);
    select(view, cx, path);
    cx.simulate_keystrokes("ctrl-c");
    // This computer's home, so the pane leaves Google Drive.
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, workspace.home.api.clone(), "home".into(), cx));
    settle(cx);
    cx.simulate_keystrokes("ctrl-v");
}

/// Signs the window in to the fake Google, as Add Google Drive does.
pub(super) fn connect(view: &Entity<Workspace>, cx: &mut VisualTestContext, google: &FakeServer) -> Arc<Api> {
    let account = DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "id".into() };
    let api = view.update(cx, |workspace, _| {
        workspace.google_drives.config.endpoints = endpoints(google);
        workspace.desktop_settings.google_drives.push(account.clone());
        workspace.google_drives.test_sign_in(&account)
    });
    let drive = api.drives().unwrap().remove(0);
    view.update(cx, |workspace, cx| {
        workspace.google_drives.set("drive-1", DriveState::Ready { api: api.clone(), drive: Some(drive) });
        cx.notify();
    });
    api
}

/// The whole journey; `boxbox` is the paired server's fake when it is online.
fn journey(cx: &mut TestAppContext, boxbox: Option<&BoxBoxServer>) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let google = google();
    let api = connect(&view, cx, &google);
    // The server is paired either way; offline, it is a port nobody listens on.
    let url = boxbox.map_or_else(|| format!("http://{}", std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap()), |server| server.url.clone());
    view.update(cx, |workspace, cx| {
        workspace.desktop_settings.connections.push(ServerConnection { id: "nas".into(), name: "nas".into(), url: url.clone() });
        let state = match boxbox {
            Some(server) => ServerState::Ready { api: server.api(), drives: Vec::new() },
            None => ServerState::Offline("cannot reach nas".into()),
        };
        workspace.servers.set("nas", state);
        cx.notify();
    });
    open_drive(&view, cx, &api);

    // Two report.txt files match in time, size and owner, so the ends of their IDs tell them apart.
    let hints: Vec<String> = view.read_with(cx, |workspace, _| {
        let pane = workspace.pane();
        ["my-drive/report-a", "my-drive/report-b"].iter().map(|path| {
            let item = pane.items.iter().find(|item| item.path == *path).unwrap();
            pane.api.twin(path).expect("a twin").hint(item)
        }).collect()
    });
    assert!(hints[0].starts_with("ID …rt-a · ") && hints[1].starts_with("ID …rt-b · "), "{hints:?}");
    assert!(hints[0].contains("7 B"), "{hints:?}");
    // A tile cuts its hint to fit and keeps the start, so even the default
    // zoom's 144 px tiles show what sets the two apart.
    click(cx, "view-grid");
    settle(cx);
    for (path, (hint, id)) in ["my-drive/report-a", "my-drive/report-b"].into_iter().zip(hints.iter().zip(["ID …rt-a", "ID …rt-b"])) {
        let index = view.read_with(cx, |workspace, _| workspace.pane().items.iter().position(|item| item.path == path).unwrap());
        let selector: &'static str = Box::leak(format!("file-tile-tile-{index}-detail").into_boxed_str());
        let line = cx.debug_bounds(selector).expect("the tile's hint line");
        let (drawn, narrowest) = cx.update(|window, cx| {
            let font = cx.try_global::<crate::components::UiFont>().map_or_else(|| window.text_style().font(), |ui| gpui::font(ui.0.clone()));
            let fit = |width: f32| crate::components::fit_start(hint, width, &font, 11., window).to_string();
            (fit(f32::from(line.size.width)), fit(144. - 18.))
        });
        assert!(drawn.starts_with(id) && narrowest.starts_with(id), "{drawn:?} and {narrowest:?} in {:?}", line.size.width);
    }
    click(cx, "view-list");
    settle(cx);

    // Quick Look draws the picture, and the Doc as a PDF.
    assert_eq!(quick_look(&view, cx, "my-drive/photo"), "picture photo.png: 3x2");
    cx.simulate_keystrokes("escape");
    assert_eq!(quick_look(&view, cx, "my-drive/plan"), "pdf Plan: 1 pages");
    cx.simulate_keystrokes("escape");
    // A shortcut named Paper keeps its name and shows its target's pages, by the target's type.
    assert_eq!(quick_look(&view, cx, "my-drive/s-paper"), "pdf Paper: 1 pages");
    cx.simulate_keystrokes("escape");
    // A form has no file: Quick Look says why, and Enter opens it in Google Drive.
    let survey = quick_look(&view, cx, "my-drive/survey");
    assert!(survey.starts_with("other Survey: Google Drive has no file version"), "{survey}");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://drive.google.com/file/d/survey/view"));
    assert!(view.read_with(cx, |workspace, _| workspace.quick_look.is_none()));

    // The Details panel previews the Doc and offers Open in Google Drive for the form.
    view.update(cx, |workspace, cx| {
        workspace.preferences.details_panel = true;
        cx.notify();
    });
    select(&view, cx, "my-drive/plan");
    for _ in 0..300 {
        cx.run_until_parked();
        if view.read_with(cx, |workspace, cx| workspace.details_preview.read(cx).claims()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(view.read_with(cx, |workspace, cx| workspace.details_preview.read(cx).claims()), "the Doc's first page shows");
    assert!(cx.debug_bounds("details-open-web").is_none() && cx.debug_bounds("details-web-reason").is_none());
    // Beside the button, the panel says why, as Quick Look does.
    select(&view, cx, "my-drive/locked");
    assert_eq!(selected_text(&view, cx, "details-web-reason").as_deref(), Some("Its owner turned off downloading, so it opens only in Google Drive."));
    select(&view, cx, "my-drive/survey");
    let reason = selected_text(&view, cx, "details-web-reason").unwrap_or_default();
    assert!(reason.starts_with("Google Drive has no file version"), "{reason}");
    click(cx, "details-open-web");
    assert_eq!(cx.opened_url().as_deref(), Some("https://drive.google.com/file/d/survey/view"));
    assert!(view.read_with(cx, |workspace, _| workspace.text_selection.is_none()));
    view.update(cx, |workspace, cx| {
        workspace.preferences.details_panel = false;
        cx.notify();
    });

    // A folder shortcut opens its target and keeps its own place in the history.
    select(&view, cx, "my-drive/s-docs");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(names(&view, cx), ["notes.txt"]);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.pane().path, "my-drive/s-docs");
        assert_eq!(workspace.breadcrumbs(workspace.active_pane).into_iter().map(|crumb| crumb.label).collect::<Vec<_>>(), ["My Drive", "Docs link"]);
        let back = workspace.pane().history().0.remove(0);
        assert_eq!(workspace.place_label(PaneTarget(workspace.pane().id), &back), "My Drive");
    });

    // The second report.txt is copied out with its own bytes; the first then asks about the name.
    copy_home(&view, cx, &api, "my-drive/report-b");
    wait_for_transfers(&view, cx);
    assert_eq!(landed(&view, cx, &fixture.root.join("report.txt")), "B bytes");
    copy_home(&view, cx, &api, "my-drive/report-a");
    for _ in 0..300 {
        cx.run_until_parked();
        if view.read_with(cx, |workspace, _| !workspace.questions.is_empty()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    view.read_with(cx, |workspace, _| {
        let question = &workspace.transfer_question().expect("the name is taken").question;
        assert!(matches!(question, crate::transfer::Question::Conflict { name, .. } if name == "report.txt"), "{question:?}");
    });
    settle(cx);
    click(cx, "transfer-rename");
    wait_for_transfers(&view, cx);
    assert_eq!(landed(&view, cx, &fixture.root.join("report (copy 1).txt")), "A bytes");

    // The Doc arrives as Plan.docx, and its job says so.
    copy_home(&view, cx, &api, "my-drive/plan");
    wait_for_transfers(&view, cx);
    assert!(landed(&view, cx, &fixture.root.join("Plan.docx")).starts_with("plan as application/vnd.openxmlformats"));
    assert_eq!(view.read_with(cx, |workspace, _| workspace.jobs.last().map(|job| job.title.clone())).as_deref(), Some("Plan.docx"));
    // Opening it stages the same copy for its app.
    let plan = api.list("my-drive").unwrap().into_iter().find(|item| item.path == "my-drive/plan").unwrap();
    let staged = crate::media::prepare_file(&api, &plan).unwrap();
    assert_eq!(staged.file_name().unwrap(), "Plan.docx");
    std::fs::remove_dir_all(staged.parent().unwrap()).unwrap();

    // Ctrl+D downloads through the same transfer: the Doc as Plan.docx, and a folder item by item.
    let saved = fixture.root.join("saved");
    std::fs::create_dir(&saved).unwrap();
    open_drive(&view, cx, &api);
    for path in ["my-drive/plan", "my-drive/docs"] {
        select(&view, cx, path);
        cx.simulate_keystrokes("ctrl-d");
        cx.simulate_path_prompt_response(|_| Some(vec![saved.clone()]));
        wait_for_transfers(&view, cx);
    }
    assert!(landed(&view, cx, &saved.join("Plan.docx")).starts_with("plan as application/vnd.openxmlformats"));
    assert_eq!(landed(&view, cx, &saved.join("Docs").join("notes.txt")), "notes");

    if let Some(boxbox) = boxbox {
        assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
    }
    assert!(google.lines().iter().all(|line| line.starts_with("GET /drive/v3/") || line.starts_with("GET /thumb/")), "{:?}", google.lines());
}

#[gpui::test]
fn drive_files_preview_and_copy_out_without_asking_the_server(cx: &mut TestAppContext) {
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    journey(cx, Some(&boxbox));
}

#[gpui::test]
fn drive_files_preview_and_copy_out_while_the_server_is_unreachable(cx: &mut TestAppContext) {
    journey(cx, None);
}

#[gpui::test]
fn two_transfers_each_get_their_own_answers_while_the_window_opens_other_folders(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt", "dst/a.txt"]);
    // Google holds the Docs listing until the window has moved on, as a slow
    // network share holds a download folder's check. Docs holds two notes.txt.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = std::sync::Mutex::new(held);
    let google = FakeServer::start(move |request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/about", _) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&[entry("docs", "Docs", FOLDER, "")]),
        ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => {
            let _ = held.lock().unwrap().recv_timeout(std::time::Duration::from_secs(10));
            listing(&[entry("notes-a", "notes.txt", "text/plain", r#","size":"1""#), entry("notes-b", "notes.txt", "text/plain", r#","size":"1""#)])
        }
        ("/drive/v3/files/notes-a", _) => Reply::bytes("text/plain", &b"A"[..]),
        ("/drive/v3/files/notes-b", _) => Reply::bytes("text/plain", &b"B"[..]),
        _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
    });
    let api = connect(&view, cx, &google);
    let saved = fixture.root.join("saved");
    std::fs::create_dir(&saved).unwrap();
    select(&view, cx, "home/a.txt");
    cx.simulate_keystrokes("ctrl-c");

    // Ctrl+D starts the download, which waits on Google.
    open_drive(&view, cx, &api);
    select(&view, cx, "my-drive/docs");
    cx.simulate_keystrokes("ctrl-d");
    cx.simulate_path_prompt_response(|_| Some(vec![saved.clone()]));
    cx.run_until_parked();
    let jobs = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        view.read_with(cx, |workspace, _| workspace.jobs.iter().map(|job| (job.id, job.title.clone(), matches!(job.state, super::jobs::JobState::Running))).collect::<Vec<_>>())
    };
    let download = match jobs(&view, cx).as_slice() {
        [(id, _, true)] => *id,
        other => panic!("the download runs: {other:?}"),
    };

    // Ctrl+L opens another folder, and once it has, a paste starts there.
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, workspace.home.api.clone(), "home".into(), cx));
    settle(cx);
    cx.simulate_keystrokes("ctrl-l");
    cx.simulate_input(&format!("{}/dst", std::fs::canonicalize(&fixture.root).unwrap().display()));
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(view.read_with(cx, |workspace, _| (workspace.pane().path.clone(), workspace.operation_status.is_busy())), ("home/dst".to_string(), false));
    view.update(cx, |workspace, cx| workspace.paste_into(workspace.active_pane, cx));
    let asked = |view: &Entity<Workspace>, cx: &mut VisualTestContext, count: usize| {
        for _ in 0..500 {
            cx.run_until_parked();
            let questions = view.read_with(cx, |workspace, _| {
                workspace.questions.iter().map(|asked| match asked {
                    super::transfers::Asked::Transfer(pending) => match &pending.question {
                        crate::transfer::Question::Conflict { name, .. } => (pending.job, name.clone()),
                        question => panic!("only names meet here: {question:?}"),
                    },
                    super::transfers::Asked::AddFiles(_) => panic!("nothing goes into Google Drive here"),
                }).collect::<Vec<_>>()
            });
            if questions.len() == count {
                return questions;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{count} questions were not asked");
    };
    let paste_question = asked(&view, cx, 1);
    let paste = paste_question[0].0;
    assert!(paste != download && paste_question[0].1 == "a.txt", "{paste_question:?}");

    // The download goes on and asks about its second notes.txt, behind the paste's question.
    release.send(()).unwrap();
    assert_eq!(asked(&view, cx, 2), [(paste, "a.txt".to_string()), (download, "notes.txt".to_string())]);
    // Each answer reaches its own job, and the paste's end leaves the download's question.
    click(cx, "transfer-rename");
    for _ in 0..500 {
        cx.run_until_parked();
        if jobs(&view, cx).iter().any(|(id, _, running)| *id == paste && !running) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(asked(&view, cx, 1), [(download, "notes.txt".to_string())]);
    click(cx, "transfer-rename");
    wait_for_transfers(&view, cx);

    assert_eq!(landed(&view, cx, &fixture.root.join("dst/a (copy 1).txt")), "a.txt");
    assert_eq!(landed(&view, cx, &saved.join("Docs/notes.txt")), "A");
    assert_eq!(landed(&view, cx, &saved.join("Docs/notes (copy 1).txt")), "B");
    let states = view.read_with(cx, |workspace, _| workspace.jobs.iter().map(|job| matches!(job.state, super::jobs::JobState::Done)).collect::<Vec<_>>());
    assert_eq!(states, [true, true], "neither job was cancelled");
}

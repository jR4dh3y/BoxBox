//! Drive real GPUI actions against temporary files and a paired HTTP provider.

use std::{fs, sync::{atomic::{AtomicBool, Ordering}, Arc}, time::Duration};

use gpui::{TestAppContext, VisualTestContext};

use super::{Command, Scope, Target};
use crate::api::{Api, DriveStats};
use crate::google::fake::{FakeServer, Reply};
use crate::settings_state::ServerConnection;
use crate::workspace::parity_test::{click, names, open, settle};
use crate::workspace::servers::ServerState;

fn query(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_keystrokes("ctrl-k");
    settle(cx);
    assert!(cx.debug_bounds("command-palette").is_some());
    cx.simulate_input(text);
    settle(cx);
    cx.executor().advance_clock(Duration::from_millis(250));
    settle(cx);
}

#[gpui::test]
fn reveal_in_a_split_pane_and_reopen_its_saved_view(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["Folder/project.txt", "Folder/other.txt", "hidden/.project.txt", ".private/project.txt", "note.txt"]);
    cx.simulate_keystrokes("down f3");
    settle(cx);
    query(cx, "project");
    view.read_with(cx, |workspace, _| {
        let palette = workspace.command_palette.as_ref().unwrap();
        assert_eq!(palette.rows.len(), 1);
        assert!(matches!(&palette.rows[0].target, Target::File(item) if item.path == "home/Folder/project.txt"));
    });
    cx.simulate_keystrokes("alt-enter");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.pane().path, "home/Folder");
        assert!(workspace.pane().is_selected("home/Folder/project.txt"));
        assert_eq!(workspace.pane().active_item().unwrap().name, "project.txt");
        assert_eq!(workspace.tabs[0].path, "home");
        assert_eq!(workspace.tabs[0].selected.len(), 1);
    });
    query(cx, "grid view");
    cx.simulate_keystrokes("enter alt-left");
    settle(cx);
    query(cx, "saved views");
    assert!(cx.debug_bounds("palette-row-Folder").is_some());
    cx.simulate_keystrokes("enter");
    settle(cx);
    view.read_with(cx, |w, _| {
        assert_eq!(w.pane().path, "home/Folder");
        assert_eq!(w.pane().current_view_mode(), crate::pane::ViewMode::Grid);
    });
}

#[gpui::test]
fn toolbar_and_keyboard_do_not_act_on_the_folder_behind_the_palette(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt", "b.txt"]);
    click(cx, "toolbar-command-palette");
    settle(cx);
    let input = cx.debug_bounds("palette-input").unwrap();
    let tabs = cx.debug_bounds("palette-scopes").unwrap();
    assert!(input.right() <= tabs.left());
    assert_eq!(input.top(), tabs.top());
    assert_eq!(input.size.height, gpui::px(32.));
    assert_eq!(input.bottom(), tabs.bottom());
    assert!(cx.debug_bounds("palette-panel").unwrap().size.height <= gpui::px(422.));
    cx.update(|_, app| app.set_global(crate::components::motion::Motion { enabled: false }));
    for label in ["palette-scope-All", "palette-scope-Files", "palette-scope-Places", "palette-scope-Actions"] {
        click(cx, label);
        settle(cx);
        let thumb = cx.debug_bounds("palette-thumb").unwrap();
        assert_eq!(thumb, cx.debug_bounds(label).unwrap());
        assert!(tabs.left() < thumb.left() && thumb.right() < tabs.right());
    }
    click(cx, "palette-scope-All");
    cx.simulate_keystrokes("tab tab shift-tab");
    view.read_with(cx, |w, _| assert!(w.command_palette.as_ref().unwrap().scope == Scope::Files));
    click(cx, "palette-scope-Actions");
    cx.simulate_input("rename");
    cx.simulate_keystrokes("enter");
    settle(cx);
    view.read_with(cx, |w, _| {
        let row = &w.command_palette.as_ref().unwrap().rows[0];
        assert_eq!(row.reason, Some("Select a file or folder first."));
        assert!(w.inline_rename.is_none());
    });
    cx.simulate_keystrokes("ctrl-a delete ctrl-shift-n down up escape");
    settle(cx);
    view.read_with(cx, |w, _| {
        assert!(w.command_palette.is_none() && w.operation_dialog.is_none());
        assert!(w.pane().selected.is_empty());
    });
    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 2);
    cx.simulate_keystrokes("down");
    view.read_with(cx, |w, _| assert!(w.pane().is_selected("home/a.txt")));
}

#[gpui::test]
fn capped_search_and_empty_filter(cx: &mut TestAppContext) {
    let files = (0..=super::lookup::LIMIT).map(|n| format!("brief-{n}.txt")).collect::<Vec<_>>();
    let (view, cx, _fixture) = open(cx, &files.iter().map(String::as_str).collect::<Vec<_>>());
    query(cx, "brief");
    view.read_with(cx, |w, _| {
        let palette = w.command_palette.as_ref().unwrap();
        assert!(palette.more_files());
        assert_eq!(palette.rows.len(), super::lookup::LIMIT);
    });
    click(cx, "palette-scope-Places");
    settle(cx);
    view.read_with(cx, |w, _| {
        let palette = w.command_palette.as_ref().unwrap();
        assert!(!palette.more_files());
        assert!(palette.rows.is_empty());
    });
}

#[gpui::test]
fn click_show_in_folder(cx: &mut TestAppContext) {
    let (view, cx, _fixture) = open(cx, &["Folder/project.txt"]);
    query(cx, "project");
    let result = cx.debug_bounds("palette-row-project.txt").unwrap();
    assert_eq!(result.size.height, gpui::px(32.));
    let open = cx.debug_bounds("palette-open").unwrap();
    let reveal = cx.debug_bounds("palette-reveal").unwrap();
    assert_eq!(open.top(), reveal.top());
    assert!(reveal.right() < open.left());
    click(cx, "palette-reveal");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(workspace.command_palette.is_none());
        assert!(workspace.pane().is_selected("home/Folder/project.txt"));
    });
}

#[gpui::test]
fn preview_cancel_and_confirm_a_real_archive(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt", "b.txt", "other.txt"]);
    cx.simulate_keystrokes("down shift-down");
    query(cx, "compress");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("palette-review").is_some());
    let count = cx.debug_bounds("palette-count").unwrap();
    let back = cx.debug_bounds("palette-back").unwrap();
    let confirm = cx.debug_bounds("palette-confirm").unwrap();
    let files = cx.debug_bounds("palette-review-files").unwrap();
    assert!(back.right() <= count.left() && count.right() <= confirm.left());
    assert_eq!(back.center().y, confirm.center().y);
    assert!(confirm.bottom() <= files.top());
    assert_eq!(files.bottom(), cx.debug_bounds("palette-review").unwrap().bottom());
    view.read_with(cx, |w, _| {
        let review = w.command_palette.as_ref().unwrap().review.as_ref().unwrap();
        assert_eq!(review.command, Command::Compress);
        assert!(review.detail.is_none());
        assert_eq!(review.items.len(), 2);
    });
    let archive = fixture.root.join("Archive.zip");
    assert!(!archive.exists());
    cx.simulate_keystrokes("escape");
    settle(cx);
    view.read_with(cx, |w, _| {
        assert!(w.command_palette.is_none());
        assert_eq!(w.pane().selected.len(), 2);
    });
    assert!(!archive.exists());
    query(cx, "zip");
    cx.simulate_keystrokes("enter enter");
    settle(cx);
    let zip = zip::ZipArchive::new(fs::File::open(archive).unwrap()).unwrap();
    assert_eq!(zip.len(), 2);
    assert!(zip.index_for_name("a.txt").is_some() && zip.index_for_name("b.txt").is_some());
}

#[gpui::test]
fn a_changed_selection_or_file_cancels_the_reviewed_deletion(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt", "b.txt"]);
    cx.simulate_keystrokes("ctrl-a");
    query(cx, "delete");
    cx.simulate_keystrokes("enter enter");
    settle(cx);
    assert!(cx.debug_bounds("palette-review").is_none(), "Back is the safe default");
    assert!(cx.debug_bounds("command-palette").is_some());
    cx.simulate_keystrokes("enter");
    view.update(cx, |w, cx| {
        w.pane_mut().move_cursor(0, crate::pane::Move::Select);
        cx.notify();
    });
    cx.simulate_keystrokes("tab enter");
    settle(cx);
    view.read_with(cx, |w, _| assert!(w.command_palette.as_ref().unwrap().error.as_ref().unwrap().contains("selection changed")));
    cx.simulate_keystrokes("escape");
    query(cx, "delete");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("palette-review").is_some());
    assert!(cx.debug_bounds("palette-back").unwrap().right() <= cx.debug_bounds("palette-count").unwrap().left());
    fs::write(fixture.root.join("a.txt"), "a different file").unwrap();
    cx.simulate_keystrokes("tab enter");
    settle(cx);
    assert_eq!(fs::read_to_string(fixture.root.join("a.txt")).unwrap(), "a different file");
    assert!(fixture.root.join("b.txt").exists());
    view.read_with(cx, |w, _| assert!(w.command_palette.as_ref().unwrap().error.is_some()));
}

#[gpui::test]
fn a_deliberate_confirmation_moves_the_reviewed_selection_to_trash(cx: &mut TestAppContext) {
    let (view, cx, fixture) = open(cx, &["a.txt", "b.txt", "preserved.txt"]);
    cx.simulate_keystrokes("down shift-down");
    query(cx, "delete");
    cx.simulate_keystrokes("enter");
    settle(cx);
    view.read_with(cx, |w, _| assert!(w.command_palette.as_ref().unwrap().review.as_ref().unwrap().detail.is_none()));
    click(cx, "palette-confirm");
    settle(cx);
    assert_eq!(names(&view, cx), ["preserved.txt"]);
    assert!(!fixture.root.join("a.txt").exists() && !fixture.root.join("b.txt").exists());
    view.read_with(cx, |w, _| assert_eq!(w.pane().api.trash().unwrap().len(), 2));
}

#[gpui::test]
fn switch_devices_without_leaking_queries_and_recheck_grants_before_delete(cx: &mut TestAppContext) {
    let revoked = Arc::new(AtomicBool::new(false));
    let state = revoked.clone();
    let server = FakeServer::start(move |request| match request.path() {
        "/api/v1/files/" => Reply::json(r#"{"roots":[{"name":"studio"}]}"#),
        "/api/v1/files/stats" => Reply::json(r#"{"drives":[]}"#),
        "/api/v1/files/list/studio" => Reply::json(r#"{"path":"studio","items":[{"name":"notes.txt","isDir":false,"size":4}]}"#),
        "/api/v1/people/my-access" if state.load(Ordering::SeqCst) => Reply::json(r#"{"entries":[]}"#),
        "/api/v1/people/my-access" => Reply::json(r#"{"entries":[{"name":"Studio","path":"studio","mountName":"studio","level":"edit","source":"grant","isDir":true,"available":true,"capabilities":{"view":true,"delete":true}}]}"#),
        "/api/v1/search" => Reply::json(r#"{"path":"studio","query":"delete","count":0,"results":[]}"#),
        _ => Reply::status(404, "{}"),
    });
    let (view, cx, _fixture) = open(cx, &["private.txt"]);
    let api = Arc::new(Api::new(&server.url, Some("test".into())));
    let drive = DriveStats { name: "studio".into(), label: Some("Studio".into()), device: None, fs_type: None, total_bytes: 10, used_bytes: 4, free_bytes: 6, used_pct: 40., read_only: false };
    view.update(cx, |w, cx| {
        w.desktop_settings.connections.push(ServerConnection { id: "remote".into(), name: "Backup".into(), url: server.url.clone() });
        w.servers.set("remote", ServerState::Ready { api, drives: vec![drive] });
        w.desktop_settings.connections.push(ServerConnection { id: "offline".into(), name: "Laptop".into(), url: "http://127.0.0.1:9".into() });
        w.servers.set("offline", ServerState::Offline("disconnected".into()));
        cx.notify();
    });
    query(cx, "laptop");
    view.read_with(cx, |w, _| assert!(w.command_palette.as_ref().unwrap().rows[0].detail.contains("Reconnect")));
    cx.simulate_keystrokes("escape");
    query(cx, "private");
    cx.simulate_keystrokes("escape");
    query(cx, "studio");
    assert!(server.lines().is_empty(), "offline and unrelated providers hear no queries");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(names(&view, cx), ["notes.txt"]);
    cx.simulate_keystrokes("down");
    query(cx, "delete");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("palette-review").is_some());
    revoked.store(true, Ordering::SeqCst);
    cx.simulate_keystrokes("tab enter");
    settle(cx);
    view.read_with(cx, |w, _| assert!(w.command_palette.as_ref().unwrap().error.is_some()));
    assert!(server.lines().iter().all(|line| line.starts_with("GET ")), "no change after losing access");
}

#[gpui::test]
fn search_an_active_server_across_grants_and_retry_a_failed_drive(cx: &mut TestAppContext) {
    let offline = Arc::new(AtomicBool::new(true));
    let state = offline.clone();
    let server = FakeServer::start(move |request| match request.path() {
        "/api/v1/files/" => Reply::json(r#"{"roots":[{"name":"studio"}]}"#),
        "/api/v1/files/stats" => Reply::json(r#"{"drives":[]}"#),
        "/api/v1/files/list/studio/Today" => Reply::json(r#"{"path":"studio/Today","items":[]}"#),
        "/api/v1/people/my-access" => Reply::json(r#"{"entries":[
            {"name":"Studio","path":"studio","mountName":"studio","level":"edit","source":"grant","isDir":true,"available":true,"capabilities":{"view":true,"upload":true}},
            {"name":"Today","path":"studio/Today","mountName":"studio","level":"view","source":"grant","isDir":true,"available":true,"capabilities":{"view":true}},
            {"name":"Brief.txt","path":"private/Brief.txt","mountName":"private","level":"view","source":"Shared with me","isDir":false,"available":true,"capabilities":{"view":true,"download":true}}
        ]}"#),
        "/api/v1/files/private/Brief.txt" => Reply::json(r#"{"name":"Brief.txt","path":"private/Brief.txt","isDir":false,"size":10}"#),
        "/api/v1/search" if state.load(Ordering::SeqCst) => Reply::status(503, "{}"),
        "/api/v1/search" => Reply::json(r#"{"path":"studio","query":"brief","count":1,"results":[{"name":"Brief draft.txt","path":"studio/Brief draft.txt","isDir":false,"size":5}]}"#),
        _ => Reply::status(404, "{}"),
    });
    let (view, cx, _fixture) = open(cx, &[]);
    let api = Arc::new(Api::new(&server.url, Some("test".into())));
    view.update(cx, |w, cx| w.navigate_to(w.active_pane, api, "studio/Today".into(), cx));
    settle(cx);
    query(cx, "brief");
    view.read_with(cx, |w, _| {
        let palette = w.command_palette.as_ref().unwrap();
        assert!(palette.error.is_some());
        assert!(matches!(&palette.rows[0].target, Target::File(item) if item.path == "private/Brief.txt"));
        assert!(!palette.can_reveal("private/Brief.txt", &w.pane().api));
    });
    cx.simulate_keystrokes("alt-enter");
    settle(cx);
    assert!(cx.debug_bounds("command-palette").is_some());
    offline.store(false, Ordering::SeqCst);
    click(cx, "palette-row-Retry");
    cx.executor().advance_clock(Duration::from_millis(250));
    settle(cx);
    view.read_with(cx, |w, _| {
        let palette = w.command_palette.as_ref().unwrap();
        assert!(palette.error.is_none(), "{:?}", palette.error);
        assert_eq!(palette.rows.len(), 2);
        assert!(matches!(&palette.rows[1].target, Target::File(item) if item.path == "studio/Brief draft.txt"));
    });
    let lines = server.lines();
    assert_eq!(lines.iter().filter(|line| line.contains("/search?")).count(), 2);
    assert!(lines.iter().all(|line| !line.contains("/list/private") && (!line.contains("/search?") || line.contains("path=studio&"))));
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("new");
    settle(cx);
    view.read_with(cx, |w, _| {
        let rows = &w.command_palette.as_ref().unwrap().rows;
        assert!(rows.iter().any(|row| row.label == "New file" && row.reason.is_none()));
        assert!(rows.iter().any(|row| row.label == "New folder" && row.reason.is_some_and(|s| s.contains("edit"))));
    });
}

#[test]
fn check_selected_server_entries_even_when_their_parent_is_too_large() {
    use crate::search::{Query, Request, Run};

    let server = FakeServer::start(|request| match request.path() {
        "/api/v1/people/my-access" => Reply::json(r#"{"entries":[{"name":"Studio","path":"studio","mountName":"studio","level":"edit","source":"grant","isDir":true,"available":true,"capabilities":{"view":true,"delete":true}}]}"#),
        "/api/v1/search" => Reply::json(r#"{"path":"studio","query":"notes","count":1,"results":[{"name":"notes.txt","path":"studio/big/notes.txt","isDir":false,"size":4}]}"#),
        "/api/v1/files/list/studio/big" => Reply::status(413, "{}"),
        "/api/v1/files" => Reply::json(r#"{"items":[{"name":"notes.txt","path":"studio/big/notes.txt","isDir":false,"size":4}]}"#),
        _ => Reply::status(404, "{}"),
    });
    let api = Arc::new(Api::new(&server.url, Some("test".into())));
    let run = Run::default();
    let query = Query::parse("notes");
    let mut items = api.search(&Request { path: "studio", query: &query, hidden: false, cancel: &run.cancel }, &mut |_| {}).unwrap().0;
    let verify = |items: &[super::FileInfo]| super::access::verify(&api, "studio", Command::Delete, items, None, &run);
    assert_eq!(verify(&items), Ok(()));
    assert!(api.unchanged(&items[0], &api.fingerprint(&items[0]).unwrap()).unwrap());
    items[0].size += 1;
    assert!(verify(&items).unwrap_err().contains("changed"));
    assert!(!api.unchanged(&items[0], &api.fingerprint(&items[0]).unwrap()).unwrap());
    server.with_requests(|requests| {
        assert!(requests.iter().all(|request| !request.path().starts_with("/api/v1/files/list/")));
        let check = requests.iter().find(|request| request.path() == "/api/v1/files").unwrap();
        assert_eq!(check.method, "POST");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&check.body).unwrap(),
            serde_json::json!({"paths": ["studio/big/notes.txt"], "entriesOnly": true}));
    });
}

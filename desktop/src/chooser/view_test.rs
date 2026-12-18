//! The dialog driven through its rendered window on a temporary folder.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use zbus::zvariant::Value;

use super::super::request::{Kind, Request, Response};
use super::Chooser;
use crate::sort::{Sort, SortDir, SortField};
use crate::workspace::parity_test::TestConfig;

struct Fixture {
    root: PathBuf,
    _config: TestConfig,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn nul(path: &std::path::Path) -> Vec<u8> {
    let mut bytes = path.display().to_string().into_bytes();
    bytes.push(0);
    bytes
}

/// A dialog for `kind` opened on a folder holding `files`, sorted by name.
fn open<'a>(
    cx: &'a mut TestAppContext,
    kind: Kind,
    files: &[&str],
    options: Vec<(&str, Value<'static>)>,
) -> (Entity<Chooser>, &'a mut VisualTestContext, async_channel::Receiver<Response>, Fixture) {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("boxbox-chooser-view-{}-{stamp}", std::process::id()));
    let config = TestConfig::new(root.with_extension("config"));
    for file in files {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if file.ends_with('/') {
            std::fs::create_dir_all(&path).unwrap();
        } else {
            std::fs::write(&path, file).unwrap();
        }
    }
    std::fs::create_dir_all(&root).unwrap();
    let mut options: HashMap<String, zbus::zvariant::OwnedValue> = options.into_iter().map(|(key, value)| (key.to_string(), value.try_to_owned().unwrap())).collect();
    options.insert("current_folder".into(), Value::from(nul(&root)).try_to_owned().unwrap());
    let request = Request::parse(kind, "org.example.Test", "", &options).unwrap();
    let (reply, answer) = async_channel::bounded(1);
    cx.update(crate::components::text_field_bind_keys);
    // These run on the real filesystem and system services, whose threads wake the app.
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(|window, cx| Chooser::new(request, reply, window, cx));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|_, app| {
        view.update(app, |chooser, cx| {
            chooser.sort = Sort { field: SortField::Name, dir: SortDir::Asc };
            chooser.refilter(cx);
        })
    });
    cx.run_until_parked();
    (view, cx, answer, Fixture { root, _config: config })
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} must be rendered"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn a_double_click_opens_the_file_under_the_filter(cx: &mut TestAppContext) {
    let text: (String, Vec<(u32, String)>) = ("Text".into(), vec![(0, "*.txt".into())]);
    let (view, cx, answer, fixture) = open(cx, Kind::Open, &["notes.txt", "photo.png", "sub/"], vec![("filters", Value::from(vec![text]))]);
    let names: Vec<String> = view.read_with(cx, |chooser, _| chooser.visible.iter().map(|&index| chooser.items[index].name.clone()).collect());
    assert_eq!(names, vec!["sub", "notes.txt"], "folders, then files the filter allows");
    let row = cx.debug_bounds("chooser-row-1").unwrap();
    cx.simulate_click(row.center(), Modifiers::default());
    let (position, modifiers, button) = (row.center(), Modifiers::default(), gpui::MouseButton::Left);
    cx.simulate_event(gpui::MouseDownEvent { position, modifiers, button, click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { position, modifiers, button, click_count: 2 });
    cx.run_until_parked();
    let response = answer.try_recv().expect("the app was answered");
    assert_eq!(response.code, 0);
    assert_eq!(response.uris, vec![crate::os_clipboard::file_uri(&fixture.root.join("notes.txt"))]);
    assert_eq!(response.filter.map(|filter| filter.name), Some("Text".to_string()));
}

#[gpui::test]
fn saving_over_a_file_asks_first(cx: &mut TestAppContext) {
    let (view, cx, answer, fixture) = open(cx, Kind::Save, &["taken.txt"], vec![("current_name", Value::from("taken.txt"))]);
    click(cx, "chooser-accept");
    assert!(answer.try_recv().is_err(), "nothing is answered before Replace");
    view.read_with(cx, |chooser, _| assert!(chooser.replace.is_some(), "the dialog asks"));
    click(cx, "chooser-accept");
    let response = answer.try_recv().expect("Replace answers");
    assert_eq!(response.uris, vec![crate::os_clipboard::file_uri(&fixture.root.join("taken.txt"))]);
}

#[gpui::test]
fn a_typed_name_saves_in_the_folder(cx: &mut TestAppContext) {
    let (_view, cx, answer, fixture) = open(cx, Kind::Save, &["sub/"], vec![("current_name", Value::from("draft.md"))]);
    // The stem is selected, so typing replaces it and keeps ".md".
    cx.simulate_input("report");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let response = answer.try_recv().expect("Enter in the name saves");
    assert_eq!(response.uris, vec![crate::os_clipboard::file_uri(&fixture.root.join("report.md"))]);
}

#[gpui::test]
fn escape_cancels_and_closing_answers(cx: &mut TestAppContext) {
    let (_view, cx, answer, _fixture) = open(cx, Kind::Open, &["a.txt"], vec![]);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(answer.try_recv().unwrap().code, 1);
}

#[gpui::test]
fn closing_the_window_still_answers(cx: &mut TestAppContext) {
    let (view, cx, answer, _fixture) = open(cx, Kind::Open, &["a.txt"], vec![]);
    let weak = view.downgrade();
    drop(view);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    cx.run_until_parked();
    weak.assert_released();
    assert_eq!(answer.try_recv().unwrap().code, 1);
}

#[gpui::test]
fn a_picture_shows_its_thumbnail_in_the_grid(cx: &mut TestAppContext) {
    let (view, cx, _answer, fixture) = open(cx, Kind::Open, &[], vec![]);
    image::RgbaImage::from_pixel(64, 48, image::Rgba([200, 40, 40, 255])).save(fixture.root.join("red.png")).unwrap();
    view.update(cx, |chooser, cx| {
        chooser.view = crate::pane::ViewMode::Grid;
        let location = chooser.location.clone();
        chooser.open(location, cx);
    });
    let drawn = |cx: &mut VisualTestContext| view.read_with(cx, |chooser, _| chooser.visible.first().and_then(|&index| chooser.thumbnails.get(&chooser.thumbnail_key(&chooser.items[index]))).is_some());
    for _ in 0..100 {
        cx.run_until_parked();
        if drawn(cx) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(drawn(cx), "the tile's thumbnail was rendered");
}

#[gpui::test]
fn server_share_status_updates_as_individual_links_expire(cx: &mut TestAppContext) {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use crate::api::Api;
    use crate::components::{Column, ColumnLayout, Table};
    use crate::share_status::ShareStatus;

    let base = chrono::Utc::now();
    let t1 = base + chrono::Duration::seconds(10);
    let t2 = base + chrono::Duration::seconds(30);
    let t2_ms = t2.timestamp_millis();
    let share = |id: &str, expires_at: &str| {
        format!(
            r#"{{"id":"{id}","token":"tok-{id}","url":"/s/tok-{id}","fileName":"a.txt","path":"media/a.txt","permissions":{{"view":true,"download":false,"upload":false,"delete":false,"manage":false}},"maxUploadBytes":0,"isFolder":false,"createdAt":"2026-12-01T00:00:00Z","expiresAt":"{expires_at}"}}"#
        )
    };
    let shares_body = format!(r#"{{"shares":[{},{}]}}"#, share("s1", &t1.to_rfc3339()), share("s2", &t2.to_rfc3339()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let shares_hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (hits_ref, stop_ref) = (shares_hits.clone(), stop.clone());
    std::thread::spawn(move || {
        while !stop_ref.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else { break };
            if stop_ref.load(Ordering::SeqCst) {
                break;
            }
            let mut request = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            if reader.read_line(&mut request).is_err() {
                continue;
            }
            while reader.read_line(&mut request).is_ok_and(|read| read > 2) {}
            let target = request.split_whitespace().nth(1).unwrap_or("");
            let body = if target.starts_with("/api/v1/shares") {
                hits_ref.fetch_add(1, Ordering::SeqCst);
                shares_body.clone()
            } else {
                r#"{"path":"media","items":[{"name":"a.txt","size":5,"isDir":false,"hidden":false,"modTime":"2026-12-01T00:00:00Z"}]}"#.to_string()
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });

    let (view, cx, _answer, _fixture) = open(cx, Kind::Open, &[], vec![]);
    let api = Arc::new(Api::new(&url, None));
    view.update(cx, |chooser, cx| {
        chooser.columns = ColumnLayout::new(Table::Files).toggled(Table::Files, Column::Shared).toggled(Table::Files, Column::Expiry);
        chooser.open(super::Location::Server { id: "nas".into(), name: "nas".into(), api: api.clone(), path: "media".into() }, cx);
    });
    for _ in 0..200 {
        cx.run_until_parked();
        if view.read_with(cx, |chooser, _| chooser.shares.get("media/a.txt") == Some(&ShareStatus { links: 2, expires_at: Some(t2_ms) })) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    view.read_with(cx, |chooser, _| {
        assert_eq!(chooser.shares.get("media/a.txt"), Some(&ShareStatus { links: 2, expires_at: Some(t2_ms) }));
    });
    let hits = shares_hits.load(Ordering::SeqCst);

    // First link expires while the chooser stays open.
    view.update(cx, |chooser, _| chooser.share_clock_offset_ms += 10_000);
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    view.read_with(cx, |chooser, _| {
        assert_eq!(chooser.shares.get("media/a.txt"), Some(&ShareStatus { links: 1, expires_at: Some(t2_ms) }));
    });
    assert_eq!(shares_hits.load(Ordering::SeqCst), hits);

    // Second link expires: status clears and timer stops.
    view.update(cx, |chooser, _| chooser.share_clock_offset_ms += 20_000);
    cx.executor().advance_clock(Duration::from_secs(20));
    cx.run_until_parked();
    view.read_with(cx, |chooser, _| {
        assert!(chooser.shares.get("media/a.txt").is_none());
        assert!(chooser.share_expiry.is_none());
    });
    assert_eq!(shares_hits.load(Ordering::SeqCst), hits);

    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(url.trim_start_matches("http://"));
}

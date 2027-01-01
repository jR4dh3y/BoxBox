//! Google Drive's own search through the rendered window: typing searches
//! Drive by name and contents, pages follow as the list shows its end, the
//! filters change the query Drive gets, a result previews, opens and copies
//! out as from its folder, and a paired BoxBox server hears none of it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::features_test::{names, open, settle, wait_for_transfers};
use super::google_drive::DriveState;
use super::google_drive_files_test::{landed, quick_look, select};
use super::parity_test::click;
use super::servers::ServerState;
use super::Workspace;
use crate::api::drive::files_test::{entry, listing};
use crate::api::drive::search::{Filters, Kind, Scope};
use crate::google::fake::{FakeServer, Reply};
use crate::google::{Endpoints, SIGN_IN_AGAIN};
use crate::pane::Search;
use crate::settings_state::{DriveConnection, ServerConnection};
use crate::transfer::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};

fn file(id: &str, name: &str, folder: bool, parent: &str) -> String {
    let mime = if folder { "application/vnd.google-apps.folder" } else { "text/plain" };
    format!(r#"{{"id":"{id}","name":"{name}","mimeType":"{mime}","size":"5","modifiedTime":"2026-01-02T03:04:05Z","webViewLink":"https://drive.google.com/file/d/{id}/view","parents":["{parent}"]}}"#)
}

const SEARCH: &str = "(name contains 'report' or fullText contains 'report') and trashed = false";

/// My Drive (`0Aroot`) holds Docs, .secret and a report.txt; Docs holds
/// another report.txt and, on Drive's second page of results, a report plan.
/// A notes.txt is in .secret, and another in Docs on the next page.
fn google(broken: Arc<AtomicUsize>) -> FakeServer {
    FakeServer::start(move |request| {
        let q = request.query("q").unwrap_or_default();
        match (request.path(), request.query("pageToken").as_deref()) {
            ("/drive/v3/about", _) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
            ("/drive/v3/files/root", _) => Reply::json(file("0Aroot", "My Drive", true, "none")),
            ("/drive/v3/files/docs", _) => Reply::json(file("docs", "Docs", true, "0Aroot")),
            ("/drive/v3/files/secret", _) => Reply::json(file("secret", ".secret", true, "0Aroot")),
            ("/drive/v3/files", None) if q.contains("'notes'") => Reply::json(format!(r#"{{"nextPageToken":"n2","files":[{}]}}"#, file("notes-a", "notes.txt", false, "secret"))),
            ("/drive/v3/files", Some("n2")) if q.contains("'notes'") => Reply::json(format!(r#"{{"files":[{}]}}"#, file("notes-b", "notes.txt", false, "docs"))),
            ("/drive/v3/files", _) if q == "'root' in parents and trashed = false" => Reply::json(format!(r#"{{"files":[{},{}]}}"#, file("docs", "Docs", true, "0Aroot"), file("report-b", "report.txt", false, "0Aroot"))),
            ("/drive/v3/files", None) if q.contains("'broken'") && broken.fetch_add(1, Ordering::SeqCst) == 0 => Reply::status(500, r#"{"error":{"code":500,"message":"Backend Error"}}"#),
            ("/drive/v3/files", None) if q.contains("'broken'") => Reply::json(format!(r#"{{"files":[{}]}}"#, file("fixed", "broken.txt", false, "0Aroot"))),
            ("/drive/v3/files", None) if q.contains("'old'") => Reply::json(format!(r#"{{"files":[{}]}}"#, file("old", "old.txt", false, "0Aroot"))),
            ("/drive/v3/files", None) if q.contains("'new'") => Reply::json(format!(r#"{{"files":[{}]}}"#, file("new", "new.txt", false, "0Aroot"))),
            // Only the plain search has a second page.
            ("/drive/v3/files", None) if q.contains("'report'") => Reply::json(format!(
                r#"{{{}"files":[{},{}]}}"#,
                if q == SEARCH { r#""nextPageToken":"p2","# } else { "" },
                file("report-a", "report.txt", false, "docs"),
                file("report-b", "report.txt", false, "0Aroot")
            )),
            ("/drive/v3/files", Some("p2")) if q == SEARCH => Reply::json(format!(r#"{{"files":[{}]}}"#, file("plan", "report plan.txt", false, "docs"))),
            ("/drive/v3/files/report-a", _) => Reply::bytes("text/plain", &b"A bytes"[..]),
            ("/drive/v3/files/report-b", _) => Reply::bytes("text/plain", &b"B bytes"[..]),
            _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
        }
    })
}

fn endpoints(google: &FakeServer) -> Endpoints {
    Endpoints::fake(&google.url)
}

fn paths(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |workspace, _| workspace.pane().items.iter().map(|item| item.path.clone()).collect())
}

/// The `q` of every search Google was sent, oldest first.
fn searches(google: &FakeServer) -> Vec<String> {
    google.with_requests(|requests| {
        requests.iter().filter(|request| request.path() == "/drive/v3/files").filter_map(|request| request.query("q")).filter(|q| q.contains(" contains ")).collect()
    })
}

/// My Drive open in the window, with a paired BoxBox server that records every request.
fn my_drive<'a>(cx: &'a mut TestAppContext, google: &FakeServer, boxbox: &BoxBoxServer) -> (Entity<Workspace>, &'a mut VisualTestContext, super::features_test::Fixture) {
    let (view, cx, fixture) = open(cx, &["a.txt"]);
    let account = DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "id".into() };
    let api = view.update(cx, |workspace, _| {
        workspace.google_drives.config.endpoints = endpoints(google);
        workspace.desktop_settings.connections.push(ServerConnection { id: "nas".into(), name: "nas".into(), url: boxbox.url.clone() });
        workspace.servers.set("nas", ServerState::Ready { api: boxbox.api(), drives: Vec::new() });
        workspace.desktop_settings.google_drives.push(account.clone());
        workspace.google_drives.test_sign_in(&account)
    });
    let drive = api.drives().unwrap().remove(0);
    view.update(cx, |workspace, cx| {
        workspace.google_drives.set("drive-1", DriveState::Ready { api: api.clone(), drive: Some(drive) });
        workspace.navigate_to(workspace.active_pane, api, "my-drive".into(), cx);
    });
    settle(cx);
    (view, cx, fixture)
}

/// Types `text` in the search field and sends it at once with Enter.
pub(super) fn search_for(cx: &mut VisualTestContext, text: &str) {
    let letters: Vec<String> = text.chars().map(String::from).collect();
    cx.simulate_keystrokes(&format!("ctrl-f {} enter", letters.join(" ")));
    settle(cx);
    // The rows on screen ask for the next page, which then comes in.
    settle(cx);
}

#[gpui::test]
fn typing_in_my_drive_searches_google_drive_and_never_the_server(cx: &mut TestAppContext) {
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = google(Arc::default());
    let (view, cx, _fixture) = my_drive(cx, &google, &boxbox);
    assert_eq!(names(&view, cx), ["Docs", "report.txt"]);
    assert!(cx.debug_bounds("search-filter-scope").is_none(), "no filters until a search");

    search_for(cx, "report");
    // Drive's order; two files with one name stay two results, and the second page follows.
    assert_eq!(paths(&view, cx), ["my-drive/docs/report-a", "my-drive/report-b", "my-drive/docs/plan"]);
    assert_eq!(names(&view, cx), ["report.txt", "report.txt", "report plan.txt"]);
    assert_eq!(searches(&google), [SEARCH, SEARCH], "the first page, then the next");
    google.with_requests(|requests| assert!(requests.iter().any(|request| request.query("pageToken").as_deref() == Some("p2"))));
    view.read_with(cx, |workspace, _| {
        let pane = workspace.pane();
        assert!(matches!(pane.search, Search::Done) && pane.more == crate::pane::More::None);
        let location = |index: usize| pane.api.result_location(&pane.path, &pane.items[index].path);
        assert_eq!((location(0), location(1)), ("Docs".to_string(), String::new()), "each says where it is");
    });
    assert!(cx.debug_bounds("search-filter-scope").is_some() && cx.debug_bounds("search-filter-kind").is_some());

    // Each same-named result is itself: its own page in Google Drive, and its own bytes.
    for (index, id, bytes) in [(1, "report-b", "B bytes"), (0, "report-a", "A bytes")] {
        let (api, item) = view.read_with(cx, |workspace, _| (workspace.pane().api.clone(), workspace.pane().items[index].clone()));
        view.update(cx, |workspace, cx| workspace.open_on_web(&api, &item, cx));
        assert_eq!(cx.opened_url(), Some(format!("https://drive.google.com/file/d/{id}/view")));
        let staged = crate::media::prepare_file(&api, &item).unwrap();
        assert_eq!(std::fs::read_to_string(&staged).unwrap(), bytes);
        std::fs::remove_dir_all(staged.parent().unwrap()).unwrap();
    }

    // A type from its chip's menu; Drive gets the type in its query, and × takes it off.
    click(cx, "search-filter-kind");
    settle(cx);
    click(cx, "search-filter-kind-5");
    settle(cx);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().filters.kind, Some(Kind::Pdfs)));
    assert_eq!(searches(&google).last().map(String::as_str), Some("(name contains 'report' or fullText contains 'report') and mimeType = 'application/pdf' and trashed = false"));
    click(cx, "search-filter-kind-clear");
    settle(cx);
    assert_eq!(view.read_with(cx, |workspace, _| workspace.pane().filters), Filters::default());

    // This folder only: My Drive's own items, and Drive is told so.
    click(cx, "search-filter-scope");
    settle(cx);
    click(cx, "search-filter-scope-1");
    settle(cx);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().filters.scope, Scope::ThisFolder));
    assert_eq!(searches(&google).last().map(String::as_str), Some("(name contains 'report' or fullText contains 'report') and 'root' in parents and trashed = false"));

    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
    assert!(google.lines().iter().all(|line| line.starts_with("GET /drive/v3/")), "{:?}", google.lines());
}

/// My Drive holds Docs and Reports, a shortcut to Docs. A search for
/// "report" finds two report.txt files in Docs alike in all but their IDs,
/// the Doc Plan and the shortcut.
fn files_google() -> FakeServer {
    const FOLDER: &str = "application/vnd.google-apps.folder";
    let at = |parent: &str| format!(r#","parents":["{parent}"]"#);
    FakeServer::start(move |request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/about", _) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        ("/drive/v3/files/root", _) => Reply::json(file("0Aroot", "My Drive", true, "none")),
        ("/drive/v3/files/docs", _) => Reply::json(file("docs", "Docs", true, "0Aroot")),
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&[file("docs", "Docs", true, "0Aroot")]),
        ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => listing(&[file("notes", "notes.txt", false, "docs")]),
        ("/drive/v3/files", Some(q)) if q.contains("'report'") => listing(&[
            file("report-a", "report.txt", false, "docs"),
            file("report-b", "report.txt", false, "docs"),
            entry("plan", "Plan", "application/vnd.google-apps.document", &at("0Aroot")),
            entry("s-docs", "Reports", "application/vnd.google-apps.shortcut", &format!(r#","shortcutDetails":{{"targetId":"docs","targetMimeType":"{FOLDER}"}}{}"#, at("0Aroot"))),
        ]),
        ("/drive/v3/files/report-a", _) => Reply::bytes("text/plain", &b"A bytes"[..]),
        ("/drive/v3/files/report-b", _) => Reply::bytes("text/plain", &b"B bytes"[..]),
        ("/drive/v3/files/plan/export", _) if request.query("mimeType").as_deref() == Some("application/pdf") => Reply::bytes("application/pdf", crate::quick_look::pdf::tests::sample(1)),
        _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
    })
}

#[gpui::test]
fn a_search_result_previews_opens_and_copies_out_as_from_its_folder(cx: &mut TestAppContext) {
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = files_google();
    let (view, cx, fixture) = my_drive(cx, &google, &boxbox);
    search_for(cx, "report");
    assert_eq!(paths(&view, cx), ["my-drive/docs/report-a", "my-drive/docs/report-b", "my-drive/plan", "my-drive/s-docs"]);
    // From the search field to the results, as a click on them does.
    view.update_in(cx, |workspace, window, cx| workspace.focus_handle.focus(window, cx));

    // Where each result is, then what tells the same-named ones in Docs apart.
    let notes: Vec<String> = view.read_with(cx, |workspace, _| {
        let pane = workspace.pane();
        pane.items.iter().map(|item| pane.item_note(item).unwrap_or_default()).collect()
    });
    assert!(notes[0].starts_with("Docs · ID …rt-a · "), "{notes:?}");
    assert!(notes[1].starts_with("Docs · ID …rt-b · "), "{notes:?}");
    assert_eq!(notes[2..], ["", ""], "Plan and Reports are in the folder searched, and their names are their own");

    // Quick Look draws the Doc as a PDF Google made.
    assert_eq!(quick_look(&view, cx, "my-drive/plan"), "pdf Plan: 1 pages");
    cx.simulate_keystrokes("escape");

    // The second report.txt is copied, and the shortcut opens its target under its own place.
    select(&view, cx, "my-drive/docs/report-b");
    cx.simulate_keystrokes("ctrl-c");
    select(&view, cx, "my-drive/s-docs");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(names(&view, cx), ["notes.txt"]);
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.pane().path, "my-drive/s-docs");
        assert_eq!(workspace.breadcrumbs(workspace.active_pane).into_iter().map(|crumb| crumb.label).collect::<Vec<_>>(), ["My Drive", "Reports"]);
    });

    // Pasted on this computer, it is the second file's own bytes.
    view.update(cx, |workspace, cx| workspace.navigate_to(workspace.active_pane, workspace.home.api.clone(), "home".into(), cx));
    settle(cx);
    cx.simulate_keystrokes("ctrl-v");
    wait_for_transfers(&view, cx);
    assert_eq!(landed(&view, cx, &fixture.root.join("report.txt")), "B bytes");

    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
    assert!(google.lines().iter().all(|line| line.starts_with("GET /drive/v3/")), "{:?}", google.lines());
}

#[gpui::test]
fn a_failed_search_retries_and_an_answer_for_older_text_is_dropped(cx: &mut TestAppContext) {
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = google(Arc::default());
    let (view, cx, _fixture) = my_drive(cx, &google, &boxbox);

    search_for(cx, "broken");
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.pane().placeholder().unwrap().1, "Could not search Google Drive: Google refused the request: Backend Error");
    });
    click(cx, "search-retry");
    settle(cx);
    assert_eq!(names(&view, cx), ["broken.txt"]);

    // The text changes before the older search is sent: it stops, and Google hears only the newer text.
    view.update(cx, |workspace, cx| {
        let id = workspace.pane().id;
        for text in ["old", "new"] {
            workspace.pane_mut().set_search_input(text.into());
            workspace.run_search(id, cx);
        }
    });
    settle(cx);
    assert_eq!(names(&view, cx), ["new.txt"]);
    let asked = searches(&google);
    assert!(!asked.iter().any(|q| q.contains("'old'")) && asked.iter().any(|q| q.contains("'new'")), "only the newer text was sent: {asked:?}");
    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
}

#[gpui::test]
fn a_result_inside_a_hidden_folder_stays_hidden_and_the_next_page_follows(cx: &mut TestAppContext) {
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = google(Arc::default());
    let (view, cx, _fixture) = my_drive(cx, &google, &boxbox);
    search_for(cx, "notes");
    // The first page holds only the notes in .secret, which hidden files keep out of sight.
    assert_eq!(paths(&view, cx), ["my-drive/docs/notes-b"]);
    assert_eq!(searches(&google).len(), 2, "the next page came at once");
    view.read_with(cx, |workspace, _| {
        let pane = workspace.pane();
        assert!(matches!(pane.search, Search::Done) && pane.more == crate::pane::More::None);
        assert!(pane.placeholder().is_none());
    });
    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
}

#[gpui::test]
fn a_search_google_refuses_signs_the_account_out_and_sends_nothing_more(cx: &mut TestAppContext) {
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    // My Drive lists with the first token; the search's is refused, and so is its renewal.
    let google = FakeServer::start(|request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/about", _) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => Reply::json(format!(r#"{{"files":[{}]}}"#, file("docs", "Docs", true, "0Aroot"))),
        ("/token", _) => Reply::status(400, r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#),
        _ => Reply::status(401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#),
    });
    let (view, cx, _fixture) = my_drive(cx, &google, &boxbox);
    search_for(cx, "report");
    view.read_with(cx, |workspace, _| {
        assert!(matches!(&workspace.pane().search, Search::SignedOut(reason) if reason == SIGN_IN_AGAIN));
        assert_eq!(workspace.pane().placeholder().unwrap().1, SIGN_IN_AGAIN, "it says to sign in again, not that the search failed");
        assert!(matches!(workspace.google_drives.state("drive-1"), Some(DriveState::SignedOut(reason)) if reason == SIGN_IN_AGAIN), "the account is signed out, as after a refused listing");
    });
    assert!(cx.debug_bounds("search-retry").is_none());
    let asked = google.lines().len();
    assert_eq!(google.lines()[asked - 1], "POST /token", "one renewal was tried");

    // Another search fails at once, without asking Google.
    view.update(cx, |workspace, cx| {
        let id = workspace.pane().id;
        workspace.pane_mut().set_search_input("plans".into());
        workspace.run_search(id, cx);
    });
    settle(cx);
    assert!(view.read_with(cx, |workspace, _| matches!(workspace.pane().search, Search::SignedOut(_))));
    assert_eq!(google.lines().len(), asked, "nothing more went to Google");

    // The list offers to sign in again.
    click(cx, "search-sign-in");
    settle(cx);
    view.read_with(cx, |workspace, _| {
        assert!(workspace.settings_open);
        assert_eq!(workspace.settings_panel.error.as_deref(), Some(SIGN_IN_AGAIN));
    });
    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
}

/// Google with pages of results for "notes" that never end: five notes.txt
/// in .secret on each, and with `shown` one more in Docs.
fn hidden_google(shown: bool) -> FakeServer {
    FakeServer::start(move |request| {
        let page: usize = request.query("pageToken").and_then(|token| token.strip_prefix('p')?.parse().ok()).unwrap_or(0);
        match (request.path(), request.query("q").as_deref()) {
            ("/drive/v3/about", _) => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
            ("/drive/v3/files/root", _) => Reply::json(file("0Aroot", "My Drive", true, "none")),
            ("/drive/v3/files/docs", _) => Reply::json(file("docs", "Docs", true, "0Aroot")),
            ("/drive/v3/files/secret", _) => Reply::json(file("secret", ".secret", true, "0Aroot")),
            ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&[file("docs", "Docs", true, "0Aroot")]),
            ("/drive/v3/files", Some(q)) if q.contains("'later'") => match page {
                0 => Reply::json(r#"{"nextPageToken":"p1","files":[]}"#),
                1 => Reply::json(format!(r#"{{"nextPageToken":"p2","files":[{}]}}"#, file("hidden", "later.txt", false, "secret"))),
                _ => listing(&[file("visible", "later.txt", false, "docs")]),
            },
            ("/drive/v3/files", Some(q)) if q.contains("'notes'") => {
                let mut found: Vec<String> = (0..5).map(|index| file(&format!("s{page}-{index}"), "notes.txt", false, "secret")).collect();
                if shown {
                    found.push(file(&format!("d{page}"), "notes.txt", false, "docs"));
                }
                Reply::json(format!(r#"{{"nextPageToken":"p{}","files":[{}]}}"#, page + 1, found.join(",")))
            }
            _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
        }
    })
}

#[gpui::test]
fn command_palette_follows_empty_and_hidden_drive_pages_but_bounds_requests(cx: &mut TestAppContext) {
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = hidden_google(true);
    let (view, cx, _fixture) = my_drive(cx, &google, &boxbox);
    for (query, count, requests) in [("later", 1, 3), ("notes", 4, 7)] {
        cx.simulate_keystrokes("ctrl-k");
        settle(cx);
        cx.simulate_input(query);
        settle(cx);
        cx.executor().advance_clock(std::time::Duration::from_millis(250));
        settle(cx);
        view.read_with(cx, |workspace, _| {
            let palette = workspace.command_palette.as_ref().unwrap();
            assert!(palette.error.is_none());
            assert_eq!(palette.more_files(), query == "notes");
            let files: Vec<_> = palette.rows.iter().filter(|row| row.group == "Files").collect();
            assert_eq!(files.len(), count);
            assert!(files.iter().all(|row| row.detail.ends_with("Docs")));
        });
        assert_eq!(searches(&google).len(), requests);
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
    assert!(boxbox.requests().is_empty());
}

/// Lets rows on screen ask for pages, and the pages come in, until nothing more is asked.
fn settle_pages(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        settle(cx);
    }
}

/// Folder lookups Google was sent.
fn lookups(google: &FakeServer) -> usize {
    google.lines().iter().filter(|line| line.starts_with("GET /drive/v3/files/")).count()
}

#[gpui::test]
fn pages_of_only_hidden_results_stop_after_a_few_and_the_list_offers_more(cx: &mut TestAppContext) {
    const NOTE: &str = "Some results are in hidden folders. Show hidden files to see them, or load more.";
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = hidden_google(false);
    let (view, cx, _fixture) = my_drive(cx, &google, &boxbox);
    search_for(cx, "notes");
    settle_pages(cx);
    assert_eq!(searches(&google).len(), 4, "the first page and three more on their own, then none");
    assert!(paths(&view, cx).is_empty());
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().placeholder().unwrap().1, NOTE));
    assert_eq!(lookups(&google), 2, "My Drive's own ID, and .secret once for the search");

    // Load more results: the page asked for, then three more on their own.
    click(cx, "search-load-more");
    settle_pages(cx);
    assert_eq!(searches(&google).len(), 8);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().placeholder().unwrap().1, NOTE));

    // Show hidden files searches again, and what .secret holds shows.
    click(cx, "search-show-hidden");
    settle_pages(cx);
    let shown = paths(&view, cx);
    assert_eq!(shown.len(), 20, "four pages of five, as each leaves the end of the list in view: {shown:?}");
    assert_eq!(shown[..2], ["my-drive/secret/s0-0", "my-drive/secret/s0-1"]);
    assert_eq!(searches(&google).len(), 12);
    view.read_with(cx, |workspace, _| {
        let pane = workspace.pane();
        assert_eq!(pane.more.paused_note(), Some("Google Drive has more results."));
        assert!(pane.placeholder().is_none());
    });
    assert!(cx.debug_bounds("search-load-more").is_some() && cx.debug_bounds("search-show-hidden").is_none(), "the filter row offers more");
    assert_eq!(lookups(&google), 3, "the new search read .secret again, once");
    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
}

#[gpui::test]
fn pages_with_a_result_or_two_to_show_stop_after_a_few_too(cx: &mut TestAppContext) {
    let boxbox = BoxBoxServer::start(&[], Behaviour::Works);
    let google = hidden_google(true);
    let (view, cx, _fixture) = my_drive(cx, &google, &boxbox);
    search_for(cx, "notes");
    settle_pages(cx);
    // Each page leaves the end of the list in view, so its rows would ask for the next without end.
    assert_eq!(searches(&google).len(), 4);
    assert_eq!(paths(&view, cx), ["my-drive/docs/d0", "my-drive/docs/d1", "my-drive/docs/d2", "my-drive/docs/d3"]);
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().more, crate::pane::More::Paused { next: "p4".into(), hidden: true }));
    assert!(cx.debug_bounds("search-load-more").is_some() && cx.debug_bounds("search-show-hidden").is_some());
    assert_eq!(lookups(&google), 3, "My Drive's own ID, .secret and Docs");

    click(cx, "search-load-more");
    settle_pages(cx);
    assert_eq!(searches(&google).len(), 8);
    assert_eq!(paths(&view, cx).len(), 8);
    assert_eq!(lookups(&google), 3, "the search read its folders once");
    assert!(boxbox.requests().is_empty(), "the BoxBox server heard: {:?}", boxbox.requests());
}

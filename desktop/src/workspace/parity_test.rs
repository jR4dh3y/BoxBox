use super::*;
use std::path::PathBuf;
use gpui::{TestAppContext, VisualTestContext, Modifiers};
#[cfg(target_os = "linux")]
use gpui::MouseButton;

#[cfg(target_os = "linux")]
struct ProbeServer(std::process::Child);

/// Points the settings files at a temporary folder. Tests that render a workspace
/// share the environment, so they take turns.
pub(crate) struct TestConfig {
    previous: Option<std::ffi::OsString>,
    previous_cache: Option<std::ffi::OsString>,
    previous_state: Option<std::ffi::OsString>,
    path: std::path::PathBuf,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl TestConfig {
    /// A profile BoxBox has never run on: no settings file. The settings
    /// paths are fixed by the first test that reads one, so this clears them
    /// where the app reads, not only in `path`.
    pub(crate) fn new(path: std::path::PathBuf) -> Self {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = std::env::var_os("XDG_CONFIG_HOME");
        let previous_cache = std::env::var_os("XDG_CACHE_HOME");
        std::env::set_var("XDG_CONFIG_HOME", &path);
        std::env::set_var("XDG_CACHE_HOME", path.join("cache"));
        let previous_state = std::env::var_os("XDG_STATE_HOME");
        std::env::set_var("XDG_STATE_HOME", path.join("state"));
        for store in [&crate::persist::PREFERENCES, &crate::persist::DESKTOP_SETTINGS, &crate::persist::FOLDER_VIEWS] {
            // Never a real profile's: a read before any test's fixes these paths.
            assert!(store.path().starts_with(std::env::temp_dir()), "{} is not a test's settings file", store.path().display());
            let _ = fs::remove_file(store.path());
        }
        Self { previous, previous_cache, previous_state, path, _turn: turn }
    }
}

impl Drop for TestConfig {
    fn drop(&mut self) {
        match &self.previous {
            Some(previous) => std::env::set_var("XDG_CONFIG_HOME", previous),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
        match &self.previous_cache {
            Some(previous) => std::env::set_var("XDG_CACHE_HOME", previous),
            None => std::env::remove_var("XDG_CACHE_HOME"),
        }
        match &self.previous_state {
            Some(previous) => std::env::set_var("XDG_STATE_HOME", previous),
            None => std::env::remove_var("XDG_STATE_HOME"),
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(target_os = "linux")]
impl Drop for ProbeServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// The same rendered workflow can run against a freshly built Go server instead of local Rust.
#[cfg(target_os = "linux")]
fn fixture_api(fixture: &std::path::Path) -> (Api, Option<ProbeServer>) {
    let Some(binary) = std::env::var_os("BOXBOX_PARITY_SERVER") else {
        return (Api::local_with_root(fixture.to_path_buf()).unwrap(), None);
    };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_dir = fixture.with_extension("server");
    fs::create_dir_all(&server_dir).unwrap();
    let config = server_dir.join("config.yaml");
    fs::write(&config, format!("host: 127.0.0.1\nport: {port}\ndata_dir: {}/data\nrate_limit_rps: 1000\nmount_points:\n  - name: home\n    path: {}\n", server_dir.display(), fixture.display())).unwrap();
    drop(listener);
    let log = fs::File::create(server_dir.join("server.log")).unwrap();
    let mut server = ProbeServer(std::process::Command::new(binary).arg("-dev").arg("-config").arg(config)
        .stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap());
    let api = Api::new(&format!("http://127.0.0.1:{port}"), None);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while api.list("home").is_err() {
        assert!(server.0.try_wait().unwrap().is_none(), "probe server exited; see {}", server_dir.display());
        assert!(std::time::Instant::now() < deadline, "probe server did not start");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    (api, Some(server))
}

pub(super) struct Fixture {
    pub root: PathBuf,
    _config: TestConfig,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Read-only folders made by a test must be writable again to be removed.
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("chmod").arg("-R").arg("u+rwx").arg(&self.root).status();
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A workspace on a fresh folder holding `files` (names ending in `/` are folders),
/// opened at its root.
pub(super) fn open<'a>(cx: &'a mut TestAppContext, files: &[&str]) -> (Entity<Workspace>, &'a mut VisualTestContext, Fixture) {
    open_on(cx, files, TestConfig::new)
}

/// Open a folder with a custom settings profile.
pub(super) fn open_on<'a>(cx: &'a mut TestAppContext, files: &[&str], profile: fn(PathBuf) -> TestConfig) -> (Entity<Workspace>, &'a mut VisualTestContext, Fixture) {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("boxbox-features-{}-{stamp}", std::process::id()));
    let config = profile(root.with_extension("config"));
    for file in files {
        let path = root.join(file);
        if file.ends_with('/') {
            fs::create_dir_all(&path).unwrap();
        } else {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, file.as_bytes()).unwrap();
        }
    }
    fs::create_dir_all(&root).unwrap();
    let api = Api::local_with_root(root.clone()).unwrap();
    cx.update(bind_keys);
    cx.update(crate::components::text_field_bind_keys);
    // These run on the real filesystem and system services, whose threads wake the app.
    cx.executor().allow_parking();
    let (window_root, cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|cx| Workspace::new(startup::Startup::deferred(api, "home"), Fonts { sans: "sans-serif".into(), mono: "monospace".into() }, window, cx));
        crate::root::Root::new(workspace)
    });
    let view = window_root.read_with(cx, |window_root, _| window_root.workspace());
    cx.update(|_, app| {
        view.update(app, |workspace, cx| {
            workspace.preferences = Preferences { default_sort: crate::sort::SortField::Name, default_sort_direction: crate::sort::SortDir::Asc, ..Preferences::default() };
            // The settings file is shared by every test in the process: what another
            // test saved must not reach the panes.
            workspace.apply_preferences(cx);
            workspace.choose_sort(PaneTarget(0), Sort { field: crate::sort::SortField::Name, dir: crate::sort::SortDir::Asc }, cx);
        })
    });
    // Focus events reach their listeners only in an active window.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (view, cx, Fixture { root, _config: config })
}

/// Draws a frame, which is when focus changes reach their listeners, then waits.
pub(super) fn settle(cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(gpui::point(gpui::px(1.), gpui::px(1.)), None, Modifiers::default());
    cx.run_until_parked();
}

pub(super) fn names(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |workspace, _| workspace.pane().items.iter().map(|item| item.name.clone()).collect())
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} must be rendered"));
    cx.simulate_click(bounds.center(), Modifiers::default());
}

#[cfg(windows)]
#[gpui::test]
fn tab_bar_leaves_caption_presses_for_windows(cx: &mut gpui::TestAppContext) {
    use super::{startup, Fonts, Workspace};
    use crate::api::Api;
    use gpui::{point, px, Modifiers, MouseButton};

    let folder = tempfile::tempdir().unwrap();
    let _config = TestConfig::new(folder.path().join("config"));
    let api = Api::local_with_root(folder.path().to_path_buf()).unwrap();
    // These run on the real filesystem and system services, whose threads wake the app.
    cx.executor().allow_parking();
    let (_, cx) = cx.add_window_view(|window, cx| Workspace::new(
        startup::Startup::deferred(api, "home"),
        Fonts { sans: "sans-serif".into(), mono: "monospace".into() },
        window,
        cx,
    ));
    cx.run_until_parked();
    let width = cx.update(|window, _| window.viewport_size().width);
    let top = point(width - px(22.), px(1.));
    cx.simulate_mouse_down(top, MouseButton::Left, Modifiers::default());
    assert!(cx.update(|window, _| window.default_prevented()), "the workspace handles presses outside the caption hitboxes");
    cx.simulate_mouse_up(top, MouseButton::Left, Modifiers::default());
    for offset in [22., 68., 114., 170.] {
        let at = point(width - px(offset), px(20.));
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        assert!(!cx.update(|window, _| window.default_prevented()), "caption press at {offset}px from the right edge was consumed");
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    }
}

// Exercise the real workspace, key routing and filesystem rather than isolated helpers.
#[cfg(target_os = "linux")]
#[gpui::test]
fn desktop_workflow(cx: &mut TestAppContext) {
    let fixture = std::env::temp_dir().join(format!("boxbox-parity-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let _config = TestConfig::new(fixture.with_extension("config"));
    fs::create_dir_all(&fixture).unwrap();
    let (api, server) = fixture_api(&fixture);
    let local = api.is_local();
    cx.update(bind_keys);
    cx.update(crate::components::text_field_bind_keys);
    // These run on the real filesystem and system services, whose threads wake the app.
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(|window, cx| Workspace::new(startup::Startup::deferred(api, "home"), Fonts {
        sans: "sans-serif".into(), mono: "monospace".into(),
    }, window, cx));
    cx.update(|_, app| view.update(app, |workspace, _| {
        workspace.preferences = Preferences::default();
        workspace.desktop_settings = DesktopSettings::default();
    }));
    cx.simulate_keystrokes("ctrl-shift-n p o r t enter");
    cx.run_until_parked();
    assert!(fixture.join("port").is_dir(), "create-folder input must reach the filesystem");
    let folder_row = cx.debug_bounds("row-0-0").unwrap();
    cx.simulate_mouse_down(folder_row.center(), MouseButton::Right, Modifiers::default());
    click(cx, "context-favorite");
    view.read_with(cx, |workspace, _| assert!(workspace.favorites.entries.iter().any(|favorite| favorite.path == "home/port")));
    cx.simulate_mouse_down(folder_row.center(), MouseButton::Right, Modifiers::default());
    click(cx, "context-favorite");
    view.read_with(cx, |workspace, _| assert!(!workspace.favorites.entries.iter().any(|favorite| favorite.path == "home/port")));
    cx.simulate_keystrokes("ctrl-l h o m e / p o r t enter");
    cx.run_until_parked();
    view.read_with(cx, |workspace, _| assert_eq!(workspace.pane().path, "home/port"));
    // The suggested "untitled.txt" has "untitled" selected, so the typed name keeps ".txt".
    cx.simulate_keystrokes("ctrl-shift-e n o t e enter");
    cx.run_until_parked();
    assert!(fixture.join("port/note.txt").is_file());
    if local {
        fs::write(fixture.join("port/outside.txt"), "created outside BoxBox").unwrap();
        cx.update(|_, app| view.update(app, |workspace, cx| workspace.poll_directory_changes(cx)));
        cx.run_until_parked();
        view.read_with(cx, |workspace, _| assert!(workspace.pane().items.iter().any(|item| item.name == "outside.txt"), "external creation must refresh the listing"));
        fs::remove_file(fixture.join("port/outside.txt")).unwrap();
        cx.update(|_, app| view.update(app, |workspace, cx| workspace.poll_directory_changes(cx)));
        cx.run_until_parked();
        view.read_with(cx, |workspace, _| assert!(!workspace.pane().items.iter().any(|item| item.name == "outside.txt"), "external removal must refresh the listing"));
    }
    fs::write(fixture.join("port/note.txt"), "hello").unwrap();
    let row = cx.debug_bounds("row-0-0").expect("created file must render a row");
    cx.simulate_mouse_down(row.center(), MouseButton::Right, Modifiers::default());
    assert!(cx.debug_bounds("file-context-menu").is_some(), "right click must render the menu");
    // The menu opens with its corner at the pointer, so a click there may land on it.
    cx.simulate_click(row.origin + gpui::point(gpui::px(24.), gpui::px(16.)), Modifiers::default());
    view.read_with(cx, |workspace, _| assert!(workspace.context_menu.is_none(), "a click outside must close the menu"));
    cx.simulate_keystrokes("f3");
    view.read_with(cx, |workspace, _| assert_eq!(workspace.split_panes.len(), 1));
    assert!(cx.debug_bounds("browser-pane-0").is_some());
    assert!(cx.debug_bounds("browser-pane-1").is_some(), "split pane must be drawn");
    click(cx, "toggle-split");
    view.read_with(cx, |workspace, _| assert!(workspace.split_panes.is_empty()));
    cx.simulate_keystrokes("f2 ctrl-a r e n a m e d . t x t enter");
    cx.simulate_keystrokes("ctrl-c ctrl-l h o m e enter");
    cx.run_until_parked();
    assert!(fixture.join("port/renamed.txt").is_file());
    cx.simulate_keystrokes("ctrl-shift-n d e s t enter");
    cx.simulate_keystrokes("ctrl-l h o m e / d e s t enter");
    cx.simulate_keystrokes("ctrl-v");
    super::features_test::wait_for_transfers(&view, cx);
    assert_eq!(fs::read_to_string(fixture.join("dest/renamed.txt")).unwrap(), "hello");
    if !local {
        view.update(cx, |workspace, cx| {
            use crate::components::{Column, ColumnLayout, Table};
            let layout = ColumnLayout::new(Table::Files).toggled(Table::Files, Column::Shared).toggled(Table::Files, Column::Expiry);
            workspace.resize_columns(Table::Files, layout, cx);
        });
        let row = cx.debug_bounds("row-0-0").unwrap();
        cx.simulate_mouse_down(row.center(), MouseButton::Right, Modifiers::default());
        click(cx, "context-share");
        view.read_with(cx, |workspace, app| {
            assert!(matches!(&workspace.settings_panel.dialog, Some(crate::settings_state::SettingsDialog::CreateShare { .. })));
            assert_eq!(workspace.settings_field(crate::ui::SettingsField::First).read(app).text(), "home/dest/renamed.txt");
        });
        click(cx, "settings-share-create-confirm");
        cx.run_until_parked();
        view.read_with(cx, |workspace, _| {
            assert!(workspace.settings_panel.error.is_none(), "share creation failed: {:?}", workspace.settings_panel.error);
            assert_eq!(workspace.active_api().list_shares().unwrap().len(), 1);
            let status = workspace.pane().share_status("home/dest/renamed.txt");
            assert_eq!(status, Some(&crate::share_status::ShareStatus { links: 1, expires_at: None }), "the share columns must see the new link");
        });
        let share_id = view.read_with(cx, |workspace, _| workspace.active_api().list_shares().unwrap()[0].id.clone());
        // GPUI's test selector API requires a static string, including server-generated IDs.
        let selector = Box::leak(format!("share-revoke-{share_id}").into_boxed_str());
        let revoke = cx.debug_bounds(selector).expect("share revoke action must render");
        cx.simulate_click(revoke.center(), Modifiers::default());
        click(cx, "settings-share-revoke-confirm");
        cx.run_until_parked();
        view.read_with(cx, |workspace, _| {
            assert!(workspace.active_api().list_shares().unwrap().is_empty());
            assert!(workspace.pane().share_status("home/dest/renamed.txt").is_none(), "a revoked link must leave the share columns");
        });
        cx.simulate_keystrokes("escape");
    }
    cx.simulate_keystrokes("down delete");
    // Only a server, which has no Trash, asks: it deletes for good.
    if !local {
        click(cx, "confirm-accept");
    }
    cx.run_until_parked();
    assert!(!fixture.join("dest/renamed.txt").exists());
    if local {
        click(cx, "sidebar-trash");
        cx.run_until_parked();
        click(cx, "trash-row-renamed.txt");
        click(cx, "restore-trash");
        cx.run_until_parked();
        assert_eq!(fs::read_to_string(fixture.join("dest/renamed.txt")).unwrap(), "hello");
        cx.simulate_keystrokes("alt-left");
    }
    // Exercise the async decoder, persistence, fit and removal. The GPUI test platform has no file picker.

    let wallpaper = fixture.join("wallpaper.png");
    image::RgbImage::from_fn(96, 64, |x, _| if x < 48 { image::Rgb([200, 20, 30]) } else { image::Rgb([20, 30, 200]) }).save(&wallpaper).unwrap();
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "settings-appearance");
    cx.update(|_, app| view.update(app, |workspace, cx| workspace.install_wallpaper(wallpaper, cx)));
    cx.run_until_parked();
    view.read_with(cx, |workspace, _| assert!(workspace.has_wallpaper()));
    assert!(DesktopSettings::load().wallpaper.is_some(), "wallpaper choice must survive restart");
    // Accent: switch the source to Custom, then type a colour into the field.
    click(cx, "accent-source");
    click(cx, "accent-source-1");
    click(cx, "accent-color-input");
    cx.simulate_keystrokes("1 2 a b c d");
    view.read_with(cx, |workspace, _| assert_eq!(workspace.accent_hex(), 0x12abcd));
    click(cx, "setting-wallpaper-fit");
    click(cx, "setting-wallpaper-fit-1");
    view.read_with(cx, |workspace, _| assert_eq!(workspace.desktop_settings.wallpaper_fit, crate::settings_state::WallpaperFit::Fit));
    click(cx, "setting-frost");
    click(cx, "setting-tint");
    view.read_with(cx, |workspace, _| {
        assert!(workspace.preferences.frosted_glass);
        assert!(workspace.preferences.wallpaper_tint);
    });
    click(cx, "setting-background");
    click(cx, "setting-background-0");
    view.read_with(cx, |workspace, _| assert!(!workspace.has_wallpaper()));
    assert!(DesktopSettings::load().wallpaper.is_none());
    // Settings blocks the folder's keys behind it, so close it first.
    click(cx, "close-settings");
    view.read_with(cx, |workspace, _| assert!(!workspace.settings_open));
    cx.simulate_keystrokes("ctrl-t ctrl-tab");
    view.read_with(cx, |workspace, _| assert_eq!(workspace.active_tab, 0));
    cx.simulate_keystrokes("ctrl-shift-tab");
    view.read_with(cx, |workspace, _| assert_eq!(workspace.active_tab, 1));
    cx.simulate_keystrokes("ctrl-w ctrl-shift-o");
    view.read_with(cx, |workspace, _| assert!(workspace.settings_section == SettingsSection::Connections));
    click(cx, "settings-appearance");
    cx.update(|_, app| view.update(app, |workspace, _| {
        workspace.desktop_settings.connections.push(crate::settings_state::ServerConnection {
            id: "kept".into(), name: "Kept server".into(), url: "http://127.0.0.1:1234".into(),
        });
    }));
    click(cx, "settings-reset-button");
    click(cx, "confirm-cancel");
    cx.run_until_parked();
    view.read_with(cx, |workspace, _| assert_eq!(workspace.accent_hex(), 0x12abcd));
    click(cx, "settings-reset-button");
    click(cx, "confirm-accept");
    cx.run_until_parked();
    view.read_with(cx, |workspace, _| {
        assert_eq!(workspace.desktop_settings.connections.len(), 1, "reset must preserve saved servers");
        assert!(workspace.desktop_settings.custom_accent.is_none());
        assert!(workspace.favorites.entries.is_empty());
    });
    // The settings file is shared by the tests in a process: the kept server
    // would be the first sidebar row of the next one.
    cx.update(|_, app| view.update(app, |workspace, cx| {
        workspace.desktop_settings.connections.clear();
        workspace.save_desktop_settings(cx);
    }));
    cx.run_until_parked();
    drop(server);
    fs::remove_dir_all(&fixture).unwrap();
    if !local { fs::remove_dir_all(fixture.with_extension("server")).unwrap(); }
}

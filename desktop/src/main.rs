#![cfg_attr(all(windows, not(debug_assertions), not(test)), windows_subsystem = "windows")]

//! Native BoxBox desktop with direct local filesystem access, remote HTTP
//! connections, and Google Drive and S3-compatible buckets reached from this
//! computer.

mod api;
mod assets;
mod catalog;
#[cfg(target_os = "linux")]
mod chooser;
mod cli;
mod clipboard;
mod components;
mod emblems;
mod devices;
#[cfg(target_os = "linux")]
mod filemanager1;
mod gallery;
#[cfg_attr(windows, path = "windows/instance.rs")]
mod instance;
mod drag_out;
mod file_icons;
mod format;
mod gestures;
mod google;
mod transfer;
mod heap;
#[cfg(target_os = "linux")]
mod icon_theme;
mod local;
#[cfg_attr(windows, path = "windows/launch.rs")]
mod launch;
#[cfg(target_os = "linux")]
mod custom_actions;
#[cfg(target_os = "linux")]
mod associations;
mod media;
#[cfg(target_os = "linux")]
mod open_with;
#[cfg_attr(windows, path = "windows/clipboard.rs")]
mod os_clipboard;
#[cfg(target_os = "linux")]
mod package_icons;
#[cfg(target_os = "linux")]
mod sandbox;
mod pane;
mod progress;
#[cfg(target_os = "linux")]
mod render_gpu;
mod persist;
mod profile;
mod helper;
mod library;
mod quick_look;
mod rclone;
mod rename;
mod root;
mod s3;
mod search;
mod share_status;
mod shelf;
#[cfg_attr(windows, path = "windows/secrets.rs")]
mod secrets;
#[cfg(windows)]
mod windows;
mod sort;
mod theme;
mod thumbnail_queue;
mod ui;
mod workspace;
mod settings_state;
mod system_fonts;

use gpui::{
    point, px, size, App, AppContext, Bounds, SharedString, TitlebarOptions,
    WindowBounds, WindowDecorations, WindowOptions,
};

use crate::api::Api;
use crate::workspace::Workspace;

fn main() {
    helper::dispatch();
    #[cfg(windows)]
    local::thumbnails::dispatch_worker();
    let (initial_path, gallery) = match cli::parse(std::env::args_os().skip(1)) {
        Ok(cli::Command::Open(path)) => (path, false),
        Ok(cli::Command::Gallery) => (String::new(), true),
        #[cfg(target_os = "linux")]
        Ok(cli::Command::Portal) => {
            env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
            #[cfg(target_os = "linux")]
            render_gpu::follow_compositor();
            chooser::run(system_fonts::resolve().sans);
            return;
        }
        #[cfg(target_os = "linux")]
        Ok(cli::Command::SetPicker(enable)) => {
            let result = match enable {
                true => chooser::routing::enable(),
                false => chooser::routing::disable(),
            };
            match result {
                Ok(path) if enable => println!("Open and Save dialogs now use BoxBox ({}).", path.display()),
                Ok(path) => println!("Open and Save dialogs are back to the previous choice ({}).", path.display()),
                Err(error) => {
                    eprintln!("boxbox: {error:#}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Ok(cli::Command::Help) => {
            print!("{}", cli::USAGE);
            return;
        }
        Ok(cli::Command::Version) => {
            println!("boxbox {}", env!("BOXBOX_VERSION"));
            return;
        }
        Ok(cli::Command::ProfileSummary(trace)) => {
            if let Err(error) = profile::summary::run(&trace) {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
            return;
        }
        Err(cli::Error(message)) => {
            eprintln!("boxbox: {message}\nTry 'boxbox --help'.");
            std::process::exit(2);
        }
    };
    profile::init();
    // Claim single-instance ownership before initializing logging, Vulkan, or
    // fontconfig so a forwarded second launch exits immediately.
    let claimed = if gallery {
        None
    } else {
        let _span = profile::span("single-instance claim");
        Some(instance::claim(&initial_path))
    };
    if let Some(Ok(instance::Instance::Forwarded)) = claimed {
        return;
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    // Sets environment variables, so it runs before any background thread starts.
    #[cfg(target_os = "linux")]
    {
        let _span = profile::span("follow compositor GPU");
        render_gpu::follow_compositor();
        gpui_renderer_wgpu::prewarm_vulkan();
    }
    // Overlaps GPUI's own start-up; the window needs the result only once it opens.
    let fonts = std::thread::Builder::new().name("fonts".into()).spawn(system_fonts::resolve).expect("cannot start a thread");
    let token = std::env::var("BOXBOX_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    let api = match std::env::var("BOXBOX_URL") {
        Ok(base) => Ok(Api::new(&base, token)),
        Err(std::env::VarError::NotPresent) => match std::env::var_os("BOXBOX_ROOT") {
            Some(root) => Api::local_with_root(root.into()),
            None => Api::local(),
        },
        Err(std::env::VarError::NotUnicode(_)) => {
            eprintln!("BOXBOX_URL must be valid UTF-8");
            std::process::exit(1);
        }
    }
    .unwrap_or_else(|error| {
        eprintln!("Could not open local files: {error:#}");
        std::process::exit(1);
    });
    if gallery {
        run_gallery(fonts.join().expect("font lookup panicked").sans);
        return;
    }
    let launches = match claimed {
        Some(Ok(instance::Instance::Primary(launches, sender))) => {
            // "Show in folder" from other apps, when no other file manager answers it.
            #[cfg(windows)]
            drop(sender);
            #[cfg(target_os = "linux")]
            std::thread::Builder::new()
                .name("filemanager1".into())
                .spawn(move || match filemanager1::serve(sender) {
                    Ok(Some(_connection)) => loop {
                        std::thread::park();
                    },
                    Ok(None) => log::info!("Another file manager answers org.freedesktop.FileManager1"),
                    Err(error) => log::warn!("Could not serve org.freedesktop.FileManager1: {error:#}"),
                })
                .ok();
            Some(launches)
        }
        Some(Err(error)) => {
            log::warn!("Running without single-instance handoff: {error:#}");
            None
        }
        _ => None,
    };

    // Reads the launch folder and drives during GPUI's start-up, ready for the first frame.
    let start = workspace::startup::Startup::prefetch(api, &initial_path);
    let platform_init = profile::span("GPUI platform init");
    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            drop(platform_init);
            let span = profile::span("open window");
            let fonts = fonts.join().expect("font lookup panicked");
            workspace::bind_keys(cx);
            cx.set_global(components::UiFont(fonts.sans.clone()));
            components::text_field_bind_keys(cx);
            // If background Vulkan init is still running, use the idle UI thread
            // for lightweight icon decompression and primary UI font loading.
            #[cfg(target_os = "linux")]
            if !gpui_renderer_wgpu::is_vulkan_prewarm_done() {
                assets::warm_icons();
                let _ = cx.text_system().resolve_font(&gpui::Font {
                    family: fonts.sans.clone(),
                    weight: gpui::FontWeight::NORMAL,
                    ..Default::default()
                });
            }
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("BoxBox".into()),
                        appears_transparent: start.integrates_window_controls(),
                        traffic_light_position: Some(point(px(9.), px(9.))),
                    }),
                    app_id: Some("dev.radhey.BoxBox".into()),
                    window_min_size: Some(size(px(640.), px(400.))),
                    window_background: start.window_background(),
                    window_decorations: Some(WindowDecorations::Server),
                    ..Default::default()
                },
                |window, cx| {
                    #[cfg(windows)]
                    windows::live_resize::install(window);
                    #[cfg(windows)]
                    windows::context_menu::warm();
                    drag_out::init(window, cx);
                    let workspace = cx.new(|cx| {
                        let _span = profile::span("Workspace::new");
                        let mut workspace = Workspace::new(start, fonts, window, cx);
                        if let Some(launches) = launches {
                            workspace.receive_launches(launches, window, cx);
                        }
                        workspace
                    });
                    cx.new(|_| root::Root::new(workspace))
                },
            );
            show(opening, "BoxBox", Some(span), cx);
        });
}

/// Brings the window GPUI opens forward, or ends the app when it cannot open one.
/// `span` ends once the window is open, since GPUI opens it later.
fn show<V: 'static>(opening: gpui::Task<anyhow::Result<gpui::WindowHandle<V>>>, name: &'static str, span: Option<profile::Span>, cx: &mut App) {
    cx.spawn(async move |cx| match opening.await {
        Ok(_) => {
            drop(span);
            cx.update(|cx| cx.activate(true));
        }
        Err(error) => {
            eprintln!("boxbox: could not open the {name} window: {error:#}");
            std::process::exit(1);
        }
    })
    .detach();
}

/// The component gallery, at the manifest's size, for comparison with the web app.
fn run_gallery(font: SharedString) {
    let manifest = gallery::manifest();
    gpui_platform::application().with_assets(assets::Assets).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(manifest.width), px(manifest.height)), cx);
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some("boxbox-gallery".into()),
                window_decorations: Some(WindowDecorations::Server),
                ..Default::default()
            },
            |_, cx| cx.new(|_| gallery::Gallery::new(font)),
        );
        show(opening, "gallery", None, cx);
    });
}

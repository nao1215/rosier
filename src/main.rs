//! rosier: a fast viewer for large picture and video libraries.

mod ai_meta;
mod anim;
mod app;
mod archive;
mod artcnn;
mod assets;
#[cfg(feature = "devtools")]
mod bench;
mod board;
mod board_files;
mod book;
mod by_path;
mod bytes;
mod camera;
mod cli;
mod clip_text;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod color_scheme;
mod comic_info;
mod command;
mod contents;
#[cfg(test)]
mod corrupt_tests;
mod crop;
mod db;
mod decoder;
mod desktop;
mod dirs;
mod disk;
mod edit_text;
mod entries;
mod exif_block;
mod exts;
mod fan;
mod files;
mod filters;
mod folder_colors;
mod formats;
mod frames;
mod glass;
#[cfg(target_os = "linux")]
mod graphics;
mod grid;
mod heif;
mod i18n;
mod icc;
mod jobs;
mod jpeg_parts;
mod jxl;
mod keys;
mod layered;
mod library;
mod licenses;
mod linear;
mod lock;
mod loose_page;
mod media;
mod memory;
mod meta;
mod motion;
mod mpv;
mod open_book;
#[cfg(feature = "devtools")]
mod optrace;
mod orient;
mod page_shift;
mod pane;
mod picture;
mod pip;
mod pixels;
mod pngfast;
mod pngscale;
mod pointer;
mod prefs;
mod privacy;
mod query;
mod queue;
mod rarset;
mod recent;
mod reel;
mod render_images;
mod resize;
mod saved;
mod scenes;
mod search;
mod session;
mod solid;
mod sphere;
mod stacks;
mod strip;
mod tags;
#[cfg(test)]
mod test_dir;
#[cfg(test)]
mod test_tiff;
mod theme;
mod thumb;
mod thumbcache;
mod thumbpool;
mod tiffrows;
mod tones;
mod turbo;
mod turn;
mod turns;
mod ui;
mod ui_app_menu;
mod ui_board;
mod ui_board_list;
mod ui_browse;
mod ui_controls;
mod ui_filmstrip;
mod ui_filter;
mod ui_help;
mod ui_lock;
mod ui_menus;
mod ui_note;
mod ui_onboard;
mod ui_recent;
mod ui_remove;
mod ui_saved;
mod ui_scenes;
mod ui_scrollbar;
mod ui_secret;
mod ui_settings;
mod ui_sidebar;
mod ui_split;
mod ui_tags;
#[cfg(test)]
mod ui_tests;
mod video;
mod viewer;
#[cfg(feature = "devtools")]
mod vtrace;
mod watch;
mod xml;

use std::path::PathBuf;

use gpui::{App, Bounds, CursorHideMode, WindowBounds, WindowOptions, prelude::*, px, size};

use app::Rosier;

// Many threads decode images at once; glibc's per-thread arenas kept ~1 GB
// after a cold scroll through big PNGs. mimalloc hands memory back.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// What the command line asks for. Parsing stays ahead of all GUI startup.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help(Option<String>),
    Version,
    InstallDesktop,
    Cli(cli::Command),
    #[cfg(feature = "devtools")]
    Bench(String, Vec<String>),
    Open(Vec<PathBuf>),
}

fn parse_args(args: Vec<std::ffi::OsString>) -> anyhow::Result<Command> {
    let first = args.first().and_then(|s| s.to_str());
    match first {
        Some("-h" | "--help") if args.len() == 1 => return Ok(Command::Help(None)),
        Some("-V" | "--version") if args.len() == 1 => return Ok(Command::Version),
        Some(name) if cli::COMMANDS.contains(&name) => {
            if args.len() == 2 && matches!(args[1].to_str(), Some("-h" | "--help")) {
                return Ok(Command::Help(Some(name.into())));
            }
            let command = cli::parse(name, &args[1..])?;
            return Ok(if name == "install-desktop" { Command::InstallDesktop } else { Command::Cli(command) });
        }
        #[cfg(feature = "devtools")]
        Some(name) if bench::COMMANDS.contains(&name) => {
            return Ok(Command::Bench(
                name.into(),
                args[1..].iter().map(|s| s.to_string_lossy().into_owned()).collect(),
            ));
        }
        _ => {}
    }
    let mut literal = false;
    let mut paths = Vec::new();
    for arg in args {
        if !literal && arg == "--" {
            literal = true;
            continue;
        }
        if !literal && arg.as_encoded_bytes().starts_with(b"-") {
            return Err(cli::argument(format!("unknown option: {arg:?}")));
        }
        let path = PathBuf::from(arg);
        if !literal && paths.is_empty() && path.components().count() == 1 && !path.exists() {
            return Err(cli::argument(format!("unknown command or path: {path:?}; use ./PATH to open a path")));
        }
        paths.push(path);
    }
    Ok(Command::Open(paths))
}

/// Closes the console window Windows opened for the viewer.
///
/// rosier.exe is a console program so that the CLI commands print to the shell.
/// Started from Explorer or the Start menu, Windows gives it a console of its
/// own, which stayed open next to the viewer window. When rosier is the only
/// process on the console, the console is its own and is let go. Started from a
/// shell, the shell is on it too, and log output keeps going there.
fn close_own_console() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
            fn FreeConsole() -> i32;
            fn SetStdHandle(which: u32, handle: *mut std::ffi::c_void) -> i32;
        }
        // STD_INPUT_HANDLE, STD_OUTPUT_HANDLE and STD_ERROR_HANDLE (-10, -11, -12).
        const STD_HANDLES: [u32; 3] = [0xFFFF_FFF6, 0xFFFF_FFF5, 0xFFFF_FFF4];
        let mut pids = [0_u32; 2];
        // SAFETY: the buffer holds as many ids as the count passed.
        let attached = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), 2) };
        if attached == 1 {
            // SAFETY: FreeConsole only detaches this process from its console.
            unsafe {
                FreeConsole();
            }
            // FreeConsole closes the console's handles but leaves their values
            // as the standard handles, and Windows can give a value out again
            // for a file opened later. With no handle, Rust's stdio drops what
            // eprintln! and the log write.
            for which in STD_HANDLES {
                // SAFETY: a null handle is a valid value for a standard handle.
                unsafe {
                    SetStdHandle(which, std::ptr::null_mut());
                }
            }
        }
    }
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == mpv::helper::ARG {
        return if mpv::helper::run().is_ok() {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        };
    }
    env_logger::init();
    #[cfg(target_os = "linux")]
    graphics::prefer_gl_without_gpu();
    // Argument errors in JSON mode still produce one JSON value.
    let json = matches!(args.first().and_then(|s| s.to_str()), Some("list" | "scan" | "info"))
        && args.iter().skip(1).take_while(|s| *s != "--").any(|s| s == "--json");
    match start(args) {
        Ok(code) => code.into(),
        Err(error) => cli::report_error(&error, json).into(),
    }
}

fn start(args: Vec<std::ffi::OsString>) -> anyhow::Result<u8> {
    let initial = match parse_args(args)? {
        Command::Help(name) => {
            print!("{}", cli::help(name.as_deref()));
            return Ok(0);
        }
        Command::Version => {
            println!("rosier {}", env!("CARGO_PKG_VERSION"));
            return Ok(0);
        }
        Command::InstallDesktop => {
            for p in desktop::install()? {
                println!("installed {}", p.display());
            }
            return Ok(0);
        }
        #[cfg(feature = "devtools")]
        Command::Bench(cmd, args) => {
            optrace::init()?;
            memory::trim();
            return bench::run_command(&cmd, args).map(|()| 0);
        }
        Command::Cli(command) => return Ok(cli::run(&command)),
        Command::Open(folders) => folders,
    };
    close_own_console();
    let db_path = cli::viewer_database_path();
    let _db_lock = cli::viewer_lock(&db_path);
    #[cfg(feature = "devtools")]
    optrace::init()?;
    memory::trim();
    #[cfg(target_os = "linux")]
    let vulkan = graphics::look_for_vulkan();

    // Before gpui starts: its window takes about as long as the decode.
    let mut early = viewer::Early::start(&initial, &db_path);
    i18n::init(std::fs::read_to_string(dirs::lang_file(&db_path)).ok().as_deref());
    // The menu entry's program is gone (moved or deleted): point it here.
    std::thread::spawn(desktop::refresh);
    std::thread::spawn(|| {
        thumb::remove_old_cache();
        loose_page::forget_left();
    });
    let platform = gpui_platform::current_platform(false);
    // By default gpui leaves the app running on macOS after its last window
    // closes, with no way to open one again.
    let app = gpui::Application::with_platform(platform.clone())
        .with_assets(assets::Assets)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed);
    // The Finder's "Open With" and a drop on the Dock icon. macOS hands the files
    // over as a start goes on, or later to the rosier that runs.
    let (tell_given, given) = async_channel::unbounded();
    app.on_open_urls(move |urls| {
        let _ = tell_given.try_send(urls.iter().filter_map(|url| desktop::path_of_url(url)).collect::<Vec<_>>());
    });
    app.run(move |cx: &mut App| {
        let mut initial = initial;
        while let Ok(files) = given.try_recv() {
            initial.extend(files);
        }
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        color_scheme::watch(cx);
        pointer::init(platform, cx);
        ui_app_menu::init(cx);
        cx.set_cursor_hide_mode(CursorHideMode::Never);
        let bounds = Bounds::centered(None, size(px(1440.0), px(920.0)), cx);
        #[cfg(target_os = "linux")]
        let hidden_gl = vulkan.hide_gl();
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(ui::titlebar_options()),
                window_decorations: Some(ui::decorations()),
                app_id: Some("rosier".into()),
                window_background: if theme::glass_window() {
                    gpui::WindowBackgroundAppearance::Blurred
                } else {
                    gpui::WindowBackgroundAppearance::Opaque
                },
                ..Default::default()
            },
            move |window, cx| {
                // gpui's Wayland windows leave out the title given above, so
                // the task bar showed none.
                window.set_window_title(i18n::t("app.title"));
                let handle = window.window_handle();
                let view = cx.new(|cx| {
                    let mut r = Rosier::new(db_path.clone(), initial.clone(), early.take(), cx);
                    r.window.main_window = Some(handle);
                    r.follow_window(window, cx);
                    // On Linux and FreeBSD, color_scheme reports the desktop's changes.
                    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
                    cx.observe_window_appearance(window, |r, _, cx| r.system_scheme_changed(cx)).detach();
                    r
                });
                let opens = view.downgrade();
                cx.spawn(async move |cx| {
                    while let Ok(files) = given.recv().await {
                        if opens.update(cx, |r, cx| r.open_given(&files, cx)).is_err() {
                            break;
                        }
                    }
                })
                .detach();
                pip::closes_with(&view, window, cx);
                let focus = view.read(cx).window.focus.clone();
                window.focus(&focus, cx);
                #[cfg(feature = "devtools")]
                app::report_busy(&view, cx);
                #[cfg(feature = "devtools")]
                optrace::attach(cx);
                view
            },
        );
        cx.spawn(async move |_| {
            let opened = opening.await;
            #[cfg(target_os = "linux")]
            hidden_gl.show_again(opened.is_ok());
            opened.expect("open window");
        })
        .detach();
        cx.activate(true);
    });
    Ok(0)
}

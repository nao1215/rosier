//! rosier: a fast viewer for large picture and video libraries.

mod app;
mod assets;
#[cfg(feature = "devtools")]
mod bench;
mod board;
mod board_files;
mod boards;
mod browser;
mod cli;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod color_scheme;
mod command;
#[cfg(test)]
mod corrupt_tests;
mod db;
mod desktop;
mod dirs;
mod disk;
mod edit_text;
mod entries;
mod fan;
mod features;
mod filters;
mod flows;
mod folder_colors;
mod frames;
#[cfg(target_os = "linux")]
mod graphics;
mod grid;
mod home;
mod i18n;
mod ingest;
mod input;
mod jobs;
mod keys;
mod library;
mod licenses;
mod lists;
mod lock;
mod names;
mod navigation;
mod note;
mod open_book;
#[cfg(feature = "devtools")]
mod optrace;
mod page_shift;
mod pane;
mod pictures;
mod pip;
mod pointer;
mod prefs;
mod privacy;
mod private_mode;
mod probe;
mod prompts;
#[cfg(test)]
mod proofs;
mod query;
mod queue;
mod recent;
mod record;
mod reel;
mod render_images;
mod saved;
mod saver;
mod scene_lists;
mod scenes;
mod search;
mod session;
mod shell;
mod stacks;
mod stars;
mod strip;
mod tagging;
mod tags;
mod theme;
mod thumb;
mod thumbcache;
mod thumbpool;
mod turns;
mod ui;
mod ui_app_menu;
mod ui_note;
mod ui_onboard;
mod ui_scrollbar;
mod ui_secret;
#[cfg(test)]
mod ui_tests;
mod undo;
mod viewer;
mod watch;
mod window;

use std::path::PathBuf;

use gpui::{App, Bounds, CursorHideMode, WindowOptions, prelude::*};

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
#[cfg_attr(windows, expect(unsafe_code, reason = "calls of kernel32"))]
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
    if args.len() == 1 && args[0] == rosier_media::mpv::helper::ARG {
        return if rosier_media::mpv::helper::run().is_ok() {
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
            rosier_media::memory::trim();
            return bench::run_command(&cmd, args).map(|()| 0);
        }
        Command::Cli(command) => return Ok(cli::run(&command)),
        Command::Open(folders) => folders,
    };
    close_own_console();
    let home = home::Home::at(cli::viewer_database_path());
    let db_path = home.db().to_path_buf();
    // A new library is made beside the start, as the first picture is read and the window opens
    // (see `first_run_in_background`).
    match db_path.try_exists() {
        // Only a library of a newer rosier stops the start, before anything is written beside it.
        // One that cannot be read says so in the window, which still shows what it was given.
        Ok(true) => {
            if let Err(e) = db::check_version(&db_path) {
                if e.downcast_ref::<rosier_store::Unsupported>().is_some() {
                    return Err(e);
                }
                eprintln!("rosier: reading the library at {}: {e:#}", db_path.display());
            }
        }
        Ok(false) => db::first_run_in_background(&db_path)?,
        // Its folder cannot be looked into: the same, the window says why the library is empty.
        Err(e) => eprintln!("rosier: looking for the library at {}: {e:#}", db_path.display()),
    }
    // The lock forgets what a killed private session left before Early reads the turns.
    let _db_lock = cli::viewer_lock(&db_path);
    #[cfg(feature = "devtools")]
    optrace::init()?;
    rosier_media::memory::trim();
    #[cfg(target_os = "linux")]
    let vulkan = graphics::look_for_vulkan();

    // Before gpui starts: its window takes about as long as the decode.
    let mut early = viewer::Early::start(&initial, &db_path);
    // Where the window was is needed before it opens, long before the rest of the session.
    let last_window = std::fs::read_to_string(home.session()).ok().and_then(|t| session::last_window(&t));
    i18n::init(std::fs::read_to_string(home.lang()).ok().as_deref());
    // The menu entry's program is gone (moved or deleted): point it here.
    std::thread::spawn(desktop::refresh);
    std::thread::spawn(|| {
        thumb::remove_old_cache();
        rosier_media::loose_page::forget_left();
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
        let screens: Vec<_> =
            cx.displays().iter().map(|d| (d.bounds(), d.id(), d.uuid().ok().map(|id| id.to_string()))).collect();
        let main = cx.primary_display().map(|d| d.bounds().size);
        let (window_bounds, display_id) =
            window::opening(last_window.as_ref(), &screens, main, |s| Bounds::centered(None, s, cx));
        #[cfg(target_os = "linux")]
        let hidden_gl = vulkan.hide_gl();
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(window_bounds),
                display_id,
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
                    r.window.opened_as(handle);
                    crate::browser::follow_window(window, cx);
                    // On Linux and FreeBSD, color_scheme reports the desktop's changes.
                    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
                    cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
                    r
                });
                let opens = view.downgrade();
                cx.spawn(async move |cx| {
                    while let Ok(files) = given.recv().await {
                        if opens
                            .update(cx, |r, cx| {
                                crate::app::open_given(r, &files, cx);
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
                pip::closes_with(&view, window, cx);
                let focus = view.read(cx).window.focus().clone();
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
            #[expect(clippy::expect_used, reason = "without a window there is nothing to go on with")]
            opened.expect("open window");
        })
        .detach();
        cx.activate(true);
    });
    // On macOS quitting ends the process without coming back here, so the total is told on
    // Linux and Windows only. Each wait at quit is told everywhere.
    #[cfg(feature = "devtools")]
    if let Some(&asked) = app::QUIT_ASKED.get() {
        app::tell_slow_quit("all of it", asked);
    }
    Ok(0)
}

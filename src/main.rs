//! rosier: a fast viewer for large picture and video libraries.

mod ai_meta;
mod anim;
mod app;
mod archive;
mod assets;
#[cfg(feature = "devtools")]
mod bench;
mod book;
mod cli;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod color_scheme;
#[cfg(test)]
mod corrupt_tests;
mod crop;
mod db;
mod decoder;
mod desktop;
mod dirs;
mod exif;
mod folder_colors;
mod formats;
mod glass;
mod grid;
mod heif;
mod i18n;
mod icc;
mod jxl;
mod keys;
mod library;
mod linear;
mod media;
mod meta;
mod motion;
mod mpv;
#[cfg(feature = "devtools")]
mod optrace;
mod orient;
mod pane;
mod pip;
mod pixels;
mod pngscale;
mod pointer;
mod prefs;
mod rarset;
mod render_images;
mod search;
mod session;
#[cfg(target_os = "linux")]
mod software_gl;
mod sphere;
mod strip;
#[cfg(test)]
mod test_tiff;
mod theme;
mod thumb;
mod thumbcache;
mod thumbpool;
mod tones;
mod turbo;
mod turn;
mod ui;
mod ui_browse;
mod ui_controls;
mod ui_filmstrip;
mod ui_help;
mod ui_menus;
mod ui_onboard;
mod ui_remove;
mod ui_split;
mod ui_sponsor;
#[cfg(test)]
mod ui_tests;
mod video;
mod viewer;
mod watch;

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

/// Keeps memory that is not in use from staying resident.
/// The C libraries (Mesa, libmpv) allocate through glibc, which gives each
/// thread that allocates its own arena. With dozens of worker threads these
/// held about 220 MB for one open photo. Two arenas are enough.
/// mimalloc keeps freed pages committed for a while by default. Handing them
/// back at once costs no measurable time. One 12 MP photo opened went from
/// about 1,000 MB at its peak to 660 MB.
fn trim_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: mallopt only sets a tunable; called before any other thread starts.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    // mi_option_purge_delay in the bundled mimalloc v2's mimalloc.h (right
    // after eager_commit_delay, 14); libmimalloc-sys does not name it.
    const PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;
    // SAFETY: mi_option_set only stores an option value.
    unsafe {
        libmimalloc_sys::mi_option_set(PURGE_DELAY, 0);
    }
    no_huge_pages();
}

/// Turns off transparent huge pages for rosier and every program it starts
/// from now on (the video helpers, the desktop's menu refresh). mimalloc
/// asks for them on its memory, and freed memory then stayed in use. After
/// a scroll through 23,000 pictures, rosier and its video helper kept
/// 563 MB with them and 432 MB without, and the grid paged as fast.
fn no_huge_pages() {
    #[cfg(target_os = "linux")]
    // SAFETY: PR_SET_THP_DISABLE only sets a flag on this process, which
    // the processes it starts inherit.
    unsafe {
        libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0);
    }
}

/// Closes the console window Windows opened for the viewer.
/// rosier.exe is a console program so that the CLI commands print to the
/// shell. Started from Explorer or the Start menu, Windows gives it a console
/// of its own, which stayed open next to the viewer window. When rosier is the
/// only process on the console, the console is its own and is let go; started
/// from a shell, the shell is on it too, and log output keeps going there.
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
    software_gl::prefer_gl_without_gpu();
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
            trim_memory();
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
    trim_memory();

    // Before gpui starts: its window takes about as long as the decode.
    let mut early = viewer::Early::start(&initial, &db_path);
    i18n::init(std::fs::read_to_string(dirs::lang_file(&db_path)).ok().as_deref());
    // The menu entry's program is gone (moved or deleted): point it here.
    std::thread::spawn(desktop::refresh);
    std::thread::spawn(thumb::remove_old_cache);
    let platform = gpui_platform::current_platform(false);
    gpui::Application::with_platform(platform.clone()).with_assets(assets::Assets).run(move |cx: &mut App| {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        color_scheme::watch(cx);
        pointer::init(platform, cx);
        cx.set_cursor_hide_mode(CursorHideMode::Never);
        let bounds = Bounds::centered(None, size(px(1440.0), px(920.0)), cx);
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
                    r.main_window = Some(handle);
                    // On Linux and FreeBSD, color_scheme reports the desktop's changes.
                    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
                    cx.observe_window_appearance(window, |r, _, cx| r.system_scheme_changed(cx)).detach();
                    r
                });
                let focus = view.read(cx).focus.clone();
                window.focus(&focus, cx);
                #[cfg(feature = "devtools")]
                app::report_busy(&view, cx);
                #[cfg(feature = "devtools")]
                optrace::attach(cx);
                view
            },
        );
        cx.spawn(async move |_| {
            opening.await.expect("open window");
        })
        .detach();
        cx.activate(true);
    });
    Ok(0)
}

#[cfg(test)]
mod memory_tests {
    #[test]
    #[cfg(target_os = "linux")]
    fn transparent_huge_pages_are_turned_off_for_rosier() {
        super::no_huge_pages();
        // SAFETY: PR_GET_THP_DISABLE only reads the process's setting.
        assert_eq!(unsafe { libc::prctl(libc::PR_GET_THP_DISABLE, 0, 0, 0, 0) }, 1);
    }
}

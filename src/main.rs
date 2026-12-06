//! rosier: a fast viewer for large picture and video libraries.

mod anim;
mod app;
mod assets;
#[cfg(feature = "devtools")]
mod bench;
mod book;
mod db;
mod desktop;
mod dirs;
mod exif;
mod formats;
mod glass;
mod grid;
mod i18n;
mod icc;
mod keys;
mod library;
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
mod session;
mod strip;
mod theme;
mod thumb;
mod thumbcache;
mod thumbpool;
mod turbo;
mod ui;
mod ui_browse;
mod ui_controls;
mod ui_help;
mod ui_menus;
mod ui_onboard;
mod ui_split;
mod ui_sponsor;
#[cfg(test)]
mod ui_tests;
mod video;
mod viewer;
mod watch;

use std::path::PathBuf;

use gpui::{App, Application, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};

use app::Rosier;

// Many threads decode images at once; glibc's per-thread arenas kept ~1 GB
// after a cold scroll through big PNGs. mimalloc hands memory back.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str = "\
Usage:
  rosier [FOLDER...]         open rosier, adding each FOLDER to the library
  rosier install-desktop     add rosier to the app menu (Linux) or Start menu (Windows)
  rosier --version";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    InstallDesktop,
    #[cfg(feature = "devtools")]
    Bench(String, Vec<String>),
    /// Open the window, adding these folders to the library.
    Open(Vec<PathBuf>),
}

fn parse_args(args: Vec<String>) -> Command {
    match args.first().map(String::as_str) {
        Some("-h" | "--help") => Command::Help,
        Some("-V" | "--version") => Command::Version,
        Some("install-desktop") => Command::InstallDesktop,
        #[cfg(feature = "devtools")]
        Some(cmd) if bench::COMMANDS.contains(&cmd) => Command::Bench(cmd.to_string(), args[1..].to_vec()),
        // Folders on the command line are added to the library. A file
        // (double-clicked, or "Open with" in a file manager) adds its folder
        // and opens in the viewer (see `Rosier::new`).
        _ => Command::Open(args.into_iter().map(PathBuf::from).collect()),
    }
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
}

fn main() -> anyhow::Result<()> {
    #[cfg(feature = "devtools")]
    optrace::init()?;
    trim_memory();
    env_logger::init();
    let initial = match parse_args(std::env::args().skip(1).collect()) {
        Command::Help => {
            println!("rosier {}\n\n{USAGE}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Command::Version => {
            println!("rosier {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Command::InstallDesktop => {
            for p in desktop::install()? {
                println!("installed {}", p.display());
            }
            return Ok(());
        }
        #[cfg(feature = "devtools")]
        Command::Bench(cmd, args) => return bench::run_command(&cmd, args),
        Command::Open(folders) => folders,
    };
    let db_path = std::env::var_os("ROSIER_DB").map(PathBuf::from).unwrap_or_else(db::default_path);

    // Before gpui starts: its window takes about as long as the decode.
    let mut early = viewer::Early::start(&initial);
    i18n::init(std::fs::read_to_string(app::lang_file(&db_path)).ok().as_deref());
    // The menu entry's program is gone (moved or deleted): point it here.
    std::thread::spawn(desktop::refresh);
    std::thread::spawn(thumb::remove_old_cache);
    Application::new().with_assets(assets::Assets).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.0), px(920.0)), cx);
        cx.open_window(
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
            |window, cx| {
                let handle = window.window_handle();
                let view = cx.new(|cx| {
                    let mut r = Rosier::new(db_path.clone(), initial.clone(), early.take(), cx);
                    r.main_window = Some(handle);
                    r
                });
                window.focus(&view.read(cx).focus);
                #[cfg(feature = "devtools")]
                app::report_busy(&view, cx);
                #[cfg(feature = "devtools")]
                optrace::attach(cx);
                view
            },
        )
        .expect("open window");
        cx.activate(true);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn command_line() {
        assert_eq!(parse_args(args(&["--help"])), Command::Help);
        assert_eq!(parse_args(args(&["-V"])), Command::Version);
        assert_eq!(parse_args(args(&["install-desktop"])), Command::InstallDesktop);
        assert_eq!(parse_args(args(&[])), Command::Open(vec![]));
        let dir = std::env::temp_dir();
        let file = dir.join("rosier-args-test-file.jpg");
        assert_eq!(
            parse_args(vec![dir.display().to_string(), file.display().to_string()]),
            Command::Open(vec![dir, file]),
            "folders and files are passed on as given"
        );
    }
}

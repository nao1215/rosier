//! Which source files may depend on which, checked on every `cargo test`.
//!
//! `src` has three layers. The parts at the bottom read pictures, books and
//! videos and keep the library, and know nothing of gpui. The screen draws with
//! gpui. The entry points start it all. A new file is a part unless its name
//! starts with `ui` or it is listed in `SCREEN`, so one that draws has to be
//! named as what it is.
//!
//! Tests may use anything, so the rules look at a copy of `src` without them.

#![cfg(target_os = "linux")]

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use archunit::{assert_passes, files_in, layers_in, pattern};

/// The files that draw with gpui or answer its events.
const SCREEN: [&str; 14] = [
    "src/app.rs",
    "src/assets.rs",
    "src/color_scheme.rs",
    "src/keys.rs",
    "src/optrace.rs",
    "src/pane.rs",
    "src/pip.rs",
    "src/pointer.rs",
    "src/render_images.rs",
    "src/search.rs",
    "src/theme.rs",
    "src/ui.rs",
    "src/ui_*.rs",
    "src/viewer.rs",
];

/// The files that start rosier, which are the window, the command line and the
/// measuring tools.
const ENTRY: [&str; 3] = ["src/main.rs", "src/cli.rs", "src/bench.rs"];

/// The path of a copy of the crate as it ships, without the code only tests
/// build.
///
/// A module split over several files (`mpv.rs` and `mpv/helper.rs`) is one file
/// here, since its parts belong together and may use each other.
static SHIPPED: LazyLock<PathBuf> = LazyLock::new(|| {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"));
    // Not in Cargo's target directory, which ArchUnitRust leaves out when
    // CARGO_TARGET_DIR names it. One place for each checkout.
    let mut checkout = std::hash::DefaultHasher::new();
    from.hash(&mut checkout);
    let to = std::env::temp_dir().join(format!("rosier-architecture-{:016x}", checkout.finish()));
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(to.join("src")).unwrap();
    let main = without_tests(&std::fs::read_to_string(from.join("src/main.rs")).unwrap());
    for name in main.lines().filter_map(module_file) {
        let file = format!("src/{name}.rs");
        std::fs::write(to.join(&file), whole_module(&from.join(&file))).unwrap();
    }
    std::fs::write(to.join("src/main.rs"), main).unwrap();
    for file in ["Cargo.toml", "Cargo.lock"] {
        std::fs::copy(from.join(file), to.join(file)).unwrap();
    }
    to
});

/// The name in `mod name;`, a module with a file of its own.
fn module_file(line: &str) -> Option<&str> {
    let (visibility, name) = line.strip_suffix(';')?.split_once("mod ")?;
    (visibility.is_empty() || visibility.starts_with("pub")).then_some(name)
}

/// The module in `file` with the files under it written in place.
fn whole_module(file: &Path) -> String {
    let mut out = String::new();
    for line in without_tests(&std::fs::read_to_string(file).unwrap()).lines() {
        let part = module_file(line).map(|name| file.with_extension("").join(format!("{name}.rs")));
        match part.filter(|p| p.exists()) {
            Some(part) => {
                let open = line.trim_end_matches(';');
                out.push_str(&format!("{open} {{\n{}}}\n", whole_module(&part)));
            }
            None => out.extend([line, "\n"]),
        }
    }
    out
}

/// `text` without the items marked `#[cfg(test)]`. rustfmt ends such an item
/// with a line as far in as its first, which is only its closing brace or
/// ends with a semicolon.
fn without_tests(text: &str) -> String {
    let mut kept = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(indent) = line.strip_suffix("#[cfg(test)]").filter(|i| i.trim().is_empty()) else {
            kept.extend([line, "\n"]);
            continue;
        };
        let note = |l: &str| l.trim_start().starts_with("#[") || l.trim_start().starts_with("//");
        let first = lines.by_ref().find(|l| !note(l)).unwrap_or_default();
        if !first.ends_with([';', '}', ',']) {
            let ends = |l: &str| l == "}" || (!l.starts_with(' ') && l.ends_with(';'));
            lines.by_ref().find(|l| l.strip_prefix(indent).is_some_and(ends));
        }
        // Its doc comment came before the mark.
        while let Some(doc) = kept.trim_end().rfind('\n').filter(|&n| kept[n..].trim_start().starts_with("///")) {
            kept.truncate(doc + 1);
        }
    }
    kept
}

/// Every file that is neither on the screen's list nor an entry point.
fn parts() -> archunit::PatternSpec {
    pattern("src/**").except_all(SCREEN.into_iter().chain(ENTRY))
}

#[test]
fn the_parts_do_not_depend_on_the_screen() {
    let mut layers = layers_in(&*SHIPPED);
    for file in SCREEN {
        layers = layers.layer("screen").defined_by(file);
    }
    for file in ENTRY {
        layers = layers.layer("entry").defined_by(file);
    }
    let rule = layers
        .layer("parts")
        .defined_by("src/**")
        .where_layer("parts")
        .may_only_depend_on_layers(&[])
        .where_layer("screen")
        .may_only_depend_on_layers(&["parts"]);
    assert_passes!(rule);
}

#[test]
fn the_parts_do_not_use_gpui() {
    let rule = files_in(&*SHIPPED).in_path(parts()).should_not().depend_on_external_modules().matching("gpui*");
    assert_passes!(rule);
}

#[test]
fn the_parts_do_not_depend_on_each_other_in_a_circle() {
    let rule = files_in(&*SHIPPED).in_path(parts()).should().have_no_cycles();
    assert_passes!(rule);
}

/// Checks that no file matching `from` depends on one matching `to`.
fn stays_off(from: &str, to: &[&str]) {
    for to in to {
        let rule = files_in(&*SHIPPED).in_path(from).should_not().depend_on_files().in_path(*to);
        assert_passes!(rule);
    }
}

/// The viewer and the app drive a pane. A dependency back would be a circle.
#[test]
fn a_pane_does_not_depend_on_what_drives_it() {
    stays_off("src/pane.rs", &["src/viewer.rs", "src/app.rs", "src/ui.rs", "src/ui_*.rs"]);
}

#[test]
fn the_viewer_does_not_depend_on_how_it_is_drawn() {
    stays_off("src/viewer.rs", &["src/ui.rs", "src/ui_*.rs"]);
}

/// The screen draws what is in memory. Only the app reads and writes the database, off the UI
/// thread.
#[test]
fn what_draws_does_not_use_the_database() {
    for from in ["src/ui.rs", "src/ui_*.rs"] {
        stays_off(from, &["src/db.rs"]);
        let rule = files_in(&*SHIPPED).in_path(from).should_not().depend_on_external_modules().matching("rusqlite*");
        assert_passes!(rule);
    }
}

#[test]
fn the_shared_parts_of_the_screen_do_not_depend_on_one_of_it() {
    stays_off("src/ui.rs", &["src/ui_*.rs"]);
}

#[test]
fn the_grid_lays_out_files_without_the_database() {
    stays_off("src/grid.rs", &["src/db.rs"]);
}

/// The owners of the window's state. Every new field goes into one of them.
const OWNERS: [&str; 8] = ["browser", "viewer", "pictures", "shell", "input", "window", "ingest", "saver"];

/// `Rosier` holds the owners and what all of them read, and no state of its own.
#[test]
fn the_main_object_holds_only_the_owners() {
    let app = std::fs::read_to_string(SHIPPED.join("src/app.rs")).unwrap();
    let held = app.split_once("pub struct Rosier {\n").unwrap().1.split_once("\n}").unwrap().0;
    let field = |l: &str| Some(l.trim().rsplit_once(") ").map_or(l.trim(), |(_, f)| f).split_once(": ")?.0.to_string());
    let held: Vec<String> = held.lines().filter(|l| !l.trim_start().starts_with("//")).filter_map(field).collect();
    let shared = ["lib", "screen", "settings", "boards", "scenes"];
    assert_eq!(held, shared.into_iter().chain(OWNERS).collect::<Vec<_>>());
}

/// `Rosier` goes between the owners, so none uses another or `Rosier` itself.
#[test]
fn the_owners_do_not_know_each_other() {
    for owner in OWNERS {
        let text = source(&format!("app/{owner}.rs"));
        let known =
            |other: &&str| text.contains(&format!("super::{other}::")) || text.contains(&format!("app::{other}::"));
        assert_eq!(OWNERS.iter().find(|o| **o != owner && known(o)), None, "in {owner}");
        assert!(!text.contains("Rosier"), "{owner} knows the main object");
    }
}

/// The methods that take `Self` apart to have it follow a change. Each has to name every field,
/// so that a new one does not compile until it is settled what becomes of it.
const NAME_EVERY_FIELD: [(&str, &str); 6] = [
    ("app/browser.rs", "follow"),
    ("app/pictures.rs", "follow"),
    ("app/viewer.rs", "follow"),
    ("pane/follow.rs", "follow"),
    ("pane/follow.rs", "forget_item"),
    ("pane/follow.rs", "begin_item"),
];

fn source(file: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file)).unwrap()
}

#[test]
fn what_follows_a_change_names_every_field() {
    for (file, method) in NAME_EVERY_FIELD {
        let text = source(file);
        let body = text.split_once(&format!("fn {method}(")).unwrap().1.split("\n    }\n").next().unwrap();
        let fields = body.split_once("let Self {").and_then(|(_, b)| b.split_once("} = self;")).unwrap().0;
        assert!(!fields.contains(".."), "{method} in {file} leaves fields out");
    }
}

/// An owner that keeps the number of a file has it follow the file.
#[test]
fn owners_with_numbers_of_files_follow_them() {
    for owner in OWNERS {
        let text = source(&format!("app/{owner}.rs"));
        assert!(!text.contains("EntryIx") || text.contains("fn follow("), "{owner} does not follow its files");
    }
}

/// `command.rs` says which key asks for what, and the window goes by its commands.
#[test]
fn only_the_commands_know_the_names_of_keys() {
    let names = |file: &str| -> Vec<String> {
        let text = without_tests(&source(file));
        let code: Vec<&str> = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        // `("n", …)` fills in a message.
        let code = code.join("\n").replace("(\"n\", ", "");
        code.split('"').skip(1).step_by(2).map(String::from).collect()
    };
    let keys = names("command.rs");
    assert!(keys.iter().any(|k| k == "escape"));
    for file in ["keys.rs", "app.rs"] {
        assert_eq!(names(file).iter().find(|n| keys.contains(n)), None, "in {file}");
    }
}

/// What a frame needs settled goes into `before_drawn` or `after_body_drawn`. A call added to
/// this list has to be one that changes nothing.
#[test]
fn drawing_the_window_settles_nothing_itself() {
    let text = source("app.rs");
    let body = text.split_once("fn render(").unwrap().1.split("\n    }\n").next().unwrap();
    let calls = body.split("self.").skip(1).filter_map(|rest| {
        let name = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next()?;
        rest[name.len()..].starts_with('(').then_some(name)
    });
    let calls: Vec<&str> = calls.filter(|name| !name.starts_with("render_")).collect();
    let known = [
        "light_scheme",
        "before_drawn",
        "after_body_drawn",
        "save_alert",
        "hidden_note_at",
        "second_press",
        "side_buttons",
        "tile_let_go",
        "loupe_follower",
        "browse_backdrop",
        "search_box",
        "panel_buttons",
        "title",
    ];
    assert_eq!(calls, known);
}

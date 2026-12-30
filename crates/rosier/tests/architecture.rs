//! Which source files may depend on which, checked on every `cargo test`.
//!
//! `src` has three layers. The parts at the bottom read pictures, books and
//! videos and keep the library, and know nothing of gpui. The screen draws with
//! gpui. The entry points start it all. A new file is a part unless its name
//! starts with `ui` or it is listed in `SCREEN`, so one that draws has to be
//! named as what it is.
//!
//! Below them all is the crate in `crates/rosier-media`, which reads pictures, videos and books. It is
//! for other programs too, so the compiler keeps it from everything here.
//!
//! Tests may use anything, so the rules look at a copy of `src` without them.

#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, reason = "a test may panic")]

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use archunit::{assert_passes, files_in, layers_in, pattern};

/// The files that draw with gpui or answer its events.
const SCREEN: [&str; 26] = [
    "src/app.rs",
    "src/assets.rs",
    "src/boards.rs",
    "src/both.rs",
    "src/browser.rs",
    "src/color_scheme.rs",
    "src/ingest.rs",
    "src/input.rs",
    "src/jobs.rs",
    "src/keys.rs",
    "src/optrace.rs",
    "src/pane.rs",
    "src/pictures.rs",
    "src/pip.rs",
    "src/pointer.rs",
    "src/render_images.rs",
    "src/saver.rs",
    "src/scene_lists.rs",
    "src/search.rs",
    "src/shell.rs",
    "src/tagging.rs",
    "src/theme.rs",
    "src/ui.rs",
    "src/ui_*.rs",
    "src/viewer.rs",
    "src/window.rs",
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
    // Rosier is at the root of the copy, for the rules to name its files as they are in its
    // folder. Cargo asks for the other crate too, which has no part in them.
    let root = from.join("../..");
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    std::fs::write(to.join("Cargo.toml"), read("Cargo.toml") + "\n" + &read("crates/rosier/Cargo.toml")).unwrap();
    std::fs::write(to.join("Cargo.lock"), read("Cargo.lock")).unwrap();
    let media = "crates/rosier-media";
    std::fs::create_dir_all(to.join(media).join("src")).unwrap();
    std::fs::write(to.join(media).join("src/lib.rs"), "").unwrap();
    std::fs::write(to.join(media).join("Cargo.toml"), read(&format!("{media}/Cargo.toml"))).unwrap();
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
    stays_off("src/viewer.rs", &["src/ui_*.rs"]);
}

/// The screen draws what is in memory. Only the app reads and writes the database, off the UI
/// thread.
#[test]
fn what_draws_does_not_use_the_database() {
    for from in ["src/ui.rs", "src/ui_*.rs", "src/shell.rs"] {
        stays_off(from, &["src/db.rs"]);
        let rule = files_in(&*SHIPPED).in_path(from).should_not().depend_on_external_modules().matching("rusqlite*");
        assert_passes!(rule);
    }
}

/// A part with a folder of its own draws in `ui`, which does not use the database either.
#[test]
fn what_draws_a_part_does_not_use_the_database() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let draws = |file: &&PathBuf| file.strip_prefix(&src).unwrap().with_extension("").iter().any(|c| c == "ui");
    let files = source_files();
    let drawing: Vec<_> = files.iter().filter(draws).collect();
    assert!(drawing.len() > 8);
    for file in drawing {
        let text = without_tests(&std::fs::read_to_string(file).unwrap());
        assert!(!["db::", "rusqlite"].iter().any(|of| text.contains(of)), "{}", file.display());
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

/// `Rosier` holds a base and the parts that stand on it, and no state of its own. A method that is
/// given the base does not get at the other parts through it.
#[test]
fn the_main_object_holds_only_the_owners() {
    let app = std::fs::read_to_string(SHIPPED.join("src/app.rs")).unwrap();
    let held = |name: &str| -> Vec<String> {
        let body = app.split_once(&format!("struct {name} {{\n")).unwrap().1.split_once("\n}").unwrap().0;
        let field =
            |l: &str| Some(l.trim().rsplit_once(") ").map_or(l.trim(), |(_, f)| f).split_once(": ")?.0.to_string());
        body.lines().filter(|l| !l.trim_start().starts_with("//")).filter_map(field).collect()
    };
    assert_eq!(held("Rosier"), ["base", "boards", "browser", "viewer", "shell"]);
    let base = [
        "screen",
        "lib",
        "settings",
        "scenes",
        "pictures",
        "input",
        "window",
        "ingest",
        "saver",
        "revisions",
        "tagging",
    ];
    assert_eq!(held("Base"), base);
}

/// What keeps a part of the state, each with its file. A pane shows its `State` to all and lets
/// nobody change it.
const CLOSED: [(&str, &str); 12] = [
    ("boards.rs", "Boards"),
    ("browser.rs", "Browser"),
    ("ingest.rs", "Ingest"),
    ("input.rs", "Input"),
    ("library.rs", "Library"),
    ("pane.rs", "Pane"),
    ("pictures.rs", "Pictures"),
    ("saver.rs", "Saver"),
    ("scene_lists.rs", "Scenes"),
    ("shell.rs", "Shell"),
    ("viewer.rs", "Viewer"),
    ("window.rs", "MainWindow"),
];

/// The parts an owner shows whole, as these keep their own fields to themselves.
const PARTS_SHOWN: [(&str, &[&str]); 5] = [
    ("boards", &["stand", "desk", "shelf", "gallery", "plays", "carried", "work"]),
    ("browser", &["tiles", "grid", "search", "sidebar", "colors", "plays"]),
    ("library", &["marks", "kept", "learned", "since"]),
    ("shell", &["menus", "bars", "lock"]),
    ("viewer", &["panes", "came_back", "details", "books", "magnifier", "strip", "controls", "recent", "pip"]),
];

/// Nothing outside the folder of an owner sees its fields. The compiler holds everyone to that as
/// long as no field is opened, so this is all there is to check.
#[test]
fn the_owners_show_no_fields() {
    for (file, name) in CLOSED {
        let text = source(file);
        let body = text.split_once(&format!("struct {name} {{\n")).unwrap_or_else(|| panic!("{name}")).1;
        let parts = PARTS_SHOWN.iter().find(|(owner, _)| file == format!("{owner}.rs")).map_or(&[][..], |(_, p)| p);
        let part = |l: &str| parts.iter().any(|part| l.trim_start().starts_with(&format!("pub(crate) {part}: ")));
        let shown = |l: &&str| ["pub ", "pub("].iter().any(|start| l.trim_start().starts_with(start)) && !part(l);
        let open = body.split("\n}").next().unwrap().lines().find(shown);
        assert_eq!(open, None, "in {name}");
    }
}

/// A part that is shown is still changed and asked by its methods alone, but for the folder of its
/// owner. Its fields are open to the tests.
#[test]
fn nobody_outside_reaches_into_a_part() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for path in source_files() {
        let text: String = without_tests(&std::fs::read_to_string(&path).unwrap()).lines().map(str::trim).collect();
        let shown = PARTS_SHOWN.iter().flat_map(|(owner, parts)| parts.iter().map(move |part| (*owner, *owner, *part)));
        // The list of tags is drawn in the sidebar and in the bar for the chosen tiles.
        for (folder, owner, part) in shown.chain([("browser", "base", "tagging")]) {
            if path.strip_prefix(&src).unwrap().with_extension("").starts_with(folder) {
                continue;
            }
            let field = text.split(&format!("{owner}.{part}.")).skip(1).find(|rest| {
                let rest = rest.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
                !rest.starts_with(['(', ':'])
            });
            assert_eq!(field.map(|f| f.get(..40)), None, "{owner}.{part} in {}", path.display());
        }
    }
}

/// The parts of a pane, each in a file of its own.
const PANE_PARTS: [(&str, &str); 7] = [
    ("list", "List"),
    ("view", "View"),
    ("play", "Play"),
    ("reading", "Reading"),
    ("screen", "Screen"),
    ("notes", "Notes"),
    ("ahead", "Ahead"),
];

/// A part of a pane is as the pane itself. Everyone may read its state, and outside the folder of
/// the pane only its methods change it.
#[test]
fn the_parts_of_a_pane_are_only_read() {
    let pane = source("pane.rs");
    for (file, name) in PANE_PARTS {
        let text = source(&format!("pane/{file}.rs"));
        let closed = format!("pub struct {name} {{\n    pub(super) s: {name}State,\n}}\n");
        assert!(text.contains(&closed), "{name} shows more than its state");
        assert!(text.contains(&format!("read_through!({name}, {name}State);")), "{name} cannot be read");
        assert!(pane.contains(&format!("    pub {file}: {name},\n")), "{name} is no part of a pane");
    }
    let shipped = std::fs::read_to_string(SHIPPED.join("src/pane.rs")).unwrap();
    assert!(!shipped.replace("#[cfg(test)]\n        impl std::ops::DerefMut", "").contains("DerefMut"));
}

/// `Rosier` goes between the owners, so none uses another or `Rosier` itself.
#[test]
fn the_owners_do_not_know_each_other() {
    for owner in OWNERS {
        let text = source(&format!("{owner}.rs"));
        let known =
            |other: &&str| ["super", "app", "crate"].iter().any(|of| text.contains(&format!("{of}::{other}::")));
        assert_eq!(OWNERS.iter().find(|o| **o != owner && known(o)), None, "in {owner}");
        assert!(!text.contains("Rosier"), "{owner} knows the main object");
    }
}

/// The methods that take `Self` apart to have it follow a change. Each has to name every field,
/// so that a new one does not compile until it is settled what becomes of it.
const NAME_EVERY_FIELD: [(&str, &str); 22] = [
    ("browser.rs", "follow"),
    ("pictures.rs", "follow"),
    ("viewer.rs", "follow"),
    ("pane/follow.rs", "follow"),
    ("pane/follow.rs", "forget_item"),
    ("pane/follow.rs", "begin_item"),
    ("pane/list.rs", "follow"),
    ("pane/view.rs", "follow"),
    ("pane/view.rs", "forget_item"),
    ("pane/view.rs", "begin_item"),
    ("pane/play.rs", "follow"),
    ("pane/play.rs", "forget_item"),
    ("pane/play.rs", "begin_item"),
    ("pane/reading.rs", "follow"),
    ("pane/reading.rs", "forget_item"),
    ("pane/reading.rs", "begin_item"),
    ("pane/screen.rs", "follow"),
    ("pane/screen.rs", "forget_item"),
    ("pane/screen.rs", "begin_item"),
    ("pane/notes.rs", "follow"),
    ("pane/notes.rs", "forget_item"),
    ("pane/notes.rs", "begin_item"),
];

fn source(file: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file)).unwrap()
}

#[test]
fn what_follows_a_change_names_every_field() {
    for (file, method) in NAME_EVERY_FIELD {
        let text = source(file);
        let body = text.split_once(&format!("fn {method}(")).unwrap().1.split("\n    }\n").next().unwrap();
        let fields = body
            .split_once("let Self {")
            .or(body.split_once("State {"))
            .and_then(|(_, b)| b.split_once("} ="))
            .unwrap()
            .0;
        assert!(!fields.contains(".."), "{method} in {file} leaves fields out");
    }
}

/// An owner that keeps the number of a file has it follow the file.
#[test]
fn owners_with_numbers_of_files_follow_them() {
    for owner in OWNERS {
        let text = source(&format!("{owner}.rs"));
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
    let known = ["before_drawn", "after_body_drawn", "panel_buttons"];
    assert_eq!(calls, known);
}

/// The renderer keeps what it drew until it is told to let go, so an image is held as a `Drawable`,
/// which tells it. The two others are icons that stay for as long as rosier runs.
#[test]
fn images_go_back_by_themselves() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let holds = |file: &PathBuf| {
        let text = without_tests(&std::fs::read_to_string(file).unwrap());
        text.contains("RenderImage>") || text.contains(".drop_image(")
    };
    let files: Vec<_> = source_files().into_iter().filter(holds).collect();
    let mut names: Vec<_> = files.iter().map(|file| file.strip_prefix(&src).unwrap().to_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["boards/ui/items.rs", "render_images.rs", "ui.rs"]);
}

/// Every line of the crate as it ships.
fn shipped_lines() -> Vec<String> {
    let files = std::fs::read_dir(SHIPPED.join("src")).unwrap().map(|f| std::fs::read_to_string(f.unwrap().path()));
    files.flat_map(|text| text.unwrap().lines().map(String::from).collect::<Vec<_>>()).collect()
}

/// How large the structs that hold the state are, by file, name, fields and methods. A part with
/// a job of its own becomes a struct of its own, and what leaves one struct does not pile up in
/// another. Under about 20 fields and 50 methods, a struct can go from this list.
const SIZES: [(&str, &str, usize, usize); 7] = [
    ("app.rs", "Rosier", 5, 151),
    ("viewer.rs", "Viewer", 17, 108),
    ("pane.rs", "Pane", 18, 95),
    ("browser.rs", "Browser", 11, 62),
    ("boards.rs", "Boards", 8, 63),
    ("shell.rs", "Shell", 7, 29),
    ("library.rs", "Library", 5, 78),
];

/// How many fields the struct `name` of `file` has. A pane keeps its own in its `State`.
fn fields_of(file: &str, name: &str) -> usize {
    let text = std::fs::read_to_string(SHIPPED.join("src").join(file)).unwrap();
    let name = if name == "Pane" { "State" } else { name };
    let start = format!("struct {name} {{");
    let body = text.lines().skip_while(|line| !line.ends_with(&start)).skip(1).take_while(|line| *line != "}");
    let field = |line: &&str| line.starts_with("    ") && !line.trim_start().starts_with(['/', '#', ' ', '}']);
    body.filter(field).filter(|line| line[4..].starts_with(|c: char| c.is_ascii_lowercase())).count()
}

/// How many methods `name` has, with the one each `job!` gives the viewer and each `both!` the
/// main object.
fn methods_of(name: &str) -> usize {
    let maker = [("Viewer", "job!("), ("Rosier", "both!(")].into_iter().find(|(whose, _)| *whose == name);
    let made = maker.map_or(0, |(_, maker)| shipped_lines().iter().filter(|line| line.trim() == maker).count());
    // The loop below counts the one in the macro.
    let (mut inside, mut methods) = (None, made.saturating_sub(1));
    let of_it = |line: &str| {
        let whose = line.trim_start().strip_prefix("impl ").and_then(|line| line.strip_suffix(" {"));
        whose.is_some_and(|whose| !whose.contains(' ') && whose.rsplit("::").next() == Some(name))
    };
    for line in shipped_lines() {
        let indent = line.len() - line.trim_start().len();
        match inside {
            None if of_it(&line) => inside = Some(indent),
            Some(at) if line.trim_start() == "}" && indent == at => inside = None,
            Some(at) if indent == at + 4 => {
                let word = |w: &str| w == "async" || w == "const" || w.starts_with("pub");
                let before = line.split_once("fn ").map(|(before, _)| before);
                methods += usize::from(before.is_some_and(|b| b.split_whitespace().all(word)));
            }
            _ => {}
        }
    }
    methods
}

#[test]
fn the_large_structs_only_get_smaller() {
    let now = SIZES.map(|(file, name, ..)| (file, name, fields_of(file, name), methods_of(name)));
    assert_eq!(now, SIZES);
}

/// A function outside of it that changes the whole struct is a method by another name, and would
/// hide from the counts above. Panes are left out, as the viewer hands them to what works on one.
#[test]
fn no_free_function_changes_a_large_struct() {
    for path in source_files() {
        // The first writes down what the main object does. The second keeps a place in the library
        // and in the database at once.
        if path.ends_with("optrace.rs") || path.ends_with("saver/places.rs") {
            continue;
        }
        let text = without_tests(&std::fs::read_to_string(&path).unwrap());
        for start in text.split("\n").filter(|l| l.starts_with("fn ") || (l.starts_with("pub") && l.contains(" fn "))) {
            let from = text.find(start).unwrap();
            let head = text[from..].split_once('{').map_or("", |(head, _)| head);
            let changed = SIZES.iter().filter(|(_, name, ..)| *name != "Pane").find(|(_, name, ..)| {
                head.split(": &mut ").skip(1).any(|rest| {
                    let word = rest.split(|c: char| !(c.is_alphanumeric() || "_:".contains(c))).next();
                    word.and_then(|word| word.rsplit("::").next()) == Some(name)
                })
            });
            assert_eq!(changed, None, "{} {start}", path.display());
        }
    }
}

/// The ways back to the main thread that are not in `jobs.rs`. They belong to the app or to a
/// window that is not there yet, and change no state of rosier.
const OTHER_WAYS_BACK: [(&str, usize); 6] = [
    ("app/busy.rs", 1),
    ("boards/ui/window.rs", 1),
    ("color_scheme.rs", 1),
    ("main.rs", 2),
    ("pip.rs", 1),
    ("render_images.rs", 1),
];

#[test]
fn background_work_comes_back_one_way() {
    let count = |what: &str| -> Vec<(String, usize)> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all: Vec<_> = source_files()
            .iter()
            .map(|file| {
                let name = file.strip_prefix(&src).unwrap().components().map(|c| c.as_os_str().to_str().unwrap());
                let name = name.collect::<Vec<_>>().join("/");
                (name, without_tests(&std::fs::read_to_string(file).unwrap()).matches(what).count())
            })
            .filter(|(name, n)| *n > 0 && name != "jobs.rs")
            .collect();
        all.sort();
        all
    };
    let known = OTHER_WAYS_BACK.map(|(name, n)| (name.to_string(), n));
    assert_eq!(count("cx.spawn"), known);
    // Which pane a result is for is looked up there too. A frame of a video and the panes of a
    // split are looked up by those who know them.
    let lookups = [("viewer/asked.rs", 1), ("viewer/frames.rs", 2), ("viewer/split.rs", 2), ("viewer/work.rs", 2)];
    assert_eq!(count("pane_of("), lookups.map(|(name, n)| (name.to_string(), n)));
}

/// The compiler says nothing of a function that a library offers and nobody calls. What another
/// program needs is opened when it comes.
#[test]
fn what_the_shared_crate_offers_is_used() {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let users = [every_file(root.join("crates/rosier/src")), every_file(root.join("fuzz/fuzz_targets"))].concat();
    let users: String = users.iter().map(|f| std::fs::read_to_string(f).unwrap()).collect();
    let open = std::fs::read_to_string(root.join("crates/rosier-media/src/lib.rs")).unwrap();
    let word = |c: char| c == '_' || c.is_alphanumeric();
    let used: std::collections::HashSet<&str> = users.split(|c| !word(c)).collect();
    let mut unused = Vec::new();
    let mut offered = 0;
    let test = r#"#[cfg(any(test, feature = "testing"))]"#;
    for file in files_under(root.join("crates/rosier-media/src")) {
        let module = file.strip_prefix(root.join("crates/rosier-media/src")).unwrap().with_extension("");
        let module = module.components().next().unwrap().as_os_str().to_str().unwrap().to_string();
        // In a private one the compiler does say so.
        if !open.contains(&format!("pub mod {module};")) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap().replace(test, "#[cfg(test)]");
        for line in without_tests(&text).lines().filter_map(|l| l.trim_start().strip_prefix("pub ")) {
            let kinds = ["fn ", "const ", "static ", "async fn ", "unsafe fn ", "const fn "];
            let Some(name) = kinds.iter().rev().find_map(|kind| line.strip_prefix(kind)) else { continue };
            let name = name.split(|c| !word(c)).next().unwrap();
            offered += 1;
            if !used.contains(name) {
                unused.push(format!("{}: {name}", file.strip_prefix(root).unwrap().display()));
            }
        }
    }
    assert!(offered > 200 && unused.is_empty(), "{offered} {unused:#?}");
}

/// The files under `src` that are no tests.
fn source_files() -> Vec<PathBuf> {
    files_under(Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

/// The files under `dir` that are no tests.
fn files_under(dir: PathBuf) -> Vec<PathBuf> {
    let tests = ["tests", "ui_tests"];
    let mut files = every_file(dir);
    files.retain(|f| !f.with_extension("").components().any(|c| tests.contains(&c.as_os_str().to_str().unwrap())));
    files
}

fn every_file(dir: PathBuf) -> Vec<PathBuf> {
    let (mut dirs, mut files) = (vec![dir], Vec::new());
    while let Some(dir) = dirs.pop() {
        for path in std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() { dirs.push(path) } else { files.push(path) }
        }
    }
    files
}

/// The compiler `cargo install` asks for is the one that CI builds with. An older one stops in
/// gpui with an error that does not say so.
#[test]
fn the_crate_asks_for_the_compiler_it_is_built_with() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let channel = std::fs::read_to_string(root.join("../../rust-toolchain.toml")).unwrap();
    let channel = channel.lines().find_map(|line| line.strip_prefix("channel = \"")?.strip_suffix('"')).unwrap();
    assert_eq!(channel.rsplit_once('.').unwrap().0, env!("CARGO_PKG_RUST_VERSION"));
}

/// A new crate takes the lints of the workspace only if it says so.
#[test]
fn every_crate_takes_the_lints_of_the_workspace() {
    for of in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("..")).unwrap() {
        let manifest = of.unwrap().path().join("Cargo.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        assert!(text.contains("\n[lints]\nworkspace = true\n"), "{}", manifest.display());
    }
}

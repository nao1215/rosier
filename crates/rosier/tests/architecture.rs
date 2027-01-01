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

use archunit::{FileInfo, assert_passes, files_in, layers_in, pattern};

/// The files that draw with gpui or answer its events.
const SCREEN: [&str; 28] = [
    "src/app.rs",
    "src/assets.rs",
    "src/boards.rs",
    "src/browser.rs",
    "src/color_scheme.rs",
    "src/flows.rs",
    "src/ingest.rs",
    "src/input.rs",
    "src/jobs.rs",
    "src/keys.rs",
    "src/optrace.rs",
    "src/pane.rs",
    "src/pictures.rs",
    "src/pip.rs",
    "src/pointer.rs",
    "src/record.rs",
    "src/render_images.rs",
    "src/saver.rs",
    "src/scene_lists.rs",
    "src/search.rs",
    "src/shell.rs",
    "src/tagging.rs",
    "src/theme.rs",
    "src/ui.rs",
    "src/ui_*.rs",
    "src/undo.rs",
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
    let workspace = read("Cargo.toml").replace(
        r#"default-members = ["crates/rosier", "crates/rosier-media"]"#,
        r#"default-members = [".", "crates/rosier-media"]"#,
    );
    assert!(workspace.contains(r#"default-members = [".""#), "the default members in Cargo.toml moved");
    std::fs::write(to.join("Cargo.toml"), workspace + "\n" + &read("crates/rosier/Cargo.toml")).unwrap();
    std::fs::write(to.join("Cargo.lock"), read("Cargo.lock")).unwrap();
    for member in ["crates/rosier-media", "crates/rosier-core", "crates/rosier-store"] {
        std::fs::create_dir_all(to.join(member).join("src")).unwrap();
        let lib = whole_module(&root.join(member).join("src/lib.rs"));
        std::fs::write(to.join(member).join("src/lib.rs"), lib).unwrap();
        std::fs::write(to.join(member).join("Cargo.toml"), read(&format!("{member}/Cargo.toml"))).unwrap();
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
        // The modules of a crate are beside its root.
        let under = if file.ends_with("lib.rs") { file.with_file_name("") } else { file.with_extension("") };
        let part = module_file(line).map(|name| under.join(format!("{name}.rs")));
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

/// The last step to undo is kept in one place for the viewer and the boards, which each undo their
/// own. It knows neither of them.
#[test]
fn the_undo_does_not_know_who_undoes() {
    stays_off("src/undo.rs", &["src/viewer.rs", "src/boards.rs"]);
}

/// The small pictures of the grid, the filmstrip, the pages and the bookmarks are made in `Pictures`.
#[test]
fn the_viewer_leaves_small_pictures_to_pictures() {
    stays_off("src/viewer.rs", &["src/thumb.rs"]);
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

/// `Home` names every file rosier keeps beside the database, and needs nothing of the app to do it.
#[test]
fn where_rosier_writes_needs_nothing_of_the_app() {
    stays_off("src/home.rs", &["src/*.rs"]);
}

/// `Home` is copied only for work in the background, which must own what it uses. A menu or a
/// key that needs it says what was picked, and the app does it with its own `Home`.
#[test]
fn home_is_copied_only_for_the_background() {
    let copies: Vec<PathBuf> = source_files()
        .into_iter()
        .filter(|f| without_tests(&std::fs::read_to_string(f).unwrap()).contains("home.clone()"))
        .collect();
    let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shell/lock_screen.rs");
    assert_eq!(copies, [lock]);
}

/// Which screen shows is a value of its own, with nothing of the app in it.
#[test]
fn the_screen_shown_needs_nothing_of_the_app() {
    stays_off("src/navigation.rs", &["src/*.rs"]);
}

/// Navigation only says which screen shows and changes it. What the way there needs is done in
/// `Screens::go`, so it stays small.
#[test]
fn the_screen_shown_is_a_small_value() {
    let project = archunit::metrics_in(SHIPPED.as_path()).analyze().unwrap();
    let nav = project.types().iter().find(|t| t.simple_name() == "Navigation").unwrap();
    assert!(nav.methods().len() + nav.associated_functions().len() <= 6, "{}", nav.methods().len());
}

/// What lends several owners together for one kind of work, with how many references each has at
/// most. None grows into a new base that lends them all, and the numbers only go down. One that is
/// not needed yet is not there, and its rule holds once it is.
const BORROWED: [(&str, f64); 10] = [
    ("BoardPlace", 9.0),
    ("Drawn", 4.0),
    ("Intake", 4.0),
    ("Keeping", 2.0),
    ("Offers", 7.0),
    ("Overlays", 7.0),
    ("Queues", 10.0),
    ("Screens", 10.0),
    ("SideOf", 4.0),
    ("Surface", 3.0),
];

#[test]
fn what_is_borrowed_together_stays_small() {
    for (name, most) in BORROWED {
        let rule = archunit::metrics_in(SHIPPED.as_path())
            .for_types_matching(name)
            .count()
            .field_count()
            .should_be_below_or_equal(most);
        assert_passes!(rule, archunit::CheckOptions::default().with_allow_empty_tests(true));
    }
}

/// What a change of marks borrows (`marks::Edit`): the library it changes and the record that keeps
/// it at once, in private mode as it is then. What the change shows in, the lists, the panes and
/// the screen, is done after by the function that asked for it, so no other owner comes in and
/// neither becomes a shared borrow.
const EDIT_OWNERS: [&str; 2] = ["lib: &mut Library", "record: &mut Record"];

#[test]
fn a_change_of_marks_borrows_only_the_library_and_the_record() {
    let text = source("app/marks.rs");
    let (_, def) = text.split_once("pub(crate) struct Edit<'a> {").expect("marks::Edit");
    let (def, _) = def.split_once('}').unwrap();
    let fields: Vec<String> = def
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .map(|f| f.trim_start_matches("pub(crate) ").trim_end_matches(',').replace("&'a ", "&"))
        .collect();
    assert_eq!(fields, EDIT_OWNERS, "marks::Edit borrows the library and the record, and no other owner");
}

/// What lent every owner a change of marks might show in is gone, and does not come back under its
/// name. `BORROWED` lets a type on it be absent, so this says so on its own, for the tests too.
#[test]
fn no_marker_lends_the_owners() {
    for file in every_file(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
        let text = std::fs::read_to_string(&file).unwrap();
        for word in ["struct Marker", "fn marker(", ".marker()"] {
            let there = text.contains(word);
            assert!(!there, "{} has {word}: change marks through marks::Edit", file.display());
        }
    }
}

/// The jobs on a pane that `job!` makes in `viewer/jobs_on_a_pane.rs`, with each owner they borrow
/// by name and type. The macro adds the viewer and the pane. ArchUnitRust reads the code before
/// macros are expanded, so the rule reads the calls of `job!`. An owner a job stops borrowing comes
/// off its list in the same change, and a shared borrow stays shared.
const JOB_OWNERS: [(&str, &[&str]); 7] = [
    ("Strip", &OWNERS_OF_A_COLUMN),
    ("Reader", &OWNERS_OF_WHAT_KEEPS),
    ("Sight", &["viewer: &mut Viewer", "lib: &Library", "settings: &Settings", "ix: usize"]),
    ("Stepper", &OWNERS_OF_WHAT_KEEPS),
    ("Opener", &OWNERS_OF_WHAT_OPENS),
    (
        "Film",
        &[
            "viewer: &mut Viewer",
            "lib: &mut Library",
            "settings: &Settings",
            "record: &mut Record",
            "tagging: &mut Tagging",
            "ix: usize",
        ],
    ),
    ("Follower", &OWNERS_OF_WHAT_OPENS),
];

/// What opening an item in a pane reads, which the column and what follows the library open too.
const OWNERS_OF_WHAT_OPENS: [&str; 6] =
    ["viewer: &mut Viewer", "lib: &Library", "settings: &Settings", "record: &Record", "nav: &Navigation", "ix: usize"];

/// What the column of a pane borrows: it reads its pages and says when it went on to a video or a
/// book, which it does not open itself.
const OWNERS_OF_A_COLUMN: [&str; 5] =
    ["viewer: &mut Viewer", "lib: &Library", "settings: &Settings", "record: &Record", "ix: usize"];

/// What a job that keeps what the user did with the book or the list borrows: the library and the
/// record to change.
const OWNERS_OF_WHAT_KEEPS: [&str; 6] = [
    "viewer: &mut Viewer",
    "lib: &mut Library",
    "settings: &Settings",
    "record: &mut Record",
    "nav: &Navigation",
    "ix: usize",
];

/// Which job builds which other one in its methods, whether at once or in a callback. It only
/// shrinks: what one job does for another goes to a function that borrows what that work needs.
/// What is left goes one way, from a job to one that borrows less (see
/// `a_job_on_a_pane_builds_no_more_jobs`). The column does not open what it went on to: it says so
/// (`AfterLeft`) to whoever moved it.
const JOBS_BUILT_BY_JOBS: [(&str, &[&str]); 4] =
    [("Follower", &["Opener"]), ("Opener", &["Strip"]), ("Reader", &["Opener"]), ("Stepper", &["Opener", "Strip"])];

/// Each job in `jobs_on_a_pane.rs` with its fields as `name: type`, the lifetimes left out.
fn jobs_and_their_owners() -> Vec<(String, Vec<String>)> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/viewer/jobs_on_a_pane.rs");
    let text = std::fs::read_to_string(file).unwrap();
    let plain = |field: &str| field.trim().trim_end_matches(',').replace("&$a ", "&").replace("&'a ", "&");
    // The fields the macro gives every job, before and after the ones each call names.
    let (_, def) = text.split_once("macro_rules! job {").unwrap();
    let (def, _) = def.split_once("impl $name").unwrap();
    let mut given = def.lines().filter_map(|l| l.trim().strip_prefix("pub(super) ")).filter(|f| f.contains(": "));
    let (first, last) = (plain(given.next().unwrap()), plain(given.next().unwrap()));
    assert!(given.next().is_none(), "job! gives every job one more field: name it in JOB_OWNERS");
    let mut jobs = Vec::new();
    for call in text.split("\njob!(").skip(1) {
        let mut lines = call.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("///"));
        let name = lines.next().unwrap().split_once('<').unwrap().0.to_owned();
        let (_, fields) = call.split_once('{').unwrap();
        let (fields, _) = fields.split_once('}').unwrap();
        let named = fields.lines().filter(|l| !l.trim().is_empty()).map(plain);
        jobs.push((name, std::iter::once(first.clone()).chain(named).chain([last.clone()]).collect()));
    }
    jobs
}

/// A job borrows the owners on its list and no other, none more mutably, and never the base, the
/// app or another job. Counting the fields alone would miss `&Library` becoming `&mut Library`, or
/// the home taking the place of another owner.
#[test]
fn a_job_on_a_pane_borrows_only_its_owners() {
    let jobs = jobs_and_their_owners();
    let names: Vec<&str> = JOB_OWNERS.iter().map(|(name, _)| *name).collect();
    let found: Vec<&str> = jobs.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(found, names, "JOB_OWNERS names each job in the order of the file");
    let never = ["Base", "Rosier"].into_iter().chain(names.iter().copied());
    let never: Vec<&str> = never.collect();
    for ((name, fields), (_, allowed)) in jobs.iter().zip(JOB_OWNERS) {
        for field in fields {
            let (field_name, ty) = field.split_once(": ").unwrap();
            let words: Vec<&str> = ty.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
            assert!(!never.iter().any(|n| words.contains(n)), "{name} holds {field}: lend it what that needs");
            let Some(own) = allowed.iter().find(|a| a.split_once(": ").unwrap().0 == field_name) else {
                panic!("{name} borrows {field}, which is not on its list");
            };
            if *own != field {
                let weaker = own.replacen("&mut ", "&", 1) == *field;
                assert!(!weaker, "{name} borrows {field} now: make it so on its list in place of {own}");
                panic!("{name} borrows {field} where its list has {own}");
            }
        }
        for own in allowed {
            assert!(fields.iter().any(|f| f == own), "{name} no longer borrows {own}: take it off its list");
        }
    }
}

/// A job does not build another to have its work done. The pairs on the list are what is left to
/// take apart, and one that goes comes off it.
#[test]
fn a_job_on_a_pane_builds_no_more_jobs() {
    let jobs: Vec<&str> = JOB_OWNERS.iter().map(|(name, _)| *name).collect();
    let mut built: Vec<(String, String)> = Vec::new();
    for file in source_files() {
        let text = without_tests(&std::fs::read_to_string(&file).unwrap());
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let owner = jobs
                .iter()
                .find(|job| line.starts_with("impl") && line.ends_with('{') && line.contains(&format!(" {job}<")));
            let Some(owner) = owner else { continue };
            let body: String = lines.by_ref().take_while(|l| *l != "}").collect::<Vec<_>>().join("\n");
            for other in jobs.iter().filter(|j| *j != owner) {
                let pair = (owner.to_string(), other.to_string());
                if builds(&body, other) && !built.contains(&pair) {
                    built.push(pair);
                }
            }
        }
    }
    // The rule would read nothing if it no longer found the jobs' methods.
    let read = source_files().iter().any(|f| {
        let text = std::fs::read_to_string(f).unwrap();
        jobs.iter().any(|job| text.contains(&format!("impl {job}<'_> {{")))
    });
    assert!(read, "no job's methods were found: the rule reads the files wrongly");
    // What a job builds borrows less than it: the jobs are layers, one on another, and none goes
    // back to one that builds it. A job that builds another lends it owners it has, and none more
    // mutably than it has them.
    let owners = |job: &str| JOB_OWNERS.iter().find(|(name, _)| *name == job).unwrap().1;
    for (owner, other) in &built {
        let (has, lends) = (owners(owner), owners(other));
        for field in lends {
            let shared = field.replacen("&mut ", "&", 1);
            let lendable =
                has.iter().any(|h| h == field || (h.replacen("&mut ", "&", 1) == shared && !field.contains("&mut ")));
            assert!(lendable, "{owner} builds {other}, which borrows {field} that {owner} does not have");
        }
        let back = built.iter().any(|(o, t)| o == other && t == owner);
        assert!(!back, "{owner} and {other} build each other: have one return what the other is to do");
    }
    for (owner, other) in &built {
        let allowed = JOBS_BUILT_BY_JOBS.iter().find(|(name, _)| name == owner).map_or(&[][..], |(_, others)| others);
        assert!(allowed.contains(&other.as_str()), "{owner} builds {other}: give it what that work needs instead");
    }
    for (owner, others) in JOBS_BUILT_BY_JOBS {
        for other in others {
            let still = built.iter().any(|(o, t)| o == owner && t == other);
            assert!(still, "{owner} no longer builds {other}: take it off the list");
        }
    }
}

/// Whether `text` builds the job `job`, from the owners it names (`viewer.strip_of(..)`) or from
/// the app (`drive::strip(..)`).
fn builds(text: &str, job: &str) -> bool {
    let job = job.to_lowercase();
    text.contains(&format!(".{job}_of(")) || text.contains(&format!("drive::{job}("))
}

/// `text` without the methods of the jobs on a pane, which the rule above reads.
fn outside_jobs(text: &str) -> String {
    let jobs = JOB_OWNERS.map(|(name, _)| name);
    let mut kept = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.starts_with("impl") && line.ends_with('{') && jobs.iter().any(|job| line.contains(&format!(" {job}<")))
        {
            lines.by_ref().take_while(|l| *l != "}").for_each(drop);
            continue;
        }
        kept.extend([line, "\n"]);
    }
    kept
}

/// How many jobs on a pane `text` builds outside the methods of the jobs.
fn jobs_built_outside_jobs(text: &str) -> usize {
    let text = outside_jobs(&without_tests(text));
    let count = |job: &str| {
        let job = job.to_lowercase();
        text.matches(&format!(".{job}_of(")).count() + text.matches(&format!("drive::{job}(")).count()
    };
    JOB_OWNERS.iter().map(|(job, _)| count(job)).sum()
}

/// The files that answer gpui's events in the player, the keys and the settings. They build the
/// job an event is for from the app, with `drive`.
const JOB_ENTRIES: [&str; 5] = ["src/keys.rs", "src/pip.rs", "src/shell/**", "src/viewer/ui.rs", "src/viewer/ui/**"];

/// The other files that still build a job on a pane, with how many they build. What comes back
/// from the background and what takes more than one job goes to `viewer/drive.rs`, so the list
/// only shrinks.
const JOBS_BUILT_ELSEWHERE: [(&str, usize); 14] = [
    ("src/app/screens.rs", 1),
    ("src/viewer/clock.rs", 1),
    ("src/viewer/follow.rs", 7),
    ("src/viewer/growing.rs", 1),
    ("src/viewer/hide.rs", 5),
    ("src/viewer/load.rs", 1),
    ("src/viewer/pages.rs", 4),
    ("src/viewer/playing.rs", 1),
    ("src/viewer/present.rs", 4),
    ("src/viewer/resize.rs", 5),
    ("src/viewer/scenes.rs", 2),
    ("src/viewer/session.rs", 1),
    ("src/viewer/sync.rs", 3),
    ("src/viewer/zoom.rs", 1),
];

/// A job on a pane is built in `viewer/drive.rs`, where an event comes in, or in a file on the
/// list above. A job that hands its work to a function elsewhere would otherwise still build the
/// other job through it.
#[test]
fn a_job_on_a_pane_is_built_in_few_places() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let here = |file: &str| format!("crates/rosier/{file}");
    let listed = JOBS_BUILT_ELSEWHERE.map(|(file, _)| file);
    let allowed = ["src/viewer/drive.rs", "src/viewer/test_jobs.rs", "src/ui_tests/**", "src/**/tests.rs"];
    let others = pattern(here("src/**")).except_all(allowed.into_iter().chain(JOB_ENTRIES).chain(listed).map(here));
    let rule = files_in(crate_dir).in_path(others).should().adhere_to(
        |file: &FileInfo| jobs_built_outside_jobs(&without_tests(&file.content)) == 0,
        "build the job in drive.rs",
    );
    assert_passes!(rule);
    // Where an event comes in, a job is built from the app and not from owners lent to it.
    let from_owners =
        |text: &str| JOB_OWNERS.iter().any(|(job, _)| text.contains(&format!(".{}_of(", job.to_lowercase())));
    for entry in JOB_ENTRIES {
        let rule = files_in(crate_dir).in_path(here(entry)).should().adhere_to(
            move |file: &FileInfo| !from_owners(&outside_jobs(&without_tests(&file.content))),
            "build it with drive",
        );
        assert_passes!(rule);
    }
    for (file, most) in JOBS_BUILT_ELSEWHERE {
        let built = jobs_built_outside_jobs(&std::fs::read_to_string(crate_dir.join(file)).unwrap());
        assert!(built <= most, "{file} builds {built} jobs, more than {most}: build them in drive.rs");
        assert!(built == most, "{file} builds {built} jobs now: make it so on JOBS_BUILT_ELSEWHERE");
    }
}

/// The functions in the viewer that take more arguments than clippy allows, by file. Such a function
/// lends many owners at once, which is what `viewer/drive.rs` is for, so the list only shrinks. The
/// jobs are left to `JOB_OWNERS`.
const WIDE_IN_THE_VIEWER: [(&str, usize); 6] = [
    ("src/viewer/loupe.rs", 1),
    ("src/viewer/ui.rs", 1),
    ("src/viewer/ui/controls.rs", 3),
    ("src/viewer/ui/controls/slider.rs", 1),
    ("src/viewer/ui/filmstrip.rs", 2),
    ("src/viewer/ui/recent.rs", 1),
];

/// The functions in `viewer/drive.rs` that take more arguments than clippy allows.
const WIDE_IN_DRIVE: [&str; 0] = [];

/// A function in the viewer that lends many owners at once is in `viewer/drive.rs` and named on
/// its list, or is one of those left elsewhere, which only go.
#[test]
fn the_viewer_lends_many_owners_in_one_place() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let wide = |text: &str| text.matches("clippy::too_many_arguments").count();
    let mut found: Vec<(String, usize)> = files_under(crate_dir.join("src/viewer"))
        .into_iter()
        .filter(|f| !["drive.rs", "test_jobs.rs", "jobs_on_a_pane.rs"].iter().any(|name| f.ends_with(name)))
        .map(|f| {
            let n = wide(&without_tests(&std::fs::read_to_string(&f).unwrap()));
            (f, n)
        })
        .filter(|(_, n)| *n > 0)
        .map(|(f, n)| (f.strip_prefix(crate_dir).unwrap().to_str().unwrap().to_owned(), n))
        .collect();
    found.sort();
    let listed: Vec<(String, usize)> = WIDE_IN_THE_VIEWER.iter().map(|(f, n)| (f.to_string(), *n)).collect();
    for (file, n) in &found {
        let most = listed.iter().find(|(f, _)| f == file).map_or(0, |(_, most)| *most);
        assert!(*n <= most, "{file} has {n} functions that lend many owners, more than {most}: put them in drive.rs");
    }
    assert_eq!(found, listed, "WIDE_IN_THE_VIEWER is the files with such functions, and how many each has");
    let drive = std::fs::read_to_string(crate_dir.join("src/viewer/drive.rs")).unwrap();
    let mut names = Vec::new();
    let mut lines = drive.lines();
    while let Some(line) = lines.next() {
        if line.contains("clippy::too_many_arguments") {
            let f = lines.by_ref().find(|l| l.contains("fn ")).unwrap();
            names.push(f.split_once("fn ").unwrap().1.split(['(', '<']).next().unwrap().to_owned());
        }
    }
    assert_eq!(names, WIDE_IN_DRIVE, "WIDE_IN_DRIVE names each function in drive.rs that lends many owners");
}

/// What reads the library says what is read and what waits. What the owners do with it is in
/// `app/intake`, so the reading knows neither the library screen nor the viewer nor the boards nor
/// the shell. What it learns it tells as a `Learned`, which the app shows.
#[test]
fn what_reads_the_library_knows_none_of_those_that_show_it() {
    stays_off("src/ingest.rs", &["src/browser.rs", "src/viewer.rs", "src/boards.rs", "src/shell.rs"]);
    // A callback gets the whole app, so the types do not stop it reaching in.
    for f in source_files()
        .into_iter()
        .filter(|f| f.ends_with("src/ingest.rs") || f.to_string_lossy().contains("/src/ingest/"))
    {
        let text = without_tests(&std::fs::read_to_string(&f).unwrap());
        for reach in [".viewer.", ".browser.", ".queues()", ".screens()", "impl Viewer", "impl Browser"] {
            assert!(!text.contains(reach), "{} reaches the owners that show the library: {reach}", f.display());
        }
    }
}

/// The proof that the lock is not up comes from the shell to what acts on it, and the parts that
/// keep state do not carry it around.
#[test]
fn what_keeps_state_does_not_hold_the_lock() {
    for from in ["src/pictures.rs", "src/ingest.rs", "src/saver.rs", "src/navigation.rs"] {
        stays_off(from, &["src/shell.rs"]);
    }
}

/// Only the record holds the saver, so whatever is kept goes by private mode first. The browser
/// keeps stars, tags and scenes through the record, which says what private mode leaves out. What
/// only draws or shows does not need the record at all.
#[test]
fn only_the_record_holds_the_saver() {
    let holders: Vec<PathBuf> = source_files()
        .into_iter()
        .filter(|f| {
            let text = without_tests(&std::fs::read_to_string(f).unwrap());
            text.contains(": Saver,") || text.contains(": crate::saver::Saver,")
        })
        .collect();
    let record = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/record.rs");
    assert_eq!(holders, [record]);
    for from in ["src/shell.rs", "src/pictures.rs", "src/pip.rs", "src/navigation.rs"] {
        stays_off(from, &["src/saver.rs", "src/record.rs"]);
    }
}

/// What finds the small files beside the database asks `Home`, not the saver, where they are.
#[test]
fn the_small_files_are_found_without_the_saver() {
    for from in ["src/lock.rs", "src/session.rs", "src/dirs.rs", "src/shell.rs", "src/browser.rs"] {
        stays_off(from, &["src/saver.rs"]);
    }
}

#[test]
fn the_grid_lays_out_files_without_the_database() {
    stays_off("src/grid.rs", &["src/db.rs"]);
}

/// The settings that turn a feature off. The rest of rosier asks `Features`, which are made of them
/// in one place.
const SWITCHES: [&str; 6] = ["favorites", "stars", "tags", "folder_colors", "boards", "seek_frames"];

/// Whether `text` reads one of the `SWITCHES` off the settings, as `settings.stars` does.
fn reads_a_switch(text: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices("settings").any(|(at, of)| {
        let rest = text[at + of.len()..].trim_start_matches("()").trim_start();
        let Some(rest) = rest.strip_prefix('.') else { return false };
        let name: String = rest.trim_start().chars().take_while(|&c| word(c)).collect();
        SWITCHES.contains(&name.as_str())
    })
}

/// Only the settings themselves, their session lines and their window read whether a feature is
/// on from its setting. The rest goes by `Features`, which turns a list off in one place.
#[test]
fn only_the_settings_read_the_switches_of_features() {
    // The files as they are, with the paths of their folders, in the workspace.
    let at = |path: &str| format!("crates/rosier/src/{path}");
    let own = ["prefs.rs", "session.rs", "shell/settings.rs", "shell/settings/**"];
    let tests = ["ui_tests.rs", "ui_tests/**", "**/tests.rs", "**/tests/**", "*_tests.rs"];
    let rule = files_in(env!("CARGO_MANIFEST_DIR"))
        .in_path(pattern(at("**")).except_all(own.into_iter().chain(tests).map(at)))
        .should()
        .adhere_to(|file| !reads_a_switch(&without_tests(&file.content)), "ask Features whether a feature is on");
    assert_passes!(rule);
    assert!(reads_a_switch("if self.base.settings.boards {") && reads_a_switch("settings().stars"));
    assert!(!reads_a_switch("settings.features().stars()") && !reads_a_switch("settings.starship"));
}

/// Whether `text` makes an `On`, the proof that a feature is on.
fn makes_a_proof(text: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices("On(").any(|(at, _)| !text[..at].ends_with(word))
}

/// The proof that a feature is on, which its actions ask for, is made where the features are
/// known to be on. Its field is private, so this holds the file to that too.
#[test]
fn only_the_features_make_their_proof() {
    let rule = files_in(&*SHIPPED)
        .in_path(pattern("src/**").except("src/features.rs"))
        .should()
        .adhere_to(|file| !makes_a_proof(&file.content), "get an On from Features, which makes it");
    assert_passes!(rule);
    assert!(makes_a_proof("Some(On(PhantomData))") && !makes_a_proof("TurnOn(x)"));
}

/// Which features are on goes by the settings and the lists of the library alone, below everything
/// that draws or keeps state.
#[test]
fn the_features_know_only_the_settings_and_the_lists() {
    let known = ["src/features.rs", "src/prefs.rs", "src/library.rs"];
    let rule = files_in(&*SHIPPED)
        .in_file("src/features.rs")
        .should_not()
        .depend_on_files()
        .in_path(pattern("src/**").except_all(known));
    assert_passes!(rule);
}

/// The owners of the window's state. Every new field goes into one of them.
const OWNERS: [&str; 8] = ["browser", "viewer", "pictures", "shell", "input", "window", "ingest", "record"];

/// `Rosier` holds the owners and no state of its own. There is no base that lends all of them at
/// once: a function borrows each owner it uses, so what it may change is in its arguments.
#[test]
fn the_main_object_holds_only_the_owners() {
    let app = std::fs::read_to_string(SHIPPED.join("src/app.rs")).unwrap();
    let held = |name: &str| -> Vec<String> {
        let body = app.split_once(&format!("struct {name} {{\n")).unwrap().1.split_once("\n}").unwrap().0;
        let field =
            |l: &str| Some(l.trim().rsplit_once(") ").map_or(l.trim(), |(_, f)| f).split_once(": ")?.0.to_string());
        body.lines().filter(|l| !l.trim_start().starts_with("//")).filter_map(field).collect()
    };
    let owners = [
        "nav", "lib", "settings", "pictures", "input", "window", "ingest", "record", "home", "tagging", "undo",
        "boards", "browser", "viewer", "shell",
    ];
    assert_eq!(held("Rosier"), owners);
    let project = archunit::metrics_in(SHIPPED.as_path()).analyze().unwrap();
    assert!(!project.types().iter().any(|t| t.simple_name() == "Base"), "a base lends every owner at once");
}

/// What keeps a part of the state, each with its file. A pane shows its `State` to all and lets
/// nobody change it.
const CLOSED: [(&str, &str); 14] = [
    ("boards.rs", "Boards"),
    ("browser.rs", "Browser"),
    ("ingest.rs", "Ingest"),
    ("input.rs", "Input"),
    ("library.rs", "Library"),
    ("pane.rs", "Pane"),
    ("navigation.rs", "Navigation"),
    ("pictures.rs", "Pictures"),
    ("record.rs", "Record"),
    ("saver.rs", "Saver"),
    ("scene_lists.rs", "Scenes"),
    ("shell.rs", "Shell"),
    ("viewer.rs", "Viewer"),
    ("window.rs", "MainWindow"),
];

/// The parts an owner shows whole, as these keep their own fields to themselves.
const PARTS_SHOWN: [(&str, &[&str]); 5] = [
    ("boards", &["stand", "desk", "shelf", "gallery", "plays", "carried", "work"]),
    ("browser", &["tiles", "grid", "search", "sidebar", "colors", "scenes", "plays"]),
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
        let tagging = [("browser", "self", "tagging"), ("browser", "this", "tagging")];
        for (folder, owner, part) in shown.chain(tagging) {
            if path.strip_prefix(&src).unwrap().with_extension("").starts_with(folder) {
                continue;
            }
            let field = text.split(&format!("{owner}.{part}.")).skip(1).find(|rest| {
                let rest = rest.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
                !rest.starts_with(['(', ':'])
            });
            assert_eq!(field.map(|f| f.get(..40)), None, "{owner}.{part} in {}", path.display());
            // Nor through a name it is lent to.
            for name in lent_names(&text, &format!("{owner}.{part};")) {
                let at = format!("{name}.");
                let mut pieces = text.split(&at).skip(1).zip(text.split(&at));
                let field = pieces.find(|(rest, before)| {
                    let own = !before.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.');
                    let named = rest.starts_with(|c: char| c.is_alphabetic() || c == '_');
                    let rest = rest.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
                    own && named && !rest.starts_with(['(', ':'])
                });
                assert_eq!(field.map(|f| f.0.get(..40)), None, "{owner}.{part} as {name} in {}", path.display());
            }
        }
    }
}

/// The names `place` is lent to, as in `let name = &mut self.place;`.
fn lent_names(text: &str, place: &str) -> Vec<String> {
    let pieces: Vec<&str> = text.split(place).collect();
    let lent = |before: &&str| {
        let (_, bound) = before.rsplit_once("let ")?;
        let (name, lent) = bound.split_once('=')?;
        let name = name.trim().trim_start_matches("mut ").trim();
        let lent = lent.trim().trim_start_matches('&').trim_start_matches("mut ");
        let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
        let path = |s: &str| s.is_empty() || s.trim_end_matches('.').split('.').all(plain);
        (plain(name) && path(lent)).then(|| name.to_string())
    };
    pieces[..pieces.len() - 1].iter().filter_map(lent).collect()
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
const NAME_EVERY_FIELD: [(&str, &str); 23] = [
    ("app/restore.rs", "toggle_private"),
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

/// How many methods `Rosier` has. They can reach everything, so this only goes down. A change to one
/// part is a method of that part, and a change to several is a function in `flows`.
const METHODS_OF_ROSIER: usize = 127;

#[test]
fn the_main_object_only_gets_smaller() {
    let project = archunit::metrics_in(SHIPPED.as_path()).analyze().unwrap();
    let rosier = project.types().iter().find(|t| t.simple_name() == "Rosier").unwrap();
    assert_eq!(rosier.methods().len() + rosier.associated_functions().len(), METHODS_OF_ROSIER);
}

/// How many owners `Rosier` holds. An owner that another one can hold goes into it, so this only
/// goes down.
const FIELDS_OF_ROSIER: f64 = 15.0;

#[test]
fn the_main_object_holds_no_more_owners() {
    let rule = archunit::metrics_in(SHIPPED.as_path())
        .for_types_matching("Rosier")
        .count()
        .field_count()
        .should_be_below_or_equal(FIELDS_OF_ROSIER);
    assert_passes!(rule);
}

/// The rules of a part that need no window. They are in a file of their own.
const RULES: [&str; 4] = ["lists.rs", "undo.rs", "viewer/hidden.rs", "viewer/routes.rs"];

/// A flow says in its arguments what it changes. With all of rosier or its base in hand it could
/// change the rest too, and with a context it could wait for something halfway.
#[test]
fn a_flow_borrows_only_what_it_changes() {
    stays_off("src/flows.rs", &["src/app.rs", "src/keys.rs", "src/shell.rs", "src/ui.rs", "src/ui_*.rs"]);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let rules = ["flows.rs"].into_iter().chain(RULES).map(|file| src.join(file));
    let files = files_under(src.join("flows")).into_iter().chain(rules);
    let mut seen = 0;
    for file in files {
        let text = without_tests(&std::fs::read_to_string(&file).unwrap());
        for word in ["gpui::", "Context<", "Rosier", "Base", "Viewer", "Saver", "window::", "async "] {
            assert!(!text.contains(word), "{} knows of {word}", file.display());
        }
        seen += 1;
    }
    assert!(seen > RULES.len() + 1);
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
    let lookups = [
        ("viewer/asked.rs", 1),
        ("viewer/drive.rs", 2),
        ("viewer/frames.rs", 1),
        ("viewer/split.rs", 2),
        ("viewer/work.rs", 2),
    ];
    assert_eq!(count("pane_of("), lookups.map(|(name, n)| (name.to_string(), n)));
}

/// The compiler says nothing of a function that a library offers and nobody calls. What another
/// program needs is opened when it comes.
#[test]
fn what_the_shared_crate_offers_is_used() {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let users = [
        every_file(root.join("crates/rosier/src")),
        every_file(root.join("crates/rosier-store/src")),
        every_file(root.join("fuzz/fuzz_targets")),
    ]
    .concat();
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

/// What is saved went through private mode first: only it makes a `Cleared`, and the saver takes
/// nothing else.
#[test]
fn only_private_mode_lets_a_mark_through() {
    let others = pattern("src/**").except("src/private_mode.rs");
    let rule = files_in(&*SHIPPED)
        .in_path(others)
        .should()
        .adhere_to(|file: &FileInfo| !file.content.contains("Cleared("), "make no Cleared of their own");
    assert_passes!(rule);
}

/// The saver writes what it is given and does not decide on private mode itself.
#[test]
fn the_saver_does_not_ask_about_private_mode() {
    // The shipped copy has the files of src/saver/ in it.
    let rule = files_in(&*SHIPPED).in_path("src/saver.rs").should().adhere_to(
        |file: &FileInfo| !file.content.contains("private.on()") && !file.content.contains("private.spell()"),
        "leave private mode to PrivateMode",
    );
    assert_passes!(rule);
}

/// The files that still ask whether private mode is on, each for itself. The list only gets
/// shorter: what private mode keeps back belongs in `PrivateMode`, and a new feature asks it there.
const ASK_ABOUT_PRIVATE_MODE: [&str; 26] = [
    "src/app/marks.rs",
    "src/app/restore.rs",
    "src/app.rs",
    "src/boards/list.rs",
    "src/boards/panes.rs",
    "src/boards.rs",
    "src/browser/saved.rs",
    "src/browser/tags.rs",
    "src/browser/tiles.rs",
    "src/browser/ui/status.rs",
    "src/ingest/readers.rs",
    "src/ingest/sources.rs",
    "src/scene_lists.rs",
    "src/shell/settings/pages.rs",
    "src/viewer/clock.rs",
    "src/viewer/column.rs",
    "src/viewer/frames.rs",
    "src/viewer/load.rs",
    "src/viewer/loops.rs",
    "src/viewer/pages.rs",
    "src/viewer/places.rs",
    "src/viewer/playing.rs",
    "src/viewer/recent.rs",
    "src/viewer/split.rs",
    "src/viewer/steps.rs",
    "src/viewer/ui/top.rs",
];

#[test]
fn no_more_files_ask_about_private_mode() {
    // The files as they are, as the shipped copy puts each folder into one file.
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let here = |file: &str| format!("crates/rosier/{file}");
    let others = pattern(here("src/**")).except_all(
        ASK_ABOUT_PRIVATE_MODE
            .into_iter()
            .chain(["src/private_mode.rs", "src/ui_tests/**", "src/**/tests.rs"])
            .map(here),
    );
    let asks = |text: &str| {
        ["private.on()", "private.spell()", "private().on()", "private().spell()"].iter().any(|a| text.contains(a))
    };
    let rule = files_in(crate_dir)
        .in_path(others)
        .should()
        .adhere_to(move |file: &FileInfo| !asks(&file.content), "leave private mode to PrivateMode");
    assert_passes!(rule);
    let gone: Vec<_> = ASK_ABOUT_PRIVATE_MODE
        .iter()
        .filter(|f| !std::fs::read_to_string(crate_dir.join(f)).is_ok_and(|text| asks(&text)))
        .collect();
    assert!(gone.is_empty(), "{gone:?} no longer ask: take them off the list");
}

/// A row of stars to rate with is drawn by `ui::star` alone, so the tiles, the bar of the files
/// chosen and the player's bar look alike. The others are the icon of the list of stars in the
/// sidebar and of the star on GitHub.
#[test]
fn stars_are_drawn_in_one_place() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let here = |file: &str| format!("crates/rosier/{file}");
    let others = pattern(here("src/**")).except_all(
        ["src/ui.rs", "src/browser/sidebar.rs", "src/shell/settings/support.rs", "src/ui_tests/**"].map(here),
    );
    let rule = files_in(crate_dir).in_path(others).should().adhere_to(
        |file: &FileInfo| !file.content.contains("Icon::StarFill") && !file.content.contains("Icon::Star,"),
        "draw stars with ui::star",
    );
    assert_passes!(rule);
}

/// The heart of a file is drawn by `ui::heart` alone, so it shows what a click does everywhere
/// alike. The other is the heart of the sponsors' page.
#[test]
fn hearts_are_drawn_in_one_place() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let here = |file: &str| format!("crates/rosier/{file}");
    let others =
        pattern(here("src/**")).except_all(["src/ui.rs", "src/shell/settings/support.rs", "src/ui_tests/**"].map(here));
    let rule = files_in(crate_dir)
        .in_path(others)
        .should()
        .adhere_to(|file: &FileInfo| !file.content.contains("Icon::HeartFill"), "draw hearts with ui::heart");
    assert_passes!(rule);
}

/// The structs in `text` with a field that only tests build.
fn structs_with_test_fields(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut within: Option<(&str, &str)> = None;
    for line in text.lines() {
        let code = line.trim_start();
        let indent = &line[..line.len() - code.len()];
        match within {
            None => {
                let Some((before, after)) = code.split_once("struct ") else { continue };
                if (before.is_empty() || before.starts_with("pub")) && code.ends_with('{') {
                    let name = after.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap();
                    within = Some((name, indent));
                }
            }
            Some((_, at)) if code == "}" && indent == at => within = None,
            Some((name, _)) => {
                if code.starts_with("#[cfg(") && code.contains("test") && !found.contains(&name) {
                    found.push(name);
                }
            }
        }
    }
    found
}

/// The files whose structs still have fields only tests build. The list only gets shorter: what
/// a test counts, holds back or sets goes in `probe`, beside the app.
const TEST_FIELDS: [&str; 5] =
    ["src/entries.rs", "src/ingest.rs", "src/saver/session_file.rs", "src/thumbcache.rs", "src/thumbpool.rs"];

/// What the app is made of is the same in the tests. A count or a gate of a test is kept in
/// `probe`, not in a field of the app.
#[test]
fn the_structs_of_the_app_have_no_fields_for_tests() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let here = |file: &str| format!("crates/rosier/{file}");
    let tests = ["src/ui_tests.rs", "src/ui_tests/**", "src/**/tests/**", "src/*tests.rs", "src/**/*tests.rs"];
    let others = pattern(here("src/**")).except_all(TEST_FIELDS.into_iter().chain(tests).map(here));
    let rule = files_in(crate_dir).in_path(others).should().adhere_to(
        |file: &FileInfo| structs_with_test_fields(&file.content).is_empty(),
        "keep what a test counts or holds in probe",
    );
    assert_passes!(rule);
    let gone: Vec<_> = TEST_FIELDS
        .iter()
        .filter(|f| {
            std::fs::read_to_string(crate_dir.join(f)).is_ok_and(|text| structs_with_test_fields(&text).is_empty())
        })
        .collect();
    assert!(gone.is_empty(), "{gone:?} have no fields for tests any more: take them off the list");
    let base = "pub(crate) struct Base {\n    screen: Screen,\n    #[cfg(test)]\n    loads: usize,\n}\n";
    assert_eq!(structs_with_test_fields(base), ["Base"]);
    assert!(structs_with_test_fields("#[cfg(test)]\nstruct Gate {\n    name: &'static str,\n}\n").is_empty());
}

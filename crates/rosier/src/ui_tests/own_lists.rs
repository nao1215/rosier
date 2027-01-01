//! Each pane goes through the list it was opened from, whatever the library shows since.

use super::opening::read_again;
use super::prompts::{found, kept, prompted};
use super::stacks::{names, taken};
use super::*;
use crate::query::Query;
use rosier_media::book::Layout;
use rosier_media::test_dir::from_root;

/// A library of these files in one folder. A picture is as large a file as its place says, the
/// first the largest.
fn library(cx: &mut TestAppContext, files: &[&str]) -> (Harness, PathBuf) {
    let dir = TempDir::new("own-lists");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    files.iter().enumerate().for_each(|(k, name)| put(&src.join(name), 9 - k as u32));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let all = |r: &Rosier| (r.base.lib.entries().len() == files.len() && !r.base.ingest.is_reading()).then_some(());
    assert!(h.wait_for(all).is_some());
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    (h, src)
}

fn put(path: &Path, size: u32) {
    match path.extension().unwrap().to_str() {
        Some("mp4" | "webm") => _ = std::fs::copy(from_root("tests/fixtures/clip.webm"), path).unwrap(),
        Some("CR2") => {
            picture(&path.with_extension("tmp.jpg"), 30, 40, 7);
            std::fs::rename(path.with_extension("tmp.jpg"), path).unwrap();
        }
        _ => picture(path, 30 * size, 40 * size, size as u8),
    }
}

fn at(h: &mut Harness, dir: &Path, name: &str) -> EntryIx {
    h.read(|r| r.base.lib.find(&dir.join(name))).unwrap()
}

/// Opens `i` from the list `scope` in pane `ix`.
fn open(h: &mut Harness, ix: usize, scope: Scope, i: EntryIx) {
    h.update(|r, cx| {
        r.screens().browse(Some(ix), cx);
        r.set_scope(scope, cx);
        r.open(i, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[ix].on_screen().then_some(())).is_some());
}

fn sort(h: &mut Harness, by: SortBy) {
    h.update(|r, _| {
        r.browser.set_sort(by);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
}

fn look_for(h: &mut Harness, text: &str) {
    h.update(|r, _| {
        r.browser.look_for(Query::new(text, false));
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
}

fn favor(h: &mut Harness, files: &[EntryIx]) {
    h.update(|r, cx| files.iter().for_each(|&i| r.marker().toggle_favorite(On::test(), i, cx)));
}

fn list(h: &mut Harness, ix: usize) -> Vec<String> {
    names(h, |r| r.viewer.panes[ix].items.clone())
}

#[gpui::test]
fn another_picture_opened_brings_the_new_order_of_the_stars_too(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let [a, b, c, d] = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"].map(|n| at(&mut h, &dir, n));
    h.update(|r, cx| {
        [a, b, c, d].into_iter().for_each(|i| r.browser.set_rating(On::test(), &mut r.base, i, 5, cx));
        r.set_split(2, cx);
    });
    open(&mut h, 0, Scope::Rated, b);
    open(&mut h, 1, Scope::Rated, a);
    h.keys("escape");
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, c, 4, cx));
    h.update(|r, cx| r.open(b, cx));
    assert_eq!([list(&mut h, 0), list(&mut h, 1)], [["a.jpg", "b.jpg", "d.jpg", "c.jpg"]; 2]);
}

#[gpui::test]
fn all_files_opened_again_leave_the_favorites_in_their_order(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
    let [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a, c, b]);
    h.update(|r, cx| r.set_split(2, cx));
    open(&mut h, 0, Scope::Favorites, a);
    open(&mut h, 1, Scope::All, a);
    h.keys("escape");
    h.update(|r, cx| r.open(a, cx));
    assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg", "b.jpg"]);
    assert_eq!(list(&mut h, 1), ["a.jpg", "b.jpg", "c.jpg"]);
}

/// The library is back on all files, and the pane on the pictures of the favorites.
#[gpui::test]
fn favorite_pictures_are_that_after_a_restart(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.mp4", "c.jpg"]);
    let [a, b, c] = ["a.jpg", "b.mp4", "c.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a, b, c]);
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.browser.filter_kind(KindFilter::Photos);
    });
    open(&mut h, 0, Scope::Favorites, a);
    h.update(|r, _| r.browser.filter_kind(KindFilter::All));
    open(&mut h, 1, Scope::All, c);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg"]);
    assert_eq!(list(&mut h, 1), ["a.jpg", "b.mp4", "c.jpg"]);
}

#[gpui::test]
fn a_raw_file_that_was_searched_for_is_back_after_a_restart(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.CR2", "a.jpg", "c.jpg"]);
    let raw = at(&mut h, &dir, "a.CR2");
    look_for(&mut h, ".cr2");
    h.update(|r, cx| r.open(raw, cx));
    h.settle();
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    assert_eq!(list(&mut h, 0), ["a.CR2"]);
}

/// Put aside or on screen, with the library on something else.
#[gpui::test]
fn favorites_put_back_keep_to_their_sort_behind_another_list(cx: &mut TestAppContext) {
    for away in [true, false] {
        let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
        let [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
        favor(&mut h, &[a, b, c]);
        sort(&mut h, SortBy::Size);
        h.update(|r, cx| r.set_split(2, cx));
        open(&mut h, 1, Scope::Favorites, a);
        sort(&mut h, SortBy::Name);
        open(&mut h, 0, Scope::All, b);
        if away {
            h.update(|r, cx| r.set_split(1, cx));
        }
        favor(&mut h, &[b]);
        favor(&mut h, &[b]);
        h.update(|r, cx| r.set_split(2, cx));
        assert_eq!(list(&mut h, 1), ["a.jpg", "b.jpg", "c.jpg"], "away {away}");
    }
}

/// The two side by side are those next to each other once the new one took its place.
#[gpui::test]
fn a_new_favorite_comes_between_two_side_by_side(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
    let [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a, c]);
    h.update(|r, cx| r.set_split(2, cx));
    open(&mut h, 0, Scope::All, b);
    sort(&mut h, SortBy::Size);
    open(&mut h, 1, Scope::Favorites, a);
    let two = Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| {
        r.viewer
            .reader_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                1,
            )
            .set_layout(Some(two), cx);
    });
    assert!(h.wait_frame(1));
    let loads = probe::counted(Count::Loads);
    favor(&mut h, &[b]);
    assert_eq!(list(&mut h, 1), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(probe::counted(Count::Loads) > loads, "still the two from before");
}

#[gpui::test]
fn what_is_not_finished_takes_in_no_picture(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.mp4", "c.mp4"]);
    let a = at(&mut h, &dir, "a.mp4");
    h.update(|r, cx| {
        r.set_scope(Scope::Unfinished, cx);
        r.open(a, cx);
    });
    h.keys("escape");
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    put(&dir.join("b.jpg"), 2);
    put(&dir.join("d.mp4"), 2);
    read_again(&mut h);
    assert_eq!(list(&mut h, 0), ["a.mp4", "c.mp4", "d.mp4"]);
}

#[gpui::test]
fn a_raw_file_stays_out_of_a_search_for_jpegs(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.CR2", "a.jpg", "c.jpg"]);
    let a = at(&mut h, &dir, "a.jpg");
    look_for(&mut h, ".jpg");
    h.update(|r, cx| r.open(a, cx));
    std::fs::remove_file(dir.join("a.jpg")).unwrap();
    read_again(&mut h);
    assert_eq!(list(&mut h, 0), ["c.jpg"]);
}

/// The one on screen may be hidden too, and stays. A deleted tag has the library change its
/// list as well.
#[gpui::test]
fn hidden_pictures_leave_a_pane_that_is_on_one_of_them(cx: &mut TestAppContext) {
    for by_tag in [false, true] {
        let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
        let all = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
        let mut scope = Scope::All;
        if by_tag {
            for i in all {
                let id = h.read(|r| r.base.lib.entries()[i].id);
                h.update(|r, _| {
                    let marked = r.base.lib.change_tags(crate::tags::Change::Put { id, name: "owl".into(), on: true });
                    r.base.keep(marked);
                });
            }
            scope = Scope::Tag(Some("owl".into()));
        }
        open(&mut h, 0, scope, all[0]);
        h.keys("escape");
        h.update(|r, cx| all[..2].iter().for_each(|&i| r.marker().toggle_tile_hidden(i, cx)));
        h.update(|r, cx| if by_tag { r.marker().delete_tag("owl", cx) } else { r.set_scope(Scope::Favorites, cx) });
        assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg"], "by tag {by_tag}");
    }
}

#[gpui::test]
fn a_hide_undone_after_another_list_was_shown_is_in_its_place(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let [a, b] = ["a.jpg", "b.jpg"].map(|n| at(&mut h, &dir, n));
    open(&mut h, 0, Scope::All, b);
    h.keys("escape");
    h.update(|r, cx| r.marker().toggle_tile_hidden(a, cx));
    h.update(|r, cx| r.go_split(cx));
    h.update(|r, cx| r.marker().hide_shown(0, cx));
    h.keys("escape");
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.marker().unhide_last(cx));
    assert_eq!(list(&mut h, 0), ["b.jpg", "c.jpg", "d.jpg"]);
}

#[gpui::test]
fn a_new_photo_is_where_its_date_puts_it(cx: &mut TestAppContext) {
    let mut h = taken(cx, &[("a.jpg", "2024:01:01 10:00:00"), ("c.jpg", "2022:01:01 10:00:00")]);
    let dir = h.read(|r| r.base.lib.sources()[0].path.clone());
    sort(&mut h, SortBy::Taken);
    let a = at(&mut h, &dir, "a.jpg");
    h.update(|r, cx| r.open(a, cx));
    let new = dir.join("b.jpg");
    std::fs::write(&new, rosier_media::camera::tests::jpeg_taken_at("2023:01:01 10:00:00")).unwrap();
    read_again(&mut h);
    let known = |r: &Rosier| r.base.lib.learned.taken(r.base.lib.entries()[r.base.lib.find(&new)?].id);
    assert!(h.wait_for(known).is_some());
    h.settle();
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.jpg"]);
}

#[gpui::test]
fn a_picture_made_with_a_word_searched_away_leaves_the_pane(cx: &mut TestAppContext) {
    let dir = TempDir::new("searched-away");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    ["a.png", "c.png"].iter().for_each(|n| prompted(&src.join(n), "saffron fields"));
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 2).then_some(())).is_some());
    h.update(|r, cx| r.set_settings(|s| s.search_prompts ^= true, cx));
    assert_eq!(found(&mut h, ".png -fox"), ["a.png", "c.png"]);
    h.update(|r, cx| r.open(r.browser.tiles.shown()[0], cx));
    prompted(&src.join("b.png"), "a fox");
    prompted(&src.join("d.png"), "a whale");
    read_again(&mut h);
    assert!(h.wait_for(|r| (r.base.ingest.prompts_left().is_none()).then_some(())).is_some());
    h.settle();
    assert_eq!(list(&mut h, 0), ["a.png", "c.png", "d.png"]);
}

/// A picture joins a pane of a search once its prompt is read, also with another list in the
/// library.
#[gpui::test]
fn a_prompt_read_later_joins_a_list_that_is_not_shown(cx: &mut TestAppContext) {
    let dir = TempDir::new("prompt-later");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(src.join("in")).unwrap();
    prompted(&src.join("in/b.png"), "a fox");
    prompted(&src.join("in/fox.png"), "a whale");
    prompted(&src.join("other.png"), "a whale");
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 3).then_some(())).is_some());
    let folder = h.read(|r| r.base.lib.sources()[0].path.join("in"));
    let fox = at(&mut h, &folder, "fox.png");
    h.update(|r, cx| {
        r.set_settings(|s| s.search_prompts ^= true, cx);
        r.set_scope(Scope::Folder(folder.clone()), cx);
        r.browser.look_for(Query::new("fox", true));
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(fox, cx);
        r.screens().browse(None, cx);
        r.set_scope(Scope::All, cx);
        r.queues().read_prompts(cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].items.len() == 2).then_some(())).is_some());
    assert_eq!(list(&mut h, 0), ["b.png", "fox.png"]);
}

/// The search keeps what is in the box now, though it finds the same as before.
#[gpui::test]
fn a_search_that_finds_the_same_is_kept_as_typed(cx: &mut TestAppContext) {
    let (mut h, _) = library(cx, &["a.jpg", "b.jpg"]);
    for text in ["seed:123", "seed123"] {
        h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_text(text, cx)));
        h.settle();
    }
    assert_eq!(h.read(|r| r.browser.listing().query.typed().to_owned()), "seed123");
}

/// A file goes back behind the one it was behind, also after the dates that came in moved that.
#[gpui::test]
fn a_hide_undone_follows_the_new_order_of_the_dates(cx: &mut TestAppContext) {
    let day = |d: u32| format!("2024:01:0{d} 10:00:00");
    let (a, b, c) = (day(1), day(2), day(3));
    let mut h = taken(cx, &[("a.jpg", &a), ("b.jpg", &b), ("c.jpg", &c)]);
    let dir = h.read(|r| r.base.lib.sources()[0].path.clone());
    sort(&mut h, SortBy::Taken);
    let [first, middle] = ["a.jpg", "b.jpg"].map(|n| at(&mut h, &dir, n));
    open(&mut h, 0, Scope::All, middle);
    h.update(|r, cx| r.marker().hide_shown(0, cx));
    assert_eq!(list(&mut h, 0), ["c.jpg", "a.jpg"]);
    h.update(|r, cx| {
        let id = r.base.lib.entries()[first].id;
        let late = r.base.lib.learned.taken(id).unwrap() + 9 * 86_400;
        r.base.lib.learned.learn_taken(id, late);
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.queues().order(|_| true, None, cx);
        r.marker().unhide_last(cx);
    });
    assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg", "b.jpg"]);
}

#[gpui::test]
fn a_hide_undone_follows_a_new_favorite(cx: &mut TestAppContext) {
    for away in [true, false] {
        let (mut h, dir) = library(cx, &["d.jpg", "a.jpg", "b.jpg", "c.jpg"]);
        let [d, a, b, c] = ["d.jpg", "a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
        favor(&mut h, &[a, b, c]);
        sort(&mut h, SortBy::Size);
        h.update(|r, cx| r.set_split(2, cx));
        open(&mut h, 1, Scope::Favorites, a);
        open(&mut h, 0, Scope::Favorites, b);
        if away {
            h.update(|r, cx| r.set_split(1, cx));
        }
        h.update(|r, cx| r.marker().hide_shown(0, cx));
        favor(&mut h, &[d]);
        h.update(|r, cx| {
            r.marker().unhide_last(cx);
            r.set_split(2, cx);
        });
        assert_eq!([list(&mut h, 0), list(&mut h, 1)], [["d.jpg", "a.jpg", "b.jpg", "c.jpg"]; 2], "away {away}");
    }
}

/// A pane opened from a search in private mode goes on to another file after that mode. The
/// session does not have the search.
#[gpui::test]
fn a_search_of_private_mode_is_not_kept(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.png"]);
    let a = at(&mut h, &dir, "a.jpg");
    h.update(|r, cx| r.toggle_private(cx));
    look_for(&mut h, ".jpg");
    open(&mut h, 0, Scope::All, a);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer
            .stepper_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                0,
            )
            .by_hand(1, cx);
    });
    h.settle();
    h.update(|r, _| r.save_session());
    let session = h.read(|r| std::fs::read_to_string(r.base.home.session()).unwrap());
    assert!(session.contains("b.jpg") && !session.contains("pane-search"), "{session}");
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.png"]);
}

/// The same when the picture is opened after that mode. What is typed then is kept again.
#[gpui::test]
fn a_search_typed_in_private_mode_is_not_kept_later(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.png"]);
    let a = at(&mut h, &dir, "a.jpg");
    let session = |h: &mut Harness, text: &str| {
        h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_text(text, cx)));
        h.settle();
        if h.read(|r| r.base.record.private().on()) {
            h.update(|r, cx| r.toggle_private(cx));
        }
        open(h, 0, Scope::All, a);
        h.settle();
        h.update(|r, _| r.save_session());
        h.read(|r| std::fs::read_to_string(r.base.home.session()).unwrap())
    };
    h.update(|r, cx| r.toggle_private(cx));
    let hushed = session(&mut h, ".jpg");
    assert!(hushed.contains("a.jpg") && !hushed.contains("pane-search"), "{hushed}");
    // The same search spelled in another way, over one that is not hushed.
    h.keys("escape");
    let told = session(&mut h, "a.j");
    assert!(told.contains("pane-search a.j"), "{told}");
    h.keys("escape");
    h.update(|r, cx| r.toggle_private(cx));
    let hushed = session(&mut h, "A-j");
    assert!(!hushed.contains("A-j"), "{hushed}");
    h.keys("escape");
    let told = session(&mut h, "a.jp");
    assert!(told.contains("pane-search"), "{told}");
}

/// A pane opened from the wide pictures takes in a new one, though the library shows all by then.
#[gpui::test]
fn a_new_wide_picture_joins_a_list_of_wide_ones_that_is_not_shown(cx: &mut TestAppContext) {
    let dir = TempDir::new("wide-later");
    let src = dir.0.join("Pictures");
    ["a.jpg", "c.jpg"].iter().for_each(|n| picture(&src.join(n), 60, 30, 1));
    picture(&src.join("tall.jpg"), 30, 60, 1);
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 3).then_some(())).is_some());
    h.update(|r, cx| {
        r.browser.filter_orientation(crate::library::Orientation::Wide);
        r.queues().read_shapes(cx);
    });
    let wide = |r: &Rosier| r.base.lib.list(r.browser.listing()).len() == 2;
    assert!(h.wait_for(|r| wide(r).then_some(())).is_some());
    h.update(|r, _| r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging));
    h.update(|r, cx| r.open(r.browser.tiles.shown()[0], cx));
    assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg"]);
    h.keys("escape");
    h.update(|r, _| {
        r.browser.filter_orientation(crate::library::Orientation::All);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    picture(&src.join("b.jpg"), 60, 30, 1);
    read_again(&mut h);
    let joined = h.wait_for(|r| (r.viewer.panes[0].items.len() == 3).then_some(()));
    assert_eq!((joined, list(&mut h, 0)), (Some(()), ["a.jpg", "b.jpg", "c.jpg"].map(String::from).to_vec()));
}

/// The same for a search in the prompts, once the search box is empty.
#[gpui::test]
fn a_new_prompt_joins_a_search_that_is_not_shown(cx: &mut TestAppContext) {
    let dir = TempDir::new("prompt-cleared");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    ["a.png", "c.png"].iter().for_each(|n| prompted(&src.join(n), "a fox"));
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 2).then_some(())).is_some());
    h.update(|r, cx| r.set_settings(|s| s.search_prompts ^= true, cx));
    assert_eq!(found(&mut h, "fox"), ["a.png", "c.png"]);
    h.update(|r, cx| r.open(r.browser.tiles.shown()[0], cx));
    h.keys("escape");
    look_for(&mut h, "");
    prompted(&src.join("b.png"), "a fox");
    read_again(&mut h);
    let joined = h.wait_for(|r| (r.viewer.panes[0].items.len() == 3).then_some(()));
    assert_eq!((joined, list(&mut h, 0)), (Some(()), ["a.png", "b.png", "c.png"].map(String::from).to_vec()));
}

/// Favorites changed while their pane is away are in the order of the list once it is back.
#[gpui::test]
fn favorites_changed_while_a_pane_is_away_are_in_order(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "d.jpg", "b.jpg", "c.jpg"]);
    let [a, d, b, c] = ["a.jpg", "d.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a, b, c]);
    sort(&mut h, SortBy::Size);
    h.update(|r, cx| r.set_split(2, cx));
    open(&mut h, 0, Scope::All, a);
    open(&mut h, 1, Scope::Favorites, a);
    assert_eq!(list(&mut h, 1), ["a.jpg", "b.jpg", "c.jpg"]);
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
    });
    favor(&mut h, &[b]);
    favor(&mut h, &[d]);
    h.update(|r, cx| r.set_split(2, cx));
    assert_eq!(list(&mut h, 1), ["a.jpg", "d.jpg", "c.jpg"]);
}

/// The RAW file that gets the mark of its JPEG joins a pane that goes through RAW favorites.
#[gpui::test]
fn a_raw_favorite_joins_a_list_of_raw_favorites(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.CR2", "b.CR2", "b.jpg"]);
    let [a, jpeg] = ["a.CR2", "b.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a]);
    look_for(&mut h, ".cr2");
    open(&mut h, 0, Scope::Favorites, a);
    assert_eq!(list(&mut h, 0), ["a.CR2"]);
    h.keys("escape");
    look_for(&mut h, "");
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    favor(&mut h, &[jpeg]);
    assert_eq!(list(&mut h, 0), ["a.CR2", "b.CR2"]);
}

/// A hidden picture opened from outside stays in the list of its pane when it is renamed.
#[gpui::test]
fn a_hidden_picture_asked_for_stays_as_it_is_renamed(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
    let b = at(&mut h, &dir, "b.jpg");
    h.update(|r, cx| r.marker().toggle_hidden(b, cx));
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join("b.jpg")],
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.jpg"]);
    std::fs::rename(dir.join("b.jpg"), dir.join("bb.jpg")).unwrap();
    read_again(&mut h);
    assert_eq!(list(&mut h, 0), ["a.jpg", "bb.jpg", "c.jpg"]);
}

/// A folder renamed as a picture comes into it. The pane that goes through it has both.
#[gpui::test]
fn a_new_picture_in_a_renamed_folder_joins_its_list(cx: &mut TestAppContext) {
    let dir = TempDir::new("renamed-new");
    let src = dir.0.join("Pictures");
    ["in/a.jpg", "in/c.jpg", "other.jpg"]
        .iter()
        .enumerate()
        .for_each(|(k, n)| picture(&src.join(n), 30 + k as u32, 30, 1));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 3).then_some(())).is_some());
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let a = at(&mut h, &root.join("in"), "a.jpg");
    open(&mut h, 0, Scope::Folder(root.join("in")), a);
    h.keys("escape");
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    std::fs::rename(root.join("in"), root.join("out")).unwrap();
    picture(&root.join("out/b.jpg"), 50, 30, 1);
    read_again(&mut h);
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.jpg"]);
}

/// The way back of a shuffle goes to the RAW file whose JPEG went, as the list does.
#[gpui::test]
fn the_way_back_goes_to_the_raw_file_of_a_deleted_jpeg(cx: &mut TestAppContext) {
    for (away, both) in [(true, false), (false, false), (true, true), (false, true)] {
        let (mut h, dir) = library(cx, &["a.jpg", "b.CR2", "b.jpg", "c.CR2", "c.jpg", "d.jpg"]);
        let [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
        h.update(|r, cx| r.set_split(2, cx));
        open(&mut h, 0, Scope::All, a);
        open(&mut h, 1, Scope::All, b);
        h.update(|r, cx| {
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
            while !r.viewer.panes[1].shuffled() {
                r.viewer
                    .stepper_of(
                        &mut r.base.lib,
                        &r.base.settings,
                        &mut r.base.record,
                        &r.base.nav,
                        &mut r.base.ingest,
                        &r.base.home,
                        &mut r.base.window,
                        &mut r.base.tagging,
                        1,
                    )
                    .cycle_play_order(cx);
            }
        });
        assert!(h.read(|r| r.viewer.panes[1].steps_at_random()), "the case this is about");
        h.update(|r, cx| {
            let to = r.viewer.panes[1].items.iter().position(|&i| i == c).unwrap();
            r.viewer.panes[1].jump_by_hand(to);
            r.viewer
                .opener_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    1,
                )
                .load(cx);
        });
        if away {
            h.update(|r, cx| {
                r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
                r.set_split(1, cx);
            });
        }
        std::fs::remove_file(dir.join("b.jpg")).unwrap();
        // Also as the one on screen goes, and the next comes.
        if both {
            std::fs::remove_file(dir.join("c.jpg")).unwrap();
        }
        read_again(&mut h);
        if away {
            h.update(|r, cx| r.set_split(2, cx));
        }
        h.update(|r, cx| {
            r.viewer
                .stepper_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    1,
                )
                .by_hand(-1, cx);
        });
        let on = names(&mut h, |r| r.viewer.panes[1].current().into_iter().collect());
        assert_eq!(on, ["b.CR2"], "away {away}, both {both}");
    }
}

/// A pane lent to the board keeps the order it was opened in, though the one that stands in its
/// place goes through another list in the order of that.
#[gpui::test]
fn a_lent_pane_keeps_an_order_that_is_not_its_lists(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let [a, b, c, d] = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"].map(|n| at(&mut h, &dir, n));
    h.update(|r, cx| [a, b, c].into_iter().for_each(|i| r.browser.set_rating(On::test(), &mut r.base, i, 5, cx)));
    open(&mut h, 0, Scope::Rated, a);
    h.keys("escape");
    // The list goes on without the pane.
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, b, 3, cx));
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.jpg"]);
    let mut b = super::board::open_of(h, cx);
    b.put(&["c.jpg", "d.jpg"]);
    b.keys("ctrl-a p");
    assert!(b.h.wait_for(|r| (r.viewer.panes.len() == 2 && r.boards.lent_panes().is_some()).then_some(())).is_some());
    open(&mut b.h, 0, Scope::All, d);
    put(&dir.join("e.jpg"), 3);
    read_again(&mut b.h);
    assert_eq!(list(&mut b.h, 0), ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]);
    b.h.update(|r, cx| r.back_from_board(cx));
    assert_eq!(list(&mut b.h, 0), ["a.jpg", "b.jpg", "c.jpg"]);
}

/// A picture that a search leaves out once its prompt is known goes from the pane, also when the
/// library was listed for another reason in between.
#[gpui::test]
fn a_prompt_known_before_other_files_came_still_leaves_the_pane(cx: &mut TestAppContext) {
    let dir = TempDir::new("prompt-between");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    ["a.png", "b.png", "c.png"].iter().for_each(|n| prompted(&src.join(n), "saffron fields"));
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 3).then_some(())).is_some());
    h.update(|r, cx| r.set_settings(|s| s.search_prompts ^= true, cx));
    assert_eq!(found(&mut h, ".png -fox"), ["a.png", "b.png", "c.png"]);
    h.update(|r, cx| r.open(r.browser.tiles.shown()[0], cx));
    h.keys("escape");
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    // Read by now, and not listed yet.
    let b = h.read(|r| r.base.lib.entries().named("b.png").unwrap());
    h.update(|r, _| {
        let id = r.base.lib.entries()[b].id;
        r.base.lib.learned.learn_prompt(id, crate::query::fold("a fox"));
    });
    prompted(&src.join("d.png"), "a whale");
    read_again(&mut h);
    assert!(h.wait_for(|r| r.base.ingest.prompts_left().is_none().then_some(())).is_some());
    h.settle();
    assert_eq!(list(&mut h, 0), ["a.png", "c.png", "d.png"]);
}

/// A favorite added while the others are gone through two by two at random leaves their order.
#[gpui::test]
fn a_spread_at_random_stays_as_a_favorite_is_added(cx: &mut TestAppContext) {
    let files = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg", "z.jpg"];
    let (mut h, dir) = library(cx, &files);
    let at = files.map(|n| at(&mut h, &dir, n));
    favor(&mut h, &at[..6]);
    open(&mut h, 0, Scope::Favorites, at[0]);
    let spread = Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| {
        r.viewer
            .reader_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                0,
            )
            .set_layout(Some(spread), cx);
        while !r.viewer.panes[0].shuffled() {
            r.viewer
                .stepper_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    0,
                )
                .cycle_play_order(cx);
        }
        r.viewer
            .stepper_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                0,
            )
            .by_hand(1, cx);
        r.viewer
            .stepper_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                0,
            )
            .by_hand(1, cx);
    });
    assert!(h.wait_frame(0));
    let on = |h: &mut Harness| (list(h, 0), names(h, |r| r.viewer.panes[0].current().into_iter().collect()));
    let (mut before, showed) = on(&mut h);
    favor(&mut h, &at[6..]);
    before.push("z.jpg".into());
    assert_eq!(on(&mut h), (before, showed));
}

/// A folder of generated pictures, each with the prompt beside its name, once prompts are searched.
fn made(cx: &mut TestAppContext, files: &[(&str, &str)]) -> (Harness, PathBuf) {
    let dir = TempDir::new("own-prompts");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    files.iter().for_each(|(name, prompt)| prompted(&src.join(name), prompt));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == files.len()).then_some(())).is_some());
    h.update(|r, cx| r.set_settings(|s| s.search_prompts ^= true, cx));
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    (h, src)
}

/// What is read after private mode is kept. A search of that mode does not have it read.
#[gpui::test]
fn a_search_of_private_mode_has_no_prompt_read_after_it(cx: &mut TestAppContext) {
    let (mut h, dir) = made(cx, &[("a.png", "a fox"), ("c.png", "a whale")]);
    h.update(|r, cx| r.toggle_private(cx));
    assert_eq!(found(&mut h, "fox"), ["a.png"]);
    let a = at(&mut h, &dir, "a.png");
    h.update(|r, cx| r.open(a, cx));
    h.keys("escape");
    assert_eq!(found(&mut h, "").len(), 2);
    h.update(|r, cx| r.toggle_private(cx));
    prompted(&dir.join("b.png"), "a fox");
    read_again(&mut h);
    h.settle();
    assert_eq!((list(&mut h, 0).len(), kept(&mut h)), (1, 0));
}

/// The next list is not taken for one that lacks a file only as its prompt is not known.
#[gpui::test]
fn prompts_no_longer_searched_are_settled(cx: &mut TestAppContext) {
    let (mut h, dir) = made(cx, &[("a.png", "a fox"), ("b.png", "a whale")]);
    assert_eq!(found(&mut h, "fox"), ["a.png"]);
    assert_eq!(found(&mut h, "").len(), 2);
    h.update(|r, cx| r.set_settings(|s| s.search_prompts ^= true, cx));
    let a = at(&mut h, &dir, "a.png");
    assert!(!h.read(|r| r.base.lib.learned_of(a)));
}

/// The search box is empty by then, and the picture shown is found by its prompt alone.
#[gpui::test]
fn a_search_in_prompts_is_back_after_a_restart(cx: &mut TestAppContext) {
    let (mut h, dir) = made(cx, &[("b.png", "a fox"), ("fox.png", "a whale"), ("z.png", "a whale")]);
    assert_eq!(found(&mut h, "fox"), ["b.png", "fox.png"]);
    let b = at(&mut h, &dir, "b.png");
    h.update(|r, cx| r.open(b, cx));
    h.keys("escape");
    assert_eq!(found(&mut h, "").len(), 3);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    assert!(h.wait_for(|r| r.base.ingest.prompts_left().is_none().then_some(())).is_some());
    h.settle();
    assert_eq!(list(&mut h, 0), ["b.png", "fox.png"]);
    prompted(&dir.join("d.png"), "a fox");
    read_again(&mut h);
    assert!(h.wait_for(|r| (r.viewer.panes[0].items.len() == 3).then_some(())).is_some());
    assert_eq!(list(&mut h, 0), ["b.png", "d.png", "fox.png"]);
}

/// A RAW file that is found alone stays in such a list, though its JPEG stands for it elsewhere.
#[gpui::test]
fn a_raw_file_is_back_in_a_search_in_prompts(cx: &mut TestAppContext) {
    let (mut h, dir) = made(cx, &[("a.png", "a whale"), ("c.png", "a fox")]);
    put(&dir.join("b.CR2"), 3);
    put(&dir.join("b.jpg"), 3);
    read_again(&mut h);
    assert_eq!(found(&mut h, ".cr2|fox"), ["b.CR2", "c.png"]);
    let c = at(&mut h, &dir, "c.png");
    h.update(|r, cx| r.open(c, cx));
    h.keys("escape");
    assert_eq!(found(&mut h, "").len(), 3);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    assert_eq!(list(&mut h, 0), ["b.CR2", "c.png"]);
}

/// A read stopped for another filter had brought a shape that no list was made with yet.
#[gpui::test]
fn a_shape_read_last_joins_a_list_that_is_not_shown(cx: &mut TestAppContext) {
    let dir = TempDir::new("wide-last");
    let src = dir.0.join("Pictures");
    ["a.jpg", "c.jpg"].iter().for_each(|n| picture(&src.join(n), 60, 30, 1));
    picture(&src.join("b.jpg"), 30, 60, 1);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 3).then_some(())).is_some());
    h.update(|r, cx| {
        r.browser.filter_orientation(crate::library::Orientation::Wide);
        r.queues().read_shapes(cx);
    });
    let wide = |r: &Rosier| r.base.lib.list(r.browser.listing()).len() == 2;
    assert!(h.wait_for(|r| wide(r).then_some(())).is_some());
    h.settle();
    h.update(|r, cx| {
        r.open(r.browser.tiles.shown()[0], cx);
        r.screens().browse(None, cx);
        r.browser.filter_orientation(crate::library::Orientation::All);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        let b = r.base.lib.entries().named("b.jpg").unwrap();
        let b = r.base.lib.entries()[b].clone();
        r.base.lib.learned.learn_size(&b, (60, 30));
        r.queues().read_shapes(cx);
    });
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.jpg"]);
}

#[gpui::test]
fn a_hidden_picture_asked_for_is_renamed_while_its_pane_is_away(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
    let [a, b] = ["a.jpg", "b.jpg"].map(|n| at(&mut h, &dir, n));
    h.update(|r, cx| {
        r.marker().toggle_hidden(b, cx);
        r.set_scope(Scope::Favorites, cx);
        r.set_split(2, cx);
    });
    open(&mut h, 0, Scope::All, a);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join("b.jpg")],
            Some(1),
            cx,
        );
    });
    assert!(h.wait_for(|r| r.viewer.panes[1].on_screen().then_some(())).is_some());
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
    });
    std::fs::rename(dir.join("b.jpg"), dir.join("bb.jpg")).unwrap();
    read_again(&mut h);
    h.update(|r, cx| r.set_split(2, cx));
    put(&dir.join("d.jpg"), 3);
    read_again(&mut h);
    assert_eq!(list(&mut h, 1), ["a.jpg", "bb.jpg", "c.jpg", "d.jpg"]);
}

/// The order of a pane that comes back changes only where its files did, and it goes on to the
/// next favorite when its own is none any more.
#[gpui::test]
fn a_pane_of_favorites_comes_back_as_it_was_put_away(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "x.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]);
    let [a, x, b, c, d, e] = ["a.jpg", "x.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a, b, c, d, e]);
    sort(&mut h, SortBy::Size);
    h.update(|r, cx| r.set_split(2, cx));
    open(&mut h, 0, Scope::All, a);
    open(&mut h, 1, Scope::Favorites, d);
    let split = |h: &mut Harness, n: usize| {
        h.update(|r, cx| {
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
            r.set_split(n, cx);
        });
    };
    let own = ["a.jpg", "c.jpg", "b.jpg", "d.jpg", "e.jpg"];
    h.update(|r, _| {
        let order = own.map(|n| r.base.lib.find(&dir.join(n)).unwrap());
        r.viewer.panes[1].list_mut().queue_mut().keep_order(&order);
        r.viewer.panes[1].list_mut().queue_mut().unshuffled = None;
    });
    split(&mut h, 1);
    split(&mut h, 2);
    assert_eq!(list(&mut h, 1), own);
    split(&mut h, 1);
    favor(&mut h, &[a, d, x]);
    split(&mut h, 2);
    assert_eq!(list(&mut h, 1), ["x.jpg", "b.jpg", "c.jpg", "e.jpg"]);
    let on = names(&mut h, |r| r.viewer.panes[1].current().into_iter().collect());
    assert_eq!(on, ["e.jpg"]);
}

/// The JPEG takes the place of the RAW file that stood alone, and gives it back. The pane is on the
/// photo all along.
#[gpui::test]
fn a_favorite_jpeg_takes_the_place_of_its_raw_file(cx: &mut TestAppContext) {
    for away in [true, false] {
        let (mut h, dir) = library(cx, &["a.jpg", "b.CR2", "b.jpg", "c.jpg"]);
        let [a, raw, jpeg, c] = ["a.jpg", "b.CR2", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
        look_for(&mut h, ".cr2");
        favor(&mut h, &[raw]);
        look_for(&mut h, "");
        favor(&mut h, &[a, c]);
        h.update(|r, cx| r.set_split(2, cx));
        open(&mut h, 0, Scope::All, a);
        open(&mut h, 1, Scope::Favorites, raw);
        assert_eq!(list(&mut h, 1), ["b.CR2", "a.jpg", "c.jpg"]);
        for (search, list_now, on) in
            [("", ["a.jpg", "c.jpg", "b.jpg"], "b.jpg"), (".jpg", ["b.CR2", "a.jpg", "c.jpg"], "b.CR2")]
        {
            h.update(|r, cx| {
                r.screens().browse(None, cx);
                r.set_scope(Scope::All, cx);
                r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
                r.set_split(if away { 1 } else { 2 }, cx);
            });
            look_for(&mut h, search);
            favor(&mut h, &[jpeg]);
            look_for(&mut h, "");
            h.update(|r, cx| r.set_split(2, cx));
            assert_eq!(list(&mut h, 1), list_now, "away {away}");
            let shown = names(&mut h, |r| r.viewer.panes[1].current().into_iter().collect());
            assert_eq!(shown, [on], "away {away}");
        }
    }
}

/// With each on a tile of its own, and with the JPEG hidden, the one does not stand for the other.
#[gpui::test]
fn a_jpeg_stands_for_no_raw_file_of_a_tile_of_its_own(cx: &mut TestAppContext) {
    for hidden in [false, true] {
        let (mut h, dir) = library(cx, &["a.jpg", "b.CR2", "b.jpg"]);
        let [a, raw, jpeg] = ["a.jpg", "b.CR2", "b.jpg"].map(|n| at(&mut h, &dir, n));
        let on = |h: &mut Harness| names(h, |r| r.viewer.panes[0].current().into_iter().collect());
        if hidden {
            look_for(&mut h, ".cr2");
            favor(&mut h, &[raw]);
            look_for(&mut h, "");
            open(&mut h, 0, Scope::Favorites, raw);
            h.keys("escape");
            h.update(|r, cx| r.set_scope(Scope::All, cx));
            look_for(&mut h, ".jpg");
            h.update(|r, cx| r.marker().toggle_hidden(jpeg, cx));
            favor(&mut h, &[jpeg]);
            assert_eq!((list(&mut h, 0), on(&mut h)), (vec!["b.CR2".into()], vec!["b.CR2".into()]));
        } else {
            h.update(|r, _| r.base.settings.raw_with_jpeg = false);
            favor(&mut h, &[raw, a, jpeg]);
            open(&mut h, 0, Scope::Favorites, raw);
            favor(&mut h, &[raw]);
            assert_eq!((list(&mut h, 0), on(&mut h)), (vec!["a.jpg".into(), "b.jpg".into()], vec!["a.jpg".into()]));
        }
    }
}

/// The list the user opened a tile of is known by the name the tag has now.
#[gpui::test]
fn a_renamed_tag_brings_its_order_to_the_other_panes(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
    let all = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
    for i in all {
        let id = h.read(|r| r.base.lib.entries()[i].id);
        h.update(|r, _| {
            let marked = r.base.lib.change_tags(crate::tags::Change::Put { id, name: "owl".into(), on: true });
            r.base.keep(marked);
        });
    }
    h.update(|r, cx| r.set_split(2, cx));
    open(&mut h, 0, Scope::Tag(Some("owl".into())), all[0]);
    h.keys("escape");
    h.update(|r, cx| {
        let own = [all[0], all[2], all[1]];
        r.viewer.panes[0].list_mut().queue_mut().order_as(&own);
        r.marker().rename_tag("owl".into(), "bear".into());
        r.screens().browse(Some(1), cx);
        r.open(all[1], cx);
    });
    assert_eq!([list(&mut h, 0), list(&mut h, 1)], [["a.jpg", "b.jpg", "c.jpg"]; 2]);
}

/// What a scan found of a renamed folder is put off, as a file from outside was opened meanwhile.
#[gpui::test]
fn a_new_picture_joins_a_renamed_folder_that_shows_later(cx: &mut TestAppContext) {
    let dir = TempDir::new("renamed-later");
    let (src, other) = (dir.0.join("Pictures"), dir.0.join("Other/z.jpg"));
    for (k, file) in [src.join("in/a.jpg"), src.join("in/c.jpg"), src.join("d.jpg"), other.clone()].iter().enumerate() {
        picture(file, 30 + k as u32, 30, 1);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 3).then_some(())).is_some());
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let a = at(&mut h, &root.join("in"), "a.jpg");
    h.update(|r, cx| r.set_split(2, cx));
    open(&mut h, 0, Scope::Folder(root.join("in")), a);
    h.keys("escape");
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    std::fs::rename(root.join("in"), root.join("out")).unwrap();
    picture(&root.join("out/b.jpg"), 50, 30, 1);
    let (scan, scanned) = async_channel::bounded(1);
    let (library, read) = async_channel::bounded(1);
    h.update(|r, cx| {
        probe::close_gate("folders", scanned);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    assert!(h.wait_for(|_| (probe::at_gate("folders").0 > 0).then_some(())).is_some());
    // The folder is looked at from now on, which the scan that waits does not know.
    h.update(|r, cx| {
        probe::close_gate("library", read);
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &[other], Some(1), cx);
    });
    assert!(h.wait_for(|_| (probe::at_gate("library").0 > 0).then_some(())).is_some());
    drop(scan);
    let renamed = |r: &Rosier| {
        let list = &r.viewer.panes[0].list()?.scope;
        (*list == Scope::Folder(root.join("out"))).then_some(())
    };
    assert!(h.wait_for(renamed).is_some());
    assert!(h.read(|r| r.base.lib.entries().named("b.jpg").is_none()), "the case this is about");
    drop(library);
    let there = |r: &Rosier| r.base.lib.entries().named("b.jpg").filter(|_| !r.base.ingest.is_reading());
    assert!(h.wait_for(there).is_some());
    h.settle();
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.jpg"]);
}

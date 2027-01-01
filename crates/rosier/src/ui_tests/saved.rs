//! Searches kept under a name, and run again from the search box.

use super::*;
use crate::library::{KindFilter, Orientation};

/// Clicks what is drawn as `name`.
pub(super) fn press(h: &mut Harness, name: &str, button: gpui::MouseButton) {
    h.settle();
    let at = crate::ui::drawn_bounds(name).unwrap_or_else(|| panic!("{name} is drawn")).center();
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.cx.simulate_mouse_down(at, button, Modifiers::none());
    h.cx.simulate_mouse_up(at, button, Modifiers::none());
    h.settle();
}

const LEFT: gpui::MouseButton = gpui::MouseButton::Left;

fn names(h: &mut Harness) -> Vec<String> {
    h.read(|r| r.base.lib.kept.searches().iter().map(|s| s.name.clone()).collect())
}

fn text(h: &mut Harness) -> String {
    h.cx.read(|cx| h.view.read(cx).browser.search.input().read(cx).text())
}

fn drawn(h: &mut Harness, name: &str) -> bool {
    h.settle();
    crate::ui::drawn_bounds(name).is_some()
}

/// Types `text` into the search box, which has the keys.
fn search(h: &mut Harness, text: &str) {
    h.keys("ctrl-f");
    h.cx.simulate_input(text);
    h.settle();
}

fn keep(h: &mut Harness, name: &str) {
    press(h, "search-keep", LEFT);
    h.cx.simulate_input(name);
    h.settle();
    h.keys("enter");
    h.settle();
}

/// What is typed and the filters are kept under a name. The empty box offers it, and a click
/// searches for it again, for what matches by then.
#[gpui::test]
fn a_search_is_kept_and_run_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-f");
    assert!(!drawn(&mut h, "kept-searches") && !drawn(&mut h, "search-keep"), "nothing to keep or to offer yet");
    search(&mut h, "shot");
    let found = h.read(|r| r.browser.tiles.shown().len());
    assert!(found > 0 && found < h.read(|r| r.base.lib.entries().len()));
    keep(&mut h, "Pictures");
    assert_eq!(names(&mut h), ["Pictures"]);
    assert_eq!(text(&mut h), "shot", "the search goes on");
    // By the filters alone, without a word.
    h.keys("ctrl-f escape escape");
    h.update(|r, _| {
        r.browser.filter_kind(KindFilter::Photos);
        r.browser.filter_orientation(Orientation::Wide);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    keep(&mut h, "wide");
    h.update(|r, _| {
        r.browser.filter_kind(KindFilter::All);
        r.browser.filter_orientation(Orientation::All);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    assert!(!drawn(&mut h, "kept-searches"));
    press(&mut h, "search", LEFT);
    assert!(drawn(&mut h, "kept-0") && drawn(&mut h, "kept-1"));
    // From within a folder it is the whole library.
    h.update(|r, cx| {
        let dir = r.base.lib.side_folders()[0].first().map(|f| f.path.clone());
        dir.into_iter().for_each(|dir| r.set_scope(Scope::Folder(dir), cx));
    });
    press(&mut h, "kept-1", LEFT);
    assert_eq!(text(&mut h), "shot");
    assert_eq!(
        h.read(|r| (r.browser.listing().scope.clone(), r.browser.tiles.shown().len(), r.browser.listing().kind)),
        (Scope::All, found, KindFilter::All)
    );
    assert!(!drawn(&mut h, "kept-searches"));
    assert_eq!(names(&mut h), ["Pictures", "wide"], "the one used last is first");
    // The keys are the tiles' again.
    h.keys("home f");
    assert_eq!(h.read(|r| r.base.lib.favorites().len()), 1);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (r.base.lib.kept.searches().len() == 2).then_some(())).is_some());
    assert_eq!(names(&mut h), ["Pictures", "wide"]);
}

/// With the keys. Down goes into the list of an empty box, and to the tiles of one with words.
#[gpui::test]
fn the_kept_searches_go_with_the_keys(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    for word in ["shot", "clip"] {
        search(&mut h, word);
        keep(&mut h, word);
    }
    h.keys("ctrl-f escape");
    assert_eq!(text(&mut h), "");
    h.keys("down down enter");
    assert_eq!((text(&mut h).as_str(), names(&mut h)[0].as_str()), ("shot", "shot"));
    h.keys("ctrl-f down");
    assert!(h.read(|r| r.browser.tiles.selected().is_some() && !r.browser.keeping().open), "Down goes on to the tiles");
    // The name typed finds it, too.
    search(&mut h, "cli");
    assert!(drawn(&mut h, "kept-0") && !drawn(&mut h, "kept-1"));
    press(&mut h, "kept-0", LEFT);
    assert_eq!(text(&mut h), "clip");
    h.keys("ctrl-f");
    assert!(!drawn(&mut h, "kept-searches"), "it is run already");
    // Escape empties the box, and then leaves it with its list.
    h.keys("escape");
    assert!(drawn(&mut h, "kept-0"));
    h.keys("escape");
    assert!(!drawn(&mut h, "kept-0"));
}

/// A click on the bookmark of a kept search, or with the right button in the list, renames it.
/// Its × asks once more.
#[gpui::test]
fn a_kept_search_is_renamed_and_deleted(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    search(&mut h, "shot");
    keep(&mut h, "one");
    press(&mut h, "search-keep", LEFT);
    h.keys("ctrl-a");
    h.cx.simulate_input("two");
    h.keys("enter");
    assert_eq!(names(&mut h), ["two"]);
    h.keys("ctrl-f escape");
    search(&mut h, "clip");
    keep(&mut h, "TWO");
    assert_eq!(names(&mut h), ["two"], "another has the name");
    keep(&mut h, "three");
    h.keys("ctrl-f escape");
    press(&mut h, "kept-0", gpui::MouseButton::Right);
    h.keys("ctrl-a");
    h.cx.simulate_input("clips");
    h.keys("enter");
    assert_eq!(names(&mut h), ["clips", "two"]);
    h.keys("ctrl-f");
    press(&mut h, "kept-delete-1", LEFT);
    assert_eq!(names(&mut h).len(), 2);
    press(&mut h, "kept-sure-1", LEFT);
    assert_eq!(names(&mut h), ["clips"]);
    assert_eq!(text(&mut h), "", "none was run");
}

/// A hundred of them scroll in the window.
#[gpui::test]
fn a_hundred_kept_searches_stay_in_the_window(cx: &mut TestAppContext) {
    use crate::saved::{Change, Search};
    let mut h = Harness::open(cx, true);
    h.update(|r, _| {
        for k in 0..100 {
            let (kind, orientation) = (KindFilter::All, Orientation::All);
            let s = Search { name: format!("search {k}"), text: format!("w{k}"), kind, orientation, used: k };
            r.base.lib.searches_mut().change(&Change::New(s));
        }
    });
    h.keys("ctrl-f");
    h.settle();
    let list = crate::ui::drawn_bounds("kept-searches").unwrap();
    let window = h.cx.update(|window, _| window.viewport_size());
    assert!(list.bottom() < window.height && list.size.height < px(400.0), "{list:?}");
    h.keys("up");
    h.settle();
    let last = crate::ui::drawn_bounds("kept-99").unwrap();
    assert!(last.top() >= list.top() && last.bottom() <= list.bottom(), "{last:?} in {list:?}");
    h.keys("enter");
    assert_eq!(text(&mut h), "w0");
}

/// Private mode keeps no search and does not say when one was used.
#[gpui::test]
fn private_mode_keeps_no_search(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    search(&mut h, "shot");
    keep(&mut h, "shot");
    let used = h.read(|r| r.base.lib.kept.searches()[0].used);
    h.update(|r, cx| r.toggle_private(cx));
    h.keys("ctrl-f escape");
    press(&mut h, "kept-0", LEFT);
    assert_eq!((text(&mut h).as_str(), h.read(|r| r.base.lib.kept.searches()[0].used)), ("shot", used));
    search(&mut h, "clip");
    assert!(!drawn(&mut h, "search-keep"));
}

/// A kept search renamed in private mode keeps the name it had: private mode keeps no name typed
/// in it, as it keeps no new search.
#[gpui::test]
fn a_kept_search_renamed_in_private_mode_keeps_its_name(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    search(&mut h, "shot");
    keep(&mut h, "shots");
    h.update(|r, cx| r.toggle_private(cx));
    h.keys("ctrl-f escape");
    press(&mut h, "kept-0", gpui::MouseButton::Right);
    h.keys("ctrl-a");
    h.cx.simulate_input("zz-private-name");
    h.keys("enter");
    h.settle();
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.base.ingest.is_loaded().then_some(())).is_some());
    assert_eq!(names(&mut h), ["shots"]);
}

//! Several tiles of the library chosen, and marked together.

use super::*;

/// Clicks tile `n` of those shown.
fn click(h: &mut Harness, n: usize, with: Modifiers) {
    h.settle();
    let i = h.read(|r| r.shown[n]);
    let at = crate::ui::drawn_bounds(&format!("tile-{i}")).expect("in sight").center();
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.cx.simulate_click(at, with);
    h.settle();
}

fn stars(h: &mut Harness) -> Vec<u8> {
    h.read(|r| r.shown.iter().map(|&i| r.lib.rating(i)).collect())
}

fn favorites(h: &mut Harness) -> Vec<bool> {
    h.read(|r| r.shown.iter().map(|&i| r.lib.is_favorite(i)).collect())
}

/// Stars and the favorite go to all chosen and to no other. Some of them favorites already,
/// F makes the others so too, and again takes them all out.
#[gpui::test]
fn stars_and_favorites_go_to_all_chosen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let n = h.read(|r| r.shown.len());
    assert!(n >= 5);
    let of = |chosen: &[usize]| (0..n).map(|k| chosen.contains(&k)).collect::<Vec<_>>();
    h.keys("right f");
    assert_eq!(favorites(&mut h), of(&[1]), "one alone, as before");
    for k in [1, 3, 4] {
        click(&mut h, k, shortcut_mods());
    }
    h.keys("ctrl-4 f");
    assert_eq!(stars(&mut h), of(&[1, 3, 4]).iter().map(|on| if *on { 4 } else { 0 }).collect::<Vec<_>>());
    assert_eq!(favorites(&mut h), of(&[1, 3, 4]));
    h.keys("f ctrl-0");
    assert_eq!((favorites(&mut h), stars(&mut h)), (of(&[]), vec![0; n]));
    // Escape lets them go. The keys are for the one selected again.
    h.keys("ctrl-2 escape ctrl-5");
    assert_eq!(stars(&mut h).iter().filter(|s| **s == 5).count(), 1);
    assert_eq!(stars(&mut h).iter().filter(|s| **s == 2).count(), 2);
}

/// In the list of the rated or the favorites, those that leave it are no longer chosen, and
/// a mark after goes to none of them.
#[gpui::test]
fn files_that_leave_the_list_are_not_chosen_any_more(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    click(&mut h, 0, shortcut_mods());
    click(&mut h, 2, Modifiers::shift());
    h.keys("f ctrl-3");
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    assert_eq!(h.read(|r| (r.shown.len(), r.tiles_picked.len())), (3, 0));
    click(&mut h, 0, shortcut_mods());
    click(&mut h, 1, shortcut_mods());
    h.keys("f");
    assert_eq!(h.read(|r| (r.shown.len(), r.tiles_picked.len())), (1, 0));
    h.keys("ctrl-5");
    let stars: Vec<u8> = h.read(|r| (0..r.lib.entries.len()).map(|i| r.lib.rating(i)).filter(|s| *s > 0).collect());
    assert_eq!(stars.iter().filter(|s| **s == 3).count(), 2, "{stars:?}");
}

/// All the marks are kept, as many as they are.
#[gpui::test]
fn the_marks_of_all_chosen_are_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    click(&mut h, 0, shortcut_mods());
    click(&mut h, 3, Modifiers::shift());
    h.keys("ctrl-4 f");
    h.update(|r, cx| r.set_tiles_hidden(&r.tiles_to_mark(), true, cx));
    let hidden = |r: &Rosier| (0..r.lib.entries.len()).filter(|&i| r.lib.is_hidden(i)).count();
    assert_eq!(h.read(hidden), 4);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    let all = |r: &Rosier, f: &dyn Fn(usize) -> bool| (0..r.lib.entries.len()).filter(|&i| f(i)).count();
    let marked = h.read(|r| {
        (all(r, &|i| r.lib.rating(i) == 4), all(r, &|i| r.lib.is_favorite(i)), all(r, &|i| r.lib.is_hidden(i)))
    });
    assert_eq!(marked, (4, 4, 4));
}

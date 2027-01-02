//! Several tiles of the library chosen, and marked together.

use super::saved::press;
use super::*;
use crate::entries::nr;

/// Clicks tile `n` of those shown.
fn click(h: &mut Harness, n: usize, with: Modifiers) {
    h.settle();
    let i = h.read(|r| r.browser.tiles.shown()[n]);
    let at = crate::ui::drawn_bounds(&format!("tile-{i}")).expect("in sight").center();
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.cx.simulate_click(at, with);
    h.settle();
}

fn stars(h: &mut Harness) -> Vec<u8> {
    h.read(|r| r.browser.tiles.shown().iter().map(|&i| r.lib.rating(i)).collect())
}

fn favorites(h: &mut Harness) -> Vec<bool> {
    h.read(|r| r.browser.tiles.shown().iter().map(|&i| r.lib.is_favorite(i)).collect())
}

/// Stars and the favorite go to all chosen and to no other. Some of them favorites already,
/// F makes the others so too, and again takes them all out.
#[gpui::test]
fn stars_and_favorites_go_to_all_chosen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let n = h.read(|r| r.browser.tiles.shown().len());
    assert!(n >= 5);
    let of = |chosen: &[EntryIx]| (0..n).map(|k| chosen.contains(&nr(k))).collect::<Vec<_>>();
    h.keys("right f");
    assert_eq!(favorites(&mut h), of(&[nr(1)]), "one alone, as before");
    for k in [1, 3, 4] {
        click(&mut h, k, shortcut_mods());
    }
    h.keys("ctrl-4 f");
    assert_eq!(stars(&mut h), of(&[nr(1), nr(3), nr(4)]).iter().map(|on| if *on { 4 } else { 0 }).collect::<Vec<_>>());
    assert_eq!(favorites(&mut h), of(&[nr(1), nr(3), nr(4)]));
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
    assert_eq!(h.read(|r| (r.browser.tiles.shown().len(), r.browser.picks().files.len())), (3, 0));
    click(&mut h, 0, shortcut_mods());
    click(&mut h, 1, shortcut_mods());
    h.keys("f");
    assert_eq!(h.read(|r| (r.browser.tiles.shown().len(), r.browser.picks().files.len())), (1, 0));
    h.keys("ctrl-5");
    let stars: Vec<u8> = h.read(|r| r.lib.entries().numbers().map(|i| r.lib.rating(i)).filter(|s| *s > 0).collect());
    assert_eq!(stars.iter().filter(|s| **s == 3).count(), 2, "{stars:?}");
}

/// All the marks are kept, as many as they are.
#[gpui::test]
fn the_marks_of_all_chosen_are_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    click(&mut h, 0, shortcut_mods());
    click(&mut h, 3, Modifiers::shift());
    h.keys("ctrl-4 f");
    h.update(|r, cx| {
        let chosen = r.browser.tiles.tiles_to_mark(&r.lib);
        marks::set_tiles_hidden(r, &chosen, true, cx);
    });
    let hidden = |r: &Rosier| r.lib.entries().numbers().filter(|&i| r.lib.is_hidden(i)).count();
    assert_eq!(h.read(hidden), 4);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    let all = |r: &Rosier, f: &dyn Fn(EntryIx) -> bool| r.lib.entries().numbers().filter(|&i| f(nr(i.row()))).count();
    let marked = h.read(|r| {
        (all(r, &|i| r.lib.rating(i) == 4), all(r, &|i| r.lib.is_favorite(i)), all(r, &|i| r.lib.is_hidden(i)))
    });
    assert_eq!(marked, (4, 4, 4));
}

fn write(h: &mut Harness, text: &str) {
    h.cx.simulate_input(text);
    h.settle();
    h.keys("enter");
    h.settle();
}

fn tags(h: &mut Harness) -> Vec<(String, usize)> {
    h.settle();
    h.read(|r| r.tagging.counts.iter().map(|(name, n)| (name.clone().unwrap_or("*".into()), *n)).collect())
}

fn of(all: &[(&str, usize)]) -> Vec<(String, usize)> {
    all.iter().map(|(name, n)| (name.to_string(), *n)).collect()
}

/// The row of the tiles chosen does what the keys do, and is gone with the last of them.
#[gpui::test]
fn the_row_marks_the_tiles_chosen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let left = gpui::MouseButton::Left;
    h.settle();
    assert!(crate::ui::drawn_bounds("chosen").is_none());
    click(&mut h, 1, shortcut_mods());
    click(&mut h, 3, Modifiers::shift());
    press(&mut h, "chosen-star-4", left);
    press(&mut h, "chosen-favorite", left);
    assert_eq!(stars(&mut h)[..5], [0, 4, 4, 4, 0]);
    assert_eq!(favorites(&mut h)[..5], [false, true, true, true, false]);
    // Once more takes them away.
    press(&mut h, "chosen-star-4", left);
    press(&mut h, "chosen-favorite", left);
    assert!(stars(&mut h).iter().all(|s| *s == 0) && favorites(&mut h).iter().all(|on| !on));
    let hidden = |r: &Rosier| r.lib.entries().numbers().filter(|&i| r.lib.is_hidden(i)).count();
    press(&mut h, "chosen-hide", left);
    assert_eq!(h.read(|r| (hidden(r), r.browser.picks().files.len())), (3, 3), "they stay to be shown again");
    press(&mut h, "chosen-hide", left);
    assert_eq!(h.read(hidden), 0);
    press(&mut h, "chosen-none", left);
    h.settle();
    assert!(h.read(|r| r.browser.picks().files.is_empty()) && crate::ui::drawn_bounds("chosen").is_none());
}

/// The first tag is made as its name is written, on all chosen. The list then puts it on
/// others and takes it off, with the pointer and the keys.
#[gpui::test]
fn tags_are_made_and_put_on_the_tiles_chosen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let left = gpui::MouseButton::Left;
    click(&mut h, 0, shortcut_mods());
    click(&mut h, 1, shortcut_mods());
    press(&mut h, "chosen-tags", left);
    // Letters are the name's, not shortcuts.
    write(&mut h, "fig 1");
    assert_eq!(tags(&mut h), of(&[("*", 2), ("fig 1", 2)]));
    assert!(h.read(|r| r.tagging.open.is_some() && r.tagging.writing.is_none() && r.browser.picks().files.len() == 2));
    press(&mut h, "tag-new", left);
    write(&mut h, "  Bear ");
    assert_eq!(tags(&mut h), of(&[("*", 2), ("Bear", 2), ("fig 1", 2)]));
    // The same name again is the same tag.
    press(&mut h, "tag-new", left);
    write(&mut h, "BEAR");
    assert_eq!(tags(&mut h).len(), 3);
    press(&mut h, "tag-pick-0", left);
    assert_eq!(tags(&mut h), of(&[("*", 2), ("Bear", 0), ("fig 1", 2)]));
    h.keys("escape");
    assert!(h.read(|r| r.tagging.open.is_none() && r.browser.picks().files.len() == 2), "Escape closes the list first");
    h.keys("escape");
    // One selected alone, by the keys. It has some of what is chosen with it.
    h.keys("home t down down enter");
    assert_eq!(tags(&mut h), of(&[("*", 1), ("Bear", 0), ("fig 1", 1)]));
    h.keys("escape");
    click(&mut h, 1, shortcut_mods());
    h.keys("t");
    let some = h.read(|r| crate::browser::tags::tag_on_chosen(&r.lib, &r.browser.tiles.tiles_to_mark(&r.lib), "fig 1"));
    assert_eq!(some, None);
    h.keys("down down enter escape escape");
    assert_eq!(tags(&mut h), of(&[("*", 2), ("Bear", 0), ("fig 1", 2)]));
    // All of it is there after a restart.
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (r.lib.marks.tags().names().len() == 2).then_some(())).is_some());
    h.update(|r, cx| r.set_scope(Scope::Tag(Some("fig 1".into())), cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 2);
}

/// A tag of the sidebar lists its files, is renamed and deleted there, and one that no file
/// has is made there.
#[gpui::test]
fn the_sidebar_lists_the_files_of_one_tag(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (left, right) = (gpui::MouseButton::Left, gpui::MouseButton::Right);
    press(&mut h, "side-tag-new", left);
    write(&mut h, "owl");
    press(&mut h, "side-tag-new", left);
    write(&mut h, "bear");
    assert_eq!(tags(&mut h), of(&[("*", 0), ("bear", 0), ("owl", 0)]));
    click(&mut h, 0, shortcut_mods());
    click(&mut h, 2, shortcut_mods());
    h.update(|r, cx| {
        r.browser.tag_chosen(On::test(), &mut r.lib, &r.settings, &mut r.record, &mut r.tagging, "owl", true, cx);
    });
    click(&mut h, 2, shortcut_mods());
    h.update(|r, cx| {
        r.browser.tag_chosen(On::test(), &mut r.lib, &r.settings, &mut r.record, &mut r.tagging, "bear", true, cx);
    });
    assert_eq!(tags(&mut h), of(&[("*", 2), ("bear", 1), ("owl", 2)]));
    press(&mut h, "side-tag-2", left);
    assert_eq!(
        h.read(|r| (r.browser.listing().scope.clone(), r.browser.tiles.shown().len())),
        (Scope::Tag(Some("owl".into())), 2)
    );
    press(&mut h, "side-tag-1", left);
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1, "one at a time");
    press(&mut h, "side-tag-0", left);
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 2);
    // Renamed, the list stays on it. Onto another it keeps its name.
    press(&mut h, "side-tag-2", left);
    press(&mut h, "side-tag-2", right);
    press(&mut h, "tag-rename", left);
    h.keys("ctrl-a");
    write(&mut h, "Bear");
    assert_eq!(tags(&mut h), of(&[("*", 2), ("bear", 1), ("owl", 2)]));
    press(&mut h, "side-tag-2", right);
    h.keys("down enter ctrl-a");
    write(&mut h, "a snowy owl");
    assert_eq!(tags(&mut h), of(&[("*", 2), ("a snowy owl", 2), ("bear", 1)]));
    assert_eq!(
        h.read(|r| (r.browser.listing().scope.clone(), r.browser.tiles.shown().len())),
        (Scope::Tag(Some("a snowy owl".into())), 2)
    );
    // Taken off here, the file leaves the list.
    click(&mut h, 0, shortcut_mods());
    h.update(|r, cx| {
        r.browser.tag_chosen(
            On::test(),
            &mut r.lib,
            &r.settings,
            &mut r.record,
            &mut r.tagging,
            "a snowy owl",
            false,
            cx,
        );
    });
    assert_eq!(h.read(|r| (r.browser.tiles.shown().len(), r.browser.picks().files.len())), (1, 0));
    // Deleting asks once more, and its list goes on to all with a tag.
    press(&mut h, "side-tag-1", right);
    press(&mut h, "tag-delete", left);
    assert_eq!(tags(&mut h).len(), 3);
    press(&mut h, "tag-delete", left);
    assert_eq!(tags(&mut h), of(&[("*", 1), ("bear", 1)]));
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::Tag(None));
    h.update(|r, cx| marks::delete_tag(r, "bear", cx));
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::All);
}

/// A tag made and deleted in private mode, then made again outside it, is the library's like any
/// other: its list comes back with the session.
#[gpui::test]
fn a_tag_made_again_after_private_mode_is_the_librarys(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let left = gpui::MouseButton::Left;
    h.keys("ctrl-shift-n");
    press(&mut h, "side-tag-new", left);
    write(&mut h, "owl");
    h.update(|r, cx| crate::browser::tags::delete_tag(r, "owl", cx));
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.record.private().on()));
    press(&mut h, "side-tag-new", left);
    write(&mut h, "owl");
    assert!(h.read(|r| r.lib.marks.tags().has("owl")));
    let owl = Scope::Tag(Some("owl".into()));
    assert!(h.read(|r| r.record.private().keeps_scope(&r.lib, &owl)), "its list is kept in the session");
}

/// Deleting the tag the library shows lists the files once, on the list of all with a tag.
#[gpui::test]
fn deleting_the_tag_on_screen_lists_the_files_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| {
        for (k, name) in [(0, "bear"), (1, "owl")] {
            let id = r.lib.entries()[nr(k)].id;
            let marked = r.lib.change_tags(crate::tags::Change::Put { id, name: name.into(), on: true });
            r.record.keep(&r.lib, marked);
        }
    });
    h.update(|r, cx| r.set_scope(Scope::Tag(Some("bear".into())), cx));
    let before = probe::counted(Count::Recomputed);
    h.update(|r, cx| marks::delete_tag(r, "bear", cx));
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::Tag(None));
    assert_eq!(probe::counted(Count::Recomputed) - before, 1);
}

/// The bar for the tiles chosen is under the library, in its middle, and fits in a small
/// window beside the sidebar too.
#[gpui::test]
fn the_bar_for_the_tiles_chosen_is_in_the_middle_of_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let bounds = crate::ui::drawn_bounds;
    let grid = |h: &mut Harness| h.read(|r| r.browser.grid().viewport_bounds());
    let before = grid(&mut h);
    click(&mut h, 0, shortcut_mods());
    assert_eq!(grid(&mut h), before, "it takes the place of the status bar, and the tiles keep theirs");
    for (w, side) in [(1280.0, true), (480.0, false), (480.0, true)] {
        h.update(|r, _| r.browser.sidebar_mut().visible = side);
        h.cx.simulate_resize(gpui::size(px(w), px(700.0)));
        h.settle();
        h.settle();
        let (bar, hide) = (bounds("chosen").unwrap(), bounds("chosen-hide").unwrap());
        let library = h.read(|r| if r.browser.sidebar.is_drawn() { r.browser.sidebar().shown_width } else { 0.0 });
        let middle = f32::midpoint(library, w);
        assert!((f32::from(bar.center().x) - middle).abs() < 14.0, "{w} {side}: {bar:?} around {middle}");
        assert!(f32::from(bar.origin.x) >= library && f32::from(hide.right()) <= w, "{w} {side}: {bar:?}");
        assert!(f32::from(bar.origin.y) > 600.0, "at the bottom");
    }
}

/// The tile with the frame looks chosen, so the next one chosen with Ctrl joins it. The
/// first tile has the frame before anyone gave it.
#[gpui::test]
fn the_tile_with_the_frame_is_chosen_with_the_next(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let picked = |h: &mut Harness| h.read(|r| r.browser.tiles.picked_shown_at(&r.lib));
    click(&mut h, 2, shortcut_mods());
    assert_eq!(picked(&mut h), [2], "not the first tile of itself");
    h.keys("escape right");
    click(&mut h, 1, shortcut_mods());
    assert_eq!(picked(&mut h), [1, 3]);
    // Let go of, the frame stays on the last, which is not chosen by that.
    h.keys("escape");
    click(&mut h, 4, shortcut_mods());
    assert_eq!(picked(&mut h), [4]);
    click(&mut h, 4, shortcut_mods());
    assert!(picked(&mut h).is_empty());
    click(&mut h, 2, shortcut_mods());
    assert_eq!(picked(&mut h), [2]);
    h.keys("escape home right right right");
    click(&mut h, 1, shortcut_mods());
    // Once some are chosen the frame is of those, and a click takes one away.
    click(&mut h, 3, shortcut_mods());
    assert_eq!(picked(&mut h), [1]);
    // Back from the viewer the one seen last has it.
    h.keys("escape home right right enter");
    assert!(h.wait_frame(0));
    h.keys("escape");
    click(&mut h, 4, shortcut_mods());
    assert_eq!(picked(&mut h), [2, 4]);
}

/// The tags of the file on screen in the viewer, with the button and with T.
#[gpui::test]
fn one_file_gets_a_tag_in_the_viewer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let left = gpui::MouseButton::Left;
    open_named(&mut h, "img_1.jpg");
    let id = h.read(|r| r.lib.entries()[r.viewer.panes[0].current().unwrap()].id);
    h.keys("t");
    write(&mut h, "owl");
    assert_eq!(h.read(|r| (r.lib.marks.tags().of(id), r.browser.picks().files.len())), (vec!["owl".to_string()], 0));
    h.keys("escape");
    assert!(h.read(|r| r.tagging.open.is_none() && r.nav.in_player()));
    // The bar comes up under the pointer.
    h.cx.simulate_mouse_move(point(px(600.0), px(400.0)), None, Modifiers::none());
    press(&mut h, "tags-0", left);
    press(&mut h, "tag-pick-0", left);
    assert!(h.read(|r| r.lib.marks.tags().of(id).is_empty() && r.tagging.open.is_some()));
    // The next file is another, and the list goes.
    h.update(|r, cx| {
        job::stepper(0, r).by_hand(1, cx);
    });
    h.settle();
    assert!(h.read(|r| r.tagging.open.is_none()));
}

/// The list of tags of a pane goes when another pane is chosen, as the keys would still be
/// for it with nothing on screen. A name half written then gives the keys back.
#[gpui::test]
fn the_tags_of_a_pane_go_with_its_focus(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| r.lib.tags_mut().change(&crate::tags::Change::New { name: "owl".into(), private: false }));
    open_named(&mut h, "img_1.jpg");
    h.keys("2");
    h.update(|r, _| r.viewer.set_focus(&mut r.tagging, &mut r.window, 0));
    h.settle();
    h.keys("t down");
    assert!(h.read(|r| r.tagging.open_for_pane(0)));
    h.update(|r, _| r.viewer.set_focus(&mut r.tagging, &mut r.window, 1));
    h.settle();
    assert!(h.read(|r| r.tagging.open.is_none()));
    h.update(|r, _| r.viewer.set_focus(&mut r.tagging, &mut r.window, 0));
    h.settle();
    h.keys("t up enter");
    h.cx.simulate_input("bea");
    h.update(|r, _| r.viewer.set_focus(&mut r.tagging, &mut r.window, 1));
    h.settle();
    h.keys("1");
    assert_eq!(h.read(|r| (r.tagging.writing.is_none(), r.viewer.panes.len())), (true, 1));
}

/// A slideshow waits while the tags of its picture are open, and goes on after.
#[gpui::test]
fn a_slideshow_waits_for_the_tags(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_1.jpg");
    assert!(h.wait_frame(0));
    h.keys("t");
    let late = std::time::Instant::now() - std::time::Duration::from_secs(60);
    let at = h.read(|r| r.viewer.panes[0].pos);
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().play.slideshow = true;
        r.viewer.panes[0].state_mut().play.shown_at = late;
        r.tick(cx);
    });
    h.settle();
    assert_eq!(h.read(|r| (r.viewer.panes[0].pos, r.tagging.open_for_pane(0))), (at, true));
    h.keys("escape");
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().play.shown_at = late;
        r.tick(cx);
    });
    assert_ne!(h.read(|r| r.viewer.panes[0].pos), at);
}

/// A video that ends while its tags are open goes on to the next once they close.
#[gpui::test]
fn a_video_that_ends_waits_for_the_tags(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_1.jpg");
    assert!(h.wait_frame(0));
    h.keys("t");
    let at = h.read(|r| r.viewer.panes[0].pos);
    h.update(|r, cx| {
        let playing = r.viewer.panes[0].generation;
        job::on_video(playing, rosier_media::video::Msg::Ended, r, cx);
        r.tick(cx);
    });
    h.settle();
    assert_eq!(h.read(|r| (r.viewer.panes[0].pos, r.tagging.open_for_pane(0))), (at, true));
    h.keys("escape");
    h.update(|r, cx| r.tick(cx));
    assert_ne!(h.read(|r| r.viewer.panes[0].pos), at);
    assert!(h.read(|r| r.tagging.ended.is_none()));
}

/// One that was paused by the lock meanwhile stays, also once that is taken away. So does one whose
/// end comes in just after.
#[gpui::test]
fn a_video_that_ended_stays_behind_the_lock(cx: &mut TestAppContext) {
    for with_tags in [true, false] {
        let mut h = Harness::open(cx, true);
        open_named(&mut h, "img_1.jpg");
        assert!(h.wait_frame(0));
        let at = h.read(|r| r.viewer.panes[0].pos);
        let end = |h: &mut Harness| {
            h.update(|r, cx| {
                let playing = r.viewer.panes[0].generation;
                job::on_video(playing, rosier_media::video::Msg::Ended, r, cx);
            });
        };
        if with_tags {
            h.keys("t");
            end(&mut h);
        }
        h.update(|r, cx| r.lock(cx));
        if !with_tags {
            end(&mut h);
        }
        for _ in 0..2 {
            h.update(|r, cx| r.tick(cx));
            h.settle();
            assert_eq!(h.read(|r| r.viewer.panes[0].pos), at, "with tags {with_tags}");
            h.keys("q");
        }
    }
}

/// A video that is over opens again near its end, with the tracks that were picked. The player has
/// let go of the file by then and says nothing of it.
#[gpui::test]
fn a_video_that_ended_stays_near_its_end(cx: &mut TestAppContext) {
    use rosier_media::mpv::TrackKind;
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clip = h.read(|r| r.lib.sources()[0].path.join("trip/a_clip.mkv"));
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/tracks.mkv"), &clip).unwrap();
    h.update(|r, cx| r.ingest.rescan(&r.lib, &mut r.record, &r.home, cx));
    let video = h.wait_for(|r| r.lib.find(&clip).filter(|_| !r.is_reading())).unwrap();
    h.update(|r, cx| r.open(video, cx));
    let status = |r: &Rosier| r.viewer.panes[0].play.video.as_ref().map(|v| v.status()).filter(|s| s.1 > 0.0);
    let length = h.wait_for(status).unwrap().1;
    let audio = |r: &Rosier| -> Vec<(i64, bool)> {
        let of_audio = r.viewer.panes[0].play.tracks.iter().filter(|t| t.kind == TrackKind::Audio);
        of_audio.map(|t| (t.id, t.selected)).collect()
    };
    h.update(|r, cx| r.tick(cx));
    let other = h.wait_for(|r| audio(r).into_iter().find(|t| !t.1)).unwrap().0;
    h.update(|r, cx| {
        job::film(0, r).set_track(TrackKind::Audio, Some(other), cx);
    });
    assert!(h.wait_frame(0));
    h.keys("t");
    assert!(h.read(|r| r.tagging.open_for_pane(0)));
    h.update(|r, _| r.viewer.panes[0].play.video.as_ref().unwrap().seek_to(length - 0.6));
    let over = |r: &Rosier| r.tagging.ended.is_some().then_some(());
    let mut ended = None;
    for _ in 0..200 {
        h.update(|r, cx| r.tick(cx));
        ended = h.read(over);
        if ended.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ended.is_some(), "it plays to its end");
    for _ in 0..3 {
        h.update(|r, cx| r.tick(cx));
    }
    h.update(|r, cx| r.lock(cx));
    h.update(|r, cx| r.tick(cx));
    let at = h.wait_for(|r| status(r).filter(|s| s.0 > 0.0)).unwrap().0;
    assert!((length - 2.0..length).contains(&at), "{at} of {length}");
    h.update(|r, cx| r.tick(cx));
    let picked = |r: &Rosier| audio(r).into_iter().find(|t| t.1).filter(|t| t.0 == other);
    assert!(h.wait_for(picked).is_some(), "{:?}", h.read(audio));
    assert_eq!(h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[0].play.paused)), (Some(video), true));
}

/// The frame that goes to the next file by itself, once a list lost the one that had it, was
/// not given by anyone.
#[gpui::test]
fn a_frame_that_moved_by_itself_is_not_chosen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        for i in [1, 2, 3] {
            let _ = r.lib.toggle_favorite(nr(i));
        }
        r.set_scope(Scope::Favorites, cx);
    });
    h.settle();
    h.keys("right left f");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 2);
    click(&mut h, 1, shortcut_mods());
    assert_eq!(h.read(|r| r.browser.tiles.picked_shown_at(&r.lib)), [1]);
}

/// The × at the end of a tag's row deletes it at the second click, in the list and in the
/// sidebar. It asks no more once the pointer left the row.
#[gpui::test]
fn a_tag_is_deleted_with_its_cross(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let left = gpui::MouseButton::Left;
    for name in ["bear", "owl"] {
        press(&mut h, "side-tag-new", left);
        write(&mut h, name);
    }
    click(&mut h, 0, shortcut_mods());
    press(&mut h, "chosen-tags", left);
    press(&mut h, "tag-drop-0", left);
    assert!(h.read(|r| r.lib.marks.tags().has("bear") && r.tagging.sure.is_some()));
    press(&mut h, "tag-drop-0", left);
    assert!(h.read(|r| !r.lib.marks.tags().has("bear") && r.tagging.open.is_some()));
    h.keys("escape escape");
    let k = h.read(|r| r.tagging.counts.iter().position(|(name, _)| name.as_deref() == Some("owl")).unwrap());
    let cross = format!("side-tag-x-{k}");
    press(&mut h, &cross, left);
    h.cx.simulate_mouse_move(point(px(900.0), px(400.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.lib.marks.tags().has("owl") && r.tagging.sure.is_none()));
    press(&mut h, &cross, left);
    press(&mut h, &cross, left);
    assert!(
        h.read(|r| r.lib.marks.tags().is_empty() && r.browser.listing().scope == Scope::All),
        "the click is not the row's"
    );
}

/// A tag made in private mode that no file of the library has is gone after rosier quits, also
/// when the mode was left before.
#[gpui::test]
fn a_tag_of_private_mode_is_gone_after_a_quit(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let left = gpui::MouseButton::Left;
    h.update(|r, cx| r.toggle_private(cx));
    for name in ["secret", "used"] {
        press(&mut h, "side-tag-new", left);
        write(&mut h, name);
    }
    click(&mut h, 0, shortcut_mods());
    h.update(|r, cx| {
        r.browser.tag_chosen(On::test(), &mut r.lib, &r.settings, &mut r.record, &mut r.tagging, "used", true, cx);
        r.toggle_private(cx);
        r.record.forget_private_sources();
    });
    let saved = h.read(|r| r.record.saver().saved());
    h.cx.executor().allow_parking();
    h.cx.foreground_executor().block_on(async move { _ = saved.recv().await });
    let conn = crate::db::open(&h.read(|r| r.home.db().to_path_buf())).unwrap();
    assert_eq!(crate::db::tags(&conn).unwrap().into_keys().collect::<Vec<_>>(), ["used"]);
}

/// The keys bring a tag far down the list into sight.
#[gpui::test]
fn the_keys_go_through_many_tags(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| {
        for k in 10..70 {
            {
                let marked = r.lib.change_tags(crate::tags::Change::New { name: format!("tag {k}"), private: false });
                r.record.keep(&r.lib, marked);
            }
        }
    });
    click(&mut h, 0, shortcut_mods());
    h.keys("t up up");
    h.settle();
    let (last, new) = (crate::ui::drawn_bounds("tag-pick-59").unwrap(), crate::ui::drawn_bounds("tag-new").unwrap());
    assert!(last.bottom() <= new.top(), "{last:?} over {new:?}");
    h.keys("enter");
    assert_eq!(h.read(|r| r.lib.marks.tags().files(Some("tag 69")).len()), 1);
}

/// Files moved to another folder stay chosen, and so does the one that Shift goes from.
#[gpui::test]
fn files_moved_stay_chosen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources()[0].path.clone());
    for name in ["trip/img_1.jpg", "trip/img_3.jpg"] {
        let i = h.read(|r| r.lib.find(&src.join(name)).unwrap());
        let n = h.read(|r| r.browser.tiles.shown().iter().position(|&k| k == i).unwrap());
        click(&mut h, n, shortcut_mods());
    }
    std::fs::create_dir_all(src.join("best")).unwrap();
    std::fs::rename(src.join("trip/img_3.jpg"), src.join("best/img_3.jpg")).unwrap();
    h.update(|r, cx| r.ingest.rescan(&r.lib, &mut r.record, &r.home, cx));
    let there = src.join("best/img_3.jpg");
    h.wait_for(|r| r.lib.find(&there).filter(|_| !r.is_reading())).unwrap();
    assert_eq!(h.read(|r| r.browser.picks().files.clone()), [there.clone(), src.join("trip/img_1.jpg")].into());
    assert_eq!(h.read(|r| r.browser.picks().from.clone()), Some(there));
}

/// A file hidden just now stays in the grid, but the numbers in the sidebar are of what is
/// in each list when it is opened.
#[gpui::test]
fn a_file_just_hidden_is_not_counted(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        let i = r.browser.tiles.shown()[1];
        {
            let marked = r.lib.change_tags(crate::tags::Change::New { name: "print".into(), private: false });
            r.record.keep(&r.lib, marked);
        }
        let id = r.lib.entries()[i].id;
        {
            let marked = r.lib.change_tags(crate::tags::Change::Put { id, name: "print".into(), on: true });
            r.record.keep(&r.lib, marked);
        }
        marks::set_favorites(r, On::test(), &[i], true, cx);
        r.browser.count_narrowed(&r.lib, &r.settings, r.record.private(), r.record.revisions(), &mut r.tagging);
        marks::toggle_tile_hidden(r, i, cx);
        r.browser.count_narrowed(&r.lib, &r.settings, r.record.private(), r.record.revisions(), &mut r.tagging);
        assert!(r.browser.tiles.shown().contains(&i), "it is in the grid still");
        let n = r.lib.list_counts(r.browser.listing().kind);
        assert_eq!((n.favorites, r.tagging.counts.iter().map(|c| c.1).collect::<Vec<_>>()), (0, vec![0, 0]));
        r.set_scope(Scope::Tag(Some("print".into())), cx);
        assert_eq!(r.browser.tiles.shown().len(), 0);
    });
}

/// The tag under the pointer on a tile opens the tags of its file over the tile, as the one under
/// a picture does, and leaves the tiles picked as they are. A click on it again closes them.
#[gpui::test]
fn the_tag_on_a_tile_opens_its_tags(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let b = h.read(|r| r.browser.tiles.shown()[2]);
    click(&mut h, 1, shortcut_mods());
    let press_tag = |h: &mut Harness| {
        let tile = crate::ui::drawn_bounds(&format!("tile-{b}")).unwrap().center();
        h.cx.simulate_mouse_move(tile, None, Modifiers::none());
        h.settle();
        let name = format!("tile-tags-{b}");
        let at = crate::ui::floating().into_iter().find(|(n, _)| *n == name).expect("the tag").1;
        h.cx.simulate_mouse_move(at.center(), None, Modifiers::none());
        h.cx.simulate_click(at.center(), Modifiers::none());
        h.settle();
        at
    };
    let at = press_tag(&mut h);
    let path = h.read(|r| r.lib.path(b).unwrap().to_path_buf());
    assert!(h.read(|r| r.tagging.open == Some(crate::tagging::TagsOf::Tile(path.clone()))
        && r.browser.picks().files.len() == 1
        && !r.browser.picks().files.contains(&path)
        && r.nav.screen() == Screen::Browse));
    write(&mut h, "owl");
    let id = h.read(|r| r.lib.entries()[b].id);
    assert_eq!(h.read(|r| r.lib.marks.tags().of(id)), vec!["owl".to_string()], "on that file alone");
    let list = crate::ui::floating().into_iter().find(|(n, _)| n == "tag-list").expect("the list stays open").1;
    assert!(list.bottom() <= at.top() && (list.left() - at.left()).abs() < px(2.0), "{list:?} {at:?}");
    press(&mut h, "tag-pick-0", gpui::MouseButton::Left);
    assert!(h.read(|r| r.lib.marks.tags().of(id).is_empty()));
    press_tag(&mut h);
    assert!(h.read(|r| r.tagging.open.is_none()));
}

/// Under a picture the stars, the heart, the tag and the eye come in the order of the bar under
/// the library, and the eye hides the file as Delete does, with the note to bring it back.
#[gpui::test]
fn the_eye_in_the_viewer_hides_the_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_1.jpg");
    let i = h.read(|r| r.viewer.panes[0].current().unwrap());
    h.cx.simulate_mouse_move(point(px(600.0), px(400.0)), None, Modifiers::none());
    h.settle();
    let left_of = |name: &str| crate::ui::drawn_bounds(name).unwrap_or_else(|| panic!("{name} is drawn")).left();
    let xs = ["stars-0", "fav-0", "tags-0", "hide-0"].map(left_of);
    assert!(xs.windows(2).all(|w| w[0] < w[1]), "{xs:?}");
    press(&mut h, "hide-0", gpui::MouseButton::Left);
    assert!(h.read(|r| r.lib.is_hidden(i) && r.undo.hidden().is_some() && r.viewer.panes[0].current() != Some(i)));
    h.keys("ctrl-z");
    assert!(h.read(|r| !r.lib.is_hidden(i)));
}

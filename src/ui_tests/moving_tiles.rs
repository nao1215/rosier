//! The library's tiles set to move by themselves. Only those on screen do, a
//! few at a time, and whatever takes them out of sight stops them and lets go
//! of their pictures.

use super::*;
use crate::prefs::TileMotion;
use crate::render_images::DROPPED_IMAGES;
use crate::turns::{Room, TURN};

/// The clock's step (`Rosier::spawn_clock`).
const TICK: Duration = Duration::from_millis(200);

/// Lets the clock go on by `n` ticks.
fn ticks(h: &mut Harness, n: u32) {
    for _ in 0..n {
        h.cx.executor().advance_clock(TICK);
        h.settle();
    }
}

/// Goes on tick by tick until `f` holds, for a minute of the clock at most.
fn ticks_until(h: &mut Harness, what: &str, f: impl Fn(&Rosier) -> bool) {
    for _ in 0..300 {
        ticks(h, 1);
        if h.read(&f) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("never: {what}");
}

/// A library of `books` comics of three pages and 300 pictures after them, its
/// books set to move by themselves, two at once.
fn books_that_move(cx: &mut TestAppContext, name: &str, books: usize) -> Harness {
    let dir = TempDir::new(name);
    let src = dir.0.join("Pictures");
    for b in 0..books {
        comic(&src.join(format!("a{b:02}.cbz")), (0..3u8).map(|k| png(60, 90, k * 60)));
    }
    for k in 0..300u32 {
        picture(&src.join(format!("z/p{k:03}.png")), 16, 16, k as u8);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.lib.entries.len() == books + 300).then_some(())).is_some());
    h.update(|r, _| {
        r.moving_tiles.room = Room { tiles: 2, books: 2 };
        r.settings.book_tiles = TileMotion::All;
    });
    h
}

fn moving(r: &Rosier) -> Vec<usize> {
    r.moving_tiles.plays.iter().map(|p| p.entry).collect()
}

fn two_show_pages(r: &Rosier) -> bool {
    r.moving_tiles.plays.iter().filter(|p| p.frame.is_some()).count() == 2
}

#[gpui::test]
fn books_take_turns_and_no_more_than_two_flip_at_once(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-turns", 6);
    let mut seen = HashSet::new();
    for _ in 0..TURN * 5 {
        ticks(&mut h, 1);
        let now = h.read(moving);
        assert!(now.len() <= 2, "{now:?}");
        seen.extend(h.read(|r| {
            let shown = r.moving_tiles.plays.iter().filter(|p| p.frame.is_some());
            shown.map(|p| r.lib.entries[p.entry].path.file_name().unwrap().to_owned()).collect::<Vec<_>>()
        }));
    }
    assert_eq!(seen.len(), 6, "every book had a turn, and no picture: {seen:?}");
    assert!(h.read(|r| r.tile_play.is_none()), "none is the pointer's");
}

/// With room for all of them none is stopped, and each goes through its pages.
#[gpui::test]
fn books_flip_on_while_none_waits(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-all", 2);
    ticks_until(&mut h, "both flip", two_show_pages);
    let first = h.read(moving);
    let mut pages = HashSet::new();
    for _ in 0..TURN * 2 {
        ticks(&mut h, 1);
        pages.insert(h.read(|r| {
            let image = r.moving_tiles.plays[0].frame.clone().unwrap();
            let at = image.as_bytes(0).unwrap().len() / 2 + i32::from(image.size(0).width) as usize * 2;
            image.as_bytes(0).unwrap()[at]
        }));
    }
    assert_eq!(h.read(moving), first);
    assert_eq!(pages.len(), 3, "each of its pages: {pages:?}");
}

/// Each of these takes the tiles out of sight, or is the user's word that they
/// are not to move.
#[gpui::test]
fn tiles_stop_and_let_go_when_they_are_not_seen(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-stop", 2);
    let visible = |h: &mut Harness, on: bool| h.update(|r, cx| r.window_seen(on, cx));
    type Step<'a> = Box<dyn Fn(&mut Harness) + 'a>;
    let cases: Vec<(&str, Step, Step)> = vec![
        (
            "scrolled away",
            Box::new(|h| h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 20, offset_in_item: px(0.0) }))),
            Box::new(|h| h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) }))),
        ),
        ("the window hidden", Box::new(|h| visible(h, false)), Box::new(|h| visible(h, true))),
        ("under a dialog", Box::new(|h| h.keys("ctrl-,")), Box::new(|h| h.keys("escape"))),
        (
            "filtered out",
            Box::new(|h| {
                h.update(|r, cx| {
                    r.kind = KindFilter::Photos;
                    r.recompute_shown();
                    cx.notify();
                });
            }),
            Box::new(|h| {
                h.update(|r, cx| {
                    r.kind = KindFilter::All;
                    r.recompute_shown();
                    cx.notify();
                });
            }),
        ),
        (
            "in the player",
            Box::new(|h| {
                let i = h.read(|r| r.lib.entries.len() - 1);
                h.update(|r, cx| r.open(i, cx));
            }),
            Box::new(|h| h.update(|r, cx| r.go_browse(None, cx))),
        ),
        (
            "set not to move",
            Box::new(|h| {
                h.update(|r, cx| {
                    r.settings.book_tiles = TileMotion::Pointed;
                    cx.notify();
                });
            }),
            Box::new(|h| h.update(|r, _| r.settings.book_tiles = TileMotion::All)),
        ),
    ];
    for (what, stop, again) in cases {
        // Back from the player the grid shows the file it was on.
        h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) }));
        ticks_until(&mut h, &format!("they flip before: {what}"), two_show_pages);
        let shown: Vec<_> = h.read(|r| r.moving_tiles.plays.iter().map(|p| p.frame.as_ref().unwrap().id).collect());
        DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        stop(&mut h);
        assert_eq!(h.read(moving), [0; 0], "{what}");
        let dropped = DROPPED_IMAGES.with_borrow(|d| d.clone());
        assert!(shown.iter().all(|i| dropped.contains(i)), "{what}: the pictures are let go");
        ticks(&mut h, TURN + 5);
        assert_eq!(h.read(moving), [0; 0], "{what}: none starts");
        again(&mut h);
    }
}

/// A tile still in sight keeps its picture while the grid scrolls, and nothing
/// new starts until it rests.
#[gpui::test]
fn no_tile_starts_while_the_grid_scrolls(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-scroll", 2);
    for k in 0..12u8 {
        h.update(|r, _| {
            r.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(f32::from(k % 2) * 8.0 + 4.0) });
        });
        ticks(&mut h, 1);
        assert_eq!(h.read(moving), [0; 0], "step {k}");
    }
    ticks_until(&mut h, "they flip", two_show_pages);
    let page = |r: &Rosier| r.moving_tiles.plays.iter().map(|p| p.frame.as_ref().map(|f| f.id)).collect::<Vec<_>>();
    h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(20.0) }));
    let held = h.read(page);
    for k in 0..12u8 {
        h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(f32::from(k % 2) + 20.0) }));
        ticks(&mut h, 1);
        assert_eq!(h.read(page), held, "step {k}: the page stays");
    }
    ticks(&mut h, 12);
    assert_ne!(h.read(page), held, "they flip on");
}

#[gpui::test]
fn the_book_under_the_pointer_flips_first_and_on(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-pointer", 6);
    ticks_until(&mut h, "two flip", two_show_pages);
    let last = h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with("a05.cbz"))).unwrap();
    assert!(!h.read(moving).contains(&last));
    h.update(|r, cx| {
        let px = r.tile_size_of(last).1;
        r.hover_tile(Some(last), px, cx);
    });
    ticks(&mut h, 4);
    for _ in 0..TURN * 4 {
        let now = h.read(moving);
        assert!(now.contains(&last) && now.len() <= 2, "{now:?}");
        ticks(&mut h, 1);
    }
    // It goes on when the pointer leaves, and has no more than its turn.
    h.update(|r, cx| r.hover_tile(None, (0, 0), cx));
    assert!(h.read(moving).contains(&last));
    ticks_until(&mut h, "its turn is over", |r| !moving(r).contains(&last));
}

/// A book of one page, and one that cannot be read, take no other's place, and
/// the pointer on them holds nothing up.
#[gpui::test]
fn a_book_that_cannot_flip_takes_no_place(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-still", 2);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    comic(&src.join("0one.cbz"), std::iter::once(png(60, 90, 9)));
    crate::book::tests::zip_of(&src.join("0bad.cbz"), &[("0.jpg", b"not a picture"), ("1.jpg", b"nor this")]);
    h.update(|r, cx| r.rescan(cx));
    let named = |r: &Rosier, name: &str| r.lib.entries.iter().position(|e| e.path.ends_with(name));
    let one = h.wait_for(|r| named(r, "0one.cbz")).unwrap();
    ticks_until(&mut h, "the two others flip", |r| {
        let good = [named(r, "a00.cbz"), named(r, "a01.cbz")].map(Option::unwrap);
        two_show_pages(r) && moving(r).iter().all(|i| good.contains(i))
    });
    let good = h.read(moving);
    ticks(&mut h, TURN * 2);
    assert_eq!(h.read(moving), good);
    h.update(|r, cx| r.hover_tile(Some(one), (96, 96), cx));
    assert_eq!(h.read(|r| r.tile_hovered), None);
}

/// A rescan that moves the files along leaves the tiles moving.
#[gpui::test]
fn tiles_flip_on_through_a_rescan(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-rescan", 2);
    ticks_until(&mut h, "both flip", two_show_pages);
    let names = |r: &Rosier| moving(r).iter().map(|&i| r.lib.entries[i].path.clone()).collect::<Vec<_>>();
    let (before, at) = (h.read(names), h.read(moving));
    let src = h.read(|r| r.lib.sources[0].path.clone());
    picture(&src.join("0first.png"), 16, 16, 1);
    std::fs::remove_file(&before[1]).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&src.join("0first.png"))).is_some());
    assert_eq!(h.read(names), before[..1], "the one deleted stops");
    assert_ne!(h.read(moving)[0], at[0], "at its new place");
}

/// Never and with the pointer: nothing moves by itself.
#[gpui::test]
fn no_tile_moves_by_itself_unless_set_to(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-off", 2);
    for motion in [TileMotion::Never, TileMotion::Pointed] {
        h.update(|r, _| r.settings.book_tiles = motion);
        ticks(&mut h, TURN);
        assert_eq!(h.read(moving), [0; 0]);
        h.update(|r, cx| r.hover_tile(Some(0), (96, 96), cx));
        ticks(&mut h, 5);
        assert_eq!(h.read(|r| r.tile_play.is_some()), motion == TileMotion::Pointed);
        h.update(|r, cx| r.hover_tile(None, (0, 0), cx));
    }
}

#[gpui::test]
fn videos_on_screen_play_by_themselves(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("tiles-videos");
    let src = library(&dir.0);
    let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm");
    for k in 0..3 {
        std::fs::copy(&clip, src.join(format!("c{k}.webm"))).unwrap();
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.update(|r, _| {
        r.moving_tiles.room = Room { tiles: 2, books: 1 };
        r.settings.video_tiles = TileMotion::All;
    });
    let mut seen = HashSet::new();
    ticks_until(&mut h, "two play", two_show_pages);
    for _ in 0..TURN * 3 {
        ticks(&mut h, 1);
        std::thread::sleep(Duration::from_millis(5));
        let now = h.read(|r| r.moving_tiles.plays.iter().map(|p| (p.entry, p.frame.is_some())).collect::<Vec<_>>());
        assert!(now.len() <= 2);
        seen.extend(now.into_iter().filter(|p| p.1).map(|p| p.0));
    }
    assert_eq!(seen.len(), 3, "each had its turn");
    h.keys("ctrl-,");
    assert_eq!(h.read(moving), [0; 0]);
}

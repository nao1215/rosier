//! The library's tiles set to move by themselves. Only those on screen do, in
//! turns where they are too much at once, and whatever takes them out of sight stops them and lets go
//! of their pictures.

use super::*;
use crate::entries::nr;
use crate::prefs::TileMotion;
use crate::render_images::DROPPED_IMAGES;
use crate::turns::{Room, TURN};

/// The pixels a video is taken to have until it plays.
const HD: u64 = 1920 * 1080;

/// The clock's step (`spawn_clock`).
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
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == books + 300).then_some(())).is_some());
    h.update(|r, _| {
        r.browser.moving_tiles_mut().room = Room { pixels: 0, books: 2 };
        r.base.settings.book_tiles = TileMotion::All;
    });
    h
}

fn moving(r: &Rosier) -> Vec<EntryIx> {
    r.browser.moving_tiles().plays.iter().map(|p| p.entry).collect()
}

fn two_show_pages(r: &Rosier) -> bool {
    r.browser.moving_tiles().plays.iter().filter(|p| p.frame.is_some()).count() == 2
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
            let shown = r.browser.moving_tiles().plays.iter().filter(|p| p.frame.is_some());
            shown.map(|p| r.base.lib.entries()[p.entry].path.file_name().unwrap().to_owned()).collect::<Vec<_>>()
        }));
    }
    assert_eq!(seen.len(), 6, "every book had a turn, and no picture: {seen:?}");
    assert!(h.read(|r| r.browser.pointed().play.is_none()), "none is the pointer's");
}

/// The blue of the pixel in the middle of `image`, which tells the pages apart.
fn middle(image: &gpui::RenderImage) -> u8 {
    let bytes = image.as_bytes(0).unwrap();
    bytes[bytes.len() / 2 + i32::from(image.size(0).width) as usize * 2]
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
        pages.insert(h.read(|r| middle(r.browser.moving_tiles().plays[0].frame.as_ref().unwrap())));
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
            Box::new(|h| {
                h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 20, offset_in_item: px(0.0) }));
            }),
            Box::new(|h| {
                h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) }));
            }),
        ),
        ("the window hidden", Box::new(|h| visible(h, false)), Box::new(|h| visible(h, true))),
        ("under a dialog", Box::new(|h| h.keys("ctrl-,")), Box::new(|h| h.keys("escape"))),
        (
            "filtered out",
            Box::new(|h| {
                h.update(|r, cx| {
                    r.browser.filter_kind(KindFilter::Photos);
                    r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
                    cx.notify();
                });
            }),
            Box::new(|h| {
                h.update(|r, cx| {
                    r.browser.filter_kind(KindFilter::All);
                    r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
                    cx.notify();
                });
            }),
        ),
        (
            "in the player",
            Box::new(|h| {
                let i = h.read(|r| r.base.lib.entries().len() - 1);
                h.update(|r, cx| r.open(nr(i), cx));
            }),
            Box::new(|h| h.update(|r, cx| r.screens().browse(None, cx))),
        ),
        (
            "set not to move",
            Box::new(|h| {
                h.update(|r, cx| {
                    r.base.settings.book_tiles = TileMotion::Pointed;
                    cx.notify();
                });
            }),
            Box::new(|h| h.update(|r, _| r.base.settings.book_tiles = TileMotion::All)),
        ),
    ];
    for (what, stop, again) in cases {
        // Back from the player the grid shows the file it was on.
        h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) }));
        ticks_until(&mut h, &format!("they flip before: {what}"), two_show_pages);
        let shown: Vec<_> =
            h.read(|r| r.browser.moving_tiles().plays.iter().map(|p| p.frame.as_ref().unwrap().id).collect());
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

/// A tile still in sight goes on while the grid scrolls, and nothing new starts
/// until it rests.
#[gpui::test]
fn no_tile_starts_while_the_grid_scrolls(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-scroll", 2);
    for k in 0..12u8 {
        h.update(|r, _| {
            r.browser.grid().scroll_to(ListOffset { item_ix: 0, offset_in_item: px(f32::from(k % 2) * 8.0 + 4.0) });
        });
        ticks(&mut h, 1);
        assert_eq!(h.read(moving), [0; 0], "step {k}");
    }
    ticks_until(&mut h, "they flip", two_show_pages);
    let page =
        |r: &Rosier| r.browser.moving_tiles().plays.iter().map(|p| p.frame.as_ref().map(|f| f.id)).collect::<Vec<_>>();
    h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 0, offset_in_item: px(20.0) }));
    let (first, flipping) = (h.read(page), h.read(moving));
    let mut flipped = false;
    for k in 0..12u8 {
        h.update(|r, _| {
            r.browser.grid().scroll_to(ListOffset { item_ix: 0, offset_in_item: px(f32::from(k % 2) + 20.0) });
        });
        ticks(&mut h, 1);
        assert_eq!(h.read(moving), flipping, "step {k}: no other starts");
        flipped |= h.read(page) != first;
    }
    assert!(flipped, "they stand still");
}

#[gpui::test]
fn the_book_under_the_pointer_flips_first_and_on(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-pointer", 6);
    ticks_until(&mut h, "two flip", two_show_pages);
    let last = h.read(|r| r.base.lib.entries().named("a05.cbz")).unwrap();
    assert!(!h.read(moving).contains(&last));
    h.update(|r, cx| {
        let px = r.browser.grid.tile_size_of(last).1;
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(last),
            px,
            cx,
        );
    });
    ticks(&mut h, 4);
    for _ in 0..TURN * 4 {
        let now = h.read(moving);
        assert!(now.contains(&last) && now.len() <= 2, "{now:?}");
        ticks(&mut h, 1);
    }
    // It goes on when the pointer leaves, and has no more than its turn.
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            None,
            (0, 0),
            cx,
        );
    });
    assert!(h.read(moving).contains(&last));
    ticks_until(&mut h, "its turn is over", |r| !moving(r).contains(&last));
}

/// A book of one page, and one that cannot be read, take no other's place, and
/// the pointer on them holds nothing up.
#[gpui::test]
fn a_book_that_cannot_flip_takes_no_place(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-still", 2);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    comic(&src.join("0one.cbz"), std::iter::once(png(60, 90, 9)));
    rosier_media::book::tests::zip_of(&src.join("0bad.cbz"), &[("0.jpg", b"not a picture"), ("1.jpg", b"nor this")]);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let named = |r: &Rosier, name: &str| r.base.lib.entries().named(name);
    let one = h.wait_for(|r| named(r, "0one.cbz")).unwrap();
    ticks_until(&mut h, "the two others flip", |r| {
        let good = [named(r, "a00.cbz"), named(r, "a01.cbz")].map(Option::unwrap);
        two_show_pages(r) && moving(r).iter().all(|i| good.contains(i))
    });
    let good = h.read(moving);
    ticks(&mut h, TURN * 2);
    assert_eq!(h.read(moving), good);
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(one),
            (96, 96),
            cx,
        );
    });
    assert_eq!(h.read(|r| r.browser.pointed().tile), None);
}

/// A rescan that moves the files along leaves the tiles moving.
#[gpui::test]
fn tiles_flip_on_through_a_rescan(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-rescan", 2);
    ticks_until(&mut h, "both flip", two_show_pages);
    let names = |r: &Rosier| moving(r).iter().map(|&i| r.base.lib.entries()[i].path.clone()).collect::<Vec<_>>();
    let (before, at) = (h.read(names), h.read(moving));
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    picture(&src.join("0first.png"), 16, 16, 1);
    std::fs::remove_file(&before[1]).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&src.join("0first.png"))).is_some());
    assert_eq!(h.read(names), before[..1], "the one deleted stops");
    assert_ne!(h.read(moving)[0].row(), at[0].row(), "at its new place");
}

/// Never and with the pointer: nothing moves by itself.
#[gpui::test]
fn no_tile_moves_by_itself_unless_set_to(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-off", 2);
    for motion in [TileMotion::Never, TileMotion::Pointed] {
        h.update(|r, _| r.base.settings.book_tiles = motion);
        ticks(&mut h, TURN);
        assert_eq!(h.read(moving), [0; 0]);
        h.update(|r, cx| {
            r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
                Some(nr(0)),
                (96, 96),
                cx,
            );
        });
        ticks(&mut h, 5);
        assert_eq!(h.read(|r| r.browser.pointed().play.is_some()), motion == TileMotion::Pointed);
        h.update(|r, cx| {
            r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
                None,
                (0, 0),
                cx,
            );
        });
    }
}

/// A library of videos alone, set to move by themselves within `pixels`.
/// Each is a fixture under another name. None without libmpv.
fn videos_that_move(cx: &mut TestAppContext, name: &str, videos: &[(&str, &str)], pixels: u64) -> Option<Harness> {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return None;
    }
    let dir = TempDir::new(name);
    let src = library(&dir.0);
    for (from, to) in videos {
        let from = rosier_media::test_dir::from_root("tests/fixtures").join(from);
        std::fs::copy(from, src.join(to)).unwrap();
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.update(|r, _| {
        r.browser.moving_tiles_mut().room = Room { pixels, books: 0 };
        r.base.settings.video_tiles = TileMotion::All;
    });
    Some(h)
}

/// The library with 60 videos listed and room for all of them. The tiles are as large as they get,
/// so six play at once. Small tiles had dozens play, each with threads of its own, and on a busy
/// machine the tests did not keep up with their frames.
fn many_videos_that_move(cx: &mut TestAppContext, name: &str) -> Option<Harness> {
    let names: Vec<String> = (0..60).map(|k| format!("c{k:02}.webm")).collect();
    let clips: Vec<(&str, &str)> = names.iter().map(|n| ("clip.webm", n.as_str())).collect();
    let mut h = videos_that_move(cx, name, &clips, 60 * HD)?;
    h.update(|r, cx| {
        r.browser.grid.size_tiles(crate::theme::TILE_MAX);
        r.browser.filter_kind(KindFilter::Videos);
        r.browser.recompute_keeping_place(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        cx.notify();
    });
    Some(h)
}

/// The pixels of clip.webm.
const CLIP: u64 = 96 * 64;
const CLIPS: [(&str, &str); 3] = [("clip.webm", "c0.webm"), ("clip.webm", "c1.webm"), ("clip.webm", "c2.webm")];

/// Taken for larger ones at first, small videos all play once their size is
/// known.
#[gpui::test]
fn small_videos_all_play_and_stop_under_a_dialog(cx: &mut TestAppContext) {
    let Some(mut h) = videos_that_move(cx, "tiles-videos", &CLIPS, 2 * HD) else { return };
    let all = |r: &Rosier| r.browser.moving_tiles().plays.iter().filter(|p| p.frame.is_some()).count() == 3;
    ticks_until(&mut h, "all three play", all);
    let before = h.read(moving);
    ticks(&mut h, TURN * 2);
    assert_eq!(h.read(moving), before, "none has to wait");
    h.keys("ctrl-,");
    assert_eq!(h.read(moving), [0; 0]);
}

/// With "Less memory" fewer start at once, however much room the computer has, and
/// some of those that play stop as it is chosen.
#[gpui::test]
fn less_memory_has_fewer_videos_play_at_once(cx: &mut TestAppContext) {
    let names: Vec<String> = (0..9).map(|k| format!("c{k}.webm")).collect();
    let clips: Vec<(&str, &str)> = names.iter().map(|n| ("clip.webm", n.as_str())).collect();
    let Some(mut h) = videos_that_move(cx, "tiles-less", &clips, 100 * HD) else { return };
    // Their size is known with their first frame.
    let all = |r: &Rosier| r.browser.moving_tiles().plays.iter().filter(|p| p.frame.is_some()).count() == 9;
    ticks_until(&mut h, "all of them play", all);
    // As if they were 1080p.
    h.update(|r, cx| {
        let videos = moving(r);
        r.browser.moving_tiles_mut().take_for(&videos, 1920 * 1080);
        r.set_settings(|s| s.save_memory = true, cx);
    });
    ticks_until(&mut h, "six are left", |r| moving(r).len() == 6);
}

/// Videos that turn out larger than there is room for stop, down to one, and
/// then take turns.
#[gpui::test]
fn videos_found_too_large_take_turns(cx: &mut TestAppContext) {
    let Some(mut h) = videos_that_move(cx, "tiles-large", &CLIPS, 0) else { return };
    let mut seen = HashSet::new();
    // Room for all of them as long as their size is not known.
    h.update(|r, _| r.browser.moving_tiles_mut().room.pixels = 3 * HD);
    ticks_until(&mut h, "all three play", |r| moving(r).len() == 3);
    h.update(|r, _| r.browser.moving_tiles_mut().room.pixels = CLIP - 1);
    ticks_until(&mut h, "one is left", |r| moving(r).len() == 1);
    for _ in 0..TURN * 5 {
        ticks(&mut h, 1);
        std::thread::sleep(Duration::from_millis(3));
        let now =
            h.read(|r| r.browser.moving_tiles().plays.iter().map(|p| (p.entry, p.frame.is_some())).collect::<Vec<_>>());
        assert_eq!(now.len(), 1, "one plays, though it is past the room alone");
        seen.extend(now.into_iter().filter(|p| p.1).map(|p| p.0));
    }
    assert_eq!(seen.len(), 3, "each had its turn");
}

/// Books flip however much the videos take, and the other way round.
#[gpui::test]
fn books_take_nothing_of_the_videos_room(cx: &mut TestAppContext) {
    let Some(mut h) = videos_that_move(cx, "tiles-both", &CLIPS, 3 * CLIP) else { return };
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    for b in 0..3 {
        comic(&src.join(format!("b{b}.cbz")), (0..3u8).map(|k| png(60, 90, k * 60)));
    }
    h.update(|r, cx| {
        r.browser.moving_tiles_mut().room.books = 3;
        r.base.settings.book_tiles = TileMotion::All;
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    ticks_until(&mut h, "all six move", |r| {
        r.browser.moving_tiles().plays.iter().filter(|p| p.frame.is_some()).count() == 6
    });
}

/// A video in a tile opens no sound at all, by itself or under the pointer.
/// Muted, each still opened the sound card and showed in the system's mixer.
#[gpui::test]
fn a_video_in_a_tile_has_no_sound_track(cx: &mut TestAppContext) {
    let Some(mut h) = videos_that_move(cx, "tiles-sound", &[("tracks.mkv", "t.mkv")], 0) else { return };
    let i = h.read(|r| r.base.lib.entries().named("t.mkv")).unwrap();
    for motion in [TileMotion::All, TileMotion::Pointed] {
        h.update(|r, cx| {
            r.base.settings.video_tiles = motion;
            r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
                None,
                (0, 0),
                cx,
            );
        });
        ticks(&mut h, 1);
        if motion == TileMotion::Pointed {
            h.update(|r, cx| {
                r.browser
                    .tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures)
                    .hover(Some(i), (96, 96), cx);
            });
        }
        ticks_until(&mut h, "it plays", |r| r.browser.plays.frame(&r.base.settings, &r.base.nav, i).is_some());
        let tracks = h.read(|r| {
            let play = r.browser.pointed().play.iter().chain(&r.browser.moving_tiles().plays).next().unwrap();
            play.video.as_ref().unwrap().tracks()
        });
        let sound: Vec<_> = tracks.iter().filter(|t| t.kind == TrackKind::Audio).map(|t| t.selected).collect();
        assert!(!sound.is_empty() && !sound.contains(&true), "{motion:?}: {sound:?}");
    }
}

/// A solid 7z takes the place of three books, and flips through its pages.
#[gpui::test]
fn a_solid_book_takes_more_of_the_room(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-solid", 3);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (_made, book) = rosier_media::book::tests::solid_book("tiles-solid-7z", 5, 4000);
    std::fs::copy(book, src.join("0solid.cb7")).unwrap();
    h.update(|r, cx| {
        r.browser.moving_tiles_mut().room.books = 4;
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let solid = h.wait_for(|r| r.base.lib.find(&src.join("0solid.cb7"))).unwrap();
    // All four start, taken for ordinary ones. It has its turn once it is known
    // what it takes.
    ticks_until(&mut h, "it flips", |r| {
        r.browser.plays.frame(&r.base.settings, &r.base.nav, solid).is_some() && moving(r).len() == 2
    });
    let mut shown = HashSet::new();
    for _ in 0..TURN - 8 {
        ticks(&mut h, 1);
        shown.extend(h.read(|r| r.browser.plays.frame(&r.base.settings, &r.base.nav, solid).map(|f| middle(f))));
    }
    assert!(shown.len() >= 3, "page after page: {shown:?}");
}

/// How much neighboring pixels of `image` differ at most, in its lines.
fn sharpest(image: &gpui::RenderImage) -> u8 {
    let (w, px) = (i32::from(image.size(0).width) as usize, image.as_bytes(0).unwrap());
    let lines = px.chunks(w * 4);
    lines.flat_map(|l| l.windows(5).step_by(4).map(|p| p[0].abs_diff(p[4]))).max().unwrap()
}

/// With the thumbnails blurred the tiles still move, blurred too. A video needs
/// no large picture for that.
#[gpui::test]
fn blurred_tiles_move_and_stay_blurred(cx: &mut TestAppContext) {
    let Some(mut h) = videos_that_move(cx, "tiles-blurred", &CLIPS, 3 * HD) else { return };
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let bars = || {
        let mut png = std::io::Cursor::new(Vec::new());
        let page = image::RgbImage::from_fn(240, 360, |x, _| image::Rgb([if x / 8 % 2 == 0 { 0 } else { 255 }; 3]));
        page.write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.into_inner()
    };
    comic(&src.join("bars.cbz"), (0..3).map(|_| bars()));
    h.update(|r, cx| {
        r.browser.moving_tiles_mut().room.books = 3;
        r.base.settings.book_tiles = TileMotion::All;
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let frames = |r: &Rosier| r.browser.moving_tiles().plays.iter().filter(|p| p.frame.is_some()).count();
    ticks_until(&mut h, "all four move", |r| frames(r) == 4);
    let book = h.read(|r| r.base.lib.entries().iter().position(|e| e.kind == rosier_media::media::Kind::Book)).unwrap();
    let sharp = h.read(|r| sharpest(r.browser.plays.frame(&r.base.settings, &r.base.nav, nr(book)).unwrap()));
    assert!(sharp > 200, "{sharp}");
    h.update(|r, cx| {
        r.base.settings.blur_thumbs = true;
        // None of the sharp ones shows from here on.
        assert!(
            r.base.lib.entries().numbers().all(|i| r.browser.plays.frame(&r.base.settings, &r.base.nav, i).is_none())
        );
        cx.notify();
    });
    let shown = |r: &Rosier| {
        r.base
            .lib
            .entries()
            .numbers()
            .filter_map(|i| r.browser.plays.frame(&r.base.settings, &r.base.nav, i).cloned())
            .collect::<Vec<_>>()
    };
    ticks_until(&mut h, "all four move again", |r| shown(r).len() == 4);
    let side = h.read(|r| r.base.settings.blur()).unwrap() as i32;
    for image in h.read(shown) {
        let size = image.size(0);
        assert!(i32::from(size.width).max(size.height.into()) <= side, "{size:?}");
    }
    let blurred = h.read(|r| sharpest(r.browser.plays.frame(&r.base.settings, &r.base.nav, nr(book)).unwrap()));
    assert!(blurred < sharp / 4, "{blurred} against {sharp}");
}

/// All there is room for start with the same tick.
#[gpui::test]
fn the_tiles_start_together(cx: &mut TestAppContext) {
    let mut h = books_that_move(cx, "tiles-together", 6);
    h.update(|r, _| r.browser.moving_tiles_mut().room.books = 6);
    let mut before = 0;
    ticks_until(&mut h, "they start", |r| !moving(r).is_empty() || r.base.pictures.grid().pending > 0);
    for _ in 0..100 {
        let now = h.read(|r| moving(r).len());
        assert!(now == 0 || now == 6, "{now} after {before}");
        before = now;
        if now == 6 {
            return;
        }
        ticks(&mut h, 1);
    }
    panic!("they never start");
}

/// Videos play on while their tiles change size, and their frames take the new
/// one. Each change opened all of them again.
#[gpui::test]
fn videos_play_on_as_their_tiles_change_size(cx: &mut TestAppContext) {
    let Some(mut h) = videos_that_move(cx, "tiles-resized", &CLIPS, 3 * HD) else { return };
    let shown = |r: &Rosier| r.browser.moving_tiles().plays.iter().filter(|p| p.frame.is_some()).count();
    ticks_until(&mut h, "all three play", |r| shown(r) == 3);
    let plays = h.read(|r| r.browser.moving_tiles().last_id());
    for side in [170.0, 210.0, 340.0, 420.0] {
        h.update(|r, cx| {
            r.browser.set_tile_size(side);
            cx.notify();
        });
        ticks(&mut h, 4);
    }
    assert!(h.read(|r| {
        r.browser.moving_tiles().plays.iter().all(|p| p.frames() == r.browser.grid.tile_pixels(&r.base.window, p.entry))
    }));
    assert_eq!(h.read(|r| (shown(r), r.browser.moving_tiles().last_id())), (3, plays), "none was opened again");
}

/// Scrolled slowly, the library has its videos start before they come into view.
/// Scrolled fast, it waits until it rests.
#[gpui::test]
fn videos_start_ahead_of_a_slow_scroll(cx: &mut TestAppContext) {
    let Some(mut h) = many_videos_that_move(cx, "tiles-ahead") else { return };
    ticks_until(&mut h, "those on screen play", |r| !moving(r).is_empty() && r.base.pictures.grid().pending == 0);
    let (row_h, view_h) = h.read(|r| (r.browser.cell_w(), r.browser.grid.rows_view_h()));
    let to = |h: &mut Harness, top: f32| {
        h.update(|r, cx| {
            let (item_ix, offset) = crate::grid::row_offset(top, r.browser.cell_w());
            r.browser.grid().scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
            cx.notify();
        });
        ticks(h, 1);
    };
    let below = |r: &Rosier| {
        let last = r.browser.grid.tiles_on_screen(0.0).last().copied().unwrap();
        moving(r).iter().any(|&i| r.browser.rows().position(i) > r.browser.rows().position(last))
    };
    assert!(!h.read(below));
    let all_play = |r: &Rosier| r.browser.grid.tiles_on_screen(0.0).iter().all(|i| moving(r).contains(i));
    let mut early = 0;
    for k in 1..=8 {
        to(&mut h, k as f32 * row_h * 0.15);
        assert!(h.read(all_play), "step {k}");
        early += u32::from(h.read(below));
    }
    assert!(early > 0, "none starts before it is seen");
    // At rest none plays out of sight.
    ticks(&mut h, 3);
    assert!(!h.read(below));
    let before = h.read(moving);
    to(&mut h, row_h * 1.2 + view_h * 1.5);
    assert!(h.read(moving).iter().all(|i| before.contains(i)), "none started in a jump");
}

/// Only the rows the grid reaches next count as ahead, also while one of them comes
/// through the gap between two rows. A video on screen is not stopped for one ahead.
#[gpui::test]
fn a_video_ahead_waits_for_room_and_plays_through_the_gap(cx: &mut TestAppContext) {
    let Some(mut h) = many_videos_that_move(cx, "tiles-gap") else { return };
    let row_h = h.read(|r| r.browser.cell_w());
    let to = |h: &mut Harness, top: f32| {
        h.update(|r, cx| {
            let (item_ix, offset) = crate::grid::row_offset(top, r.browser.cell_w());
            r.browser.grid().scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
            cx.notify();
        });
        ticks(h, 1);
    };
    to(&mut h, row_h * 1.5);
    ticks_until(&mut h, "those on screen play", |r| !moving(r).is_empty() && r.base.pictures.grid().pending == 0);
    // Up to the first row, by a few points a tick.
    let first = h.read(|r| r.browser.rows().rows[0][0]);
    to(&mut h, row_h + 40.0);
    ticks(&mut h, 3);
    assert!(!h.read(|r| moving(r).contains(&first)), "it is far away");
    let mut started = false;
    for top in [10.0, 6.0, 2.0, -2.0, -6.0, -10.0] {
        to(&mut h, row_h + top);
        let on = h.read(|r| moving(r).contains(&first));
        assert!(on || !started, "stopped at {top}");
        started |= on;
    }
    assert!(started);
    // With room for no more, those on screen go on.
    h.update(|r, _| r.browser.moving_tiles_mut().room = Room { pixels: 1, books: 0 });
    to(&mut h, row_h * 2.0);
    ticks(&mut h, 80);
    let shown = |r: &Rosier| r.browser.grid.tiles_on_screen(0.0);
    for k in 1..12 {
        to(&mut h, row_h * 2.0 + k as f32 * 2.0);
        assert!(h.read(|r| moving(r).iter().all(|i| shown(r).contains(i))), "step {k}");
    }
}

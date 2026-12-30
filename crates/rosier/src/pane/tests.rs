use super::fit::base_rect;
use super::playback::preview_second;
use super::*;
use crate::entries::{nr, nrs};
use crate::queue::{Queue, Rng};
use std::time::Duration;

/// The images that go with `change`.
fn let_go(change: impl FnOnce()) -> Vec<gpui::ImageId> {
    crate::render_images::DROPPED_IMAGES.take();
    change();
    crate::render_images::DROPPED_IMAGES.take()
}

fn ready(entry: EntryIx) -> Ready {
    let strip = rosier_media::pixels::Bgra { width: 1, height: 1, pixels: vec![0; 4] };
    Ready {
        sphere: None,
        entry: Some(entry),
        long: 1,
        image: crate::render_images::to_render_image(strip.clone()).unwrap(),
        strip,
        full: (1, 1),
        partial: false,
        complete: true,
        first_missing: false,
    }
}

#[gpui::test]
fn regression_new_generation_clears_pending_decodes() {
    let mut p = Pane::empty();
    p.state_mut().sharp.making.busy = true;
    p.state_mut().sharp.making.again = true;
    p.state_mut().reading.column.loading.push(PathBuf::from("page.png"));
    p.begin_item(Starting::default());
    assert!(!p.sharp.making.busy && !p.sharp.making.again, "the new item can request its own crop");
    assert!(p.reading.column.loading.is_empty(), "old page requests cannot block the new generation");
}

#[test]
fn beginning_an_item_preserves_only_locked_still_views() {
    for (locked, video_next, expected_view) in [
        (false, false, (1.0, (0.0, 0.0))),
        (false, true, (1.0, (0.0, 0.0))),
        (true, false, (3.0, (20.0, -10.0))),
        (true, true, (1.0, (0.0, 0.0))),
    ] {
        let mut p = pane(3);
        p.state_mut().view.lock_view = locked;
        p.state_mut().view.zoom = 3.0;
        p.state_mut().view.pan = (20.0, -10.0);
        p.state_mut().view.drag = Some((1.0, 2.0));
        p.state_mut().reading.column.scroll = 40.0;
        p.state_mut().notes.error = Some(PaneError { reason: "pane.reason_format", name: None });
        p.state_mut().play.time = (12.0, 20.0);
        p.state_mut().motion.has = true;
        p.state_mut().play.seek_preview.making.busy = true;
        p.state_mut().play.paused = true;
        p.state_mut().list.queue.pos = 1;
        p.state_mut().reading.page = 7;
        p.state_mut().list.queue.upcoming = Some(2);
        p.state_mut().reading.auto_step = true;
        p.state_mut().reading.column.stopped = true;
        p.state_mut().play.chapters = vec![2.0];
        p.state_mut().sharp.making.busy = true;
        p.state_mut().sharp.making.again = true;
        let frame = ready(nr(0));
        p.state_mut().screen.shown = Some(nr(0));
        p.state_mut().screen.frame = Some(frame.image.clone());
        p.state_mut().screen.glass_src = Some(frame.strip);
        p.state_mut().screen.decoded_long = 1;
        p.state_mut().view.full = (1, 1);
        p.state_mut().sharp.whole = Some((nr(0), std::sync::Arc::new(ready(nr(0)).strip)));
        p.state_mut().sharp.loading = Some(nr(0));
        let (detail, motion) = (ready(nr(0)).image, ready(nr(0)).image);
        let of_item = [detail.id, motion.id];
        let preview = ready(nr(0)).image;
        p.state_mut().sharp.cut = Some((detail, [0.0; 4]));
        p.state_mut().motion.frame = Some(motion);
        p.state_mut().play.seek_preview.image = Some(((0, 4), preview.clone()));
        let generation = p.generation;
        let before = Instant::now();
        let video = crate::library::tests::entry(1, "/x/next.mp4", rosier_media::media::Kind::Video, 1, 1);
        let next = Starting { item: video_next.then_some(&video), ..Starting::default() };
        let gone = let_go(|| p.begin_item(next));
        assert_eq!((p.view.zoom, p.view.pan), expected_view, "locked={locked}, video={video_next}");
        assert_ne!(p.generation, generation);
        assert_ne!(p.generation, Pane::empty().generation, "generations are process-wide");
        assert!(p.play.shown_at >= before);
        assert!(p.view.drag.is_none() && p.notes.error.is_none() && p.screen.shown.is_none());
        assert_eq!((p.reading.column.scroll, p.play.time), (0.0, (0.0, 0.0)));
        assert!(!p.motion.has && !p.play.seek_preview.making.busy);
        assert!(p.sharp.whole.is_none() && p.sharp.loading.is_none());
        assert!(p.sharp.cut.is_none() && p.motion.frame.is_none());
        assert_eq!(gone, of_item);
        assert_eq!(p.screen.frame.as_ref().unwrap().id, frame.image.id);
        assert_eq!(p.ahead.ready[0].image.id, frame.image.id);
        // Preview and chapters are cleared only after a video starts successfully.
        assert_eq!(p.play.seek_preview.image.as_ref().unwrap().1.id, preview.id);
        assert_eq!(p.play.chapters, vec![2.0]);
        assert!(p.play.paused);
        assert!(!p.sharp.making.busy && !p.sharp.making.again);
        // Beginning a load is not a queue jump (nor a library remap).
        assert_eq!((p.pos, p.reading.page, p.upcoming), (1, 7, Some(2)));
        assert!(p.reading.auto_step && p.reading.column.stopped);
        p.jump(2);
        assert_eq!((p.pos, p.reading.page, p.upcoming), (2, 0, None));
        assert!(!p.reading.auto_step && !p.reading.column.stopped);
    }
}

#[test]
fn a_smaller_sharpening_finishing_last_is_not_shown() {
    let mut p = pane(1);
    p.state_mut().screen.decoded_long = 1000;
    // Zoomed in twice: 2000 asked for, then 4000.
    assert!(p.screen_mut().request_sharper(2000));
    assert!(p.screen_mut().request_sharper(4000));
    // 4000 finishes first and shows; 2000 finishing after it does not.
    let image = || Some(ready(nr(0)).image);
    assert!(p.screen_mut().take_sharper(4000, image()));
    let shown = p.screen.frame.as_ref().map(|frame| frame.id);
    assert!(!p.screen_mut().take_sharper(2000, image()));
    assert_eq!(p.screen.frame.as_ref().map(|frame| frame.id), shown);
    // In order, each shows as it comes.
    let mut p = pane(1);
    p.state_mut().screen.decoded_long = 1000;
    assert!(p.screen_mut().request_sharper(2000));
    assert!(p.screen_mut().take_sharper(2000, image()));
    // One that failed leaves the picture, and may be asked for again.
    assert!(p.screen_mut().request_sharper(4000));
    assert!(p.screen_mut().take_sharper(4000, None));
    assert_eq!(p.screen.frame_long, 2000);
    assert!(p.screen_mut().request_sharper(4000));
}

/// Of the two book views kept, the one wanted again stays when the next
/// comes, though it was decoded first.
#[gpui::test]
fn a_book_view_wanted_again_is_not_the_one_let_go() {
    let key = |long: u32| -> BookKey { (Vec::new(), false, long, false) };
    let mut p = pane(1);
    p.ahead_mut().keep_book(key(1), ready(nr(0)));
    p.ahead_mut().keep_book(key(4), ready(nr(0)));
    assert!(p.ahead_mut().still_wants_book(&key(1)) && !p.ahead_mut().still_wants_book(&key(3)));
    p.ahead_mut().keep_book(key(3), ready(nr(0)));
    assert!(p.ahead_mut().take_book_ready(&key(1)).is_some() && p.ahead_mut().take_book_ready(&key(3)).is_some());
    assert!(p.ahead_mut().take_book_ready(&key(4)).is_none());
}

/// A picture left while a sharper decode is on its way is kept as what
/// it is, so coming back to it asks for the sharper one again.
#[gpui::test]
fn a_picture_left_before_it_was_sharp_is_not_kept_as_sharp() {
    let mut p = pane(2);
    let shown = ready(nr(0));
    p.state_mut().screen.shown = Some(nr(0));
    p.state_mut().screen.frame = Some(shown.image);
    p.state_mut().screen.glass_src = Some(shown.strip);
    (p.state_mut().screen.decoded_long, p.state_mut().screen.frame_long) = (1000, 1000);
    assert!(p.screen_mut().request_sharper(2000));
    p.state_mut().list.queue.pos = 1;
    p.begin_item(Starting::default());
    assert!(p.ahead_mut().take_ready(nr(0), 2000).is_none(), "it was never decoded that large");
    assert_eq!(p.ahead_mut().take_ready(nr(0), 1000).map(|r| r.long), Some(1000));
}

#[test]
fn sharpening_requires_more_than_twenty_five_percent() {
    for have in [0, 1, 3, 4, 100, 103, 8192] {
        let mut p = pane(1);
        p.state_mut().screen.decoded_long = have;
        let threshold = have + have / 4;
        assert!(!p.screen_mut().request_sharper(threshold));
        assert_eq!(p.screen.decoded_long, have);
        assert!(p.screen_mut().request_sharper(threshold + 1));
        assert_eq!(p.screen.decoded_long, threshold + 1);
        assert!(!p.screen_mut().request_sharper(have));
    }
}

#[test]
fn cache_eviction_releases_other_images_but_never_the_displayed_arc() {
    for books in [false, true] {
        for replace in [false, true] {
            let mut p = pane(1);
            let shown = ready(nr(0));
            let frame = shown.image.clone();
            let other = ready(nr(1));
            let of_other = other.image.id;
            p.state_mut().screen.frame = Some(frame.clone());
            let mut keep = |r: Ready| {
                let key = (vec![PathBuf::from(r.entry.unwrap().to_string())], false, 1, false);
                let_go(|| if books { p.ahead_mut().keep_book(key, r) } else { p.ahead_mut().keep(r) })
            };
            assert!(keep(shown).is_empty());
            assert!(keep(other).is_empty());
            let mut gone = Vec::new();
            if replace {
                gone.extend(keep(ready(nr(0))));
                gone.extend(keep(ready(nr(1))));
            } else {
                for entry in 2..6 {
                    gone.extend(keep(ready(nr(entry))));
                }
            }
            assert!(!gone.contains(&frame.id));
            assert!(gone.contains(&of_other));
            assert_eq!(p.screen.frame.as_ref().unwrap().id, frame.id);
        }
    }
}

#[test]
fn clearing_both_caches_keeps_the_displayed_arc() {
    let mut p = pane(1);
    let shown = ready(nr(0));
    let frame = shown.image.clone();
    p.state_mut().screen.frame = Some(frame.clone());
    p.ahead_mut().keep(shown);
    p.ahead_mut().keep_book((vec![], false, 1, false), Ready { image: frame.clone(), ..ready(nr(0)) });
    let other = ready(nr(1));
    let of_other = other.image.id;
    p.ahead_mut().keep(other);
    assert_eq!(let_go(|| p.ahead_mut().clear()), [of_other]);
    assert_eq!(p.screen.frame.as_ref().unwrap().id, frame.id);
    assert!(p.ahead.ready.is_empty() && p.ahead.book_ready.is_empty());
}

#[test]
fn the_seek_bar_maps_the_pointer_to_a_fraction() {
    assert_eq!(fraction_at(150.0, 100.0, 200.0), 0.25);
    assert_eq!(fraction_at(50.0, 100.0, 200.0), 0.0);
    assert_eq!(fraction_at(400.0, 100.0, 200.0), 1.0);
    // A bar not laid out yet (no width) does not divide by zero.
    assert_eq!(fraction_at(100.5, 100.0, 0.0), 0.5);
}

#[test]
fn previews_snap_to_seconds_and_stay_off_the_end() {
    // Short video: whole seconds.
    assert_eq!(preview_second(0.26, 10.0), 3.0);
    // Long video: 1% steps (36 s of an hour).
    assert_eq!(preview_second(0.5, 3600.0), 1800.0);
    assert_eq!(preview_second(0.51, 3600.0), 1836.0);
    // The end is pulled back half a second; under a second it is 0.
    assert_eq!(preview_second(1.0, 10.0), 9.5);
    assert_eq!(preview_second(1.0, 0.3), 0.0);
}

fn pane(n: usize) -> Pane {
    let mut p = Pane::empty();
    p.state_mut().list.queue.items = nrs(0..n).collect();
    p
}

/// Sent back before mpv went anywhere, a video is not there yet though
/// it is past the place. It took the place it left for the one to keep.
#[test]
fn a_video_sent_back_is_not_there_until_it_went_back() {
    let mut back = BackAt {
        path: "/v.mp4".into(),
        at: 30.0,
        ab: None,
        ab_off: None,
        tracks: None,
        scroll: 0.0,
        end_seen: false,
        sent_back: false,
    };
    assert!(!back.reached(0.0, 60.0) && !back.reached(30.0, 0.0), "not read yet");
    assert!(back.reached(29.5, 60.0) && back.reached(45.0, 60.0));
    (back.at, back.sent_back) = (20.0, true);
    assert!(!back.reached(30.0, 60.0), "still where it was");
    assert!(back.reached(20.3, 60.0));
}

/// The mark taken off at the end stays off while the video opens again
/// there, which says 0 at first.
#[test]
fn an_end_seen_lasts_while_the_video_opens_again() {
    let mut p = pane(1);
    assert!(p.reading_mut().video_finished(58.0, 60.0));
    p.state_mut().reading.end_seen = true;
    for (pos, dur) in [(58.0, 60.0), (0.0, 0.0), (0.0, 60.0), (58.0, 60.0)] {
        assert!(!p.reading_mut().video_finished(pos, dur), "{pos} of {dur}");
    }
    assert!(!p.reading_mut().video_finished(30.0, 60.0));
    assert!(p.reading_mut().video_finished(58.0, 60.0), "seen again");
}

#[test]
fn a_shuffle_step_picked_before_the_list_changed_is_picked_anew() {
    let mut rng = Rng::of(1);
    let mut p = pane(50);
    p.state_mut().list.order = PlayOrder::Shuffle;
    // Picked ahead in a long list, then the pane is given a short one.
    let mut u = p.list_mut().peek_next(&mut rng).unwrap();
    while u < 5 {
        p.state_mut().list.queue.upcoming = None;
        u = p.list_mut().peek_next(&mut rng).unwrap();
    }
    p.state_mut().list.queue.items = nrs(0..5).collect();
    p.state_mut().list.queue.pos = 0;
    p.list_mut().step(1, &mut rng);
    assert!(p.pos < 5, "{}", p.pos);
    // Jumped onto the step picked ahead: the next step goes elsewhere.
    let u = p.list_mut().peek_next(&mut rng).unwrap();
    p.state_mut().list.queue.pos = u;
    p.list_mut().step(1, &mut rng);
    assert_ne!(p.pos, u);
}

/// The play order button goes in order, shuffled, round and round, and for
/// a video one again and again. A picture skips that last one.
#[test]
fn the_play_order_button_skips_repeat_one_for_a_picture() {
    let mut p = Pane::empty();
    assert_eq!(p.mode(false), PlayOrder::Loop, "round and round at first");
    let mut seen = Vec::new();
    for _ in 0..4 {
        p.next_mode(false);
        seen.push(p.mode(false));
    }
    assert_eq!(seen, [PlayOrder::InOrder, PlayOrder::Shuffle, PlayOrder::Loop, PlayOrder::InOrder]);
    let mut seen = Vec::new();
    for _ in 0..4 {
        p.next_mode(true);
        seen.push(p.mode(true));
    }
    assert_eq!(seen, [PlayOrder::Shuffle, PlayOrder::Loop, PlayOrder::RepeatOne, PlayOrder::InOrder]);
    // Repeat one set on a video is round and round on a picture.
    for _ in 0..3 {
        p.next_mode(true);
    }
    assert_eq!((p.mode(true), p.mode(false)), (PlayOrder::RepeatOne, PlayOrder::Loop));
}

/// Shuffle in a book-like view puts the list in one random order, the
/// picture on screen first, and gives the list back as it was.
#[test]
fn a_random_order_starts_at_the_picture_shown_and_goes_back() {
    let mut rng = Rng::of(7);
    let list: Vec<EntryIx> = nrs(10..40).collect();
    let mut p = Pane::empty();
    p.state_mut().list.queue = Queue { items: list.clone(), pos: 12, ..Queue::default() };
    let shown = p.current();
    p.state_mut().list.queue.arrange(false, &mut rng);
    assert_eq!((p.items.clone(), p.pos), (list.clone(), 12), "in order already");
    p.state_mut().list.queue.arrange(true, &mut rng);
    assert_eq!((p.current(), p.pos), (shown, 0));
    assert_ne!(p.items, list);
    let mut sorted = p.items.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, list, "each once");
    assert_eq!(p.unshuffled.as_ref(), Some(&list));
    // Asked again, the order made stays.
    let order = p.items.clone();
    p.state_mut().list.queue.arrange(true, &mut rng);
    assert_eq!(p.items, order);
    // Back from further on, still on the picture shown.
    p.state_mut().list.queue.pos = 5;
    let shown = p.current();
    p.state_mut().list.queue.arrange(false, &mut rng);
    assert_eq!((p.current(), p.items.clone(), p.unshuffled.clone()), (shown, list, None));
}

#[test]
fn steps_wrap_around_and_shuffle_never_repeats() {
    let mut rng = Rng::of(7);
    let mut p = pane(3);
    p.list_mut().step(-1, &mut rng);
    assert_eq!(p.pos, 2);
    p.list_mut().step(1, &mut rng);
    assert_eq!(p.pos, 0);
    p.list_mut().step(4, &mut rng);
    assert_eq!(p.pos, 1);
    p.state_mut().list.order = PlayOrder::Shuffle;
    for _ in 0..50 {
        let before = p.pos;
        p.list_mut().step(1, &mut rng);
        assert_ne!(p.pos, before);
        assert!(p.pos < 3);
    }
    // An empty pane stays put.
    let mut empty = pane(0);
    empty.list_mut().step(1, &mut rng);
    assert_eq!(empty.pos, 0);
}

#[test]
fn holding_back_in_shuffle_keeps_a_bounded_history() {
    let mut rng = Rng::of(5);
    let mut p = pane(2);
    p.state_mut().list.order = PlayOrder::Shuffle;
    for _ in 0..5000 {
        p.list_mut().step(-1, &mut rng);
    }
    assert!(p.shuffle_ahead.len() <= 1000, "{} steps kept", p.shuffle_ahead.len());
}

#[test]
fn shuffle_goes_back_through_what_was_shown() {
    let mut rng = Rng::of(11);
    let mut p = pane(20);
    p.state_mut().list.order = PlayOrder::Shuffle;
    let mut seen = vec![p.pos];
    for _ in 0..5 {
        p.list_mut().step(1, &mut rng);
        seen.push(p.pos);
    }
    // Back: the same pictures, latest first.
    for want in seen.iter().rev().skip(1) {
        p.list_mut().step(-1, &mut rng);
        assert_eq!(p.pos, *want);
    }
    // Forward again: where it was, and the next step is decoded ahead.
    assert_eq!(p.list_mut().peek_next(&mut rng), Some(seen[1]));
    for want in &seen[1..] {
        p.list_mut().step(1, &mut rng);
        assert_eq!(p.pos, *want);
    }
    // Past the first shown: another picture at random, and forward from
    // there comes back.
    let mut q = pane(20);
    q.state_mut().list.order = PlayOrder::Shuffle;
    q.list_mut().step(-1, &mut rng);
    assert_ne!(q.pos, 0);
    q.list_mut().step(1, &mut rng);
    assert_eq!(q.pos, 0);
    // Going back, what was shown before is decoded ahead.
    p.state_mut().list.went_back = true;
    assert_eq!(p.list_mut().peek(&mut rng), Some(seen[4]));
    // Shuffle off, or a new list: the history is forgotten.
    q.list_mut().step(1, &mut rng);
    q.jump(3);
    q.list_mut().step(-1, &mut rng);
    assert_ne!(q.pos, 3);
    q.state_mut().list.order = PlayOrder::Loop;
    q.list_mut().step(-1, &mut rng);
    q.state_mut().list.order = PlayOrder::Shuffle;
    assert!(q.shuffle_back.is_empty() && q.shuffle_ahead.is_empty());
}

#[test]
fn play_starts_a_slideshow_then_pauses_it() {
    let mut p = pane(2);
    assert!(!p.playing());
    p.play_pause();
    assert!(p.play.slideshow && p.playing());
    p.play_pause();
    assert!(p.play.slideshow && p.play.paused && !p.playing());
    p.play_pause();
    assert!(p.playing());
}

#[test]
fn slides_advance_only_when_running_and_due() {
    let mut p = pane(2);
    p.state_mut().play.interval = Duration::ZERO;
    assert!(!p.slide_due());
    p.play_pause();
    assert!(p.slide_due());
    p.play_mut().toggle_pause();
    assert!(!p.slide_due());
    p.play_mut().toggle_pause();
    p.state_mut().play.interval = Duration::from_secs(60);
    assert!(!p.slide_due());
}

#[test]
fn slideshow_interval_moves_one_second_within_1_to_60() {
    let mut p = pane(1);
    let mut at = |secs: u64, dir: i32| {
        p.state_mut().play.interval = Duration::from_secs(secs);
        p.play_mut().step_interval(dir);
        p.play.interval.as_secs()
    };
    assert_eq!(at(5, 1), 6);
    assert_eq!(at(5, -1), 4);
    assert_eq!(at(1, -1), 1);
    assert_eq!(at(60, 1), 60);
    assert_eq!(at(0, -1), 1);
}

#[test]
fn speed_steps_along_the_list_and_resets() {
    let mut p = pane(1);
    p.play_mut().step_speed(1);
    assert_eq!(p.play.speed, 1.25);
    for _ in 0..20 {
        p.play_mut().step_speed(1);
    }
    assert_eq!(p.play.speed, 4.0, "stops at the fastest");
    p.play_mut().step_speed(0);
    assert_eq!(p.play.speed, 1.0);
    for _ in 0..20 {
        p.play_mut().step_speed(-1);
    }
    assert_eq!(p.play.speed, 0.25, "stops at the slowest");
    // Without a video, frame steps change nothing.
    p.frame_step(true);
    assert!(!p.play.paused);
}

#[test]
fn volume_stays_between_0_and_the_boost() {
    let mut p = pane(1);
    p.play_mut().set_volume(140.0);
    assert_eq!(p.play.volume, 140.0);
    p.play_mut().set_volume(160.0);
    assert_eq!(p.play.volume, MAX_VOLUME);
    p.play_mut().set_volume(-5.0);
    assert_eq!(p.play.volume, 0.0);
}

#[test]
fn zoom_keeps_the_point_under_the_pointer() {
    let mut p = pane(1);
    p.state_mut().view.px_size = (1000, 500);
    p.state_mut().screen.decoded_long = 1000;
    // Zoom 2x around a point 100 px right of center.
    assert_eq!(p.zoom_by(2.0, (100.0, 0.0)), Some(2000), "needs a sharper decode");
    assert_eq!(p.view.zoom, 2.0);
    assert_eq!(p.view.pan, (-100.0, 0.0));
    // The image point under the pointer is the same before and after.
    let under = |p: &Pane| ((100.0 - p.view.pan.0) / p.view.zoom, (0.0 - p.view.pan.1) / p.view.zoom);
    let before = under(&p);
    assert_eq!(p.zoom_by(1.5, (100.0, 0.0)), Some(3000));
    assert_eq!(under(&p), before);
    // Small steps within the decoded size need no new decode.
    assert_eq!(p.zoom_by(1.1, (0.0, 0.0)), None);
}

#[test]
fn zoom_snaps_to_fit_and_stays_in_range() {
    let mut p = pane(1);
    p.state_mut().screen.decoded_long = u32::MAX / 2;
    p.zoom_by(2.0, (50.0, 50.0));
    p.zoom_by(1.0 / 1.99, (50.0, 50.0));
    assert_eq!((p.view.zoom, p.view.pan), (1.0, (0.0, 0.0)));
    for _ in 0..40 {
        p.zoom_by(0.5, (0.0, 0.0));
    }
    assert_eq!(p.view.zoom, 0.25);
    assert_eq!(p.view.pan, (0.0, 0.0), "no panning below fit");
    assert_eq!(p.zoom_by(0.5, (0.0, 0.0)), None, "already at the minimum");
    for _ in 0..40 {
        p.zoom_by(2.0, (0.0, 0.0));
    }
    assert_eq!(p.view.zoom, 16.0);
    p.view_mut().reset();
    assert_eq!((p.view.zoom, p.view.pan), (1.0, (0.0, 0.0)));
}

#[test]
fn shuffle_decides_the_next_item_early() {
    let mut rng = Rng::of(11);
    let mut p = pane(10);
    assert_eq!(p.list_mut().peek_next(&mut rng), Some(1), "in order without shuffle");
    assert_eq!(p.list_mut().peek(&mut rng), Some(1));
    p.state_mut().list.went_back = true;
    assert_eq!(p.list_mut().peek(&mut rng), Some(p.items.len() - 1), "round to the last one going back");
    p.jump(0);
    assert_eq!(p.list_mut().peek(&mut rng), Some(1), "forward again after a jump");
    p.state_mut().list.order = PlayOrder::Shuffle;
    let next = p.list_mut().peek_next(&mut rng).unwrap();
    assert_eq!(p.list_mut().peek_next(&mut rng), Some(next), "asking again gives the same answer");
    p.list_mut().step(1, &mut rng);
    assert_eq!(p.pos, next);
    assert_eq!(pane(0).list_mut().peek_next(&mut rng), None);
    let mut one = pane(1);
    one.state_mut().list.order = PlayOrder::Shuffle;
    assert_eq!(one.list_mut().peek_next(&mut rng), Some(0));
}

#[test]
fn actual_size_toggles_with_fit() {
    let mut p = pane(1);
    // A 4000x2000 picture in an 800x400 pane on a 2x screen.
    p.state_mut().view.rect = (0.0, 0.0, 800.0, 400.0);
    p.state_mut().view.px_size = (1600, 800);
    p.state_mut().view.full = (4000, 2000);
    p.state_mut().screen.decoded_long = 1600;
    assert_eq!(p.toggle_actual_size(), Some(4000));
    assert_eq!(p.view.zoom, 2.5, "800 logical px wide at 2x is 1600 px; the picture has 4000");
    assert_eq!(p.toggle_actual_size(), None);
    assert_eq!(p.view.zoom, 1.0);
    // Without a known size, 0 only fits.
    p.state_mut().view.full = (0, 0);
    p.toggle_actual_size();
    assert_eq!(p.view.zoom, 1.0);
}

#[test]
fn a_picture_larger_than_the_pane_pans_only_to_its_edges() {
    let mut p = pane(1);
    // A tall 1000x2000 picture in an 800x400 pane, 1x screen.
    p.state_mut().view.rect = (0.0, 0.0, 800.0, 400.0);
    p.state_mut().view.px_size = (800, 400);
    p.state_mut().view.full = (1000, 2000);
    // Fit: whole picture, nothing to drag.
    assert!(!p.can_pan());
    // Fill: 800 wide, 1600 tall: 600 over the pane above and below.
    p.state_mut().view.fit = Fit::Cover;
    assert_eq!(p.view.overflow(), (0.0, 600.0));
    assert!(p.can_pan());
    p.state_mut().view.pan = (50.0, 5000.0);
    p.view_mut().keep_in_view();
    assert_eq!(p.view.pan, (0.0, 600.0), "down to the edge, and not across");
    // Actual size: 1000x2000, over on both sides.
    p.state_mut().view.fit = Fit::Actual;
    assert_eq!(p.view.overflow(), (100.0, 800.0));
    // Stretch fills the pane exactly.
    p.state_mut().view.fit = Fit::Stretch;
    assert!(!p.can_pan());
}

#[test]
fn a_carried_over_view_is_brought_back_over_a_smaller_picture() {
    let mut p = pane(1);
    p.state_mut().view.rect = (0.0, 0.0, 800.0, 600.0);
    p.state_mut().view.px_size = (800, 600);
    p.state_mut().view.fit = Fit::Actual;
    // Zoomed in 2x and dragged 600 px right on a large picture; the
    // next, 100x100, is 200 px wide at 2x and would sit off screen.
    p.state_mut().view.zoom = 2.0;
    p.state_mut().view.pan = (600.0, 0.0);
    p.state_mut().view.full = (100, 100);
    p.view_mut().keep_in_view();
    assert_eq!(p.view.pan, (600.0, 0.0), "a drag zoomed in stays free");
    p.view_mut().clamp_pan();
    assert_eq!(p.view.pan, (100.0, 0.0), "the new picture comes back to the middle");
    // A pan the new picture still covers stays as it was.
    p.state_mut().view.full = (1000, 400);
    p.state_mut().view.pan = (700.0, -300.0);
    p.view_mut().clamp_pan();
    assert_eq!(p.view.pan, (700.0, -300.0));
    p.state_mut().view.pan = (5000.0, 0.0);
    p.view_mut().clamp_pan();
    assert_eq!(p.view.pan, (1000.0, 0.0));
    // At 1x, only as far as the edges.
    p.state_mut().view.zoom = 1.0;
    p.state_mut().view.pan = (5000.0, 5000.0);
    p.view_mut().clamp_pan();
    assert_eq!(p.view.pan, (100.0, 0.0));
}

#[test]
fn split_layouts() {
    assert_eq!(layout(1, true), (1, 1));
    assert_eq!(layout(2, false), (1, 2));
    assert_eq!(layout(2, true), (2, 1));
    assert_eq!(layout(4, false), (2, 2));
}

#[test]
fn media_is_fitted_and_centered() {
    // 2:1 media in a square: full width, centered vertically.
    assert_eq!(fit_rect(200.0, 100.0, 100.0, 100.0), (0.0, 25.0, 100.0, 50.0));
    assert_eq!(fit_rect(100.0, 200.0, 100.0, 100.0), (25.0, 0.0, 50.0, 100.0), "a tall one, across");
    // 200x100 in a 100x100 pane, 2 screen pixels per layout pixel.
    let b = |f| base_rect(f, 200.0, 100.0, 100.0, 100.0, (200, 100), 2.0);
    assert_eq!(b(Fit::Contain), (0.0, 25.0, 100.0, 50.0), "whole picture");
    assert_eq!(b(Fit::Cover), (-50.0, 0.0, 200.0, 100.0), "pane filled, sides cut");
    assert_eq!(b(Fit::Stretch), (0.0, 0.0, 100.0, 100.0), "pane filled, proportions ignored");
    assert_eq!(b(Fit::Actual), (0.0, 25.0, 100.0, 50.0), "200 picture pixels on 200 screen pixels");
    assert_eq!(Fit::from_key("cover"), Some(Fit::Cover));
    assert_eq!(Fit::from_key("nope"), None);
    // Zoom 2 around the center, then pan.
    let fit = fit_rect(200.0, 100.0, 100.0, 100.0);
    assert_eq!(zoomed(fit, 100.0, 100.0, 2.0, (10.0, 0.0)), (-40.0, 0.0, 200.0, 100.0));
}

#[test]
fn full_size_is_capped_at_a_gigabyte() {
    assert_eq!(full_res_long((12000, 8000)), 12000);
    // 40000x20000 is 800 megapixels: decoded at 250.
    let long = full_res_long((40000, 20000));
    assert!((22360..=22361).contains(&long), "{long}");
}

#[test]
fn the_visible_part_is_cut_at_screen_or_source_size() {
    // A 12000x8000 picture fitted into 1200x800 and zoomed 4x about the
    // center: the middle quarter shows, 3000x2000 source pixels on
    // 1200x800 logical (2400x1600 device) pixels.
    let place = zoomed(fit_rect(12000.0, 8000.0, 1200.0, 800.0), 1200.0, 800.0, 4.0, (0.0, 0.0));
    let (n, size) = visible_part((12000, 8000), place, 1200.0, 800.0, 2.0, false).unwrap();
    assert_eq!(n, [0.375, 0.375, 0.625, 0.625]);
    assert_eq!(size, (2400, 1600), "no more than the screen's pixels");
    // At 40x the source pixels are fewer than the screen's: cut at those.
    let place = zoomed(fit_rect(12000.0, 8000.0, 1200.0, 800.0), 1200.0, 800.0, 40.0, (0.0, 0.0));
    let (_, size) = visible_part((12000, 8000), place, 1200.0, 800.0, 2.0, false).unwrap();
    assert_eq!(size, (300, 200));
    // Panned to the left edge, and off screen entirely.
    let place = zoomed(fit_rect(12000.0, 8000.0, 1200.0, 800.0), 1200.0, 800.0, 4.0, (1800.0, 0.0));
    let (n, _) = visible_part((12000, 8000), place, 1200.0, 800.0, 1.0, false).unwrap();
    assert_eq!(n[0], 0.0);
    assert!(visible_part((12000, 8000), (5000.0, 0.0, 100.0, 100.0), 1200.0, 800.0, 1.0, false).is_none());
    // Enlarged: cut at screen size, past the picture's own pixels.
    let place = (0.0, 0.0, 1200.0, 800.0);
    assert_eq!(visible_part((120, 80), place, 1200.0, 800.0, 2.0, false).unwrap().1, (120, 80));
    assert_eq!(visible_part((120, 80), place, 1200.0, 800.0, 2.0, true).unwrap().1, (2400, 1600));
}

/// A never passes B in any run of drags, either mark anywhere (past the
/// other, before the start, past the end), on videos long and shorter than
/// `AB_MIN`.
#[test]
fn the_ab_marks_never_cross() {
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for dur in [0.2, 0.5, 0.75, 1.0, 37.3, 7200.0] {
        for _ in 0..2_000 {
            let mut ab = (0.0, dur);
            for _ in 0..50 {
                let b = next() < 0.5;
                // Up to half a video before the start and past the end.
                let t = (next() * 2.0 - 0.5) * dur;
                ab = drag_ab(ab, b, t, dur).unwrap();
                let (a, bb) = ab;
                assert!(a >= 0.0 && bb <= dur && a <= bb, "dur {dur}: {ab:?}");
                if dur >= AB_MIN {
                    assert!(bb - a >= AB_MIN - 1e-9, "dur {dur}: {ab:?} closer than AB_MIN");
                }
            }
        }
    }
}

#[test]
fn the_ab_marks_stay_inside_the_video_and_apart() {
    let ab = (0.0, 60.0);
    assert_eq!(drag_ab(ab, false, 12.0, 60.0), Some((12.0, 60.0)));
    assert_eq!(drag_ab(ab, true, 20.0, 60.0), Some((0.0, 20.0)));
    assert_eq!(drag_ab(ab, false, -3.0, 60.0), Some((0.0, 60.0)), "not before the start");
    assert_eq!(drag_ab(ab, true, 99.0, 60.0), Some((0.0, 60.0)), "not past the end");
    assert_eq!(drag_ab((10.0, 20.0), false, 25.0, 60.0), Some((19.5, 20.0)), "A stops short of B");
    assert_eq!(drag_ab((10.0, 20.0), true, 5.0, 60.0), Some((10.0, 10.5)), "B stops short of A");
    assert_eq!(drag_ab((10.0, 20.0), true, 15.0, 0.0), None, "length not known yet");
}

/// A pane 800x400 on a 1x screen with a `frame` sized picture decoded
/// from a file of `full`.
fn showing(frame: (u32, u32), full: (u32, u32)) -> Pane {
    let mut p = pane(1);
    p.state_mut().view.rect = (0.0, 0.0, 800.0, 400.0);
    p.state_mut().view.px_size = (800, 400);
    p.state_mut().view.full = full;
    p.state_mut().screen.shown = Some(nr(0));
    p.state_mut().screen.decoded_long = frame.0.max(frame.1);
    let pixels = vec![0; (frame.0 * frame.1 * 4) as usize];
    p.state_mut().screen.frame =
        crate::render_images::to_render_image(rosier_media::pixels::Bgra { width: frame.0, height: frame.1, pixels });
    p
}

/// `p` after `change`.
fn with(mut p: Pane, change: impl FnOnce(&mut State)) -> Pane {
    change(p.state_mut());
    p
}

/// `showing` with two frames, as an animation has.
fn animated(frame: (u32, u32), full: (u32, u32)) -> Pane {
    let one = || image::Frame::new(image::RgbaImage::new(frame.0, frame.1));
    with(showing(frame, full), |s| s.screen.frame = Some(Drawable::new(gpui::RenderImage::new(vec![one(), one()]))))
}

#[test]
fn cut_outs_are_drawn_only_when_the_file_has_more_to_show() {
    let zoomed_in = |frame, full, zoom| with(showing(frame, full), |s| s.view.zoom = zoom);
    assert!(!zoomed_in((800, 400), (4000, 2000), 1.0).wants_detail(), "decoded as large as it is drawn");
    assert!(zoomed_in((800, 400), (4000, 2000), 1.5).wants_detail());
    assert!(!zoomed_in((800, 400), (800, 400), 1.5).wants_detail(), "the file has no more");
    // On a 2x screen it is drawn at twice the pixels.
    let mut dense = showing((800, 400), (4000, 2000));
    dense.state_mut().view.px_size = (1600, 800);
    assert!(dense.wants_detail());
    // Nothing loaded, or something a cut-out would cover.
    let mut p = zoomed_in((800, 400), (4000, 2000), 4.0);
    p.state_mut().screen.shown = None;
    assert!(!p.wants_detail(), "the next picture is still being read");
    let mut p = zoomed_in((800, 400), (4000, 2000), 4.0);
    p.state_mut().around.mode = Some(rosier_media::sphere::MODES[0]);
    assert!(!p.wants_detail(), "a panorama");
    assert!(!with(animated((800, 400), (4000, 2000)), |s| s.view.zoom = 4.0).wants_detail(), "an animation");
}

#[test]
fn small_pictures_are_enlarged_crisply_only_when_zoomed_in() {
    let at = |full: (u32, u32), zoom| with(showing(full, full), |s| s.view.zoom = zoom).enlarged();
    assert!(!at((100, 50), 1.0), "fitted, it stays smooth however small");
    assert!(at((100, 50), 1.5));
    assert!(!at((800, 400), 1.9));
    assert!(at((800, 400), 2.0), "two screen pixels for one of the picture's");
    assert!(!at((200, 400), 1.9) && at((200, 400), 2.0), "a tall one goes by its height");
    assert!(!with(animated((100, 50), (100, 50)), |s| s.view.zoom = 4.0).enlarged(), "an animation");
    assert!(!at((0, 0), 4.0) && !with(Pane::empty(), |s| s.view.zoom = 4.0).enlarged());
}

#[test]
fn zoom_asks_for_the_size_the_picture_is_drawn_at() {
    // Fitted, a tall picture is 200x400 in the pane; twice that on a 2x
    // screen.
    let mut p = showing((200, 400), (1000, 2000));
    p.state_mut().view.px_size = (1600, 800);
    assert_eq!(p.zoom_by(2.0, (0.0, 0.0)), Some(1600));
    // Before the picture's size or the pane's is known, by the pane.
    let mut p = showing((800, 400), (0, 0));
    assert_eq!(p.zoom_by(2.0, (0.0, 0.0)), Some(1600));
    let mut p = showing((400, 200), (4000, 2000));
    p.state_mut().view.rect = (0.0, 0.0, 0.0, 0.0);
    assert_eq!(p.zoom_by(2.0, (0.0, 0.0)), Some(1600));
    // At the limit nothing changes, so nothing is asked for.
    let mut p = showing((800, 400), (4000, 2000));
    p.state_mut().view.zoom = 16.0;
    assert_eq!(p.zoom_by(2.0, (0.0, 0.0)), None);
}

#[test]
fn zoom_keeps_the_point_under_the_pointer_in_both_directions() {
    let mut p = showing((800, 400), (4000, 2000));
    let at = (120.0, -60.0);
    let under = |p: &Pane| ((at.0 - p.view.pan.0) / p.view.zoom, (at.1 - p.view.pan.1) / p.view.zoom);
    p.zoom_by(2.0, at);
    assert_eq!((p.view.zoom, p.view.pan), (2.0, (-120.0, 60.0)));
    p.state_mut().view.pan = (40.0, 16.0);
    let before = under(&p);
    p.zoom_by(2.0, at);
    assert_eq!((p.view.zoom, under(&p)), (4.0, before));
    p.zoom_by(0.5, at);
    assert_eq!((p.view.zoom, p.view.pan), (2.0, (40.0, 16.0)), "and back");
}

#[test]
fn what_reaches_past_the_pane_grows_with_the_zoom() {
    let mut p = showing((800, 400), (4000, 2000));
    assert_eq!(p.view.overflow(), (0.0, 0.0));
    p.state_mut().view.zoom = 3.0;
    assert_eq!(p.view.overflow(), (800.0, 400.0));
    // Fill, over on one side only: it can be dragged that way.
    let fill = |full| with(showing((800, 400), full), |s| s.view.fit = Fit::Cover);
    assert_eq!(fill((4000, 1000)).view.overflow(), (400.0, 0.0));
    assert!(fill((4000, 1000)).can_pan() && fill((1000, 1000)).can_pan());
    assert!(!fill((4000, 2000)).can_pan());
}

#[test]
fn actual_size_is_fitted_until_the_size_is_known() {
    let actual = |full, scale| base_rect(Fit::Actual, 200.0, 100.0, 100.0, 100.0, full, scale);
    let fitted = fit_rect(200.0, 100.0, 100.0, 100.0);
    assert_eq!(actual((0, 0), 1.0), fitted);
    assert_eq!(actual((200, 100), 0.0), fitted);
    assert_eq!(actual((200, 100), 1.0), (-50.0, 0.0, 200.0, 100.0));
    // A tall picture zoomed and moved down.
    assert_eq!(zoomed((25.0, 0.0, 50.0, 100.0), 100.0, 100.0, 2.0, (0.0, 30.0)), (0.0, -20.0, 100.0, 200.0));
}

#[test]
fn a_picture_without_a_size_has_no_visible_part() {
    let part = |full, dw, dh| visible_part(full, (0.0, 0.0, dw, dh), 100.0, 100.0, 1.0, false);
    assert!(part((10, 10), 50.0, 50.0).is_some());
    assert!(part((0, 10), 50.0, 50.0).is_none() && part((10, 0), 50.0, 50.0).is_none());
    assert!(part((10, 10), 0.0, 50.0).is_none() && part((10, 10), 50.0, 0.0).is_none());
}

#[test]
fn shuffle_remembers_the_last_thousand() {
    let mut rng = Rng::of(3);
    let mut p = pane(50);
    p.state_mut().list.order = PlayOrder::Shuffle;
    let mut seen = Vec::new();
    for _ in 0..1200 {
        seen.push(p.pos);
        p.list_mut().step(1, &mut rng);
    }
    assert_eq!(p.shuffle_back, seen[200..]);
}

#[test]
fn shuffle_going_back_passes_over_what_is_gone_or_on_screen() {
    let mut rng = Rng::of(3);
    let mut p = pane(5);
    p.state_mut().list.order = PlayOrder::Shuffle;
    p.state_mut().list.queue.pos = 2;
    p.state_mut().list.queue.shuffle_back = vec![4, 5, 9, 2];
    p.list_mut().step(-1, &mut rng);
    assert_eq!(p.pos, 4);
    // With nothing to go back to, any other item, and never the same.
    for _ in 0..200 {
        let before = p.pos;
        p.state_mut().list.queue.shuffle_back.clear();
        p.list_mut().step(-1, &mut rng);
        assert!(p.pos < 5 && p.pos != before);
    }
}

#[test]
fn the_next_step_is_picked_anew_after_a_reset() {
    let mut p = pane(5);
    p.state_mut().list.order = PlayOrder::Shuffle;
    p.state_mut().list.queue.upcoming = Some(3);
    assert_eq!(p.list_mut().peek_next(&mut Rng::of(1)), Some(3));
    p.state_mut().list.queue.forget_shuffle();
    assert_eq!(p.upcoming, None);
}

#[test]
fn decoded_pictures_are_taken_once_and_only_when_sharp_enough() {
    let mut p = pane(6);
    p.ahead_mut().keep(Ready { long: 100, ..ready(nr(1)) });
    assert!(p.ahead_mut().take_ready(nr(1), 101).is_none() && p.ahead_mut().take_ready(nr(2), 1).is_none());
    assert!(p.ahead_mut().take_ready(nr(1), 100).is_some());
    assert!(p.ahead_mut().take_ready(nr(1), 100).is_none(), "taken already");
    // Three pictures are kept and two book views; the oldest goes.
    for entry in 0..READY_MAX {
        assert!(let_go(|| p.ahead_mut().keep(ready(nr(entry)))).is_empty());
    }
    assert_eq!(let_go(|| p.ahead_mut().keep(ready(nr(5)))).len(), 1);
    assert!(!p.ahead.is_ready(nr(0)) && p.ahead.is_ready(nr(1)) && p.ahead.is_ready(nr(5)));
    let key = |k: usize| (vec![PathBuf::from(k.to_string())], false, 1, false);
    let mut keep = |k: usize| let_go(|| p.ahead_mut().keep_book(key(k), ready(nr(k)))).len();
    assert_eq!([keep(0), keep(1)], [0, 0]);
    assert_eq!(keep(1), 1, "a newer copy replaces the older");
    assert_eq!(keep(2), 1);
    assert!(p.ahead_mut().take_book_ready(&key(0)).is_none() && p.ahead_mut().take_book_ready(&key(1)).is_some());
}

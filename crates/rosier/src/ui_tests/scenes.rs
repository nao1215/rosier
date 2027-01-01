//! Scenes of videos played one after another.

use super::*;
use crate::entries::nr;
use crate::library::Scope;

/// A library with a video in each of two folders, one with a loop in it and the other
/// with two. Its scenes are on in the settings. None without libmpv.
fn with_scenes(cx: &mut TestAppContext) -> Option<(Harness, Vec<PathBuf>)> {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return None;
    }
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let clip = rosier_media::test_dir::from_root("tests/fixtures/tracks.mkv");
    let videos: Vec<PathBuf> = ["trip/a_one.mkv", "walk/a_two.mkv"].map(|name| root.join(name)).into();
    for video in &videos {
        std::fs::create_dir_all(video.parent().unwrap()).unwrap();
        std::fs::copy(&clip, video).unwrap();
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let known = |r: &Rosier| videos.iter().map(|v| r.base.lib.find(v)).collect::<Option<Vec<_>>>();
    let at = h.wait_for(|r| known(r).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        let _ = r.base.lib.set_loop(at[0], Some((0.2, 1.7)));
        let _ = r.base.lib.set_loop(at[1], Some((0.5, 2.0)));
        r.base.settings.scenes = crate::prefs::ScenesOf::Both;
        r.browser.count_narrowed(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            r.base.record.revisions(),
            &mut r.base.tagging,
        );
        cx.notify();
    });
    Some((h, videos))
}

/// The scene that plays in the first pane and the name of its video.
fn playing(r: &Rosier) -> Option<(usize, String)> {
    let p = &r.viewer.panes[0];
    let name = p.current().and_then(|i| r.base.lib.path(i))?.file_name()?.to_string_lossy().into_owned();
    p.on_screen().then_some((p.play.reel.as_ref()?.reel.at(), name))
}

/// Waits for `f` while the time of the videos is read, which the clock of a test does not do.
fn ticked<T>(h: &mut Harness, f: impl Fn(&Rosier) -> Option<T>) -> Option<T> {
    (0..500).find_map(|_| {
        h.update(|r, cx| r.tick(cx));
        h.settle();
        std::thread::sleep(Duration::from_millis(10));
        h.read(&f)
    })
}

/// The sidebar has them only when the settings say so, for the whole library and for each
/// folder that has some.
#[gpui::test]
fn scenes_are_listed_once_the_settings_say_so(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    let row = |r: &Rosier| r.side_lists().into_iter().find(|l| l.0 == Scope::Scenes).map(|l| l.4);
    assert_eq!(h.read(row), Some(2));
    let folders = |r: &Rosier| r.browser.scenes.lists().iter().map(|l| l.folder.clone()).collect::<Vec<_>>();
    let dirs: Vec<_> = videos.iter().map(|v| v.parent().map(Path::to_path_buf)).collect();
    assert_eq!(h.read(folders), [None, dirs[0].clone(), dirs[1].clone()]);
    // Turned off in private mode, the list noted before is not where the next start opens.
    h.update(|r, _| {
        let mut s = r.session();
        (s.scope, s.settings.scenes) = (Scope::Scenes, crate::prefs::ScenesOf::None);
        r.apply_view(&s);
        assert_eq!(r.browser.listing().scope, Scope::All);
        r.base.settings.scenes = crate::prefs::ScenesOf::Both;
        r.browser.count_narrowed(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            r.base.record.revisions(),
            &mut r.base.tagging,
        );
    });
    // The loops alone, or what was watched often alone.
    use crate::prefs::ScenesOf;
    for (of, n) in [(ScenesOf::Loops, 2), (ScenesOf::Watched, 0), (ScenesOf::Both, 2)] {
        h.update(|r, _| {
            r.base.settings.scenes = of;
            r.browser.count_narrowed(
                &r.base.lib,
                &r.base.settings,
                r.base.record.private(),
                r.base.record.revisions(),
                &mut r.base.tagging,
            );
        });
        assert_eq!(h.read(|r| r.browser.scenes.scene_count()), n, "{of:?}");
    }
    h.update(|r, cx| {
        r.set_scope(Scope::Scenes, cx);
        r.browser.filter_kind(crate::library::KindFilter::Photos);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    assert_eq!(h.read(|r| r.browser.scenes.scene_count()), 0, "pictures have none");
    h.update(|r, _| {
        r.browser.filter_kind(crate::library::KindFilter::All);
        r.base.settings.scenes = crate::prefs::ScenesOf::None;
        r.browser.list(Scope::All, r.base.settings.features());
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    assert_eq!(h.read(row), None);
}

/// They play on by themselves and go round, across videos, and leave no trace in what was
/// watched.
#[gpui::test]
fn scenes_play_one_after_another(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    h.update(|r, cx| r.set_scope(Scope::Scenes, cx));
    h.keys("right enter");
    let mut seen: Vec<(usize, String)> = Vec::new();
    for _ in 0..3 {
        let last = seen.last().cloned();
        let next = h.wait_for(|r| playing(r).filter(|now| Some(now) != last.as_ref()));
        seen.push(next.expect("the next scene comes by itself"));
    }
    // A slow machine may first look when the second one plays.
    let names = ["a_one.mkv", "a_two.mkv"];
    let first = seen[0].0;
    let turns = [first, 1 - first, first].map(|k| (k, names[k].to_string()));
    assert_eq!(seen, turns);
    h.read(|r| {
        let (pos, long) = r.viewer.panes[0].play.bar_time();
        assert!((long - 3.0).abs() < 1e-6 && (0.0..=3.0).contains(&pos), "{pos} of {long}");
        assert!(r.viewer.panes[0].pages(&r.base.lib).counter().ends_with(" / 2"));
        for video in &videos {
            let id = r.base.lib.entries()[r.base.lib.find(video).unwrap()].id;
            assert!(!r.base.lib.heat().contains_key(&id), "a scene does not count as watched");
            assert!(r.base.lib.watch().get(&id).is_none_or(|w| w.position == 0.0 && !w.finished));
        }
    });
}

/// The seek bar goes over all of them. Held it opens none it passes, and let go the one
/// there. PgDn and PgUp step.
#[gpui::test]
fn the_seek_bar_and_the_keys_go_to_another_scene(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.open_scenes(0, cx);
        r.viewer.panes[0].play_pause();
    });
    h.wait_for(|r| playing(r).map(|_| ())).unwrap();
    h.update(|r, cx| {
        r.viewer.controls.set_slider(Some(crate::viewer::Slider::Seek(0)));
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .seek(0.75);
        r.viewer.settle_scenes(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
        assert_eq!(r.viewer.panes[0].play.reel.as_ref().unwrap().reel.at(), 0, "still held");
        assert!((r.viewer.panes[0].play.bar_time().0 - 2.25).abs() < 1e-6);
        r.viewer.controls.let_go_of_slider();
        r.viewer.settle_scenes(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
        assert_eq!(r.viewer.panes[0].play.reel.as_ref().unwrap().reel.at(), 1);
    });
    h.wait_for(|r| playing(r).filter(|now| now.0 == 1)).unwrap();
    let there =
        ticked(&mut h, |r| r.viewer.panes[0].play.reel.as_ref()?.from.is_none().then(|| r.viewer.panes[0].play.time.0));
    assert!((there.unwrap() - 1.25).abs() < 0.26, "{there:?}");
    h.keys("pagedown");
    assert_eq!(h.wait_for(|r| playing(r).filter(|now| now.0 == 0)).map(|now| now.0), Some(0));
    h.keys("pageup");
    assert_eq!(h.wait_for(|r| playing(r).filter(|now| now.0 == 1)).map(|now| now.0), Some(1));
}

/// Enter goes on with the video itself, from there and with the rest of its folder.
#[gpui::test]
fn enter_leaves_the_scenes_for_the_video(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.open_scenes(2, cx);
        assert_eq!(r.viewer.panes[0].play.reel.as_ref().unwrap().reel.len(), 1, "those of one folder");
        r.viewer.panes[0].play_pause();
    });
    h.wait_for(|r| playing(r).map(|_| ())).unwrap();
    h.keys("enter");
    ticked(&mut h, |r| (r.viewer.panes[0].on_screen() && r.viewer.panes[0].play.time.0 > 0.0).then_some(())).unwrap();
    h.read(|r| {
        let p = &r.viewer.panes[0];
        assert!(p.play.reel.is_none() && p.play.time.0 >= 0.4, "{}", p.play.time.0);
        assert_eq!(p.current().and_then(|i| r.base.lib.path(i)), Some(videos[1].as_path()));
        assert_eq!(p.play.ab_off, Some((0.5, 2.0)), "its loop is there");
    });
}

/// The scenes of a video that went from the library go with it.
#[gpui::test]
fn a_video_that_went_leaves_no_scene(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.open_scenes(0, cx);
        r.viewer.panes[0].play_pause();
    });
    h.wait_for(|r| playing(r).map(|_| ())).unwrap();
    std::fs::remove_file(&videos[0]).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    h.wait_for(|r| (r.base.lib.find(&videos[0]).is_none() && !r.base.ingest.is_reading()).then_some(())).unwrap();
    let left = h.wait_for(|r| playing(r).filter(|now| now.1 == "a_two.mkv"));
    assert!(left.is_some(), "{:?}", h.read(playing));
    h.keys("pagedown");
    h.wait_for(playing).unwrap();
    assert_eq!(
        h.read(|r| (r.browser.scenes.scene_count(), r.viewer.panes[0].play.reel.as_ref().map(|p| p.reel.len()))),
        (1, Some(1))
    );
}

/// Repeating one video does not hold the scenes on the one that plays.
#[gpui::test]
fn scenes_go_on_while_one_video_repeats(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.open_scenes(0, cx);
        while r.viewer.panes[0].order != crate::prefs::PlayOrder::RepeatOne {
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
    });
    assert!(h.wait_for(|r| playing(r).filter(|now| now.0 == 1)).is_some(), "{:?}", h.read(playing));
}

/// A scene past the end of its video, as after an edit of the file, is left out. With no
/// other the pane says it can't open the file, and does not try again and again.
#[gpui::test]
fn a_scene_past_the_end_of_its_video_is_left_out(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        for video in &videos {
            let i = r.base.lib.find(video).unwrap();
            let _ = r.base.lib.set_loop(i, Some((90.0, 95.0)));
            let id = r.base.lib.entries()[i].id;
            r.base.lib.watch_mut().remove(&id);
        }
        r.browser.count_narrowed(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            r.base.record.revisions(),
            &mut r.base.tagging,
        );
        r.open_scenes(0, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].notes.error.as_ref().map(|_| ())).is_some());
    let loads = probe::counted(Count::Loads);
    std::thread::sleep(Duration::from_millis(300));
    h.settle();
    assert!(probe::counted(Count::Loads) <= loads && h.read(|r| r.viewer.panes[0].play.reel.is_none()));
    // Once their lengths are known they are not listed either.
    h.update(|r, _| {
        for video in &videos {
            let id = r.base.lib.entries()[r.base.lib.find(video).unwrap()].id;
            r.base.lib.set_duration(id, 30.0);
        }
        r.browser.count_narrowed(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            r.base.record.revisions(),
            &mut r.base.tagging,
        );
        assert_eq!(r.browser.scenes.scene_count(), 0);
    });
}

/// Set aside as there are fewer panes, a pane goes on in its scene when it is back.
#[gpui::test]
fn a_pane_set_aside_comes_back_to_its_scene(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.open_scenes(0, cx);
        r.viewer.panes[1].play_pause();
    });
    h.wait_for(|r| r.viewer.panes[1].on_screen().then_some(())).unwrap();
    h.update(|r, cx| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                1,
            )
            .seek(0.9);
        r.viewer.settle_scenes(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    ticked(&mut h, |r| r.viewer.panes[1].play.reel.as_ref()?.from.is_none().then_some(())).unwrap();
    let before = h.read(|r| r.viewer.panes[1].play.bar_time().0);
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        r.set_split(2, cx);
    });
    h.wait_for(|r| r.viewer.panes[1].on_screen().then_some(())).unwrap();
    let after = h.read(|r| r.viewer.panes[1].play.bar_time().0);
    assert!((before - after).abs() < 0.3, "{before} before, {after} after");
}

/// The first pane plays all the scenes, paused in the first.
fn paused_in_the_first(h: &mut Harness) {
    h.update(|r, cx| {
        r.open_scenes(0, cx);
        r.viewer.panes[0].play_pause();
    });
    h.wait_for(|r| playing(r).map(|_| ())).unwrap();
    ticked(h, |r| r.viewer.panes[0].play.reel.as_ref()?.from.is_none().then_some(())).unwrap();
}

fn reel(r: &Rosier) -> Option<(usize, usize)> {
    r.viewer.panes[0].play.reel.as_ref().map(|p| (p.reel.at(), p.reel.len()))
}

/// A video hidden in the library while its scene is still to come is left out, and so is
/// one another file was written over, whose loop was of the file before.
#[gpui::test]
fn scenes_to_come_go_when_their_video_does(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    paused_in_the_first(&mut h);
    h.update(|r, cx| {
        let i = r.base.lib.find(&videos[1]).unwrap();
        r.marker().toggle_tile_hidden(i, cx);
        r.tick(cx);
    });
    assert_eq!(h.read(reel), Some((0, 1)));
    h.update(|r, cx| {
        let i = r.base.lib.find(&videos[1]).unwrap();
        r.marker().toggle_tile_hidden(i, cx);
    });
    paused_in_the_first(&mut h);
    assert_eq!(h.read(reel), Some((0, 2)));
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), &videos[1]).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(ticked(&mut h, |r| (reel(r) == Some((0, 1))).then_some(())).is_some(), "{:?}", h.read(reel));
}

/// Private mode has no scenes, and they are back after it.
#[gpui::test]
fn private_mode_has_no_scenes(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.set_scope(Scope::Scenes, cx);
        r.toggle_private(cx);
    });
    assert_eq!(h.read(|r| r.browser.scenes.lists().len()), 0);
    h.update(|r, cx| r.toggle_private(cx));
    assert_eq!(h.read(|r| r.browser.scenes.lists().len()), 3);
}

/// Ctrl+Z after Delete goes on with the scenes where they were.
#[gpui::test]
fn undoing_a_hide_brings_the_scenes_back(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    for list in [0, 1] {
        h.update(|r, cx| {
            r.set_split(2, cx);
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
            r.open_scenes(list, cx);
            r.viewer.panes[0].play_pause();
            // So that the player stays up without it.
            r.play_in_pane(1, nr(0), cx);
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        });
        h.wait_for(|r| playing(r).map(|_| ())).unwrap();
        let before = h.read(reel);
        h.keys("delete");
        assert_ne!(h.read(reel), before);
        h.keys("ctrl-z");
        assert_eq!(h.wait_for(|r| playing(r).map(|now| now.1)).as_deref(), Some("a_one.mkv"));
        assert_eq!(h.read(reel), before, "list {list}");
    }
}

/// A scene that ends while the seek bar is held in another goes to that one, and the very
/// end of the bar is the end of the last.
#[gpui::test]
fn the_seek_bar_goes_before_the_next_scene(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    paused_in_the_first(&mut h);
    h.update(|r, cx| {
        r.viewer.controls.set_slider(Some(crate::viewer::Slider::Seek(0)));
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .seek(0.9);
        let playing = r.viewer.panes[0].generation;
        r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            playing,
            rosier_media::video::Msg::Ended,
            cx,
        );
    });
    let place = |r: &Rosier| r.viewer.panes[0].play.bar_time().0;
    assert!((h.read(place) - 2.7).abs() < 0.01, "{}", h.read(place));
    h.update(|r, cx| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .seek(0.0);
        r.viewer.settle_scenes(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .seek(1.0);
        r.viewer.settle_scenes(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    assert_eq!(h.read(reel), Some((1, 2)));
    assert!(h.read(place) > 2.8, "{}", h.read(place));
}

/// End pressed over a picture, in sync, goes to the last scene, of a video with two of them
/// too.
#[gpui::test]
fn end_goes_to_the_last_scene(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    h.update(|r, _| {
        let i = r.base.lib.find(&videos[1]).unwrap();
        let id = r.base.lib.entries()[i].id;
        r.base.lib.set_duration(id, 30.0);
        let mut watched = vec![0.3; 100];
        watched[60..70].fill(3.0);
        r.base.lib.heat_mut().insert(id, watched);
        r.browser.count_narrowed(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            r.base.record.revisions(),
            &mut r.base.tagging,
        );
    });
    paused_in_the_first(&mut h);
    let recent = h.read(|r| format!("{:?}", r.base.lib.recent_kept()));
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
            .end_by_hand(true, cx);
    });
    assert_eq!(h.read(reel), Some((2, 3)));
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
            .end_by_hand(false, cx);
    });
    assert_eq!(h.read(reel), Some((0, 3)));
    assert_eq!(h.read(|r| format!("{:?}", r.base.lib.recent_kept())), recent, "no folder was opened");
}

/// A track picked in a scene is there in the next one of that video.
#[gpui::test]
fn a_track_picked_stays_with_its_video(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.open_scenes(1, cx);
        r.viewer.panes[0].play_pause();
    });
    let audio = |r: &Rosier| {
        let of = |t: &&rosier_media::mpv::Track| t.kind == rosier_media::mpv::TrackKind::Audio;
        r.viewer.panes[0].play.tracks.iter().filter(of).map(|t| (t.id, t.selected)).collect::<Vec<_>>()
    };
    let first = ticked(&mut h, |r| Some(audio(r)).filter(|a| a.iter().any(|t| t.1))).unwrap();
    let other = first.iter().find(|t| !t.1).unwrap().0;
    h.update(|r, cx| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .set_track(rosier_media::mpv::TrackKind::Audio, Some(other), cx);
    });
    h.keys("pagedown");
    let then = ticked(&mut h, |r| Some(audio(r)).filter(|a| a.iter().any(|t| t.1))).unwrap();
    assert!(then.contains(&(other, true)), "{then:?}");
}

/// A loop set in the player is a scene at once.
#[gpui::test]
fn a_loop_just_set_is_listed(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        let at = videos.iter().map(|v| r.base.lib.find(v).unwrap()).collect::<Vec<_>>();
        for &i in &at {
            let _ = r.base.lib.set_loop(i, None);
        }
        r.browser.count_narrowed(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            r.base.record.revisions(),
            &mut r.base.tagging,
        );
        r.play_in_pane(0, at[0], cx);
        r.viewer.panes[0].play_pause();
    });
    assert_eq!(h.read(|r| r.browser.scenes.scene_count()), 0);
    ticked(&mut h, |r| (r.viewer.panes[0].play.time.1 > 0.0).then_some(())).unwrap();
    h.update(|r, cx| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .toggle_ab(cx);
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .drag_ab(true, 0.5, cx);
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .ab_dropped(cx);
        r.screens().browse(None, cx);
    });
    assert_eq!(h.read(|r| r.browser.scenes.scene_count()), 1);
}

/// Played in order, they stop at the end of the last one, as a list of videos does. Played
/// on from there they begin with the first.
#[gpui::test]
fn in_order_the_last_scene_stays(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.open_scenes(0, cx);
        r.viewer.panes[0].state_mut().list.order = crate::prefs::PlayOrder::InOrder;
    });
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].play.paused && reel(r) == Some((1, 2))).then_some(())).is_some(),
        "{:?}",
        h.read(reel)
    );
    assert!(h.read(|r| r.viewer.panes[0].play.bar_time().0) > 2.8);
    h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).unwrap();
    h.update(|r, _| r.viewer.panes[0].play_pause());
    assert!(h.wait_for(|r| playing(r).filter(|now| now.0 == 0)).is_some(), "{:?}", h.read(reel));
    assert!(!h.read(|r| r.viewer.panes[0].play.paused));
}

/// The seek bar left in a scene still means that scene when one before it goes, and so does
/// the list the keys are on.
#[gpui::test]
fn places_follow_their_scene_when_another_goes(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    // A third one, before the others.
    let first = videos[0].parent().unwrap().parent().unwrap().join("a/a_zero.mkv");
    std::fs::create_dir_all(first.parent().unwrap()).unwrap();
    std::fs::copy(&videos[0], &first).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&first).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        let _ = r.base.lib.set_loop(i, Some((1.0, 2.0)));
        r.browser.count_narrowed(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            r.base.record.revisions(),
            &mut r.base.tagging,
        );
        r.browser.scenes.put_at(Some(3));
        r.open_scenes(0, cx);
        r.viewer.panes[0].play_pause();
    });
    h.wait_for(|r| playing(r).map(|_| ())).unwrap();
    h.keys("pagedown");
    h.wait_for(|r| playing(r).filter(|now| now.0 == 1)).unwrap();
    h.update(|r, cx| {
        r.browser.scenes.put_at(Some(3));
        r.viewer.controls.set_slider(Some(crate::viewer::Slider::Seek(0)));
        // The middle of the last one, of 1, 1.5 and 1.5 seconds.
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .seek(3.25 / 4.0);
        let i = r.base.lib.find(&first).unwrap();
        r.marker().toggle_tile_hidden(i, cx);
        r.tick(cx);
        assert_eq!(reel(r), Some((0, 2)));
        assert!((r.viewer.panes[0].play.bar_time().0 - 2.25).abs() < 1e-6, "{}", r.viewer.panes[0].play.bar_time().0);
    });
    let on = |r: &Rosier| r.browser.scenes.at().and_then(|k| r.browser.scenes.lists()[k].folder.clone());
    h.update(|r, _| {
        r.browser.count_narrowed(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            r.base.record.revisions(),
            &mut r.base.tagging,
        );
    });
    assert_eq!(h.read(on).as_deref(), videos[1].parent());
}

/// Taken back to how rosier comes, the settings take the scenes from the sidebar.
#[gpui::test]
fn resetting_the_page_takes_the_scenes_away(cx: &mut TestAppContext) {
    let Some((mut h, _)) = with_scenes(cx) else { return };
    h.update(|r, cx| r.set_scope(Scope::Scenes, cx));
    h.update(|r, cx| {
        r.open_settings(cx);
        r.shell.show_settings_page(&mut r.base.window, &r.base.home, crate::shell::settings::Page::Library, cx);
    });
    h.click("settings-reset");
    assert!(h.read(|r| r.base.settings.scenes == crate::prefs::ScenesOf::None
        && r.browser.listing().scope == Scope::All
        && r.browser.scenes.scene_count() == 0));
    // Pressed again, it is as it was.
    h.click("settings-reset");
    assert_eq!(h.read(|r| r.browser.scenes.scene_count()), 2);
}

/// The place in a scene is not taken over by another video under its name.
#[gpui::test]
fn a_video_written_over_starts_anew_after_its_scene(cx: &mut TestAppContext) {
    let Some((mut h, videos)) = with_scenes(cx) else { return };
    h.update(|r, cx| {
        r.open_scenes(2, cx);
        r.viewer.panes[0].play_pause();
    });
    h.wait_for(|r| playing(r).map(|_| ())).unwrap();
    super::aside::write_over(&videos[1]);
    let size = std::fs::metadata(&videos[1]).unwrap().len();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&videos[1]).filter(|&i| r.base.lib.entries()[i].size == size)).is_some());
    h.update(|r, cx| r.leave_scenes(0, cx));
    assert!(h.read(|r| r.viewer.panes[0].play.reel.is_none()));
    assert!(h.read(|r| r.viewer.panes[0].reading.back_at.as_ref().is_none_or(|b| b.at == 0.0)));
}

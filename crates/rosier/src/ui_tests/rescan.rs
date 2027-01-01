//! What changes on the disk, or in another rosier, while rosier shows it.

use super::*;
use crate::entries::nr;

/// When the picture on screen is written over by another under the same name,
/// the pane shows the new one after the rescan, not the one decoded before.
#[gpui::test]
fn a_picture_written_over_while_it_shows_is_shown_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let path = root.join("trip/img_2.jpg");
    let first = h.read(|r| r.base.lib.find(&path).unwrap());
    h.update(|r, _| r.browser.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    assert_ne!(h.read(|r| r.viewer.panes[0].view.full), (77, 55));
    picture(&path, 77, 55, 200);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(
            |r| (r.viewer.panes[0].view.full == (77, 55) && r.viewer.panes[0].screen.frame.is_some()).then_some(())
        )
        .is_some()
    );
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), h.read(|r| r.base.lib.find(&path)), "the same file");
}

/// When a file in the grid is written over by another under the same name, its
/// tile gets the new file's thumbnail after the rescan, not an empty tile.
#[gpui::test]
fn a_tile_written_over_gets_the_new_thumbnail(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let path = root.join("pngs/shot_0.png");
    let i = h.read(|r| r.base.lib.find(&path).unwrap());
    assert!(h.wait_for(|r| r.base.pictures.grid().get(i).map(|t| t.id)).is_some(), "the old thumbnail");
    let old = h.read(|r| r.base.pictures.grid().get(i).map(|t| t.id));
    picture(&path, 90, 30, 200);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.read(|r| r.base.lib.find(&path).unwrap());
    let new = h.wait_for(|r| r.base.pictures.grid().get(i).map(|t| t.id).filter(|s| Some(*s) != old));
    assert!(new.is_some(), "the tile shows the new file's thumbnail");
    assert_eq!(h.read(|r| r.base.pictures.grid().pending), 0);
}

/// A file deleted since the last scan is skipped at once when the viewer
/// reaches it, without waiting for a rescan to notice.
#[gpui::test]
fn the_viewer_skips_a_file_deleted_since_the_scan(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let gone = h.read(|r| r.base.lib.find(&root.join("trip/img_4.jpg")).unwrap());
    let next = h.read(|r| r.base.lib.find(&root.join("trip/img_5.jpg")).unwrap());
    h.update(|r, cx| r.set_scope(Scope::Folder(root.join("trip")), cx));
    // Deleted and opened at once: the library still lists it, and no
    // rescan comes to tell.
    h.update(|r, cx| {
        probe::hold_rescans(true);
        std::fs::remove_file(root.join("trip/img_4.jpg")).unwrap();
        r.play_in_pane(0, gone, cx);
    });
    let ok = h
        .wait_for(|r| {
            (r.viewer.panes[0].screen.shown.and_then(|i| r.base.lib.path(i).map(PathBuf::from))
                == Some(root.join("trip/img_5.jpg")))
            .then_some(())
        })
        .is_some();
    let st = h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[0].items.len(), r.viewer.panes[0].notes.error.clone()));
    assert!(ok, "the next one shows: {st:?} next={next}");
    assert!(h.read(|r| r.viewer.panes[0].notes.error.is_none()));
}

/// When the whole folder the viewer goes through is gone, the library
/// opens, here on the first screen, as the folder was only looked at and the
/// library is empty.
#[gpui::test]
fn the_library_opens_when_the_viewers_folder_is_gone(cx: &mut TestAppContext) {
    let dir = TempDir::new("folder-gone");
    let outside = dir.0.join("Downloads/set");
    std::fs::create_dir_all(&outside).unwrap();
    for k in 0..10u8 {
        picture(&outside.join(format!("p{k}.png")), 16, 16, k);
    }
    let mut h = Harness::open_in(cx, dir, vec![outside.join("p0.png")]);
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    probe::hold_rescans(true);
    std::fs::remove_dir_all(&outside).unwrap();
    // Far enough that nothing was decoded ahead.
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
            .advance(Step::by_hand(7), cx);
    });
    assert!(h.wait_for(|r| (r.base.nav.onboarding()).then_some(())).is_some(), "back in the library");
}

/// A rescan finishing while the grid is scrolled down (Page Down through a
/// folder still being read) leaves the view where it was. It used to jump back
/// to the top.
#[gpui::test]
fn a_rescan_keeps_the_grid_where_it_was_scrolled(cx: &mut TestAppContext) {
    let dir = TempDir::new("rescan-scroll");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib.clone()]);
    // As the library keeps it (canonical: /private/var on macOS, \\?\ on Windows).
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 12, offset_in_item: px(30.0) }));
    h.settle();
    let before = h.read(|r| r.browser.grid.scroll_top());
    assert!(before > 0.0);
    picture(&lib.join("f39/p9.png"), 16, 16, 1);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&root.join("f39/p9.png"))).is_some());
    h.settle();
    assert_eq!(h.read(|r| r.browser.grid.scroll_top()), before);
}

/// A rescan that moves the files leaves each prompt with its own picture.
///
/// The panel kept its details by place in the library, and the picture that
/// came to that place showed (and copied) another one's prompt.
#[gpui::test]
fn prompts_stay_with_their_pictures_across_a_rescan(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/ai");
    std::fs::create_dir_all(&dir).unwrap();
    let png = |name: &str, prompt: &str| {
        let file = std::io::BufWriter::new(std::fs::File::create(dir.join(name)).unwrap());
        let mut enc = png::Encoder::new(file, 8, 8);
        enc.set_color(png::ColorType::Rgb);
        enc.add_text_chunk("parameters".into(), format!("{prompt}\nSteps: 15, Seed: 1")).unwrap();
        enc.write_header().unwrap().write_image_data(&[90; 8 * 8 * 3]).unwrap();
    };
    png("b.png", "a bird");
    png("c.png", "a cat");
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let c = h.wait_for(|r| r.base.lib.find(&dir.join("c.png"))).unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.clone()), cx));
    h.update(|r, cx| r.play_in_pane(0, c, cx));
    assert!(h.wait_frame(0));
    h.keys("i");
    let prompt = |h: &mut Harness| {
        h.wait_for(|r| {
            let i = r.viewer.panes[0].current()?;
            let (at, info) = r.viewer.panes[0].info.as_ref().filter(|(at, _)| *at == i)?;
            Some((r.base.lib.path(*at)?.file_name()?.to_string_lossy().into_owned(), info.generation.clone()?.prompt))
        })
    };
    assert_eq!(prompt(&mut h), Some(("c.png".into(), "a cat".into())));
    // A picture that sorts first arrives; b takes the place c had.
    png("a.png", "an ant");
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&dir.join("a.png"))).is_some());
    assert_eq!(prompt(&mut h), Some(("c.png".into(), "a cat".into())), "still c's");
    h.keys("left");
    assert!(h.wait_frame(0));
    assert_eq!(prompt(&mut h), Some(("b.png".into(), "a bird".into())));
}

/// The grid stays in the folder it shows when that is renamed outside. When it was
/// deleted, the nearest folder still there shows instead. The grid said "Nothing here matches", and so it did
/// after a restart.
#[gpui::test]
fn the_grid_leaves_a_folder_that_is_gone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h._dir.0.join("Pictures").canonicalize().unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(src.join("trip/day2")), cx));
    std::fs::rename(src.join("trip/day2"), src.join("trip/day3")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&src.join("trip/day3/late.jpg"))).is_some());
    assert_eq!(
        h.read(|r| (r.browser.listing().scope.clone(), r.browser.tiles.shown().len())),
        (Scope::Folder(src.join("trip/day3")), 1)
    );
    std::fs::remove_dir_all(src.join("trip/day3")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&src.join("trip/day3/late.jpg")).is_none().then_some(())).is_some());
    assert_eq!(
        h.read(|r| (r.browser.listing().scope.clone(), r.browser.tiles.shown().len())),
        (Scope::Folder(src.join("trip")), 6)
    );
    // The next one up has files only in its folders: shown with "own files
    // only", as the folder left was, it would be empty.
    h.update(|r, _| r.browser.list_subfolders(Subfolders::Excluded));
    std::fs::remove_dir_all(src.join("trip")).unwrap();
    std::fs::remove_file(src.join("broken.jpg")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&src.join("trip/img_1.jpg")).is_none().then_some(())).is_some());
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::Folder(src));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 3);
}

/// When the file shown is deleted with one before it, the next one shows, not
/// the one after that. It does so in a pane on screen and in one that is away.
#[gpui::test]
fn the_next_file_takes_the_place_of_one_deleted_with_others(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_3.jpg");
    let i = h.read(|r| r.viewer.panes[0].current().unwrap());
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, i, cx);
        r.set_split(1, cx);
    });
    let dir = h.read(|r| r.base.lib.path(i).unwrap().parent().unwrap().to_path_buf());
    for name in ["img_0.jpg", "img_3.jpg"] {
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&dir.join("img_0.jpg")).is_none().then_some(())).is_some());
    h.keys("2");
    let on = on_panes(&mut h);
    assert_eq!((&*on[0].0, &*on[1].0), ("img_4.jpg", "img_4.jpg"));
    // With a new one before it as well, in the same rescan.
    std::fs::remove_file(dir.join("img_1.jpg")).unwrap();
    std::fs::remove_file(dir.join("img_4.jpg")).unwrap();
    for name in ["img_00.jpg", "img_01.jpg", "img_02.jpg"] {
        picture(&dir.join(name), 20, 20, 9);
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&dir.join("img_4.jpg")).is_none().then_some(())).is_some());
    let on = on_panes(&mut h);
    assert_eq!((&*on[0].0, &*on[1].0), ("img_5.jpg", "img_5.jpg"));
}

/// A pane whose last file went shows none, as the place it had in the list
/// before is another file's by then.
#[gpui::test]
fn a_pane_emptied_by_a_rescan_shows_no_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (shot, late) = h.read(|r| {
        (
            r.base.lib.find(&src.join("pngs/shot_0.png")).unwrap(),
            r.base.lib.find(&src.join("trip/day2/late.jpg")).unwrap(),
        )
    });
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(0, shot, cx);
        r.play_in_pane(1, late, cx);
    });
    assert!(h.wait_frame(1));
    std::fs::remove_dir_all(src.join("trip/day2")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.viewer.panes[1].items.is_empty().then_some(())).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[1].screen.shown), None);
}

/// A picture whose date taken is changed by another program is read again on
/// the next scan, so sorting by date taken follows it.
#[gpui::test]
fn a_date_taken_changed_elsewhere_is_read_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/camera");
    std::fs::create_dir_all(&dir).unwrap();
    let shot = dir.join("shot.jpg");
    std::fs::write(&shot, rosier_media::camera::tests::jpeg_taken_at("2016:02:03 10:33:36")).unwrap();
    // Another picture between the old date and the new one.
    std::fs::write(dir.join("mid.jpg"), rosier_media::camera::tests::jpeg_taken_at("2018:05:05 05:05:05")).unwrap();
    let path = shot.canonicalize().unwrap();
    let mid = dir.join("mid.jpg").canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    let m = h.wait_for(|r| r.base.lib.find(&mid)).unwrap();
    let (id, mid_id) = h.read(|r| (r.base.lib.entries()[i].id, r.base.lib.entries()[m].id));
    let first = h.wait_for(|r| r.base.lib.learned.taken(id)).unwrap();
    assert!(h.wait_for(|r| r.base.lib.learned.taken(mid_id)).is_some());
    h.update(|r, _| {
        r.browser.set_sort(crate::library::SortBy::Taken);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    let order = |r: &Rosier, a: &std::path::Path, b: &std::path::Path| {
        let at = |p: &std::path::Path| r.browser.tiles.shown().iter().position(|&k| r.base.lib.entries()[k].path == p);
        at(a) < at(b)
    };
    let before = h.read(|r| order(r, &path, &mid));
    // Another program sets another date (and the file's size changes).
    let mut edited = rosier_media::camera::tests::jpeg_taken_at("2020:07:08 09:10:11");
    edited.extend_from_slice(&[0u8; 16]);
    std::fs::write(&shot, edited).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let second = h.wait_for(|r| r.base.lib.learned.taken(id).filter(|&t| t != first)).unwrap();
    assert!(second > first, "{first} -> {second}");
    // Sorted by date taken, the two pictures trade places.
    assert!(h.wait_for(|r| (order(r, &path, &mid) != before).then_some(())).is_some());
}

#[gpui::test]
fn regression_a_length_read_from_a_file_since_replaced_is_not_kept(cx: &mut TestAppContext) {
    // A video copied over another: the watcher heard of the copy half
    // written, its length could not be read, and that answer came after
    // the rescan of the whole file had cleared the mark. The new file was
    // marked as unreadable and its length never shown (macOS E2E,
    // replaced). An answer for the file as it was is not kept.
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        let mut was = r.base.lib.entries()[nr(0)].clone();
        was.size += 1;
        r.base.ingest.apply_probes(&mut r.base.lib, r.base.record.private(), vec![(was.clone(), Err(false))], cx);
        assert!(r.base.ingest.wants_length(&r.base.lib.entries()[nr(0)]), "the file there now is read again");
        r.base.ingest.apply_probes(&mut r.base.lib, r.base.record.private(), vec![(was, Ok(12.0))], cx);
        assert_ne!(r.base.lib.duration(nr(0)), Some(12.0), "nor the old file's length kept for it");
        // An answer for the file as it is now is kept.
        let now = r.base.lib.entries()[nr(0)].clone();
        r.base.ingest.apply_probes(&mut r.base.lib, r.base.record.private(), vec![(now, Ok(7.0))], cx);
        assert_eq!(r.base.lib.duration(nr(0)), Some(7.0));
    });
}

/// A rescan asked for while one runs (the file watcher does this) still shows
/// the new file. It used to find the database already up to date and leave the
/// file out of the library until something else changed.
#[gpui::test]
fn a_rescan_queued_behind_another_still_shows_the_new_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/trip/late.jpg");
    picture(&path, 40, 30, 7);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| {
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    assert!(h.wait_for(|r| r.base.lib.find(&path)).is_some(), "the new picture is in the library");
    // The status bar says so.
    assert!(h.read(|r| r.base.ingest.note().cloned()).is_some_and(|n| n.contains('1')), "a note about the new file");
}

#[gpui::test]
fn regression_removed_pane_menus_close(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.set_split(4, cx);
        r.viewer.controls.open_menu(3, PaneMenu::Fit);
        r.viewer.controls.set_stars(Some(3));
        r.viewer.controls.set_volume(Some(3));
        r.viewer.set_picking_for(Some(3));
        r.viewer.controls.set_pane(Some(3));
        r.set_split(1, cx);
        assert!(
            [
                r.viewer.controls.menu().map(|m| m.0),
                r.viewer.controls.stars(),
                r.viewer.controls.volume(),
                r.viewer.picking_for(),
                r.viewer.controls.pane()
            ]
            .iter()
            .all(Option::is_none)
        );
    });
}

#[gpui::test]
fn regression_recreated_pane_rejects_old_generation(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.set_split(2, cx);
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
        let old = r.viewer.panes[1].generation;
        r.set_split(1, cx);
        r.set_split(2, cx);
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
        assert_ne!(old, r.viewer.panes[1].generation);
        assert!(!r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            old,
            rosier_media::video::Msg::Failed,
            cx
        ));
        assert!(r.viewer.panes[1].notes.error.is_none());
    });
}

#[gpui::test]
fn regression_deleted_photo_does_not_relabel_old_pixels(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        let i = r.base.lib.entries().named("img_1.jpg").unwrap();
        r.play_in_pane(0, i, cx);
    });
    assert!(h.wait_frame(0));
    let (removed, old) = h.read(|r| {
        (
            r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().to_path_buf(),
            r.viewer.panes[0].screen.frame.clone().unwrap(),
        )
    });
    h.update(|r, cx| {
        r.viewer.panes[0].ahead_mut().clear();
        r.viewer.panes[0].state_mut().screen.decoded_long = u32::MAX;
        remove_from_library(r, &removed, cx);
    });
    assert!(
        h.wait_for(|r| {
            let p = &r.viewer.panes[0];
            (p.screen.shown == p.current() && p.screen.frame.is_some()).then_some(())
        })
        .is_some()
    );
    assert!(
        h.read(|r| r.viewer.panes[0].screen.frame.as_ref().unwrap().as_bytes(0) != old.as_bytes(0)),
        "replacement must have its own pixels"
    );
}

#[gpui::test]
fn regression_late_prefetch_cannot_fill_another_files_slot(cx: &mut TestAppContext) {
    let dir = TempDir::new("prefetch");
    let src = dir.0.join("pictures");
    for (n, v) in [("a.png", 0), ("b.png", 80), ("c.png", 160)] {
        picture(&src.join(n), 8, 8, v);
    }
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        probe::close_gate("prefetch", rx);
        r.play_in_pane(0, nr(0), cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| remove_from_library(r, &src.join("b.png"), cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].ahead.is_ready(nr(1)).then_some(())).is_some());
    let completed = probe::at_gate("prefetch").1;
    tx.close();
    assert!(h.wait_for(|_| (probe::at_gate("prefetch").1 > completed).then_some(())).is_some());
    h.keys("right");
    let read = rosier_media::picture::decode_image(
        &crate::library::tests::entry(3, src.join("c.png").to_str().unwrap(), rosier_media::media::Kind::Image, 1, 1),
        1280,
    )
    .unwrap();
    assert!(h.wait_for(|r| (r.viewer.panes[0].screen.shown == Some(nr(1))).then_some(())).is_some());
    let expected =
        rosier_media::resize::roomy(read.image, read.full, h.read(|r| r.viewer.panes[0].screen.decoded_long));
    assert_eq!(
        h.read(|r| r.viewer.panes[0].screen.frame.as_ref().unwrap().as_bytes(0).unwrap().to_vec()),
        expected.pixels
    );
}

#[gpui::test]
fn regression_library_replacement_cancels_tile_hover(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.base.nav.set(Screen::Browse);
        r.base.lib.hold(vec![crate::library::tests::entry(1, "/missing.webm", rosier_media::media::Kind::Video, 1, 1)]);
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(nr(0)),
            (96, 96),
            cx,
        );
        remove_from_library(r, Path::new("/missing.webm"), cx);
        assert!(r.browser.pointed().tile.is_none());
    });
    h.cx.executor().advance_clock(crate::browser::tile_play::TILE_PLAY_DELAY * 2);
    h.settle();
    assert!(h.read(|r| r.browser.pointed().play.is_none()));
}

#[gpui::test]
fn regression_removed_pane_evicts_all_distinct_images(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let ids = h.update(|r, cx| {
        r.set_split(2, cx);
        let images: Vec<_> = (0..9).map(|i| ready_color(0, i).image).collect();
        let ids: Vec<_> = images.iter().map(|image| image.id).collect();
        let p = &mut r.viewer.panes[1];
        p.state_mut().screen.frame = Some(images[0].clone());
        p.state_mut().screen.glass = Some(images[1].clone());
        p.state_mut().screen.fade_from = Some((images[2].clone(), Instant::now()));
        p.state_mut().sharp.cut = Some((images[3].clone(), [0.0; 4]));
        p.state_mut().play.seek_preview.image = Some(((0, 0), images[4].clone()));
        p.state_mut().motion.frame = Some(images[5].clone());
        p.state_mut().reading.column.pages.push(crate::pane::StripPage {
            path: PathBuf::new(),
            long: 8,
            image: images[6].clone(),
            glass: ready_color(0, 0).strip,
            full: (8, 8),
            animated: false,
        });
        p.state_mut().ahead.ready.push(crate::pane::Ready { image: images[7].clone(), ..ready_color(0, 0) });
        p.state_mut()
            .ahead
            .book_ready
            .push(((vec![], false, 1280, false), crate::pane::Ready { image: images[8].clone(), ..ready_color(0, 0) }));
        p.state_mut().ahead.ready.push(crate::pane::Ready { image: images[0].clone(), ..ready_color(1, 0) });
        // The pane holds the last of each.
        drop(images);
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        r.set_split(1, cx);
        ids
    });
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| {
        for of in ids {
            assert_eq!(v.iter().filter(|&&id| id == of).count(), 1);
        }
    });
}

#[gpui::test]
fn regression_recreated_pane_rejects_old_detail(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.base.nav.set(Screen::Browse);
        probe::close_gate("detail", rx);
        let p = &mut r.viewer.panes[1];
        prepare_detail(p, 0);
        p.state_mut().sharp.whole = Some((
            nr(0),
            std::sync::Arc::new(rosier_media::pixels::Bgra { width: 64, height: 64, pixels: vec![20; 64 * 64 * 4] }),
        ));
        r.viewer
            .sight_of(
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
            .update_detail(cx);
        assert!(r.viewer.panes[1].sharp.making.busy);
        let generation = r.viewer.panes[1].generation;
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.base.nav.set(Screen::Browse);
        assert_ne!(r.viewer.panes[1].generation, generation);
        prepare_detail(&mut r.viewer.panes[1], 0);
        r.viewer.panes[1].state_mut().sharp.making.busy = true;
    });
    crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
    tx.close();
    assert!(h.wait_for(|_| (probe::at_gate("detail").1 > 0).then_some(())).is_some());
    assert!(h.read(|r| r.viewer.panes[1].sharp.cut.is_none()), "old crop must not enter the new pane");
    assert!(h.read(|r| r.viewer.panes[1].sharp.making.busy), "old completion must not clear the new request");
    // It was never drawn, so it is freed at once and does not wait for the renderer.
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| assert!(v.is_empty()));
}

/// A rescan that moves the picture shown in the list leaves its full-size
/// decode alone, under way or done. An image generator writing files into the
/// folder had it decoded again each time.
#[gpui::test]
fn a_rescan_keeps_the_full_size_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let path = src.join("zoomed.png");
    image::RgbImage::from_pixel(9000, 100, image::Rgb([9, 90, 200])).save(&path).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        probe::close_gate("full_res", rx);
        r.play_in_pane(0, i, cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.viewer
            .sight_of(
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
            .toggle_actual_size(cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].sharp.loading), Some(i));
    let before_it = |h: &mut Harness, name: &str| {
        picture(&src.join(name), 8, 8, 1);
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        h.wait_for(|r| r.base.lib.find(&src.join(name))).unwrap();
        h.read(|r| r.base.lib.find(&path).unwrap())
    };
    let moved = before_it(&mut h, "a1.png");
    assert_ne!(moved.row(), i.row());
    tx.close();
    assert!(
        h.wait_for(|r| r.viewer.panes[0].sharp.cut.is_some().then_some(())).is_some(),
        "the decode under way is used"
    );
    let full = |h: &mut Harness| {
        h.read(|r| r.viewer.panes[0].sharp.whole.as_ref().map(|(i, b)| (*i, std::sync::Arc::as_ptr(b))))
    };
    let (at, pixels) = full(&mut h).unwrap();
    assert_eq!(at, moved);
    let moved = before_it(&mut h, "a2.png");
    assert_eq!(full(&mut h), Some((moved, pixels)), "the one there is kept");
}

/// When the last file of a pane goes while its full-size picture is decoded,
/// the empty pane does not wait for it for good.
#[gpui::test]
fn a_pane_emptied_during_a_full_size_decode_is_done(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let path = src.join("alone/zoomed.png");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(9000, 100, image::Rgb([9, 90, 200])).save(&path).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.set_scope(Scope::Folder(path.parent().unwrap().to_path_buf()), cx);
        probe::close_gate("full_res", rx);
        r.play_in_pane(1, i, cx);
        r.viewer.panes[1].state_mut().list.queue.items = vec![i];
    });
    assert!(h.wait_frame(1));
    h.update(|r, cx| {
        r.viewer
            .sight_of(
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
            .toggle_actual_size(cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[1].sharp.loading), Some(i));
    std::fs::remove_file(&path).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&path).is_none().then_some(())).is_some());
    tx.close();
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes.get(1).and_then(|p| p.sharp.loading)), None);
}

#[gpui::test]
fn regression_recreated_pane_rejects_old_full_resolution(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (tx, rx) = async_channel::unbounded();
    let entry = h.update(|r, cx| {
        r.set_split(2, cx);
        r.base.nav.set(Screen::Browse);
        probe::close_gate("full_res", rx);
        let entry = r.base.lib.entries().named("img_1.jpg").unwrap();
        prepare_detail(&mut r.viewer.panes[1], entry.row());
        r.viewer
            .sight_of(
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
            .update_detail(cx);
        assert_eq!(r.viewer.panes[1].sharp.loading, Some(entry));
        let generation = r.viewer.panes[1].generation;
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.base.nav.set(Screen::Browse);
        assert_ne!(r.viewer.panes[1].generation, generation);
        prepare_detail(&mut r.viewer.panes[1], entry.row());
        r.viewer.panes[1].state_mut().sharp.loading = Some(entry);
        entry
    });
    tx.close();
    assert!(h.wait_for(|_| (probe::at_gate("full_res").1 > 0).then_some(())).is_some());
    assert!(h.read(|r| r.viewer.panes[1].sharp.whole.is_none()), "old pixels must not enter the new pane");
    assert_eq!(h.read(|r| r.viewer.panes[1].sharp.loading), Some(entry));
}

/// Shuffled pages of a list opened from the library stay in the order
/// made for them when the library changes, and shuffle off brings the
/// list's own order back.
#[gpui::test]
fn regression_a_rescan_keeps_a_shuffled_lists_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let img =
        h.wait_for(|r| r.base.lib.find(&src.join("trip/img_3.jpg")).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(img, cx));
    assert!(h.read(|r| r.viewer.panes[0].listed));
    let rows = |v: &[EntryIx]| v.iter().map(|i| i.row()).collect::<Vec<_>>();
    let order = h.read(|r| rows(&r.viewer.panes[0].items));
    let shuffled = order.iter().rev().copied().collect::<Vec<_>>();
    h.update(|r, _| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.order = PlayOrder::Shuffle;
        p.state_mut().list.queue.unshuffled = Some(p.items.clone());
        p.state_mut().list.queue.items.reverse();
    });
    // Something changes elsewhere in the library.
    h.update(|r, cx| {
        let items = r.base.lib.entries().to_vec();
        relist(r, items, cx);
    });
    assert_eq!(h.read(|r| rows(&r.viewer.panes[0].items)), shuffled, "the order made stays");
    assert!(!h.read(|r| r.viewer.panes[0].steps_at_random()), "steps go through it, not at random");
    let list = h.read(|r| r.viewer.panes[0].unshuffled.as_deref().map(rows));
    assert_eq!(list, Some(order), "shuffle off goes back to the list");
}

/// A rescan keeps the random order of a pane that goes through its folder (a
/// file opened from the file manager).
///
/// It made the random order again in the folder's order, the next pages no
/// longer the ones shown before. A file new to the folder joins at the end, and
/// shuffle off brings it in its place.
#[gpui::test]
fn a_rescan_keeps_a_shuffled_folders_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let img =
        h.wait_for(|r| r.base.lib.find(&src.join("trip/img_3.jpg")).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(img, cx));
    let shuffled = h.update(|r, _| {
        let folder = r.base.lib.items_for(r.viewer.panes[0].source.as_ref().unwrap());
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.queue.items = folder;
        p.state_mut().list.queue.pos = p.items.iter().position(|&k| k == img).unwrap();
        p.state_mut().list.listed = false;
        p.state_mut().list.order = PlayOrder::Shuffle;
        p.state_mut().list.queue.unshuffled = Some(p.items.clone());
        p.state_mut().list.queue.items.reverse();
        p.items.iter().filter_map(|&k| r.base.lib.path(k)).map(Path::to_path_buf).collect::<Vec<_>>()
    });
    let added = src.join("trip/img_9.jpg");
    picture(&added, 20, 20, 9);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&added).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.settle();
    let names = |h: &mut Harness, items: fn(&crate::pane::Pane) -> Vec<EntryIx>| {
        h.read(|r| {
            items(&r.viewer.panes[0])
                .iter()
                .filter_map(|&k| r.base.lib.path(k))
                .map(Path::to_path_buf)
                .collect::<Vec<_>>()
        })
    };
    let now = names(&mut h, |p| p.items.clone());
    assert_eq!(now[..shuffled.len()], shuffled[..], "the order made stays");
    assert_eq!(now.last(), Some(&added), "the new file at the end");
    let list = names(&mut h, |p| p.unshuffled.clone().unwrap_or_default());
    assert!(list.contains(&added), "shuffle off has the new file: {list:?}");
}

/// A pane opened from a list of the whole library follows each file to its
/// new place without searching for it by its path.
#[gpui::test]
fn a_rescan_moves_a_long_list_without_searching_for_each_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let img = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let at = h.wait_for(|r| r.base.lib.find(&img).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(at, cx));
    assert!(h.wait_frame(0));
    let compared = h.update(|r, cx| {
        let model = r.base.lib.entries()[at].clone();
        let mut entries = r.base.lib.entries().to_vec();
        entries.extend((0..2000).map(|k| rosier_media::media::Entry {
            id: 10_000 + k,
            path: img.with_file_name(format!("z{k:04}.jpg")),
            ..model.clone()
        }));
        entries.sort_by(|a, b| rosier_media::media::natural_cmp(&a.path, &b.path));
        relist(r, entries.clone(), cx);
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.queue.items = r.base.lib.entries().numbers().rev().collect();
        p.state_mut().list.listed = true;
        p.state_mut().list.queue.pos = p.items.iter().position(|&i| r.base.lib.entries()[i].path == img).unwrap();
        // One file at the front goes: every place moves up.
        let index = crate::library::Index::build(r.base.lib.sources(), entries[1..].to_vec());
        rosier_media::media::COMPARES.set(0);
        r.replace_library(crate::library::Fresh::Files(index), None, cx);
        rosier_media::media::COMPARES.get()
    });
    let (shown, order) = h.read(|r| {
        let p = &r.viewer.panes[0];
        (p.current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf), p.items.is_sorted_by(|a, b| a > b))
    });
    assert_eq!(shown, Some(img));
    assert!(order, "in the order it had");
    assert!(compared < 500, "{compared} paths compared for 2000 files");
}

/// When tiles are resized around the pointer just as a rescan takes away a file
/// before them, the tile under the pointer is still the one kept in place.
#[gpui::test]
fn resizing_tiles_as_a_rescan_lands_keeps_the_tile_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| {
        let (y, i) = (0..40)
            .map(|k| k as f32 * 20.0)
            .find_map(|y| {
                r.browser.grid.anchor_at(crate::theme::GRID_PAD + 1.0, y).filter(|a| a.0 > nr(0)).map(|a| (y, a.0))
            })
            .expect("a second row");
        let path = r.base.lib.path(i).unwrap().to_path_buf();
        r.browser.grid.resize_tiles(1.2, crate::theme::GRID_PAD + 1.0, y);
        let left = r.base.lib.entries().iter().skip(1).cloned().collect::<Vec<_>>();
        relist(r, left, cx);
        let anchor = r.browser.packing().anchor.expect("a tile to keep in place");
        assert_eq!((r.base.lib.path(anchor.0), anchor.2), (Some(path.as_path()), y));
        // The tile itself gone: the view stays where it was scrolled.
        r.browser.grid.resize_tiles(1.2, crate::theme::GRID_PAD + 1.0, y);
        let at = r.browser.packing().anchor.unwrap().0;
        let mut left = r.base.lib.entries().to_vec();
        left.remove(at.row());
        relist(r, left, cx);
        assert!(r.browser.packing().anchor.is_none() && r.browser.packing().scroll_keep.is_some());
    });
}

/// The library changes twice before the grid is drawn again. Neither the scroll position nor
/// the next key goes by the rows of the first list.
#[gpui::test]
fn the_grid_goes_by_the_last_of_two_lists(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && r.browser.tiles.shown().len() > 5).then_some(())).is_some());
    let without_first = |r: &mut Rosier, cx: &mut gpui::Context<Rosier>| {
        let left = r.base.lib.entries().iter().skip(1).cloned().collect::<Vec<_>>();
        relist(r, left, cx);
    };
    h.update(|r, cx| {
        r.browser.tiles.start_on(r.browser.tiles.shown().get(2).copied());
        let next = r.base.lib.path(r.browser.tiles.shown()[3]).unwrap().to_path_buf();
        // The tile at the top goes, both times.
        without_first(r, cx);
        without_first(r, cx);
        assert!(r.browser.packing().anchor.is_none() && r.browser.packing().scroll_keep.is_some());
        r.browser.step_selection(&r.base.lib, 1);
        assert_eq!(r.browser.tiles.selected().and_then(|i| r.base.lib.path(i)), Some(next.as_path()));
    });
}

/// The note over a picture stays when a file is added before it.
#[gpui::test]
fn a_note_stays_over_its_picture_through_a_rescan(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let i =
        h.wait_for(|r| r.base.lib.find(&src.join("trip/img_2.jpg")).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.keys("end right");
    let over = |r: &Rosier| r.viewer.panes[0].notes.note.is_some_and(|n| n.over.0 == r.viewer.panes[0].current());
    assert!(h.read(over), "it went round to the first");
    picture(&src.join("0first.png"), 16, 16, 1);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&src.join("0first.png"))).is_some());
    assert!(h.read(over));
}

/// A folder added shows as soon as it is read, however long the others take.
#[gpui::test]
fn a_new_folder_shows_before_the_others_are_read_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    let new = h._dir.0.join("Added");
    std::fs::create_dir_all(&new).unwrap();
    picture(&new.join("new.jpg"), 20, 20, 1);
    let late = h.read(|r| r.base.lib.sources()[0].path.join("late.jpg"));
    let (open, gate) = async_channel::bounded(1);
    probe::close_gate("folders", gate);
    picture(&late, 20, 20, 1);
    h.update(|r, cx| r.folders_picked(vec![new.clone()], r.base.record.private().origin(), cx));
    let new = rosier_media::media::canonical_or_original(&new).join("new.jpg");
    assert!(h.wait_for(|r| r.base.lib.find(&new)).is_some(), "it waits for the other folder");
    assert!(h.read(|r| r.base.ingest.is_reading() && r.base.lib.find(&late).is_none()));
    drop(open);
    assert!(
        h.wait_for(|r| r.base.lib.find(&late).filter(|_| !r.base.ingest.is_reading())).is_some(),
        "the others are read too"
    );
    assert!(h.read(|r| r.base.lib.find(&new).is_some()));
}

/// A folder added while the others are read keeps its files when that older read ends.
#[gpui::test]
fn a_folder_added_during_a_rescan_keeps_its_files(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    let late = h.read(|r| r.base.lib.sources()[0].path.join("late.jpg"));
    let (open, gate) = async_channel::bounded(1);
    probe::close_gate("folders", gate);
    picture(&late, 20, 20, 1);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|_| (probe::at_gate("folders").0 == 1).then_some(())).is_some());
    let new = h._dir.0.join("Added");
    picture(&new.join("new.jpg"), 20, 20, 1);
    h.update(|r, cx| r.folders_picked(vec![new.clone()], r.base.record.private().origin(), cx));
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2).then_some(())).is_some());
    // Were the new folder read already, its files would be here by now.
    h.settle();
    std::thread::sleep(Duration::from_millis(300));
    h.settle();
    drop(open);
    let new = rosier_media::media::canonical_or_original(&new).join("new.jpg");
    assert!(h.wait_for(|r| r.base.lib.find(&late).filter(|_| !r.base.ingest.is_reading())).is_some());
    assert!(h.read(|r| r.base.lib.find(&new).is_some()), "the older read took its files away");
}

/// A folder hidden while the folders are read again stays hidden when that read ends.
#[gpui::test]
fn a_folder_hidden_during_a_rescan_stays_hidden(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let file = trip.join("img_2.jpg");
    let (open, gate) = async_channel::bounded(1);
    let before = probe::at_gate("folders").0;
    probe::close_gate("folders", gate);
    picture(&trip.join("late.jpg"), 20, 20, 1);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    // The read is over, and what it found waits.
    assert!(h.wait_for(|_| (probe::at_gate("folders").0 > before).then_some(())).is_some());
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, trip.clone(), true, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&file).is_none().then_some(())).is_some());
    drop(open);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert!(h.read(|r| r.base.lib.find(&file).is_none()), "it came back");
}

/// A new file that another rosier on the same library put in the index
/// first shows here too (#308).
#[gpui::test]
fn a_file_another_rosier_found_first_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let before = h.read(|r| r.base.lib.entries().len());
    probe::hold_rescans(true);
    let file = h._dir.0.join("Pictures/trip/found_first.jpg");
    picture(&file, 20, 20, 1);
    // The other one scans first.
    let (db, source) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[0].clone()));
    let found = crate::db::sync_source(&mut crate::db::open(&db).unwrap(), &source).unwrap();
    assert_eq!(found.added, 1);
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let shown = h.wait_for(|r| (r.base.lib.entries().len() == before + 1).then_some(()));
    assert!(shown.is_some(), "the file the other one found is missing here");
}

/// A book renamed in case only, which another rosier found first, keeps the
/// bookmarks and takes those made here after under its new name.
#[gpui::test]
fn a_rename_in_case_another_rosier_found_first_is_followed(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (old, new) = (dir.join("Comic.cbz"), dir.join("COMIC.cbz"));
    rosier_media::book::tests::zip_of(&old, &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&old).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.update(|r, _| {
        r.base.lib.bookmarks_mut().set(&old, Some(std::collections::BTreeSet::from([1])));
        r.base.save(crate::library::Mark::Bookmarks(old.clone(), vec![(1, true)]));
        probe::hold_rescans(true);
    });
    h.settle();
    std::fs::rename(&old, &new).unwrap();
    let (db, source) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[0].clone()));
    let found = crate::db::sync_source_with(&mut crate::db::open(&db).unwrap(), &source, true).unwrap();
    assert_eq!(found.renamed.len(), 1);
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let i = h.wait_for(|r| r.base.lib.find(&new).filter(|_| !r.base.ingest.is_reading()));
    assert!(i.is_some(), "the new name is not known here");
    assert!(h.read(|r| r.base.lib.bookmarks().get(&new).is_some_and(|b| b.contains(&1))
        && r.base.lib.bookmarks().get(&old).is_none()));
}

/// The page a book is at stays known when the library is read twice before that page is saved.
/// The second read took the page from before, and a later save then left out the first page.
#[gpui::test]
fn regression_a_page_not_saved_yet_outlasts_two_reads(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let book = h.read(|r| r.base.lib.sources()[0].path.join("Read.cbz"));
    comic(&book, (1..=5).map(|k| png(60, 90, k * 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&book).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.resumed.then_some(())).is_some());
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
            .go_to_page(2, cx);
        r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, 1);
        assert!(!r.base.record.saver().places().is_empty(), "the case this is about");
    });
    let known = |r: &Rosier| r.base.lib.resume_book_at(r.base.lib.find(&book)?);
    let page = h.read(known);
    assert!(page.is_some());
    for read in ["first", "second"] {
        h.update(|r, cx| r.load_library(Vec::new(), cx));
        assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
        assert_eq!(h.read(known), page, "after the {read} read");
    }
}

/// Begins a read of the library that is held at `gate`.
fn held_read(h: &mut Harness, gate: &'static str) -> async_channel::Sender<()> {
    let (open, closed) = async_channel::bounded(1);
    let before = probe::at_gate(gate).0;
    h.update(|r, cx| {
        probe::close_gate(gate, closed);
        r.load_library(Vec::new(), cx);
    });
    assert!(h.wait_for(|_| (probe::at_gate(gate).0 > before).then_some(())).is_some());
    open
}

/// Gives the first file three stars, which are in the database after.
fn star_the_first(h: &mut Harness) {
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, nr(0), 3, cx));
    let saved = h.read(|r| r.base.record.saver().saved());
    assert!(h.wait_for(|_| saved.try_recv().ok()).unwrap());
}

/// Stars saved while the library is read stay, also when the end of the read has a place in another
/// file saved.
#[gpui::test]
fn regression_stars_outlast_a_place_saved_after_them(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let open = held_read(&mut h, "library");
    star_the_first(&mut h);
    h.update(|r, _| {
        let noted = r.base.lib.record(nr(1), 30.0, 99.0, false, 1).unwrap();
        r.base.record.note(noted);
    });
    drop(open);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.base.lib.rating(nr(0))), 3);
}

/// A place is saved even if its file is away for a while, as when another program writes it anew.
#[gpui::test]
fn a_place_outlasts_a_file_that_is_away(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.lib.path(nr(1)).unwrap().to_path_buf());
    let away = h._dir.0.join("away.jpg");
    h.update(|r, _| {
        let noted = r.base.lib.record(nr(1), 30.0, 99.0, false, 1).unwrap();
        r.base.record.note(noted);
    });
    let rescan = |h: &mut Harness, there: bool| {
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let settled = |r: &Rosier| !r.base.ingest.is_reading() && r.base.lib.find(&file).is_some() == there;
        assert!(h.wait_for(|r| settled(r).then_some(())).is_some());
    };
    std::fs::rename(&file, &away).unwrap();
    rescan(&mut h, false);
    h.update(|r, _| _ = r.browser.save_watch(&mut r.base));
    std::fs::rename(&away, &file).unwrap();
    rescan(&mut h, true);
    h.update(|r, cx| r.load_library(Vec::new(), cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.base.lib.resume_at(r.base.lib.find(&file)?)), Some(30.0));
}

/// The same with two reads, where the one asked for first looks into the database last.
#[gpui::test]
fn regression_stars_outlast_reads_out_of_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = held_read(&mut h, "library looks");
    let second = held_read(&mut h, "library");
    star_the_first(&mut h);
    let ended = probe::at_gate("library").1;
    drop(first);
    assert!(h.wait_for(|_| (probe::at_gate("library").1 > ended).then_some(())).is_some());
    drop(second);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.base.lib.rating(nr(0))), 3);
}

/// Once a folder is taken out, how it is shown is not saved, though its files show until the next
/// read. Otherwise the database would name a folder that was only there in private mode.
#[gpui::test]
fn nothing_is_kept_of_a_folder_taken_out(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h.read(|r| r.base.lib.sources()[0].clone());
    let (open, closed) = async_channel::bounded(1);
    h.update(|r, cx| {
        probe::close_gate("library", closed);
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, folder.id, cx);
    });
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let conn = crate::db::open(&db).unwrap();
    assert!(h.wait_for(|_| crate::db::sources(&conn).unwrap().is_empty().then_some(())).is_some());
    h.update(|r, _| r.base.save(crate::library::Mark::Layout(folder.path.clone(), Some(1))));
    let saved = h.read(|r| r.base.record.saver().saved());
    assert!(h.wait_for(|_| saved.try_recv().ok()).unwrap());
    assert!(crate::db::layouts(&conn).unwrap().is_empty());
    drop(open);
}

/// A folder renamed in the file manager keeps what the user set for it and for its files, on
/// screen, in the library and after a restart.
#[gpui::test]
fn a_renamed_folder_keeps_its_marks(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (old, new) = (root.join("Volume"), root.join("Read"));
    for (k, name) in ["shown.png", "hidden.png", "extra/bonus.png"].into_iter().enumerate() {
        picture(&old.join(name), 30 + k as u32, 20, k as u8);
    }
    comic(&old.join("book.cbz"), (1..=6).map(|k| png(60, 90, k * 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let find =
        |h: &mut Harness, file: PathBuf| h.wait_for(|r| r.base.lib.find(&file).filter(|_| !r.base.ingest.is_reading()));
    let [shown, hidden, book] =
        ["shown.png", "hidden.png", "book.cbz"].map(|name| find(&mut h, old.join(name)).unwrap());
    h.update(|r, cx| {
        r.browser.set_rating(On::test(), &mut r.base, shown, 5, cx);
        r.marker().toggle_favorite(On::test(), shown, cx);
        r.marker().toggle_hidden(hidden, cx);
        r.browser.set_hidden(&mut r.base, old.join("extra"), true, cx);
        r.play_in_pane(0, book, cx);
    });
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].on_screen() && r.viewer.panes[0].reading.book.is_some()).then_some(()))
            .is_some()
    );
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
            .go_to_page(3, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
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
            .toggle_bookmark(cx);
    });
    assert!(h.read(|r| r.base.lib.bookmarks().get(&old.join("book.cbz")).is_some()));
    h.settle();
    assert!(h.wait_for(|r| r.base.lib.find(&old.join("extra/bonus.png")).is_none().then_some(())).is_some());
    let page = h.read(|r| r.viewer.panes[0].reading.page);
    // Windows renames no folder with an open file in it.
    let renamed = h.wait_for(|_| {
        rosier_media::book::close_in(&old);
        std::fs::rename(&old, &new).ok()
    });
    assert!(renamed.is_some());
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let marks = |h: &mut Harness| {
        let i = find(h, new.join("shown.png")).expect("the new name");
        h.settle();
        let hidden = find(h, new.join("hidden.png")).unwrap();
        h.read(|r| {
            assert_eq!((r.base.lib.rating(i), r.base.lib.is_favorite(i)), (5, true));
            assert!(r.base.lib.is_hidden(hidden), "the hidden picture shows");
            assert!(r.base.lib.find(&new.join("extra/bonus.png")).is_none(), "the hidden folder shows");
            assert!(r.base.lib.bookmarks().get(&new.join("book.cbz")).is_some_and(|b| b.len() == 1));
            assert!(r.base.lib.find(&old.join("shown.png")).is_none());
        });
    };
    marks(&mut h);
    let on = h.read(|r| {
        (r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().to_path_buf(), r.viewer.panes[0].reading.page)
    });
    assert_eq!(on, (new.join("book.cbz"), page), "the pane left the book");
    h.keys("right");
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    let mut h = h.restart(cx);
    marks(&mut h);
}

/// So it does when a file of it is opened from the file manager before the library is read.
#[gpui::test]
fn a_file_of_a_renamed_folder_opened_first_keeps_its_stars(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let names = ["img_1.jpg", "img_2.jpg"];
    let old = names.map(|name| h.read(|r| r.base.lib.find(&root.join("trip").join(name)).unwrap()));
    h.update(|r, cx| old.iter().for_each(|&i| r.browser.set_rating(On::test(), &mut r.base, i, 4, cx)));
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, root.join("trip/day2"), true, cx));
    h.settle();
    probe::hold_rescans(true);
    std::fs::rename(root.join("trip"), root.join("journey")).unwrap();
    let new = names.map(|name| root.join("journey").join(name));
    h.update(|r, cx| {
        r.viewer.open_given(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&new[0]),
            cx,
        );
    });
    let stars = |r: &Rosier, file: &Path| r.base.lib.find(file).map(|i| r.base.lib.rating(i));
    assert_eq!(h.wait_for(|r| stars(r, &new[0])), Some(4));
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    assert_eq!(h.wait_for(|r| stars(r, &new[1]).filter(|_| !r.base.ingest.is_reading())), Some(4));
    assert!(h.read(|r| r.base.lib.find(&root.join("journey/day2/late.jpg")).is_none()), "the hidden folder shows");
}

/// A picture renamed, or moved to another folder, keeps its stars. A copy has none of its own,
/// and when it cannot be told which is which neither has.
#[gpui::test]
fn a_moved_picture_keeps_its_stars(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let [a, moved, renamed, copy, twin] =
        ["Out/a.png", "Sorted/2026/a.png", "Sorted/2026/best.png", "Copy/best.png", "Twin/best.png"]
            .map(|name| root.join(name));
    picture(&a, 30, 20, 1);
    picture(&a.with_file_name("stays.png"), 31, 20, 2);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let find = |h: &mut Harness, file: &Path| {
        h.wait_for(|r| r.base.lib.find(file).filter(|_| !r.base.ingest.is_reading())).unwrap()
    };
    let i = find(&mut h, &a);
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, i, 4, cx));
    h.settle();
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    for (from, to) in [(&a, &moved), (&moved, &renamed)] {
        std::fs::rename(from, to).unwrap();
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let i = find(&mut h, to);
        assert_eq!(h.read(|r| r.base.lib.rating(i)), 4, "{to:?}");
    }
    let same_time = |to: &Path| {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(&renamed, to).unwrap();
        let time = std::fs::metadata(&renamed).unwrap().modified().unwrap();
        std::fs::File::options().write(true).open(to).unwrap().set_modified(time).unwrap();
    };
    same_time(&copy);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = find(&mut h, &copy);
    assert_eq!(h.read(|r| (r.base.lib.rating(i), r.base.lib.rating(r.base.lib.find(&renamed).unwrap()))), (0, 4));
    // Gone from one place, and in two new ones.
    std::fs::remove_file(&copy).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.find(&copy).is_none()).then_some(())).is_some());
    probe::hold_rescans(true);
    same_time(&twin);
    same_time(&root.join("Third/best.png"));
    std::fs::remove_file(&renamed).unwrap();
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let i = find(&mut h, &twin);
    assert_eq!(
        h.read(|r| (r.base.lib.rating(i), r.base.lib.rating(r.base.lib.find(&root.join("Third/best.png")).unwrap()))),
        (0, 0)
    );
}

/// A folder another rosier added to the library comes in with a rescan, and
/// stars given to its files here are saved.
#[gpui::test]
fn a_folder_another_rosier_added_comes_in(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let second = h._dir.0.join("Second");
    picture(&second.join("s.png"), 20, 20, 1);
    let photo = second.canonicalize().unwrap().join("s.png");
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    crate::db::add_source(&conn, &second).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h
        .wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading()))
        .expect("the folder is not known here");
    assert_eq!(h.read(|r| r.base.lib.sources().len()), 2);
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, i, 4, cx));
    h.settle();
    assert_eq!(crate::db::ratings(&conn).unwrap().len(), 1);
}

/// A folder another rosier takes out of the library leaves the grid here, which
/// goes on to all files. A folder added for good inside it, after it came in through
/// private mode, is private like the rest if it comes back.
#[gpui::test]
fn a_folder_another_rosier_took_out_is_left(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("secret");
    picture(&secret.join("Keep/s.png"), 20, 20, 1);
    let secret = secret.canonicalize().unwrap();
    let photo = secret.join("Keep/s.png");
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).is_some());
    // Out of private mode, as one picked in it would go with it.
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.folders_picked(vec![secret.join("Keep")], r.base.record.private().origin(), cx));
    h.settle();
    assert!(h.read(|r| !r.base.record.private().in_private_source(&r.base.lib, &photo)
        && r.browser.listing().scope == Scope::Folder(secret.clone())));
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let id = crate::db::sources(&conn).unwrap().iter().find(|s| s.path == secret).unwrap().id;
    crate::db::remove_source(&conn, id).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 1 && !r.base.ingest.is_reading()).then_some(())).is_some());
    assert!(h.read(|r| r.browser.listing().scope == Scope::All && r.base.lib.find(&photo).is_none()));
    assert!(
        h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &photo)),
        "private again when it is dropped again"
    );
}

/// A book deleted and made anew, with both found by another rosier first, starts
/// here without the bookmarks of the old one. One edited and renamed in case
/// starts without the old one's place.
#[gpui::test]
fn a_file_another_rosier_found_made_anew_has_no_old_marks(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (book, film, renamed) = (dir.join("new.cbz"), dir.join("Film.cbz"), dir.join("FILM.cbz"));
    for f in [&book, &film] {
        rosier_media::book::tests::zip_of(f, &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h
        .wait_for(|r| {
            r.base.lib.find(&film).filter(|_| !r.base.ingest.is_reading() && r.base.lib.find(&book).is_some())
        })
        .unwrap();
    h.update(|r, _| {
        r.base.lib.bookmarks_mut().set(&book, Some(std::collections::BTreeSet::from([1])));
        let _ = r.base.lib.record_page(i, 1, 9, false, false, 1).unwrap();
        probe::hold_rescans(true);
    });
    let (db, source) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[0].clone()));
    let mut other = crate::db::open(&db).unwrap();
    std::fs::remove_file(&book).unwrap();
    crate::db::sync_source_with(&mut other, &source, true).unwrap();
    rosier_media::book::tests::zip_of(&book, &[("01.pgm", PAGE), ("02.pgm", PAGE), ("03.pgm", PAGE)]);
    std::fs::remove_file(&film).unwrap();
    rosier_media::book::tests::zip_of(&renamed, &[("01.pgm", PAGE), ("02.pgm", PAGE), ("03.pgm", PAGE)]);
    crate::db::sync_source_with(&mut other, &source, true).unwrap();
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let i = h.wait_for(|r| r.base.lib.find(&renamed).filter(|_| !r.base.ingest.is_reading())).unwrap();
    assert!(h.read(|r| r.base.lib.bookmarks().get(&book).is_none()), "the old book's bookmark");
    assert_eq!(h.read(|r| r.base.lib.resume_page(i)), None, "the old file's place");
}

/// When one of two folders cannot be saved to the database, the other's new
/// file shows, with the error, instead of staying in the database alone.
#[gpui::test]
fn a_rescan_that_fails_on_one_folder_shows_what_the_others_have(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let second = h._dir.0.join("Second");
    picture(&second.join("s.png"), 20, 20, 1);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&second),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    let (db, id) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[1].id));
    crate::db::open(&db)
        .unwrap()
        .execute_batch(&format!(
            "CREATE TRIGGER full BEFORE INSERT ON item WHEN new.source_id = {id}
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
        ))
        .unwrap();
    let new = src.join("trip/new.jpg");
    picture(&new, 20, 20, 2);
    picture(&second.join("t.png"), 20, 20, 3);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&new)).is_some(), "the first folder's new file shows");
    let note = h.read(|r| r.base.ingest.note().cloned()).unwrap_or_default();
    assert!(note.contains("disk full"), "and the error: {note:?}");
}

/// The first scan of a library indexed before the nanoseconds of a file's time
/// were kept reads them, and the list on screen has them too.
#[gpui::test]
fn a_rescan_brings_the_nanoseconds_of_an_older_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let ns = |r: &Rosier| r.base.lib.find(&file).map(|i| r.base.lib.entries()[i].mtime_ns);
    let known = h.wait_for(|r| ns(r).filter(|_| !r.base.ingest.is_reading())).unwrap();
    if known == 0 {
        return; // a file system that keeps whole seconds
    }
    let db = h.read(|r| r.base.home.db().to_path_buf());
    crate::db::open(&db).unwrap().execute_batch("UPDATE item SET mtime_ns = 0").unwrap();
    h.update(|r, cx| {
        let old =
            r.base.lib.entries().iter().map(|e| rosier_media::media::Entry { mtime_ns: 0, ..e.clone() }).collect();
        relist(r, old, cx);
    });
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(h.read(ns), Some(known));
}

/// A click on a tile as a rescan takes away a file listed before it opens
/// the file that was clicked, not the one now at its place in the list.
#[gpui::test]
fn a_click_as_a_rescan_lands_opens_the_file_clicked(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let size = h.cx.update(|window, _| window.viewport_size());
    let at = point(size.width / 2.0, size.height / 3.0);
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
    let clicked = h
        .read(|r| r.browser.tiles.selected().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf))
        .expect("a tile is there");
    h.update(|r, cx| r.screens().browse(None, cx));
    let (first, place) = h.read(|r| (r.base.lib.entries()[nr(0)].id, r.base.lib.find(&clicked).unwrap()));
    assert!(place > nr(0), "a file is listed before it");
    click_across_a_rescan(&mut h, at, first);
    let opened = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(opened, Some(clicked));
}

/// A click on the filmstrip as a rescan takes away a file listed before it
/// shows the file that was clicked.
#[gpui::test]
fn a_filmstrip_click_as_a_rescan_lands_shows_the_file_clicked(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let ((x0, y0, w, ph), pos, n) =
        h.read(|r| (r.viewer.panes[0].view.rect, r.viewer.panes[0].pos, r.viewer.panes[0].items.len()));
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    let slots = crate::viewer::ui::filmstrip::strip_slots(w, n);
    let (centre, _, _) = crate::viewer::ui::filmstrip::strip_window(pos, n, slots, 0.0);
    let k = pos + 2;
    let at = point(px(x0 + w / 2.0 + (k as f32 - centre) * 62.0), px(y0 + ph - 108.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
    let (clicked, gone) = h.read(|r| {
        let items = &r.viewer.panes[0].items;
        (r.base.lib.entries()[items[k]].path.clone(), r.base.lib.entries()[items[0]].id)
    });
    assert!(pos > 0, "a file is listed before the one shown");
    click_across_a_rescan(&mut h, at, gone);
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(clicked));
}

/// A drive not plugged in at start and plugged in while the library is on
/// screen is read. Its files show without opening anything.
#[gpui::test]
fn regression_a_drive_plugged_in_while_browsing_is_read(cx: &mut TestAppContext) {
    let h = Harness::open(cx, true);
    let src = h._dir.0.join("Pictures");
    let away = h._dir.0.join("Unplugged");
    std::fs::rename(&src, &away).unwrap();
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.entries().is_empty()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    std::fs::rename(&away, &src).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while h.read(|r| r.base.lib.entries().is_empty()) && Instant::now() < deadline {
        h.update(|r, cx| {
            r.base.window.ticked(149);
            r.tick(cx);
        });
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 11, "the drive's files show");
}

/// A drive taken out of its fixed mount point leaves the empty folder, which
/// rosier does not read.
///
/// The drive's files thus stay in the library (with their stars and places) and
/// are not taken for gone, and the folder shows as missing. Watching afresh,
/// for another source, keeps it so.
#[gpui::test]
fn regression_an_empty_mount_point_is_not_read(cx: &mut TestAppContext) {
    use crate::library::SourceIssue;
    let mut h = Harness::open(cx, true);
    let (id, src) = h.read(|r| (r.base.lib.sources()[0].id, r.base.lib.sources()[0].path.clone()));
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.entries().len() == 11).then_some(())).is_some(),
        "loaded"
    );
    h.update(|r, _| r.base.ingest.watch().expect("the sources are watched").set_away(&src));
    // Taken out, the drive leaves an empty folder.
    let moved = src.with_file_name("OnTheDrive");
    std::fs::rename(&src, &moved).unwrap();
    std::fs::create_dir_all(&src).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let issue = h.wait_for(|r| r.base.lib.source_issues().get(&id).copied());
    assert_eq!(issue, Some(SourceIssue::Missing));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 11, "the drive's files are not taken for gone");
    let _ = std::fs::remove_dir_all(&moved);
}

/// A drive taken out and plugged in again while rosier runs is read and
/// watched again, and its files show without a restart.
#[gpui::test]
fn regression_a_drive_plugged_in_again_is_read(cx: &mut TestAppContext) {
    use crate::library::SourceIssue;
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                copy(&e.path(), &to.join(e.file_name()));
            } else {
                std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }
    let mut h = Harness::open(cx, true);
    let (id, src) = h.read(|r| (r.base.lib.sources()[0].id, r.base.lib.sources()[0].path.clone()));
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.entries().len() == 11).then_some(())).is_some(),
        "loaded"
    );
    let ready = h.read(|r| r.base.ingest.watch_ready()).expect("the sources are watched");
    assert!(ready.recv_blocking().is_err());
    let away = src.with_file_name("Unplugged");
    std::fs::rename(&src, &away).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let issue = h.wait_for(|r| r.base.lib.source_issues().get(&id).copied());
    assert_eq!(issue, Some(SourceIssue::Missing));
    // The rescan the watch asks for on the folder going away is done too.
    std::thread::sleep(Duration::from_secs(1));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    // Plugged in again, as the same files in a folder the old watch never saw.
    copy(&away, &src);
    let deadline = Instant::now() + Duration::from_secs(30);
    while h.read(|r| r.base.lib.source_issues().contains_key(&id)) && Instant::now() < deadline {
        h.update(|r, cx| {
            r.base.window.ticked(149);
            r.tick(cx);
        });
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.source_issues().is_empty()).then_some(())).is_some(),
        "back"
    );
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 11, "the drive's files show");
    // Watched again, so a new file shows without a rescan asked for.
    let ready = h.read(|r| r.base.ingest.watch_ready()).expect("the sources are watched");
    assert!(ready.recv_blocking().is_err());
    picture(&src.join("trip/new.jpg"), 32, 32, 7);
    assert!(h.wait_for(|r| r.base.lib.find(&src.join("trip/new.jpg"))).is_some(), "the new file shows");
}

/// A scan that ends while another is queued (files still being copied in) shows
/// what it found, so a library that keeps changing still updates.
#[gpui::test]
fn regression_a_scan_with_another_queued_still_shows_its_files(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.lib.entries().is_empty()).then_some(())).is_some(),
        "loaded"
    );
    picture(&src.join("trip/new.jpg"), 32, 32, 7);
    h.update(|r, cx| {
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
        // A change arrives during the scan; the scan it queues has not
        // run yet when this one ends.
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
        assert!(r.base.ingest.rescans_again());
        probe::hold_rescans(true);
    });
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert!(h.read(|r| r.base.lib.find(&src.join("trip/new.jpg")).is_some()), "the new file shows");
}

/// The names of the files pane 0 goes through.
pub(super) fn way_of(h: &mut Harness) -> Vec<String> {
    h.read(|r| {
        let name = |&i: &EntryIx| r.base.lib.path(i).unwrap().file_name().unwrap().to_string_lossy().into_owned();
        r.viewer.panes[0].items.iter().map(name).collect()
    })
}

/// Five pictures, the third opened from the library.
fn opened_from_the_library(cx: &mut TestAppContext, name: &str) -> (Harness, PathBuf) {
    let dir = TempDir::new(name);
    let src = dir.0.join("Pictures");
    for k in 1..=5u8 {
        picture(&src.join(format!("p{k}.png")), 20, 20, k);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let third = src.join("p3.png");
    let i = h.wait_for(|r| r.base.lib.find(&third).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.panes[0].listed));
    (h, src)
}

fn read_again(h: &mut Harness, files: usize) {
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.entries().len() == files).then_some(())).is_some()
    );
}

/// A pane opened from the library takes in a file that arrives, or is put
/// back, in the library's order. What it shows stays.
#[gpui::test]
fn a_new_file_joins_the_list_opened_from_the_library(cx: &mut TestAppContext) {
    let (mut h, src) = opened_from_the_library(cx, "joins-list");
    let on = |r: &Rosier| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf);
    picture(&src.join("p2b.png"), 20, 20, 9);
    picture(&src.join("p9.png"), 20, 20, 10);
    picture(&src.join("a.png"), 20, 20, 11);
    read_again(&mut h, 8);
    assert_eq!(way_of(&mut h), ["a.png", "p1.png", "p2.png", "p2b.png", "p3.png", "p4.png", "p5.png", "p9.png"]);
    assert_eq!(h.read(on), Some(src.join("p3.png")));
    // Taken away and put back under its name.
    std::fs::rename(src.join("p4.png"), h._dir.0.join("away")).unwrap();
    read_again(&mut h, 7);
    std::fs::rename(h._dir.0.join("away"), src.join("p4.png")).unwrap();
    read_again(&mut h, 8);
    h.keys("right");
    assert_eq!(h.read(on), Some(src.join("p4.png")));
}

/// Once the library lists something else, a pane goes on through its own list, with what is
/// new to that.
#[gpui::test]
fn a_new_file_joins_a_list_the_library_left(cx: &mut TestAppContext) {
    let (mut h, src) = opened_from_the_library(cx, "left-list");
    h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_text("p", cx)));
    let before = way_of(&mut h);
    h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_text("p1", cx)));
    picture(&src.join("p10.png"), 20, 20, 9);
    read_again(&mut h, 6);
    assert_eq!(way_of(&mut h), [before, vec!["p10.png".into()]].concat());
}

/// In a random order, a new file comes after the others, and in its place once
/// shuffle is off.
#[gpui::test]
fn a_new_file_comes_last_in_a_shuffled_list(cx: &mut TestAppContext) {
    let (mut h, src) = opened_from_the_library(cx, "shuffled-list");
    h.update(|r, _| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.order = PlayOrder::Shuffle;
        let q = &mut p.state_mut().list.queue;
        q.unshuffled = Some(q.items.clone());
        q.items.reverse();
    });
    picture(&src.join("p2b.png"), 20, 20, 9);
    read_again(&mut h, 6);
    assert_eq!(way_of(&mut h), ["p5.png", "p4.png", "p3.png", "p2.png", "p1.png", "p2b.png"]);
    let list = h.read(|r| {
        let name = |&i: &EntryIx| r.base.lib.path(i).unwrap().file_name().unwrap().to_string_lossy().into_owned();
        r.viewer.panes[0].unshuffled.as_ref().unwrap().iter().map(name).collect::<Vec<_>>()
    });
    assert_eq!(list, ["p1.png", "p2.png", "p2b.png", "p3.png", "p4.png", "p5.png"]);
}

/// A pane put away in a smaller split takes it in too.
#[gpui::test]
fn a_new_file_joins_the_list_of_a_pane_put_away(cx: &mut TestAppContext) {
    let (mut h, src) = opened_from_the_library(cx, "away-list");
    let i = h.read(|r| r.viewer.panes[0].current().unwrap());
    h.keys("2");
    h.update(|r, cx| {
        r.screens().browse(None, cx);
        r.play_in_pane(1, i, cx);
    });
    h.keys("1");
    assert_eq!(h.read(|r| r.viewer.panes.set_aside().len()), 1);
    picture(&src.join("p2b.png"), 20, 20, 9);
    read_again(&mut h, 6);
    h.keys("2");
    let lists = h.read(|r| r.viewer.panes.iter().map(|p| (p.listed, p.items.len())).collect::<Vec<_>>());
    assert_eq!(lists, [(true, 6), (true, 6)]);
}

/// The favorites opened stay favorites, also while the whole library listed the
/// same files.
#[gpui::test]
fn a_new_file_leaves_a_list_of_favorites_alone(cx: &mut TestAppContext) {
    let (mut h, src) = opened_from_the_library(cx, "favorites-list");
    h.update(|r, cx| {
        let all: Vec<_> = r.base.lib.entries().numbers().collect();
        for i in all {
            r.marker().toggle_favorite(On::test(), i, cx);
        }
        r.screens().browse(None, cx);
        r.set_scope(Scope::Favorites, cx);
        r.open(r.browser.tiles.shown()[0], cx);
        r.screens().browse(None, cx);
        r.set_scope(Scope::All, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].source.clone()), Some(crate::pane::PaneSource::Favorites));
    picture(&src.join("p9.png"), 20, 20, 9);
    read_again(&mut h, 6);
    assert_eq!(way_of(&mut h).len(), 5);
}

/// Under the filter by shape a new file joins once its shape is known.
#[gpui::test]
fn a_new_file_joins_a_filtered_list_with_its_shape(cx: &mut TestAppContext) {
    use crate::library::Orientation;
    let dir = TempDir::new("shapes-list");
    let src = dir.0.join("Pictures");
    for k in 1..=3u8 {
        picture(&src.join(format!("p{k}.png")), 40, 20, k);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.update(|r, cx| {
        r.browser.filter_orientation(Orientation::Wide);
        r.queues().read_shapes(cx);
    });
    assert!(h.wait_for(|r| (r.browser.tiles.shown().len() == 3).then_some(())).is_some());
    h.update(|r, cx| r.open(r.browser.tiles.shown()[0], cx));
    assert_eq!(way_of(&mut h).len(), 3);
    picture(&src.join("p2b.png"), 60, 20, 9);
    picture(&src.join("tall.png"), 20, 60, 9);
    read_again(&mut h, 5);
    assert!(h.wait_for(|r| (r.browser.tiles.shown().len() == 4).then_some(())).is_some());
    h.settle();
    assert_eq!(way_of(&mut h), ["p1.png", "p2.png", "p2b.png", "p3.png"]);
}

/// A file new to a list read as pages moves the pairs along, and the next step
/// shows no page again.
#[gpui::test]
fn a_new_file_moves_the_pairs_along(cx: &mut TestAppContext) {
    let (mut h, src) = opened_from_the_library(cx, "pairs-list");
    let two = rosier_media::book::Layout { spread: true, ..Default::default() };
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
            .set_layout(Some(two), cx);
    });
    let pair = |h: &mut Harness| {
        assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
        h.read(|r| {
            let name = |e: &rosier_media::media::Entry| e.path.file_name().unwrap().to_string_lossy().into_owned();
            r.viewer.panes[0].pages(&r.base.lib).view().unwrap().0.iter().map(name).collect::<Vec<_>>()
        })
    };
    let first = pair(&mut h);
    assert_eq!(first.len(), 2);
    picture(&src.join("a.png"), 20, 20, 9);
    read_again(&mut h, 6);
    let now = pair(&mut h);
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
    let next = pair(&mut h);
    assert!(next.iter().all(|name| !now.contains(name)), "{now:?}, then {next:?}");
}

/// A file hidden with Delete comes back behind the one it was behind, though
/// another joined the list before it meanwhile.
#[gpui::test]
fn a_hidden_file_comes_back_in_its_place_after_a_new_one(cx: &mut TestAppContext) {
    let (mut h, src) = opened_from_the_library(cx, "hidden-list");
    h.keys("delete");
    assert_eq!(way_of(&mut h), ["p1.png", "p2.png", "p4.png", "p5.png"]);
    picture(&src.join("a.png"), 20, 20, 9);
    picture(&src.join("p4b.png"), 20, 20, 10);
    read_again(&mut h, 7);
    assert_eq!(way_of(&mut h), ["a.png", "p1.png", "p2.png", "p4.png", "p4b.png", "p5.png"]);
    h.keys("ctrl-z");
    assert_eq!(way_of(&mut h), ["a.png", "p1.png", "p2.png", "p3.png", "p4.png", "p4b.png", "p5.png"]);
}

/// A folder that another rosier hides, or shows again, is so here once the folders are read again,
/// though nothing in them changed.
#[gpui::test]
fn a_folder_hidden_in_another_rosier_is_hidden_here(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    let all = h.read(|r| r.base.lib.entries().len());
    let pngs = h.read(|r| r.base.lib.sources()[0].path.join("pngs"));
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    for (hidden, files) in [(true, all - 3), (false, all)] {
        crate::db::set_excluded(&conn, &pngs, hidden).unwrap();
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        assert!(h.wait_for(|r| (r.base.lib.entries().len() == files).then_some(())).is_some(), "{hidden}");
        assert_eq!(h.read(|r| r.base.lib.excluded().len()), usize::from(hidden));
    }
}

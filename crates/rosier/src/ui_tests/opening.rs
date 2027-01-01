//! Files and folders given to rosier on the command line, dropped, or picked.

use super::rescan::way_of;
use super::*;
use crate::entries::nr;

/// Double-clicking a photo (rosier started with the file) opens that photo, not
/// the library, with the other files of its folder to step through.
///
/// It is only looked at. The library takes nothing in, and after quitting
/// nothing of it is left.
#[gpui::test]
fn a_file_on_the_command_line_opens_in_the_viewer_without_joining_the_library(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    let file = src.join("trip/img_3.jpg");
    let mut h = Harness::open_in(cx, dir, vec![file.clone()]);
    assert!(h.wait_frame(0), "the photo is shown");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(file.canonicalize().unwrap()));
    // The pane goes through the photo's own folder, not its subfolders.
    assert!(h.wait_for(|r| (r.viewer.panes[0].items.len() == 6).then_some(())).is_some(), "the folder is queued");
    h.keys("right");
    let next = h.read(|r| r.viewer.panes[0].current());
    assert_eq!(h.name(next), "img_4.jpg");
    // Stars given while looking are not kept either.
    h.update(|r, cx| {
        let i = r.viewer.panes[0].current().unwrap();
        r.browser.set_rating(On::test(), &mut r.base, i, 5, cx);
    });
    assert_eq!(h.read(|r| r.base.lib.sources().len()), 0, "the folder is not a library folder");
    assert_eq!(db_rows(&mut h), (Vec::new(), 0), "nothing is written to the library");
    // Back from the viewer, the empty library asks for folders.
    h.keys("escape");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Onboarding);
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Onboarding, "the next start has nothing of it");
    assert_eq!(db_rows(&mut h), (Vec::new(), 0));
}

/// rosier started again with a photo from a library that is already indexed
/// shows the photo, with its whole folder around it.
#[gpui::test]
fn a_file_on_the_command_line_opens_in_an_indexed_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    let dir = h.close();
    let mut h = Harness::open_in(cx, dir, vec![file.clone()]);
    assert!(h.wait_frame(0), "the photo is shown");
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(file));
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 11, "the whole library is read");
    h.keys("left");
    let prev = h.read(|r| r.viewer.panes[0].current());
    assert_eq!(h.name(prev), "img_0.jpg");
}

/// A photo from outside the library, opened while the library has other
/// folders, shows with its folder, and the library stays as it was.
#[gpui::test]
fn a_file_outside_the_library_is_looked_at_without_joining_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let before = db_rows(&mut h);
    let elsewhere = h._dir.0.join("Downloads");
    for i in 0..3u8 {
        picture(&elsewhere.join(format!("dl_{i}.png")), 20, 20, i);
    }
    picture(&elsewhere.join("sub/deeper.png"), 20, 20, 9);
    let dir = h.close();
    let file = dir.0.join("Downloads/dl_1.png");
    let mut h = Harness::open_in(cx, dir, vec![file.clone()]);
    assert!(h.wait_frame(0), "the photo is shown");
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].items.len() == 3 && !r.base.ingest.is_reading()).then_some(())).is_some()
    );
    assert_eq!(h.read(|r| r.base.lib.sources().len()), 1);
    h.keys("escape");
    assert_eq!(
        h.read(|r| (r.base.nav.screen(), r.browser.tiles.shown().len())),
        (Screen::Browse, 11),
        "the library lists its own files"
    );
    assert_eq!(h.read(|r| r.base.lib.side_folders().iter().map(Vec::len).sum::<usize>()), 3, "the sidebar too");
    assert_eq!(db_rows(&mut h), before);
    // Added to the library after all, the folder's files are the library's
    // and the viewer stays on the photo.
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&elsewhere),
            None,
            cx,
        );
    });
    let added = h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(()));
    assert!(added.is_some(), "the dropped folder joins the library");
    assert_eq!(db_rows(&mut h).1, before.1 + 4);
    let shown = h.read(|r| r.viewer.panes[0].current().map(|i| r.base.lib.entries()[i].clone()));
    let shown = shown.expect("the pane keeps its photo");
    assert_eq!(shown.path, file.canonicalize().unwrap());
    assert!(shown.id > 0, "and it is the library's file now");
}

/// Files from two folders outside the library dropped on two panes stay side by
/// side. Stars given to one stay when the library reads itself again (a folder
/// added meanwhile).
#[gpui::test]
fn two_folders_looked_at_stay_side_by_side(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = (h._dir.0.join("A/one.png"), h._dir.0.join("B/two.png"));
    picture(&a, 20, 20, 1);
    picture(&b, 20, 20, 2);
    let shown =
        |r: &Rosier, ix: usize| r.viewer.panes[ix].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&a),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    h.keys("2");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&b),
            Some(1),
            cx,
        );
    });
    assert!(h.wait_frame(1));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    assert_eq!(h.read(|r| shown(r, 0)), Some(a.canonicalize().unwrap()), "pane 1 keeps the first folder's file");
    assert_eq!(h.read(|r| shown(r, 1)), Some(b.canonicalize().unwrap()));
    h.update(|r, cx| {
        let i = r.viewer.panes[0].current().unwrap();
        r.browser.set_rating(On::test(), &mut r.base, i, 4, cx);
    });
    let other = h._dir.0.join("More");
    picture(&other.join("x.png"), 20, 20, 3);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&other),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(h.read(|r| shown(r, 0)), Some(a.canonicalize().unwrap()));
    assert_eq!(
        h.read(|r| r.viewer.panes[0].current().map(|i| r.base.lib.rating(i))),
        Some(4),
        "its stars stay while rosier runs"
    );
}

/// rosier started on a file from outside the library leaves the session before
/// it. After a run that left a library photo open, the next ordinary start
/// opens that photo again, as if the file had never been looked at.
#[gpui::test]
fn a_file_looked_at_leaves_the_session_before_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let photo = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    let dir = h.close();
    let outside = dir.0.join("Downloads/dl.png");
    picture(&outside, 20, 20, 1);
    let mut h = Harness::open_in(cx, dir, vec![outside]);
    assert!(h.wait_frame(0));
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0), "the library photo opens again");
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(photo));
}

/// The number of panes chosen while a file from outside the library is open is
/// there at the next start, with such a file or without. Not changed, the panes
/// from before are.
#[gpui::test]
fn the_panes_chosen_over_a_file_looked_at_are_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let photo = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    h.keys("4");
    assert_eq!(h.read(|r| r.viewer.panes.len()), 4);
    let file = h._dir.0.join("Downloads/a.png");
    picture(&file, 20, 20, 1);
    let started = |h: Harness, cx: &mut TestAppContext| {
        let mut h = Harness::open_in(cx, h.close(), vec![file.clone()]);
        assert!(
            h.wait_for(|r| (!r.base.ingest.is_reading() && r.viewer.panes.iter().any(|p| p.screen.frame.is_some()))
                .then_some(()))
                .is_some()
        );
        h
    };
    let h = started(h, cx);
    let mut h = started(h, cx);
    assert_eq!(h.read(|r| r.viewer.panes.len()), 4, "left as they were");
    h.keys("1");
    let mut h = started(h, cx);
    assert_eq!(h.read(|r| r.viewer.panes.len()), 1);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.viewer.panes.len()), 1);
}

/// Of four panes the last is kept, over which a file from outside is open. What
/// it showed before comes back at the next start, however often the session was
/// saved meanwhile.
#[gpui::test]
fn the_pane_kept_over_a_file_looked_at_keeps_what_it_had(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let photo = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("4");
    h.update(|r, cx| r.play_in_pane(3, i, cx));
    assert!(h.wait_frame(3));
    h.update(|r, _| r.save_session());
    let file = h._dir.0.join("Downloads/a.png");
    picture(&file, 20, 20, 1);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            Some(3),
            cx,
        );
    });
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.base.ingest.looking_at(&r.base.lib, &r.viewer.panes[3]))
        .then_some(()))
            .is_some()
    );
    h.keys("1");
    for _ in 0..3 {
        h.update(|r, _| r.save_session());
    }
    let mut h = h.restart(cx);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.viewer.panes[0].current().is_some())
        .then_some(()))
            .is_some()
    );
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!((h.read(|r| r.viewer.panes.len()), shown), (1, Some(photo)));
}

/// With a file from outside in one pane, what is opened in the others is still
/// there at the next start.
#[gpui::test]
fn the_other_panes_are_kept_beside_a_file_looked_at(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let at = |h: &mut Harness, name: &str| {
        let path = trip.join(name);
        h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap()
    };
    let first = at(&mut h, "img_1.jpg");
    h.keys("4");
    h.update(|r, cx| {
        r.play_in_pane(0, first, cx);
        r.play_in_pane(1, first, cx);
    });
    h.update(|r, _| r.save_session());
    // Started again, the panes are as many as before without being chosen.
    let mut h = h.restart(cx);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.viewer.panes[0].current().is_some())
        .then_some(()))
            .is_some()
    );
    let file = h._dir.0.join("Downloads/a.png");
    picture(&file, 20, 20, 1);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            Some(0),
            cx,
        );
    });
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.base.ingest.looking_at(&r.base.lib, &r.viewer.panes[0]))
        .then_some(()))
            .is_some()
    );
    let second = at(&mut h, "img_2.jpg");
    h.update(|r, cx| r.play_in_pane(1, second, cx));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.viewer.panes[0].current().is_some())
        .then_some(()))
            .is_some()
    );
    let shown = h.read(|r| -> Vec<Option<PathBuf>> {
        r.viewer.panes.iter().map(|p| p.current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf)).collect()
    });
    assert_eq!(shown, [Some(trip.join("img_1.jpg")), Some(trip.join("img_2.jpg")), None, None]);
}

/// Two panes, and rosier started with a file from outside in the first. The
/// second one is empty then, and what both showed is there at the next start.
#[gpui::test]
fn both_panes_are_kept_when_started_with_a_file_to_look_at(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    h.keys("2");
    for (ix, name) in ["img_1.jpg", "img_2.jpg"].into_iter().enumerate() {
        let path = trip.join(name);
        let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
        h.update(|r, cx| r.play_in_pane(ix, i, cx));
    }
    h.update(|r, cx| r.screens().browse(None, cx));
    h.update(|r, _| r.save_session());
    let file = h._dir.0.join("Downloads/a.png");
    picture(&file, 20, 20, 1);
    let mut h = Harness::open_in(cx, h.close(), vec![file]);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && r.viewer.panes.iter().any(|p| r.base.ingest.looking_at(&r.base.lib, p)))
        .then_some(()))
            .is_some()
    );
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.viewer.panes[0].current().is_some()).then_some(())).is_some()
    );
    let shown = h.read(|r| -> Vec<Option<PathBuf>> {
        r.viewer.panes.iter().map(|p| p.current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf)).collect()
    });
    assert_eq!(shown, [Some(trip.join("img_1.jpg")), Some(trip.join("img_2.jpg"))]);
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse, "as rosier was left before the file");
}

/// Left from the library, rosier starts in it, also with a file from outside
/// in one pane and a photo of the library in the other.
#[gpui::test]
fn the_library_comes_back_beside_a_file_looked_at(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let photo = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.keys("2");
    let file = h._dir.0.join("Downloads/a.png");
    picture(&file, 20, 20, 1);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            Some(0),
            cx,
        );
    });
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.base.ingest.looking_at(&r.base.lib, &r.viewer.panes[0]))
        .then_some(()))
            .is_some()
    );
    let i = h.read(|r| r.base.lib.find(&photo)).unwrap_or(i);
    h.update(|r, cx| r.play_in_pane(1, i, cx));
    h.update(|r, _| r.save_session());
    h.update(|r, cx| r.screens().browse(None, cx));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.viewer.panes[1].current().is_some())
        .then_some(()))
            .is_some()
    );
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
}

/// A folder looked at, then added to the library and scanned, leaves no copy.
/// Its files are the library's only, so one deleted afterwards is gone from the
/// lists, not kept by the copy made when it was looked at.
#[gpui::test]
fn a_folder_looked_at_and_added_leaves_no_copy(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h._dir.0.join("Trip");
    picture(&trip.join("Day/a.png"), 20, 20, 1);
    let file = trip.join("Day/a.png");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&trip),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    let canon = file.canonicalize().unwrap();
    std::fs::remove_file(&file).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let gone = h.wait_for(|r| {
        (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops() && r.base.lib.find(&canon).is_none())
            .then_some(())
    });
    let left: Vec<i64> =
        h.read(|r| r.base.lib.entries().iter().filter(|e| e.path.ends_with("Day/a.png")).map(|e| e.id).collect());
    assert!(gone.is_some(), "the deleted file is still listed: {left:?}");
}

/// A file made in a folder already looked at opens when it is dropped, as the
/// folder is read again for it.
#[gpui::test]
fn a_new_file_in_a_folder_looked_at_opens(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = (h._dir.0.join("Downloads/a.png"), h._dir.0.join("Downloads/b.png"));
    picture(&a, 20, 20, 1);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&a),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    picture(&b, 20, 20, 2);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&b),
            None,
            cx,
        );
    });
    let b = b.canonicalize().unwrap();
    let shown = h.wait_for(|r| {
        let cur = r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i));
        (cur == Some(b.as_path()) && r.viewer.panes[0].items.len() == 2).then_some(())
    });
    assert!(shown.is_some(), "the new file opens with its folder");
}

/// Two files opened one after the other from a folder both stay when the read for the first
/// ends last.
#[gpui::test]
fn a_file_opened_later_outlives_an_earlier_read(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    let out = h._dir.0.canonicalize().unwrap().join("Downloads");
    let (a, b) = (out.join("a.png"), out.join("b.png"));
    picture(&a, 20, 20, 1);
    let (open, gate) = async_channel::bounded::<()>(1);
    let before = probe::at_gate("library").0;
    h.update(|r, cx| {
        probe::close_gate("library", gate);
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&a),
            None,
            cx,
        );
    });
    let shows = |r: &Rosier, file: &Path| {
        (r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)) == Some(file)).then_some(())
    };
    // The read is over, and what it found waits.
    assert!(h.wait_for(|_| (probe::at_gate("library").0 > before).then_some(())).is_some());
    picture(&b, 20, 20, 2);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&b),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| shows(r, &b)).is_some());
    drop(open);
    h.settle();
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    h.settle();
    assert!(h.read(|r| shows(r, &b).is_some()), "the pane went back");
    assert!(h.read(|r| r.base.lib.find(&a).is_some() && r.base.lib.find(&b).is_some()));
}

/// A library tile opened after a file was dropped from outside, but before the
/// dropped file's folder is read, stays.
#[gpui::test]
fn a_tile_opened_after_a_drop_is_not_replaced_by_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let outside = h._dir.0.join("Downloads/dl.png");
    picture(&outside, 20, 20, 1);
    let tile = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&tile).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.cx.update(|_, cx| {
        h.view.update(cx, |r, cx| {
            r.viewer.dropped(
                r.base.record.private(),
                &mut r.base.input,
                &mut r.base.ingest,
                std::slice::from_ref(&outside),
                None,
                cx,
            );
            r.open(i, cx);
        });
    });
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    assert!(h.wait_frame(0));
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(tile));
}

/// The picture the player was left at, chosen again after a drop, is not replaced by what was
/// dropped.
#[gpui::test]
fn the_tile_left_at_opened_after_a_drop_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let outside = h._dir.0.join("Downloads/dl.png");
    picture(&outside, 20, 20, 1);
    let tile = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&tile).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    h.keys("escape");
    assert!(h.read(|r| r.base.nav.in_library()));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&outside),
            None,
            cx,
        );
        r.open(i, cx);
    });
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    assert!(h.wait_frame(0));
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(tile));
}

/// A file rosier does not open, dropped after a picture, leaves that to open. A file given by the
/// system opens in the pane that had the keys, whichever has them once the disk answers.
#[gpui::test]
fn a_drop_opens_whatever_happens_before_the_disk_answers(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let out = h._dir.0.canonicalize().unwrap();
    let (a, b, notes) = (out.join("A/a.png"), out.join("B/b.png"), out.join("notes.txt"));
    picture(&a, 20, 20, 1);
    picture(&b, 20, 20, 1);
    std::fs::write(&notes, "x").unwrap();
    let shows = |r: &Rosier, ix: usize, file: &Path| {
        (r.viewer.panes[ix].current().and_then(|i| r.base.lib.path(i)) == Some(file)).then_some(())
    };
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&a),
            Some(0),
            cx,
        );
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&notes),
            Some(0),
            cx,
        );
    });
    assert!(h.wait_for(|r| shows(r, 0, &a)).is_some());
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.viewer.panes.focus(0);
        r.viewer.open_given(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&b),
            cx,
        );
        r.viewer.panes.focus(1);
    });
    assert!(h.wait_for(|r| shows(r, 0, &b)).is_some());
    assert!(h.read(|r| shows(r, 1, &b).is_none()));
}

/// Dropped one after the other on the same pane, the last one stays, and dropped on two panes
/// both open. A folder dropped before a tile was opened joins the library behind it.
#[gpui::test]
fn drops_come_in_the_order_they_were_made(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let out = |h: &Harness, name: &str| h._dir.0.canonicalize().unwrap().join(name);
    for name in ["A/a.png", "B/b.png", "C/c.png"] {
        picture(&out(&h, name), 20, 20, 1);
    }
    let shown = |h: &mut Harness, ix: usize| {
        h.read(|r| r.viewer.panes[ix].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf))
    };
    let (a, b) = (out(&h, "A/a.png"), out(&h, "B/b.png"));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&a),
            None,
            cx,
        );
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&b),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    assert!(h.wait_frame(0));
    assert_eq!(shown(&mut h, 0), Some(b.clone()));
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&b),
            Some(0),
            cx,
        );
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&a),
            Some(1),
            cx,
        );
    });
    let both = |r: &Rosier| {
        let on = |ix: usize| r.viewer.panes[ix].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf);
        (on(0) == Some(b.clone())
            && on(1) == Some(a.clone())
            && !r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops())
        .then_some(())
    };
    assert!(h.wait_for(both).is_some(), "{:?}", (shown(&mut h, 0), shown(&mut h, 1)));
    let folder = out(&h, "C");
    let tile = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_2.jpg")).unwrap());
    h.update(|r, cx| {
        r.set_split(1, cx);
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&folder),
            None,
            cx,
        );
        r.open(tile, cx);
    });
    assert!(h.wait_for(|r| r.base.lib.find(&folder.join("c.png")).filter(|_| !r.base.ingest.is_reading())).is_some());
    assert!(h.read(|r| r.base.nav.in_player() && r.base.lib.is_source(&folder)));
}

/// A library file dropped on the same pane while a file dropped from outside is
/// read stays.
#[gpui::test]
fn a_second_drop_on_a_pane_is_not_replaced_by_the_first(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let outside = h._dir.0.join("Downloads/dl.png");
    picture(&outside, 20, 20, 1);
    let tile = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    assert!(h.wait_for(|r| r.base.lib.find(&tile).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.cx.update(|_, cx| {
        h.view.update(cx, |r, cx| {
            r.viewer.dropped(
                r.base.record.private(),
                &mut r.base.input,
                &mut r.base.ingest,
                std::slice::from_ref(&outside),
                Some(0),
                cx,
            );
            r.viewer.dropped(
                r.base.record.private(),
                &mut r.base.input,
                &mut r.base.ingest,
                std::slice::from_ref(&tile),
                Some(0),
                cx,
            );
        });
    });
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    assert!(h.wait_frame(0));
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(tile));
}

/// Of folders looked at one after another in the same pane only the one it
/// shows is kept, not every folder ever opened.
#[gpui::test]
fn folders_looked_at_and_left_are_let_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    for k in 0..3u8 {
        let file = h._dir.0.join(format!("Out{k}/f.png"));
        picture(&file, 20, 20, k);
        h.update(|r, cx| {
            r.viewer.dropped(
                r.base.record.private(),
                &mut r.base.input,
                &mut r.base.ingest,
                std::slice::from_ref(&file),
                Some(0),
                cx,
            );
        });
        let file = file.canonicalize().unwrap();
        assert!(
            h.wait_for(|r| (r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)) == Some(file.as_path()))
                .then_some(()))
                .is_some()
        );
    }
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    let looked = h.read(|r| r.base.lib.entries().iter().filter(|e| !crate::library::kept(e.id)).count());
    assert_eq!(looked, 1, "only the folder on screen is kept");
}

#[gpui::test]
fn onboarding_adds_the_picked_folders(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Onboarding);
    let src = library(&h._dir.0);
    h.update(|r, cx| r.folders_picked(vec![src.clone(), src.clone()], r.base.record.private().origin(), cx));
    assert_eq!(h.read(|r| r.base.ingest.picked_folders().len()), 1, "the same folder is listed once");
    // The other keys do nothing on the first screen, and the shortcut sheet
    // says so: Enter and full screen only.
    h.keys("right 2 ctrl-enter");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Onboarding);
    assert_eq!(h.read(|r| r.help_groups().iter().map(|(_, rows)| rows.len()).sum::<usize>()), 2);
    // Enter presses "Open" once a folder is listed.
    h.keys("enter");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 11);
}

#[gpui::test]
fn a_click_on_the_drop_area_opens_the_folder_picker(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Onboarding);
    // Down the middle of the window only the drop area takes a click. The
    // buttons sit at the sides, and the words above it are not buttons.
    // The clicks start below the title bar that rosier draws on macOS and
    // Windows, where a press moves the window.
    let size = h.cx.update(|window, _| window.viewport_size());
    let x = size.width / 2.0;
    let mut y = px(h.read(|r| r.base.window.titlebar_h()) + 4.0);
    while y < size.height && !h.cx.did_prompt_for_paths() {
        h.cx.simulate_click(point(x, y), Modifiers::none());
        h.settle();
        y += px(12.0);
    }
    assert!(h.cx.did_prompt_for_paths(), "no click down the middle opened the folder picker");
    let src = library(&h._dir.0);
    let picked = src.clone();
    h.cx.simulate_path_prompt_response(move |_| Some(vec![picked]));
    h.settle();
    assert_eq!(h.read(|r| r.base.ingest.picked_folders().to_vec()), vec![src]);
}

#[gpui::test]
fn onboarding_takes_dropped_folders_and_files(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let src = library(&h._dir.0);
    let other = h._dir.0.join("Other/pic.png");
    picture(&other, 16, 16, 2);
    // The first screen takes folders only. A dropped picture does not bring
    // its folder, and what does not exist is ignored.
    let dropped = [src.clone(), other, h._dir.0.join("missing")];
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &dropped, None, cx);
    });
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Onboarding, "nothing opens before Open is pressed");
    assert_eq!(h.read(|r| r.base.ingest.picked_folders().to_vec()), vec![src.clone()]);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&src),
            None,
            cx,
        );
    });
    assert_eq!(h.read(|r| r.base.ingest.picked_folders().len()), 1, "dropped again: listed once");
    // Two more folders dropped at once are both listed, each once.
    let (third, fourth) = (h._dir.0.join("Third"), h._dir.0.join("Fourth"));
    picture(&third.join("a.png"), 16, 16, 3);
    picture(&fourth.join("b.png"), 16, 16, 4);
    let more = [third.clone(), fourth.clone(), third.clone()];
    h.update(|r, cx| r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &more, None, cx));
    assert_eq!(h.read(|r| r.base.ingest.picked_folders().to_vec()), vec![src.clone(), third, fourth]);
    h.update(|r, cx| r.finish_folder_step(cx));
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 13);
}

/// A picture in a hidden folder of the library (.thumbs) opened from the file
/// manager is only looked at, as one outside the library is.
///
/// The library's scan leaves hidden folders out, so put in the library it was
/// gone again after the scan, and the viewer moved off it.
#[gpui::test]
fn a_file_in_a_hidden_folder_of_the_library_is_looked_at(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    let hidden = src.join(".thumbs/x.png");
    picture(&hidden, 20, 20, 5);
    let mut h = Harness::open_in(cx, dir, vec![src, hidden.clone()]);
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    h.settle();
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(hidden.canonicalize().unwrap()), "still shown after the scan");
}

/// A picture saved into a library folder a moment ago, dropped before the
/// library has seen it, opens at once, as one given on the command line does.
///
/// It waited for a rescan, which a drive without file events (a NAS) never
/// sends.
#[gpui::test]
fn a_new_file_in_a_library_folder_opens_when_dropped(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && !r.base.lib.entries().is_empty())
        .then_some(()))
            .is_some()
    );
    probe::hold_rescans(true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let new = root.join("trip/new.png");
    picture(&new, 24, 24, 3);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&new),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0), "it opens without a rescan");
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(new));
}

/// Settings changed while a file from outside the library is shown are saved,
/// and the panes from before stay for the next start.
///
/// Before, a run started from such a file saved nothing, and the light scheme
/// or tile size chosen in it was lost.
#[gpui::test]
fn settings_changed_while_a_file_from_outside_shows_are_saved(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let before =
        h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf)).unwrap();
    h.update(|r, _| r.save_session());
    let outside = h._dir.0.join("elsewhere/x.png");
    picture(&outside, 20, 20, 5);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&outside),
            None,
            cx,
        );
    });
    assert!(
        h.wait_for(|r| r.viewer.panes.iter().any(|p| r.base.ingest.looking_at(&r.base.lib, p)).then_some(())).is_some()
    );
    h.update(|r, _| r.base.window.choose_scheme(Some(true)));
    h.update(|r, _| r.save_session());
    let session = h.read(|r| r.base.home.session());
    let text = std::fs::read_to_string(&session).unwrap();
    assert!(text.lines().any(|l| l == "scheme light"), "{text}");
    assert!(text.contains(&*before.to_string_lossy()), "the pane from before stays: {text}");
    assert!(!text.contains("elsewhere"), "{text}");
}

/// A hidden file opened from outside (a file manager) still opens, with
/// the rest of its folder.
#[gpui::test]
fn a_hidden_file_opened_from_outside_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let pic = root.join("trip/img_2.jpg");
    let i = h.read(|r| r.base.lib.find(&pic).unwrap());
    h.update(|r, cx| r.marker().toggle_hidden(i, cx));
    // Gone from the lists once the grid has changed list.
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&pic),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(i));
    assert!(h.read(|r| r.viewer.panes[0].items.len()) > 1, "with its folder");
}

/// A file dropped on what lies over a pane goes to the pane, and the side
/// buttons of the mouse work there too.
#[gpui::test]
fn drops_and_side_buttons_work_over_the_filmstrip(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let strip = over_the_strip(&mut h);
    h.cx.simulate_mouse_move(point(strip.x, strip.y - px(200.0)), None, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_move(strip, None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.strip().x.is_some()), "over the strip");
    let first = h.read(|r| r.viewer.panes[0].current());
    let (button, modifiers) = (gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward), Modifiers::none());
    h.cx.simulate_event(gpui::MouseDownEvent {
        button,
        position: strip,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    h.cx.simulate_event(gpui::MouseUpEvent { button, position: strip, modifiers, click_count: 1 });
    h.settle();
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), first, "the side button");
    let other = h.read(|r| r.base.lib.path(*r.viewer.panes[0].items.last().unwrap()).unwrap().to_path_buf());
    let strip = over_the_strip(&mut h);
    h.cx.simulate_mouse_move(strip, None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.strip().x.is_some()), "over the strip again");
    let shows = |r: &Rosier| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)) == Some(other.as_path());
    assert!(!h.read(shows));
    let paths = gpui::ExternalPaths(vec![other.clone()].into());
    h.cx.simulate_event(gpui::FileDropEvent::Entered { position: strip, paths });
    h.settle();
    h.cx.simulate_event(gpui::FileDropEvent::Submit { position: strip });
    assert!(h.wait_for(|r| shows(r).then_some(())).is_some(), "the file dropped");
}

#[gpui::test]
fn dropped_files_and_folders_open(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    // A folder already in the library is shown in the grid.
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &[src.join("trip")], None, cx);
    });
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.browser.tiles.shown().len())), (Screen::Browse, 7));
    // A picture in the library plays at once, in the pane it was dropped on.
    h.keys("2");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[src.join("pngs/shot_2.png")],
            Some(1),
            cx,
        );
    });
    assert!(h.wait_frame(1));
    let cur = h.read(|r| r.viewer.panes[1].current());
    assert_eq!(h.name(cur), "shot_2.png");
    // A picture from elsewhere plays with its folder, which stays out of
    // the library.
    let elsewhere = h._dir.0.join("Downloads/new.png");
    picture(&elsewhere, 20, 20, 1);
    std::fs::write(h._dir.0.join("Downloads/notes.txt"), b"x").unwrap();
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&elsewhere),
            None,
            cx,
        );
    });
    let mut played = false;
    for _ in 0..200 {
        h.settle();
        let cur = h.read(|r| r.viewer.panes[r.viewer.panes.focused()].current());
        if h.name(cur) == "new.png" {
            played = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(played, "the dropped picture did not play");
    assert_eq!(h.read(|r| r.base.lib.sources().len()), 1);
    // Anything else is ignored.
    let before = h.read(|r| r.base.lib.sources().len());
    let others = [PathBuf::from("/no/such/file.jpg"), h._dir.0.join("Downloads/notes.txt")];
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &others, None, cx);
    });
    assert_eq!(h.read(|r| r.base.lib.sources().len()), before);
}

#[gpui::test]
fn glass_backdrop_tracks_resize_without_another_frame(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let before = h.read(|r| r.viewer.panes[0].screen.glass.as_ref().unwrap().id);
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    assert!(
        h.wait_for(|r| {
            let p = &r.viewer.panes[0];
            let image = p.screen.glass.as_ref()?;
            (image.id != before && i32::from(image.size(0).width) == 1803 && i32::from(image.size(0).height) == 137)
                .then_some(())
        })
        .is_some(),
        "the 2x test display needs a new backdrop even for a still frame"
    );
    let stable = h.read(|r| r.viewer.panes[0].screen.glass.as_ref().unwrap().id);
    h.settle();
    assert_eq!(
        h.read(|r| r.viewer.panes[0].screen.glass.as_ref().unwrap().id),
        stable,
        "ordinary draws reuse the upload"
    );
}

#[gpui::test]
fn ambient_backdrop_tracks_resize_without_a_new_selection(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // The 2x harness makes 512px tiles, while ambient uses the 320px
    // disk cache. Seed that cache explicitly for this selection.
    let (i, entry) = h.read(|r| {
        r.base
            .lib
            .entries()
            .iter()
            .enumerate()
            .find(|(_, e)| e.path.extension().is_some_and(|e| e == "png"))
            .map(|(i, e)| (i, e.clone()))
            .unwrap()
    });
    crate::thumb::make(&entry, crate::thumb::SQUARE_PX).unwrap();
    h.update(|r, cx| {
        r.browser.tiles.start_on(Some(nr(i)));
        cx.notify();
    });
    let before = h.wait_for(|r| r.base.window.backdrop_image().as_ref().map(|a| a.id)).expect("selection backdrop");
    let selected = h.read(|r| r.browser.tiles.selected());
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    // The backdrop covers the library under the title bar (drawn by rosier
    // on some platforms), at the 2x test scale.
    let titlebar = h.read(|r| r.base.window.titlebar_h());
    let want = rosier_media::glass::target_size((901.0 * 2.0, (701.0 - titlebar) * 2.0), (4096, 4096));
    assert!(
        h.wait_for(|r| {
            let image = r.base.window.backdrop_image()?;
            let size = image.size(0);
            (image.id != before && (i32::from(size.width) as u32, i32::from(size.height) as u32) == want).then_some(())
        })
        .is_some(),
        "the library's backdrop must be expanded again after resizing"
    );
    assert_eq!(h.read(|r| r.browser.tiles.selected()), selected);
    let stable = h.read(|r| r.base.window.backdrop_image().as_ref().unwrap().id);
    h.settle();
    assert_eq!(
        h.read(|r| r.base.window.backdrop_image().as_ref().unwrap().id),
        stable,
        "ordinary draws reuse the upload"
    );
    // Written over in its place, it has the backdrop of what it is now.
    picture(&entry.path, 77, 55, 200);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let of_now = |r: &Rosier| r.base.window.backdrop_image().as_ref().map(|a| a.id).filter(|&id| id != stable);
    assert!(h.wait_for(of_now).is_some(), "the backdrop of the picture before");
    assert_eq!(h.read(|r| r.browser.tiles.selected()), selected);
}

/// A picture double-clicked in a folder read as a column shows in it once that is known.
#[gpui::test]
fn a_picture_given_at_the_start_shows_as_its_folder_is_read(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&file).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    let column = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: true };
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
            .set_layout(Some(column), cx);
    });
    h.settle();
    let dir = h.close();
    let db_path = dir.0.join("data/rosier.db");
    let args = vec![file.clone()];
    let early = crate::viewer::Early::start(&args, &db_path);
    let window = cx.add_window(|_, cx| Rosier::new(db_path, args, early, cx));
    let view = window.root(cx).unwrap();
    let mut h = Harness { view, cx: VisualTestContext::from_window(window.into(), cx), _dir: dir };
    let read = |r: &Rosier| {
        (!r.base.ingest.is_reading() && r.base.ingest.is_loaded() && r.viewer.panes.in_column(&r.base.lib, 0))
            .then_some(())
    };
    assert!(h.wait_for(read).is_some(), "{:?}", h.read(|r| r.viewer.panes[0].reading.layout));
    let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(file));
}

/// A picture rosier is started on is in its pane from the first frame,
/// before the database or its folder is read. The rest of the folder comes
/// around it after, and a file of the library keeps its stars.
#[gpui::test]
fn a_picture_given_at_the_start_waits_for_no_list(cx: &mut TestAppContext) {
    for outside in [true, false] {
        let mut h = Harness::open(cx, true);
        let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
        let folder = if outside { h._dir.0.join("Downloads") } else { trip };
        if outside {
            for k in 1..=3 {
                picture(&folder.join(format!("img_{k}.jpg")), 40, 30, k);
            }
        }
        let file = folder.canonicalize().unwrap().join("img_2.jpg");
        if let Some(i) = h.wait_for(|r| (!r.base.ingest.is_reading()).then(|| r.base.lib.find(&file))).unwrap() {
            h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, i, 4, cx));
        }
        h.settle();
        let dir = h.close();
        let db_path = dir.0.join("data/rosier.db");
        let args = vec![file.clone()];
        let early = crate::viewer::Early::start(&args, &db_path);
        let mut at_once = None;
        let window = cx.add_window(|_, cx| {
            let r = Rosier::new(db_path, args, early, cx);
            at_once = Some((
                r.base.nav.screen(),
                r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf),
            ));
            r
        });
        assert_eq!(at_once, Some((Screen::Split, Some(file.clone()))), "outside {outside}");
        let view = window.root(cx).unwrap();
        let mut h = Harness { view, cx: VisualTestContext::from_window(window.into(), cx), _dir: dir };
        // Marked before the library is read, it keeps that.
        h.update(|r, cx| {
            let i = r.viewer.panes[0].current().unwrap();
            assert!(!r.base.ingest.is_loaded() && !crate::library::kept(r.base.lib.entries()[i].id));
            r.browser.set_rating(On::test(), &mut r.base, i, 5, cx);
            r.marker().toggle_favorite(On::test(), i, cx);
        });
        assert!(h.wait_frame(0));
        let around = h.wait_for(|r| {
            (!r.base.ingest.is_reading() && r.base.ingest.is_loaded() && r.viewer.panes[0].items.len() >= 3)
                .then_some(())
        });
        assert!(around.is_some(), "the rest of the folder comes");
        let shown = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
        assert_eq!(shown, Some(file.clone()));
        let i = h.read(|r| r.base.lib.find(&file).unwrap());
        assert_eq!(h.read(|r| (r.base.lib.rating(i), r.base.lib.is_favorite(i))), (5, true));
        let (id, db_path) = h.read(|r| (r.base.lib.entries()[i].id, r.base.home.db().to_path_buf()));
        assert_eq!(crate::library::kept(id), !outside);
        let saved = h.read(|r| r.base.record.saver().saved());
        assert!(h.wait_for(|_| saved.try_recv().ok()).is_some());
        let conn = crate::db::open(&db_path).unwrap();
        assert_eq!(crate::db::ratings(&conn).unwrap().get(&id).copied(), (!outside).then_some(5));
    }
}

/// A picture from another folder dropped on pane 2 opens there. What pane 1
/// shows stays.
#[gpui::test]
fn regression_a_picture_dropped_on_one_pane_leaves_the_other(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let first = src.join("trip/img_2.jpg");
    let img = h.wait_for(|r| r.base.lib.find(&first).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(img, cx));
    assert!(h.wait_frame(0));
    h.keys("2");
    assert_eq!(h.read(|r| r.viewer.panes.len()), 2);
    let other = h._dir.0.join("Elsewhere/new.jpg");
    picture(&other, 32, 32, 3);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&other),
            Some(1),
            cx,
        );
    });
    assert!(h.wait_frame(1));
    let shown =
        |r: &Rosier, ix: usize| r.viewer.panes[ix].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf);
    assert_eq!(h.read(|r| shown(r, 0)), Some(first), "pane 1 still shows its picture");
    assert_eq!(h.read(|r| shown(r, 1)), Some(other.canonicalize().unwrap()));
}

/// A picture in a folder hidden from the library opens when it is dropped. The
/// drop used to wait, and opened it once the folder was shown again.
#[gpui::test]
fn a_file_in_a_folder_the_user_hid_opens_when_dropped(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pngs = h.read(|r| r.base.lib.sources()[0].path.join("pngs"));
    let file = h.read(|r| r.base.lib.entries().iter().find(|e| e.path.starts_with(&pngs)).unwrap().path.clone());
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, pngs.clone(), true, cx));
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.base.lib.excluded().len() == 1)
            .then_some(()))
            .is_some()
    );
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    let shown = |r: &Rosier| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf);
    assert_eq!(h.read(shown), Some(file.clone()));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    h.settle();
    assert_eq!(h.read(shown), Some(file.clone()), "still shown after the scan");
    // The library does not list it, nor its folder.
    h.update(|r, cx| {
        r.screens().browse(None, cx);
        r.set_scope(Scope::Folder(r.base.lib.sources()[0].path.clone()), cx);
    });
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 8);
    assert!(h.read(|r| r.browser.sidebar.tree_rows(&r.base.lib, 0).iter().all(|(_, f)| f.path != pngs)));
    // Shown in the library again, it is there once.
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, pngs.clone(), false, cx));
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && r.base.lib.excluded().is_empty())
        .then_some(()))
            .is_some()
    );
    h.settle();
    assert_eq!(h.read(shown), Some(file.clone()));
    assert_eq!(h.read(|r| r.base.lib.entries().iter().filter(|e| e.path == file).count()), 1);
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 11);
}

/// Started with a file that is not there, the library says so. It showed the
/// picture of the last session, as if that had been asked for.
#[gpui::test]
fn a_file_that_is_not_there_is_named(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, _| r.save_session());
    let dir = h.close();
    let gone = dir.0.join("gone.jpg");
    let mut h = Harness::open_in(cx, dir, vec![gone.clone()]);
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    assert!(h.read(|r| r.base.ingest.note().cloned()).is_some_and(|note| note.contains("gone.jpg")));
    // With the names of files hidden, without its name.
    h.update(|r, _| {
        r.base.settings.hide_file_names = true;
        r.save_session();
    });
    let dir = h.close();
    let mut h = Harness::open_in(cx, dir, vec![gone]);
    h.settle();
    assert!(h.read(|r| r.base.ingest.note().cloned()).is_some_and(|note| !note.contains("gone")));
}

/// Several files given at once are a list of their own, from any folders, and the
/// arrow keys go through that alone. Only the first and its folder opened.
#[gpui::test]
fn several_files_given_are_a_list_of_their_own(cx: &mut TestAppContext) {
    let dir = TempDir::new("several");
    let src = library(&dir.0);
    for name in ["a1.png", "a2.png", "a3.png"] {
        picture(&dir.0.join("A").join(name), 20, 20, 1);
    }
    picture(&dir.0.join("B/b1.png"), 20, 20, 2);
    picture(&dir.0.join("B/b2.png"), 20, 20, 3);
    let files = ["B/b1.png", "A/a3.png", "A/a1.png", "Pictures/trip/img_1.jpg"].map(|f| dir.0.join(f));
    let expected = ["a1.png", "a3.png", "b1.png", "img_1.jpg"];
    // Dropped on the window.
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading()
            && !r.base.ingest.looks_at_drops()
            && !r.base.lib.entries().is_empty())
        .then_some(()))
            .is_some()
    );
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files, None, cx);
    });
    assert!(h.wait_frame(0));
    assert_eq!(way_of(&mut h), expected);
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), 0, "from the first");
    // They stay as the library is read again.
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, h_none(), false, cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.base.ingest.looks_at_drops()).then_some(())).is_some());
    h.settle();
    assert_eq!(way_of(&mut h), expected);
    h.keys("right right");
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), 2);
    // One alone has its folder again.
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files[..1], None, cx);
    });
    h.settle();
    assert_eq!(way_of(&mut h), ["b1.png", "b2.png"]);
    // On the command line.
    let mut h = Harness::open_in(cx, h.close(), files.to_vec());
    assert!(h.wait_frame(0));
    h.settle();
    assert_eq!(way_of(&mut h), expected);
}

/// A folder that is not there. Showing it again has the library read anew.
fn h_none() -> PathBuf {
    PathBuf::from("/nowhere/none")
}

/// A file the system gives to the rosier that runs opens, also over the first
/// screen, which asks for folders.
#[gpui::test]
fn a_file_given_by_the_system_opens_over_the_first_screen(cx: &mut TestAppContext) {
    let dir = TempDir::new("finder");
    let files = ["A/one.png", "A/two.png"].map(|f| dir.0.join(f));
    files.iter().for_each(|f| picture(f, 20, 20, 1));
    let mut h = Harness::open_in(cx, dir, vec![]);
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Onboarding);
    h.update(|r, cx| {
        r.viewer.open_given(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files[1..], cx);
    });
    assert!(h.wait_frame(0));
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    assert_eq!(
        h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(|p| p.ends_with("two.png"))),
        Some(true)
    );
}

/// A library of a.png to d.png, and its folder.
fn four_pictures(cx: &mut TestAppContext, name: &str) -> (Harness, PathBuf) {
    let dir = TempDir::new(name);
    let src = dir.0.join("Pictures");
    for (k, name) in ["a", "b", "c", "d"].iter().enumerate() {
        picture(&src.join(format!("{name}.png")), 60, 90, k as u8);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.entries().len() == 4).then_some(())).is_some());
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    (h, src)
}

pub(super) fn read_again(h: &mut Harness) {
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    h.settle();
}

/// The files given stay the only ones, also when they are all the library shows as
/// another comes in.
#[gpui::test]
fn a_new_file_does_not_join_the_files_given(cx: &mut TestAppContext) {
    let (mut h, src) = four_pictures(cx, "given-new");
    let all = ["a", "b", "c", "d"].map(|n| src.join(format!("{n}.png")));
    h.update(|r, cx| r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &all, None, cx));
    h.settle();
    picture(&src.join("b2.png"), 60, 90, 9);
    read_again(&mut h);
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 5);
    assert_eq!(way_of(&mut h), ["a.png", "b.png", "c.png", "d.png"]);
}

/// When only one of the files given can be read, it is alone. It brought in its
/// whole folder.
#[gpui::test]
fn one_file_left_of_those_given_is_alone(cx: &mut TestAppContext) {
    let (mut h, _) = four_pictures(cx, "given-one");
    let out = h._dir.0.join("Out");
    for name in ["x.png", "y.png", "z.png"] {
        picture(&out.join(name), 60, 90, 1);
    }
    let files = [out.join("x.png"), out.join("z.png")];
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files, None, cx);
        std::fs::remove_file(&files[1]).unwrap();
    });
    assert!(h.wait_frame(0));
    h.settle();
    assert_eq!(way_of(&mut h), ["x.png"]);
}

/// Files dropped on one pane while those of another are still being read. Both open.
#[gpui::test]
fn files_dropped_on_two_panes_open_in_both(cx: &mut TestAppContext) {
    let (mut h, _) = four_pictures(cx, "given-two-panes");
    let file = |h: &Harness, dir: &str, name: &str| h._dir.0.join(dir).join(name);
    let (left, right) = (["l1.png", "l2.png"], ["r1.png", "r2.png"]);
    let left = left.map(|n| file(&h, "Left", n));
    let right = right.map(|n| file(&h, "Right", n));
    left.iter().chain(&right).for_each(|f| picture(f, 60, 90, 1));
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &left, Some(0), cx);
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &right, Some(1), cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.iter().all(|p| p.items.len() == 2).then_some(())).is_some());
    h.settle();
    let names = |h: &mut Harness, ix: usize| {
        h.read(|r| {
            r.viewer.panes[ix].items.iter().map(|&i| r.base.lib.path(i).unwrap().to_path_buf()).collect::<Vec<_>>()
        })
    };
    let ends = |v: Vec<PathBuf>, with: [&str; 2]| assert!(v.iter().zip(with).all(|(p, w)| p.ends_with(w)), "{v:?}");
    ends(names(&mut h, 0), ["l1.png", "l2.png"]);
    ends(names(&mut h, 1), ["r1.png", "r2.png"]);
}

/// A file that was gone at the last scan and is back is one of those given.
#[gpui::test]
fn a_file_that_came_back_opens_with_the_others(cx: &mut TestAppContext) {
    let (mut h, src) = four_pictures(cx, "given-back");
    let c = src.join("c.png");
    let bytes = std::fs::read(&c).unwrap();
    let time = std::fs::metadata(&c).unwrap().modified().unwrap();
    std::fs::remove_file(&c).unwrap();
    read_again(&mut h);
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 3);
    std::fs::write(&c, bytes).unwrap();
    std::fs::File::options().write(true).open(&c).unwrap().set_modified(time).unwrap();
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[src.join("a.png"), c.clone()],
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    h.settle();
    assert_eq!(way_of(&mut h), ["a.png", "c.png"]);
}

/// Files whose names begin with a dot, which the folder's list leaves out, are all
/// there when they are given.
#[gpui::test]
fn several_dotfiles_given_are_all_there(cx: &mut TestAppContext) {
    let (mut h, _) = four_pictures(cx, "given-dots");
    let files = [".a.jpg", ".b.jpg", "c.jpg"].map(|n| h._dir.0.join("Dots").join(n));
    files.iter().for_each(|f| picture(f, 60, 90, 1));
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files, None, cx);
    });
    assert!(h.wait_frame(0));
    h.settle();
    assert_eq!(way_of(&mut h), [".a.jpg", ".b.jpg", "c.jpg"]);
}

/// The next start has the pane as it was before the files were given, as after a
/// look at one from outside.
#[gpui::test]
fn files_given_are_not_in_the_next_start(cx: &mut TestAppContext) {
    let (mut h, src) = four_pictures(cx, "given-session");
    h.update(|r, cx| r.open(r.base.lib.find(&src.join("d.png")).unwrap(), cx));
    h.settle();
    h.update(|r, _| r.save_session());
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[src.join("a.png"), src.join("b.png")],
            None,
            cx,
        );
    });
    h.settle();
    let mut h = h.restart(cx);
    h.settle();
    let on = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(on, Some(src.join("d.png")));
}

/// Two pictures side by side are drawn again when the second is deleted, or written
/// over.
#[gpui::test]
fn a_pair_follows_its_second_picture(cx: &mut TestAppContext) {
    let (mut h, src) = four_pictures(cx, "pair-second");
    h.update(|r, cx| r.open(r.base.lib.find(&src.join("a.png")).unwrap(), cx));
    let two = rosier_media::book::Layout { spread: true, cover: false, ..Default::default() };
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
    h.settle();
    let drawn = |h: &mut Harness| h.read(|r| (r.viewer.panes[0].generation, r.viewer.panes[0].view.full));
    let before = drawn(&mut h);
    picture(&src.join("b.png"), 120, 90, 9);
    read_again(&mut h);
    let after = drawn(&mut h);
    assert!(after.0 != before.0 && after.1.0 > before.1.0, "written over: {before:?}, then {after:?}");
    std::fs::remove_file(src.join("b.png")).unwrap();
    read_again(&mut h);
    assert_ne!(drawn(&mut h).0, after.0, "deleted");
}

/// A file whose name begins with a dot, opened with another, stays when a file new
/// to the folder has it read again.
#[gpui::test]
fn a_dot_file_opened_with_another_stays_after_a_rescan(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/dots");
    std::fs::create_dir_all(&dir).unwrap();
    picture(&dir.join(".a.jpg"), 40, 40, 1);
    picture(&dir.join("b.jpg"), 40, 40, 2);
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join(".a.jpg"), dir.join("b.jpg")],
            None,
            cx,
        );
    });
    let names = |r: &Rosier| {
        let p = &r.viewer.panes[0];
        let on = p.current().map(|i| r.base.lib.entries()[i].path.clone());
        (on, p.items.iter().map(|&i| r.base.lib.entries()[i].path.clone()).collect::<Vec<_>>())
    };
    let both = (Some(dir.join(".a.jpg")), vec![dir.join(".a.jpg"), dir.join("b.jpg")]);
    assert!(h.wait_for(|r| (names(r) == both).then_some(())).is_some(), "{:?}", h.read(names));
    for (name, k) in [("c.jpg", 3), ("d.jpg", 4)] {
        picture(&dir.join(name), 40, 40, k);
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        assert!(h.wait_for(|r| r.base.lib.find(&dir.join(name))).is_some());
        h.settle();
        assert_eq!(h.read(names), both);
        let twice = h.read(|r| r.base.lib.entries().iter().filter(|e| e.path == dir.join("b.jpg")).count());
        assert_eq!(twice, 1);
    }
    // The next start brings back one of the library's own from there.
    assert!(h.read(|r| r.base.ingest.looking_at(&r.base.lib, &r.viewer.panes[0])));
    h.update(|r, cx| r.play_in_pane(0, r.base.lib.find(&dir.join("b.jpg")).unwrap(), cx));
    assert!(!h.read(|r| r.base.ingest.looking_at(&r.base.lib, &r.viewer.panes[0])));
}

/// The stars given to a photo that is only looked at do not go to another one that has its name as
/// the folder is added.
#[gpui::test]
fn marks_on_a_file_looked_at_do_not_go_to_the_next_of_its_name(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Downloads");
    picture(&folder.join("one.png"), 20, 20, 1);
    let photo = folder.canonicalize().unwrap().join("one.png");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&photo),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, i, 5, cx));
    h.keys("escape");
    picture(&photo, 90, 70, 9);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&folder),
            None,
            cx,
        );
    });
    let stars = |r: &Rosier| {
        let i = r.base.lib.find(&photo).filter(|&i| !r.base.ingest.is_reading() && r.base.lib.entries()[i].id > 0)?;
        Some(r.base.lib.rating(i))
    };
    assert_eq!(h.wait_for(stars), Some(0));
}

/// The stars, the heart and the turn given to a photo that is only looked at go with it as
/// its folder is added to the library, and are saved.
#[gpui::test]
fn marks_on_a_file_looked_at_go_with_it_into_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Downloads");
    picture(&folder.join("one.png"), 20, 20, 1);
    let photo = folder.canonicalize().unwrap().join("one.png");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&photo),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        r.browser.set_rating(On::test(), &mut r.base, i, 5, cx);
        r.marker().toggle_favorite(On::test(), i, cx);
        r.marker().turn(0, 1, cx);
    });
    h.keys("escape");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&folder),
            None,
            cx,
        );
    });
    let marked = |r: &Rosier| {
        let i = r.base.lib.find(&photo).filter(|&i| !r.base.ingest.is_reading() && r.base.lib.entries()[i].id > 0)?;
        Some((r.base.lib.rating(i), r.base.lib.is_favorite(i)))
    };
    assert_eq!(h.wait_for(marked), Some((5, true)));
    h.settle();
    let saved = h.update(|r, _| r.base.record.saver().saved());
    h.settle();
    assert!(saved.try_recv().is_ok());
    let turns = crate::db::turns(&crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap()).unwrap();
    assert_eq!((turns.get(&photo), rosier_media::turn::of(&photo)), (Some(&1), 1), "the turn");
    let mut h = h.restart(cx);
    assert_eq!(h.wait_for(marked), Some((5, true)));
}

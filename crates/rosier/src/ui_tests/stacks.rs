//! Tiles that stand for several files, and the month beside the scrollbar.

use super::*;
use crate::entries::nr;

/// A library of `files`, each with when it was taken.
pub(super) fn taken(cx: &mut TestAppContext, files: &[(&str, &str)]) -> Harness {
    let dir = TempDir::new("stacks");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    for (name, at) in files {
        std::fs::write(src.join(name), rosier_media::camera::tests::jpeg_taken_at(at)).unwrap();
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let n = files.len();
    assert!(
        h.wait_for(|r| (r.base.lib.entries().iter().filter(|e| r.base.lib.learned.taken(e.id).is_some()).count() == n)
            .then_some(()))
            .is_some()
    );
    h.settle();
    h
}

pub(super) fn names(h: &mut Harness, of: impl FnOnce(&Rosier) -> Vec<EntryIx>) -> Vec<String> {
    let of = h.read(of);
    of.into_iter().map(|i| h.name(Some(i))).collect()
}

const BURST: [(&str, &str); 6] = [
    ("DSC_1.jpg", "2025:03:01 10:00:00"),
    ("DSC_2.jpg", "2025:03:01 12:00:00"),
    ("DSC_3.jpg", "2025:03:01 12:00:00"),
    ("DSC_4.jpg", "2025:03:01 12:00:01"),
    ("DSC_5.jpg", "2025:03:02 10:00:00"),
    ("DSC_6.jpg", "2025:03:03 10:00:00"),
];

#[gpui::test]
fn a_burst_is_one_tile_that_opens_to_every_photo(cx: &mut TestAppContext) {
    let mut h = taken(cx, &BURST);
    let tiles = ["DSC_1.jpg", "DSC_2.jpg", "DSC_5.jpg", "DSC_6.jpg"];
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), tiles);
    h.keys("home right enter");
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), BURST.map(|f| f.0));
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].current().into_iter().collect()), ["DSC_2.jpg"]);
    // Left on its last photo, the library has its tile selected.
    h.keys("right right");
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].current().into_iter().collect()), ["DSC_4.jpg"]);
    h.keys("escape");
    assert_eq!(h.selected_name(), "DSC_2.jpg");
    // The eye on the tile hides them all, and shows them all again.
    let tile = h.read(|r| r.browser.tiles.selected().unwrap());
    for hidden in [3, 0] {
        h.update(|r, cx| r.marker().toggle_tile_hidden(tile, cx));
        assert_eq!(h.read(|r| (0..6).filter(|&i| r.base.lib.is_hidden(nr(i))).count()), hidden);
    }
    h.update(|r, _| {
        r.base.settings.stack_bursts = false;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 6);
}

#[gpui::test]
fn what_is_marked_on_a_photo_goes_to_its_raw_file(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = taken(cx, &[("a.CR2", at), ("a.JPG", at), ("b.CR2", at)]);
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), ["a.JPG", "b.CR2"]);
    let marks = |r: &Rosier, i: EntryIx| (r.base.lib.is_favorite(i), r.base.lib.rating(i), r.base.lib.is_hidden(i));
    let (raw, jpeg) = (0, 1);
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), nr(jpeg), cx);
        r.browser.set_rating(On::test(), &mut r.base, nr(jpeg), 4, cx);
        r.marker().toggle_hidden(nr(jpeg), cx);
    });
    assert_eq!(h.read(|r| (marks(r, nr(raw)), marks(r, nr(jpeg)))), ((true, 4, true), (true, 4, true)));
    // Kept for both, also after a restart.
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (r.base.ingest.is_loaded() && r.base.lib.entries().len() == 3).then_some(())).is_some());
    assert_eq!(h.read(|r| marks(r, nr(raw))), (true, 4, true));
    h.update(|r, cx| r.marker().toggle_hidden(nr(jpeg), cx));
    assert!(!h.read(|r| marks(r, nr(raw)).2));
    // Its own tile, a RAW file is marked alone.
    h.update(|r, _| {
        r.base.settings.raw_with_jpeg = false;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), nr(jpeg), cx));
    assert_eq!(h.read(|r| (marks(r, nr(raw)).0, marks(r, nr(jpeg)).0)), (true, false));
}

/// A RAW file chosen alone is chosen with the tile of the photo once both are one tile. What
/// is given then goes to it, and not to the tile the keys are on.
#[gpui::test]
fn a_chosen_raw_file_stays_chosen_under_its_photo(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = taken(cx, &[("a.CR2", at), ("a.JPG", at), ("b.CR2", at)]);
    h.update(|r, cx| {
        r.base.settings.raw_with_jpeg = false;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        let raw = r.base.lib.path(nr(0)).unwrap().to_path_buf();
        r.browser.picks_mut().files = [raw].into();
        r.base.settings.raw_with_jpeg = true;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        cx.notify();
    });
    let shown: Vec<PathBuf> =
        h.read(|r| r.browser.tiles.shown().iter().filter_map(|&i| r.base.lib.path(i)).map(Path::to_path_buf).collect());
    let picked = h.read(|r| r.browser.picks().files.clone());
    assert_eq!(picked.len(), 1);
    assert!(picked.iter().all(|p| shown.contains(p)), "{picked:?} of {shown:?}");
}

#[gpui::test]
fn the_month_shows_while_a_list_by_date_is_scrolled(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..90)
        .map(|k| (format!("p{k:02}.jpg"), format!("20{:02}:{:02}:05 10:00:00", 10 + k / 12, 1 + k % 12)))
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let mut h = taken(cx, &files);
    let shows = || crate::ui::floating().into_iter().any(|(n, _)| n == "month");
    h.keys("end");
    assert!(!shows(), "not by path");
    h.update(|r, cx| {
        r.browser.set_sort(SortBy::Taken);
        r.browser.set_sort_dir(None);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        cx.notify();
    });
    h.keys("home");
    h.settle();
    h.update(|_, cx| cx.notify());
    h.cx.executor().advance_clock(Duration::from_secs(3));
    h.settle();
    assert!(!shows(), "nothing moved");
    h.keys("pagedown");
    assert!(shows());
    std::thread::sleep(Duration::from_millis(950));
    h.cx.executor().advance_clock(Duration::from_secs(1));
    h.settle();
    assert!(!shows(), "it goes once the grid rests");
}

/// A photo of a burst hidden just now keeps its tile, with its own eye.
#[gpui::test]
fn a_hidden_photo_is_no_part_of_a_burst(cx: &mut TestAppContext) {
    let mut h = taken(
        cx,
        &[
            ("DSC_1.jpg", "2025:03:01 12:00:00"),
            ("DSC_2.jpg", "2025:03:01 12:00:00"),
            ("DSC_3.jpg", "2025:03:01 12:00:01"),
            ("DSC_4.jpg", "2025:03:01 12:00:01"),
        ],
    );
    h.update(|r, cx| {
        r.base.settings.stack_bursts = false;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.marker().toggle_hidden(nr(0), cx);
        r.base.settings.stack_bursts = true;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), ["DSC_1.jpg", "DSC_2.jpg"]);
    assert_eq!(h.read(|r| r.browser.stacks().burst(nr(1)).map(<[EntryIx]>::len)), Some(3));
}

/// A search that finds the JPEG without its RAW file marks that file alone. With the search
/// gone the two are one photo again.
#[gpui::test]
fn a_jpeg_found_without_its_raw_file_is_marked_alone(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = taken(cx, &[("a.CR2", at), ("a.JPG", at)]);
    let search = h.read(|r| r.browser.search.input().clone());
    let look_for = |h: &mut Harness, text: &'static str| {
        h.cx.update(|_, cx| search.update(cx, |s, cx| s.set_text(text, cx)));
        h.settle();
    };
    let stars = |h: &mut Harness| h.read(|r| (r.base.lib.rating(nr(0)), r.base.lib.rating(nr(1))));
    look_for(&mut h, ".cr2");
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), ["a.CR2"]);
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, nr(0), 5, cx));
    look_for(&mut h, ".jpg");
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), ["a.JPG"]);
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, nr(1), 1, cx));
    assert_eq!(stars(&mut h), (5, 1));
    look_for(&mut h, "");
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, nr(1), 3, cx));
    assert_eq!(stars(&mut h), (3, 3));
}

/// The same for any photo of a burst, not only the one its tile shows.
#[gpui::test]
fn a_jpeg_of_a_burst_found_without_its_raw_file_is_marked_alone(cx: &mut TestAppContext) {
    let at = |s: u8| ["2025:03:01 10:00:00", "2025:03:01 10:00:01", "2025:03:01 10:00:02"][usize::from(s)];
    let mut h = taken(cx, &[("DSC_1.JPG", at(0)), ("DSC_2.CR2", at(1)), ("DSC_2.JPG", at(1)), ("DSC_3.JPG", at(2))]);
    let find = |h: &mut Harness, name: &str| {
        h.read(|r| (0..4).find(|&i| r.base.lib.path(nr(i)).unwrap().file_name().unwrap() == name).unwrap())
    };
    let (raw, jpeg) = (find(&mut h, "DSC_2.CR2"), find(&mut h, "DSC_2.JPG"));
    let search = h.read(|r| r.browser.search.input().clone());
    h.cx.update(|_, cx| search.update(cx, |s, cx| s.set_text(".jpg", cx)));
    h.settle();
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), ["DSC_1.JPG"]);
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, nr(jpeg), 1, cx));
    assert_eq!(h.read(|r| (r.base.lib.rating(nr(raw)), r.base.lib.rating(nr(jpeg)))), (0, 1));
}

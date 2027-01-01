//! Pictures collected on the board from outside of the library (#462).

use crate::entries::nr;
use gpui::{ClipboardItem, ExternalPaths, FileDropEvent, ImageFormat};

use super::board::*;
use super::*;
use crate::board::Source;

/// Has the clipboard hold a picture, as "Copy image" in a browser does.
fn copy_picture(b: &mut Open, gray: u8) {
    b.board.write_to_clipboard(copied(gray));
}

/// A picture as the clipboard has it.
pub(super) fn copied(gray: u8) -> ClipboardItem {
    ClipboardItem::new_image(&gpui::Image::from_bytes(ImageFormat::Png, png(80, 60, gray)))
}

fn copy_text(b: &mut Open, text: &str) {
    b.board.write_to_clipboard(ClipboardItem::new_string(text.into()));
}

fn wait_items(b: &mut Open, n: usize) {
    let there = b.h.wait_for(|r| (r.boards.board().items().len() == n && !r.boards.busy()).then_some(())).is_some();
    assert!(there, "{} items, not {n}", b.items().len());
    b.settle();
}

fn folder(b: &mut Open) -> PathBuf {
    b.h.read(|r| r.boards.folder().unwrap())
}

fn files_of(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> =
        std::fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().file_name().to_string_lossy().into()).collect();
    all.sort();
    all
}

/// Drags `paths` from a file manager to `at` of the board's window.
fn drop_files(b: &mut Open, paths: &[PathBuf], at: gpui::Point<gpui::Pixels>) {
    drop_in(&mut b.board, paths, at);
    b.settle();
}

pub(super) fn drop_in(cx: &mut VisualTestContext, paths: &[PathBuf], at: gpui::Point<gpui::Pixels>) {
    let paths = ExternalPaths(paths.to_vec().into());
    cx.simulate_event(FileDropEvent::Entered { position: at, paths });
    cx.simulate_event(FileDropEvent::Submit { position: at });
}

/// A copied picture goes under the pointer, into a file of its own. Pasted again it is the
/// one that is there. Undo takes it off the board, and the file stays.
#[gpui::test]
fn a_copied_picture_is_pasted_under_the_pointer(cx: &mut TestAppContext) {
    let mut b = open(cx);
    copy_picture(&mut b, 90);
    let at = point(px(300.0), px(350.0));
    b.board.simulate_mouse_move(at, None, Modifiers::none());
    b.keys("ctrl-v");
    wait_items(&mut b, 1);
    let to = b.at(1);
    assert!(close(f32::from(to.x), 300.0) && close(f32::from(to.y), 350.0), "{to:?}");
    let dir = folder(&mut b);
    assert_eq!(files_of(&dir), ["pasted.png"]);
    assert!(b.h.read(|r| r.boards.picked().contains(&1)));
    b.keys("ctrl-v");
    b.settle();
    wait_items(&mut b, 1);
    copy_picture(&mut b, 200);
    b.keys("ctrl-v");
    wait_items(&mut b, 2);
    assert_eq!(files_of(&dir), ["pasted (2).png", "pasted.png"]);
    b.keys("ctrl-z ctrl-z");
    assert!(b.items().is_empty());
    assert_eq!(files_of(&dir).len(), 2, "no file is deleted");
    b.keys("ctrl-shift-z ctrl-shift-z");
    let mut b = b.restart(cx);
    assert_eq!(b.items().len(), 2);
    let shown = |r: &Rosier| r.boards.pictures().values().filter(|p| p.image.is_some()).count() == 2;
    assert!(b.h.wait_for(|r| shown(r).then_some(())).is_some(), "both show after a restart");
    // None of it is in the library.
    assert!(b.h.read(|r| !r.base.lib.entries().iter().any(|e| e.path.starts_with(&dir))));
}

/// Files and folders from a file manager are copied to the board's folder, and those of the
/// library are used where they are. What was dragged is as it was.
#[gpui::test]
fn files_are_dropped_on_the_board(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let away = b.root().join("Downloads");
    for (k, name) in ["one.png", "more/two.png", "more/three.png", "more/deep/four.png"].iter().enumerate() {
        picture(&away.join(name), 40 + 9 * k as u32, 30, k as u8 * 50);
    }
    std::fs::write(away.join("more/notes.txt"), "text").unwrap();
    let was = std::fs::read(away.join("one.png")).unwrap();
    let own = b.root().join("Pictures/trip/img_0.jpg");
    b.draw();
    let at = point(px(400.0), px(300.0));
    drop_files(&mut b, &[away.join("one.png"), own.clone()], at);
    wait_items(&mut b, 2);
    let dir = folder(&mut b);
    assert_eq!(files_of(&dir), ["one.png"]);
    let paths: HashSet<PathBuf> = b.items().iter().map(|i| i.source.clone().unwrap().path).collect();
    assert_eq!(paths, HashSet::from([dir.join("one.png"), own]));
    drop_files(&mut b, &[away.join("more")], at);
    wait_items(&mut b, 5);
    assert_eq!(files_of(&dir), ["four.png", "one.png", "three.png", "two.png"]);
    assert_eq!(std::fs::read(away.join("one.png")).unwrap(), was);
    // The downloads are cleaned up, and the board has all of it.
    std::fs::remove_dir_all(&away).unwrap();
    let mut b = b.restart(cx);
    b.h.update(|r, cx| r.boards.look_after_board(&r.base.record, &r.base.home, cx));
    let all = |r: &Rosier| r.boards.pictures().values().filter(|p| p.image.is_some()).count() == 5;
    assert!(b.h.wait_for(|r| all(r).then_some(())).is_some());
    // What is no picture says so.
    let text = b.root().join("a.txt");
    std::fs::write(&text, "text").unwrap();
    drop_files(&mut b, &[text], at);
    wait_items(&mut b, 5);
    assert!(b.h.read(|r| r.base.ingest.note().is_some()));
}

/// Files copied in a file manager are text on Linux, and are pasted as files. Other text is
/// no picture. While a note is written it goes into that.
#[gpui::test]
fn text_is_pasted_as_what_it_is(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let file = b.root().join("copied one.png");
    picture(&file, 40, 30, 9);
    copy_text(&mut b, &file.to_string_lossy());
    b.keys("ctrl-v");
    wait_items(&mut b, 1);
    copy_text(&mut b, "hello");
    b.keys("ctrl-v");
    b.settle();
    assert_eq!(b.items().len(), 1);
    b.keys("escape n ctrl-v escape");
    assert_eq!(b.items().last().unwrap().note, "hello");
    // A picture is nothing for a note, and does not go on the board behind it.
    copy_picture(&mut b, 3);
    b.keys("escape n");
    b.board.simulate_input("mine");
    b.keys("ctrl-v escape");
    b.settle();
    assert_eq!((b.items().len(), b.items().last().unwrap().note.clone()), (3, "mine".into()));
}

/// Each board has its own. A picture of another is copied, and a deleted board comes back
/// with its number, and so with its folder.
#[gpui::test]
fn each_board_has_a_folder(cx: &mut TestAppContext) {
    let mut b = open(cx);
    copy_picture(&mut b, 90);
    b.keys("ctrl-v");
    wait_items(&mut b, 1);
    let (id, first) = (b.h.read(|r| r.boards.desk.id().unwrap()), folder(&mut b));
    b.h.update(|r, cx| r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx));
    let second = folder(&mut b);
    assert_ne!(first, second);
    let source = Source { path: first.join("pasted.png"), page: None };
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![source],
            cx,
        );
    });
    wait_items(&mut b, 1);
    assert_eq!(b.items()[0].source.as_ref().unwrap().path, second.join("pasted.png"));
    b.h.update(|r, cx| r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, id, cx));
    b.h.update(|r, cx| {
        r.boards.rename_board(&r.base.record, "Owls", cx);
        r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx);
        r.boards.bring_board_back(&mut r.base.ingest, &r.base.record, &mut r.base.undo, cx);
    });
    assert_eq!(b.h.read(|r| (r.boards.desk.id(), r.boards.name().to_owned())), (Some(id), "Owls".into()));
    assert_eq!((b.items().len(), folder(&mut b)), (1, first.clone()));
    let mut b = b.restart(cx);
    assert_eq!(b.h.read(|r| (r.boards.desk.id(), r.boards.name().to_owned())), (Some(id), "Owls".into()));
    assert_eq!(b.items().len(), 1);
    // Deleted for good its files are left where they are.
    b.h.update(|r, cx| r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx));
    b.settle();
    assert_eq!(files_of(&first), ["pasted.png"]);
}

/// Private mode keeps nothing. Files go on its board from where they are, and a copied
/// picture, which has no file, does not.
#[gpui::test]
fn private_mode_keeps_no_picture(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.h.keys("ctrl-shift-n");
    b.settle();
    copy_picture(&mut b, 90);
    b.keys("ctrl-v");
    b.settle();
    assert!(b.items().is_empty());
    let file = b.root().join("Downloads/a.png");
    picture(&file, 40, 30, 1);
    b.draw();
    drop_files(&mut b, std::slice::from_ref(&file), point(px(300.0), px(300.0)));
    wait_items(&mut b, 1);
    assert_eq!(b.items()[0].source.as_ref().unwrap().path, file);
    let home = b.h.read(|r| r.base.home.db().parent().unwrap().join("boards"));
    assert!(files_of(&home).is_empty(), "{:?}", files_of(&home));
    b.h.keys("ctrl-shift-n");
    b.settle();
    assert!(b.items().is_empty());
}

/// Pasted pictures are compared like others, and the folder of the board is not among those
/// opened recently.
#[gpui::test]
fn pasted_pictures_are_compared(cx: &mut TestAppContext) {
    let mut b = open(cx);
    for gray in [40, 200] {
        copy_picture(&mut b, gray);
        b.keys("ctrl-v");
        b.settle();
    }
    wait_items(&mut b, 2);
    let shown = |r: &Rosier| r.boards.pictures().values().filter(|p| p.image.is_some()).count() == 2;
    assert!(b.h.wait_for(|r| shown(r).then_some(())).is_some());
    b.keys("ctrl-a p");
    let names = |r: &Rosier| {
        let of = |p: &crate::pane::Pane| {
            p.screen.frame.as_ref().and(p.current()).and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf)
        };
        r.viewer.panes.iter().filter_map(of).collect::<Vec<_>>()
    };
    assert!(b.h.wait_for(|r| (names(r).len() == 2).then_some(())).is_some(), "{:?}", b.h.read(names));
    let dir = folder(&mut b);
    b.h.update(|r, cx| r.back_from_board(cx));
    assert!(b.h.read(|r| !r.base.lib.sources().iter().any(|s| s.path.starts_with(&dir))));
    let conn = crate::db::open(&b.h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let recent: i64 = conn
        .query_row("SELECT COUNT(*) FROM recent WHERE CAST(path AS TEXT) LIKE '%boards%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(recent, 0);
}

/// Copied in a browser it goes on the board that is seen, also when the library has the keys.
/// The board beside the library is behind the viewer, and nothing goes there unseen.
#[gpui::test]
fn the_library_pastes_on_the_board_that_is_seen(cx: &mut TestAppContext) {
    let mut b = open(cx);
    copy_picture(&mut b, 90);
    b.h.keys("ctrl-v");
    wait_items(&mut b, 1);
    let Open { mut h, view, board } = b;
    drop((view, board));
    h.update(|r, cx| r.set_board_apart(false, cx));
    h.settle();
    h.cx.write_to_clipboard(copied(200));
    let items = |h: &mut Harness| h.read(|r| (r.boards.board().items().len(), r.boards.busy()));
    h.keys("enter");
    assert!(h.read(|r| r.base.nav.in_player()));
    h.keys("ctrl-v");
    h.settle();
    assert_eq!(items(&mut h), (1, false));
    h.keys("escape");
    h.keys("ctrl-v");
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 2).then_some(())).is_some());
    h.keys("g ctrl-v");
    h.settle();
    assert_eq!(items(&mut h), (2, false), "no board is open");
}

/// A board of pasted pictures needs no library. Its window comes back over the first screen.
#[gpui::test]
fn a_board_without_a_library_comes_back(cx: &mut TestAppContext) {
    let mut b = open(cx);
    copy_picture(&mut b, 90);
    b.keys("ctrl-v");
    wait_items(&mut b, 1);
    b.h.update(|r, cx| {
        let id = r.base.lib.sources()[0].id;
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
    });
    assert!(b.h.wait_for(|r| (r.base.lib.sources().is_empty() && !r.base.ingest.is_reading()).then_some(())).is_some());
    let mut b = b.restart(cx);
    assert!(b.h.read(|r| r.base.nav.onboarding()));
    let shown = |r: &Rosier| r.boards.pictures().values().filter(|p| p.image.is_some()).count() == 1;
    assert!(b.h.wait_for(|r| shown(r).then_some(())).is_some());
    copy_picture(&mut b, 200);
    b.keys("ctrl-v");
    wait_items(&mut b, 2);
}

/// A folder of the library is not copied, and what is hidden in it is not brought back. A
/// folder seen in private mode leaves nothing on the board that is kept.
#[gpui::test]
fn a_dropped_folder_is_sorted_first(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let trip = b.root().join("Pictures/trip");
    let gone = b.h.read(|r| r.base.lib.find(&trip.join("img_1.jpg")).unwrap());
    b.h.update(|r, cx| r.marker().toggle_hidden(gone, cx));
    let shown = b.h.read(|r| r.base.lib.entries().iter().filter(|e| e.path.starts_with(&trip)).count()) - 1;
    b.draw();
    let at = point(px(400.0), px(300.0));
    drop_files(&mut b, std::slice::from_ref(&trip), at);
    wait_items(&mut b, shown);
    assert!(b.items().iter().all(|i| i.source.as_ref().unwrap().path.starts_with(&trip)));
    let dir = folder(&mut b);
    assert!(files_of(&dir).is_empty(), "{:?}", files_of(&dir));

    let secret = b.h._dir.0.join("Secret");
    picture(&secret.join("a.png"), 20, 30, 1);
    let secret = secret.canonicalize().unwrap();
    b.h.keys("ctrl-shift-n");
    b.h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    b.h.keys("ctrl-shift-n");
    b.settle();
    for what in [secret.clone(), secret.join("a.png")] {
        drop_files(&mut b, &[what], at);
        wait_items(&mut b, shown);
    }
    assert!(files_of(&dir).is_empty(), "{:?}", files_of(&dir));
}

/// What cannot be shown leaves no copy behind, and a folder with more than go on the board at
/// once says so.
#[gpui::test]
fn only_what_is_shown_is_copied(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let away = b.root().join("Downloads");
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(away.join("backup.zip"), "no pictures").unwrap();
    std::fs::write(away.join("broken.png"), "no picture").unwrap();
    picture(&away.join("good.png"), 40, 30, 9);
    b.draw();
    let at = point(px(400.0), px(300.0));
    drop_files(&mut b, std::slice::from_ref(&away), at);
    wait_items(&mut b, 1);
    let dir = folder(&mut b);
    assert_eq!(files_of(&dir), ["good.png"]);
    let many = b.root().join("Many");
    for k in 0..305u32 {
        picture(&many.join(format!("{k:03}.png")), 8 + k % 20, 8 + k / 20, (k % 250) as u8);
    }
    drop_files(&mut b, &[many], at);
    wait_items(&mut b, 301);
    let note = b.h.read(|r| r.base.ingest.note().cloned());
    assert_eq!(note.as_deref(), Some(crate::i18n::t("board.many").to_string().as_str()));
}

/// Pasted while the library has the keys, it is undone on the board and not in the library.
#[gpui::test]
fn undo_after_a_paste_is_the_boards(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    h.keys("g");
    h.settle();
    h.update(|r, cx| r.marker().toggle_hidden(nr(0), cx));
    h.cx.write_to_clipboard(copied(50));
    h.keys("ctrl-v");
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 1).then_some(())).is_some());
    h.keys("ctrl-z");
    h.settle();
    assert_eq!(h.read(|r| (r.boards.board().items().len(), r.base.lib.is_hidden(nr(0)))), (0, true));
}

/// A board that is brought back while the database is busy counts as not saved, and is there
/// after a restart.
#[gpui::test]
fn a_board_brought_back_is_saved_in_the_end(cx: &mut TestAppContext) {
    let mut b = open(cx);
    copy_picture(&mut b, 90);
    b.keys("ctrl-v");
    wait_items(&mut b, 1);
    let id = b.h.read(|r| r.boards.desk.id());
    b.h.update(|r, cx| r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx));
    assert!(b.h.wait_for(|r| (!r.boards.shelf.owes()).then_some(())).is_some());
    let busy = crate::db::open(&b.h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    busy.execute_batch("BEGIN IMMEDIATE").unwrap();
    b.h.update(|r, cx| r.boards.bring_board_back(&mut r.base.ingest, &r.base.record, &mut r.base.undo, cx));
    assert!(b.h.read(|r| r.boards.shelf.owes()), "it is still to be saved");
    busy.execute_batch("COMMIT").unwrap();
    // It is tried again after a while.
    b.h.cx.run_until_parked();
    b.h.cx.executor().advance_clock(Duration::from_secs(6));
    assert!(b.h.wait_for(|r| (!r.boards.shelf.owes()).then_some(())).is_some());
    let mut b = b.restart(cx);
    assert_eq!((b.h.read(|r| r.boards.desk.id()), b.items().len()), (id, 1));
}

/// Without a library the board's window is remembered too.
#[gpui::test]
fn a_board_closed_over_the_first_screen_stays_closed(cx: &mut TestAppContext) {
    let mut b = open(cx);
    copy_picture(&mut b, 90);
    b.keys("ctrl-v");
    wait_items(&mut b, 1);
    b.h.update(|r, cx| {
        let id = r.base.lib.sources()[0].id;
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
    });
    assert!(b.h.wait_for(|r| (r.base.lib.sources().is_empty() && !r.base.ingest.is_reading()).then_some(())).is_some());
    let mut b = b.restart(cx);
    assert!(b.h.read(|r| r.base.nav.onboarding() && r.boards.window().is_some()));
    b.board.update(|window, _| window.remove_window());
    b.settle();
    let Open { mut h, view, board } = b;
    drop((view, board));
    h.settle();
    assert!(h.read(|r| !r.boards.stand.is_open()));
    let mut h = h.restart(cx);
    h.settle();
    assert!(h.read(|r| r.base.nav.onboarding() && !r.boards.stand.is_open()));
}

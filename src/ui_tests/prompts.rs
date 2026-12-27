//! The search in the prompts of AI-generated pictures, once it is turned on.

use super::*;

/// A library of three pictures named by number, two with a prompt.
fn generated(cx: &mut TestAppContext, name: &str) -> Harness {
    let dir = TempDir::new(name);
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    prompted(&src.join("001.png"), "a Red Fox, in snow");
    prompted(&src.join("002.png"), "a lighthouse at dusk");
    picture(&src.join("003.png"), 8, 8, 3);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.lib.entries.len() == 3).then_some(())).is_some());
    h
}

pub(super) fn prompted(path: &Path, prompt: &str) {
    let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), 1, 1);
    enc.set_color(png::ColorType::Rgb);
    enc.add_text_chunk("parameters".into(), format!("{prompt}\nNegative prompt: bear\nSteps: 15")).unwrap();
    enc.write_header().unwrap().write_image_data(&[1, 2, 3]).unwrap();
}

/// Searches for `text` and returns the names shown once nothing is read.
pub(super) fn found(h: &mut Harness, text: &str) -> Vec<String> {
    h.update(|r, cx| r.search.update(cx, |s, cx| s.set_text(text, cx)));
    let idle = |r: &Rosier| r.reading.prompts.is_none().then_some(());
    assert!(h.wait_for(idle).is_some());
    h.read(|r| r.shown.iter().map(|&i| r.lib.entries[i].path.file_name().unwrap().to_string_lossy().into()).collect())
}

fn turn(h: &mut Harness, on: bool) {
    h.update(|r, cx| r.toggle_search_prompts(cx));
    assert_eq!(h.read(|r| r.settings.search_prompts), on);
}

fn kept(h: &mut Harness) -> usize {
    let path = h.read(|r| r.db_path.clone());
    crate::db::prompts(&crate::db::open(&path).unwrap()).unwrap().len()
}

#[gpui::test]
fn prompts_are_searched_once_turned_on(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-search");
    assert!(found(&mut h, "fox").is_empty(), "off at first");
    assert_eq!((h.read(|r| r.lib.prompts.len()), kept(&mut h)), (0, 0), "and nothing is read");
    turn(&mut h, true);
    assert_eq!(found(&mut h, "fox"), ["001.png"], "what was typed before too");
    assert_eq!(found(&mut h, "dusk 002"), ["002.png"]);
    assert_eq!(found(&mut h, "png -fox"), ["002.png", "003.png"]);
    assert!(found(&mut h, "bear").is_empty(), "not what a picture is not of");
    assert_eq!(kept(&mut h), 3, "the one without a prompt is not read again");

    // One added while the search is on is read too, and one written over.
    let src = h.read(|r| r.lib.sources[0].path.clone());
    prompted(&src.join("004.png"), "another fox");
    prompted(&src.join("001.png"), "a whale under the sea");
    h.update(|r, cx| r.rescan(cx));
    assert_eq!(h.wait_for(|r| (r.lib.entries.len() == 4).then_some(())), Some(()));
    assert_eq!(found(&mut h, "fox"), ["004.png"]);
    assert_eq!(found(&mut h, "whale"), ["001.png"]);

    turn(&mut h, false);
    assert!(found(&mut h, "fox").is_empty());
    assert!(
        h.wait_for(|r| crate::db::prompts(&crate::db::open(&r.db_path).ok()?).ok()?.is_empty().then_some(())).is_some()
    );
}

/// Turned off, what a prompt matched goes at once, also while they are read or
/// deleted. Turned on again right after, they are kept for the next start.
#[gpui::test]
fn turning_the_prompts_off_and_on_while_they_are_read(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-quick");
    turn(&mut h, true);
    assert_eq!(found(&mut h, "fox"), ["001.png"]);
    let (shown, busy) = h.update(|r, cx| {
        r.toggle_search_prompts(cx);
        (r.shown.len(), r.reading.prompts.is_some())
    });
    assert_eq!((shown, busy), (0, true), "gone while the database is still at it");
    turn(&mut h, true);
    assert_eq!(found(&mut h, "dusk"), ["002.png"]);
    assert_eq!(kept(&mut h), 3);

    // Both while a read is under way.
    let shown = h.update(|r, cx| {
        r.toggle_search_prompts(cx);
        r.toggle_search_prompts(cx);
        r.toggle_search_prompts(cx);
        r.shown.len()
    });
    assert_eq!(shown, 0);
    assert!(found(&mut h, "fox").is_empty());
    assert_eq!((h.read(|r| r.lib.prompts.len()), kept(&mut h)), (0, 0));
}

/// Quitting before the prompts were deleted leaves none, and neither does a
/// start after one that could not delete them.
#[gpui::test]
fn no_prompt_outlasts_the_setting(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-off");
    turn(&mut h, true);
    assert_eq!(found(&mut h, "fox").len(), 1);
    let path = h.read(|r| r.db_path.clone());
    let left = || {
        let conn = crate::db::open(&path).unwrap();
        conn.execute("INSERT OR REPLACE INTO prompt (item_id, text) SELECT id, 'left' FROM item", []).unwrap();
    };
    let gone = |r: &Rosier| crate::db::prompts(&crate::db::open(&r.db_path).ok()?).ok()?.is_empty().then_some(());
    turn(&mut h, false);
    assert!(h.wait_for(gone).is_some());
    left();
    h.update(|r, _| r.forget_prompts_at_quit());
    assert!(h.wait_for(gone).is_some(), "by the writer that quitting waits for");
    h.update(|r, _| r.save_session());
    let dir = h.close();
    left();
    assert_eq!(crate::db::prompts(&crate::db::open(&path).unwrap()).unwrap().len(), 3);
    let mut h = Harness::open_in(cx, dir, Vec::new());
    assert!(h.wait_for(gone).is_some(), "by the next start");
}

/// A start with the setting on reads nothing until something is searched for,
/// and then what was kept.
#[gpui::test]
fn prompts_kept_are_read_at_the_first_search(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-kept");
    turn(&mut h, true);
    assert_eq!(found(&mut h, "fox").len(), 1);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.read(|r| r.settings.search_prompts));
    // Without its text, only what was kept can match.
    let path = h.read(|r| r.db_path.clone());
    crate::db::open(&path)
        .unwrap()
        .execute("UPDATE prompt SET text = 'kept' WHERE text = 'aredfoxinsnow'", [])
        .unwrap();
    assert_eq!(h.read(|r| r.lib.prompts.len()), 0);
    assert_eq!(found(&mut h, "kept"), ["001.png"]);
}

#[gpui::test]
fn private_mode_keeps_no_prompts(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-private");
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.toggle_search_prompts(cx);
    });
    assert_eq!(found(&mut h, "fox"), ["001.png"]);
    assert_eq!(kept(&mut h), 0);
}

/// A picture that could not be opened when it was looked in, as with its drive
/// out, is looked in again once the library is read again. It took a new start.
#[cfg(unix)]
#[gpui::test]
fn a_picture_that_could_not_be_opened_is_looked_in_again(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let mut h = generated(cx, "prompts-away");
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let may_read = |mode| std::fs::set_permissions(src.join("001.png"), PermissionsExt::from_mode(mode)).unwrap();
    may_read(0o000);
    if std::fs::File::open(src.join("001.png")).is_ok() {
        return; // The administrator reads everything.
    }
    turn(&mut h, true);
    assert!(found(&mut h, "fox").is_empty());
    assert_eq!(found(&mut h, "dusk"), ["002.png"], "the others are looked in");
    // The search stays as it is, and nothing else changes in the library.
    assert!(found(&mut h, "fox").is_empty());
    may_read(0o644);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (r.shown.len() == 1 && r.reading.prompts.is_none()).then_some(())).is_some());
    assert_eq!(found(&mut h, "fox"), ["001.png"]);
    assert_eq!(kept(&mut h), 3);
}

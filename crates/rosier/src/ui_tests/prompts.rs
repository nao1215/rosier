//! The search in the prompts of AI-generated pictures, once it is turned on.

use super::*;
use crate::entries::nr;

/// A library of three pictures named by number, two with a prompt.
fn generated(cx: &mut TestAppContext, name: &str) -> Harness {
    let dir = TempDir::new(name);
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    prompted(&src.join("001.png"), "a Red Fox, in snow");
    prompted(&src.join("002.png"), "a lighthouse at dusk");
    picture(&src.join("003.png"), 8, 8, 3);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 3).then_some(())).is_some());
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
    h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_text(text, cx)));
    let idle = |r: &Rosier| r.base.ingest.prompts_left().is_none().then_some(());
    assert!(h.wait_for(idle).is_some());
    h.read(|r| {
        r.browser
            .tiles
            .shown()
            .iter()
            .map(|&i| r.base.lib.entries()[i].path.file_name().unwrap().to_string_lossy().into())
            .collect()
    })
}

fn turn(h: &mut Harness, on: bool) {
    h.update(|r, cx| r.set_settings(|s| s.search_prompts ^= true, cx));
    assert_eq!(h.read(|r| r.base.settings.search_prompts), on);
}

pub(super) fn kept(h: &mut Harness) -> usize {
    let path = h.read(|r| r.base.home.db().to_path_buf());
    crate::db::prompts(&crate::db::open(&path).unwrap()).unwrap().len()
}

#[gpui::test]
fn prompts_are_searched_once_turned_on(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-search");
    assert!(found(&mut h, "fox").is_empty(), "off at first");
    assert_eq!((h.read(|r| r.base.lib.prompts().len()), kept(&mut h)), (0, 0), "and nothing is read");
    turn(&mut h, true);
    assert_eq!(found(&mut h, "fox"), ["001.png"], "what was typed before too");
    assert_eq!(found(&mut h, "dusk 002"), ["002.png"]);
    assert_eq!(found(&mut h, "png -fox"), ["002.png", "003.png"]);
    assert!(found(&mut h, "bear").is_empty(), "not what a picture is not of");
    assert_eq!(kept(&mut h), 3, "the one without a prompt is not read again");

    // One added while the search is on is read too, and one written over.
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    prompted(&src.join("004.png"), "another fox");
    prompted(&src.join("001.png"), "a whale under the sea");
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert_eq!(h.wait_for(|r| (r.base.lib.entries().len() == 4).then_some(())), Some(()));
    assert_eq!(found(&mut h, "fox"), ["004.png"]);
    assert_eq!(found(&mut h, "whale"), ["001.png"]);

    turn(&mut h, false);
    assert!(found(&mut h, "fox").is_empty());
    assert!(
        h.wait_for(|r| crate::db::prompts(&crate::db::open(r.base.home.db()).ok()?).ok()?.is_empty().then_some(()))
            .is_some()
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
        r.set_settings(|s| s.search_prompts ^= true, cx);
        (r.browser.tiles.shown().len(), r.base.ingest.prompts_left().is_some())
    });
    assert_eq!((shown, busy), (0, true), "gone while the database is still at it");
    turn(&mut h, true);
    assert_eq!(found(&mut h, "dusk"), ["002.png"]);
    assert_eq!(kept(&mut h), 3);

    // Both while a read is under way.
    let shown = h.update(|r, cx| {
        r.set_settings(|s| s.search_prompts ^= true, cx);
        r.set_settings(|s| s.search_prompts ^= true, cx);
        r.set_settings(|s| s.search_prompts ^= true, cx);
        r.browser.tiles.shown().len()
    });
    assert_eq!(shown, 0);
    assert!(found(&mut h, "fox").is_empty());
    assert_eq!((h.read(|r| r.base.lib.prompts().len()), kept(&mut h)), (0, 0));
}

/// Quitting before the prompts were deleted leaves none, and neither does a
/// start after one that could not delete them.
#[gpui::test]
fn no_prompt_outlasts_the_setting(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-off");
    turn(&mut h, true);
    assert_eq!(found(&mut h, "fox").len(), 1);
    let path = h.read(|r| r.base.home.db().to_path_buf());
    let left = || {
        let conn = crate::db::open(&path).unwrap();
        conn.execute("INSERT OR REPLACE INTO prompt (item_id, text) SELECT id, 'left' FROM item", []).unwrap();
    };
    let gone = |r: &Rosier| crate::db::prompts(&crate::db::open(r.base.home.db()).ok()?).ok()?.is_empty().then_some(());
    turn(&mut h, false);
    assert!(h.wait_for(gone).is_some());
    left();
    h.update(|r, _| r.base.ingest.forget_prompts_at_quit(&r.base.settings, &r.base.record));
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
    assert!(h.read(|r| r.base.settings.search_prompts));
    // Without its text, only what was kept can match.
    let path = h.read(|r| r.base.home.db().to_path_buf());
    crate::db::open(&path)
        .unwrap()
        .execute("UPDATE prompt SET text = 'kept' WHERE text LIKE 'aredfoxinsnow%'", [])
        .unwrap();
    assert_eq!(h.read(|r| r.base.lib.prompts().len()), 0);
    assert_eq!(found(&mut h, "kept"), ["001.png"]);
}

/// `steps:15` names a setting while prompts are searched, and is a word as any other
/// while they are not. The list follows as the setting is turned on and off.
#[gpui::test]
fn a_word_with_a_name_looks_in_one_setting(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-named");
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    picture(&src.join("steps 15.png"), 8, 8, 5);
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/generated/comfyui.webm"), src.join("clip.webm"))
        .unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 5).then_some(())).is_some());
    assert_eq!(found(&mut h, "steps:15"), ["steps 15.png"], "off at first");
    turn(&mut h, true);
    assert!(
        h.wait_for(|r| (r.browser.tiles.shown().len() == 2 && r.base.ingest.prompts_left().is_none()).then_some(()))
            .is_some()
    );
    assert_eq!(found(&mut h, "steps:10-20"), ["001.png", "002.png"]);
    assert_eq!(found(&mut h, "steps:10-20 -fox"), ["002.png"]);
    assert_eq!(found(&mut h, "model:owl"), ["clip.webm"], "a video too");
    assert_eq!(found(&mut h, "774411"), ["clip.webm"], "a seed without its name");
    assert_eq!(found(&mut h, "model:").len(), 5, "nothing to look for yet");
    assert_eq!(found(&mut h, "steps:15").len(), 2);
    turn(&mut h, false);
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1);
}

/// The info panel of a video says how it was made, and a video that says nothing
/// has no such lines.
#[gpui::test]
fn the_info_panel_reads_a_generated_video(cx: &mut TestAppContext) {
    let dir = TempDir::new("prompts-video-info");
    let src = dir.0.join("Videos");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/generated/comfyui.mp4"), src.join("a.mp4"))
        .unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), src.join("b.webm")).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 2).then_some(())).is_some());
    h.update(|r, cx| r.play_in_pane(0, nr(0), cx));
    assert!(h.read(|r| r.viewer.panes[0].info.is_none()), "read only for the panel");
    let info = |h: &mut Harness, i: EntryIx| {
        h.wait_for(|r| r.viewer.panes[0].info.clone().filter(|(at, _)| *at == i).map(|(_, info)| info.generation))
    };
    h.keys("i");
    let made = info(&mut h, nr(0)).unwrap().unwrap();
    assert_eq!((made.tool, made.prompt.as_str()), ("ComfyUI", "an owl on a snowy branch, 梟"));
    h.keys("right");
    assert_eq!(info(&mut h, nr(1)), Some(None));
}

#[gpui::test]
fn private_mode_keeps_no_prompts(cx: &mut TestAppContext) {
    let mut h = generated(cx, "prompts-private");
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.set_settings(|s| s.search_prompts ^= true, cx);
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
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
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
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(|r| (r.browser.tiles.shown().len() == 1 && r.base.ingest.prompts_left().is_none()).then_some(()))
            .is_some()
    );
    assert_eq!(found(&mut h, "fox"), ["001.png"]);
    assert_eq!(kept(&mut h), 3);
}

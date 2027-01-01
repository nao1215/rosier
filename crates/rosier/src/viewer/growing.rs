//! A video that may still be written to as it plays, copied or recorded. The pane notes what
//! there is of the file when it starts, and counts the file listed later as the same one if only
//! more was written to it.

use gpui::Context;

use super::work::run_for;
use crate::app::Rosier;
use crate::library::Library;
use crate::pane::Pane;
use rosier_media::media::Entry;

/// Takes note of what there is of `file`, the video that now plays in `pane`, when it was written
/// to in the last minutes and may still be growing.
pub(crate) fn know_a_growing_file(pane: &Pane, file: Entry, cx: &mut Context<Rosier>) {
    if crate::app::now_secs() - file.mtime as i64 > 600 {
        return;
    }
    let read = async move { rosier_media::media::tail(&file.path, file.size) };
    run_for(pane, cx, read, |this, ix, tail, cx| {
        this.viewer.panes[ix].play_mut().keep_tail(tail);
        // It may have grown by now, and a rescan found it.
        follow_a_growing_file(&mut this.viewer.panes[ix], &this.base.lib, cx);
    });
}

/// Has the video in pane `p` count as the file listed now, if that is the same one with more
/// written to it (copied or recorded while it plays).
pub(crate) fn follow_a_growing_file(p: &mut Pane, lib: &Library, cx: &mut Context<Rosier>) {
    let now = p.current().and_then(|i| lib.entries().get(i));
    let (Some(was), Some(now), Some(tail)) = (&p.play.video_of, now, p.play.video_tail) else { return };
    if was.same_version(now) {
        return;
    }
    // Renamed in case only and written over at once, it counts as another.
    if was.path != now.path || now.size < tail.size {
        p.play_mut().forget_ab_marks();
        return;
    }
    let grew = now.clone();
    let gate = crate::probe::gate("growing");
    let path = grew.path.clone();
    run_for(p, cx, gate.hold(async move { rosier_media::media::tail(&path, tail.size) }), move |this, ix, same, _| {
        // It grew more since, and a later look says how that is. Renamed since, it is the
        // same file by its new name.
        let lib = &this.base.lib;
        let now = this.viewer.panes[ix].current().and_then(|i| lib.entries().get(i));
        let Some(now) = now.filter(|now| now.id == grew.id && now.same_version(&grew)).cloned() else {
            return;
        };
        let p = &mut this.viewer.panes[ix];
        if same != Some(tail) {
            p.play_mut().forget_ab_marks();
            return;
        }
        p.video_grew(now);
        // The scan let go of the loop and the place noted before. In the
        // library nothing notes them again.
        this.viewer
            .film_of(
                &mut this.base.lib,
                &this.base.settings,
                &mut this.base.record,
                &this.base.nav,
                &mut this.base.ingest,
                &this.base.home,
                &mut this.base.window,
                &mut this.base.tagging,
                &mut this.base.input,
                ix,
            )
            .keep_loop();
        this.viewer.panes.note_video_place(&mut this.base.lib, &mut this.base.record, ix, crate::app::now_secs());
    });
}

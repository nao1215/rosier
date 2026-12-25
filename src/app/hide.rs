//! Delete in the viewer hides the file on screen, and Ctrl+Z brings it back.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::Context;

use super::{Rosier, Screen};
use crate::render_images::drop_images;

/// How long the note about a hidden file stays, and Ctrl+Z brings it back. In a
/// devtools build it is ROSIER_UNDO_MS, for a screenshot test to find it there
/// on a slow runner.
fn undo_time() -> Duration {
    #[cfg(feature = "devtools")]
    if let Some(ms) = std::env::var("ROSIER_UNDO_MS").ok().and_then(|v| v.parse().ok()) {
        return Duration::from_millis(ms);
    }
    Duration::from_secs(5)
}

/// The file hidden last from the viewer.
pub(crate) struct JustHidden {
    path: PathBuf,
    pub(crate) pane: usize,
    /// Its place in the pane's list.
    pos: usize,
    at: Instant,
}

impl Rosier {
    /// Hides the picture or video on screen in pane `ix`, which goes on to the
    /// next file. A page of a book is left alone, and so is a file only looked
    /// at, which the library does not hold.
    pub(crate) fn hide_shown(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(i) = self.mark_target(ix).filter(|_| self.panes[ix].book.is_none()) else { return };
        let Some(entry) = self.lib.entries.get(i).filter(|e| crate::library::kept(e.id)) else { return };
        let path = entry.path.clone();
        // Where a video stopped is kept with it.
        self.note_video_places();
        if !self.lib.is_hidden(i) {
            self.toggle_hidden(i, cx);
        }
        let p = &mut self.panes[ix];
        let pos = p.pos;
        let items: Vec<usize> = p.items.iter().copied().filter(|&k| k != i).collect();
        let next = pos.min(items.len().saturating_sub(1));
        p.replace_items(items, Some(next), true);
        p.shown = None;
        if p.items.is_empty() {
            let gone = p.take_images();
            p.video = None;
            p.source = None;
            drop_images(gone, cx);
        } else {
            self.load_current(ix, cx);
        }
        // Gone while the note shows.
        self.let_go_of_strip();
        let at = Instant::now();
        self.just_hidden = Some(JustHidden { path, pane: ix, pos, at });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(undo_time()).await;
            let _ = this.update(cx, |this, cx| {
                if this.just_hidden.as_ref().is_some_and(|h| h.at == at) {
                    this.just_hidden = None;
                    cx.notify();
                }
            });
        })
        .detach();
        if self.screen == Screen::Split && self.panes.iter().all(|p| p.current().is_none()) {
            self.go_browse(None, cx);
        }
        cx.notify();
    }

    /// Shows the file hidden last again, in the pane and place it had.
    pub(crate) fn unhide_last(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self.just_hidden.take() else { return };
        let Some(i) = self.lib.find(&last.path).filter(|&i| self.lib.is_hidden(i)) else { return };
        self.toggle_hidden(i, cx);
        if self.screen == Screen::Split
            && let Some(p) = self.panes.get_mut(last.pane).filter(|p| p.source.is_some())
        {
            let mut items: Vec<usize> = p.items.iter().copied().filter(|&k| k != i).collect();
            let at = last.pos.min(items.len());
            items.insert(at, i);
            p.replace_items(items, Some(at), true);
            p.shown = None;
            self.load_current(last.pane, cx);
        }
        cx.notify();
    }
}

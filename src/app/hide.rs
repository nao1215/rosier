//! Delete in the viewer hides the file on screen, and Ctrl+Z brings it back.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::Context;

use super::{Rosier, Screen};
use crate::library::PaneSource;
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
    /// The pane it was in, by its place in the split (see `Pane::place`), as
    /// its number changes when the split does.
    place: usize,
    /// Where it was in the pane's list, and in the order from before a shuffle.
    pos: usize,
    unshuffled_pos: Option<usize>,
    /// What the pane played, when this was all there was.
    emptied: Option<(PaneSource, bool)>,
    /// It was opened in private mode, which it still is when it comes back.
    private: bool,
    at: Instant,
}

impl Rosier {
    /// Hides the picture or video on screen in pane `ix`, which goes on to the
    /// next file. A page of a book is left alone, and so are a file only looked
    /// at, which the library does not hold, and one that is hidden already.
    pub(crate) fn hide_shown(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(i) = self.mark_target(ix).filter(|_| self.panes[ix].book.is_none()) else { return };
        let Some(entry) = self.lib.entries.get(i).filter(|e| crate::library::kept(e.id)) else { return };
        if self.lib.is_hidden(i) {
            return;
        }
        let path = entry.path.clone();
        // Where a video stopped is kept with it.
        self.note_video_places();
        self.toggle_hidden(i, cx);
        // It leaves the library's lists at once. A tile hidden there stays
        // until another list is chosen, but this one is not on show.
        for k in self.lib.raws_beside(i).into_iter().chain([i]) {
            if self.lib.is_hidden(k) {
                let id = self.lib.entries[k].id;
                self.lib.lingering.remove(&id);
            }
        }
        self.reshow();
        let place_in = |list: &[usize]| list.iter().position(|&k| k == i);
        let p = &self.panes[ix];
        let mut last = JustHidden {
            path,
            place: p.place,
            pos: p.pos,
            unshuffled_pos: p.unshuffled.as_deref().and_then(place_in),
            emptied: None,
            private: p.opened_private,
            at: Instant::now(),
        };
        let at = last.at;
        // The others go past it too, but for one that has it on screen.
        for k in 0..self.panes.len() {
            let p = &mut self.panes[k];
            if p.book.is_some() || !p.items.contains(&i) || (k != ix && p.current() == Some(i)) {
                continue;
            }
            let here = p.current().filter(|&c| c != i);
            let order = p.unshuffled.take();
            let items: Vec<usize> = p.items.iter().copied().filter(|&k| k != i).collect();
            let found = here.and_then(|c| items.iter().position(|&k| k == c));
            // Past the last one it is the one before.
            let next = p.pos.min(items.len().saturating_sub(1));
            p.replace_items(items, Some(found.unwrap_or(next)), true);
            p.unshuffled = order.map(|order| order.into_iter().filter(|&k| k != i).collect());
        }
        let p = &mut self.panes[ix];
        p.shown = None;
        if p.items.is_empty() {
            let gone = p.take_images();
            p.video = None;
            last.emptied = p.source.take().map(|s| (s, p.listed));
            drop_images(gone, cx);
        } else {
            self.load_current(ix, cx);
        }
        // Gone while the note shows.
        self.let_go_of_strip();
        self.just_hidden = Some(last);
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

    /// The pane the file hidden last was in, unless it is not on show or plays
    /// something else since.
    pub(crate) fn hidden_from(&self) -> Option<usize> {
        let last = self.just_hidden.as_ref()?;
        self.panes.iter().position(|p| p.place == last.place && p.source.is_some() == last.emptied.is_none())
    }

    /// Shows the file hidden last again, in the pane and place it had. In the
    /// library it is selected.
    pub(crate) fn unhide_last(&mut self, cx: &mut Context<Self>) {
        let pane = self.hidden_from();
        let Some(last) = self.just_hidden.take() else { return };
        let Some(i) = self.lib.find(&last.path).filter(|&i| self.lib.is_hidden(i)) else { return };
        self.toggle_hidden(i, cx);
        self.reshow();
        if self.screen == Screen::Browse && self.shown.contains(&i) {
            self.select(i);
        }
        if self.screen == Screen::Split
            && let Some(ix) = pane
        {
            let p = &mut self.panes[ix];
            if let Some((source, listed)) = last.emptied {
                (p.source, p.listed) = (Some(source), listed);
            }
            let without = |list: &[usize]| list.iter().copied().filter(|&k| k != i).collect::<Vec<_>>();
            let mut order = p.unshuffled.take().map(|order| without(&order));
            if let Some(order) = &mut order {
                order.insert(last.unshuffled_pos.unwrap_or(last.pos).min(order.len()), i);
            }
            let mut items = without(&p.items);
            let at = last.pos.min(items.len());
            items.insert(at, i);
            p.replace_items(items, Some(at), true);
            p.unshuffled = order;
            p.shown = None;
            self.load_current(ix, cx);
            self.panes[ix].opened_private |= last.private;
        }
        cx.notify();
    }
}

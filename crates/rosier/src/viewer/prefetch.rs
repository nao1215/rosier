//! Decoding ahead what a pane shows next, a picture or a view of a book, so a step to it shows it
//! at once. It reads the pane, the library and the settings, and keeps what comes back only if the
//! pane still wants it.

use gpui::Context;

use super::decode::{decode_pages, decode_ready};
use super::pages::book_key;
use super::work::run_for;
use super::{Viewer, page_long, view_long};
use crate::app::Rosier;
use crate::library::Library;
use crate::prefs::Settings;
use rosier_media::media::{Entry, Kind};

/// Decodes the picture pane `ix` shows next, so another step the same way (by key, button or
/// slideshow) shows it at once.
pub(crate) fn prefetch_picture(
    viewer: &mut Viewer,
    lib: &Library,
    settings: &Settings,
    ix: usize,
    cx: &mut Context<Rosier>,
) {
    #[cfg(feature = "devtools")]
    if crate::optrace::no_prefetch() {
        return;
    }
    if settings.save_memory {
        return;
    }
    let pane = &mut viewer.panes[ix];
    let Some(next) = pane.list_mut().peek(&mut viewer.rng).and_then(|p| pane.items.get(p).copied()) else {
        return;
    };
    let long = view_long(pane);
    let entry = &lib.entries()[next];
    if Some(next) == pane.current() || pane.ahead.is_ready(next) || entry.kind != Kind::Image {
        return;
    }
    let current = pane.current().and_then(|i| lib.path(i)).map(std::path::Path::to_path_buf);
    let entry = entry.clone();
    let read = entry.clone();
    let turn = rosier_media::turn::of(&entry.path);
    let gate = crate::probe::gate("prefetch");
    let work = gate.hold(async move { decode_ready(&read, long) });
    run_for(&viewer.panes[ix], cx, work, move |this, ix, res, _| {
        if let Ok(mut r) = res
                && !this.base.settings.save_memory
                && rosier_media::turn::of(&entry.path) == turn
                && this.viewer.panes[ix].current().and_then(|i| this.base.lib.path(i)) == current.as_deref()
                // Written over meanwhile, it is not what the file holds.
                && let Some(next) = this.base.lib.unchanged(&entry).filter(|i| this.viewer.panes[ix].items.contains(i))
        {
            r.entry = Some(next);
            this.viewer.panes[ix].ahead_mut().keep(r);
        }
    });
}

/// Decodes the next view of the book in pane `ix` ahead, so turning the page shows it at once.
///
/// Going back that is the one before, and the one after as well, for turning round, as a view
/// that was left is not kept.
pub(crate) fn prefetch_spread(
    viewer: &mut Viewer,
    lib: &Library,
    settings: &Settings,
    ix: usize,
    cx: &mut Context<Rosier>,
) {
    #[cfg(feature = "devtools")]
    if crate::optrace::no_prefetch() {
        return;
    }
    if settings.save_memory {
        return;
    }
    if viewer.panes[ix].went_back {
        prefetch_view(viewer, lib, ix, -1, cx);
    }
    prefetch_view(viewer, lib, ix, 1, cx);
}

/// Decodes the view one step (`delta`) from the one pane `ix` shows.
fn prefetch_view(viewer: &mut Viewer, lib: &Library, ix: usize, delta: isize, cx: &mut Context<Rosier>) {
    let p = &viewer.panes[ix];
    let Some(layout) = p.reading.layout else { return };
    let (start, n) = p.place();
    let Some(next) = layout.step_in(start, delta, n, &p.pages(lib).alone()) else {
        return;
    };
    let Some((pages, rtl)) = p.pages(lib).view_at(next) else { return };
    let long = page_long(p, pages.len());
    let crop = viewer.books.crops(lib, p);
    let key = book_key(&pages, rtl, long, crop);
    if viewer.panes[ix].ahead_mut().still_wants_book(&key) {
        return;
    }
    let read = pages.clone();
    let turns = |pages: &[Entry]| pages.iter().map(|e| rosier_media::turn::of(&e.path)).collect::<Vec<_>>();
    let turned = turns(&pages);
    let gate = crate::probe::gate("prefetch pages");
    let work = gate.hold(async move { decode_pages(&read, rtl, long, crop) });
    run_for(&viewer.panes[ix], cx, work, move |this, ix, res, _| {
        if let Ok(r) = res
            && !this.base.settings.save_memory
            && !pages.iter().any(|e| this.base.lib.rewritten(e))
            && turns(&pages) == turned
        {
            let p = &mut this.viewer.panes[ix];
            p.ahead_mut().keep_book(key, r);
        }
    });
}

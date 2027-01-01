//! How books are read in all the panes, and the small pictures of their pages.

use std::path::Path;
use std::sync::Arc;

use gpui::Context;

use crate::app::{PaneMenu, Rosier};
use crate::jobs;
use crate::library::Library;
use crate::pane::Pane;
use crate::pictures::Pictures;
use crate::render_images::Drawable;

/// How the panes show books that have nothing said for them, and what the lists of pages over a
/// book draw.
#[derive(Default)]
pub(crate) struct Books {
    /// Book pages are shown without their margins (the book menu).
    pub(super) crop_margins: bool,
    /// Wide book pages are shown as their two halves (the book menu).
    pub(super) split_wide: bool,
    /// The book's own page the filmstrip's menu is for, and where it was opened,
    /// in the strip's area.
    pub(super) menu_page: (usize, f32),
    /// How far the open table of contents is scrolled.
    pub(super) contents_scroll: gpui::ScrollHandle,
}

impl Books {
    /// Whether `pane` shows pages without the plain border around them, as said
    /// for its book, or for every book that has nothing said for it.
    pub(crate) fn crops(&self, lib: &Library, pane: &Pane) -> bool {
        let book = pane.reading.book.as_ref();
        book.and_then(|b| lib.crop_of(b.entry)).unwrap_or(self.crop_margins)
    }

    /// The small picture of the book's own page `page` in `pane`, once
    /// made.
    pub(crate) fn thumb(pictures: &Pictures, lib: &Library, pane: &Pane, page: usize) -> Option<Drawable> {
        let book = pane.reading.book.as_ref()?;
        pictures.menu_page(&lib.path(book.entry)?.join(book.own_pages().get(page)?))
    }

    /// Whether the small picture of the page at `path` is still to be made, which it is
    /// from now on. With many, those of the books that no pane has open go.
    fn wants_picture(pictures: &mut Pictures, panes: &[Pane], lib: &Library, path: &Path) -> bool {
        pictures.want_menu_page(path, || {
            let books = panes.iter().filter_map(|p| p.reading.book.as_ref());
            books.filter_map(|b| lib.path(b.entry)).map(Path::to_path_buf).collect()
        })
    }
}

impl Books {
    /// Makes the small pictures of pane `ix`'s bookmarked pages for the book
    /// menu, off the UI thread.
    pub(crate) fn make_bookmark_thumbs(
        panes: &[Pane],
        lib: &Library,
        pictures: &mut Pictures,
        record: &crate::record::Record,
        ix: usize,
        cx: &mut Context<Rosier>,
    ) {
        let marks: Vec<usize> =
            panes.get(ix).and_then(|p| p.pages(lib).bookmarks()).map_or_default(|m| m.iter().copied().collect());
        for page in marks {
            Self::make_bookmark_thumb(panes, lib, pictures, record, ix, page, cx);
        }
    }

    fn make_bookmark_thumb(
        panes: &[Pane],
        lib: &Library,
        pictures: &mut Pictures,
        record: &crate::record::Record,
        ix: usize,
        page: usize,
        cx: &mut Context<Rosier>,
    ) {
        let Some(book) = panes.get(ix).and_then(|p| p.reading.book.as_ref()) else { return };
        let Some(name) = book.own_pages().get(page) else { return };
        let entry = rosier_media::book::page_entry(&lib.entries()[book.entry], name);
        if !Self::wants_picture(pictures, panes, lib, &entry.path) {
            return;
        }
        // In private mode the picture stays in memory.
        let private = record.private();
        let keep = private.leaves(private.origin(), panes[ix].opened_private, lib, &entry.path);
        jobs::steps(cx, async move |this, cx| Pictures::make_menu_page(&this, entry, keep, cx).await);
    }

    /// Has the table of contents of pane `ix`, just opened, show the chapter
    /// being read, and makes the small pictures of its pages, the nearest to it
    /// first, for as long as it is open.
    pub(crate) fn open_contents(&mut self, panes: &[Pane], lib: &Library, ix: usize, cx: &mut Context<Rosier>) {
        let at = panes.get(ix).and_then(|p| p.pages(lib).chapter_shown()).unwrap_or(0);
        self.contents_scroll.scroll_to_item(at);
        let Some(book) = panes.get(ix).and_then(|p| p.reading.book.as_ref()) else { return };
        let mut near: Vec<usize> = (0..book.contents().len()).collect();
        near.sort_by_key(|k| k.abs_diff(at));
        let contents = book.contents().clone();
        jobs::steps(cx, async move |this, cx| {
            for k in near {
                let next = this.update(cx, |this, _| {
                    let book = this.viewer.panes.get(ix)?.reading.book.as_ref()?;
                    if !this.viewer.controls.menu_of(ix, PaneMenu::Contents) || !Arc::ptr_eq(book.contents(), &contents)
                    {
                        return None;
                    }
                    let name = book.own_pages().get(contents[k].page)?;
                    let page = rosier_media::book::page_entry(this.base.lib.entries().get(book.entry)?, name);
                    let wants =
                        Self::wants_picture(&mut this.base.pictures, &this.viewer.panes, &this.base.lib, &page.path);
                    Some(wants.then_some(page))
                });
                let page = match next {
                    Ok(Some(Some(page))) => page,
                    Ok(Some(None)) => continue,
                    _ => return,
                };
                // Not kept on disk: there can be hundreds.
                Pictures::make_menu_page(&this, page, None, cx).await;
            }
        });
    }
}

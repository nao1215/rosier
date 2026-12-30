//! How books are read in all the panes, and the small pictures of their pages.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{Context, RenderImage};

use crate::app::{Base, PaneMenu, Rosier};
use crate::jobs;
use crate::library::{Library, Replaced};
use crate::pane::Pane;
use crate::render_images::drop_images;
use rosier_media::media::Entry;

/// How many small pictures of pages are kept before those of closed books go.
const PAGE_PICTURES: usize = 300;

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
    /// Small pictures of pages for the bookmarks and the table of contents, by page path.
    pub(super) thumbs: HashMap<PathBuf, Option<Arc<RenderImage>>>,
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
    pub(crate) fn thumb(&self, lib: &Library, pane: &Pane, page: usize) -> Option<Arc<RenderImage>> {
        let book = pane.reading.book.as_ref()?;
        let path = lib.path(book.entry)?.join(book.own_pages().get(page)?);
        self.thumbs.get(&path).cloned().flatten()
    }

    /// Whether the small picture of the page at `path` is still to be made, which it is
    /// from now on. With many, those of the books that no pane has open go.
    fn wants_picture(&mut self, panes: &[Pane], lib: &Library, path: &Path, cx: &mut Context<Rosier>) -> bool {
        if self.thumbs.contains_key(path) {
            return false;
        }
        if self.thumbs.len() >= PAGE_PICTURES {
            let books = panes.iter().filter_map(|p| p.reading.book.as_ref());
            let open: Vec<PathBuf> = books.filter_map(|b| lib.path(b.entry)).map(Path::to_path_buf).collect();
            let gone = self.thumbs.extract_if(|page, _| !open.iter().any(|b| page.starts_with(b)));
            drop_images(gone.filter_map(|(_, image)| image).collect(), cx);
        }
        self.thumbs.insert(path.to_path_buf(), None);
        true
    }

    /// Lets go of the small pictures of the books written over as the library was replaced.
    pub(super) fn follow(&mut self, to: &Replaced) -> Vec<Arc<RenderImage>> {
        // These hold no number of a file.
        let Self { thumbs, crop_margins: _, split_wide: _, menu_page: _, contents_scroll: _ } = self;
        // The small pictures of a book's pages go with the book.
        let written_over = |page: &Path| {
            let book = page.ancestors().skip(1).find_map(|book| to.old.find(book));
            book.is_some_and(|i| to.unchanged(i).is_none())
        };
        thumbs.extract_if(|page, _| written_over(page)).filter_map(|(_, image)| image).collect()
    }
}

impl Books {
    /// Makes the small pictures of pane `ix`'s bookmarked pages for the book
    /// menu, off the UI thread.
    pub(crate) fn make_bookmark_thumbs(&mut self, panes: &[Pane], base: &Base, ix: usize, cx: &mut Context<Rosier>) {
        let marks: Vec<usize> =
            panes.get(ix).and_then(|p| p.pages(&base.lib).bookmarks()).map_or_default(|m| m.iter().copied().collect());
        for page in marks {
            self.make_bookmark_thumb(panes, base, ix, page, cx);
        }
    }

    fn make_bookmark_thumb(&mut self, panes: &[Pane], base: &Base, ix: usize, page: usize, cx: &mut Context<Rosier>) {
        let Some(book) = panes.get(ix).and_then(|p| p.reading.book.as_ref()) else { return };
        let Some(name) = book.own_pages().get(page) else { return };
        let entry = rosier_media::book::page_entry(&base.lib.entries()[book.entry], name);
        if !self.wants_picture(panes, &base.lib, &entry.path, cx) {
            return;
        }
        // In private mode the picture stays in memory.
        let keep = !base.saver.private()
            && !panes[ix].opened_private
            && !base.ingest.in_private_source(&base.lib, &entry.path);
        jobs::steps(cx, async move |this, cx| Self::make_page_picture(&this, entry, keep, cx).await);
    }

    async fn make_page_picture(this: &gpui::WeakEntity<Rosier>, page: Entry, keep: bool, cx: &mut gpui::AsyncApp) {
        let work = page.clone();
        let made = async move { crate::thumb::make_kept(&work, 96, keep).ok() };
        let image = cx.background_executor().spawn(made).await.and_then(crate::render_images::to_render_image);
        if let Ok(gate) = this.update(cx, |this, _| this.base.gate("page picture")) {
            gate.pass().await;
        }
        let _ = this.update(cx, |this, cx| {
            // Let go of meanwhile, it is made again when it is asked for. That of a book
            // written over since is not the page's.
            let old = this.base.lib.rewritten(&page);
            match this.viewer.books.thumbs.get_mut(&page.path) {
                Some(place) if place.is_none() && !old => *place = image,
                _ => drop_images(image.into_iter().collect(), cx),
            }
            cx.notify();
        });
    }

    /// Has the table of contents of pane `ix`, just opened, show the chapter
    /// being read, and makes the small pictures of its pages, the nearest to it
    /// first, for as long as it is open.
    pub(crate) fn open_contents(&mut self, panes: &[Pane], base: &Base, ix: usize, cx: &mut Context<Rosier>) {
        let at = panes.get(ix).and_then(|p| p.pages(&base.lib).chapter_shown()).unwrap_or(0);
        self.contents_scroll.scroll_to_item(at);
        let Some(book) = panes.get(ix).and_then(|p| p.reading.book.as_ref()) else { return };
        let mut near: Vec<usize> = (0..book.contents().len()).collect();
        near.sort_by_key(|k| k.abs_diff(at));
        let contents = book.contents().clone();
        jobs::steps(cx, async move |this, cx| {
            for k in near {
                let next = this.update(cx, |this, cx| {
                    let book = this.viewer.panes.get(ix)?.reading.book.as_ref()?;
                    if !this.viewer.controls.menu_of(ix, PaneMenu::Contents) || !Arc::ptr_eq(book.contents(), &contents)
                    {
                        return None;
                    }
                    let name = book.own_pages().get(contents[k].page)?;
                    let page = rosier_media::book::page_entry(this.base.lib.entries().get(book.entry)?, name);
                    Some(
                        this.viewer
                            .books
                            .wants_picture(&this.viewer.panes, &this.base.lib, &page.path, cx)
                            .then_some(page),
                    )
                });
                let page = match next {
                    Ok(Some(Some(page))) => page,
                    Ok(Some(None)) => continue,
                    _ => return,
                };
                // Not kept on disk: there can be hundreds.
                Self::make_page_picture(&this, page, false, cx).await;
            }
        });
    }
}

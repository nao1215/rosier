//! Small pictures of book pages for the bookmarks and the table of contents.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::app::Rosier;
use crate::library::Replaced;
use crate::render_images::{Drawable, to_render_image};
use rosier_media::media::Entry;

/// How many are kept before those of closed books go.
const PAGE_PICTURES: usize = 300;
/// Their size in pixels.
const SIDE: u32 = 96;

/// The pictures by page path. None for one being made, or that could not be.
#[derive(Default)]
pub(crate) struct MenuPages(HashMap<PathBuf, Option<Drawable>>);

impl MenuPages {
    /// Lets go of those of the books written over as the library was replaced.
    pub(super) fn follow(&mut self, to: &Replaced) {
        // The small pictures of a book's pages go with the book.
        let written_over = |page: &Path| {
            let book = page.ancestors().skip(1).find_map(|book| to.old.find(book));
            book.is_some_and(|i| to.unchanged(i).is_none())
        };
        self.0.retain(|page, _| !written_over(page));
    }
}

impl crate::pictures::Pictures {
    /// That of the page at `path`, once made.
    pub(crate) fn menu_page(&self, path: &Path) -> Option<Drawable> {
        self.menu_pages.0.get(path).cloned().flatten()
    }

    /// Whether that of the page at `path` is still to be made, which it is from now on. With many,
    /// those of the pages not under one of the books `open` gives go.
    pub(crate) fn want_menu_page(&mut self, path: &Path, open: impl FnOnce() -> Vec<PathBuf>) -> bool {
        let pages = &mut self.menu_pages.0;
        if pages.contains_key(path) {
            return false;
        }
        if pages.len() >= PAGE_PICTURES {
            let open = open();
            pages.retain(|page, _| open.iter().any(|b| page.starts_with(b)));
        }
        pages.insert(path.to_path_buf(), None);
        true
    }

    /// Makes that of `page` off the UI thread, kept on the disk only when `keep`.
    pub(crate) async fn make_menu_page(
        this: &gpui::WeakEntity<Rosier>,
        page: Entry,
        keep: Option<crate::private_mode::Leaves>,
        cx: &mut gpui::AsyncApp,
    ) {
        let work = page.clone();
        let made = async move { crate::thumb::make_kept(&work, SIDE, keep.is_some()).ok() };
        let image = cx.background_executor().spawn(made).await.and_then(to_render_image);
        if let Ok(gate) = this.update(cx, |_, _| crate::probe::gate("page picture")) {
            gate.pass().await;
        }
        let _ = this.update(cx, |this, cx| {
            // Let go of meanwhile, it is made again when it is asked for. That of a book
            // written over since is not the page's.
            let old = this.base.lib.rewritten(&page);
            let pages = &mut this.base.pictures.menu_pages.0;
            if let Some(place) = pages.get_mut(&page.path).filter(|p| p.is_none() && !old) {
                *place = image;
            }
            cx.notify();
        });
    }
}

#[cfg(test)]
impl crate::pictures::Pictures {
    pub(crate) fn menu_pages(&self) -> &HashMap<PathBuf, Option<Drawable>> {
        &self.menu_pages.0
    }
}

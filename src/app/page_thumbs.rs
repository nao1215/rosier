//! Small pictures of the pages of the book on screen, for its filmstrip.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui::{Context, RenderImage};

use super::Rosier;
use crate::media::Entry;
use crate::render_images::{drop_images, to_render_image};

/// Pages decoded at once. Turning a page reads the same archive, and must
/// not wait behind a strip full of them.
const WORKERS: usize = 2;
/// Pictures kept, about 30 MB of them on a screen of twice the density.
const KEPT: usize = 150;

/// A page by its name in the book and how it was turned (Ctrl+R).
type Page = (String, u8);

#[derive(Default)]
pub(crate) struct PageThumbs {
    /// The book they are of, as it was when opened, and their long side.
    of: Option<(Entry, u32)>,
    /// None for a page that has no picture: broken, or too slow to read.
    images: HashMap<Page, Option<Arc<RenderImage>>>,
    /// Those of `images`, the oldest first.
    order: VecDeque<Page>,
    /// The pages in the strip, which stay.
    shown: HashSet<Page>,
    /// Those of them still to be made, the nearest to the pointer first.
    wanted: VecDeque<Page>,
    making: HashSet<Page>,
    workers: usize,
}

impl PageThumbs {
    pub(crate) fn get(&self, book: &Entry, name: &str) -> Option<&Arc<RenderImage>> {
        self.images.get(&page_of(book, name))?.as_ref()
    }

    /// Whether pictures for the strip are still to come.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn busy(&self) -> bool {
        self.workers > 0
    }

    #[cfg(test)]
    pub(crate) fn shown_count(&self) -> usize {
        self.shown.len()
    }

    /// The next page to make, with the book and size it is for.
    fn next(&mut self) -> Option<(Entry, u32, Page)> {
        let (book, long) = self.of.clone()?;
        while let Some(page) = self.wanted.pop_front() {
            if !self.images.contains_key(&page) && self.making.insert(page.clone()) {
                return Some((book, long, page));
            }
        }
        None
    }

    /// Keeps the picture made for `page`. Returns those let go for it.
    fn keep(&mut self, page: Page, image: Option<Arc<RenderImage>>) -> Vec<Arc<RenderImage>> {
        self.images.insert(page.clone(), image);
        self.order.push_back(page);
        let mut gone = Vec::new();
        while self.order.len() > KEPT.max(self.shown.len()) {
            let Some(at) = self.order.iter().position(|p| !self.shown.contains(p)) else { break };
            let old = self.order.remove(at).and_then(|p| self.images.remove(&p));
            gone.extend(old.flatten());
        }
        gone
    }

    /// Forgets the book. Returns its pictures.
    fn clear(&mut self) -> Vec<Arc<RenderImage>> {
        self.of = None;
        self.order.clear();
        self.shown.clear();
        self.wanted.clear();
        self.making.clear();
        self.images.drain().filter_map(|(_, image)| image).collect()
    }
}

fn page_of(book: &Entry, name: &str) -> Page {
    (name.to_owned(), crate::turn::of(&book.path.join(name)))
}

/// The page's picture, `long` pixels on its longer side. None too for a
/// book that is unpacked from its start again for every page: a strip of
/// them would hold up the page being read for minutes.
fn make(book: &Entry, name: &str, long: u32) -> Option<crate::pixels::Bgra> {
    if crate::book::starts_over(&book.path) {
        return None;
    }
    crate::thumb::decode_first_for_tile(&crate::book::page_entry(book, name), long).ok().map(|d| d.image)
}

impl Rosier {
    /// The filmstrip shows the pages `names` of `book`, the nearest to the
    /// pointer first, up to `long` pixels long: makes those it lacks, off the
    /// UI thread.
    pub(crate) fn want_page_thumbs(&mut self, book: &Entry, names: &[&str], long: u32, cx: &mut Context<Self>) {
        let same = |(e, side): &(Entry, u32)| {
            *side == long
                && (&e.path, e.size, e.mtime, e.mtime_ns) == (&book.path, book.size, book.mtime, book.mtime_ns)
        };
        if !self.page_thumbs.of.as_ref().is_some_and(same) {
            self.forget_page_thumbs(cx);
            self.page_thumbs.of = Some((book.clone(), long));
        }
        let t = &mut self.page_thumbs;
        let pages: Vec<Page> = names.iter().map(|name| page_of(book, name)).collect();
        t.wanted = pages.iter().filter(|p| !t.images.contains_key(p) && !t.making.contains(p)).cloned().collect();
        t.shown = pages.into_iter().collect();
        for _ in t.workers..WORKERS.min(t.workers + t.wanted.len()) {
            self.page_thumbs.workers += 1;
            cx.spawn(async move |this, cx| {
                loop {
                    let next = this.update(cx, |this, cx| {
                        let next = this.page_thumbs.next();
                        if next.is_none() {
                            this.page_thumbs.workers -= 1;
                            cx.notify();
                        }
                        next
                    });
                    let Ok(Some((book, long, page))) = next else { return };
                    let (from, name) = (book.clone(), page.0.clone());
                    let made = cx.background_executor().spawn(async move { make(&from, &name, long) }).await;
                    let _ = this.update(cx, |this, cx| {
                        // The strip may be another book's by now.
                        if !this.page_thumbs.of.as_ref().is_some_and(|(e, side)| e.path == book.path && *side == long)
                            || !this.page_thumbs.making.remove(&page)
                        {
                            return;
                        }
                        let gone = this.page_thumbs.keep(page, made.and_then(to_render_image));
                        drop_images(gone, cx);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    /// Lets the pictures go: another book is on screen, or none.
    pub(crate) fn forget_page_thumbs(&mut self, cx: &mut Context<Self>) {
        drop_images(self.page_thumbs.clear(), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(k: usize) -> Page {
        (format!("{k}.jpg"), 0)
    }

    /// The oldest go first, never one in the strip.
    #[test]
    fn pages_in_the_strip_are_kept() {
        let mut t = PageThumbs { shown: HashSet::from([page(0), page(1)]), ..Default::default() };
        for k in 0..KEPT + 10 {
            t.keep(page(k), None);
        }
        assert_eq!((t.images.len(), t.order.len()), (KEPT, KEPT));
        assert!(t.images.contains_key(&page(0)) && t.images.contains_key(&page(1)), "in the strip");
        assert!(!t.images.contains_key(&page(2)), "the oldest of the others");
    }

    /// A page is made once, though two workers ask.
    #[test]
    fn a_page_is_given_to_one_worker() {
        let book =
            Entry { id: 1, path: "/b.cbz".into(), kind: crate::media::Kind::Book, size: 1, mtime: 1, mtime_ns: 0 };
        let mut t = PageThumbs { of: Some((book, 140)), ..Default::default() };
        t.wanted = VecDeque::from([page(3), page(3), page(4)]);
        assert_eq!(t.next().unwrap().2, page(3));
        assert_eq!(t.next().unwrap().2, page(4));
        assert!(t.next().is_none());
    }

    /// How long a strip's pages take, one after another.
    #[test]
    #[ignore = "a measurement, requires ROSIER_STRIP_BOOK"]
    fn time_of_a_strip() {
        let path = std::path::PathBuf::from(std::env::var("ROSIER_STRIP_BOOK").unwrap());
        let book = Entry { id: 1, path, kind: crate::media::Kind::Book, size: 1, mtime: 1, mtime_ns: 0 };
        let names = crate::book::pages(&book.path).unwrap();
        for long in [140, 280] {
            let from = std::time::Instant::now();
            let made = names[90..107].iter().filter(|n| make(&book, n, long).is_some()).count();
            println!("{made} of 17 pages, {long} px: {:?}", from.elapsed());
        }
    }
}

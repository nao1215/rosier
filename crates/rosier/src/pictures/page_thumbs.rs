//! Small pictures of the pages of the book on screen, for its filmstrip.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui::{Context, RenderImage};

use crate::app::Rosier;
use crate::jobs;
use crate::render_images::{drop_images, to_render_image};
use rosier_media::media::Entry;

/// Pages decoded at once. Turning a page reads the same archive, and must
/// not wait behind a strip full of them.
const WORKERS: usize = 2;
/// Pictures kept, about 30 MB of them on a screen of twice the density.
const KEPT: usize = 150;

/// A page by its name in the book and how it was turned (Ctrl+R).
type Page = (String, u8);

#[derive(Default)]
pub(crate) struct PageThumbs {
    /// The book the pictures are of, as it was when opened, and their long side
    /// in pixels.
    of: Option<(Entry, u32)>,
    /// The pictures by page. None for a page that has none, being broken or too
    /// slow to read.
    images: HashMap<Page, Option<Arc<RenderImage>>>,
    /// The pages in `images`, the oldest first.
    order: VecDeque<Page>,
    /// The pages in the strip, whose pictures are never let go.
    shown: HashSet<Page>,
    /// The pages in the strip still to be made, the nearest to the pointer
    /// first.
    wanted: VecDeque<Page>,
    making: HashSet<Page>,
    workers: usize,
    /// Goes up when the book or the size changes, so a page still being made
    /// for the one before is not taken for this one's.
    epoch: u64,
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

    /// Stops making pictures while the strip is not on screen.
    pub(crate) fn rest(&mut self) {
        self.wanted.clear();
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

    /// Whether `page`, asked for at `epoch`, is still waited for. It no longer
    /// is after this.
    fn arrived(&mut self, epoch: u64, page: &Page) -> bool {
        epoch == self.epoch && self.making.remove(page)
    }

    /// Keeps the picture made for `page`. Returns the pictures let go to make
    /// room for it.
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
        self.epoch += 1;
        self.order.clear();
        self.shown.clear();
        self.wanted.clear();
        self.making.clear();
        self.images.drain().filter_map(|(_, image)| image).collect()
    }
}

fn page_of(book: &Entry, name: &str) -> Page {
    (name.to_owned(), rosier_media::turn::of(&book.path.join(name)))
}

/// Makes the page's picture, `long` pixels on its longer side.
///
/// None also for a book that is unpacked from its start again for every page,
/// because a strip of them would hold up the page being read for minutes.
fn make(book: &Entry, name: &str, long: u32) -> Option<rosier_media::pixels::Bgra> {
    if rosier_media::book::starts_over(&book.path, name) {
        return None;
    }
    rosier_media::picture::decode_first_for_tile(&rosier_media::book::page_entry(book, name), long)
        .ok()
        .map(|d| d.image)
}

impl crate::pictures::Pictures {
    /// Lets the pictures go, as another book is on screen, or none.
    pub(crate) fn forget_page_thumbs(&mut self, cx: &mut Context<Rosier>) {
        drop_images(self.page_thumbs.clear(), cx);
    }
}

impl crate::pictures::Pictures {
    /// Makes the pictures the filmstrip lacks, off the UI thread. It shows the
    /// pages `names` of `book`, the nearest to the pointer first, up to `long`
    /// pixels long.
    pub(crate) fn want_page_thumbs(&mut self, book: &Entry, names: &[&str], long: u32, cx: &mut Context<Rosier>) {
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
            jobs::steps(cx, async move |this, cx| {
                loop {
                    let next = this.update(cx, |this, cx| {
                        let next = this.base.pictures.page_thumbs.next();
                        if next.is_none() {
                            this.base.pictures.page_thumbs.workers -= 1;
                            cx.notify();
                        }
                        next.map(|next| (this.base.pictures.page_thumbs.epoch, next))
                    });
                    let Ok(Some((epoch, (book, long, page)))) = next else { return };
                    let name = page.0.clone();
                    let made = cx.background_executor().spawn(async move { make(&book, &name, long) }).await;
                    let _ = this.update(cx, |this, cx| {
                        if !this.base.pictures.page_thumbs.arrived(epoch, &page) {
                            return;
                        }
                        let gone = this.base.pictures.page_thumbs.keep(page, made.and_then(to_render_image));
                        drop_images(gone, cx);
                        cx.notify();
                    });
                }
            });
        }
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

    fn strip_of_a_book() -> PageThumbs {
        let kind = rosier_media::media::Kind::Book;
        let book = Entry { id: 1, path: "/b.cbz".into(), kind, size: 1, mtime: 1, mtime_ns: 0 };
        PageThumbs { of: Some((book, 140)), ..Default::default() }
    }

    /// When the book was written over while a page was made, the old page does
    /// not go in the new book's strip, nor keep its page out.
    #[test]
    fn a_page_of_the_book_before_is_left_out() {
        let mut t = strip_of_a_book();
        t.wanted.push_back(page(3));
        let (before, of) = (t.epoch, t.of.clone());
        t.next().unwrap();
        t.clear();
        t.of = of;
        t.wanted.push_back(page(3));
        t.next().unwrap();
        assert!(!t.arrived(before, &page(3)), "from the book before");
        assert!(t.arrived(t.epoch, &page(3)), "still waited for");
    }

    #[test]
    fn a_strip_off_the_screen_asks_for_no_more() {
        let mut t = strip_of_a_book();
        t.wanted = VecDeque::from([page(3), page(4)]);
        t.next().unwrap();
        t.rest();
        assert!(t.next().is_none());
        assert!(t.arrived(0, &page(3)), "the one under way is kept");
    }

    /// A page is made once, though two workers ask.
    #[test]
    fn a_page_is_given_to_one_worker() {
        let mut t = strip_of_a_book();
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
        let book = Entry { id: 1, path, kind: rosier_media::media::Kind::Book, size: 1, mtime: 1, mtime_ns: 0 };
        let names = rosier_media::book::pages(&book.path).unwrap();
        for long in [140, 280] {
            let from = std::time::Instant::now();
            let made = names[90..107].iter().filter(|n| make(&book, n, long).is_some()).count();
            println!("{made} of 17 pages, {long} px: {:?}", from.elapsed());
        }
    }
}

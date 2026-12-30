//! The images a pane holds, both on screen and decoded ahead, and how it lets go of them.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, RenderImage};

use super::{Crisp, Pane, READY_MAX, Ready, StripPage, Tones};
use crate::render_images::drop_images;

/// A book view's pages, direction and decode size.
pub type BookKey = (Vec<PathBuf>, bool, u32, bool);

/// Images that a pane lets go of go back to the renderer here, so its callers need not do it.
impl Pane {
    /// Hands `images` back to the renderer, but for those the pane still shows or keeps.
    pub(super) fn let_go(&self, images: impl IntoIterator<Item = Arc<RenderImage>>, cx: &mut App) {
        let mut gone: Vec<Arc<RenderImage>> = Vec::new();
        for image in images {
            if !self.retains_image(&image) && !gone.iter().any(|other| Arc::ptr_eq(other, &image)) {
                gone.push(image);
            }
        }
        drop_images(gone, cx);
    }

    /// Keeps a book view decoded ahead.
    pub fn keep_book_ready(&mut self, key: BookKey, r: Ready, cx: &mut App) {
        let kept = &mut self.state.ahead.s.book_ready;
        let mut out: Vec<_> = kept.extract_if(.., |(k, _)| *k == key).collect();
        kept.push((key, r));
        out.extend(kept.drain(..kept.len().saturating_sub(2)));
        self.let_go(out.into_iter().map(|(_, r)| r.image), cx);
    }

    /// Keeps `r` ready, replacing an older copy of the same entry.
    pub fn keep(&mut self, r: Ready, cx: &mut App) {
        let kept = &mut self.state.ahead.s.ready;
        let mut out: Vec<_> =
            kept.iter().position(|o| o.entry == r.entry).map(|k| kept.remove(k)).into_iter().collect();
        kept.push(r);
        out.extend(kept.drain(..kept.len().saturating_sub(READY_MAX)));
        self.let_go(out.into_iter().map(|r| r.image), cx);
    }

    /// Lets go of the pictures kept ready beside what is shown.
    pub fn clear_ready(&mut self, cx: &mut App) {
        let ahead = std::mem::take(&mut self.state.ahead.s);
        let books = ahead.book_ready.into_iter().map(|(_, r)| r);
        self.let_go(ahead.ready.into_iter().chain(books).map(|r| r.image), cx);
    }

    /// Lets go of the pages of the column that `goes` picks.
    pub fn leave_pages(&mut self, goes: impl FnMut(&mut StripPage) -> bool, cx: &mut App) {
        let gone: Vec<_> = self.state.reading.s.column.pages.extract_if(.., goes).map(|s| s.image).collect();
        self.let_go(gone, cx);
    }

    /// Takes a page of the column, or a sharper decode of one it has.
    pub fn take_page(&mut self, page: StripPage, cx: &mut App) {
        let pages = &mut self.state.reading.s.column.pages;
        match pages.iter_mut().find(|s| s.path == page.path) {
            Some(s) => {
                let old = std::mem::replace(s, page).image;
                self.let_go([old], cx);
            }
            None => pages.push(page),
        }
    }

    /// Lets go of the sharp pictures `goes` picks. Returns whether there were any.
    pub fn drop_crisps(&mut self, goes: impl FnMut(&mut Crisp) -> bool, cx: &mut App) -> bool {
        let gone: Vec<_> = self.state.crisps.extract_if(.., goes).filter_map(|c| c.image).collect();
        let any = !gone.is_empty();
        self.let_go(gone, cx);
        any
    }

    /// Takes a sharp picture in place of those of the same one.
    pub fn take_crisp(&mut self, crisp: Crisp, cx: &mut App) {
        self.drop_crisps(|c| c.of == crisp.of, cx);
        self.state.crisps.push(crisp);
    }

    /// Takes the tones of the picture on screen.
    pub fn take_tones(&mut self, tones: Tones, cx: &mut App) {
        let old = self.state.tones.replace(tones);
        self.let_go(old.and_then(|t| t.mask), cx);
    }

    /// Lets go of a picture that began to fade out more than `after` ago. Returns whether it had
    /// a sharp one.
    pub fn end_fade(&mut self, after: Duration, cx: &mut App) -> bool {
        let Some((old, _)) = self.state.screen.s.fade_from.take_if(|(_, at)| at.elapsed() >= after) else {
            return false;
        };
        let sharp = self.crisps.iter().any(|c| c.of == old.id);
        self.let_go([old], cx);
        sharp
    }

    /// Whether an image is still displayed or cached by this pane.
    fn retains_image(&self, image: &Arc<RenderImage>) -> bool {
        [
            self.screen.frame.as_ref(),
            self.screen.fade_from.as_ref().map(|v| &v.0),
            self.screen.glass.as_ref(),
            self.motion.frame.as_ref(),
            self.tones.as_ref().and_then(|t| t.mask.as_ref()),
            self.sharp.cut.as_ref().map(|v| &v.0),
            self.around.image.as_ref(),
            self.play.seek_preview.image.as_ref().map(|v| &v.1),
        ]
        .into_iter()
        .flatten()
        .chain(self.ahead.ready.iter().map(|r| &r.image))
        .chain(self.ahead.book_ready.iter().map(|(_, r)| &r.image))
        .chain(self.reading.column.pages.iter().map(|s| &s.image))
        .any(|retained| Arc::ptr_eq(retained, image))
    }

    /// Lets go of every image, once even when caches share the frame.
    pub fn drop_every_image(&mut self, cx: &mut App) {
        let mut images = Vec::new();
        let mut add = |image: Arc<RenderImage>| {
            if !images.iter().any(|old| Arc::ptr_eq(old, &image)) {
                images.push(image);
            }
        };
        for image in [
            self.state.screen.s.frame.take(),
            self.state.screen.s.next_frame.take().map(|w| w.1),
            self.state.screen.s.glass.take(),
            self.state.motion.frame.take(),
            self.state.tones.take().and_then(|t| t.mask),
            self.state.screen.s.fade_from.take().map(|v| v.0),
            self.state.sharp.cut.take().map(|v| v.0),
            self.state.around.image.take(),
            self.state.play.s.seek_preview.image.take().map(|v| v.1),
        ]
        .into_iter()
        .flatten()
        {
            add(image);
        }
        for page in self.state.reading.s.column.pages.drain(..) {
            add(page.image);
        }
        for ready in self.state.ahead.s.ready.drain(..).chain(self.state.ahead.s.book_ready.drain(..).map(|(_, r)| r)) {
            add(ready.image);
        }
        for image in self.state.crisps.drain(..).filter_map(|c| c.image) {
            add(image);
        }
        drop_images(images, cx);
    }
}

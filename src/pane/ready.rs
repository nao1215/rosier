//! The images of a pane, which are those decoded ahead and what is on screen.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::RenderImage;

use super::{Pane, READY_MAX, Ready};

/// A book view's pages, direction and decode size.
pub type BookKey = (Vec<PathBuf>, bool, u32, bool);

impl Pane {
    /// Takes the ready picture of `entry` if it was decoded at `long` or
    /// sharper.
    pub fn take_ready(&mut self, entry: usize, long: u32) -> Option<Ready> {
        let k = self.ready.iter().position(|r| r.entry == entry && r.long >= long)?;
        Some(self.ready.remove(k))
    }

    /// Takes the book view decoded ahead for `key`, if there is one.
    pub fn take_book_ready(&mut self, key: &BookKey) -> Option<Ready> {
        let k = self.book_ready.iter().position(|(k2, _)| k2 == key)?;
        Some(self.book_ready.remove(k).1)
    }

    /// Whether the book view for `key` is decoded already. It is wanted now, so
    /// the others go first when another comes.
    pub fn still_wants_book(&mut self, key: &BookKey) -> bool {
        let Some(k) = self.book_ready.iter().position(|(k2, _)| k2 == key) else { return false };
        let wanted = self.book_ready.remove(k);
        self.book_ready.push(wanted);
        true
    }

    /// Keeps a book view decoded ahead. Returns the images let go.
    pub fn keep_book_ready(&mut self, key: BookKey, r: Ready) -> Vec<Arc<RenderImage>> {
        let mut out = Vec::new();
        self.book_ready.retain(|(k, old)| {
            let same = *k == key;
            if same {
                out.push(old.image.clone());
            }
            !same
        });
        self.book_ready.push((key, r));
        while self.book_ready.len() > 2 {
            out.push(self.book_ready.remove(0).1.image);
        }
        out.retain(|i| !self.retains_image(i));
        out
    }

    pub fn is_ready(&self, entry: usize) -> bool {
        self.ready.iter().any(|r| r.entry == entry)
    }

    /// Keeps `r` ready, replacing an older copy of the same entry. Returns
    /// the images let go, for the renderer to free.
    pub fn keep(&mut self, r: Ready) -> Vec<Arc<RenderImage>> {
        let mut out: Vec<Arc<RenderImage>> = Vec::new();
        if let Some(k) = self.ready.iter().position(|o| o.entry == r.entry) {
            out.push(self.ready.remove(k).image);
        }
        self.ready.push(r);
        while self.ready.len() > READY_MAX {
            out.push(self.ready.remove(0).image);
        }
        // The picture on screen stays with the renderer.
        out.retain(|i| !self.retains_image(i));
        out
    }

    /// Lets go of every ready picture, as the file list changed. Returns their
    /// images.
    pub fn clear_ready(&mut self) -> Vec<Arc<RenderImage>> {
        let ready = std::mem::take(&mut self.ready);
        let ahead = std::mem::take(&mut self.book_ready);
        ready
            .into_iter()
            .chain(ahead.into_iter().map(|(_, r)| r))
            .map(|r| r.image)
            .filter(|i| !self.retains_image(i))
            .collect()
    }

    /// Whether an image is still displayed or cached by this pane.
    pub fn retains_image(&self, image: &Arc<RenderImage>) -> bool {
        [
            self.frame.as_ref(),
            self.fade_from.as_ref().map(|v| &v.0),
            self.glass.as_ref(),
            self.motion.frame.as_ref(),
            self.tones.as_ref().and_then(|t| t.mask.as_ref()),
            self.sharp.cut.as_ref().map(|v| &v.0),
            self.around.image.as_ref(),
            self.seek_preview.image.as_ref().map(|v| &v.1),
        ]
        .into_iter()
        .flatten()
        .chain(self.ready.iter().map(|r| &r.image))
        .chain(self.book_ready.iter().map(|(_, r)| &r.image))
        .chain(self.column.pages.iter().map(|s| &s.image))
        .any(|retained| Arc::ptr_eq(retained, image))
    }

    /// Takes the pictures kept ready beside what is shown, to let go of.
    pub fn take_all_ready(&mut self) -> Vec<Arc<RenderImage>> {
        let ready = self.ready.drain(..).chain(self.book_ready.drain(..).map(|(_, r)| r));
        let images: Vec<_> = ready.map(|r| r.image).collect();
        images.into_iter().filter(|image| !self.retains_image(image)).collect()
    }

    /// Takes every uploaded image, once even when caches share the frame.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        let mut images = Vec::new();
        let mut add = |image: Arc<RenderImage>| {
            if !images.iter().any(|old| Arc::ptr_eq(old, &image)) {
                images.push(image);
            }
        };
        for image in [
            self.frame.take(),
            self.next_frame.waiting.take().map(|w| w.1),
            self.glass.take(),
            self.motion.frame.take(),
            self.tones.take().and_then(|t| t.mask),
            self.fade_from.take().map(|v| v.0),
            self.sharp.cut.take().map(|v| v.0),
            self.around.image.take(),
            self.seek_preview.image.take().map(|v| v.1),
        ]
        .into_iter()
        .flatten()
        {
            add(image);
        }
        for page in self.column.pages.drain(..) {
            add(page.image);
        }
        for ready in self.ready.drain(..).chain(self.book_ready.drain(..).map(|(_, r)| r)) {
            add(ready.image);
        }
        for image in self.crisps.drain(..).filter_map(|c| c.image) {
            add(image);
        }
        images
    }
}

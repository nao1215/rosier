//! The images a pane holds, both on screen and decoded ahead.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::RenderImage;

use super::{Pane, READY_MAX, Ready};

/// A book view's pages, direction and decode size.
pub type BookKey = (Vec<PathBuf>, bool, u32, bool);

impl Pane {
    /// Keeps a book view decoded ahead. Returns the images let go.
    pub fn keep_book_ready(&mut self, key: BookKey, r: Ready) -> Vec<Arc<RenderImage>> {
        let mut out = Vec::new();
        self.state.ahead.s.book_ready.retain(|(k, old)| {
            let same = *k == key;
            if same {
                out.push(old.image.clone());
            }
            !same
        });
        self.state.ahead.s.book_ready.push((key, r));
        while self.ahead.book_ready.len() > 2 {
            out.push(self.state.ahead.s.book_ready.remove(0).1.image);
        }
        out.retain(|i| !self.retains_image(i));
        out
    }

    /// Keeps `r` ready, replacing an older copy of the same entry. Returns
    /// the images let go, for the renderer to free.
    pub fn keep(&mut self, r: Ready) -> Vec<Arc<RenderImage>> {
        let mut out: Vec<Arc<RenderImage>> = Vec::new();
        if let Some(k) = self.ahead.ready.iter().position(|o| o.entry == r.entry) {
            out.push(self.state.ahead.s.ready.remove(k).image);
        }
        self.state.ahead.s.ready.push(r);
        while self.ahead.ready.len() > READY_MAX {
            out.push(self.state.ahead.s.ready.remove(0).image);
        }
        // The picture on screen stays with the renderer.
        out.retain(|i| !self.retains_image(i));
        out
    }

    /// Takes the pictures kept ready beside what is shown, to let go of.
    pub fn clear_ready(&mut self) -> Vec<Arc<RenderImage>> {
        let ready = std::mem::take(&mut self.state.ahead.s.ready);
        let ahead = std::mem::take(&mut self.state.ahead.s.book_ready);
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

    /// Takes every uploaded image, once even when caches share the frame.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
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
        images
    }
}

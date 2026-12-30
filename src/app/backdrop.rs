//! The backdrop of the library, a wash of the selection's colors.

use std::sync::Arc;

use gpui::{Context, RenderImage};

use super::{Rosier, no_backdrop};
use crate::entries::EntryIx;
use crate::render_images::{clear_image, swap_image, to_render_image};
use crate::{glass, thumb};

/// The latest backdrop and the file it was made from.
#[derive(Default)]
pub(crate) struct Backdrop {
    /// Drawn behind the glass panels.
    pub(crate) image: Option<Arc<RenderImage>>,
    /// The id and version of that file.
    of: Option<(i64, crate::media::Version)>,
    size: (u32, u32),
    /// Whether the one for `of` is being made.
    making: bool,
    /// Whether the thumbnail of `of` was not cached yet. The backdrop is made once it is.
    missing: bool,
}

impl Backdrop {
    /// Whether one is being made.
    #[cfg(feature = "devtools")]
    pub(super) fn making(&self) -> bool {
        self.making
    }
}

impl Rosier {
    /// Whether the backdrop is of the file at `i` as it is now, made or being made.
    pub(super) fn has_backdrop_of(&self, i: EntryIx) -> bool {
        let of = self.window.backdrop.of.zip(self.lib.entries.get(i));
        of.is_some_and(|((id, version), e)| id == e.id && version.same_as(e.version()))
    }

    /// Refreshes the backdrop when the selection moves.
    pub(crate) fn update_backdrop(&mut self, size: (u32, u32), cx: &mut Context<Self>) {
        if self.window.backdrop.size != size {
            self.window.backdrop.size = size;
            self.window.backdrop.of = None;
        }
        let Some(i) = self.browser.selected else { return };
        if self.has_backdrop_of(i) || self.window.backdrop.making || no_backdrop() {
            return;
        }
        let Some(entry) = self.lib.entries.get(i).cloned() else { return };
        self.window.backdrop.of = Some((entry.id, entry.version()));
        self.window.backdrop.making = true;
        self.window.backdrop.missing = false;
        let side = self.pictures.thumbs.side();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    // The justified grid makes only whole-picture thumbnails.
                    thumb::cached(&entry, thumb::SQUARE_PX)
                        .or_else(|| thumb::cached(&entry, side))
                        .map(|b| glass::ambient(&b, size))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.window.backdrop.making = false;
                // The selection moved on meanwhile, or its file was written over: make
                // the one for it.
                if !this.browser.selected.is_some_and(|i| this.has_backdrop_of(i)) || this.window.backdrop.size != size
                {
                    this.window.backdrop.of = None;
                    cx.notify();
                    return;
                }
                match res.and_then(to_render_image) {
                    Some(image) => swap_image(&mut this.window.backdrop.image, image, cx),
                    // Made from the tile's cached thumbnail: none yet (a new
                    // library). It is tried again when the tile's thumbnail
                    // arrives; meanwhile no backdrop rather than the last
                    // selection's.
                    None => {
                        this.window.backdrop.missing = true;
                        clear_image(this.window.backdrop.image.take(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Has the backdrop made when the selection's thumbnail arrives, which is the file at `i`. A
    /// lookup under way may have missed it, so that one is done again too.
    pub(super) fn backdrop_may_be_made(&mut self, i: EntryIx) {
        if (self.window.backdrop.missing || self.window.backdrop.making) && self.has_backdrop_of(i) {
            self.window.backdrop.missing = false;
            self.window.backdrop.of = None;
        }
    }
}

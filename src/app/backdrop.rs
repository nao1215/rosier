//! The backdrop of the library, which is the selection blurred to a wash of its
//! colors.

use std::sync::Arc;

use gpui::{Context, RenderImage};

use super::{Rosier, no_backdrop};
use crate::render_images::{clear_image, swap_image, to_render_image};
use crate::{glass, thumb};

/// The backdrop made last, and the file it is of.
#[derive(Default)]
pub(crate) struct Backdrop {
    /// It lies behind the glass panels.
    pub(crate) image: Option<Arc<RenderImage>>,
    /// The file it is of, by its id, as that was then.
    of: Option<(i64, crate::media::Version)>,
    size: (u32, u32),
    /// The one for `of` is being made.
    making: bool,
    /// The thumbnail of `of` was not cached yet. It is tried again when it is.
    missing: bool,
}

impl Backdrop {
    /// Whether one is being made.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn making(&self) -> bool {
        self.making
    }
}

impl Rosier {
    /// Whether the backdrop is of the file at `i` as it is now, made or being made.
    pub(super) fn has_backdrop_of(&self, i: usize) -> bool {
        let of = self.backdrop.of.zip(self.lib.entries.get(i));
        of.is_some_and(|((id, version), e)| id == e.id && version.same_as(e.version()))
    }

    /// Refreshes the backdrop when the selection moves.
    pub(crate) fn update_backdrop(&mut self, size: (u32, u32), cx: &mut Context<Self>) {
        if self.backdrop.size != size {
            self.backdrop.size = size;
            self.backdrop.of = None;
        }
        let Some(i) = self.selected else { return };
        if self.has_backdrop_of(i) || self.backdrop.making || no_backdrop() {
            return;
        }
        let Some(entry) = self.lib.entries.get(i).cloned() else { return };
        self.backdrop.of = Some((entry.id, entry.version()));
        self.backdrop.making = true;
        self.backdrop.missing = false;
        let side = self.thumbs.side();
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
                this.backdrop.making = false;
                // The selection moved on meanwhile, or its file was written over: make
                // the one for it.
                if !this.selected.is_some_and(|i| this.has_backdrop_of(i)) || this.backdrop.size != size {
                    this.backdrop.of = None;
                    cx.notify();
                    return;
                }
                match res.and_then(to_render_image) {
                    Some(image) => swap_image(&mut this.backdrop.image, image, cx),
                    // Made from the tile's cached thumbnail: none yet (a new
                    // library). It is tried again when the tile's thumbnail
                    // arrives; meanwhile no backdrop rather than the last
                    // selection's.
                    None => {
                        this.backdrop.missing = true;
                        clear_image(this.backdrop.image.take(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Has the backdrop made now that the thumbnail of the file at `i` is cached, if that is
    /// the selection. One that is looked for now may have been missed, and is looked for again.
    pub(super) fn backdrop_may_be_made(&mut self, i: usize) {
        if (self.backdrop.missing || self.backdrop.making) && self.has_backdrop_of(i) {
            self.backdrop.missing = false;
            self.backdrop.of = None;
        }
    }
}

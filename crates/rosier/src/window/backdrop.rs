//! The backdrop of the library, a wash of the selection's colors.

use crate::library::Library;
use std::sync::Arc;

use gpui::{Context, RenderImage};

use crate::app::{Rosier, no_backdrop};
use crate::entries::EntryIx;
use crate::jobs;
use crate::render_images::{clear_image, swap_image, to_render_image};
use crate::thumb;
use rosier_media::glass;

/// The latest backdrop and the file it was made from.
#[derive(Default)]
pub(crate) struct Backdrop {
    /// Drawn behind the glass panels.
    image: Option<Arc<RenderImage>>,
    /// The id and version of that file.
    of: Option<(i64, rosier_media::media::Version)>,
    size: (u32, u32),
    /// Whether the one for `of` is being made.
    making: bool,
    /// Whether the thumbnail of `of` was not cached yet. The backdrop is made once it is.
    missing: bool,
}

impl Backdrop {
    /// The one drawn behind the glass panels, once there is one.
    pub(super) fn image(&self) -> Option<&Arc<RenderImage>> {
        self.image.as_ref()
    }

    /// Whether one is being made.
    #[cfg(feature = "devtools")]
    fn making(&self) -> bool {
        self.making
    }
}

impl crate::app::MainWindow {
    /// What is drawn behind the glass panels of the library, once there is something.
    pub(crate) fn backdrop_image(&self) -> Option<&Arc<RenderImage>> {
        self.backdrop.image()
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn making_backdrop(&self) -> bool {
        self.backdrop.making()
    }
}

impl crate::window::MainWindow {
    /// Whether the backdrop is of the file at `i` as it is now, made or being made.
    pub(crate) fn has_backdrop_of(&self, lib: &Library, i: EntryIx) -> bool {
        let of = self.backdrop.of.zip(lib.entries().get(i));
        of.is_some_and(|((id, version), e)| id == e.id && version.same_as(e.version()))
    }

    /// Has the backdrop made when the selection's thumbnail arrives, which is the file at `i`. A
    /// lookup under way may have missed it, so that one is done again too.
    pub(crate) fn backdrop_may_be_made(&mut self, lib: &Library, i: EntryIx) {
        if (self.backdrop.missing || self.backdrop.making) && self.has_backdrop_of(lib, i) {
            self.backdrop.missing = false;
            self.backdrop.of = None;
        }
    }
}

impl crate::browser::Browser {
    /// Refreshes the backdrop when the selection moves.
    pub(crate) fn update_backdrop(&mut self, base: &mut crate::app::Base, size: (u32, u32), cx: &mut Context<Rosier>) {
        if base.window.backdrop.size != size {
            base.window.backdrop.size = size;
            base.window.backdrop.of = None;
        }
        let Some(i) = self.tiles.selected() else { return };
        if base.window.has_backdrop_of(&base.lib, i) || base.window.backdrop.making || no_backdrop() {
            return;
        }
        let Some(entry) = base.lib.entries().get(i).cloned() else { return };
        base.window.backdrop.of = Some((entry.id, entry.version()));
        base.window.backdrop.making = true;
        base.window.backdrop.missing = false;
        let side = base.pictures.grid().side();
        jobs::run(
            cx,
            async move {
                // The justified grid makes only whole-picture thumbnails.
                thumb::cached(&entry, thumb::SQUARE_PX)
                    .or_else(|| thumb::cached(&entry, side))
                    .map(|b| glass::ambient(&b, size))
            },
            move |this, res, cx| {
                this.base.window.backdrop.making = false;
                // The selection moved on meanwhile, or its file was written over: make
                // the one for it.
                if !this.browser.tiles.selected().is_some_and(|i| this.base.window.has_backdrop_of(&this.base.lib, i))
                    || this.base.window.backdrop.size != size
                {
                    this.base.window.backdrop.of = None;
                    cx.notify();
                    return;
                }
                match res.and_then(to_render_image) {
                    Some(image) => swap_image(&mut this.base.window.backdrop.image, image, cx),
                    // Made from the tile's cached thumbnail: none yet (a new
                    // library). It is tried again when the tile's thumbnail
                    // arrives; meanwhile no backdrop rather than the last
                    // selection's.
                    None => {
                        this.base.window.backdrop.missing = true;
                        clear_image(this.base.window.backdrop.image.take(), cx);
                    }
                }
                cx.notify();
            },
        );
    }
}

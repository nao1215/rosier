//! The thumbnails of the grid and the filmstrip, and the workers that make them.

use std::sync::Arc;
use std::time::Instant;

use gpui::RenderImage;

use super::page_thumbs;
use crate::library::Replaced;
use crate::thumbcache::{self, ThumbCache};
use crate::thumbpool;

pub(crate) struct Pictures {
    pub(crate) thumbs: ThumbCache<Arc<RenderImage>>,
    /// The viewer's own, while the library's are blurred or too small for it.
    pub(crate) strip_thumbs: ThumbCache<Arc<RenderImage>>,
    /// Whether the viewer shows `strip_thumbs`, and their size (see
    /// `settle_viewer_thumbs`).
    pub(crate) viewer_apart: bool,
    pub(crate) viewer_side: u32,
    /// The pages in the filmstrip of the book on screen.
    pub(crate) page_thumbs: page_thumbs::PageThumbs,
    /// What the workers were last asked for, so the log says each change once
    /// and an unchanged frame hands them nothing.
    pub(super) thumbs_asked: [thumbcache::Ask; 2],
    pub(super) pool: thumbpool::Pool,
    /// The thumbnails the pool made, not taken yet.
    pub(crate) thumbs_made: async_channel::Receiver<thumbpool::Done>,
    /// When a drag of the slider of the blur last reached the thumbnails.
    pub(super) blurred_at: Option<Instant>,
}

impl Pictures {
    pub(super) fn new(pool: thumbpool::Pool, thumbs_made: async_channel::Receiver<thumbpool::Done>) -> Self {
        Self {
            thumbs: ThumbCache::new(),
            strip_thumbs: ThumbCache::apart(),
            viewer_apart: false,
            viewer_side: crate::thumb::SQUARE_PX,
            page_thumbs: Default::default(),
            thumbs_asked: Default::default(),
            pool,
            thumbs_made,
            blurred_at: None,
        }
    }

    /// Moves the thumbnails to where their files are after the library was replaced. A file
    /// written over gets a new one. Returns those let go.
    pub(super) fn follow(&mut self, to: &Replaced) -> Vec<Arc<RenderImage>> {
        let Self {
            thumbs,
            strip_thumbs,
            thumbs_asked,
            // These hold no number of a file.
            viewer_apart: _,
            viewer_side: _,
            page_thumbs: _,
            pool: _,
            thumbs_made: _,
            blurred_at: _,
        } = self;
        // What is asked for next has another epoch, and is no longer the same.
        let _ = thumbs_asked;
        let mut gone = strip_thumbs.remap(|i| to.unchanged(i));
        let tiles = thumbs.remap(|i| to.unchanged(i));
        log::info!("thumbnails: rescan let {} go", tiles.len());
        gone.extend(tiles);
        gone
    }
}

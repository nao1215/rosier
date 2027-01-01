//! The thumbnails of the grid and the filmstrip, and the workers that make them.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::entries::{Entries, EntryIx};
use crate::library::Replaced;
use crate::render_images::{Drawable, to_render_image};
use crate::thumb;
use crate::thumbcache::{self, ThumbCache};
use crate::thumbpool;

mod menu_pages;
mod page_thumbs;

type Thumbs = ThumbCache<Drawable>;

/// How often the thumbnails are made anew at most while the slider of their blur
/// is dragged. At each move none would be done before the next.
const BLUR_STEP: Duration = Duration::from_millis(120);

pub(crate) struct Pictures {
    thumbs: Thumbs,
    /// The viewer's own, while the library's are blurred or too small for it.
    strip_thumbs: Thumbs,
    /// Whether the viewer shows `strip_thumbs`, and their size (see
    /// `settle_viewer_thumbs`).
    viewer_apart: bool,
    viewer_side: u32,
    /// The pages in the filmstrip of the book on screen.
    page_thumbs: page_thumbs::PageThumbs,
    /// The pages in the bookmarks and the table of contents.
    menu_pages: menu_pages::MenuPages,
    /// What the workers were last asked for, so the log says each change once
    /// and an unchanged frame hands them nothing.
    thumbs_asked: [thumbcache::Ask; 2],
    pool: thumbpool::Pool,
    /// The thumbnails the pool made, not taken yet.
    thumbs_made: async_channel::Receiver<thumbpool::Done>,
    /// When a drag of the slider of the blur last reached the thumbnails.
    blurred_at: Option<Instant>,
}

impl Pictures {
    pub(crate) fn new(pool: thumbpool::Pool, thumbs_made: async_channel::Receiver<thumbpool::Done>) -> Self {
        Self {
            thumbs: ThumbCache::new(),
            strip_thumbs: ThumbCache::apart(),
            viewer_apart: false,
            viewer_side: crate::thumb::SQUARE_PX,
            page_thumbs: Default::default(),
            menu_pages: Default::default(),
            thumbs_asked: Default::default(),
            pool,
            thumbs_made,
            blurred_at: None,
        }
    }

    /// Moves the thumbnails to where their files are after the library was replaced. A file
    /// written over gets a new one, and a book written over lets go of its pages'.
    pub(crate) fn follow(&mut self, to: &Replaced) {
        let Self {
            thumbs,
            strip_thumbs,
            thumbs_asked,
            menu_pages,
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
        menu_pages.follow(to);
        strip_thumbs.remap(|i| to.unchanged(i));
        let gone = thumbs.remap(|i| to.unchanged(i));
        log::info!("thumbnails: rescan let {gone} go");
    }

    /// The thumbnails of the library's tiles.
    pub(crate) fn grid(&self) -> &Thumbs {
        &self.thumbs
    }

    /// Tile `i` is drawn in this frame.
    pub(crate) fn saw(&mut self, i: EntryIx) {
        self.thumbs.saw(i);
    }

    /// Has tile `i` made before it is on screen. False when no more fit.
    pub(crate) fn want_ahead(&mut self, i: EntryIx) -> bool {
        self.thumbs.want_ahead(i)
    }

    pub(crate) fn begin_grid_frame(&mut self) {
        self.thumbs.begin_frame();
    }

    pub(crate) fn page_thumbs(&self) -> &page_thumbs::PageThumbs {
        &self.page_thumbs
    }

    pub(crate) fn page_thumbs_mut(&mut self) -> &mut page_thumbs::PageThumbs {
        &mut self.page_thumbs
    }

    /// Those the viewer shows, in the filmstrip and in the row of an empty pane.
    pub(crate) fn viewer_thumbs(&self) -> &Thumbs {
        if self.viewer_apart { &self.strip_thumbs } else { &self.thumbs }
    }

    /// The viewer shows that of the file at `i` in this frame.
    pub(crate) fn viewer_saw(&mut self, i: EntryIx) {
        if self.viewer_apart { &mut self.strip_thumbs } else { &mut self.thumbs }.saw(i);
    }

    /// Has the viewer's own be used where it is `shown` and `apart`, or the library's are smaller
    /// than the `need` px it draws them at.
    pub(crate) fn settle_viewer(&mut self, need: f32, shown: bool, apart: bool) {
        let side = self.thumbs.side();
        // A phone's whole picture is about twice as tall as it is wide. Counting
        // with the few that are taller still, every photo opened from rows of
        // whole pictures would be read again for the filmstrip at its usual size.
        let short = thumb::px(side) as f32 / if side & thumb::WHOLE == 0 { 1.0 } else { 2.0 };
        let small = need > short;
        self.viewer_side = if small { thumb::side_for(need) } else { side };
        self.viewer_apart = shown && (small || apart);
        if !self.viewer_apart && self.strip_thumbs.in_use() {
            self.strip_thumbs.clear();
        }
    }

    /// Starts a frame of the viewer's.
    pub(crate) fn begin_viewer_frame(&mut self) {
        self.thumbs.begin_frame();
        if self.viewer_apart {
            self.strip_thumbs.set_side(self.viewer_side);
            self.strip_thumbs.begin_frame();
        }
    }

    /// Switches the resolution of the library's.
    pub(crate) fn set_side(&mut self, side: u32) {
        self.thumbs.set_side(side);
    }

    /// Hands this frame's wanted tiles to the workers, replacing older work. `keeps` says whether a
    /// file's may be kept on the disk.
    ///
    /// A frame that asks for the same as the last one leaves the workers alone.
    /// Hovering a video tile draws the grid on every frame of the video, and
    /// the queue the workers hold is already that work.
    pub(crate) fn ask(&mut self, entries: &Entries, keeps: impl Fn(&Path) -> bool) {
        let ask = [self.strip_thumbs.ask(), self.thumbs.ask()];
        if ask == self.thumbs_asked {
            return;
        }
        // Each change of what is asked for goes to the log. On a macOS
        // runner a tile written over stayed empty while rosier said it was
        // idle.
        log::info!("thumbnails: asking for {:?}", ask.iter().flat_map(|a| &a.tiles).collect::<Vec<_>>());
        let mut jobs = self.strip_thumbs.jobs(&ask[0], entries);
        jobs.extend(self.thumbs.jobs(&ask[1], entries));
        for job in &mut jobs {
            job.keep &= keeps(&job.entry.path);
        }
        self.thumbs_asked = ask;
        self.pool.set_wanted(jobs);
    }

    /// Takes every thumbnail the workers made by now, `first` before them, and then lets go of
    /// those that are more than are kept. `used` is told of each that is used, with the size of a
    /// whole picture. Returns whether there was one.
    pub(crate) fn receive(
        &mut self,
        first: Option<thumbpool::Done>,
        mut used: impl FnMut(EntryIx, Option<(u32, u32)>),
    ) -> bool {
        let mut any = false;
        for d in first.into_iter().chain(std::iter::from_fn(|| self.thumbs_made.try_recv().ok())) {
            let whole = d.image.as_ref().filter(|_| d.side & thumb::WHOLE != 0).map(|b| (b.width, b.height));
            // An image the renderer cannot take counts as unreadable.
            let image = d.image.and_then(to_render_image);
            let cache = if thumbcache::is_apart(d.epoch) { &mut self.strip_thumbs } else { &mut self.thumbs };
            let taken = cache.take(d.i, d.side, d.epoch, image);
            log::info!("thumbnails: tile {} made, {}", d.i, if taken { "shown" } else { "not used" });
            if taken {
                any = true;
                used(d.i, whole);
            }
        }
        self.thumbs.evict();
        self.strip_thumbs.evict();
        any
    }

    /// Has that of the file at `i` made again.
    pub(crate) fn make_again(&mut self, i: EntryIx) {
        self.thumbs.remap(|k| (k != i).then_some(k));
        self.strip_thumbs.remap(|k| (k != i).then_some(k));
    }

    /// Whether those made are kept on the disk.
    pub(crate) fn keep_on_disk(&mut self, keep: bool) {
        (self.thumbs.keep, self.strip_thumbs.keep) = (keep, keep);
    }

    /// Holds and makes few at once, to save memory.
    pub(crate) fn hold_few(&mut self, few: bool) {
        (self.thumbs.small, self.strip_thumbs.small) = (few, few);
        self.pool.set_few(few);
    }

    /// Whether a drag of the slider of the blur reached them just before.
    pub(crate) fn blurred_just_now(&self) -> bool {
        self.blurred_at.is_some_and(|at| at.elapsed() < BLUR_STEP)
    }

    /// Blurs the library's, while the slider of the blur is `dragged` or not.
    pub(crate) fn set_blur(&mut self, blur: Option<u32>, dragged: bool) {
        self.thumbs.set_blur(blur);
        // From when it is done, or a slow one would leave the next no wait.
        self.blurred_at = dragged.then(Instant::now);
    }

    /// Whether some are being made.
    #[cfg(feature = "devtools")]
    pub(crate) fn making(&self) -> bool {
        self.thumbs.pending > 0 || self.strip_thumbs.pending > 0
    }
}

#[cfg(test)]
impl Pictures {
    /// Has those made come from `made` in place of the workers.
    pub(crate) fn come_from(&mut self, made: async_channel::Receiver<thumbpool::Done>) {
        self.thumbs_made = made;
    }

    pub(crate) fn grid_mut(&mut self) -> &mut Thumbs {
        &mut self.thumbs
    }

    pub(crate) fn strip(&self) -> &Thumbs {
        &self.strip_thumbs
    }

    pub(crate) fn has_viewer_apart(&self) -> bool {
        self.viewer_apart
    }
}

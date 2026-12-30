//! The library's tiles that move. A video plays muted in its tile, and a book
//! flips through its pages.
//!
//! The settings say for each kind whether the tile under the resting pointer
//! moves, or those on screen do. Those take turns where they are too much to
//! decode at once (`turns`).

use crate::library::Library;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, RenderImage, Window};

use crate::app::{Base, Rosier, Screen};
use crate::entries::EntryIx;
use crate::jobs;
use crate::prefs::TileMotion;
use crate::render_images::{drop_images, swap_image, to_render_image};
use crate::turns::{self, Moving, Room, Waiting};
use crate::{theme, thumb};
use rosier_media::media::Kind;
use rosier_media::pixels::Bgra;
use rosier_media::video::{Msg, Video};

/// How long the pointer rests on a video or book tile before it starts
/// playing or flipping.
pub(crate) const TILE_PLAY_DELAY: Duration = Duration::from_millis(450);
/// How long each page shows while a book's tile flips through it.
pub(crate) const TILE_FLIP_PAGE: Duration = Duration::from_millis(800);
/// How long the grid rests before its books start to flip, and videos after it
/// scrolled fast, in ticks of the
/// clock (five a second).
pub(crate) const TILES_REST: u32 = 2;
/// Scrolled no further than this part of its height a tick, the grid has videos
/// start as they come into view. Each is there for over a second then. Further,
/// most would be gone before they start.
const SLOW_SCROLL: f32 = 0.125;
/// How many ticks ahead of the scrolling videos start, so that they play as they
/// come into view.
const SCROLL_AHEAD: f32 = 2.0;
/// The most pixels on the longer side of a frame that plays in a tile.
const TILE_FRAME_MAX: f32 = 960.0;
/// How many books are read at once for tiles that move by themselves.
const BOOK_READS: usize = 2;
/// The most memory in bytes the pages of flipping tiles take together. One past
/// it is decoded again each time it shows.
const PAGES_MAX: usize = 64 << 20;

/// A video playing muted in its library tile, or a book flipping through
/// its pages there (no video).
pub(crate) struct TilePlay {
    pub entry: EntryIx,
    /// Tells it from the others, and from an earlier one of the same tile.
    id: u64,
    /// The tick its first picture came at, or it started at before that.
    since: u32,
    /// The size it is drawn for, in physical pixels.
    px: (u32, u32),
    /// What its pictures are blurred to, as the thumbnails are.
    blur: Option<u32>,
    pub video: Option<Video>,
    /// The size its video's frames are made to fill.
    frames: (u32, u32),
    pub frame: Option<Arc<RenderImage>>,
    /// The pages decoded so far, by their place among those it flips through.
    pages: Vec<Option<Bgra>>,
}

impl TilePlay {
    #[cfg(test)]
    pub(crate) fn frames(&self) -> (u32, u32) {
        self.frames
    }

    /// The size its pictures are made at. Blurred ones are small, and the GPU
    /// enlarges them.
    fn made_at(&self) -> (u32, u32) {
        let (w, h) = self.px;
        let (w, h) = match self.blur {
            Some(side) => rosier_media::pixels::fit_size(w, h, side),
            None => (w, h),
        };
        (w.max(2), h.max(2))
    }
}

/// The library tile under the pointer, and what it plays.
#[derive(Default)]
pub(crate) struct PointedTile {
    /// The tile, if it is a video or a book.
    pub(crate) tile: Option<EntryIx>,
    /// What the tile plays once the pointer has rested on it. A video plays muted, and a book flips
    /// through its pages.
    pub(crate) play: Option<TilePlay>,
    /// Whether the pointer has moved over the window since it opened.
    ///
    /// Until then a tile it happens to rest on (the window opened under it)
    /// does not play or flip. `waiting` keeps that tile's size for when it does.
    pub(crate) moved: bool,
    waiting: Option<(u32, u32)>,
    /// Counts the tiles pointed at, so that a late start for one already left is dropped.
    seq: u64,
}

impl PointedTile {
    pub(crate) fn new() -> Self {
        // The tests drive the hover by hand, with no pointer.
        Self { moved: cfg!(test), ..Self::default() }
    }
}

/// The tiles that move without the pointer, and what decides on the next.
pub(crate) struct MovingTiles {
    pub plays: Vec<TilePlay>,
    /// The tiles on screen whose turn ended, and the tick it did.
    ended: HashMap<EntryIx, u32>,
    /// How much of the room a tile takes (see `turns`), once it is known.
    takes: HashMap<EntryIx, u64>,
    /// Those that cannot move, as nothing of them could be read or a book has
    /// one page to show.
    still: HashSet<EntryIx>,
    /// The tile the pointer rests on, which goes first.
    pointed: Option<EntryIx>,
    /// How far down the grid was scrolled last, and the tick it moved at.
    scroll: (f32, u32),
    /// Where the grid was at the last tick, and how far it scrolled in it, if that
    /// was slowly (see `SLOW_SCROLL`).
    ticked: (f32, f32),
    slow: bool,
    /// Counts what played, for `TilePlay::id`.
    ids: u64,
    /// How much moves at once.
    pub room: Room,
    /// One token for each book that may be read now.
    reads: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

impl Default for MovingTiles {
    fn default() -> Self {
        let reads = async_channel::bounded(BOOK_READS);
        for _ in 0..BOOK_READS {
            _ = reads.0.try_send(());
        }
        Self {
            plays: Vec::new(),
            ended: HashMap::new(),
            takes: HashMap::new(),
            still: HashSet::new(),
            pointed: None,
            scroll: (0.0, 0),
            ticked: (0.0, 0.0),
            slow: true,
            ids: 0,
            room: Room::on(
                std::thread::available_parallelism().map_or(4, std::num::NonZero::get),
                rosier_media::memory::installed(),
            ),
            reads,
        }
    }
}

impl MovingTiles {
    /// Takes each of `tiles` for one that needs `room`.
    #[cfg(test)]
    pub(crate) fn take_for(&mut self, tiles: &[EntryIx], room: u64) {
        self.takes.extend(tiles.iter().map(|&i| (i, room)));
    }

    /// The number of the last play that was started.
    #[cfg(test)]
    pub(crate) fn last_id(&self) -> u64 {
        self.ids
    }

    /// Moves everything to the tiles' new places after the file list changed.
    /// Returns the pictures of those gone.
    pub(crate) fn remap(&mut self, to: impl Fn(EntryIx) -> Option<EntryIx>) -> Vec<Arc<RenderImage>> {
        self.ended = self.ended.iter().filter_map(|(&i, &at)| Some((to(i)?, at))).collect();
        self.takes = self.takes.iter().filter_map(|(&i, &takes)| Some((to(i)?, takes))).collect();
        self.still = self.still.iter().filter_map(|&i| to(i)).collect();
        self.pointed = None;
        let gone = self.plays.extract_if(.., |p| match to(p.entry) {
            Some(i) => {
                p.entry = i;
                false
            }
            None => true,
        });
        gone.filter_map(|p| p.frame).collect()
    }
}

/// Lets another book be read once this one was.
struct Reading(async_channel::Sender<()>);

impl Drop for Reading {
    fn drop(&mut self) {
        _ = self.0.try_send(());
    }
}

/// Pages a book's tile flips through at most, spread over the book.
const TILE_FLIP_PAGES: usize = 12;

/// Which of a book's `n` pages its tile flips through. It is all of a short
/// book, else `TILE_FLIP_PAGES` spread evenly from the cover to the last.
pub(crate) fn flip_pages(n: usize) -> Vec<usize> {
    if n <= TILE_FLIP_PAGES {
        return (0..n).collect();
    }
    (0..TILE_FLIP_PAGES).map(|k| k * (n - 1) / (TILE_FLIP_PAGES - 1)).collect()
}

/// The page `page` of a book, whole in a tile `w`x`h`, blurred if `soft`.
fn tile_page(page: &rosier_media::media::Entry, (w, h): (u32, u32), soft: bool) -> Option<Bgra> {
    let d = rosier_media::picture::decode_first_for_tile(page, w.max(h)).ok()?;
    let page = thumb::on_tile(&d.image, w, h).ok()?;
    Some(if soft { rosier_media::glass::softened(page) } else { page })
}

/// How long each page of a flipping book tile shows. It is `TILE_FLIP_PAGE`, or
/// in a devtools build ROSIER_TILE_FLIP_MS, which the screenshot tests set long
/// so the first page holds still for the shot.
fn tile_flip_page() -> Duration {
    #[cfg(feature = "devtools")]
    {
        static PAGE: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
        *PAGE.get_or_init(|| {
            std::env::var("ROSIER_TILE_FLIP_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .map_or(TILE_FLIP_PAGE, Duration::from_millis)
        })
    }
    #[cfg(not(feature = "devtools"))]
    TILE_FLIP_PAGE
}

impl crate::browser::Browser {
    /// Flips the play `id`'s book through its pages (see `flip_pages`), each
    /// whole in the tile, until it stops. The pages are read once and kept
    /// while it flips.
    fn start_tile_flip(&mut self, lib: &Library, id: u64, cx: &mut Context<Rosier>) {
        let Some((i, size, soft)) = self.play_of(id).map(|p| (p.entry, p.made_at(), p.blur.is_some())) else {
            return;
        };
        let book = lib.entries()[i].clone();
        // The book under the pointer waits for no other.
        let alone = self.pointed.play.as_ref().is_some_and(|p| p.id == id);
        let reads = (!alone).then(|| self.moving_tiles.reads.clone());
        jobs::steps(cx, async move |this, cx| {
            let may_read = async || match &reads {
                Some((done, free)) => free.recv().await.ok().map(|()| Reading(done.clone())),
                None => None,
            };
            let path = book.path.clone();
            let reading = may_read().await;
            if this.update(cx, |this, _| this.browser.play_of(id).is_none()).unwrap_or(true) {
                return;
            }
            // A solid 7z flips through the pages its first read decodes:
            // one past them decoded the whole book, up to 512 MB, for a
            // pointer resting on its tile.
            let names = cx
                .background_executor()
                .spawn(async move {
                    let mut names = rosier_media::book::pages(&path)?;
                    let mut solid = false;
                    // The cover is read first: the cheap pages are those its
                    // read leaves decoded, by name (the order stored, not the
                    // pages' order), and the cover itself.
                    if let Some(first) = names.first().cloned()
                        && let Some(cheap) = rosier_media::book::cheap_pages(&path, &first)
                    {
                        names.retain(|n| *n == first || cheap.contains(n));
                        solid = true;
                    }
                    anyhow::Ok((names, solid))
                })
                .await;
            drop(reading);
            let (names, solid) = names.unwrap_or_default();
            let picks = flip_pages(names.len());
            // One page alone shows whole under the pointer, but does not move.
            if picks.len() < if alone { 1 } else { 2 } {
                let _ = this.update(cx, |this, cx| this.give_up_on(id, cx));
                return;
            }
            let mut unreadable = vec![false; picks.len()];
            // Its pages are read in one go. Other books read in between close
            // it, and each page then unpacked it from the start.
            if solid && !alone {
                let _ = this.update(cx, |this, _| {
                    if let Some(i) = this.browser.play_of(id).map(|p| p.entry) {
                        this.browser.moving_tiles.takes.insert(i, turns::SOLID);
                    }
                });
                let reading = may_read().await;
                if this.update(cx, |this, _| this.browser.play_of(id).is_none()).unwrap_or(true) {
                    return;
                }
                let pages: Vec<_> = picks.iter().map(|&p| rosier_media::book::page_entry(&book, &names[p])).collect();
                let path = book.path.clone();
                let made = cx
                    .background_executor()
                    .spawn(async move {
                        rosier_media::book::hold(&path, || {
                            pages.iter().map(|p| tile_page(p, size, soft)).collect::<Vec<_>>()
                        })
                    })
                    .await;
                drop(reading);
                let _ = this.update(cx, |this, _| {
                    for (k, page) in made.iter().enumerate() {
                        match page {
                            Some(page) => this.browser.keep_page(id, (k, picks.len()), page),
                            None => unreadable[k] = true,
                        }
                    }
                });
            }
            let mut k = 0;
            loop {
                if this.update(cx, |this, _| this.browser.play_of(id).is_none()).unwrap_or(true) {
                    return;
                }
                if unreadable.iter().all(|&u| u) {
                    let _ = this.update(cx, |this, cx| this.give_up_on(id, cx));
                    return;
                }
                if unreadable[k] {
                    k = (k + 1) % picks.len();
                    continue;
                }
                let kept = this.update(cx, |this, _| this.browser.play_of(id)?.pages.get(k)?.clone());
                let page = match kept.ok().flatten() {
                    Some(page) => page,
                    None => {
                        let reading = may_read().await;
                        // Scrolled away while it waited for its turn to read.
                        if this.update(cx, |this, _| this.browser.play_of(id).is_none()).unwrap_or(true) {
                            return;
                        }
                        let page = rosier_media::book::page_entry(&book, &names[picks[k]]);
                        let made = cx.background_executor().spawn(async move { tile_page(&page, size, soft) }).await;
                        drop(reading);
                        let Some(made) = made else {
                            unreadable[k] = true;
                            continue;
                        };
                        let _ = this.update(cx, |this, _| this.browser.keep_page(id, (k, picks.len()), &made));
                        made
                    }
                };
                if !this.update(cx, |this, cx| this.browser.show_in_tile(&mut this.base, id, page, cx)).unwrap_or(false)
                {
                    return;
                }
                k = (k + 1) % picks.len();
                cx.background_executor().timer(tile_flip_page()).await;
            }
        });
    }
}

impl crate::app::Base {
    /// Whether `kind`'s tiles in the library are to move without the pointer.
    fn moves_by_itself(&self, kind: Kind) -> bool {
        self.tile_motion(kind) == TileMotion::All
    }

    fn tile_motion(&self, kind: Kind) -> TileMotion {
        match kind {
            Kind::Video => self.settings.video_tiles,
            Kind::Book => self.settings.book_tiles,
            Kind::Image => TileMotion::Never,
        }
    }

    /// What a tile that moves is blurred to. In the viewer it is a book in the
    /// row of an empty pane, which is clear.
    fn tile_blur(&self) -> Option<u32> {
        self.settings.blur().filter(|_| self.screen != crate::app::Screen::Split)
    }
}

impl crate::browser::Browser {
    /// The picture tile `i` shows now while it plays or flips.
    pub(crate) fn tile_frame(&self, base: &Base, i: EntryIx) -> Option<&Arc<RenderImage>> {
        // One started before the thumbnails were blurred shows what they hide.
        let blur = base.tile_blur();
        self.tile_plays().find(|p| p.entry == i && p.blur == blur)?.frame.as_ref()
    }

    /// The pixels tile `i` has on the screen, and so its video's frames.
    ///
    /// Made to fit a square twice the tile's height, those of a tall video had
    /// four times the pixels it shows, and a very wide one was drawn enlarged.
    pub(crate) fn tile_pixels(&self, base: &Base, i: EntryIx) -> (u32, u32) {
        let side = self.cell_w - theme::TILE_GAP;
        let w = self.tile_size_of(i).0;
        let k = base.window.scale().min(TILE_FRAME_MAX / w.max(side).max(1.0));
        (((w * k).ceil() as u32).max(2), ((side * k).ceil() as u32).max(2))
    }

    /// Whether the grid has not moved for a while.
    fn tiles_rest(&self, base: &Base) -> bool {
        base.window.ticks().wrapping_sub(self.moving_tiles.scroll.1) >= TILES_REST
    }

    /// Has the videos in tiles of another size now make their frames for it. They
    /// play on, as all of them started again while the tiles were being resized.
    fn resize_videos(&mut self, base: &mut crate::app::Base) {
        let blur = base.tile_blur();
        let videos = self.tile_plays().filter(|p| p.blur == blur && p.video.is_some());
        let sizes = videos.map(|p| (p.id, self.tile_size_of(p.entry).1, self.tile_pixels(base, p.entry)));
        for (id, px, size) in sizes.collect::<Vec<_>>() {
            let Some(play) = self.play_of(id) else { continue };
            play.px = px;
            let size = if blur.is_some() { play.made_at() } else { size };
            if play.frames != size
                && let Some(video) = &play.video
            {
                video.set_target(size.0, size.1);
                play.frames = size;
            }
        }
    }

    fn new_play(&mut self, base: &mut crate::app::Base, entry: EntryIx, px: (u32, u32)) -> TilePlay {
        self.moving_tiles.ids += 1;
        let (id, since) = (self.moving_tiles.ids, base.window.ticks());
        TilePlay {
            entry,
            id,
            since,
            px,
            blur: base.tile_blur(),
            video: None,
            frames: (0, 0),
            frame: None,
            pages: Vec::new(),
        }
    }

    fn start_play(&mut self, base: &mut crate::app::Base, id: u64, cx: &mut Context<Rosier>) {
        let Some(entry) = self.play_of(id).map(|p| p.entry) else { return };
        if base.lib.entries()[entry].kind == Kind::Book {
            self.start_tile_flip(&base.lib, id, cx);
        } else {
            self.start_tile_play(base, id, cx);
        }
    }

    /// Puts `image` on the tile of the play `id`. False when it has stopped.
    fn show_in_tile(&mut self, base: &mut crate::app::Base, id: u64, image: Bgra, cx: &mut Context<Rosier>) -> bool {
        let now = base.window.ticks();
        let Some(p) = self.play_of(id) else { return false };
        let first = p.frame.is_none();
        if let Some(image) = to_render_image(image) {
            if first {
                p.since = now;
            }
            swap_image(&mut p.frame, image, cx);
        }
        // What the video takes of the room is known now.
        let (i, pixels) = (p.entry, p.video.as_ref().filter(|_| first).and_then(Video::decoded_pixels));
        if let Some(pixels) = pixels {
            self.moving_tiles.takes.insert(i, pixels);
        }
        cx.notify();
        true
    }

    fn start_tile_play(&mut self, base: &mut crate::app::Base, id: u64, cx: &mut Context<Rosier>) {
        let Some((i, made_at, soft)) = self.play_of(id).map(|p| (p.entry, p.made_at(), p.blur.is_some())) else {
            return;
        };
        let size = if soft { made_at } else { self.tile_pixels(base, i) };
        let path = base.lib.entries()[i].path.clone();
        jobs::steps(cx, async move |this, cx| {
            // libmpv takes a while to start, which held up the window.
            let started = cx.background_executor().spawn(async move { Video::start_silent(&path, size, soft) }).await;
            let Ok((video, rx)) = started else {
                let _ = this.update(cx, |this, cx| this.give_up_on(id, cx));
                return;
            };
            video.want_glass(false);
            let kept = this.update(cx, |this, _| {
                this.browser.play_of(id).map(|play| (play.video, play.frames) = (Some(video), size))
            });
            if !matches!(kept, Ok(Some(()))) {
                return;
            }
            while let Ok(msg) = rx.recv().await {
                let keep = this.update(cx, |this, cx| match msg {
                    Msg::Frame { image, .. } => this.browser.show_in_tile(&mut this.base, id, image, cx),
                    Msg::Ended | Msg::Failed => {
                        if this.browser.moving_tiles.plays.iter().any(|p| p.id == id) {
                            this.give_up_on(id, cx);
                        }
                        false
                    }
                });
                if !keep.unwrap_or(false) {
                    break;
                }
            }
        });
    }
}

impl crate::shell::Shell {
    /// Whether tiles of any kind move by themselves on what shows now.
    fn tiles_move(&self, base: &Base) -> bool {
        base.screen == Screen::Browse
            && base.window.visible()
            && !self.lock.is_locked()
            && !self.dialog_open()
            && (base.moves_by_itself(Kind::Video) || base.moves_by_itself(Kind::Book))
    }
}

impl Rosier {
    /// Takes note that the pointer is on tile `i` (None: on none), drawn `px`
    /// (width, height) physical pixels.
    ///
    /// Once it has rested there for `TILE_PLAY_DELAY`, a video starts playing,
    /// muted, and a book starts flipping. What the tile before played stops,
    /// unless the library's tiles move by themselves.
    pub(crate) fn hover_tile(&mut self, i: Option<EntryIx>, px: (u32, u32), cx: &mut Context<Self>) {
        self.browser.pointed.seq += 1;
        if let Some(old) = self.browser.pointed.play.take()
            && let Some(f) = old.frame
        {
            drop_images(vec![f], cx);
            cx.notify();
        }
        let by_itself = |this: &Self, i: EntryIx| {
            this.base.screen == Screen::Browse
                && this.base.lib.entries().get(i).is_some_and(|e| this.base.moves_by_itself(e.kind))
        };
        let i = i.filter(|&i| {
            let kind = self.base.lib.entries().get(i).map(|e| e.kind);
            kind.is_some_and(|kind| self.base.tile_motion(kind) != TileMotion::Never)
                && !(by_itself(self, i) && self.browser.moving_tiles.still.contains(&i))
        });
        self.browser.pointed.tile = i;
        // One that moves already is not stopped for another from now on.
        self.browser.moving_tiles.pointed = i.filter(|&i| self.browser.moving_tiles.plays.iter().any(|p| p.entry == i));
        self.browser.pointed.waiting = None;
        let Some(i) = i else { return };
        // A window opened under the pointer starts no video or book under
        // it: it waits until the pointer moves (see `pointer_seen`).
        if !self.browser.pointed.moved {
            self.browser.pointed.waiting = Some(px);
            return;
        }
        let seq = self.browser.pointed.seq;
        let path = self.base.lib.entries()[i].path.clone();
        jobs::later(cx, TILE_PLAY_DELAY, move |this, cx| {
            if this.browser.pointed.seq == seq
                && (this.base.screen == Screen::Browse || this.viewer.recent_flips(&this.base, i))
                && this.base.pictures.viewer_thumbs().visible.contains(&i)
                && this.base.lib.path(i) == Some(path.as_path())
            {
                if by_itself(this, i) {
                    this.browser.moving_tiles.pointed = Some(i);
                    this.turn_tiles(cx);
                } else {
                    // The tiles may have been resized since.
                    let px = if this.base.screen == Screen::Browse { this.browser.tile_size_of(i).1 } else { px };
                    let play = this.browser.new_play(&mut this.base, i, px);
                    let id = play.id;
                    this.browser.pointed.play = Some(play);
                    this.browser.start_play(&mut this.base, id, cx);
                }
            }
        });
    }

    /// Lets a tile under the pointer play or flip from now on, as the pointer
    /// moved over the window. The one it rests on is first.
    pub(crate) fn pointer_seen(&mut self, cx: &mut Context<Self>) {
        if self.browser.pointed.moved {
            return;
        }
        self.browser.pointed.moved = true;
        if let (Some(i), Some(px)) = (self.browser.pointed.tile, self.browser.pointed.waiting.take()) {
            self.hover_tile(Some(i), px, cx);
        }
    }

    /// Follows whether `window` can be seen. Nothing plays in the tiles of one
    /// minimized or behind another.
    pub(crate) fn follow_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window
            .observe_window_visibility(move |visibility, _, cx| {
                let _ = view.update(cx, |this, cx| this.window_seen(visibility.is_visible(), cx));
            })
            .detach();
    }

    pub(crate) fn window_seen(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.base.window.seen(visible);
        self.stop_unwanted_tiles(cx);
    }

    /// Stops the tiles that move without the pointer where they are not to:
    /// out of the library, under a dialog, in a window out of sight, or since
    /// the settings changed.
    pub(crate) fn stop_unwanted_tiles(&mut self, cx: &mut Context<Self>) {
        let on = self.shell.tiles_move(&self.base);
        if !on {
            // A file that could not be read may be there the next time.
            self.browser.moving_tiles.still.clear();
        }
        let wanted = |this: &Self, p: &TilePlay| {
            on && this.base.lib.entries().get(p.entry).is_some_and(|e| this.base.moves_by_itself(e.kind))
        };
        self.keep_tiles(wanted, cx);
    }

    /// Stops the tiles that move without the pointer, all but those `wanted`,
    /// and lets go of what they hold.
    fn keep_tiles(&mut self, wanted: impl Fn(&Self, &TilePlay) -> bool, cx: &mut Context<Self>) {
        let plays = std::mem::take(&mut self.browser.moving_tiles.plays);
        let (kept, gone): (Vec<_>, Vec<_>) = plays.into_iter().partition(|p| wanted(self, p));
        self.browser.moving_tiles.plays = kept;
        if !gone.is_empty() {
            drop_images(gone.into_iter().filter_map(|p| p.frame).collect(), cx);
            cx.notify();
        }
    }

    /// Has the tile under the pointer play at the size it is drawn at now. A book starts to
    /// flip again for that.
    fn fit_hovered(&mut self, cx: &mut Context<Self>) {
        let Some(play) = self.browser.pointed.play.as_ref().filter(|_| self.base.screen == Screen::Browse) else {
            return;
        };
        let (i, now) = (play.entry, self.browser.tile_size_of(play.entry).1);
        if play.px == now {
            return;
        }
        if play.video.is_some() {
            self.browser.resize_videos(&mut self.base);
        } else {
            self.hover_tile(Some(i), now, cx);
        }
    }

    /// Takes note of where the grid was drawn. The tiles that left the screen
    /// stop, and those still there go on as it scrolls.
    pub(crate) fn tiles_drawn(&mut self, cx: &mut Context<Self>) {
        self.fit_hovered(cx);
        let top = self.browser.scroll_top();
        if top != self.browser.moving_tiles.scroll.0 {
            self.browser.moving_tiles.scroll = (top, self.base.window.ticks());
        }
        if !self.browser.moving_tiles.plays.is_empty() {
            let mut shown = self.browser.tiles_on_screen(0.0);
            // One started ahead goes on as the scrolling slows down, a row away at least.
            let by = self.browser.moving_tiles.ticked.1;
            let near = if by == 0.0 { 0.0 } else { (by * SCROLL_AHEAD).abs().max(self.browser.cell_w).copysign(by) };
            shown.extend(self.browser.tiles_ahead(near));
            self.keep_tiles(|_, p| shown.contains(&p.entry), cx);
        }
    }

    /// Has the next tile play or flip in the library where all of them are to.
    /// The clock calls it. All there is room for start together, as one after
    /// the other looked slow.
    pub(crate) fn turn_tiles(&mut self, cx: &mut Context<Self>) {
        self.stop_unwanted_tiles(cx);
        let (rest, slow) = (self.browser.tiles_rest(&self.base), self.browser.moving_tiles.slow);
        // Rows still to be built have other files in their tiles.
        if !self.shell.tiles_move(&self.base) || self.browser.packing.dirty || !(rest || slow) {
            return;
        }
        let now = self.base.window.ticks();
        let age = |p: &TilePlay| now.wrapping_sub(p.since);
        // Nothing to show for so long: the next one has its place.
        for p in self.browser.moving_tiles.plays.iter().filter(|p| p.frame.is_none() && age(p) > 2 * turns::TURN) {
            self.browser.moving_tiles.still.insert(p.entry);
        }
        self.browser.resize_videos(&mut self.base);
        // A book drawn at another size by now starts again.
        self.keep_tiles(
            |this, p| {
                let as_drawn = p.px == this.browser.tile_size_of(p.entry).1 && p.blur == this.base.tile_blur();
                as_drawn && !this.browser.moving_tiles.still.contains(&p.entry)
            },
            cx,
        );

        let shown = self.browser.tiles_on_screen(if rest { 0.5 } else { 0.0 });
        let ahead = self.browser.tiles_ahead(self.browser.moving_tiles.ticked.1 * SCROLL_AHEAD);
        self.browser.moving_tiles.ended.retain(|i, _| shown.contains(i) || ahead.contains(i));
        // A book is read before it flips, so that waits until the grid rests.
        let kinds: &[Kind] = if rest { &[Kind::Video, Kind::Book] } else { &[Kind::Video] };
        for &kind in kinds {
            while self.base.moves_by_itself(kind) && self.turn_tiles_of(kind, &shown, false, cx) {}
        }
        // Those out of sight take what room is left.
        while self.base.moves_by_itself(Kind::Video) && self.turn_tiles_of(Kind::Video, &ahead, true, cx) {}
    }

    /// Starts one of `kind` among the tiles `shown`, and stops those in its way. With
    /// `beside`, none is stopped for it. Returns whether one started.
    fn turn_tiles_of(&mut self, kind: Kind, shown: &[EntryIx], beside: bool, cx: &mut Context<Self>) -> bool {
        let tiles = &self.browser.moving_tiles;
        let (now, pointed) = (self.base.window.ticks(), tiles.pointed);
        let of_kind = |i: EntryIx| self.base.lib.entries().get(i).is_some_and(|e| e.kind == kind);
        let room = if self.base.settings.save_memory { tiles.room.small() } else { tiles.room };
        let room = if kind == Kind::Book { room.books } else { room.pixels };
        let takes = |i: EntryIx| {
            tiles.takes.get(&i).copied().unwrap_or_else(|| match kind {
                Kind::Book => 1,
                _ => turns::pixels_until_known(self.base.lib.entries()[i].size, self.base.lib.duration(i)),
            })
        };
        // Thumbnails still being made come first.
        let making = self.base.pictures.grid().pending > 0;
        let waiting: Vec<Waiting> = shown
            .iter()
            .copied()
            .filter(|&i| of_kind(i) && !tiles.still.contains(&i) && (!making || Some(i) == pointed))
            .filter(|&i| tiles.plays.iter().all(|p| p.entry != i))
            .map(|i| Waiting { entry: i, takes: takes(i), since: tiles.ended.get(&i).map(|&at| now.wrapping_sub(at)) })
            .collect();
        let moving: Vec<Moving> = tiles
            .plays
            .iter()
            .filter(|p| of_kind(p.entry))
            .map(|p| Moving { entry: p.entry, takes: takes(p.entry), ticks: now.wrapping_sub(p.since) })
            .collect();
        let next = turns::next(&waiting, &moving, pointed, room);
        if beside && !next.stop.is_empty() {
            return false;
        }
        if !next.stop.is_empty() {
            self.browser.moving_tiles.ended.extend(next.stop.iter().map(|&i| (i, now)));
            self.keep_tiles(|_, p| !next.stop.contains(&p.entry), cx);
        }
        if let Some(i) = next.start {
            let play = self.browser.new_play(&mut self.base, i, self.browser.tile_size_of(i).1);
            let id = play.id;
            self.browser.moving_tiles.plays.push(play);
            self.browser.start_play(&mut self.base, id, cx);
        }
        next.start.is_some()
    }

    /// Ends the play `id`, of which nothing can be shown. The tile keeps its
    /// still, and the pointer no longer counts as on it.
    fn give_up_on(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(entry) = self.browser.play_of(id).map(|p| p.entry) else { return };
        if self.browser.pointed.play.as_ref().is_some_and(|p| p.id == id) {
            self.browser.pointed.play = None;
            self.browser.pointed.tile = None;
        } else {
            self.browser.moving_tiles.still.insert(entry);
            self.browser.moving_tiles.pointed.take_if(|i| *i == entry);
            self.browser.pointed.tile.take_if(|i| *i == entry);
            self.keep_tiles(|_, p| p.id != id, cx);
        }
        cx.notify();
    }
}

impl crate::app::Browser {
    fn tile_plays(&self) -> impl Iterator<Item = &TilePlay> {
        self.pointed.play.iter().chain(&self.moving_tiles.plays)
    }

    fn play_of(&mut self, id: u64) -> Option<&mut TilePlay> {
        self.pointed.play.iter_mut().chain(&mut self.moving_tiles.plays).find(|p| p.id == id)
    }

    /// The width of tile `i`, and the size to play or flip it at, in physical
    /// pixels.
    ///
    /// That is twice the tile, 640 at most on the longer side.
    pub(crate) fn tile_size_of(&self, i: EntryIx) -> (f32, (u32, u32)) {
        let side = self.cell_w - theme::TILE_GAP;
        let w = if self.justified { (self.rows.span(i).1 - theme::TILE_GAP).max(1.0) } else { side };
        let k = 2.0f32.min(640.0 / w.max(side).max(1.0));
        (w, ((w * k) as u32, (side * k) as u32))
    }

    /// Takes note of how far the grid scrolled since the last tick.
    pub(crate) fn note_scroll(&mut self) {
        let top = self.scroll_top();
        let by = top - self.moving_tiles.ticked.0;
        let slow = by.abs() <= self.rows_view_h() * SLOW_SCROLL;
        self.moving_tiles.ticked = (top, if slow { by } else { 0.0 });
        self.moving_tiles.slow = slow;
    }

    /// Keeps page `k` of the `of` that the play `id` flips through, for the
    /// next time round, while there is room for it.
    fn keep_page(&mut self, id: u64, (k, of): (usize, usize), page: &Bgra) {
        let held: usize = self.tile_plays().flat_map(|p| &p.pages).flatten().map(|b| b.pixels.len()).sum();
        if held + page.pixels.len() > PAGES_MAX {
            return;
        }
        let Some(p) = self.play_of(id) else { return };
        p.pages.resize(of, None);
        p.pages[k] = Some(page.clone());
    }
}

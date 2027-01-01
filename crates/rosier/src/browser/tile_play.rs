//! The library's tiles that move. A video plays muted in its tile, and a book
//! flips through its pages.
//!
//! The settings say for each kind whether the tile under the resting pointer
//! moves, or those on screen do. Those take turns where they are too much to
//! decode at once (`turns`).

use crate::browser::{Browser, Grid};
use crate::library::{Library, Replaced};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{Context, Window};

use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::jobs;
use crate::navigation::Navigation;
use crate::pictures::Pictures;
use crate::prefs::{Settings, TileMotion};
use crate::render_images::{Drawable, to_render_image};
use crate::thumb;
use crate::turns::{self, Moving, Room, Waiting};
use crate::window::MainWindow;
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
pub(super) const TILE_FRAME_MAX: f32 = 960.0;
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
    pub frame: Option<Drawable>,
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

/// What plays or flips in the tiles.
pub(crate) struct Plays {
    pub(super) pointed: PointedTile,
    /// The tiles that play or flip without the pointer.
    pub(super) moving: MovingTiles,
}

impl Plays {
    pub(super) fn new() -> Self {
        Self { pointed: PointedTile::new(), moving: MovingTiles::default() }
    }

    /// Points at the same files after the library was replaced.
    pub(super) fn follow(&mut self, to: &Replaced) {
        // The tile pointed at was let go of.
        let Self { pointed: _, moving } = self;
        moving.remap(|i| to.unchanged(i));
    }

    /// Flips the play `id`'s book through its pages (see `flip_pages`), each
    /// whole in the tile, until it stops. The pages are read once and kept
    /// while it flips.
    fn start_flip(&mut self, lib: &Library, id: u64, cx: &mut Context<Rosier>) {
        let Some((i, size, soft)) = self.of(id).map(|p| (p.entry, p.made_at(), p.blur.is_some())) else {
            return;
        };
        let book = lib.entries()[i].clone();
        // The book under the pointer waits for no other.
        let alone = self.pointed.play.as_ref().is_some_and(|p| p.id == id);
        let reads = (!alone).then(|| self.moving.reads.clone());
        jobs::steps(cx, async move |this, cx| {
            let may_read = async || match &reads {
                Some((done, free)) => free.recv().await.ok().map(|()| Reading(done.clone())),
                None => None,
            };
            let path = book.path.clone();
            let reading = may_read().await;
            if this.update(cx, |this, _| this.browser.plays.of(id).is_none()).unwrap_or(true) {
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
                let _ = this.update(cx, |this, cx| {
                    this.browser
                        .tile_player(
                            &this.base.lib,
                            &this.base.settings,
                            &this.base.nav,
                            &this.base.window,
                            &this.base.pictures,
                        )
                        .give_up_on(id, cx);
                });
                return;
            }
            let mut unreadable = vec![false; picks.len()];
            // Its pages are read in one go. Other books read in between close
            // it, and each page then unpacked it from the start.
            if solid && !alone {
                let _ = this.update(cx, |this, _| {
                    if let Some(i) = this.browser.plays.of(id).map(|p| p.entry) {
                        this.browser.plays.moving.takes.insert(i, turns::SOLID);
                    }
                });
                let reading = may_read().await;
                if this.update(cx, |this, _| this.browser.plays.of(id).is_none()).unwrap_or(true) {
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
                            Some(page) => this.browser.plays.keep_page(id, (k, picks.len()), page),
                            None => unreadable[k] = true,
                        }
                    }
                });
            }
            let mut k = 0;
            loop {
                if this.update(cx, |this, _| this.browser.plays.of(id).is_none()).unwrap_or(true) {
                    return;
                }
                if unreadable.iter().all(|&u| u) {
                    let _ = this.update(cx, |this, cx| {
                        this.browser
                            .tile_player(
                                &this.base.lib,
                                &this.base.settings,
                                &this.base.nav,
                                &this.base.window,
                                &this.base.pictures,
                            )
                            .give_up_on(id, cx);
                    });
                    return;
                }
                if unreadable[k] {
                    k = (k + 1) % picks.len();
                    continue;
                }
                let kept = this.update(cx, |this, _| this.browser.plays.of(id)?.pages.get(k)?.clone());
                let page = match kept.ok().flatten() {
                    Some(page) => page,
                    None => {
                        let reading = may_read().await;
                        // Scrolled away while it waited for its turn to read.
                        if this.update(cx, |this, _| this.browser.plays.of(id).is_none()).unwrap_or(true) {
                            return;
                        }
                        let page = rosier_media::book::page_entry(&book, &names[picks[k]]);
                        let made = cx.background_executor().spawn(async move { tile_page(&page, size, soft) }).await;
                        drop(reading);
                        let Some(made) = made else {
                            unreadable[k] = true;
                            continue;
                        };
                        let _ = this.update(cx, |this, _| this.browser.plays.keep_page(id, (k, picks.len()), &made));
                        made
                    }
                };
                if !this
                    .update(cx, |this, cx| this.browser.plays.show(&this.base.window, id, page, cx))
                    .unwrap_or(false)
                {
                    return;
                }
                k = (k + 1) % picks.len();
                cx.background_executor().timer(tile_flip_page()).await;
            }
        });
    }

    /// The picture tile `i` shows now while it plays or flips.
    pub(crate) fn frame(&self, settings: &Settings, nav: &Navigation, i: EntryIx) -> Option<&Drawable> {
        // One started before the thumbnails were blurred shows what they hide.
        let blur = tile_blur(settings, nav);
        self.all().find(|p| p.entry == i && p.blur == blur)?.frame.as_ref()
    }

    /// Whether the grid has not moved for a while.
    fn rest(&self, window: &MainWindow) -> bool {
        window.ticks().wrapping_sub(self.moving.scroll.1) >= TILES_REST
    }

    fn new_play(
        &mut self,
        settings: &Settings,
        nav: &Navigation,
        window: &MainWindow,
        entry: EntryIx,
        px: (u32, u32),
    ) -> TilePlay {
        self.moving.ids += 1;
        let (id, since) = (self.moving.ids, window.ticks());
        TilePlay {
            entry,
            id,
            since,
            px,
            blur: tile_blur(settings, nav),
            video: None,
            frames: (0, 0),
            frame: None,
            pages: Vec::new(),
        }
    }

    /// Puts `image` on the tile of the play `id`. False when it has stopped.
    fn show(&mut self, window: &MainWindow, id: u64, image: Bgra, cx: &mut Context<Rosier>) -> bool {
        let now = window.ticks();
        let Some(p) = self.of(id) else { return false };
        let first = p.frame.is_none();
        if let Some(image) = to_render_image(image) {
            if first {
                p.since = now;
            }
            p.frame = Some(image);
        }
        // What the video takes of the room is known now.
        let (i, pixels) = (p.entry, p.video.as_ref().filter(|_| first).and_then(Video::decoded_pixels));
        if let Some(pixels) = pixels {
            self.moving.takes.insert(i, pixels);
        }
        cx.notify();
        true
    }

    fn all(&self) -> impl Iterator<Item = &TilePlay> {
        self.pointed.play.iter().chain(&self.moving.plays)
    }

    fn of(&mut self, id: u64) -> Option<&mut TilePlay> {
        self.pointed.play.iter_mut().chain(&mut self.moving.plays).find(|p| p.id == id)
    }

    /// Keeps page `k` of the `of` that the play `id` flips through, for the
    /// next time round, while there is room for it.
    fn keep_page(&mut self, id: u64, (k, of): (usize, usize), page: &Bgra) {
        let held: usize = self.all().flat_map(|p| &p.pages).flatten().map(|b| b.pixels.len()).sum();
        if held + page.pixels.len() > PAGES_MAX {
            return;
        }
        let Some(p) = self.of(id) else { return };
        p.pages.resize(of, None);
        p.pages[k] = Some(page.clone());
    }

    /// Whether a tile plays under the pointer.
    pub(crate) fn pointed_plays(&self) -> bool {
        self.pointed.play.is_some()
    }

    /// The tile under the pointer, once that has moved.
    #[cfg(feature = "devtools")]
    pub(crate) fn pointed_tile(&self) -> Option<EntryIx> {
        self.pointed.tile.filter(|_| self.pointed.moved)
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
    pub(crate) fn remap(&mut self, to: impl Fn(EntryIx) -> Option<EntryIx>) {
        self.ended = self.ended.iter().filter_map(|(&i, &at)| Some((to(i)?, at))).collect();
        self.takes = self.takes.iter().filter_map(|(&i, &takes)| Some((to(i)?, takes))).collect();
        self.still = self.still.iter().filter_map(|&i| to(i)).collect();
        self.pointed = None;
        self.plays.retain_mut(|p| match to(p.entry) {
            Some(i) => {
                p.entry = i;
                true
            }
            None => false,
        });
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

/// Whether `kind`'s tiles in the library are to move without the pointer.
fn moves_by_itself(settings: &Settings, kind: Kind) -> bool {
    tile_motion(settings, kind) == TileMotion::All
}

fn tile_motion(settings: &Settings, kind: Kind) -> TileMotion {
    match kind {
        Kind::Video => settings.video_tiles,
        Kind::Book => settings.book_tiles,
        Kind::Image => TileMotion::Never,
    }
}

/// What a tile that moves is blurred to. In the viewer it is a book in the
/// row of an empty pane, which is clear.
fn tile_blur(settings: &Settings, nav: &Navigation) -> Option<u32> {
    settings.blur().filter(|_| !nav.in_player())
}

impl crate::shell::Shell {
    /// Whether tiles of any kind move by themselves on what shows now.
    pub(crate) fn tiles_move(&self, settings: &Settings, nav: &Navigation, window: &MainWindow) -> bool {
        nav.in_library()
            && window.visible()
            && !self.lock.covers()
            && !self.dialog_open()
            && (moves_by_itself(settings, Kind::Video) || moves_by_itself(settings, Kind::Book))
    }
}

/// Plays the videos and flips the books in the tiles, on the grid as it lies now.
pub(crate) struct TilePlayer<'a> {
    lib: &'a Library,
    settings: &'a Settings,
    nav: &'a Navigation,
    window: &'a MainWindow,
    pictures: &'a Pictures,
    grid: &'a mut Grid,
    plays: &'a mut Plays,
}

impl Browser {
    pub(crate) fn tile_player<'a>(
        &'a mut self,
        lib: &'a Library,
        settings: &'a Settings,
        nav: &'a Navigation,
        window: &'a MainWindow,
        pictures: &'a Pictures,
    ) -> TilePlayer<'a> {
        TilePlayer { lib, settings, nav, window, pictures, grid: &mut self.grid, plays: &mut self.plays }
    }
}

impl TilePlayer<'_> {
    /// Stops the tiles that move without the pointer where they are not to:
    /// out of the library, under a dialog, in a window out of sight, or since
    /// the settings changed.
    pub(crate) fn stop_unwanted(&mut self, on: bool, cx: &mut Context<Rosier>) {
        if !on {
            // A file that could not be read may be there the next time.
            self.plays.moving.still.clear();
        }
        let wanted = |me: &Self, p: &TilePlay| {
            on && me.lib.entries().get(p.entry).is_some_and(|e| moves_by_itself(me.settings, e.kind))
        };
        self.keep(wanted, cx);
    }

    /// Has the next tile play or flip in the library where all of them are to.
    /// The clock calls it. All there is room for start together, as one after
    /// the other looked slow.
    pub(crate) fn turn(&mut self, on: bool, cx: &mut Context<Rosier>) {
        self.stop_unwanted(on, cx);
        let (rest, slow) = (self.plays.rest(self.window), self.plays.moving.slow);
        // Rows still to be built have other files in their tiles.
        if !on || self.grid.packing.dirty || !(rest || slow) {
            return;
        }
        let now = self.window.ticks();
        let age = |p: &TilePlay| now.wrapping_sub(p.since);
        // Nothing to show for so long: the next one has its place.
        for p in self.plays.moving.plays.iter().filter(|p| p.frame.is_none() && age(p) > 2 * turns::TURN) {
            self.plays.moving.still.insert(p.entry);
        }
        self.resize();
        // A book drawn at another size by now starts again.
        let blur = tile_blur(self.settings, self.nav);
        self.keep(
            |me, p| {
                let as_drawn = p.px == me.grid.tile_size_of(p.entry).1 && p.blur == blur;
                as_drawn && !me.plays.moving.still.contains(&p.entry)
            },
            cx,
        );

        let shown = self.grid.tiles_on_screen(if rest { 0.5 } else { 0.0 });
        let ahead = self.grid.tiles_ahead(self.plays.moving.ticked.1 * SCROLL_AHEAD);
        self.plays.moving.ended.retain(|i, _| shown.contains(i) || ahead.contains(i));
        // A book is read before it flips, so that waits until the grid rests.
        let kinds: &[Kind] = if rest { &[Kind::Video, Kind::Book] } else { &[Kind::Video] };
        for &kind in kinds {
            while moves_by_itself(self.settings, kind) && self.turn_kind(kind, &shown, false, cx) {}
        }
        // Those out of sight take what room is left.
        while moves_by_itself(self.settings, Kind::Video) && self.turn_kind(Kind::Video, &ahead, true, cx) {}
    }

    /// Has the videos in tiles of another size now make their frames for it. They
    /// play on, as all of them started again while the tiles were being resized.
    fn resize(&mut self) {
        let blur = tile_blur(self.settings, self.nav);
        let videos = self.plays.all().filter(|p| p.blur == blur && p.video.is_some());
        let sizes =
            videos.map(|p| (p.id, self.grid.tile_size_of(p.entry).1, self.grid.tile_pixels(self.window, p.entry)));
        for (id, px, size) in sizes.collect::<Vec<_>>() {
            let Some(play) = self.plays.of(id) else { continue };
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

    fn start(&mut self, id: u64, cx: &mut Context<Rosier>) {
        let Some(entry) = self.plays.of(id).map(|p| p.entry) else { return };
        if self.lib.entries()[entry].kind == Kind::Book {
            self.plays.start_flip(self.lib, id, cx);
        } else {
            self.start_video(id, cx);
        }
    }

    fn start_video(&mut self, id: u64, cx: &mut Context<Rosier>) {
        let Some((i, made_at, soft)) = self.plays.of(id).map(|p| (p.entry, p.made_at(), p.blur.is_some())) else {
            return;
        };
        let size = if soft { made_at } else { self.grid.tile_pixels(self.window, i) };
        let path = self.lib.entries()[i].path.clone();
        jobs::steps(cx, async move |this, cx| {
            // libmpv takes a while to start, which held up the window.
            let started = cx.background_executor().spawn(async move { Video::start_silent(&path, size, soft) }).await;
            let Ok((video, rx)) = started else {
                let _ = this.update(cx, |this, cx| {
                    this.browser
                        .tile_player(
                            &this.base.lib,
                            &this.base.settings,
                            &this.base.nav,
                            &this.base.window,
                            &this.base.pictures,
                        )
                        .give_up_on(id, cx);
                });
                return;
            };
            video.want_glass(false);
            let kept = this.update(cx, |this, _| {
                this.browser.plays.of(id).map(|play| (play.video, play.frames) = (Some(video), size))
            });
            if !matches!(kept, Ok(Some(()))) {
                return;
            }
            while let Ok(msg) = rx.recv().await {
                let keep = this.update(cx, |this, cx| match msg {
                    Msg::Frame { image, .. } => this.browser.plays.show(&this.base.window, id, image, cx),
                    Msg::Ended | Msg::Failed => {
                        if this.browser.plays.moving.plays.iter().any(|p| p.id == id) {
                            this.browser
                                .tile_player(
                                    &this.base.lib,
                                    &this.base.settings,
                                    &this.base.nav,
                                    &this.base.window,
                                    &this.base.pictures,
                                )
                                .give_up_on(id, cx);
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

    /// Takes note of how far the grid scrolled since the last tick.
    pub(crate) fn note_scroll(&mut self) {
        let top = self.grid.scroll_top();
        let by = top - self.plays.moving.ticked.0;
        let slow = by.abs() <= self.grid.rows_view_h() * SLOW_SCROLL;
        self.plays.moving.ticked = (top, if slow { by } else { 0.0 });
        self.plays.moving.slow = slow;
    }

    /// Takes note that the pointer is on tile `i` (None: on none), drawn `px`
    /// (width, height) physical pixels.
    ///
    /// Once it has rested there for `TILE_PLAY_DELAY`, a video starts playing,
    /// muted, and a book starts flipping. What the tile before played stops,
    /// unless the library's tiles move by themselves.
    pub(crate) fn hover(&mut self, i: Option<EntryIx>, px: (u32, u32), cx: &mut Context<Rosier>) {
        self.plays.pointed.seq += 1;
        if self.plays.pointed.play.take().is_some_and(|old| old.frame.is_some()) {
            cx.notify();
        }
        let by_itself = |lib: &Library, settings: &Settings, nav: &Navigation, i: EntryIx| {
            nav.in_library() && lib.entries().get(i).is_some_and(|e| moves_by_itself(settings, e.kind))
        };
        let i = i.filter(|&i| {
            let kind = self.lib.entries().get(i).map(|e| e.kind);
            kind.is_some_and(|kind| tile_motion(self.settings, kind) != TileMotion::Never)
                && !(by_itself(self.lib, self.settings, self.nav, i) && self.plays.moving.still.contains(&i))
        });
        self.plays.pointed.tile = i;
        // One that moves already is not stopped for another from now on.
        self.plays.moving.pointed = i.filter(|&i| self.plays.moving.plays.iter().any(|p| p.entry == i));
        self.plays.pointed.waiting = None;
        let Some(i) = i else { return };
        // A window opened under the pointer starts no video or book under
        // it: it waits until the pointer moves (see `pointer_seen`).
        if !self.plays.pointed.moved {
            self.plays.pointed.waiting = Some(px);
            return;
        }
        let seq = self.plays.pointed.seq;
        let path = self.lib.entries()[i].path.clone();
        jobs::later(cx, TILE_PLAY_DELAY, move |this, cx| {
            if this.browser.plays.pointed.seq == seq
                && (this.base.nav.in_library() || this.viewer.recent.flips(&this.base.lib, &this.base.nav, i))
                && this.base.pictures.viewer_thumbs().visible.contains(&i)
                && this.base.lib.path(i) == Some(path.as_path())
            {
                if by_itself(&this.base.lib, &this.base.settings, &this.base.nav, i) {
                    this.browser.plays.moving.pointed = Some(i);
                    let on = this.shell.tiles_move(&this.base.settings, &this.base.nav, &this.base.window);
                    this.browser
                        .tile_player(
                            &this.base.lib,
                            &this.base.settings,
                            &this.base.nav,
                            &this.base.window,
                            &this.base.pictures,
                        )
                        .turn(on, cx);
                } else {
                    // The tiles may have been resized since.
                    let px = if this.base.nav.in_library() { this.browser.grid.tile_size_of(i).1 } else { px };
                    let play =
                        this.browser.plays.new_play(&this.base.settings, &this.base.nav, &this.base.window, i, px);
                    let id = play.id;
                    this.browser.plays.pointed.play = Some(play);
                    this.browser
                        .tile_player(
                            &this.base.lib,
                            &this.base.settings,
                            &this.base.nav,
                            &this.base.window,
                            &this.base.pictures,
                        )
                        .start(id, cx);
                }
            }
        });
    }

    /// Lets a tile under the pointer play or flip from now on, as the pointer
    /// moved over the window. The one it rests on is first.
    pub(crate) fn pointer_seen(&mut self, cx: &mut Context<Rosier>) {
        if self.plays.pointed.moved {
            return;
        }
        self.plays.pointed.moved = true;
        if let (Some(i), Some(px)) = (self.plays.pointed.tile, self.plays.pointed.waiting.take()) {
            self.hover(Some(i), px, cx);
        }
    }

    /// Stops the tiles that move without the pointer, all but those `wanted`,
    /// and lets go of what they hold.
    fn keep(&mut self, wanted: impl Fn(&Self, &TilePlay) -> bool, cx: &mut Context<Rosier>) {
        let mut plays = std::mem::take(&mut self.plays.moving.plays);
        let had = plays.len();
        plays.retain(|p| wanted(self, p));
        self.plays.moving.plays = plays;
        if self.plays.moving.plays.len() != had {
            cx.notify();
        }
    }

    /// Has the tile under the pointer play at the size it is drawn at now. A book starts to
    /// flip again for that.
    fn fit_hovered(&mut self, cx: &mut Context<Rosier>) {
        let Some(play) = self.plays.pointed.play.as_ref().filter(|_| self.nav.in_library()) else {
            return;
        };
        let (i, now) = (play.entry, self.grid.tile_size_of(play.entry).1);
        if play.px == now {
            return;
        }
        if play.video.is_some() {
            self.resize();
        } else {
            self.hover(Some(i), now, cx);
        }
    }

    /// Takes note of where the grid was drawn. The tiles that left the screen
    /// stop, and those still there go on as it scrolls.
    pub(crate) fn drawn(&mut self, cx: &mut Context<Rosier>) {
        self.fit_hovered(cx);
        let top = self.grid.scroll_top();
        if top != self.plays.moving.scroll.0 {
            self.plays.moving.scroll = (top, self.window.ticks());
        }
        if !self.plays.moving.plays.is_empty() {
            let mut shown = self.grid.tiles_on_screen(0.0);
            // One started ahead goes on as the scrolling slows down, a row away at least.
            let by = self.plays.moving.ticked.1;
            let near = if by == 0.0 { 0.0 } else { (by * SCROLL_AHEAD).abs().max(self.grid.cell_w).copysign(by) };
            shown.extend(self.grid.tiles_ahead(near));
            self.keep(|_, p| shown.contains(&p.entry), cx);
        }
    }

    /// Starts one of `kind` among the tiles `shown`, and stops those in its way. With
    /// `beside`, none is stopped for it. Returns whether one started.
    fn turn_kind(&mut self, kind: Kind, shown: &[EntryIx], beside: bool, cx: &mut Context<Rosier>) -> bool {
        let tiles = &self.plays.moving;
        let (now, pointed) = (self.window.ticks(), tiles.pointed);
        let of_kind = |i: EntryIx| self.lib.entries().get(i).is_some_and(|e| e.kind == kind);
        let room = if self.settings.save_memory { tiles.room.small() } else { tiles.room };
        let room = if kind == Kind::Book { room.books } else { room.pixels };
        let takes = |i: EntryIx| {
            tiles.takes.get(&i).copied().unwrap_or_else(|| match kind {
                Kind::Book => 1,
                _ => turns::pixels_until_known(self.lib.entries()[i].size, self.lib.duration(i)),
            })
        };
        // Thumbnails still being made come first.
        let making = self.pictures.grid().pending > 0;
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
            self.plays.moving.ended.extend(next.stop.iter().map(|&i| (i, now)));
            self.keep(|_, p| !next.stop.contains(&p.entry), cx);
        }
        if let Some(i) = next.start {
            let play = self.plays.new_play(self.settings, self.nav, self.window, i, self.grid.tile_size_of(i).1);
            let id = play.id;
            self.plays.moving.plays.push(play);
            self.start(id, cx);
        }
        next.start.is_some()
    }

    /// Ends the play `id`, of which nothing can be shown. The tile keeps its
    /// still, and the pointer no longer counts as on it.
    fn give_up_on(&mut self, id: u64, cx: &mut Context<Rosier>) {
        let Some(entry) = self.plays.of(id).map(|p| p.entry) else { return };
        if self.plays.pointed.play.as_ref().is_some_and(|p| p.id == id) {
            self.plays.pointed.play = None;
            self.plays.pointed.tile = None;
        } else {
            self.plays.moving.still.insert(entry);
            self.plays.moving.pointed.take_if(|i| *i == entry);
            self.plays.pointed.tile.take_if(|i| *i == entry);
            self.keep(|_, p| p.id != id, cx);
        }
        cx.notify();
    }
}

impl Rosier {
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
        let on = self.shell.tiles_move(&self.base.settings, &self.base.nav, &self.base.window);
        self.browser
            .tile_player(&self.base.lib, &self.base.settings, &self.base.nav, &self.base.window, &self.base.pictures)
            .stop_unwanted(on, cx);
    }
}

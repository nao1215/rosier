//! What a pane shows, which is decoding the picture (or the pages of a book
//! view), keeping the next one ready, zoom and pan, and the sharper decodes and
//! full-size cut-outs zooming in needs.
//!
//! Methods of `Rosier` that drive one pane's picture live here and in the
//! modules below. The library, sessions and input stay in `app` and `keys`.

mod around;
mod column;
pub(crate) mod crisp;
pub(crate) mod decode;
pub(crate) mod loupe;
pub(crate) mod pages;
mod scenes;
mod sync;

use decode::{decode_pages_zoomed, decode_ready};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use around::sphere_size;
use gpui::{Context, RenderImage};

use crate::app::{FADE, PaneMenu, Rosier, Screen};
use crate::media::{Entry, Kind};
use crate::open_book::OpenBook;
use crate::pane::{Fit, Note, Pane, PaneError, Ready};
use crate::prefs::PlayOrder;
use crate::render_images::{clear_image, drop_images, render_shown, swap_image, to_render_image};
use crate::video::Video;
use crate::{db, glass, i18n, thumb};

/// Why `path` cannot be shown, as said under "Can't open this file".
///
/// It is gone, not readable, a video with no libmpv to play it, or its contents
/// could not be read (damaged, or a format rosier does not read).
pub(crate) fn cannot_open(path: &Path) -> PaneError {
    let video = crate::media::kind_of(path) == Some(Kind::Video);
    let reason = match std::fs::File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "pane.reason_missing",
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => "pane.reason_permission",
        _ if video && !crate::mpv::can_load() => "pane.reason_mpv",
        _ => "pane.reason_format",
    };
    PaneError { reason, name: path.file_name().map(|n| n.to_string_lossy().into_owned()) }
}

/// Why a file does not show, and whether it is still there.
pub(crate) struct Failure {
    error: PaneError,
    /// Only when the system says so. A folder that cannot be searched any more keeps its
    /// files, said to be unreadable.
    gone: bool,
    folder_gone: bool,
}

impl Failure {
    /// Asks the disk about `path`.
    pub(crate) fn of(path: &Path) -> Self {
        let gone = matches!(std::fs::metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let folder_gone = gone && path.parent().is_some_and(|d| !d.exists());
        Failure { error: cannot_open(path), gone, folder_gone }
    }
}

/// How long a step by hand shows where it landed.
pub(crate) const NOTE_TIME: std::time::Duration = std::time::Duration::from_millis(1500);

/// Long side to decode a picture at for pane `p`, which is that of the pane in
/// pixels.
pub(crate) fn view_long(p: &Pane) -> u32 {
    p.px_size.0.max(p.px_size.1).max(256)
}

/// Long side to decode each of `n` pages of a book view at. A page of a spread
/// needs the pane's height, or its share of the width.
pub(crate) fn page_long(p: &Pane, n: usize) -> u32 {
    let (w, h) = p.px_size;
    h.max(w / n.max(1) as u32).max(256)
}

/// Long side the early picture decodes at, a full HD screen's.
const EARLY_LONG: u32 = 1920;

/// The picture or book given on the command line, decoding on its own thread
/// from the moment rosier starts. The window and the library take long enough
/// that it is usually ready when its pane asks for it.
///
/// A picture pressed in the library decodes the same way until the button is let
/// go, which opens it.
pub(crate) struct Early {
    entry: Entry,
    what: EarlyFile,
    /// When it was pressed in the library.
    pressed: Option<Instant>,
}

/// How long a pressed picture is held for a click that does not come (a drag).
const PRESS_HELD: std::time::Duration = std::time::Duration::from_secs(1);

enum EarlyFile {
    Picture(async_channel::Receiver<anyhow::Result<Ready>>),
    Book(EarlyBook),
}

struct EarlyBook {
    /// Whether no library folder holds it, so nothing is known of it to wait
    /// for (the page reading stopped at, its layout).
    outside: async_channel::Receiver<bool>,
    pages: async_channel::Receiver<anyhow::Result<Vec<String>>>,
    first: EarlyPage,
}

/// A book's first page, decoded early.
pub(crate) struct EarlyPage {
    /// The page's path, there as soon as the book is listed.
    page: async_channel::Receiver<PathBuf>,
    rx: async_channel::Receiver<anyhow::Result<Ready>>,
}

impl Early {
    /// Starts decoding the first file in `args`.
    ///
    /// The window's size is not known yet, so the decode fills a maximized full
    /// HD window (a JPEG costs about the same at that size as at a smaller one,
    /// other formats decode whole either way). A larger screen sharpens a
    /// picture after it shows and decodes a page itself.
    pub(crate) fn start(args: &[PathBuf], db_path: &std::path::Path) -> Option<Self> {
        let path = args.iter().find(|p| p.is_file())?;
        let path = crate::media::canonical_or_original(path);
        let entry = crate::media::entry(path.clone(), || std::fs::metadata(&path).ok())?;
        let early = entry.clone();
        let long = view_long(&Pane::empty()).max(EARLY_LONG);
        let db_path = db_path.to_path_buf();
        // A picture turned before (Ctrl+R) shows turned at once: the turns
        // are read here, before the library is.
        let load_turns = |conn: &rusqlite::Connection| {
            if let Ok(turns) = db::turns(conn) {
                crate::turn::add_read(turns);
            }
        };
        let what = match entry.kind {
            Kind::Image => {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    if let Ok(conn) = db::open(&db_path) {
                        load_turns(&conn);
                    }
                    tx.send_blocking(decode_ready(&entry, 0, long))
                });
                EarlyFile::Picture(rx)
            }
            Kind::Book => {
                let (tell_outside, outside) = async_channel::bounded(1);
                let (tell_pages, pages) = async_channel::bounded(1);
                let (tell_page, page) = async_channel::bounded(1);
                let (tell_first, rx) = async_channel::bounded(1);
                let known = std::thread::spawn(move || {
                    // Not made here if there is none: that takes a while.
                    let conn = db_path.exists().then(|| db::open(&db_path).ok()).flatten();
                    let held = |c: &rusqlite::Connection| {
                        db::sources(c).map_or(true, |v| v.iter().any(|s| entry.path.starts_with(&s.path)))
                    };
                    let _ = tell_outside.send_blocking(!conn.as_ref().is_some_and(held));
                    if let Some(conn) = &conn {
                        load_turns(conn);
                    }
                    entry
                });
                let book = path;
                std::thread::spawn(move || {
                    let list = crate::book::pages(&book);
                    let name = list.as_ref().ok().and_then(|v| v.first().cloned());
                    if let Some(name) = &name {
                        let _ = tell_page.send_blocking(book.join(name));
                    }
                    // Has a solid 7z unpacked from its first page on.
                    if let Ok(list) = &list {
                        crate::book::wide_pages(&book, list, 1);
                    }
                    let _ = tell_pages.send_blocking(list);
                    let (Some(name), Ok(entry)) = (name, known.join()) else { return };
                    let page = crate::book::page_entry(&entry, &name);
                    let ready = decode::decode_pages(std::slice::from_ref(&page), true, long, false);
                    let _ = tell_first.send_blocking(ready);
                });
                EarlyFile::Book(EarlyBook { outside, pages, first: EarlyPage { page, rx } })
            }
            Kind::Video => return None,
        };
        Some(Self { entry: early, what, pressed: None })
    }

    /// Whether it was pressed in the library and never opened.
    pub(crate) fn left(&self) -> bool {
        self.pressed.is_some_and(|at| at.elapsed() > PRESS_HELD)
    }

    /// Whether it was read from the file as `entry` has it.
    fn is_of(&self, entry: &Entry) -> bool {
        self.entry.path == entry.path && self.entry.same_version(entry)
    }

    /// Tells whether the pane can show it before the library is read. None
    /// means at once. A book's answer takes a look at the database.
    pub(crate) fn outside(&self) -> Option<async_channel::Receiver<bool>> {
        match &self.what {
            EarlyFile::Picture(_) => None,
            EarlyFile::Book(book) => Some(book.outside.clone()),
        }
    }
}

impl EarlyPage {
    /// The page, if it is the one of `view`, which shows it alone and
    /// uncropped at `long` or less. Another page, as of a book read before,
    /// does not wait for this one.
    pub(crate) async fn take(self, view: &[crate::media::Entry], long: u32, crop: bool) -> Option<Ready> {
        let [page] = view else { return None };
        if crop || self.page.recv().await.ok()? != page.path {
            return None;
        }
        self.rx.recv().await.ok()?.ok().filter(|r| r.long >= long)
    }
}

impl Rosier {
    /// Looks for the motion of pane `ix`'s picture in the background and,
    /// for a motion photo, plays it once over the still (muted).
    pub(crate) fn start_motion(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get(ix) else { return };
        let Some(i) = p.current() else { return };
        let entry = &self.lib.entries[i];
        if entry.kind != Kind::Image || p.layout.is_some() {
            return;
        }
        let path = entry.path.clone();
        let generation = p.generation;
        let keep = !self.private && !p.opened_private && !self.in_private_source(&path);
        cx.spawn(async move |this, cx| {
            let clip = cx
                .background_executor()
                .spawn(async move { crate::motion::find(&path).and_then(|c| crate::motion::playable(&path, &c, keep)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else { return };
                let p = &mut this.panes[ix];
                let Some(clip) = clip else { return };
                p.motion.has = true;
                let Ok((video, rx)) = Video::start(&clip, true, false, p.volume, 1.0, 0.0) else { return };
                video.set_target(p.px_size.0, p.px_size.1);
                p.motion.video = Some(video);
                cx.notify();
                cx.spawn(async move |this, cx| {
                    while let Ok(msg) = rx.recv().await {
                        let keep = this
                            .update(cx, |this, cx| {
                                // The pane may have moved (1 pane kept from a split): found by generation.
                                let Some(ix) = this.pane_of(generation) else {
                                    return false;
                                };
                                let p = &mut this.panes[ix];
                                match msg {
                                    crate::video::Msg::Frame { image: b, .. } => {
                                        if let Some(image) = to_render_image(b) {
                                            swap_image(&mut p.motion.frame, image, cx);
                                        }
                                        cx.notify();
                                        true
                                    }
                                    // Played once: back to the still.
                                    _ => {
                                        p.motion.video = None;
                                        clear_image(p.motion.frame.take(), cx);
                                        cx.notify();
                                        false
                                    }
                                }
                            })
                            .unwrap_or(false);
                        if !keep {
                            break;
                        }
                    }
                })
                .detach();
            });
        })
        .detach();
    }

    /// Shows pane `ix`'s item again, by itself (written over, or its book's
    /// pages grouped anew). It counts as opened in private mode or not as it
    /// was before, whatever the mode is now.
    pub(crate) fn reload_current(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (private, item) = (self.panes[ix].opened_private, self.panes[ix].current());
        self.panes[ix].shown = None;
        self.load_current(ix, cx);
        // Another item now (a folder's spread starting elsewhere) is one
        // shown in the mode it is now.
        if self.panes[ix].current() == item {
            self.panes[ix].opened_private = private;
        }
    }

    /// Shows `panes[ix].items[pos]`, by decoding an image, listing a book's
    /// pages or starting a video.
    pub(crate) fn load_current(&mut self, ix: usize, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.test_loads += 1;
        }
        // A note is of the item it came up over.
        if let Some(p) = self.panes.get_mut(ix) {
            let current = p.current();
            p.note.take_if(|note| note.over.0 != current);
        }
        let view = self.synced_view(ix);
        let pane = &mut self.panes[ix];
        scenes::meet_scene(pane, &self.lib);
        pane.gray_left = Some(pane.draws_gray());
        // Pictures that are read as pages, several at once, are gray together.
        let now = pane.current().and_then(|i| self.lib.path(i));
        let picture = |p: &std::path::Path| crate::media::kind_of(p) == Some(Kind::Image);
        let together = |a: &std::path::Path, b: &std::path::Path| pane.layout.is_some() && picture(a) && picture(b);
        let same = |of: &std::path::Path| now.filter(|now| *now == of || together(now, of));
        pane.gray = pane.gray.take().and_then(|of| same(&of)).map(Into::into);
        pane.opened_private = self.private;
        // Another item: the picture turned last is no longer the one to
        // turn again while it loads (see turn_picture).
        let path = pane.current().and_then(|i| self.lib.path(i));
        if pane.turning.as_deref() != path {
            pane.turning = None;
        }
        let video_next = pane.current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Video);
        self.let_go_of_seek_bar(ix);
        let pane = &mut self.panes[ix];
        pane.begin_with(pane.current().and_then(|i| self.lib.entries.get(i)).cloned().as_ref());
        let images = pane.begin_item(video_next);
        drop_images(images, cx);
        // In sync, it keeps the view it has with the others: when all of
        // them step, none is left to take it from once its picture comes.
        let pane = &mut self.panes[ix];
        // Back from being set aside, in a column of pictures: scrolled as it
        // was. A place in another file is not this one's.
        let path = pane.current().and_then(|i| self.lib.path(i));
        pane.back_at.take_if(|b| path != Some(b.path.as_path()));
        if pane.current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Image)
            && let Some(back) = pane.back_at.take()
        {
            pane.column.scroll = back.scroll;
        }
        if let Some((zoom, pan)) = view.filter(|_| !video_next) {
            let pane = &mut self.panes[ix];
            (pane.zoom, pane.pan) = (zoom, pan);
        }
        let pane = &mut self.panes[ix];
        let generation = pane.generation;
        let Some(entry_ix) = pane.current() else { return };
        let entry = self.lib.entries[entry_ix].clone();
        if self.show_info {
            self.read_info(ix, cx);
        }
        if !self.open_book(ix, entry_ix) {
            self.read_book(ix, entry_ix, entry, cx);
            cx.notify();
            return;
        }
        if self.show_book(ix, generation, cx) {
            return;
        }
        match entry.kind {
            Kind::Book => self.panes[ix].error = Some(cannot_open(&entry.path)),
            Kind::Image => self.read_picture(ix, entry_ix, entry, cx),
            Kind::Video => self.start_video(ix, entry_ix, entry, cx),
        }
        cx.notify();
    }

    /// The pane still on the file at `path`, which it was given to show as its
    /// `generation`th, and the file's place now.
    ///
    /// The pane may have moved (1 pane kept from a split), and a rescan may
    /// have moved the file, or found it renamed.
    fn still_showing(&self, generation: u64, file: &Entry) -> Option<(usize, usize)> {
        let ix = self.pane_of(generation)?;
        let entry = self.panes[ix]
            .current()
            .filter(|&i| self.lib.entries.get(i).is_some_and(|now| now.path == file.path || now.id == file.id))?;
        Some((ix, entry))
    }

    /// Lists the pages of the book `entry`, the `entry_ix`th file, and shows
    /// it in pane `ix`.
    fn read_book(&mut self, ix: usize, entry_ix: usize, entry: Entry, cx: &mut Context<Self>) {
        let generation = self.panes[ix].generation;
        let path = entry.path.clone();
        let upto = self.sizes_to_open(ix, entry_ix);
        let early = match self.early.take_if(|e| e.is_of(&entry)).map(|e| e.what) {
            Some(EarlyFile::Book(book)) => {
                self.early_page = Some(book.first);
                Some(book.pages)
            }
            _ => None,
        };
        let gate = self.gate("book");
        cx.spawn(async move |this, cx| {
            let work_path = path.clone();
            // The sizes that decide which pages show first, too: pairs
            // made again once they came would move the page on screen.
            let res = cx
                .background_executor()
                .spawn(async move {
                    let listed = match early {
                        Some(rx) => rx.recv().await.ok(),
                        None => None,
                    };
                    listed.unwrap_or_else(|| crate::book::pages(&work_path)).map(|pages| {
                        let (wide, unread) = crate::book::wide_pages(&work_path, &pages, upto);
                        let comic = crate::book::comic_info(&work_path, pages.first().map(String::as_str));
                        let says = crate::book::says(&work_path, comic.as_ref());
                        (pages, wide, unread, says, comic)
                    })
                })
                .await;
            gate.pass().await;
            let _ = this.update(cx, |this, cx| {
                let Some((ix, entry_ix)) = this.still_showing(generation, &entry) else { return };
                // Written over meanwhile, it has other pages now. Under its old name it may
                // not have been read.
                let now = &this.lib.entries[entry_ix];
                if !now.same_version(&entry) || now.path != path {
                    let now = now.clone();
                    this.read_book(ix, entry_ix, now, cx);
                    return;
                }
                let p = &mut this.panes[ix];
                match res {
                    Ok((pages, wide, unread, says, comic)) => {
                        // As the book has them (not cut in halves).
                        let known = unread.map(|from| wide[..from.min(wide.len())].to_vec());
                        let book = OpenBook::new(entry_ix, pages, wide, says);
                        let pages = book.own_pages().clone();
                        p.book = Some(book);
                        if comic.is_some() {
                            p.info = Some((entry_ix, crate::camera::Info { comic, ..Default::default() }));
                        }
                        this.split_book(ix);
                        // Same item: keep the generation, show it now.
                        this.open_book(ix, entry_ix);
                        this.show_book(ix, generation, cx);
                        this.read_contents(path.clone(), pages.clone(), cx);
                        if let Some(known) = known {
                            this.read_wide_pages(path.clone(), pages, known, cx);
                        }
                    }
                    Err(_) => p.error = Some(cannot_open(&path)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows the picture `entry`, the `entry_ix`th file, in pane `ix`. One
    /// decoded ahead shows at once, another once it is decoded.
    fn read_picture(&mut self, ix: usize, entry_ix: usize, entry: Entry, cx: &mut Context<Self>) {
        let pane = &mut self.panes[ix];
        let generation = pane.generation;
        let long = view_long(pane);
        let early = match self.early.take().filter(|e| e.is_of(&entry)).map(|e| e.what) {
            Some(EarlyFile::Picture(rx)) => Some(rx),
            _ => None,
        };
        if let Some(r) = pane.take_ready(entry_ix, long) {
            self.show_ready(ix, r, cx);
            self.prefetch(ix, cx);
        } else {
            let (path, read_from) = (entry.path.clone(), entry.clone());
            let gate = self.gate_once("picture");
            cx.spawn(async move |this, cx| {
                let res = match early {
                    Some(rx) => {
                        rx.recv().await.unwrap_or_else(|e| Err(e.into())).map(|r| Ready { entry: entry_ix, ..r })
                    }
                    None => cx.background_executor().spawn(async move { decode_ready(&entry, entry_ix, long) }).await,
                };
                gate.pass().await;
                // Off this thread too, as a share that is gone answers after half a minute.
                let failure = match &res {
                    Ok(_) => None,
                    Err(_) => {
                        let path = path.clone();
                        Some(cx.background_executor().spawn(async move { Failure::of(&path) }).await)
                    }
                };
                let _ = this.update(cx, |this, cx| {
                    let Some((ix, entry)) = this.still_showing(generation, &read_from) else { return };
                    // Written over while it was read, it is read again as it is now.
                    let now = &this.lib.entries[entry];
                    if !now.same_version(&read_from) || now.path != path {
                        if let Ok(old) = res {
                            drop_images(vec![old.image], cx);
                        }
                        this.reload_current(ix, cx);
                        return;
                    }
                    match res {
                        Ok(mut r) => {
                            r.entry = entry;
                            // The early picture can be smaller than a
                            // large screen needs: shown now, sharpened.
                            let short = r.long < long;
                            this.show_ready(ix, r, cx);
                            if short && this.panes[ix].decoded_long < long {
                                this.panes[ix].decoded_long = long;
                                this.sharpen(ix, long, cx);
                            }
                        }
                        Err(_) => {
                            if failure.is_some_and(|failure| this.load_failed(ix, &path, failure, cx)) {
                                return;
                            }
                        }
                    }
                    this.prefetch(ix, cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Starts decoding the picture at `i`, which the mouse button went down on in
    /// the library. Most of a click is over by the time the button is let go.
    pub(crate) fn press_picture(&mut self, i: usize, cx: &mut Context<Self>) {
        let ix = self.picking_for.unwrap_or(self.focused).min(self.panes.len() - 1);
        let (Some(entry), Some(pane)) = (self.lib.entries.get(i), self.panes.get(ix)) else { return };
        // The one given on the command line waits for the library to be read.
        if entry.kind != Kind::Image || pane.is_ready(i) || self.early.as_ref().is_some_and(|e| e.pressed.is_none()) {
            return;
        }
        // Read as pages, it is decoded with the one beside it.
        if pane.folder_layout.is_some() || entry.path.parent().is_some_and(|d| self.lib.layouts.contains_key(d)) {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        let (read, long) = (entry.clone(), view_long(pane));
        self.early = Some(Early { entry: entry.clone(), what: EarlyFile::Picture(rx), pressed: Some(Instant::now()) });
        cx.background_executor()
            .spawn(async move {
                let _ = tx.send(decode_ready(&read, 0, long)).await;
            })
            .detach();
    }

    /// Plays the video `entry`, the `entry_ix`th file, in pane `ix`.
    fn start_video(&mut self, ix: usize, entry_ix: usize, entry: Entry, cx: &mut Context<Self>) {
        // A pane behind the library (its file went in a rescan) gets its
        // next video paused, as going to the library paused the one before;
        // going back to the player resumes it.
        let hidden = self.screen != Screen::Split && self.pip.is_none();
        let pane = &mut self.panes[ix];
        let (generation, muted) = (pane.generation, pane.muted);
        let looping = pane.repeats_video();
        let back = pane.back_at.as_ref().map(|b| b.at);
        let start = back.or_else(|| self.lib.resume_at(entry_ix)).unwrap_or(0.0);
        let started = match &mut pane.reel {
            Some(playing) => playing.open(&entry, (muted, pane.volume, pane.speed), pane.px_size),
            None => Video::start(&entry.path, muted, looping, pane.volume, pane.speed, start),
        };
        match started {
            Ok((video, rx)) => {
                video.set_target(pane.px_size.0, pane.px_size.1);
                // Not the size of the picture before: the video's
                // own comes on the next tick, once mpv knows it.
                pane.full = (0, 0);
                video.set_paused(pane.paused || hidden);
                if let Some(back) = &pane.back_at {
                    pane.ab = back.ab;
                    pane.ab_off = back.ab_off;
                    video.set_ab(pane.ab);
                    if let Some([audio, sub]) = back.tracks {
                        video.set_track(crate::mpv::TrackKind::Audio, audio);
                        video.set_track(crate::mpv::TrackKind::Sub, sub);
                    }
                } else if pane.reel.is_none() {
                    // Off, for A-B to start.
                    pane.ab_off = self.lib.loop_of(entry_ix);
                }
                // A VR video named as such opens looked around in.
                pane.around.mode = crate::sphere::detect(&entry.path, true);
                if let Some(degrees) = crate::sphere::bare_number(&entry.path) {
                    pane.around.named = pane.around.mode.take().map(|mode| (mode, degrees));
                }
                if let Some(mode) = pane.around.mode {
                    let (w, h) = sphere_size(pane.px_size);
                    video.set_sphere(Some(&crate::sphere::video_filter(mode, pane.around.view, w, h)));
                }
                pane.video = Some(video);
                pane.video_of = Some(entry.clone());
                pane.video_tail = None;
                let of = entry.clone();
                pane.tracks.clear();
                pane.chapters.clear();
                clear_image(pane.seek_preview.image.take().map(|v| v.1), cx);
                pane.time = (0.0, 0.0);
                cx.spawn(async move |this, cx| {
                    while let Ok(msg) = rx.recv().await {
                        let keep = this.update(cx, |this, cx| this.on_video(generation, msg, cx)).unwrap_or(false);
                        if !keep {
                            break;
                        }
                    }
                })
                .detach();
                self.know_a_growing_file(ix, of, cx);
            }
            Err(_) => {
                let path = entry.path.clone();
                self.load_failed(ix, &path, Failure::of(&path), cx);
            }
        }
    }

    /// Handles pane `ix` not being able to show `path`. Returns whether the
    /// pane moved on (or the library opened).
    ///
    /// A file gone from disk (moved or deleted since the last scan) leaves the
    /// pane's list, with the rest of its folder if that went too, and the next
    /// file shows at once instead of after a rescan. With nothing left in any
    /// pane the library opens. For a file still there the pane says it cannot
    /// show it.
    pub(crate) fn load_failed(&mut self, ix: usize, path: &Path, failure: Failure, cx: &mut Context<Self>) -> bool {
        let Failure { error, gone, folder_gone } = failure;
        if !gone {
            self.panes[ix].error = Some(error);
            return false;
        }
        let lib = &self.lib;
        let pane = &mut self.panes[ix];
        let keep = |k: usize| lib.path(k).is_some_and(|p| p != path && !(folder_gone && p.parent() == path.parent()));
        let kept_before = pane.retain_items(keep);
        // The library catches up in the background.
        self.rescan(cx);
        if self.panes[ix].items.is_empty() {
            self.panes[ix].error = Some(error);
            if self.panes.iter().all(|p| p.items.is_empty()) {
                self.go_browse(None, cx);
            }
            return true;
        }
        let pane = &mut self.panes[ix];
        pane.jump(kept_before.min(pane.items.len() - 1));
        pane.shown = None;
        self.load_current(ix, cx);
        true
    }

    /// Puts a decoded picture on screen in pane `ix`.
    pub(crate) fn show_ready(&mut self, ix: usize, r: Ready, cx: &mut Context<Self>) {
        #[cfg(feature = "devtools")]
        crate::optrace::decoded(self, ix, &r);
        // For packaging/macos/check-open.sh.
        if let Some(path) = self.lib.path(r.entry) {
            log::info!("shows {}", self.name_in_log(path));
        }
        let pane = &mut self.panes[ix];
        // A picture new on screen that says it is a 360° one (a sharper
        // decode of the same picture keeps the mode the user chose).
        let detect =
            pane.shown != Some(r.entry) && pane.around.mode.is_none() && pane.book.is_none() && pane.layout.is_none();
        pane.shown = Some(r.entry);
        pane.around.told = r.sphere.or(pane.around.told);
        pane.decoded_long = r.long;
        pane.frame_long = r.long;
        pane.full = r.full;
        pane.partial = r.partial;
        pane.first_missing = r.first_missing;
        pane.page_missing = !r.complete;
        pane.glass_src = Some(r.strip);
        pane.shown_at = Instant::now();
        pane.fades_gray = pane.draws_gray();
        pane.frame_arrived();
        let old = pane.frame.replace(r.image);
        // Turned, an animation stays at its frame.
        if pane.turning.is_none() {
            pane.frames.restart();
        }
        // The picture before fades out over the new one; one that was
        // still fading is let go.
        // Only a slideshow fades; a picture the user steps to shows at once.
        let mut gone: Vec<Arc<RenderImage>> = Vec::new();
        let fading_out = if self.fade && pane.zoom <= 1.0 && pane.auto_step {
            old.map(|o| (o, Instant::now()))
        } else {
            gone.extend(old);
            None
        };
        if let Some((o, _)) = std::mem::replace(&mut pane.fade_from, fading_out)
            && !gone.iter().any(|i| Arc::ptr_eq(i, &o))
        {
            gone.push(o);
        }
        gone.retain(|o| !pane.retains_image(o));
        drop_images(gone, cx);
        self.refresh_glass(ix, cx);
        // Zoom and pan in sync (Y): the new picture takes the view the other
        // panes show, instead of the fitted view a step starts from.
        if let Some(view) = self.synced_view(ix) {
            let pane = &mut self.panes[ix];
            (pane.zoom, pane.pan) = view;
        }
        // A view kept from the picture before (Z, or sync) may be panned
        // further than this one reaches past the pane, zoomed in or not:
        // keep it in view.
        self.panes[ix].clamp_pan();
        // A locked, zoomed-in view, a fit that shows more than the pane, or a pane that grew
        // while it was read: decode the new picture as sharp as it is drawn, and cut its
        // full-size part past 8K.
        let sharpening = self.sharpen_for_size(ix, cx);
        if self.panes[ix].zoom > 1.0 || self.panes[ix].wants_detail() {
            self.update_detail(ix, cx);
        }
        // An animation shows its first frame at once; every frame follows.
        if r.partial && !sharpening {
            let long = self.panes[ix].decoded_long;
            self.sharpen(ix, long, cx);
        }
        if let Some(mode) = r.sphere.filter(|_| detect) {
            self.panes[ix].around.mode = Some(mode);
            self.apply_sphere(ix, cx);
        } else if self.panes[ix].around.mode.is_some() {
            self.update_sphere(ix, cx);
        }
        if !self.panes[ix].motion.has && self.panes[ix].around.mode.is_none() {
            self.start_motion(ix, cx);
        }
        cx.notify();
    }

    /// Sets how pane `ix`'s picture fills it, from the fit menu. The zoom
    /// starts over from the new fit.
    pub(crate) fn set_fit(&mut self, ix: usize, fit: crate::pane::Fit, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        p.fit = fit;
        p.stretched = None;
        p.reset_view();
        self.pane_menu.take_if(|(_, menu)| *menu == PaneMenu::Fit);
        // Actual size and fill can show more of a big picture than was
        // decoded: decode again and cut the full-size part as zooming does.
        self.sharpen_for_size(ix, cx);
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// Shows what is in pane `ix` in black and white, or in color again. Like a turn it is
    /// of this picture, video or book alone. The next one has its colors, and it is kept
    /// nowhere.
    pub(crate) fn toggle_gray(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let of = p.current().and_then(|i| self.lib.path(i)).map(Into::into);
        p.gray = if p.gray.is_some() { None } else { of };
        cx.notify();
    }

    /// Whether the picture in pane `ix` can be turned. A video and the pages of a book
    /// are not.
    pub(crate) fn turns_here(&self, ix: usize) -> bool {
        let Some(p) = self.panes.get(ix).filter(|p| p.layout.is_none() && p.video.is_none()) else { return false };
        p.current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Image)
    }

    /// Sets whether zoom and pan are kept for the next picture (Z in the
    /// player).
    pub(crate) fn toggle_lock_view(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.panes.get_mut(ix) {
            p.lock_view = !p.lock_view;
        }
        cx.notify();
    }

    /// Lets go of pictures that finished fading out.
    pub(crate) fn end_fades(&mut self, cx: &mut Context<Self>) {
        for p in &mut self.panes {
            let Some((o, _)) = p.fade_from.take_if(|(_, at)| at.elapsed() >= FADE) else { continue };
            // Its sharp picture goes with the next frame, and may have kept
            // another from being made.
            if p.crisps.iter().any(|c| c.is_of(o.id)) {
                cx.notify();
            }
            if !p.retains_image(&o) {
                drop_images(vec![o], cx);
            }
        }
    }

    /// Decodes the picture pane `ix` shows next, so another step the same way
    /// (by key, button or slideshow) shows it at once.
    pub(crate) fn prefetch(&mut self, ix: usize, cx: &mut Context<Self>) {
        #[cfg(feature = "devtools")]
        if crate::optrace::no_prefetch() {
            return;
        }
        if self.settings.save_memory {
            return;
        }
        let pane = &mut self.panes[ix];
        let Some(next) = pane.peek(&mut self.rng).and_then(|p| pane.items.get(p).copied()) else { return };
        let long = view_long(pane);
        let entry = &self.lib.entries[next];
        if Some(next) == pane.current() || pane.is_ready(next) || entry.kind != Kind::Image {
            return;
        }
        let generation = pane.generation;
        let current = pane.current().and_then(|i| self.lib.path(i)).map(std::path::Path::to_path_buf);
        let entry = entry.clone();
        let read = entry.clone();
        let turn = crate::turn::of(&entry.path);
        let gate = self.gate_once("prefetch");
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { decode_ready(&read, next, long) }).await;
            gate.pass().await;
            let _ = this.update(cx, |this, cx| {
                this.came_in("prefetch");
                // The pane may have moved (1 pane kept from a split): found by generation.
                if let (Ok(mut r), Some(ix)) = (res, this.pane_of(generation))
                    && !this.settings.save_memory
                    && crate::turn::of(&entry.path) == turn
                    && this.panes[ix].current().and_then(|i| this.lib.path(i)) == current.as_deref()
                    // Written over meanwhile, it is not what the file holds.
                    && let Some(next) = this.lib.unchanged(&entry).filter(|i| this.panes[ix].items.contains(i))
                {
                    r.entry = next;
                    let evicted = this.panes[ix].keep(r);
                    drop_images(evicted, cx);
                }
            });
        })
        .detach();
    }

    /// Zooms pane `ix` by `factor` around `at` (relative to the pane's
    /// center), decoding the image sharper once zoomed past its decode.
    pub(crate) fn zoom_pane(&mut self, ix: usize, factor: f32, at: (f32, f32), cx: &mut Context<Self>) {
        // A column of pages does not zoom.
        if self.strip_at(ix).is_some() {
            return;
        }
        if let Some(need) = self.panes[ix].zoom_by(factor, at) {
            self.sharpen(ix, need, cx);
        }
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// Turns the picture in pane `ix` by `by`, a number of quarters or `turn::MIRROR` (Ctrl+R, and
    /// Ctrl+Shift+R back).
    ///
    /// The turn is kept in the library database and the file is left as it is.
    /// Its thumbnail is made again turned.
    pub(crate) fn turn_picture(&mut self, ix: usize, by: u8, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get(ix) else { return };
        let Some(i) = p.current() else { return };
        let Some(entry) = self.lib.entries.get(i).filter(|e| e.kind == Kind::Image).cloned() else { return };
        // Only the picture on screen: right after a step, the one before
        // still shows while the next loads. The picture being turned is on
        // screen though it loads again: a quick second press turns it on.
        let turning = p.turning.as_ref() == Some(&entry.path);
        if p.layout.is_some() || p.video.is_some() || !(p.on_screen() || turning) {
            return;
        }
        self.panes[ix].turning = Some(entry.path.clone());
        let q = crate::turn::turn(&entry.path, by);
        // Read ahead as its tile was pressed, it has the turn before.
        self.early.take_if(|e| e.is_of(&entry));
        self.save(crate::app::Mark::Turn(entry.path.clone(), q));
        // Each turn has thumbnails of its own in the cache, so none is deleted.
        // A quarter turn swaps its sides in the justified grid, and what the
        // orientation filter makes of it.
        self.packing.dirty = true;
        if self.orientation != crate::library::Orientation::All {
            self.reshow();
        }
        for cache in [&mut self.thumbs, &mut self.strip_thumbs] {
            drop_images(cache.remap(|k| (k != i).then_some(k)), cx);
        }
        // What every pane decoded ahead (another may hold it), and every
        // pane showing it.
        for j in 0..self.panes.len() {
            let p = &mut self.panes[j];
            let old = p.clear_ready();
            drop_images(old, cx);
            // A page of its column.
            p.column.aspects.remove(&entry.path);
            p.column.loading.retain(|path| *path != entry.path);
            let mut pages: Vec<_> = p.column.pages.extract_if(.., |s| s.path == entry.path).map(|s| s.image).collect();
            pages.retain(|image| !p.retains_image(image));
            drop_images(pages, cx);
            let beside = self.strip_at(j).is_none()
                && self.pair_versions(j).is_some_and(|pair| pair.iter().any(|e| e.path == entry.path));
            // Shown again as it was opened, in private mode or not.
            if self.panes[j].current() == Some(i) || beside {
                // Another pane's animation stays at its frame as well.
                if self.panes[j].current() == Some(i) {
                    self.panes[j].turning = Some(entry.path.clone());
                }
                self.reload_current(j, cx);
            } else if self.strip_at(j).is_some() {
                self.fill_strip(j, cx);
            }
        }
        cx.notify();
    }

    /// The picture on screen in pane `ix` at full size, once decoded.
    ///
    /// The first call starts decoding it, and the cut-out (zoomed in) or the
    /// sphere's view (V) that wanted it follows when it is done.
    fn full_picture(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<Arc<crate::pixels::Bgra>> {
        let pane = self.panes.get_mut(ix)?;
        let entry = pane.shown?;
        let generation = pane.generation;
        match &pane.sharp.whole {
            Some((e, b)) if *e == entry => Some(b.clone()),
            _ => {
                // A spread of book pages is shown as one picture with no
                // entry of its own (usize::MAX) for a moment while it is put
                // up; there is no one file to decode at full size.
                let e = self.lib.entries.get(entry)?.clone();
                if pane.sharp.loading != Some(entry) {
                    pane.sharp.loading = Some(entry);
                    let long = crate::pane::full_res_long(pane.full);
                    let gate = self.gate_once("full_res");
                    let read_from = e.clone();
                    cx.spawn(async move |this, cx| {
                        let res = cx
                            .background_executor()
                            .spawn(async move { thumb::decode_image(&e, long).map(|d| d.image) })
                            .await;
                        gate.pass().await;
                        let _ = this.update(cx, |this, cx| {
                            this.came_in("full_res");
                            // The pane may have moved (1 pane kept from a split): found by generation.
                            let Some(ix) = this.pane_of(generation) else { return };
                            // A rescan may have moved the file in the list.
                            let Some(entry) = this.lib.same_file(&read_from) else { return };
                            let p = &mut this.panes[ix];
                            if p.sharp.loading == Some(entry) {
                                p.sharp.loading = None;
                                if let Ok(b) = res
                                    && p.shown == Some(entry)
                                {
                                    p.sharp.whole = Some((entry, Arc::new(b)));
                                    this.update_detail(ix, cx);
                                    this.update_sphere(ix, cx);
                                }
                            }
                        });
                    })
                    .detach();
                }
                None
            }
        }
    }

    /// Draws the visible part cut from the full-size picture at screen
    /// resolution, past what the whole view was decoded at.
    ///
    /// A 100-megapixel photo zoomed in thus shows its own pixels, not a
    /// blown-up 8K copy. The full-size picture is decoded once. Cuts follow the
    /// view, one at a time, the newest view next.
    pub(crate) fn update_detail(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(ix) else { return };
        if !pane.wants_detail() {
            clear_image(pane.sharp.cut.take().map(|v| v.0), cx);
            return;
        }
        if pane.sharper_comes() {
            return;
        }
        let Some(entry) = pane.shown else { return };
        let generation = pane.generation;
        let Some(full) = self.full_picture(ix, cx) else { return };
        let pane = &mut self.panes[ix];
        if pane.sharp.busy {
            pane.sharp.again = true;
            return;
        }
        let (_, _, w, h) = pane.rect;
        let px_scale = pane.px_size.0 as f32 / w.max(1.0);
        let nearest = pane.enlarged();
        let Some((n, size)) = crate::pane::visible_part(pane.full, pane.placement(), w, h, px_scale, nearest) else {
            return;
        };
        pane.sharp.busy = true;
        pane.sharp.again = false;
        let gate = self.gate_once("detail");
        let Some(read_from) = self.lib.entries.get(entry).cloned() else { return };
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { crate::resize::cut(&full, n, size, nearest) }).await;
            gate.pass().await;
            let _ = this.update(cx, |this, cx| {
                this.came_in("detail");
                let image = res.ok().and_then(to_render_image);
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else {
                    clear_image(image, cx);
                    return;
                };
                let entry = this.lib.unchanged(&read_from);
                let p = &mut this.panes[ix];
                p.sharp.busy = false;
                if entry.is_none() || p.shown != entry {
                    clear_image(image, cx);
                    return;
                }
                if let Some(image) = image {
                    let old = p.sharp.cut.replace((image, n));
                    clear_image(old.map(|v| v.0), cx);
                }
                if p.sharp.again {
                    this.update_detail(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Goes between fit and actual size ("0" in the player).
    pub(crate) fn toggle_actual_size(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.panes[ix].around.mode.is_some() {
            self.zoom_sphere(ix, None, cx);
            return;
        }
        // Stretched, a picture has not its own shape at any zoom.
        let p = &self.panes[ix];
        if let Some(fit) = p.stretched {
            return self.set_fit(ix, fit, cx);
        }
        if p.fit == Fit::Stretch && p.zoom == 1.0 && p.video.is_none() {
            self.set_fit(ix, Fit::Actual, cx);
            self.panes[ix].stretched = Some(Fit::Stretch);
            return;
        }
        if let Some(need) = self.panes[ix].toggle_actual_size() {
            self.sharpen(ix, need, cx);
        }
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// The long side, in pixels, that pane `ix` draws its picture at, or each page of its
    /// spread, as it is fitted and zoomed.
    fn long_drawn(&self, ix: usize) -> u32 {
        let p = &self.panes[ix];
        let pages = self.book_view(ix).map(|(pages, _)| pages.len());
        let whole = pages.map_or(view_long(p), |n| page_long(p, n)) as f32;
        let fitted = if p.full.0 > 0 && p.rect.2 > 0.0 {
            let (.., w, h) = p.base(p.full.0 as f32, p.full.1 as f32);
            let across = w / pages.unwrap_or(1).max(1) as f32;
            (across.max(h) * p.px_size.0 as f32 / p.rect.2).max(whole)
        } else {
            whole
        };
        (fitted * p.zoom.max(1.0)).min(crate::pane::WHOLE_MAX as f32) as u32
    }

    /// Decodes what pane `ix` shows again when the pane grew (fewer panes, a
    /// larger window) and is now much larger than it was decoded for. A
    /// column's pages are filled in again.
    ///
    /// It used to stay at the smaller size, blurred, until the next picture. Returns whether a
    /// picture or a spread is decoded again.
    pub(crate) fn sharpen_for_size(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        if self.strip_at(ix).is_some() {
            self.fill_strip(ix, cx);
            return false;
        }
        let p = &self.panes[ix];
        if p.video.is_some() || p.frame.is_none() || p.error.is_some() {
            return false;
        }
        let need = self.long_drawn(ix);
        let again = self.panes[ix].request_sharper(need);
        if again {
            self.sharpen(ix, need, cx);
        }
        again
    }

    /// Decodes pane `ix`'s picture again with a long side of `need`, after
    /// zooming in past what was decoded.
    pub(crate) fn sharpen(&mut self, ix: usize, need: u32, cx: &mut Context<Self>) {
        let p = &self.panes[ix];
        let Some(i) = p.current() else { return };
        let generation = p.generation;
        #[cfg(feature = "devtools")]
        crate::optrace::sharpen_started(&mut self.panes[ix]);
        let entry = self.lib.entries[i].clone();
        // In book view the pages on screen are decoded again, side by side.
        let pages = self.book_view(ix);
        let crop = self.crops(ix);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    match pages {
                        Some((pages, rtl)) => decode_pages_zoomed(&pages, rtl, need, crop).map(|r| r.image),
                        None => thumb::decode_zoomed(&entry, need)
                            .and_then(|d| render_shown(d, need).ok_or_else(|| anyhow::anyhow!("cannot draw"))),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else { return };
                let pane = &mut this.panes[ix];
                #[cfg(feature = "devtools")]
                crate::optrace::sharpen_finished(pane, need, res.is_ok());
                if pane.sharper_arrived(need) {
                    match res {
                        Ok(image) => {
                            swap_image(&mut pane.frame, image, cx);
                            pane.frame_long = need;
                            pane.partial = false;
                        }
                        Err(_) => pane.decoded_long = pane.frame_long,
                    }
                    // The rest is cut from the picture at full size.
                    this.update_detail(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Expands the latest blurred strip to device resolution before upload.
    pub(crate) fn refresh_glass(&mut self, ix: usize, cx: &mut Context<Self>) {
        let strip = crate::ui_filmstrip::STRIP_GLASS_H * self.settings.filmstrip_scale();
        let Some(pane) = self.panes.get_mut(ix) else { return };
        let Some(src) = &pane.glass_src else { return };
        // The whole bottom strip, stretched under the whole bar: stable while
        // zooming or panning, and frosted edge to edge.
        let scale = pane.px_size.0 as f32 / pane.rect.2.max(1.0);
        let height = crate::ui_controls::PILL_H.max(strip);
        let size = glass::target_size((pane.px_size.0 as f32, height * scale), (4096, 256));
        if let Some(image) = to_render_image(glass::backdrop(src, size)) {
            swap_image(&mut pane.glass, image, cx);
            cx.notify();
        }
    }

    /// Steps pane `ix` `delta` items (pages, a screen in vertical scroll). A
    /// step by hand that lands on another item says where it landed, and
    /// whether it went round from the last to the first (or back).
    pub(crate) fn advance(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        // A pane just removed (see `set_focus`).
        if ix >= self.panes.len() {
            return;
        }
        let by_hand = !self.panes[ix].auto_step_next;
        if self.panes[ix].reel.is_some() {
            self.panes[ix].auto_step_next = false;
            return self.step_scene(ix, delta, by_hand, cx);
        }
        let (before, before_page, before_scroll) =
            (self.panes[ix].pos, self.panes[ix].page, self.panes[ix].column.scroll);
        let item = self.panes[ix].current();
        // To come back to in a column and in a book, if it stops here.
        let read = self.strip_at(ix).is_some() || self.panes[ix].book.is_some();
        let back = self.place_shown(ix).filter(|_| read);
        let (private, gray) = (self.panes[ix].opened_private, self.panes[ix].gray.clone());
        self.step_pane(ix, delta, cx);
        // In order: the slideshow, or a video played to its end, stops
        // after the last item instead of going round to the first.
        // A step from book to book says itself whether it went round:
        // volumes go in name order, not the list's.
        let volume_round = self.panes[ix].went_round.take();
        let p = &self.panes[ix];
        // A step forward that ends where it began went round too: the only
        // item of its list (a folder with one video) comes back to itself. One
        // further down the same tall page did not.
        let wrapped = volume_round.map_or(
            delta > 0
                && (p.pos < before || (p.pos == before && (p.page, p.column.scroll) <= (before_page, before_scroll))),
            |r| r && delta > 0,
        );
        if !by_hand && wrapped && p.order == PlayOrder::InOrder {
            let p = &mut self.panes[ix];
            // By the item: a shuffled folder read as pages went back to its
            // own order as the next one loaded.
            p.go_to(p.items.iter().position(|&k| Some(k) == item).unwrap_or(before));
            (p.page, p.column.scroll) = (before_page, before_scroll);
            p.paused = true;
            if back.is_some() {
                p.back_at = back;
                p.resumed = false;
            }
            self.load_current(ix, cx);
            // The same item, seen in the mode it was, and in its colors or not.
            if self.panes[ix].current() == item {
                (self.panes[ix].opened_private, self.panes[ix].gray) = (private, gray);
            }
            // Loaded again at its end, paused, a video draws no new frame:
            // its last one, still on screen, is this item's.
            let p = &mut self.panes[ix];
            if p.frame.is_some() && p.video.is_some() {
                p.frame_arrived();
            }
            return;
        }
        let p = &self.panes[ix];
        // Another item, or another page of a book.
        if by_hand && (p.pos != before || p.page != before_page) {
            // Went round: to an earlier item going forward, or (a lone
            // book) to an earlier page; and the other way back.
            let (pos, page) = (p.pos, p.page);
            let round = volume_round.unwrap_or_else(|| {
                !p.steps_at_random()
                    && ((delta > 0 && (pos < before || (pos == before && page < before_page)))
                        || (delta < 0 && (pos > before || (pos == before && page > before_page))))
            });
            if round {
                self.note(ix, Some(delta > 0), cx);
            }
            self.note_opened(ix);
        }
    }

    /// Where the book or the column of pane `ix` is, to open it there again.
    pub(crate) fn place_shown(&self, ix: usize) -> Option<crate::pane::BackAt> {
        let p = &self.panes[ix];
        let path = p.current().and_then(|i| self.lib.path(i))?.to_path_buf();
        let at = if p.book.is_some() { p.book_at() } else { 0.0 };
        let (scroll, end_seen) = (p.column.scroll, p.end_seen);
        Some(crate::pane::BackAt { path, at, ab: None, ab_off: None, tracks: None, scroll, end_seen, sent_back: false })
    }

    /// Shows a note over pane `ix` for a moment. It says that a step went
    /// round, or what `note_key` puts there (see `note_over`).
    pub(crate) fn note(&mut self, ix: usize, round_to_first: Option<bool>, cx: &mut Context<Self>) {
        let at = Instant::now();
        let p = &mut self.panes[ix];
        p.note = Some(Note { at, round_to_first, over: (p.current(), p.page) });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTE_TIME).await;
            let _ = this.update(cx, |this, cx| {
                // Found by its note: the pane may have moved (see `set_split`).
                if let Some(p) = this.panes.iter_mut().find(|p| p.note.is_some_and(|note| note.at == at)) {
                    p.note = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Handles the A-B button of video pane `ix`. It starts a loop between the
    /// A and B marks on the seek bar. Without marks they go to the ends of the
    /// video, to be dragged in. Pressed again, no loop. Each press says what it
    /// did in a note.
    pub(crate) fn toggle_ab(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let dur = p.video_length();
        if p.video.is_none() || dur <= 0.0 || p.reel.is_some() {
            return;
        }
        if p.ab.is_some() {
            p.end_ab();
            self.note_key(ix, i18n::t("note.ab_off").to_string(), cx);
        } else if let Some(ab) = p.ab_off.take().filter(|&(a, b)| a < b && b <= dur + 0.5) {
            p.ab = Some(ab);
            p.video.as_ref().expect("checked above").set_ab(p.ab);
            self.enter_loop(ix, cx);
        } else {
            p.ab = Some((0.0, dur));
            p.video.as_ref().expect("checked above").set_ab(p.ab);
            self.note_key(ix, i18n::t("note.ab_start").to_string(), cx);
        }
        cx.notify();
    }

    /// Drags mark B (or A, `b` false) of video pane `ix`'s A-B loop to fraction
    /// `f` of the video. The seek bar's preview shows the frame there.
    pub(crate) fn drag_ab(&mut self, ix: usize, b: bool, f: f64, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let (Some(marks), Some(video)) = (p.ab_marks(), &p.video) else { return };
        let dur = p.video_length();
        let Some((a, b_)) = crate::pane::drag_ab(marks, b, f * dur, dur) else { return };
        if p.ab.is_some() {
            p.ab = Some((a, b_));
            video.set_ab(p.ab);
        } else {
            p.ab_off = Some((a, b_));
        }
        let shown = if b { b_ } else { a } / dur;
        self.hover_seek(ix, Some(shown as f32), cx);
    }

    /// Ends the drag of an A-B mark of pane `ix`, and keeps the loop with the
    /// video.
    pub(crate) fn ab_dropped(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.hover_seek(ix, None, cx);
        self.enter_loop(ix, cx);
        self.keep_loop(ix);
    }

    /// Says the span of the A-B loop of pane `ix`, if it is on, and takes a
    /// playhead outside it back to A.
    ///
    /// mpv loops only when playback crosses B, so from past it the video played
    /// on to its end.
    fn enter_loop(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some((a, b)) = self.panes.get(ix).and_then(|p| p.ab) else { return };
        if let Some(video) = &self.panes[ix].video {
            let t = video.status().0;
            if t < a || t > b {
                video.seek_to(a);
            }
        }
        let text = i18n::tf("note.ab_loop", &[("a", i18n::clock(a)), ("b", i18n::clock(b))]);
        self.note_key(ix, text, cx);
    }

    /// Shows what a key just did ("1.5×", "Volume 60", a subtitle's name) over
    /// pane `ix`, where a note goes and for as long.
    pub(crate) fn note_key(&mut self, ix: usize, text: String, cx: &mut Context<Self>) {
        self.note(ix, None, cx);
        let p = &mut self.panes[ix];
        p.key_note = p.note.map(|note| (note.at, text));
    }

    /// The note over pane `ix` while it shows. It is what a key just did, or
    /// "Back to the first" (or "To the last") when a step went round.
    pub(crate) fn note_over(&self, ix: usize) -> Option<String> {
        let p = &self.panes[ix];
        let note = p.note?;
        if let Some((key_at, text)) = &p.key_note
            && *key_at == note.at
        {
            return Some(text.clone());
        }
        // Moved on since, it is no longer there.
        note.round_to_first
            .filter(|_| note.over == (p.current(), p.page))
            .map(|first| i18n::t(if first { "pane.wrapped_first" } else { "pane.wrapped_last" }).to_string())
    }

    /// What the title bar says in the viewer, which is the name of the file in
    /// the chosen pane, and its place when there is more than one. With file names
    /// hidden it is the place alone.
    pub(crate) fn title(&self) -> Option<(String, Option<String>)> {
        if self.screen != Screen::Split {
            return None;
        }
        let p = self.panes.get(self.focused)?;
        let path = self.lib.path(p.current()?)?;
        let n = p.reel.as_ref().map_or_else(|| p.place().1, |playing| playing.reel.len());
        let place = (n > 1).then(|| self.counter(self.focused));
        match self.file_name_of(path) {
            Some(name) => Some((name, place)),
            None => Some((place?, None)),
        }
    }

    fn step_pane(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        // The page a book is left at is noted before the step, which can
        // take the pane on to another item before the next tick would.
        self.note_book_pages(crate::app::now_secs());
        let p = &mut self.panes[ix];
        // Set by the slideshow just before; any other step is the user's.
        p.auto_step = std::mem::take(&mut p.auto_step_next);
        p.went_back = delta < 0;
        p.column.stopped = false;
        if p.items.is_empty() {
            return;
        }
        // The only item, by hand: nowhere to go. Loaded again it lost its
        // zoom, and a video its tracks and A-B loop. One that failed to
        // open is tried again, and a slideshow plays its one video again.
        let one_page = p.book.as_ref().is_none_or(|b| b.len() == 1);
        let stays = p.items.len() == 1 && one_page && !p.auto_step && p.error.is_none();
        // A book is entered from its first page, or going back from its last.
        let entered_at = if delta < 0 { usize::MAX } else { 0 };
        // Vertical scroll moves most of a pane down or up; past either end,
        // the next or previous item.
        if let Some((_, n)) = self.strip_at(ix) {
            let h = self.panes[ix].rect.3;
            let at = |p: &Pane| (p.page, p.pos, p.column.scroll);
            let before = at(&self.panes[ix]);
            // Moved, even if only up to the end: stay there; already at the
            // end: on to the next item.
            if !self.scroll_strip(ix, delta as f32 * h * 0.85, cx) || at(&self.panes[ix]) != before {
                // On to a book of the same folder, maybe.
                let to = self.panes[ix].pos;
                self.pass_series_behind(ix, before.1);
                if self.panes[ix].pos != to {
                    self.panes[ix].page = entered_at;
                    self.load_current(ix, cx);
                }
                return;
            }
            if stays {
                return;
            }
            let p = &mut self.panes[ix];
            let from = p.pos;
            match (p.book.is_some(), delta > 0) {
                (true, _) => self.step_book(ix, delta),
                (false, true) => p.go_to(0),
                (false, false) => p.go_to(n - 1),
            }
            self.panes[ix].page = entered_at;
            self.pass_series_behind(ix, from);
            self.load_current(ix, cx);
            return;
        }
        if stays {
            return;
        }
        let p = &mut self.panes[ix];
        let from = p.pos;
        // Book view turns pages: one or two at a time, the cover alone.
        if let Some(layout) = p.layout
            && !(p.steps_at_random() && p.book.is_none())
        {
            let in_book = p.book.is_some();
            let (start, n) = p.place();
            let (to, last) = {
                let alone = self.alone(ix);
                (layout.step_in(start, delta, n, &alone), layout.view_start_in(n - 1, &alone))
            };
            let p = &mut self.panes[ix];
            match to {
                Some(s) if in_book => p.page = s,
                Some(s) => {
                    p.go_to(s);
                    p.page = entered_at;
                }
                // Past either end of a book: the next or previous item.
                None if in_book => {
                    self.step_book(ix, delta);
                    self.panes[ix].page = entered_at;
                }
                // Past either end of a folder: around to the other end.
                None => {
                    p.go_to(if delta > 0 { 0 } else { last });
                    p.page = entered_at;
                }
            }
        } else {
            p.step(delta, &mut self.rng);
            p.page = entered_at;
        }
        self.pass_series_behind(ix, from);
        self.load_current(ix, cx);
    }

    /// Has pane `ix`, played in order and just gone on from `from`, pass over the
    /// books that lead back (see `pane::past_series_behind`).
    fn pass_series_behind(&mut self, ix: usize, from: usize) {
        let p = &self.panes[ix];
        if !p.auto_step || p.order != PlayOrder::InOrder || p.went_back || p.pos == from || p.went_round == Some(true) {
            return;
        }
        // Went round already.
        if p.went_round.is_none() && p.pos < from {
            return;
        }
        let paths: Option<Vec<&Path>> = p.items.iter().map(|&i| self.lib.path(i)).collect();
        let Some(paths) = paths else { return };
        let to = crate::pane::past_series_behind(from, p.pos, &paths);
        let p = &mut self.panes[ix];
        match to {
            Some(to) if to == p.pos => {}
            Some(to) => p.go_to(to),
            None => {
                p.go_to(0);
                p.went_round = Some(true);
            }
        }
    }

    /// Goes to the first or last item of pane `ix`'s folder, or the first or
    /// last page of its book (Home and End). In vertical scroll it goes to the
    /// top or the end of the column.
    pub(crate) fn go_to_end(&mut self, ix: usize, end: bool, cx: &mut Context<Self>) {
        self.note_book_pages(crate::app::now_secs());
        let p = &mut self.panes[ix];
        p.auto_step = std::mem::take(&mut p.auto_step_next);
        p.column.stopped = false;
        if self.strip_at(ix).is_some() {
            if end {
                self.strip_to_end(ix, self.private, cx);
            } else {
                self.scroll_strip(ix, f32::MIN, cx);
            }
            return;
        }
        let p = &self.panes[ix];
        if let Some(playing) = &p.reel {
            let last = playing.reel.len() - 1;
            return self.go_scene(ix, if end { last } else { 0 }, None, cx);
        }
        let (_, n) = p.place();
        if n == 0 {
            return;
        }
        // Book view shows the last page with the one beside it.
        let to = match (end, p.layout) {
            (false, _) => 0,
            (true, Some(layout)) => layout.view_start_in(n - 1, &self.alone(ix)),
            (true, None) => n - 1,
        };
        let p = &mut self.panes[ix];
        // There already: loaded again, a video lost its tracks and A-B loop.
        let (at, _) = p.place();
        if at != to || p.error.is_some() {
            if p.book.is_some() {
                p.page = to;
            } else {
                p.go_to(to);
                p.page = 0;
            }
            self.load_current(ix, cx);
        }
        self.note_opened(ix);
    }

    /// Where pane `ix` is in its folder ("5 / 15"), or in book view which pages
    /// are shown ("12-13 / 120"). In vertical scroll they are the top row's.
    pub(crate) fn counter(&self, ix: usize) -> String {
        let pane = &self.panes[ix];
        if let Some(playing) = &pane.reel {
            return format!("{} / {}", playing.reel.at() + 1, playing.reel.len());
        }
        let (start, n) = pane.place();
        let alone = self.alone(ix);
        let shown = pane.layout.map(|l| {
            let mut v = l.shown_pages(start, n, &alone);
            v.sort_unstable();
            v
        });
        // Skipped pages keep their numbers.
        let number = |k: usize| pane.book.as_ref().map_or(k, |b| b.place_of(k)) + 1;
        let n = pane.book.as_ref().map_or(n, |b| b.all_pages().len());
        match shown {
            Some(v) if v.len() == 2 => format!("{}-{} / {n}", number(v[0]), number(v[1])),
            _ => format!("{} / {n}", number(start)),
        }
    }

    /// Goes to the next play order for pane `ix` (R), see `Pane::next_mode`.
    ///
    /// A folder in book view or vertical scroll shows its pictures one at a
    /// time while shuffled, and as pages again after, so what it shows is
    /// loaded again at once when shuffle goes on or off. It kept showing the
    /// column's or the spread's picture, stretched over the pane at the
    /// column's lower resolution.
    pub(crate) fn cycle_play_order(&mut self, ix: usize, cx: &mut Context<Self>) {
        let video =
            self.panes[ix].current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Video);
        let p = &mut self.panes[ix];
        let was = p.shuffled();
        p.next_mode(video);
        if p.shuffled() != was {
            self.order_changed(ix, cx);
        }
        cx.notify();
    }

    /// Shows what pane `ix` has in the order it was just given (see `cycle_play_order`).
    pub(crate) fn order_changed(&mut self, ix: usize, cx: &mut Context<Self>) {
        let p = &mut self.panes[ix];
        if p.layout.is_none() || p.book.is_some() {
            return;
        }
        if p.video.is_some() {
            // It plays on as it is: started again it lost its tracks and
            // its A-B loop.
            p.arrange(p.shuffled(), &mut self.rng);
        } else {
            self.reload_current(ix, cx);
        }
    }
}

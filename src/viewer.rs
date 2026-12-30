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
mod early;
mod loops;
pub(crate) mod loupe;
pub(crate) mod pages;
mod resize;
mod scenes;
mod steps;
mod sync;
mod zoom;

use early::EarlyFile;
pub(crate) use early::{Early, EarlyPage};

use decode::decode_ready;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use around::sphere_size;
use gpui::{Context, RenderImage};

use crate::app::{FADE, PaneMenu, Rosier, Screen};
use crate::entries::EntryIx;
use crate::i18n;
use crate::media::{Entry, Kind};
use crate::open_book::OpenBook;
use crate::pane::{Note, Pane, PaneError, Ready};
use crate::render_images::{clear_image, drop_images, swap_image, to_render_image};
use crate::video::Video;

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
fn view_long(p: &Pane) -> u32 {
    p.px_size.0.max(p.px_size.1).max(256)
}

/// Long side to decode each of `n` pages of a book view at. A page of a spread
/// needs the pane's height, or its share of the width.
pub(crate) fn page_long(p: &Pane, n: usize) -> u32 {
    let (w, h) = p.px_size;
    h.max(w / n.max(1) as u32).max(256)
}

/// How long a pressed picture is held for a click that does not come (a drag).
const PRESS_HELD: std::time::Duration = std::time::Duration::from_secs(1);

impl Rosier {
    /// Looks for the motion of pane `ix`'s picture in the background and,
    /// for a motion photo, plays it once over the still (muted).
    pub(crate) fn start_motion(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let Some(i) = p.current() else { return };
        let entry = &self.lib.entries[i];
        if entry.kind != Kind::Image || p.layout.is_some() {
            return;
        }
        let path = entry.path.clone();
        let generation = p.generation;
        let keep = !self.saver.private && !p.opened_private && !self.in_private_source(&path);
        cx.spawn(async move |this, cx| {
            let clip = cx
                .background_executor()
                .spawn(async move { crate::motion::find(&path).and_then(|c| crate::motion::playable(&path, &c, keep)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else { return };
                let p = &mut this.viewer.panes[ix];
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
                                let p = &mut this.viewer.panes[ix];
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
        let (private, item) = (self.viewer.panes[ix].opened_private, self.viewer.panes[ix].current());
        self.viewer.panes[ix].shown = None;
        self.load_current(ix, cx);
        // Another item now (a folder's spread starting elsewhere) is one
        // shown in the mode it is now.
        if self.viewer.panes[ix].current() == item {
            self.viewer.panes[ix].opened_private = private;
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
        if let Some(p) = self.viewer.panes.get_mut(ix) {
            let current = p.current();
            p.note.take_if(|note| note.over.0 != current);
        }
        let view = self.synced_view(ix);
        let pane = &mut self.viewer.panes[ix];
        scenes::meet_scene(pane, &self.lib);
        pane.gray_left = Some(pane.draws_gray());
        // Pictures that are read as pages, several at once, are gray together.
        let now = pane.current().and_then(|i| self.lib.path(i));
        let picture = |p: &std::path::Path| crate::media::kind_of(p) == Some(Kind::Image);
        let together = |a: &std::path::Path, b: &std::path::Path| pane.layout.is_some() && picture(a) && picture(b);
        let same = |of: &std::path::Path| now.filter(|now| *now == of || together(now, of));
        pane.gray = pane.gray.take().and_then(|of| same(&of)).map(Into::into);
        pane.opened_private = self.saver.private;
        // Another item: the picture turned last is no longer the one to
        // turn again while it loads (see turn_picture).
        let path = pane.current().and_then(|i| self.lib.path(i));
        if pane.turning.as_deref() != path {
            pane.turning = None;
        }
        let video_next = pane.current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Video);
        self.let_go_of_seek_bar(ix);
        let pane = &mut self.viewer.panes[ix];
        pane.begin_with(pane.current().and_then(|i| self.lib.entries.get(i)).cloned().as_ref());
        let images = pane.begin_item(video_next);
        drop_images(images, cx);
        // In sync, it keeps the view it has with the others: when all of
        // them step, none is left to take it from once its picture comes.
        let pane = &mut self.viewer.panes[ix];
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
            let pane = &mut self.viewer.panes[ix];
            (pane.zoom, pane.pan) = (zoom, pan);
        }
        let pane = &mut self.viewer.panes[ix];
        let generation = pane.generation;
        let Some(entry_ix) = pane.current() else { return };
        let entry = self.lib.entries[entry_ix].clone();
        if self.viewer.show_info {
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
            Kind::Book => self.viewer.panes[ix].error = Some(cannot_open(&entry.path)),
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
    fn still_showing(&self, generation: u64, file: &Entry) -> Option<(usize, EntryIx)> {
        let ix = self.pane_of(generation)?;
        let entry = self.viewer.panes[ix]
            .current()
            .filter(|&i| self.lib.entries.get(i).is_some_and(|now| now.path == file.path || now.id == file.id))?;
        Some((ix, entry))
    }

    /// Lists the pages of the book `entry`, the `entry_ix`th file, and shows
    /// it in pane `ix`.
    fn read_book(&mut self, ix: usize, entry_ix: EntryIx, entry: Entry, cx: &mut Context<Self>) {
        let generation = self.viewer.panes[ix].generation;
        let path = entry.path.clone();
        let upto = self.sizes_to_open(ix, entry_ix);
        let early = match self.viewer.early.take_if(|e| e.is_of(&entry)).map(|e| e.what) {
            Some(EarlyFile::Book(book)) => {
                self.viewer.early_page = Some(book.first);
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
                let p = &mut this.viewer.panes[ix];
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
    fn read_picture(&mut self, ix: usize, entry_ix: EntryIx, entry: Entry, cx: &mut Context<Self>) {
        let pane = &mut self.viewer.panes[ix];
        let generation = pane.generation;
        let long = view_long(pane);
        let early = match self.viewer.early.take().filter(|e| e.is_of(&entry)).map(|e| e.what) {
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
                    Some(rx) => rx.recv().await.unwrap_or_else(|e| Err(e.into())),
                    None => cx.background_executor().spawn(async move { decode_ready(&entry, long) }).await,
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
                            r.entry = Some(entry);
                            // The early picture can be smaller than a
                            // large screen needs: shown now, sharpened.
                            let short = r.long < long;
                            this.show_ready(ix, r, cx);
                            if short && this.viewer.panes[ix].decoded_long < long {
                                this.viewer.panes[ix].decoded_long = long;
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
    pub(crate) fn press_picture(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        let ix = self.viewer.picking_for.unwrap_or(self.viewer.focused).min(self.viewer.panes.len() - 1);
        let (Some(entry), Some(pane)) = (self.lib.entries.get(i), self.viewer.panes.get(ix)) else { return };
        // The one given on the command line waits for the library to be read.
        if entry.kind != Kind::Image
            || pane.is_ready(i)
            || self.viewer.early.as_ref().is_some_and(|e| e.pressed.is_none())
        {
            return;
        }
        // Read as pages, it is decoded with the one beside it.
        if pane.folder_layout.is_some() || entry.path.parent().is_some_and(|d| self.lib.layouts.contains_key(d)) {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        let (read, long) = (entry.clone(), view_long(pane));
        self.viewer.early =
            Some(Early { entry: entry.clone(), what: EarlyFile::Picture(rx), pressed: Some(Instant::now()) });
        cx.background_executor()
            .spawn(async move {
                let _ = tx.send(decode_ready(&read, long)).await;
            })
            .detach();
    }

    /// Plays the video `entry`, the `entry_ix`th file, in pane `ix`.
    fn start_video(&mut self, ix: usize, entry_ix: EntryIx, entry: Entry, cx: &mut Context<Self>) {
        // A pane behind the library (its file went in a rescan) gets its
        // next video paused, as going to the library paused the one before;
        // going back to the player resumes it.
        let hidden = self.screen != Screen::Split && self.viewer.pip.is_none();
        let pane = &mut self.viewer.panes[ix];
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
            self.viewer.panes[ix].error = Some(error);
            return false;
        }
        let lib = &self.lib;
        let pane = &mut self.viewer.panes[ix];
        let keep = |k: EntryIx| lib.path(k).is_some_and(|p| p != path && !(folder_gone && p.parent() == path.parent()));
        let kept_before = pane.queue.retain(keep);
        // The library catches up in the background.
        self.rescan(cx);
        if self.viewer.panes[ix].items.is_empty() {
            self.viewer.panes[ix].error = Some(error);
            if self.viewer.panes.iter().all(|p| p.items.is_empty()) {
                self.go_browse(None, cx);
            }
            return true;
        }
        let pane = &mut self.viewer.panes[ix];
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
        if let Some(path) = r.entry.and_then(|i| self.lib.path(i)) {
            log::info!("shows {}", self.name_in_log(path));
        }
        let pane = &mut self.viewer.panes[ix];
        // A picture new on screen that says it is a 360° one (a sharper
        // decode of the same picture keeps the mode the user chose).
        let detect =
            pane.shown != r.entry && pane.around.mode.is_none() && pane.book.is_none() && pane.layout.is_none();
        pane.shown = r.entry;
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
        let fading_out = if self.viewer.fade && pane.zoom <= 1.0 && pane.auto_step {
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
            let pane = &mut self.viewer.panes[ix];
            (pane.zoom, pane.pan) = view;
        }
        // A view kept from the picture before (Z, or sync) may be panned
        // further than this one reaches past the pane, zoomed in or not:
        // keep it in view.
        self.viewer.panes[ix].clamp_pan();
        // A locked, zoomed-in view, a fit that shows more than the pane, or a pane that grew
        // while it was read: decode the new picture as sharp as it is drawn, and cut its
        // full-size part past 8K.
        let sharpening = self.sharpen_for_size(ix, cx);
        if self.viewer.panes[ix].zoom > 1.0 || self.viewer.panes[ix].wants_detail() {
            self.update_detail(ix, cx);
        }
        // An animation shows its first frame at once; every frame follows.
        if r.partial && !sharpening {
            let long = self.viewer.panes[ix].decoded_long;
            self.sharpen(ix, long, cx);
        }
        if let Some(mode) = r.sphere.filter(|_| detect) {
            self.viewer.panes[ix].around.mode = Some(mode);
            self.apply_sphere(ix, cx);
        } else if self.viewer.panes[ix].around.mode.is_some() {
            self.update_sphere(ix, cx);
        }
        if !self.viewer.panes[ix].motion.has && self.viewer.panes[ix].around.mode.is_none() {
            self.start_motion(ix, cx);
        }
        cx.notify();
    }

    /// Sets how pane `ix`'s picture fills it, from the fit menu. The zoom
    /// starts over from the new fit.
    pub(crate) fn set_fit(&mut self, ix: usize, fit: crate::pane::Fit, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        p.fit = fit;
        p.stretched = None;
        p.reset_view();
        self.shell.pane_menu.take_if(|(_, menu)| *menu == PaneMenu::Fit);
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
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        let of = p.current().and_then(|i| self.lib.path(i)).map(Into::into);
        p.gray = if p.gray.is_some() { None } else { of };
        cx.notify();
    }

    /// Whether the picture in pane `ix` can be turned. A video and the pages of a book
    /// are not.
    pub(crate) fn turns_here(&self, ix: usize) -> bool {
        let Some(p) = self.viewer.panes.get(ix).filter(|p| p.layout.is_none() && p.video.is_none()) else {
            return false;
        };
        p.current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Image)
    }

    /// Sets whether zoom and pan are kept for the next picture (Z in the
    /// player).
    pub(crate) fn toggle_lock_view(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.viewer.panes.get_mut(ix) {
            p.lock_view = !p.lock_view;
        }
        cx.notify();
    }

    /// Lets go of pictures that finished fading out.
    pub(crate) fn end_fades(&mut self, cx: &mut Context<Self>) {
        for p in &mut self.viewer.panes {
            let Some((o, _)) = p.fade_from.take_if(|(_, at)| at.elapsed() >= FADE) else { continue };
            // Its sharp picture goes with the next frame, and may have kept
            // another from being made.
            if p.crisps.iter().any(|c| c.of == o.id) {
                cx.notify();
            }
            if !p.retains_image(&o) {
                drop_images(vec![o], cx);
            }
        }
    }

    /// Turns the picture in pane `ix` by `by`, a number of quarters or `turn::MIRROR` (Ctrl+R, and
    /// Ctrl+Shift+R back).
    ///
    /// The turn is kept in the library database and the file is left as it is.
    /// Its thumbnail is made again turned.
    pub(crate) fn turn_picture(&mut self, ix: usize, by: u8, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let Some(i) = p.current() else { return };
        let Some(entry) = self.lib.entries.get(i).filter(|e| e.kind == Kind::Image).cloned() else { return };
        // Only the picture on screen: right after a step, the one before
        // still shows while the next loads. The picture being turned is on
        // screen though it loads again: a quick second press turns it on.
        let turning = p.turning.as_ref() == Some(&entry.path);
        if p.layout.is_some() || p.video.is_some() || !(p.on_screen() || turning) {
            return;
        }
        self.viewer.panes[ix].turning = Some(entry.path.clone());
        let q = crate::turn::turn(&entry.path, by);
        // Read ahead as its tile was pressed, it has the turn before.
        self.viewer.early.take_if(|e| e.is_of(&entry));
        self.save(crate::app::Mark::Turn(entry.path.clone(), q));
        // Each turn has thumbnails of its own in the cache, so none is deleted.
        // A quarter turn swaps its sides in the justified grid, and what the
        // orientation filter makes of it.
        self.browser.packing.dirty = true;
        if self.browser.orientation != crate::library::Orientation::All {
            self.reshow();
        }
        for cache in [&mut self.pictures.thumbs, &mut self.pictures.strip_thumbs] {
            drop_images(cache.remap(|k| (k != i).then_some(k)), cx);
        }
        // What every pane decoded ahead (another may hold it), and every
        // pane showing it.
        for j in 0..self.viewer.panes.len() {
            let p = &mut self.viewer.panes[j];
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
            if self.viewer.panes[j].current() == Some(i) || beside {
                // Another pane's animation stays at its frame as well.
                if self.viewer.panes[j].current() == Some(i) {
                    self.viewer.panes[j].turning = Some(entry.path.clone());
                }
                self.reload_current(j, cx);
            } else if self.strip_at(j).is_some() {
                self.fill_strip(j, cx);
            }
        }
        cx.notify();
    }

    /// Where the book or the column of pane `ix` is, to open it there again.
    pub(crate) fn place_shown(&self, ix: usize) -> Option<crate::pane::BackAt> {
        let p = &self.viewer.panes[ix];
        let path = p.current().and_then(|i| self.lib.path(i))?.to_path_buf();
        let at = if p.book.is_some() { p.book_at() } else { 0.0 };
        let (scroll, end_seen) = (p.column.scroll, p.end_seen);
        Some(crate::pane::BackAt { path, at, ab: None, ab_off: None, tracks: None, scroll, end_seen, sent_back: false })
    }

    /// Shows a note over pane `ix` for a moment. It says that a step went
    /// round, or what `note_key` puts there (see `note_over`).
    fn note(&mut self, ix: usize, round_to_first: Option<bool>, cx: &mut Context<Self>) {
        let at = Instant::now();
        let p = &mut self.viewer.panes[ix];
        p.note = Some(Note { at, round_to_first, over: (p.current(), p.page) });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTE_TIME).await;
            let _ = this.update(cx, |this, cx| {
                // Found by its note: the pane may have moved (see `set_split`).
                if let Some(p) = this.viewer.panes.iter_mut().find(|p| p.note.is_some_and(|note| note.at == at)) {
                    p.note = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Shows what a key just did ("1.5×", "Volume 60", a subtitle's name) over
    /// pane `ix`, where a note goes and for as long.
    pub(crate) fn note_key(&mut self, ix: usize, text: String, cx: &mut Context<Self>) {
        self.note(ix, None, cx);
        let p = &mut self.viewer.panes[ix];
        p.key_note = p.note.map(|note| (note.at, text));
    }

    /// The note over pane `ix` while it shows. It is what a key just did, or
    /// "Back to the first" (or "To the last") when a step went round.
    pub(crate) fn note_over(&self, ix: usize) -> Option<String> {
        let p = &self.viewer.panes[ix];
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
        let p = self.viewer.panes.get(self.viewer.focused)?;
        let path = self.lib.path(p.current()?)?;
        let n = p.reel.as_ref().map_or_else(|| p.place().1, |playing| playing.reel.len());
        let place = (n > 1).then(|| self.counter(self.viewer.focused));
        match self.file_name_of(path) {
            Some(name) => Some((name, place)),
            None => Some((place?, None)),
        }
    }
}

//! What a pane shows: decoding the picture (or the pages of a book view),
//! keeping the next one ready, zoom and pan, and the sharper decodes and
//! full-size cut-outs zooming in needs. Methods of `Rosier` that drive one
//! pane's picture live here; the library, sessions and input stay in app.rs.

mod decode;
pub(crate) mod loupe;

use decode::{decode_pages, decode_pages_zoomed, decode_ready};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, RenderImage};

use crate::app::{FADE, PaneMenu, Rosier, Screen};
use crate::media::{Entry, Kind};
use crate::pane::{Pane, PaneError, Ready};
use crate::render_images::{clear_image, drop_images, render_shown, swap_image, to_render_image};
use crate::video::Video;
use crate::{db, glass, i18n, thumb};

/// Why `path` cannot be shown, as said under "Can't open this file": gone,
/// not readable, a video with no libmpv to play it, or its contents not
/// read (damaged, or a format rosier does not read).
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

/// How long a step by hand shows where it landed.
const POSITION_NOTE: std::time::Duration = std::time::Duration::from_millis(1500);

/// Long side to decode a picture at for pane `p`: its size in pixels.
pub(crate) fn view_long(p: &Pane) -> u32 {
    p.px_size.0.max(p.px_size.1).max(256)
}

/// Long side to decode each of `n` pages of a book view at: a page of a
/// spread needs the pane's height, or its share of the width.
pub(crate) fn page_long(p: &Pane, n: usize) -> u32 {
    let (w, h) = p.px_size;
    h.max(w / n.max(1) as u32).max(256)
}

/// The picture given on the command line, decoding on its own thread from
/// the moment rosier starts: the window and the library take long enough
/// that it is usually ready when its pane asks for it.
/// Long side the early picture decodes at: a full HD screen's.
const EARLY_LONG: u32 = 1920;

pub(crate) struct Early {
    path: PathBuf,
    rx: async_channel::Receiver<anyhow::Result<Ready>>,
}

impl Early {
    /// Starts decoding the first picture in `args`. The window's size is not
    /// known yet; the decode fills a maximized full HD window (a JPEG costs
    /// about the same at that size as at a smaller one, other formats decode
    /// whole either way), and a larger screen sharpens it after it shows.
    pub(crate) fn start(args: &[PathBuf], db_path: &std::path::Path) -> Option<Self> {
        let path = args.iter().find(|p| p.is_file())?;
        let path = crate::media::canonical_or_original(path);
        let entry = crate::media::entry(path.clone(), || std::fs::metadata(&path).ok())?;
        if entry.kind != Kind::Image {
            return None;
        }
        let long = view_long(&Pane::empty()).max(EARLY_LONG);
        let (tx, rx) = async_channel::bounded(1);
        let db_path = db_path.to_path_buf();
        std::thread::spawn(move || {
            // A picture turned before (Ctrl+R) shows turned at once: the
            // turns are read here, before the library is.
            if let Ok(turns) = db::open(&db_path).and_then(|c| db::turns(&c)) {
                crate::turn::load(turns);
            }
            tx.send_blocking(decode_ready(&entry, 0, long))
        });
        Some(Self { path, rx })
    }
}

/// What a decoded book view shows: its pages, direction and size.
pub(crate) fn book_key(pages: &[crate::media::Entry], rtl: bool, long: u32, crop: bool) -> crate::pane::BookKey {
    (pages.iter().map(|e| e.path.clone()).collect(), rtl, long, crop)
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
        let keep = !self.private && !p.opened_private;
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
                p.has_motion = true;
                let Ok((video, rx)) = Video::start(&clip, true, false, p.volume, 1.0, 0.0) else { return };
                video.set_target(p.px_size.0, p.px_size.1);
                p.motion = Some(video);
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
                                            swap_image(&mut p.motion_frame, image, cx);
                                        }
                                        cx.notify();
                                        true
                                    }
                                    // Played once: back to the still.
                                    _ => {
                                        p.motion = None;
                                        clear_image(p.motion_frame.take(), cx);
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

    /// Shows pane `ix`'s item again, by itself (written over, or its
    /// book's pages grouped anew): opened in private mode or not as it was
    /// before, whatever the mode is now.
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

    /// Shows `panes[ix].items[pos]`: decodes an image, or starts a video.
    pub(crate) fn load_current(&mut self, ix: usize, cx: &mut Context<Self>) {
        // Moved on from where a step went round: that is no longer news.
        if let Some(p) = self.panes.get_mut(ix) {
            let current = p.current();
            if let Some(note) = p.note.as_mut()
                && note.2 != current
            {
                note.1 = None;
            }
        }
        let view = self.synced_view(ix);
        let pane = &mut self.panes[ix];
        pane.opened_private = self.private;
        // Another item: the picture turned last is no longer the one to
        // turn again while it loads (see turn_picture).
        let path = pane.current().and_then(|i| self.lib.path(i));
        if pane.turning.as_deref() != path {
            pane.turning = None;
        }
        let muted = pane.muted;
        let video_next = pane.current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Video);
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
            pane.scroll = back.scroll;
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
            let path = entry.path.clone();
            #[cfg(test)]
            let gate = self.test_gates.get("book").cloned();
            cx.spawn(async move |this, cx| {
                let work_path = path.clone();
                // The pages' sizes too, before the book is shown: pairs
                // made again once they came would move the page on screen.
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        crate::book::pages(&work_path).map(|pages| {
                            let (wide, unread) = crate::book::wide_pages(&work_path, &pages);
                            (pages, wide, unread)
                        })
                    })
                    .await;
                #[cfg(test)]
                if let Some(gate) = gate {
                    let _ = gate.recv().await;
                }
                let _ = this.update(cx, |this, cx| {
                    // The pane may have moved (1 pane kept from a split): found by generation.
                    let Some(ix) = this.pane_of(generation) else { return };
                    let p = &mut this.panes[ix];
                    let Some(entry_ix) = p.current().filter(|&i| this.lib.path(i) == Some(path.as_path())) else {
                        return;
                    };
                    match res {
                        Ok((pages, wide, unread)) => {
                            let (pages, wide) = (Arc::new(pages), Arc::new(wide));
                            p.book_orig = Some((pages.clone(), wide.clone()));
                            p.book = Some((entry_ix, pages.clone()));
                            p.wide = wide;
                            p.page_orig = Arc::default();
                            this.split_book(ix);
                            // Same item: keep the generation, show it now.
                            this.open_book(ix, entry_ix);
                            this.show_book(ix, generation, cx);
                            if let Some(from) = unread {
                                // As the book has them (not cut in halves).
                                let known = this.panes[ix]
                                    .book_orig
                                    .as_ref()
                                    .map_or(Vec::new(), |(_, w)| w[..from.min(w.len())].to_vec());
                                this.read_wide_pages(path.clone(), pages, known, cx);
                            }
                        }
                        Err(_) => p.error = Some(cannot_open(&path)),
                    }
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
            return;
        }
        if self.show_book(ix, generation, cx) {
            return;
        }
        // A pane behind the library (its file went in a rescan) gets its
        // next video paused, as going to the library paused the one before;
        // going back to the player resumes it.
        let hidden = self.screen != Screen::Split && self.pip.is_none();
        let pane = &mut self.panes[ix];
        match entry.kind {
            Kind::Book => pane.error = Some(cannot_open(&entry.path)),
            Kind::Image => {
                let long = view_long(pane);
                let early = self.early.take().filter(|e| e.path == entry.path);
                if let Some(r) = pane.take_ready(entry_ix, long) {
                    self.show_ready(ix, r, cx);
                    self.prefetch(ix, cx);
                } else {
                    let path = entry.path.clone();
                    cx.spawn(async move |this, cx| {
                        let res = match early {
                            Some(e) => {
                                e.rx.recv()
                                    .await
                                    .unwrap_or_else(|e| Err(e.into()))
                                    .map(|r| Ready { entry: entry_ix, ..r })
                            }
                            None => {
                                cx.background_executor()
                                    .spawn(async move { decode_ready(&entry, entry_ix, long) })
                                    .await
                            }
                        };
                        let _ = this.update(cx, |this, cx| {
                            // The pane may have moved (1 pane kept from a split): found by generation.
                            let Some(ix) = this.pane_of(generation) else { return };
                            let p = &this.panes[ix];
                            let Some(entry) = p.current().filter(|&i| this.lib.path(i) == Some(path.as_path())) else {
                                return;
                            };
                            match res {
                                Ok(mut r) => {
                                    r.entry = entry;
                                    // The early picture can be smaller than a
                                    // large screen needs: shown now, sharpened.
                                    let short = r.long < long;
                                    this.show_ready(ix, r, cx);
                                    if short {
                                        this.panes[ix].decoded_long = long;
                                        this.sharpen(ix, long, cx);
                                    }
                                }
                                Err(_) => {
                                    if this.load_failed(ix, &path, cx) {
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
            Kind::Video => {
                let looping = pane.repeat_one;
                let back = pane.back_at.as_ref().map(|b| b.at);
                let start = back.or_else(|| self.lib.resume_at(entry_ix)).unwrap_or(0.0);
                match Video::start(&entry.path, muted, looping, pane.volume, pane.speed, start) {
                    Ok((video, rx)) => {
                        video.set_target(pane.px_size.0, pane.px_size.1);
                        // Not the size of the picture before: the video's
                        // own comes on the next tick, once mpv knows it.
                        pane.full = (0, 0);
                        video.set_paused(pane.paused || hidden);
                        if let Some(back) = &pane.back_at {
                            pane.ab = back.ab;
                            video.set_ab(pane.ab);
                            if let Some([audio, sub]) = back.tracks {
                                video.set_track(crate::mpv::TrackKind::Audio, audio);
                                video.set_track(crate::mpv::TrackKind::Sub, sub);
                            }
                        }
                        // A VR video named as such opens looked around in.
                        pane.sphere = crate::sphere::detect(&entry.path, true);
                        if let Some(degrees) = crate::sphere::bare_number(&entry.path) {
                            pane.sphere_named = pane.sphere.take().map(|mode| (mode, degrees));
                        }
                        if let Some(mode) = pane.sphere {
                            let (w, h) = sphere_size(pane.px_size);
                            video.set_sphere(Some(&crate::sphere::video_filter(mode, pane.sphere_view, w, h)));
                        }
                        pane.video = Some(video);
                        pane.video_of = Some(entry.clone());
                        pane.tracks.clear();
                        pane.chapters.clear();
                        clear_image(pane.preview.take().map(|v| v.1), cx);
                        pane.time = (0.0, 0.0);
                        cx.spawn(async move |this, cx| {
                            while let Ok(msg) = rx.recv().await {
                                let keep =
                                    this.update(cx, |this, cx| this.on_video(ix, generation, msg, cx)).unwrap_or(false);
                                if !keep {
                                    break;
                                }
                            }
                        })
                        .detach();
                    }
                    Err(_) => {
                        let path = entry.path.clone();
                        if self.load_failed(ix, &path, cx) {
                            return;
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    /// Pane `ix` could not show `path`. Gone from disk (moved or deleted
    /// since the last scan): it leaves the pane's list, with the rest of its
    /// folder if that went too, and the next file shows at once instead of
    /// after a rescan; with nothing left in any pane the library opens. Still
    /// there: the pane says it cannot show it. Returns whether the pane moved
    /// on (or the library opened).
    pub(crate) fn load_failed(&mut self, ix: usize, path: &Path, cx: &mut Context<Self>) -> bool {
        // Gone only when the system says so: a folder that cannot be
        // searched any more keeps its files, said to be unreadable.
        if !matches!(std::fs::metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            self.panes[ix].error = Some(cannot_open(path));
            return false;
        }
        let folder_gone = path.parent().is_some_and(|d| !d.exists());
        let lib = &self.lib;
        let pane = &mut self.panes[ix];
        let keep = |k: usize| lib.path(k).is_some_and(|p| p != path && !(folder_gone && p.parent() == path.parent()));
        let before = pane.pos;
        let kept_before = pane.items[..before.min(pane.items.len())].iter().filter(|&&k| keep(k)).count();
        pane.items.retain(|&k| keep(k));
        if let Some(list) = pane.unshuffled.as_mut() {
            list.retain(|&k| keep(k));
        }
        // The library catches up in the background.
        self.rescan(cx);
        if self.panes[ix].items.is_empty() {
            self.panes[ix].error = Some(cannot_open(path));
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

    /// Shows pane `ix`'s book view, if it is in one: from the views decoded
    /// ahead, or decoded now. Returns whether it was a book view.
    pub(crate) fn show_book(&mut self, ix: usize, generation: u64, cx: &mut Context<Self>) -> bool {
        if self.strip_at(ix).is_some() {
            self.panes[ix].shown = None;
            // Stepping back into a book lands on its last page: keep the
            // column within its end.
            self.scroll_strip(ix, 0.0, cx);
            return true;
        }
        self.clear_strip(ix, cx);
        let Some((pages, rtl)) = self.book_view(ix) else { return false };
        let long = page_long(&self.panes[ix], pages.len());
        self.panes[ix].shown = None;
        let crop = self.crop_margins;
        let key = book_key(&pages, rtl, long, crop);
        if let Some(r) = self.panes[ix].take_book_ready(&key) {
            self.show_ready(ix, r, cx);
            self.panes[ix].shown = None;
            self.prefetch_spread(ix, cx);
            return true;
        }
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { decode_pages(&pages, rtl, long, crop) }).await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else { return };
                match res {
                    Ok(r) => {
                        this.show_ready(ix, r, cx);
                        this.panes[ix].shown = None;
                    }
                    Err(_) => {
                        let name = this.panes[ix]
                            .current()
                            .and_then(|i| this.lib.path(i))
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned());
                        this.panes[ix].error = Some(PaneError { reason: "pane.reason_format", name });
                    }
                }
                this.prefetch_spread(ix, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    /// Puts a decoded picture on screen in pane `ix`.
    pub(crate) fn show_ready(&mut self, ix: usize, r: Ready, cx: &mut Context<Self>) {
        #[cfg(feature = "devtools")]
        crate::optrace::decoded(self, ix, &r);
        let pane = &mut self.panes[ix];
        // A picture new on screen that says it is a 360° one (a sharper
        // decode of the same picture keeps the mode the user chose). Only
        // 2:1 pictures are read for it.
        let detect = pane.shown != Some(r.entry)
            && pane.sphere.is_none()
            && pane.book.is_none()
            && pane.layout.is_none()
            && r.full.0 == r.full.1 * 2;
        pane.shown = Some(r.entry);
        pane.decoded_long = r.long;
        pane.full = r.full;
        pane.partial = r.partial;
        pane.glass_src = Some(r.strip);
        pane.shown_at = Instant::now();
        pane.shown_gen = pane.generation;
        let old = pane.frame.replace(r.image);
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
        // A locked, zoomed-in view: decode the new picture as sharp as the
        // zoom needs, and cut its full-size part past 8K.
        let pane = &self.panes[ix];
        let mut sharpening = false;
        if pane.zoom > 1.0 {
            let need = ((view_long(pane) as f32) * pane.zoom).min(crate::pane::WHOLE_MAX as f32) as u32;
            if self.panes[ix].request_sharper(need) {
                self.sharpen(ix, need, cx);
                sharpening = true;
            }
            self.update_detail(ix, cx);
        }
        // An animation shows its first frame at once; every frame follows.
        if r.partial && !sharpening {
            let long = self.panes[ix].decoded_long;
            self.sharpen(ix, long, cx);
        }
        if detect && let Some(mode) = self.lib.entries.get(r.entry).and_then(|e| crate::sphere::detect(&e.path, false))
        {
            self.panes[ix].sphere = Some(mode);
            self.apply_sphere(ix, cx);
        } else if self.panes[ix].sphere.is_some() {
            self.update_sphere(ix, cx);
        }
        if !self.panes[ix].has_motion && self.panes[ix].sphere.is_none() {
            self.start_motion(ix, cx);
        }
        cx.notify();
    }

    /// The fit menu: how pane `ix`'s picture fills it. The zoom starts over
    /// from the new fit.
    pub(crate) fn set_fit(&mut self, ix: usize, fit: crate::pane::Fit, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        p.fit = fit;
        p.reset_view();
        self.pane_menu.take_if(|(_, menu)| *menu == PaneMenu::Fit);
        // Actual size and fill can show more of a big picture than was
        // decoded: decode again and cut the full-size part as zooming does.
        let p = &self.panes[ix];
        if p.video.is_none() && p.full.0 > 0 && p.rect.2 > 0.0 {
            let base = p.base(p.full.0 as f32, p.full.1 as f32);
            let need = (base.2.max(base.3) * p.px_size.0 as f32 / p.rect.2).min(crate::pane::WHOLE_MAX as f32) as u32;
            if self.panes[ix].request_sharper(need) {
                self.sharpen(ix, need, cx);
            }
        }
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// Z in the player: keep zoom and pan for the next picture, or not.
    pub(crate) fn toggle_lock_view(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.panes.get_mut(ix) {
            p.lock_view = !p.lock_view;
        }
        cx.notify();
    }

    /// Lets go of pictures that finished fading out.
    pub(crate) fn end_fades(&mut self, cx: &mut Context<Self>) {
        for p in &mut self.panes {
            if p.fade_from.as_ref().is_some_and(|(_, at)| at.elapsed() >= FADE)
                && let Some((o, _)) = p.fade_from.take()
                && !p.retains_image(&o)
            {
                drop_images(vec![o], cx);
            }
        }
    }

    /// Decodes the picture pane `ix` shows next, so stepping forward (by
    /// key, button or slideshow) shows it at once.
    pub(crate) fn prefetch(&mut self, ix: usize, cx: &mut Context<Self>) {
        #[cfg(feature = "devtools")]
        if crate::optrace::no_prefetch() {
            return;
        }
        let pane = &mut self.panes[ix];
        let Some(next) = pane.peek_next(&mut self.rng).and_then(|p| pane.items.get(p).copied()) else { return };
        let long = view_long(pane);
        let entry = &self.lib.entries[next];
        if Some(next) == pane.current() || pane.is_ready(next) || entry.kind != Kind::Image {
            return;
        }
        let generation = pane.generation;
        let current = pane.current().and_then(|i| self.lib.path(i)).map(std::path::Path::to_path_buf);
        let entry = entry.clone();
        let path = entry.path.clone();
        #[cfg(test)]
        let gate = self.test_gates.remove("prefetch");
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { decode_ready(&entry, next, long) }).await;
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            let _ = this.update(cx, |this, cx| {
                #[cfg(test)]
                {
                    this.test_prefetch_completed += 1;
                }
                // The pane may have moved (1 pane kept from a split): found by generation.
                if let (Ok(mut r), Some(ix)) = (res, this.pane_of(generation))
                    && this.panes[ix].current().and_then(|i| this.lib.path(i)) == current.as_deref()
                    && let Some(next) = this.lib.find(&path).filter(|i| this.panes[ix].items.contains(i))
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

    /// Ctrl+R (and Ctrl+Shift+R back): the picture in pane `ix` turned a
    /// quarter, kept in the library database, the file left as it is. Its
    /// thumbnail is made again turned.
    pub(crate) fn turn_picture(&mut self, ix: usize, quarters: u8, cx: &mut Context<Self>) {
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
        let q = crate::turn::turn(&entry.path, quarters);
        self.save(crate::app::Mark::Turn(entry.path.clone(), q));
        crate::thumb::forget(&entry);
        // A quarter turn swaps its sides in the justified grid.
        self.rows_dirty = true;
        let gone = self.thumbs.remap(|k| (k != i).then_some(k));
        drop_images(gone, cx);
        // What every pane decoded ahead (another may hold it), and every
        // pane showing it.
        for j in 0..self.panes.len() {
            let old = self.panes[j].clear_ready();
            drop_images(old, cx);
            // Shown again as it was opened, in private mode or not.
            if self.panes[j].current() == Some(i) {
                self.reload_current(j, cx);
            }
        }
        cx.notify();
    }

    /// The pages of pane `ix`'s book as shown: each wide page cut in two
    /// when "Split wide pages" is on (not in vertical scroll, where a wide
    /// page takes the column's width), in reading order; otherwise the
    /// book's own. The view stays on the same page of the book.
    pub(crate) fn split_book(&mut self, ix: usize) {
        let Some(p) = self.panes.get(ix) else { return };
        let (Some((b, _)), Some((pages, wide))) = (&p.book, &p.book_orig) else { return };
        let (b, pages, wide) = (*b, pages.clone(), wide.clone());
        let at = p.orig_page(p.page.min(p.book.as_ref().map_or(0, |(_, v)| v.len().saturating_sub(1))));
        let keep_end = p.page == usize::MAX;
        let layout = p.layout.or_else(|| self.lib.layouts.get(&self.lib.entries[b].path).copied()).unwrap_or_default();
        let p = &mut self.panes[ix];
        if self.split_wide && !layout.vertical && wide.iter().any(|&w| w) {
            let (shown, still_wide, orig) = crate::book::split_wide(&pages, &wide, layout.rtl);
            p.book = Some((b, Arc::new(shown)));
            p.wide = Arc::new(still_wide);
            p.page_orig = Arc::new(orig);
        } else {
            p.book = Some((b, pages));
            p.wide = wide;
            p.page_orig = Arc::default();
        }
        if !keep_end {
            p.page = p.shown_page(at);
        }
    }

    /// Reads, in the background, which pages of the book open in pane `ix`
    /// are wide, all of them: the first read stopped after 1.5 s (a large
    /// RAR or 7z) and took the rest as not wide, so a two-page scan late in
    /// the book was paired with the next page. Once read, the pairs and
    /// halves are made again, the page on screen staying where it is.
    fn read_wide_pages(&mut self, path: PathBuf, pages: Arc<Vec<String>>, known: Vec<bool>, cx: &mut Context<Self>) {
        // Read while the book is open: once no pane holds its page list,
        // the rest is not wanted (a large archive read through to the end
        // for a book left long ago slowed the one being read).
        let open = Arc::downgrade(&pages);
        let list = pages.to_vec();
        drop(pages);
        cx.spawn(async move |this, cx| {
            let work = (path.clone(), open.clone());
            let wide = cx
                .background_executor()
                .spawn(
                    async move { crate::book::wide_pages_rest(&work.0, &list, &known, &|| work.1.strong_count() > 0) },
                )
                .await;
            let (Some(wide), Some(pages)) = (wide, open.upgrade()) else { return };
            let _ = this.update(cx, |this, cx| {
                // The pane with that book's list: another book, or the same
                // one read again, has its own.
                let Some(ix) =
                    this.panes.iter().position(|p| p.book_orig.as_ref().is_some_and(|(v, _)| Arc::ptr_eq(v, &pages)))
                else {
                    return;
                };
                let Some((_, old)) = this.panes[ix].book_orig.as_ref() else { return };
                if **old == wide {
                    return;
                }
                let before = this.shown_original_pages(ix);
                this.panes[ix].book_orig = Some((pages, Arc::new(wide)));
                this.split_book(ix);
                // Drawn again only when what is on screen changed: a wide
                // page found further on leaves the view, its scroll and zoom
                // as they are. Kept out of the record if it was opened in
                // private mode, as reading on would keep it.
                let showing =
                    this.panes[ix].book.as_ref().is_some_and(|(b, _)| this.lib.path(*b) == Some(path.as_path()));
                if showing && this.shown_original_pages(ix) != before {
                    this.reload_current(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The book's own page numbers (see Pane::page_orig) on screen in pane
    /// `ix`, halves of a wide page each counted with their side.
    fn shown_original_pages(&self, ix: usize) -> Vec<(usize, Option<bool>)> {
        let p = &self.panes[ix];
        let Some((_, pages)) = &p.book else { return Vec::new() };
        let shown = match p.layout {
            Some(l) => l.shown_pages(p.page.min(pages.len().saturating_sub(1)), pages.len(), &self.alone(ix)),
            None => vec![p.page],
        };
        shown
            .into_iter()
            .map(|k| (p.orig_page(k), pages.get(k).and_then(|n| crate::book::half_of(n)).map(|(right, _)| right)))
            .collect()
    }

    /// "Split wide pages" in the book menu: wide pages shown as their two
    /// halves, or whole again, in every pane.
    pub(crate) fn toggle_split_wide(&mut self, cx: &mut Context<Self>) {
        self.split_wide = !self.split_wide;
        for ix in 0..self.panes.len() {
            // Only a book on screen read a page at a time: vertical scroll
            // shows wide pages whole either way, and a pane that moved on to
            // a video or a picture keeps the last book's pages but shows
            // something else.
            let p = &self.panes[ix];
            let paged = p.layout.is_some_and(|l| !l.vertical) && p.video.is_none() && p.book.is_some();
            if paged && p.book_orig.is_some() {
                self.split_book(ix);
                self.reload_current(ix, cx);
            }
        }
        cx.notify();
    }

    /// "Crop margins" in the book menu: book pages are shown without the
    /// plain border around them, or with it again, in every pane.
    pub(crate) fn toggle_crop(&mut self, cx: &mut Context<Self>) {
        self.crop_margins = !self.crop_margins;
        // Only pages turned one view at a time: a column in vertical scroll
        // keeps its place, a video plays on.
        for ix in 0..self.panes.len() {
            let paged = self.panes[ix].layout.is_some_and(|l| !l.vertical) && self.panes[ix].video.is_none();
            // The same pages again, in private mode or not as they were
            // opened.
            if paged && self.book_view(ix).is_some() {
                self.reload_current(ix, cx);
            }
        }
        cx.notify();
    }

    /// "Sync settings" in the layout menu, or E: what is set for one pane
    /// goes to all of them, and a step by hand moves them all (see
    /// `step_by_hand`). Turned on, they take the chosen pane's settings.
    pub(crate) fn toggle_sync_settings(&mut self, cx: &mut Context<Self>) {
        self.sync_settings = !self.sync_settings;
        self.settings_shared = None;
        let on = self.sync_settings;
        if self.panes.get(self.focused).is_some_and(|p| p.source.is_some()) {
            let text = i18n::t(if on { "note.syncsettings" } else { "note.syncsettings-off" });
            self.note_key(self.focused, text.to_string(), cx);
        }
        if on {
            self.share_settings(cx);
        }
        cx.notify();
    }

    /// Whether a pane was set apart from the others since the settings were
    /// last shared. Empty panes alone have nothing to share.
    pub(crate) fn settings_differ(&self) -> bool {
        self.sync_settings
            && self.panes.len() > 1
            && self.panes.iter().any(|p| p.source.is_some())
            && self.panes.iter().any(|p| Some(p.shared_settings()) != self.settings_shared)
    }

    /// With the settings in sync, gives those of the pane just set to the
    /// others. The chosen pane is asked first, as it is the one set by hand.
    /// An empty pane only takes them: chosen for the next picture, it gave
    /// its defaults to the others.
    pub(crate) fn share_settings(&mut self, cx: &mut Context<Self>) {
        if !self.settings_differ() {
            return;
        }
        let set = |p: &crate::pane::Pane| p.source.is_some() && Some(p.shared_settings()) != self.settings_shared;
        let focused = self.focused;
        let from = if set(&self.panes[focused]) { Some(focused) } else { self.panes.iter().position(set) };
        let Some(settings) = from.map(|ix| self.panes[ix].shared_settings()).or(self.settings_shared) else { return };
        self.settings_shared = Some(settings);
        for ix in (0..self.panes.len()).filter(|&ix| Some(ix) != from) {
            let p = &mut self.panes[ix];
            let before = p.shared_settings();
            if before == settings {
                continue;
            }
            p.take_settings(settings);
            let filled = p.current().is_some();
            // Pages side by side come in the new order (see
            // `cycle_play_order`).
            if filled && before.shuffle != settings.shuffle && p.layout.is_some() && p.book.is_none() {
                self.reload_current(ix, cx);
            }
            if before.fit != settings.fit {
                self.set_fit(ix, settings.fit, cx);
            }
        }
        cx.notify();
    }

    /// Y: zooming or panning one pane does the same in the others.
    pub(crate) fn toggle_sync_view(&mut self, cx: &mut Context<Self>) {
        self.sync_view = !self.sync_view;
        if self.sync_view {
            // The focused pane's view, unless it is fitted and another pane
            // was zoomed: that one is what to compare.
            let zoomed = |p: &crate::pane::Pane| p.video.is_none() && p.frame.is_some() && p.zoom != 1.0;
            let from = if self.panes.get(self.focused).is_some_and(zoomed) {
                self.focused
            } else {
                (0..self.panes.len()).find(|&j| zoomed(&self.panes[j])).unwrap_or(self.focused)
            };
            self.mirror_view(from, cx);
        }
        cx.notify();
    }

    /// With the views in sync, gives every other pane showing a picture
    /// the zoom and pan of pane `ix`, decoding each as sharp as it needs.
    /// The zoom and pan pane `ix` should take with the others when they are
    /// in sync: those of another pane showing a picture.
    fn synced_view(&self, ix: usize) -> Option<(f32, (f32, f32))> {
        if !self.sync_view || self.split() < 2 || self.panes.get(ix).is_some_and(|p| p.video.is_some()) {
            return None;
        }
        (0..self.panes.len())
            .filter(|&j| j != ix)
            .map(|j| &self.panes[j])
            .find(|p| p.video.is_none() && p.frame.is_some())
            .map(|p| (p.zoom, p.pan))
    }

    pub(crate) fn mirror_view(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !self.sync_view || self.split() < 2 {
            return;
        }
        let Some(src) = self.panes.get(ix).filter(|p| p.video.is_none() && p.frame.is_some()) else { return };
        let (zoom, pan) = (src.zoom, src.pan);
        for j in 0..self.panes.len() {
            let p = &mut self.panes[j];
            if j == ix || p.video.is_some() || p.frame.is_none() || (p.zoom, p.pan) == (zoom, pan) {
                continue;
            }
            p.zoom = zoom;
            p.pan = pan;
            // The same pan, as far as this picture reaches.
            p.keep_in_view();
            let need = ((view_long(p) as f32) * zoom).min(crate::pane::WHOLE_MAX as f32) as u32;
            if zoom > 1.0 && p.request_sharper(need) {
                self.sharpen(j, need, cx);
            }
            self.update_detail(j, cx);
        }
    }

    /// The picture on screen in pane `ix` at full size, once decoded; the
    /// first call starts decoding it, and the cut-out (zoomed in) or the
    /// sphere's view (V) that wanted it follows when it is done.
    fn full_picture(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<Arc<crate::pixels::Bgra>> {
        let pane = self.panes.get_mut(ix)?;
        let entry = pane.shown?;
        let generation = pane.generation;
        match &pane.full_res {
            Some((e, b)) if *e == entry => Some(b.clone()),
            _ => {
                // A spread of book pages is shown as one picture with no
                // entry of its own (usize::MAX) for a moment while it is put
                // up; there is no one file to decode at full size.
                let e = self.lib.entries.get(entry)?.clone();
                if pane.full_res_loading != Some(entry) {
                    pane.full_res_loading = Some(entry);
                    let long = crate::pane::full_res_long(pane.full);
                    #[cfg(test)]
                    let gate = self.test_gates.remove("full_res");
                    cx.spawn(async move |this, cx| {
                        let res = cx
                            .background_executor()
                            .spawn(async move { thumb::decode_image(&e, long).map(|d| d.image) })
                            .await;
                        #[cfg(test)]
                        if let Some(gate) = gate {
                            let _ = gate.recv().await;
                        }
                        let _ = this.update(cx, |this, cx| {
                            #[cfg(test)]
                            {
                                *this.test_decode_completed.entry("full_res").or_default() += 1;
                            }
                            // The pane may have moved (1 pane kept from a split): found by generation.
                            let Some(ix) = this.pane_of(generation) else { return };
                            let p = &mut this.panes[ix];
                            if p.full_res_loading == Some(entry) {
                                p.full_res_loading = None;
                                if let Ok(b) = res
                                    && p.shown == Some(entry)
                                {
                                    p.full_res = Some((entry, Arc::new(b)));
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

    /// Past what the whole view was decoded at, draws the visible part cut
    /// from the full-size picture at screen resolution: a 100-megapixel
    /// photo zoomed in shows its own pixels, not a blown-up 8K copy. The
    /// full-size picture is decoded once; cuts follow the view, one at a
    /// time, the newest view next.
    pub(crate) fn update_detail(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(ix) else { return };
        if !pane.wants_detail() {
            clear_image(pane.detail.take().map(|v| v.0), cx);
            return;
        }
        let Some(entry) = pane.shown else { return };
        let generation = pane.generation;
        let Some(full) = self.full_picture(ix, cx) else { return };
        let pane = &mut self.panes[ix];
        if pane.detail_busy {
            pane.detail_again = true;
            return;
        }
        let (_, _, w, h) = pane.rect;
        let px_scale = pane.px_size.0 as f32 / w.max(1.0);
        let nearest = pane.enlarged();
        let Some((n, size)) = crate::pane::visible_part(pane.full, pane.placement(), w, h, px_scale, nearest) else {
            return;
        };
        pane.detail_busy = true;
        pane.detail_again = false;
        #[cfg(test)]
        let gate = self.test_gates.remove("detail");
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { crate::resize::cut(&full, n, size, nearest) }).await;
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            let _ = this.update(cx, |this, cx| {
                #[cfg(test)]
                {
                    *this.test_decode_completed.entry("detail").or_default() += 1;
                }
                let image = res.ok().and_then(to_render_image);
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else {
                    clear_image(image, cx);
                    return;
                };
                let p = &mut this.panes[ix];
                p.detail_busy = false;
                if p.shown != Some(entry) {
                    clear_image(image, cx);
                    return;
                }
                if let Some(image) = image {
                    let old = p.detail.replace((image, n));
                    clear_image(old.map(|v| v.0), cx);
                }
                if p.detail_again {
                    this.update_detail(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// V: looks around in pane `ix`'s picture or video as a 360° or 180°
    /// one, stepping through the kinds files come in and back to flat.
    pub(crate) fn cycle_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        // Pages of a book are never spheres.
        if (p.shown.is_none() && p.video.is_none()) || p.book.is_some() || p.layout.is_some() {
            return;
        }
        p.sphere_named = None;
        p.sphere = crate::sphere::Mode::next(p.sphere);
        p.sphere_view = crate::sphere::View::default();
        let text = crate::i18n::t(p.sphere.map_or("sphere.flat", |m| m.label_key())).to_string();
        self.note_key(ix, text, cx);
        self.apply_sphere(ix, cx);
    }

    /// Shows pane `ix` as its sphere mode says, after the mode changed, a
    /// video started or the pane changed size.
    pub(crate) fn apply_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        if let Some(v) = &p.video {
            let (w, h) = sphere_size(p.px_size);
            let filter = p.sphere.map(|m| crate::sphere::video_filter(m, p.sphere_view, w, h));
            v.set_sphere(filter.as_deref());
            return;
        }
        // The camera turns instead of the picture zooming and moving.
        p.reset_view();
        if p.sphere.is_none() {
            clear_image(p.sphere_image.take(), cx);
            // A view asked for while one was being made is not wanted any
            // more; left set, it kept the pane busy for good.
            p.sphere_again = false;
            cx.notify();
            return;
        }
        self.update_sphere(ix, cx);
    }

    /// A drag of (dx, dy) logical pixels over pane `ix` turns its camera.
    pub(crate) fn turn_sphere(&mut self, ix: usize, dx: f32, dy: f32, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        // Every move of a drag, for the E2E shot that on Windows comes out
        // turned sideways after a straight up drag.
        log::info!(
            "pane {ix}: turn by ({dx:.1}, {dy:.1}) from yaw {:.1} pitch {:.1}",
            p.sphere_view.yaw,
            p.sphere_view.pitch
        );
        p.sphere_view.drag(dx, dy, p.rect.2);
        if let Some(mode) = p.sphere {
            p.sphere_view.keep_in(mode.cover, p.rect.2, p.rect.3);
        }
        self.sphere_view_changed(ix, cx);
    }

    /// Ctrl + wheel over pane `ix` narrows (factor < 1) or widens its
    /// camera's view; "0" sets it back to where it started.
    pub(crate) fn zoom_sphere(&mut self, ix: usize, factor: Option<f32>, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        match factor {
            Some(f) => p.sphere_view.zoom(f),
            None => p.sphere_view = crate::sphere::View::default(),
        }
        // Wider, a 180° view has less room to turn.
        if let Some(mode) = p.sphere {
            p.sphere_view.keep_in(mode.cover, p.rect.2, p.rect.3);
        }
        self.sphere_view_changed(ix, cx);
    }

    fn sphere_view_changed(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let Some(mode) = p.sphere else { return };
        if let Some(v) = &p.video {
            let (w, h) = sphere_size(p.px_size);
            // The whole filter is set again: v360 takes its angles as
            // commands one at a time, each turning from where the last left
            // the camera, so absolute angles sent as commands do not add up.
            v.set_sphere(Some(&crate::sphere::video_filter(mode, p.sphere_view, w, h)));
            return;
        }
        self.update_sphere(ix, cx);
        cx.notify();
    }

    /// Makes what the camera sees of pane `ix`'s picture, from the picture
    /// at full size, one view at a time, the newest next.
    pub(crate) fn update_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get(ix) else { return };
        let (Some(mode), None, Some(entry)) = (pane.sphere, pane.video.as_ref(), pane.shown) else { return };
        let generation = pane.generation;
        let Some(full) = self.full_picture(ix, cx) else { return };
        let pane = &mut self.panes[ix];
        if pane.sphere_busy {
            pane.sphere_again = true;
            return;
        }
        let (view, size) = (pane.sphere_view, sphere_size(pane.px_size));
        pane.sphere_busy = true;
        pane.sphere_again = false;
        cx.spawn(async move |this, cx| {
            let image = cx
                .background_executor()
                .spawn(async move { to_render_image(crate::sphere::project(&full, mode, view, size)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else {
                    clear_image(image, cx);
                    return;
                };
                let p = &mut this.panes[ix];
                p.sphere_busy = false;
                if p.shown != Some(entry) || p.sphere != Some(mode) {
                    clear_image(image, cx);
                    p.sphere_again = false;
                    // Turned flat, or another kind, while this one was made.
                    if p.sphere.is_some() {
                        this.update_sphere(ix, cx);
                    }
                    return;
                }
                if let Some(image) = image {
                    let old = p.sphere_image.replace(image);
                    clear_image(old, cx);
                }
                if p.sphere_again {
                    this.update_sphere(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "0" in the player: fit, or actual size.
    pub(crate) fn toggle_actual_size(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.panes[ix].sphere.is_some() {
            self.zoom_sphere(ix, None, cx);
            return;
        }
        if let Some(need) = self.panes[ix].toggle_actual_size() {
            self.sharpen(ix, need, cx);
        }
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// Decodes pane `ix`'s picture again with a long side of `need`, after
    /// zooming in past what was decoded.
    /// Pane `ix` grew (fewer panes, a larger window): what it shows was
    /// decoded for its size before, so it is decoded again for this one
    /// when that is much larger, and a column's pages are filled in again.
    /// It used to stay at the smaller size, blurred, until the next picture.
    pub(crate) fn sharpen_for_size(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.strip_at(ix).is_some() {
            self.fill_strip(ix, cx);
            return;
        }
        let pages = self.book_view(ix).map(|(pages, _)| pages.len());
        let p = &self.panes[ix];
        if p.video.is_some() || p.frame.is_none() || p.error.is_some() {
            return;
        }
        let need = match pages {
            Some(n) => page_long(p, n),
            None => ((view_long(p) as f32) * p.zoom.max(1.0)).min(crate::pane::WHOLE_MAX as f32) as u32,
        };
        if self.panes[ix].request_sharper(need) {
            self.sharpen(ix, need, cx);
        }
    }

    pub(crate) fn sharpen(&mut self, ix: usize, need: u32, cx: &mut Context<Self>) {
        let p = &self.panes[ix];
        let Some(i) = p.current() else { return };
        let generation = p.generation;
        #[cfg(feature = "devtools")]
        crate::optrace::sharpen_started(&mut self.panes[ix]);
        let entry = self.lib.entries[i].clone();
        // In book view the pages on screen are decoded again, side by side.
        let pages = self.book_view(ix);
        let crop = self.crop_margins;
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
                if let Ok(image) = res
                    && pane.sharper_arrived(need)
                {
                    swap_image(&mut pane.frame, image, cx);
                    pane.partial = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Expands the latest blurred strip to device resolution before upload.
    pub(crate) fn refresh_glass(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(ix) else { return };
        let Some(src) = &pane.glass_src else { return };
        // The whole bottom strip, stretched under the whole bar: stable while
        // zooming or panning, and frosted edge to edge.
        let scale = pane.px_size.0 as f32 / pane.rect.2.max(1.0);
        let height = crate::ui_controls::PILL_H.max(crate::ui_filmstrip::STRIP_GLASS_H);
        let size = glass::target_size((pane.px_size.0 as f32, height * scale), (4096, 256));
        if let Some(image) = to_render_image(glass::backdrop(src, size)) {
            swap_image(&mut pane.glass, image, cx);
            cx.notify();
        }
    }

    /// The panes a step by hand in pane `ix` moves: that one, or every pane
    /// while the settings are in sync.
    fn stepped_with(&self, ix: usize) -> std::ops::Range<usize> {
        match self.sync_settings && ix < self.panes.len() {
            true => 0..self.panes.len(),
            false => ix..ix + 1,
        }
    }

    /// A step the user takes in pane `ix`, with a key, the wheel or a
    /// button. In sync, every pane goes on (or back) by one of its own
    /// steps, whichever way its book reads. The slideshow and a video
    /// played to its end call `advance`, as each pane keeps its own time.
    pub(crate) fn step_by_hand(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        for i in self.stepped_with(ix) {
            self.advance(i, delta, cx);
        }
    }

    /// Home and End in pane `ix`, or in every pane while in sync.
    pub(crate) fn end_by_hand(&mut self, ix: usize, end: bool, cx: &mut Context<Self>) {
        for i in self.stepped_with(ix) {
            self.go_to_end(i, end, cx);
        }
    }

    /// Steps pane `ix` `delta` items (pages, a screen in vertical scroll).
    /// A step by hand that lands on another item says where it landed, and
    /// whether it went round from the last to the first (or back).
    pub(crate) fn advance(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        // A pane just removed (see `set_focus`).
        if ix >= self.panes.len() {
            return;
        }
        let by_hand = !self.panes[ix].auto_step_next;
        let (before, before_page, before_scroll) = (self.panes[ix].pos, self.panes[ix].page, self.panes[ix].scroll);
        self.step_pane(ix, delta, cx);
        // In order: the slideshow, or a video played to its end, stops
        // after the last item instead of going round to the first.
        // A step from book to book says itself whether it went round:
        // volumes go in name order, not the list's.
        let volume_round = self.panes[ix].went_round.take();
        let p = &self.panes[ix];
        // A step forward that ends where it began went round too: the only
        // item of its list (a folder with one video) comes back to itself.
        let wrapped = volume_round
            .map(|r| r && delta > 0)
            .unwrap_or(delta > 0 && (p.pos < before || (p.pos == before && p.page <= before_page)));
        if !by_hand && wrapped && p.stop_at_end && !p.shuffle && !p.repeat_one {
            let p = &mut self.panes[ix];
            (p.pos, p.page, p.scroll) = (before, before_page, before_scroll);
            p.paused = true;
            self.load_current(ix, cx);
            // Loaded again at its end, paused, a video draws no new frame:
            // its last one, still on screen, is this item's.
            let p = &mut self.panes[ix];
            if p.frame.is_some() && p.video.is_some() {
                p.shown_gen = p.generation;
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
            let wrap = round.then_some(delta > 0);
            self.note_position(ix, wrap, cx);
        }
    }

    /// Shows over pane `ix` where it is now, for a moment (see
    /// `position_note`).
    pub(crate) fn note_position(&mut self, ix: usize, wrapped_to_first: Option<bool>, cx: &mut Context<Self>) {
        let at = Instant::now();
        let item = self.panes[ix].current();
        self.panes[ix].note = Some((at, wrapped_to_first, item));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POSITION_NOTE).await;
            let _ = this.update(cx, |this, cx| {
                // Found by its note: the pane may have moved (see `set_split`).
                if let Some(p) = this.panes.iter_mut().find(|p| p.note.is_some_and(|(shown, _, _)| shown == at)) {
                    p.note = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The A-B button of video pane `ix`: a loop over the whole video, its
    /// ends A and B marks on the seek bar to drag in; pressed again, no
    /// loop. Each press says what it did where the position note goes.
    pub(crate) fn toggle_ab(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let Some(video) = &p.video else { return };
        // The longer of the two lengths, as drag_ab takes it: with mpv's
        // alone, a little under the one seeks clamp to, a seek to the end
        // went past B and ended the loop.
        let dur = p.time.1.max(video.status().1);
        if dur <= 0.0 {
            return;
        }
        p.ab = if p.ab.is_some() { None } else { Some((0.0, dur)) };
        video.set_ab(p.ab);
        let text = if p.ab.is_some() { i18n::t("note.ab_start") } else { i18n::t("note.ab_off") };
        self.note_key(ix, text.to_string(), cx);
        cx.notify();
    }

    /// Mark B (or A, `b` false) of video pane `ix`'s A-B loop dragged to
    /// fraction `f` of the video; the seek bar's preview shows the frame
    /// there.
    pub(crate) fn drag_ab(&mut self, ix: usize, b: bool, f: f64, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let (Some((a0, b0)), Some(video)) = (p.ab, &p.video) else { return };
        let dur = p.time.1.max(video.status().1);
        let (a, b_) = crate::pane::drag_ab((a0, b0), b, f * dur, dur);
        p.ab = Some((a, b_));
        video.set_ab(p.ab);
        let shown = if b { b_ } else { a } / dur.max(f64::EPSILON);
        self.hover_seek(ix, Some(shown as f32), cx);
    }

    /// The drag of an A-B mark of pane `ix` ended: the loop's span is said,
    /// and a playhead left outside it goes back to A. mpv loops only when
    /// playback crosses B, so from past it the video played on to its end.
    pub(crate) fn ab_dropped(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.hover_seek(ix, None, cx);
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

    /// Shows over pane `ix`, where the position note goes and for as long,
    /// what a key just did: "1.5×", "Volume 60", a subtitle's name.
    pub(crate) fn note_key(&mut self, ix: usize, text: String, cx: &mut Context<Self>) {
        self.note_position(ix, None, cx);
        let p = &mut self.panes[ix];
        p.key_note = p.note.map(|(at, _, _)| (at, text));
    }

    /// The note over pane `ix` while it shows: what a key just did, or the
    /// counter and the file name, after "Back to the first" (or "To the
    /// last") when the step went round.
    pub(crate) fn position_note(&self, ix: usize) -> Option<String> {
        let p = &self.panes[ix];
        let (at, wrapped_to_first, landed) = p.note?;
        if let Some((key_at, text)) = &p.key_note
            && *key_at == at
        {
            return Some(text.clone());
        }
        let i = p.current()?;
        // Moved on since (the filmstrip, a slideshow): it did not go round.
        let wrapped_to_first = wrapped_to_first.filter(|_| landed == Some(i));
        let mut parts: Vec<String> = Vec::new();
        if let Some(first) = wrapped_to_first {
            parts.push(i18n::t(if first { "pane.wrapped_first" } else { "pane.wrapped_last" }).to_string());
        }
        parts.push(self.counter(ix));
        parts.extend(self.lib.path(i).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()));
        Some(parts.join("  ·  "))
    }

    fn step_pane(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        // The page a book is left at is noted before the step, which can
        // take the pane on to another item before the next tick would.
        self.note_book_pages(crate::app::now_secs());
        let p = &mut self.panes[ix];
        // Set by the slideshow just before; any other step is the user's.
        p.auto_step = std::mem::take(&mut p.auto_step_next);
        p.glide_stopped = false;
        if p.items.is_empty() {
            return;
        }
        // The only item, by hand: nowhere to go. Loaded again it lost its
        // zoom, and a video its tracks and A-B loop. One that failed to
        // open is tried again, and a slideshow plays its one video again.
        let stays = p.items.len() == 1 && p.book.is_none() && !p.auto_step && p.error.is_none();
        // Vertical scroll moves most of a pane down or up; past either end,
        // the next or previous item.
        if let Some((_, n)) = self.strip_at(ix) {
            let h = self.panes[ix].rect.3;
            let at = |p: &Pane| (p.page, p.pos, p.scroll);
            let before = at(&self.panes[ix]);
            // Moved, even if only up to the end: stay there; already at the
            // end: on to the next item.
            if !self.scroll_strip(ix, delta as f32 * h * 0.85, cx) || at(&self.panes[ix]) != before {
                return;
            }
            if stays {
                return;
            }
            let p = &mut self.panes[ix];
            match (p.book.is_some(), delta > 0) {
                (true, fwd) => {
                    self.step_book(ix, delta);
                    self.panes[ix].page = if fwd { 0 } else { usize::MAX };
                }
                (false, true) => p.pos = 0,
                (false, false) => p.pos = n - 1,
            }
            self.load_current(ix, cx);
            return;
        }
        if stays {
            return;
        }
        let p = &mut self.panes[ix];
        // Book view turns pages: one or two at a time, the cover alone.
        if let Some(layout) = p.layout
            && !(p.steps_at_random() && p.book.is_none())
        {
            let in_book = p.book.is_some();
            let (start, n) = match &p.book {
                Some((_, pages)) => (p.page, pages.len()),
                None => (p.pos, p.items.len()),
            };
            let (to, last) = {
                let alone = self.alone(ix);
                (layout.step_in(start, delta, n, &alone), layout.view_start_in(n - 1, &alone))
            };
            let p = &mut self.panes[ix];
            match to {
                Some(s) if in_book => p.page = s,
                Some(s) => p.pos = s,
                // Past either end of a book: the next or previous item,
                // entered from its first or last page.
                None if in_book => {
                    self.step_book(ix, delta);
                    self.panes[ix].page = if delta < 0 { usize::MAX } else { 0 };
                }
                // Past either end of a folder: around to the other end.
                None => p.pos = if delta > 0 { 0 } else { last },
            }
        } else {
            p.step(delta, &mut self.rng);
            p.page = 0;
        }
        self.load_current(ix, cx);
    }

    /// Past either end of the book in pane `ix`: the next or previous
    /// volume of its folder by name, whatever order the list is in (see
    /// `pane::book_step`). With shuffle on, the list's next item. Notes on
    /// the pane whether the step went round, as the list order cannot tell.
    fn step_book(&mut self, ix: usize, delta: isize) {
        let p = &self.panes[ix];
        let step = (!p.shuffle)
            .then(|| {
                let paths: Option<Vec<&std::path::Path>> = p.items.iter().map(|&i| self.lib.path(i)).collect();
                crate::pane::book_step(p.pos, &paths?, delta > 0)
            })
            .flatten();
        let p = &mut self.panes[ix];
        match step {
            Some((pos, round)) => {
                p.forget_shuffle_history();
                p.pos = pos;
                p.went_round = Some(round);
            }
            None => p.step(delta.signum(), &mut self.rng),
        }
    }

    /// Home and End: the first or last item of pane `ix`'s folder, or the
    /// first or last page of its book; in vertical scroll, the top or the
    /// end of the column.
    pub(crate) fn go_to_end(&mut self, ix: usize, end: bool, cx: &mut Context<Self>) {
        self.note_book_pages(crate::app::now_secs());
        let p = &mut self.panes[ix];
        p.auto_step = std::mem::take(&mut p.auto_step_next);
        p.glide_stopped = false;
        if self.strip_at(ix).is_some() {
            self.scroll_strip(ix, if end { f32::MAX } else { f32::MIN }, cx);
            self.note_position(ix, None, cx);
            return;
        }
        let p = &self.panes[ix];
        let n = match &p.book {
            Some((_, pages)) => pages.len(),
            None => p.items.len(),
        };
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
        let at = if p.book.is_some() { p.page } else { p.pos };
        if at != to || p.error.is_some() {
            if p.book.is_some() {
                p.page = to;
            } else {
                p.pos = to;
                p.page = 0;
            }
            self.load_current(ix, cx);
        }
        self.note_position(ix, None, cx);
    }

    /// Which of pane `ix`'s pages stand alone in book view: in a folder,
    /// anything but a picture (a video plays, a book opens); in a book, the
    /// wide pages and those the user set alone.
    pub(crate) fn alone(&self, ix: usize) -> impl Fn(usize) -> bool + '_ {
        let p = &self.panes[ix];
        let folder = p.book.is_none();
        let shift = self.book_shift(ix);
        move |k| {
            if folder {
                p.items.get(k).and_then(|&i| self.lib.entries.get(i)).is_none_or(|e| e.kind != Kind::Image)
            } else {
                p.wide.get(k).copied().unwrap_or(false) || shift.is_some_and(|s| s.pages.contains(&p.orig_page(k)))
            }
        }
    }

    /// The pages set alone in pane `ix`'s book, if set for this very file.
    fn book_shift(&self, ix: usize) -> Option<&crate::library::BookShift> {
        let (b, _) = self.panes[ix].book.as_ref()?;
        let e = self.lib.entries.get(*b)?;
        self.lib.shifts.get(&e.path).filter(|s| (s.size, s.mtime, s.mtime_ns) == (e.size, e.mtime, e.mtime_ns))
    }

    /// The page of pane `ix`'s book a bookmark goes on: the first page of
    /// the view or row on screen.
    pub(crate) fn bookmark_page(&self, ix: usize) -> Option<usize> {
        let p = self.panes.get(ix)?;
        let (_, pages) = p.book.as_ref()?;
        (p.page < pages.len()).then_some(p.page)
    }

    /// The bookmarked pages of pane `ix`'s book.
    pub(crate) fn book_bookmarks(&self, ix: usize) -> Option<&std::collections::BTreeSet<usize>> {
        let (b, _) = self.panes.get(ix)?.book.as_ref()?;
        self.lib.bookmarks.get(&self.lib.entries.get(*b)?.path)
    }

    /// Whether a page on screen in pane `ix` is bookmarked.
    pub(crate) fn view_bookmarked(&self, ix: usize) -> bool {
        let (Some(marks), Some(p)) = (self.book_bookmarks(ix), self.panes.get(ix)) else { return false };
        let (Some((_, pages)), Some(l)) = (&p.book, p.layout) else { return false };
        let alone = self.alone(ix);
        l.shown_pages(p.page, pages.len(), &alone).iter().any(|&k| marks.contains(&p.orig_page(k)))
    }

    /// D or the ribbon: bookmarks the page on screen in pane `ix`'s book, or
    /// takes away the bookmark of the pages on screen.
    pub(crate) fn toggle_bookmark(&mut self, ix: usize, cx: &mut Context<Self>) {
        // As stars: only pages on screen. Right after a jump, the spread
        // before still shows while the one jumped to loads, and D would
        // mark (or unmark) pages not seen.
        if !self.mark_ready(ix) {
            return;
        }
        let Some(page) = self.bookmark_page(ix) else { return };
        let Some((b, pages)) = self.panes[ix].book.clone() else { return };
        let path = self.lib.entries[b].path.clone();
        let shown: Vec<usize> = match self.panes[ix].layout {
            Some(l) => l.shown_pages(page, pages.len(), &self.alone(ix)),
            None => vec![page],
        };
        // Kept in the book's own page numbers (see Pane::page_orig).
        let p = &self.panes[ix];
        let page = p.orig_page(page);
        let mut shown: Vec<usize> = shown.into_iter().map(|k| p.orig_page(k)).collect();
        shown.dedup();
        let marks = self.lib.bookmarks.entry(path.clone()).or_default();
        let on_screen: Vec<usize> = shown.into_iter().filter(|k| marks.contains(k)).collect();
        let changes: Vec<(usize, bool)> =
            if on_screen.is_empty() { vec![(page, true)] } else { on_screen.into_iter().map(|k| (k, false)).collect() };
        for &(k, on) in &changes {
            if on {
                marks.insert(k);
            } else {
                marks.remove(&k);
            }
        }
        if marks.is_empty() {
            self.lib.bookmarks.remove(&path);
        }
        // Through the one writer: in order, so a bookmark set and taken
        // away in quick succession does not come back after a restart.
        self.save(crate::app::Mark::Bookmarks(path, changes));
        cx.notify();
    }

    /// Takes the bookmark off page `page` of pane `ix`'s book.
    pub(crate) fn remove_bookmark(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some((b, _)) = self.panes.get(ix).and_then(|p| p.book.clone()) else { return };
        let path = self.lib.entries[b].path.clone();
        if let Some(marks) = self.lib.bookmarks.get_mut(&path) {
            marks.remove(&page);
            if marks.is_empty() {
                self.lib.bookmarks.remove(&path);
            }
        }
        self.save(crate::app::Mark::Bookmarks(path, vec![(page, false)]));
        cx.notify();
    }

    /// Goes to page `page` of pane `ix`'s book: the view or row holding it.
    pub(crate) fn go_to_page(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get(ix) else { return };
        let (Some((_, pages)), Some(l)) = (&p.book, p.layout) else { return };
        let n = pages.len();
        if page >= n {
            return;
        }
        let start = if l.vertical {
            let rows = l.rows_in(n, &self.alone(ix));
            rows[rows.partition_point(|&r| r <= page).saturating_sub(1)]
        } else {
            l.view_start_in(page, &self.alone(ix))
        };
        let p = &mut self.panes[ix];
        p.page = start;
        p.scroll = 0.0;
        // A slideshow stopped at the end of a column glides on from here.
        p.glide_stopped = false;
        self.load_current(ix, cx);
        self.note_position(ix, None, cx);
    }

    /// Goes to the book's own page `orig` (a bookmark), whichever way its
    /// wide pages are shown.
    pub(crate) fn go_to_orig_page(&mut self, ix: usize, orig: usize, cx: &mut Context<Self>) {
        let Some(page) = self.panes.get(ix).map(|p| p.shown_page(orig)) else { return };
        self.go_to_page(ix, page, cx);
    }

    /// The book's own pages of pane `ix` (its wide pages whole).
    fn orig_pages(&self, ix: usize) -> Option<Arc<Vec<String>>> {
        let p = self.panes.get(ix)?;
        p.book_orig.as_ref().map(|(pages, _)| pages.clone()).or_else(|| p.book.as_ref().map(|(_, pages)| pages.clone()))
    }

    /// The small picture of the book's own page `page` of pane `ix` in the
    /// bookmark list, once made.
    pub(crate) fn bookmark_thumb(&self, ix: usize, page: usize) -> Option<Arc<RenderImage>> {
        let (b, _) = self.panes.get(ix)?.book.as_ref()?;
        let pages = self.orig_pages(ix)?;
        let path = self.lib.entries.get(*b)?.path.join(pages.get(page)?);
        self.bookmark_thumbs.get(&path).cloned().flatten()
    }

    /// Makes the small pictures of pane `ix`'s bookmarked pages for the book
    /// menu, off the UI thread.
    pub(crate) fn make_bookmark_thumbs(&mut self, ix: usize, cx: &mut Context<Self>) {
        let marks: Vec<usize> = self.book_bookmarks(ix).map(|m| m.iter().copied().collect()).unwrap_or_default();
        for page in marks {
            self.make_bookmark_thumb(ix, page, cx);
        }
    }

    fn make_bookmark_thumb(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some((b, _)) = self.panes.get(ix).and_then(|p| p.book.clone()) else { return };
        let Some(pages) = self.orig_pages(ix) else { return };
        let Some(name) = pages.get(page) else { return };
        let entry = crate::book::page_entry(&self.lib.entries[b], name);
        if self.bookmark_thumbs.contains_key(&entry.path) {
            return;
        }
        self.bookmark_thumbs.insert(entry.path.clone(), None);
        // In private mode the picture stays in memory.
        let keep = !self.private && !self.panes[ix].opened_private;
        cx.spawn(async move |this, cx| {
            let work = entry.clone();
            let made =
                cx.background_executor().spawn(async move { crate::thumb::make_kept(&work, 96, keep).ok() }).await;
            let image = made.and_then(crate::render_images::to_render_image);
            let _ = this.update(cx, |this, cx| {
                this.bookmark_thumbs.insert(entry.path, image);
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether pane `ix`'s book has a page set alone.
    pub(crate) fn book_shifted(&self, ix: usize) -> bool {
        self.book_shift(ix).is_some_and(|s| !s.pages.is_empty())
    }

    /// Shift+B: the pairs of pane `ix`'s spread from the view on screen on
    /// move by a page. Its first page is set alone, or, already alone (the
    /// cover, a wide page), the page after it; pressed again on a page set
    /// alone, the page pairs again.
    pub(crate) fn shift_pages(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get(ix) else { return };
        let (Some(&(b, ref pages)), Some(layout)) = (p.book.as_ref(), p.layout) else { return };
        if !layout.spread {
            return;
        }
        let (n, start) = (pages.len(), p.page);
        let e = &self.lib.entries[b];
        let (path, size, mtime, mtime_ns) = (e.path.clone(), e.size, e.mtime, e.mtime_ns);
        let mut shift = self.book_shift(ix).cloned().unwrap_or(crate::library::BookShift {
            size,
            mtime,
            mtime_ns,
            ..Default::default()
        });
        let shown = {
            let alone = self.alone(ix);
            layout.shown_pages(start, n, &alone)
        };
        // On a page alone (the cover, a wide page) the first pair after it
        // is the one that moves.
        let mut page = start;
        let orig = |k: usize| self.panes[ix].orig_page(k);
        if shown.len() == 1 && !shift.pages.contains(&orig(start)) {
            let alone = self.alone(ix);
            page = start + 1;
            while page < n && layout.view_in(page, n, &alone).len() < 2 {
                page += 1;
            }
        }
        if page >= n {
            return;
        }
        // Kept in the book's own page numbers (see Pane::page_orig).
        let page = orig(page);
        if !shift.pages.remove(&page) {
            shift.pages.insert(page);
        }
        self.lib.shifts.insert(path.clone(), shift.clone());
        // Every pane on this book: the view now holding the page it showed.
        let on_book: Vec<usize> =
            (0..self.panes.len()).filter(|&k| self.panes[k].book.as_ref().is_some_and(|(e, _)| *e == b)).collect();
        for k in on_book {
            let Some(l) = self.panes[k].layout else { continue };
            let start = if l.vertical {
                let rows = l.rows_in(n, &self.alone(k));
                rows[rows.partition_point(|&r| r <= self.panes[k].page).saturating_sub(1)]
            } else {
                l.view_start_in(self.panes[k].page, &self.alone(k))
            };
            self.panes[k].page = start;
            if k != ix {
                self.reload_current(k, cx);
            }
        }
        self.save(crate::app::Mark::Shift(path, shift));
        self.reload_current(ix, cx);
    }

    /// "5 / 15": where pane `ix` is in its folder, or in book view which
    /// pages are shown ("12-13 / 120"), in vertical scroll the top row's.
    pub(crate) fn counter(&self, ix: usize) -> String {
        let pane = &self.panes[ix];
        let (start, n) = match &pane.book {
            Some((_, pages)) => (pane.page, pages.len()),
            None => (pane.pos, pane.items.len()),
        };
        let alone = self.alone(ix);
        let shown = pane.layout.map(|l| {
            let mut v = l.shown_pages(start, n, &alone);
            v.sort_unstable();
            v
        });
        match shown {
            Some(v) if v.len() == 2 => format!("{}-{} / {n}", v[0] + 1, v[1] + 1),
            _ => format!("{} / {n}", start + 1),
        }
    }

    /// Before showing pane `ix`'s item `i`: lists the pages when it is a
    /// book, and sets the book view the folder or book was left in.
    /// Returns false while a book's pages still have to be listed.
    pub(crate) fn open_book(&mut self, ix: usize, i: usize) -> bool {
        let entry = &self.lib.entries[i];
        let p = &mut self.panes[ix];
        if entry.kind == Kind::Book {
            if p.book.as_ref().is_none_or(|(b, _)| *b != i) {
                // The pages are listed off the UI thread first.
                p.book = None;
                p.wide = Arc::default();
                p.book_orig = None;
                p.page_orig = Arc::default();
                p.layout = None;
                p.resumed = false;
                return false;
            }
            let layout = self.lib.layouts.get(&entry.path).copied().unwrap_or_default();
            p.layout = Some(layout);
            let n = p.book.as_ref().map_or(0, |(_, v)| v.len());
            // Entered at its start (not stepped back into from its end):
            // where reading stopped last time.
            if !p.resumed {
                if let Some(back) = p.back_at.take() {
                    p.page = p.page_back_at(back.at);
                    p.scroll = back.scroll;
                    p.end_seen = back.end_seen;
                } else if p.page == 0
                    && let Some(r) = self.lib.resume_page(i).filter(|&r| r < p.orig_count())
                {
                    p.page = p.shown_page(r);
                    p.scroll = 0.0;
                    p.end_seen = false;
                } else {
                    p.end_seen = p.page != 0;
                }
                p.resumed = true;
            }
            let page = p.page.min(n.saturating_sub(1));
            let start = layout.view_start_in(page, &self.alone(ix));
            self.panes[ix].page = start;
        } else {
            p.book = None;
            p.wide = Arc::default();
            p.book_orig = None;
            p.page_orig = Arc::default();
            p.page = 0;
            p.resumed = false;
            // The pane's own book view, kept across folders; else the one
            // remembered for this folder.
            p.layout = p.folder_layout.or_else(|| entry.path.parent().and_then(|d| self.lib.layouts.get(d)).copied());
            // Shuffled and read as pages: in a random order made once.
            let random = p.shuffle && p.layout.is_some();
            p.arrange(random, &mut self.rng);
            let p = &self.panes[ix];
            if let Some(l) = p.layout {
                let pos = p.pos;
                let start = l.view_start_in(pos, &self.alone(ix));
                self.panes[ix].pos = start;
            }
        }
        true
    }

    /// Whether pane `ix` reads right to left: a book view of pictures laid
    /// out right to left, not scrolled vertically. Left then goes on to the
    /// next page and right back, and the bar's buttons follow.
    pub(crate) fn reads_rtl(&self, ix: usize) -> bool {
        let Some(p) = self.panes.get(ix) else { return false };
        p.layout.is_some_and(|l| l.rtl && !l.vertical)
            && p.video.is_none()
            && (p.book.is_some()
                || p.current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Image))
    }

    /// The step that Left (-1) or Right (1) takes in pane `ix`.
    pub(crate) fn screen_step(&self, ix: usize, toward_right: bool) -> isize {
        match (toward_right, self.reads_rtl(ix)) {
            (true, false) | (false, true) => 1,
            _ => -1,
        }
    }

    /// The pictures pane `ix` shows side by side in book view, and whether
    /// right to left; None outside book view (and for a video).
    /// R: the next play order for pane `ix` (in order, shuffled, one again
    /// and again). A folder in book view or vertical scroll shows its
    /// pictures one at a time while shuffled, and as pages again after, so
    /// what it shows is loaded again at once when shuffle goes on or off: it
    /// kept showing the column's or the spread's picture, stretched over the
    /// pane at the column's lower resolution.
    pub(crate) fn cycle_play_order(&mut self, ix: usize, cx: &mut Context<Self>) {
        let video =
            self.panes[ix].current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Video);
        let p = &mut self.panes[ix];
        let was = p.shuffle;
        p.next_mode(video);
        if p.shuffle != was && p.layout.is_some() && p.book.is_none() {
            self.reload_current(ix, cx);
        }
        cx.notify();
    }

    pub(crate) fn book_view(&self, ix: usize) -> Option<(Vec<Entry>, bool)> {
        let p = &self.panes[ix];
        self.book_view_at(ix, if p.book.is_some() { p.page } else { p.pos })
    }

    /// The pictures of the book view starting at `start` (a page of the
    /// book, or a position in the folder).
    pub(crate) fn book_view_at(&self, ix: usize, start: usize) -> Option<(Vec<Entry>, bool)> {
        let p = &self.panes[ix];
        let layout = p.layout?;
        if let Some((b, pages)) = &p.book {
            let book = &self.lib.entries[*b];
            let pics = layout
                .view_in(start, pages.len(), &self.alone(ix))
                .into_iter()
                .map(|k| crate::book::page_entry(book, &pages[k]));
            return Some((pics.collect(), layout.rtl));
        }
        // A shuffled folder still stepping at random (not yet put in a
        // random order, see Pane::unshuffled) shows one picture at a time.
        if p.steps_at_random() {
            return None;
        }
        let first = &self.lib.entries[*p.items.get(start)?];
        if first.kind != Kind::Image {
            return None;
        }
        let pics = layout
            .view_in(start, p.items.len(), &self.alone(ix))
            .into_iter()
            .map(|k| self.lib.entries[p.items[k]].clone());
        Some((pics.collect(), layout.rtl))
    }

    /// Decodes the next view of pane `ix`'s book ahead, so turning the page
    /// shows it at once.
    pub(crate) fn prefetch_spread(&mut self, ix: usize, cx: &mut Context<Self>) {
        #[cfg(feature = "devtools")]
        if crate::optrace::no_prefetch() {
            return;
        }
        let p = &self.panes[ix];
        let Some(layout) = p.layout else { return };
        let (start, n) = match &p.book {
            Some((_, pages)) => (p.page, pages.len()),
            None => (p.pos, p.items.len()),
        };
        let Some(next) = layout.step_in(start, 1, n, &self.alone(ix)) else { return };
        let Some((pages, rtl)) = self.book_view_at(ix, next) else { return };
        let long = page_long(p, pages.len());
        let crop = self.crop_margins;
        let key = book_key(&pages, rtl, long, crop);
        if p.book_ready.iter().any(|(k, _)| *k == key) {
            return;
        }
        let generation = p.generation;
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { decode_pages(&pages, rtl, long, crop) }).await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                if let (Ok(r), Some(ix)) = (res, this.pane_of(generation)) {
                    let p = &mut this.panes[ix];
                    let evicted = p.keep_book_ready(key, r);
                    drop_images(evicted, cx);
                }
            });
        })
        .detach();
    }

    /// Book view on or off for the folder or book in pane `ix`, or another
    /// layout; remembered for that folder or book.
    pub(crate) fn set_layout(&mut self, ix: usize, layout: Option<crate::book::Layout>, cx: &mut Context<Self>) {
        let Some(i) = self.panes.get(ix).and_then(|p| p.current()) else { return };
        let entry = &self.lib.entries[i];
        let in_book = entry.kind == Kind::Book;
        let Some(key) = (if in_book { Some(entry.path.clone()) } else { entry.path.parent().map(PathBuf::from) })
        else {
            return;
        };
        // A book is always read as a book: "off" is one page at a time.
        let layout = if in_book {
            Some(layout.unwrap_or(crate::book::Layout { spread: false, rtl: true, vertical: false, cover: true }))
        } else {
            layout
        };
        match layout {
            Some(l) => self.lib.layouts.insert(key.clone(), l),
            None => self.lib.layouts.remove(&key),
        };
        // The pane goes on reading folders this way, across folders too.
        if !in_book {
            self.panes[ix].folder_layout = layout;
        } else {
            // The halves of wide pages follow the reading direction.
            self.panes[ix].layout = layout;
            self.split_book(ix);
        }
        let bits = layout.map(crate::book::Layout::to_bits);
        self.save(crate::app::Mark::Layout(key, bits));
        // The same item in another view, opened in private mode or not as
        // it was.
        self.reload_current(ix, cx);
    }

    /// B: book view on or off for a folder; one page or two for a book.
    pub(crate) fn toggle_book(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get(ix) else { return };
        let next = match (p.book.is_some(), p.layout) {
            (true, Some(l)) => Some(crate::book::Layout { spread: !l.spread || l.vertical, vertical: false, ..l }),
            (_, Some(_)) => None,
            // A folder of pictures: two at a time from the first (a book
            // keeps its cover alone).
            (_, None) => Some(crate::book::Layout { cover: false, ..Default::default() }),
        };
        self.set_layout(ix, next, cx);
    }
}

/// A page of a column on screen: its left, top, width and height, and its
/// picture once decoded.
pub(crate) type StripShown = (f32, f32, f32, f32, Option<Arc<RenderImage>>);
/// The place of a page of the column (x, y, width, height) and its number.
type StripPage = ((f32, f32, f32, f32), usize);

/// Vertical scroll: the pages of a book one under another (strip.rs), or
/// in a spread two side by side in each row, the cover alone.
impl Rosier {
    /// The top page of pane `ix`'s column and how many pages it has, when
    /// the pane scrolls its book vertically.
    pub(crate) fn strip_at(&self, ix: usize) -> Option<(usize, usize)> {
        let p = self.panes.get(ix)?;
        if !p.layout?.vertical || (p.steps_at_random() && p.book.is_none()) {
            return None;
        }
        match &p.book {
            Some((_, pages)) => Some((p.page, pages.len())),
            None => {
                let first = self.lib.entries.get(*p.items.get(p.pos)?)?;
                (first.kind == Kind::Image).then_some((p.pos, p.items.len()))
            }
        }
    }

    /// Page `k` of pane `ix`'s column.
    pub(crate) fn strip_entry(&self, ix: usize, k: usize) -> Option<Entry> {
        let p = &self.panes[ix];
        match &p.book {
            Some((b, pages)) => Some(crate::book::page_entry(&self.lib.entries[*b], pages.get(k)?)),
            None => self.lib.entries.get(*p.items.get(k)?).cloned(),
        }
    }

    /// The rows of pane `ix`'s column (their first pages), the row the top
    /// page is in, the column's width and a page's width in it.
    fn strip_rows(&self, ix: usize) -> Option<(Vec<usize>, usize, f32, f32)> {
        let (top, n) = self.strip_at(ix)?;
        let p = &self.panes[ix];
        let layout = p.layout?;
        let (_, _, w, h) = p.rect;
        let rows = layout.rows_in(n, &self.alone(ix));
        let row = rows.partition_point(|&r| r <= top).saturating_sub(1);
        let (cw, pw) = Self::strip_base(layout, w, h);
        let s = self.strip_scale(ix).clamp(crate::strip::MIN_SCALE, Self::strip_max(w, cw));
        Some((rows, row, cw * s, pw * s))
    }

    /// The column's usual width in a `w`x`h` pane, and a page's width in it.
    fn strip_base(layout: crate::book::Layout, w: f32, h: f32) -> (f32, f32) {
        // Two pages side by side: a wider column, each page half of it.
        if layout.spread {
            let cw = w.min(h * 1.5).max(1.0);
            (cw, cw / 2.0)
        } else {
            let cw = crate::strip::column(w, h);
            (cw, cw)
        }
    }

    /// The most a column `cw` wide as usual can grow: to the pane's width.
    fn strip_max(w: f32, cw: f32) -> f32 {
        (w / cw).max(crate::strip::MIN_SCALE)
    }

    /// How much wider than usual pane `ix`'s column is (1: as usual).
    pub(crate) fn strip_scale(&self, ix: usize) -> f32 {
        let p = &self.panes[ix];
        match &p.strip_scale {
            Some((book, s)) if book.as_deref() == p.book.as_ref().and_then(|b| self.lib.path(b.0)) => *s,
            _ => 1.0,
        }
    }

    /// Ctrl + wheel or Ctrl + plus and minus in vertical scroll: the column
    /// `factor` times as wide, up to the pane's width, for as long as this
    /// book is open. The page in the middle of the pane stays there.
    pub(crate) fn zoom_strip(&mut self, ix: usize, factor: f32, cx: &mut Context<Self>) {
        let Some((rows, row, _, _)) = self.strip_rows(ix) else { return };
        let Some(layout) = self.panes[ix].layout else { return };
        let (_, _, w, h) = self.panes[ix].rect;
        let (cw, pw) = Self::strip_base(layout, w, h);
        let max = Self::strip_max(w, cw);
        let now = self.strip_scale(ix).clamp(crate::strip::MIN_SCALE, max);
        let to = (now * factor).clamp(crate::strip::MIN_SCALE, max);
        let key = self.panes[ix].book.as_ref().and_then(|b| self.lib.path(b.0)).map(PathBuf::from);
        self.panes[ix].strip_scale = Some((key, to));
        if (to - now).abs() < 1e-4 {
            return;
        }
        let pos = crate::strip::Pos { top: row, offset: self.panes[ix].scroll };
        let pos = crate::strip::rescale(
            pos,
            rows.len(),
            h,
            |r| self.row_height(ix, rows[r], pw * now),
            |r| self.row_height(ix, rows[r], pw * to),
        );
        let top = rows.get(pos.top).copied().unwrap_or(0);
        let p = &mut self.panes[ix];
        if p.book.is_some() {
            p.page = top;
        } else {
            p.pos = top;
        }
        p.scroll = pos.offset;
        self.fill_strip(ix, cx);
        cx.notify();
    }

    /// The height of page `k` `pw` wide: as decoded, or a common page's
    /// until it is.
    fn strip_height(&self, ix: usize, k: usize, pw: f32) -> f32 {
        let aspect = self
            .strip_entry(ix, k)
            .and_then(|e| self.panes[ix].aspects.get(&e.path).copied())
            .unwrap_or(crate::strip::GUESS);
        pw * aspect
    }

    /// The width of page `k` of pane `ix`'s column, a page being `pw` wide:
    /// a wide page in a column of spreads takes the row's two places.
    fn strip_width(&self, ix: usize, k: usize, pw: f32) -> f32 {
        let p = &self.panes[ix];
        let two = p.layout.is_some_and(|l| l.spread) && p.book.is_some() && p.wide.get(k).copied().unwrap_or(false);
        if two { pw * 2.0 } else { pw }
    }

    /// The height of the row starting at page `start`: its tallest page.
    fn row_height(&self, ix: usize, start: usize, pw: f32) -> f32 {
        let (layout, n) = (self.panes[ix].layout.unwrap_or_default(), self.strip_at(ix).map_or(0, |s| s.1));
        layout
            .row_pages_in(start, n, &self.alone(ix))
            .into_iter()
            .map(|k| self.strip_height(ix, k, self.strip_width(ix, k, pw)))
            .fold(0.0, f32::max)
    }

    /// The pages pane `ix` shows in its column: where each sits, how big,
    /// and the picture once decoded; and the column's width.
    pub(crate) fn strip_visible(&self, ix: usize) -> Option<(f32, Vec<StripShown>)> {
        let (cw, pages) = self.strip_pages(ix)?;
        let strip = &self.panes[ix].strip;
        let image = |k| {
            let e = self.strip_entry(ix, k)?;
            strip.iter().find(|s| s.path == e.path).map(|s| s.image.clone())
        };
        Some((cw, pages.into_iter().map(|((x, y, w, h), k)| (x, y, w, h, image(k))).collect()))
    }

    /// Where the pages of the column in pane `ix` are now, with their
    /// numbers, and the column's width.
    fn strip_pages(&self, ix: usize) -> Option<(f32, Vec<StripPage>)> {
        let (rows, row, cw, pw) = self.strip_rows(ix)?;
        let (_, n) = self.strip_at(ix)?;
        let p = &self.panes[ix];
        let layout = p.layout?;
        let (_, _, w, h) = p.rect;
        let pos = crate::strip::Pos { top: row, offset: p.scroll };
        let shown = crate::strip::visible(pos, rows.len(), h, |r| self.row_height(ix, rows[r], pw));
        let mut pages = Vec::new();
        for (r, y, _) in shown {
            let in_row = layout.row_pages_in(rows[r], n, &self.alone(ix));
            // A row of one (the cover, a last odd page) sits in the middle.
            let row_w: f32 = in_row.iter().map(|&k| self.strip_width(ix, k, pw)).sum();
            let mut x = (w - row_w) / 2.0;
            for k in in_row {
                let kw = self.strip_width(ix, k, pw);
                pages.push(((x, y, kw, self.strip_height(ix, k, kw)), k));
                x += kw;
            }
        }
        Some((cw, pages))
    }

    /// Whether pane `ix`'s column is scrolled to its end: it can go no
    /// further down, though its last row may sit below a row at the top.
    pub(crate) fn strip_at_end(&self, ix: usize) -> bool {
        let Some((rows, row, _, pw)) = self.strip_rows(ix) else { return false };
        let p = &self.panes[ix];
        let pos = crate::strip::Pos { top: row, offset: p.scroll };
        let (after, stopped) =
            crate::strip::scroll(pos, 1.0, rows.len(), p.rect.3, |r| self.row_height(ix, rows[r], pw));
        stopped && after.top == pos.top && after.offset <= pos.offset
    }

    /// Scrolls pane `ix`'s column by `dy` pixels (down when positive).
    /// Returns whether it stopped at the top or the end.
    pub(crate) fn scroll_strip(&mut self, ix: usize, dy: f32, cx: &mut Context<Self>) -> bool {
        let Some((rows, row, _, pw)) = self.strip_rows(ix) else { return true };
        let h = self.panes[ix].rect.3;
        let pos = crate::strip::Pos { top: row, offset: self.panes[ix].scroll };
        let (pos, stopped) = crate::strip::scroll(pos, dy, rows.len(), h, |r| self.row_height(ix, rows[r], pw));
        let top = rows.get(pos.top).copied().unwrap_or(0);
        let before = self.panes[ix].current();
        let p = &mut self.panes[ix];
        if p.book.is_some() {
            p.page = top;
        } else {
            p.pos = top;
        }
        p.scroll = pos.offset;
        // Another picture at the top is one the user went to now: kept out
        // of the record if that was in private mode (see `load_current`).
        if p.current() != before {
            p.opened_private = self.private;
        }
        // A video or a book among a folder's pictures: shown as itself.
        if self.strip_at(ix).is_none() {
            self.load_current(ix, cx);
            return stopped;
        }
        // A folder's column moved on to another picture at the top: the info
        // panel reads its camera details (a book's pages share the book's).
        if self.show_info && self.panes[ix].current() != before {
            self.read_info(ix, cx);
        }
        self.fill_strip(ix, cx);
        cx.notify();
        stopped
    }

    /// Whether pane `ix` runs a slideshow in vertical scroll that still
    /// glides (has not reached the end of its column).
    pub(crate) fn gliding(&self, ix: usize) -> bool {
        let p = &self.panes[ix];
        p.slideshow
            && !p.paused
            && p.video.is_none()
            && !p.glide_stopped
            && !self.magnified(ix)
            && self.strip_at(ix).is_some()
    }

    /// One frame of a slideshow in vertical scroll: the column moves down
    /// steadily, a pane's height per interval, instead of jumping a screen
    /// each beat. At the end it stops; the beat after that goes on to the
    /// next item, as a slideshow does. Returns whether it moved.
    pub(crate) fn glide_strip(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        if !self.gliding(ix) {
            self.panes[ix].glided_at = None;
            return false;
        }
        let now = Instant::now();
        let p = &mut self.panes[ix];
        // The first frame only starts the clock; a long gap (the window
        // hidden) moves no more than a short one.
        let Some(last) = p.glided_at.replace(now) else {
            p.shown_at = now;
            return true;
        };
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        let dy = p.rect.3 * dt / p.interval.as_secs_f32().max(1.0);
        let at = |p: &Pane| (p.page, p.pos, p.scroll);
        let before = at(p);
        self.scroll_strip(ix, dy, cx);
        let p = &mut self.panes[ix];
        if at(p) == before {
            // At the end: the beat counts from here.
            p.glide_stopped = true;
            return false;
        }
        p.shown_at = now;
        true
    }

    /// Keeps the pages on screen and around them decoded for pane `ix`'s
    /// column, lets go of the others, and puts the top page under the glass
    /// controls.
    pub(crate) fn fill_strip(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some((rows, row, _, pw)) = self.strip_rows(ix) else { return };
        let Some((_, n)) = self.strip_at(ix) else { return };
        let layout = self.panes[ix].layout.unwrap_or_default();
        let (_, _, w, h) = self.panes[ix].rect;
        let pos = crate::strip::Pos { top: row, offset: self.panes[ix].scroll };
        let last =
            crate::strip::visible(pos, rows.len(), h, |r| self.row_height(ix, rows[r], pw)).last().map_or(row, |v| v.0);
        let lo = row.saturating_sub(crate::strip::BEHIND);
        let hi = (last + crate::strip::AHEAD).min(rows.len().saturating_sub(1));
        // Nearest first: the top row, the rest on screen, then ahead; the
        // top row's first page in reading order first of all.
        // Each with the width it is drawn at (a wide page in a column of
        // spreads takes two places).
        let want: Vec<(Entry, f32)> = {
            let alone = self.alone(ix);
            let mut top_pages = layout.row_pages_in(rows[row], n, &alone);
            top_pages.sort_unstable();
            top_pages
                .into_iter()
                .chain((row + 1..=hi).chain(lo..row).flat_map(|r| layout.row_pages_in(rows[r], n, &alone)))
                .filter_map(|k| Some((self.strip_entry(ix, k)?, self.strip_width(ix, k, pw))))
                .collect()
        };
        let px_scale = self.panes[ix].px_size.0 as f32 / w.max(1.0);
        let p = &mut self.panes[ix];
        let mut gone = Vec::new();
        p.strip.retain(|s| {
            let keep = want.iter().any(|(e, _)| e.path == s.path);
            if !keep {
                gone.push(s.image.clone());
            }
            keep
        });
        // The top page under the glass controls. Scrolling within that page
        // reuses the uploaded backdrop; only a different frame needs expansion.
        let mut glass_changed = false;
        if let Some(s) = want.first().and_then(|(e, _)| p.strip.iter().find(|s| s.path == e.path))
            && !p.frame.as_ref().is_some_and(|f| Arc::ptr_eq(f, &s.image))
        {
            p.glass_src = Some(s.glass.clone());
            glass_changed = true;
            p.full = s.full;
            if let Some(old) = p.frame.replace(s.image.clone()) {
                gone.push(old);
            }
        }
        let p = &self.panes[ix];
        gone.retain(|g| !p.retains_image(g));
        drop_images(gone, cx);
        if glass_changed {
            self.refresh_glass(ix, cx);
        }
        // Pages known to be broken and nothing else around here: said again,
        // as reading a page elsewhere took the error away.
        let p = &mut self.panes[ix];
        if let Some((e, _)) = want.first()
            && p.strip.is_empty()
            && p.strip_loading.is_empty()
            && want.iter().all(|(e, _)| p.strip_failed.contains(&e.path))
        {
            p.error = Some(cannot_open(&e.path));
        }
        for (e, kw) in want {
            let p = &mut self.panes[ix];
            // Wide enough for the column; a tall page needs a longer side.
            let aspect = p.aspects.get(&e.path).copied().unwrap_or(crate::strip::GUESS).max(1.0);
            let long = strip_long(kw * px_scale, aspect);
            // A page decoded before its shape was known (at the guessed
            // aspect) is decoded again once it turns out taller.
            // A memory-limited decode may stay smaller than requested;
            // retry only for a larger request. Allow decoder rounding too.
            let sharp = |s: &crate::pane::StripPage| {
                s.long >= long || crate::render_images::image_long(&s.image) + 2 >= long.min(s.full.0.max(s.full.1))
            };
            if e.kind != Kind::Image
                || p.strip.iter().any(|s| s.path == e.path && sharp(s))
                || p.strip_loading.contains(&e.path)
                || p.strip_failed.contains(&e.path)
            {
                continue;
            }
            let generation = p.generation;
            p.strip_loading.push(e.path.clone());
            #[cfg(test)]
            let gate = {
                self.test_strip_requests += 1;
                self.test_gates.get("strip").cloned()
            };
            cx.spawn(async move |this, cx| {
                let path = e.path.clone();
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        let d = thumb::decode_image(&e, long)?;
                        let glass = glass::strip(&d.image);
                        let (full, animated) = (d.full, d.more || !d.frames.is_empty());
                        let image = to_render_image(crate::resize::roomy(d.image, d.full, long))
                            .ok_or_else(|| anyhow::anyhow!("cannot draw the page"))?;
                        anyhow::Ok(crate::pane::StripPage { path: e.path, long, image, glass, full, animated })
                    })
                    .await;
                #[cfg(test)]
                if let Some(gate) = gate {
                    let _ = gate.recv().await;
                }
                let _ = this.update(cx, |this, cx| {
                    #[cfg(test)]
                    {
                        *this.test_decode_completed.entry("strip").or_default() += 1;
                    }
                    // The pane may have moved (1 pane kept from a split): found by generation.
                    let Some(ix) = this.pane_of(generation) else {
                        if let Ok(page) = res {
                            drop_images(vec![page.image], cx);
                        }
                        return;
                    };
                    let p = &mut this.panes[ix];
                    p.strip_loading.retain(|q| *q != path);
                    let Ok(page) = res else {
                        p.strip_failed.push(path.clone());
                        // Nothing to show around here: the pane says why
                        // it is black, until a page further on is read.
                        if p.strip.is_empty() && p.strip_loading.is_empty() {
                            p.error = Some(cannot_open(&path));
                            cx.notify();
                        }
                        return;
                    };
                    p.error = None;
                    p.aspects.insert(path, page.full.1 as f32 / page.full.0.max(1) as f32);
                    if this.strip_at(ix).is_none() {
                        drop_images(vec![page.image], cx);
                        return;
                    }
                    let strip = &mut this.panes[ix].strip;
                    match strip.iter_mut().find(|s| s.path == page.path) {
                        // A sharper decode of a page already shown.
                        Some(s) => {
                            let old = std::mem::replace(s, page).image;
                            if !this.panes[ix].retains_image(&old) {
                                drop_images(vec![old], cx);
                            }
                        }
                        None => strip.push(page),
                    }
                    this.fill_strip(ix, cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Lets go of the pages decoded for vertical scroll.
    pub(crate) fn clear_strip(&mut self, ix: usize, cx: &mut Context<Self>) {
        let p = &mut self.panes[ix];
        let gone: Vec<_> =
            std::mem::take(&mut p.strip).into_iter().map(|s| s.image).filter(|i| !p.retains_image(i)).collect();
        drop_images(gone, cx);
    }
}

/// The long side to decode a vertical-scroll page at: the column's width in
/// pixels times the page's height-to-width ratio.
fn strip_long(width_px: f32, aspect: f32) -> u32 {
    (width_px * aspect).ceil().clamp(256.0, 16384.0) as u32
}

/// The size a sphere's view is made at for a pane of `px` physical pixels:
/// the pane's own, up to 2560 across (more is drawn enlarged), and some
/// size before the pane is laid out.
fn sphere_size(px: (u32, u32)) -> (u32, u32) {
    const MAX: u32 = 2560;
    let (w, h) = if px.0 < 2 || px.1 < 2 { (1280, 720) } else { px };
    if w <= MAX {
        return (w, h);
    }
    (MAX, (h as u64 * MAX as u64 / w as u64).max(1) as u32)
}

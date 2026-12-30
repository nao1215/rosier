//! What a pane shows, which is decoding the picture (or the pages of a book view) and keeping
//! the next one ready.

use crate::library::Library;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, RenderImage};

use super::decode::decode_ready;
use super::early::{Early, EarlyFile};
use super::scenes;
use crate::app::{Base, FADE, PaneMenu, Rosier, Screen};
use crate::entries::EntryIx;
use crate::i18n;
use crate::jobs;
use crate::open_book::OpenBook;
use crate::pane::{Pane, PaneError, Ready};
use crate::render_images::{clear_image, drop_images, swap_image, to_render_image};
use rosier_media::media::{Entry, Kind};
use rosier_media::video::Video;

/// Why `path` cannot be shown, as said under "Can't open this file".
///
/// It is gone, not readable, a video with no libmpv to play it, or its contents
/// could not be read (damaged, or a format rosier does not read).
pub(crate) fn cannot_open(path: &Path) -> PaneError {
    let video = rosier_media::media::kind_of(path) == Some(Kind::Video);
    let reason = match std::fs::File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "pane.reason_missing",
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => "pane.reason_permission",
        _ if video && !rosier_media::mpv::can_load() => "pane.reason_mpv",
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

/// How long a pressed picture is held for a click that does not come (a drag).
pub(crate) const PRESS_HELD: std::time::Duration = std::time::Duration::from_secs(1);

impl crate::viewer::Viewer {
    /// Sets whether zoom and pan are kept for the next picture (Z in the
    /// player).
    pub(crate) fn toggle_lock_view(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        if let Some(p) = self.panes.get_mut(ix) {
            p.toggle_lock_view();
        }
        cx.notify();
    }

    /// Lets go of pictures that finished fading out.
    pub(crate) fn end_fades(&mut self, cx: &mut Context<Rosier>) {
        for p in &mut self.panes {
            let Some(o) = p.take_faded(|at| at.elapsed() >= FADE) else { continue };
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
}

impl crate::viewer::Viewer {
    /// Whether the picture in pane `ix` can be turned. A video and the pages of a book
    /// are not.
    pub(crate) fn turns_here(&self, lib: &Library, ix: usize) -> bool {
        let Some(p) = self.panes.get(ix).filter(|p| p.layout.is_none() && p.video.is_none()) else {
            return false;
        };
        p.current().and_then(|i| lib.entries().get(i)).is_some_and(|e| e.kind == Kind::Image)
    }

    /// Where the book or the column of pane `ix` is, to open it there again.
    pub(crate) fn place_shown(&self, lib: &Library, ix: usize) -> Option<crate::pane::BackAt> {
        let p = &self.panes[ix];
        let path = p.current().and_then(|i| lib.path(i))?.to_path_buf();
        let at = if p.book.is_some() { p.book_at() } else { 0.0 };
        let (scroll, end_seen) = (p.column.scroll, p.end_seen);
        Some(crate::pane::BackAt { path, at, ab: None, ab_off: None, tracks: None, scroll, end_seen, sent_back: false })
    }
}

impl crate::viewer::Viewer {
    /// Starts decoding the picture at `i`, which the mouse button went down on in
    /// the library. Most of a click is over by the time the button is let go.
    pub(crate) fn press_picture(&mut self, lib: &Library, i: EntryIx, cx: &mut Context<Rosier>) {
        let ix = self.picking_for.unwrap_or(self.focused).min(self.panes.len() - 1);
        let (Some(entry), Some(pane)) = (lib.entries().get(i), self.panes.get(ix)) else { return };
        // The one given on the command line waits for the library to be read.
        if entry.kind != Kind::Image || pane.is_ready(i) || self.early.as_ref().is_some_and(|e| e.pressed.is_none()) {
            return;
        }
        // Read as pages, it is decoded with the one beside it.
        if pane.folder_layout.is_some() || entry.path.parent().is_some_and(|d| lib.layout_of(d).is_some()) {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        let (read, long) = (entry.clone(), view_long(pane));
        self.early = Some(Early { entry: entry.clone(), what: EarlyFile::Picture(rx), pressed: Some(Instant::now()) });
        cx.background_executor()
            .spawn(async move {
                let _ = tx.send(decode_ready(&read, long)).await;
            })
            .detach();
    }

    /// Shows what is in pane `ix` in black and white, or in color again. Like a turn it is
    /// of this picture, video or book alone. The next one has its colors, and it is kept
    /// nowhere.
    pub(crate) fn toggle_gray(&mut self, lib: &Library, ix: usize, cx: &mut Context<Rosier>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let of = p.current().and_then(|i| lib.path(i)).map(Into::into);
        p.toggle_gray(of);
        cx.notify();
    }
}

impl crate::viewer::Viewer {
    /// Shows a note over pane `ix` for a moment. It says that a step went
    /// round, or what `note_key` puts there (see `note_over`).
    pub(crate) fn note(&mut self, ix: usize, round_to_first: Option<bool>, cx: &mut Context<Rosier>) {
        let at = Instant::now();
        self.panes[ix].put_note(at, round_to_first);
        jobs::later(cx, NOTE_TIME, move |this, cx| {
            // Found by its note: the pane may have moved (see `set_split`).
            if let Some(p) = this.viewer.panes.iter_mut().find(|p| p.note.is_some_and(|note| note.at == at)) {
                p.end_note();
                cx.notify();
            }
        });
        cx.notify();
    }

    /// Shows what a key just did ("1.5×", "Volume 60", a subtitle's name) over
    /// pane `ix`, where a note goes and for as long.
    pub(crate) fn note_key(&mut self, ix: usize, text: String, cx: &mut Context<Rosier>) {
        self.note(ix, None, cx);
        self.panes[ix].say(text);
    }
}

impl crate::viewer::Viewer {
    /// Looks for the motion of pane `ix`'s picture in the background and,
    /// for a motion photo, plays it once over the still (muted).
    pub(crate) fn start_motion(&mut self, base: &mut crate::app::Base, ix: usize, cx: &mut Context<Rosier>) {
        let Some(p) = self.panes.get(ix) else { return };
        let Some(i) = p.current() else { return };
        let entry = &base.lib.entries()[i];
        if entry.kind != Kind::Image || p.layout.is_some() {
            return;
        }
        let path = entry.path.clone();
        let turn = rosier_media::turn::of(&path);
        let keep = !base.saver.private() && !p.opened_private && !base.ingest.in_private_source(&base.lib, &path);
        self.run_for_pane(
            ix,
            cx,
            async move {
                rosier_media::motion::find(&path)
                    .and_then(|c| rosier_media::motion::playable(&path, &c, &crate::dirs::motion_clips(), keep))
            },
            move |this, ix, clip, cx| {
                let p = &mut this.viewer.panes[ix];
                let Some(clip) = clip else { return };
                p.motion_mut().found();
                let Ok((video, rx)) = Video::start(&clip, true, false, p.volume, 1.0, 0.0) else { return };
                video.set_target(p.px_size.0, p.px_size.1);
                video.set_turn(turn);
                p.motion_mut().play(video);
                cx.notify();
                this.viewer.listen_for_pane(ix, cx, rx, |this, ix, msg, cx| {
                    let p = &mut this.viewer.panes[ix];
                    match msg {
                        rosier_media::video::Msg::Frame { image: b, .. } => {
                            if let Some(image) = to_render_image(b) {
                                swap_image(&mut p.motion_mut().frame, image, cx);
                            }
                            cx.notify();
                            true
                        }
                        // Played once: back to the still.
                        _ => {
                            clear_image(p.motion_mut().end(), cx);
                            cx.notify();
                            false
                        }
                    }
                });
            },
        );
    }

    /// Lists the pages of the book `entry`, the `entry_ix`th file, and shows
    /// it in pane `ix`.
    fn read_book(
        &mut self,
        base: &mut crate::app::Base,
        ix: usize,
        entry_ix: EntryIx,
        entry: Entry,
        cx: &mut Context<Rosier>,
    ) {
        let path = entry.path.clone();
        let upto = self.sizes_to_open(base, ix, entry_ix);
        let early = match self.early.take_if(|e| e.is_of(&entry)).map(|e| e.what) {
            Some(EarlyFile::Book(book)) => {
                self.early_page = Some(book.first);
                Some(book.pages)
            }
            _ => None,
        };
        let gate = base.gate("book");
        let work_path = path.clone();
        // The sizes that decide which pages show first, too: pairs
        // made again once they came would move the page on screen.
        self.wait_for_file(
            ix,
            entry.clone(),
            cx,
            cx.background_executor().spawn(gate.hold(async move {
                let listed = match early {
                    Some(rx) => rx.recv().await.ok(),
                    None => None,
                };
                listed.unwrap_or_else(|| rosier_media::book::pages(&work_path)).map(|pages| {
                    let (wide, unread) = rosier_media::book::wide_pages(&work_path, &pages, upto);
                    let comic = rosier_media::book::comic_info(&work_path, pages.first().map(String::as_str));
                    let says = rosier_media::book::says(&work_path, comic.as_ref());
                    (pages, wide, unread, says, comic)
                })
            })),
            move |this, (ix, entry_ix), res, cx| {
                // Written over, it has other pages now. Under its old name it may not have been
                // read.
                let Some(res) = res else {
                    let entry = this.base.lib.entries()[entry_ix].clone();
                    return this.viewer.read_book(&mut this.base, ix, entry_ix, entry, cx);
                };
                let p = &mut this.viewer.panes[ix];
                match res {
                    Ok((pages, wide, unread, says, comic)) => {
                        // As the book has them (not cut in halves).
                        let known = unread.map(|from| wide[..from.min(wide.len())].to_vec());
                        let book = OpenBook::new(entry_ix, pages, wide, says);
                        let pages = book.own_pages().clone();
                        p.show_pages_of(book);
                        if comic.is_some() {
                            p.tell(entry_ix, rosier_media::camera::Info { comic, ..Default::default() });
                        }
                        this.viewer.split_book(&mut this.base, ix);
                        // Same item: keep the generation, show it now.
                        this.open_book(ix, entry_ix);
                        this.show_book(ix, cx);
                        this.read_contents(path.clone(), pages.clone(), cx);
                        if let Some(known) = known {
                            this.read_wide_pages(path, pages, known, cx);
                        }
                    }
                    Err(_) => p.fail(cannot_open(&path)),
                }
                cx.notify();
            },
        );
    }

    /// What the title bar says in the viewer, which is the name of the file in
    /// the chosen pane, and its place when there is more than one. With file names
    /// hidden it is the place alone.
    pub(crate) fn title(&self, base: &Base) -> Option<(String, Option<String>)> {
        if base.screen != Screen::Split {
            return None;
        }
        let p = self.panes.get(self.focused)?;
        let path = base.lib.path(p.current()?)?;
        let n = p.reel.as_ref().map_or_else(|| p.place().1, |playing| playing.reel.len());
        let place = (n > 1).then(|| self.counter(&base.lib, self.focused));
        match base.names().file_name_of(path) {
            Some(name) => Some((name, place)),
            None => Some((place?, None)),
        }
    }
}

impl Rosier {
    /// Shows pane `ix`'s item again, by itself (written over, or its book's
    /// pages grouped anew). It counts as opened in private mode or not as it
    /// was before, whatever the mode is now.
    pub(crate) fn reload_current(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (private, item) = (self.viewer.panes[ix].opened_private, self.viewer.panes[ix].current());
        self.viewer.panes[ix].forget_shown();
        self.load_current(ix, cx);
        // Another item now (a folder's spread starting elsewhere) is one
        // shown in the mode it is now.
        if self.viewer.panes[ix].current() == item {
            self.viewer.panes[ix].seen_in(private);
        }
    }

    /// Shows `panes[ix].items[pos]`, by decoding an image, listing a book's
    /// pages or starting a video.
    pub(crate) fn load_current(&mut self, ix: usize, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.base.test_loads += 1;
        }
        // A note is of the item it came up over.
        if let Some(p) = self.viewer.panes.get_mut(ix) {
            p.drop_note_of_another();
        }
        let view = self.viewer.synced_view(ix);
        let pane = &mut self.viewer.panes[ix];
        scenes::meet_scene(pane, &self.base.lib);
        pane.come_to(pane.current().and_then(|i| self.base.lib.path(i)), self.base.saver.private());
        let video_next =
            pane.current().and_then(|i| self.base.lib.entries().get(i)).is_some_and(|e| e.kind == Kind::Video);
        self.viewer.let_go_of_seek_bar(ix);
        let pane = &mut self.viewer.panes[ix];
        pane.begin_with(pane.current().and_then(|i| self.base.lib.entries().get(i)).cloned().as_ref());
        let images = pane.begin_item(video_next);
        drop_images(images, cx);
        // In sync, it keeps the view it has with the others: when all of
        // them step, none is left to take it from once its picture comes.
        let pane = &mut self.viewer.panes[ix];
        // Back from being set aside, in a column of pictures: scrolled as it
        // was. A place in another file is not this one's.
        let path = pane.current().and_then(|i| self.base.lib.path(i));
        pane.keep_place_in(path);
        if pane.current().and_then(|i| self.base.lib.entries().get(i)).is_some_and(|e| e.kind == Kind::Image)
            && let Some(back) = pane.take_place()
        {
            pane.column_mut().scroll_to(back.scroll);
        }
        if let Some(view) = view.filter(|_| !video_next) {
            pane.set_view(view);
        }
        let pane = &mut self.viewer.panes[ix];
        let Some(entry_ix) = pane.current() else { return };
        let entry = self.base.lib.entries()[entry_ix].clone();
        let opened = self.open_book(ix, entry_ix);
        // After the book view is known, as the pane then goes to the first of the two pictures.
        if self.viewer.show_info {
            self.viewer.read_info(&self.base.lib, ix, cx);
        }
        if !opened {
            self.viewer.read_book(&mut self.base, ix, entry_ix, entry, cx);
            cx.notify();
            return;
        }
        if self.show_book(ix, cx) {
            return;
        }
        match entry.kind {
            Kind::Book => self.viewer.panes[ix].fail(cannot_open(&entry.path)),
            Kind::Image => self.read_picture(ix, entry_ix, entry, cx),
            Kind::Video => self.start_video(ix, entry_ix, entry, cx),
        }
        cx.notify();
    }

    /// Shows the picture `entry`, the `entry_ix`th file, in pane `ix`. One
    /// decoded ahead shows at once, another once it is decoded.
    fn read_picture(&mut self, ix: usize, entry_ix: EntryIx, entry: Entry, cx: &mut Context<Self>) {
        let pane = &mut self.viewer.panes[ix];
        let long = view_long(pane);
        let early = match self.viewer.early.take().filter(|e| e.is_of(&entry)).map(|e| e.what) {
            Some(EarlyFile::Picture(rx)) => Some(rx),
            _ => None,
        };
        if let Some(r) = pane.take_ready(entry_ix, long) {
            self.show_ready(ix, r, cx);
            self.viewer.prefetch(&mut self.base, ix, cx);
        } else {
            let (path, read, read_from) = (entry.path.clone(), entry.path.clone(), entry.clone());
            let gate = self.base.gate_once("picture");
            let background = cx.background_executor().clone();
            let decoded = async move {
                let decoded = gate.hold(async {
                    match early {
                        // Awaited on this thread, as the background workers may all be busy.
                        Some(rx) => rx.recv().await.unwrap_or_else(|e| Err(e.into())),
                        None => background.spawn(async move { decode_ready(&entry, long) }).await,
                    }
                });
                match decoded.await {
                    Ok(ready) => Ok(ready),
                    // Off this thread, as a share that is gone answers after half a minute.
                    Err(_) => Err(background.spawn(async move { Failure::of(&read) }).await),
                }
            };
            self.viewer.wait_for_file(ix, read_from, cx, decoded, move |this, (ix, entry), res, cx| {
                // Written over while it was read, it is read again as it is now.
                let Some(res) = res else { return this.reload_current(ix, cx) };
                match res {
                    Ok(mut r) => {
                        r.entry = Some(entry);
                        // The early picture can be smaller than a
                        // large screen needs: shown now, sharpened.
                        let short = r.long < long;
                        this.show_ready(ix, r, cx);
                        if short && this.viewer.panes[ix].decoded_long < long {
                            this.viewer.panes[ix].expect_long(long);
                            this.viewer.sharpen(&this.base.lib, ix, long, cx);
                        }
                    }
                    Err(failure) => {
                        if this.load_failed(ix, &path, failure, cx) {
                            return;
                        }
                    }
                }
                this.viewer.prefetch(&mut this.base, ix, cx);
                cx.notify();
            });
        }
    }

    /// Plays the video `entry`, the `entry_ix`th file, in pane `ix`.
    fn start_video(&mut self, ix: usize, entry_ix: EntryIx, entry: Entry, cx: &mut Context<Self>) {
        // A pane behind the library (its file went in a rescan) gets its
        // next video paused, as going to the library paused the one before;
        // going back to the player resumes it.
        let hidden = self.base.screen != Screen::Split && self.viewer.pip.is_none();
        let pane = &mut self.viewer.panes[ix];
        let (generation, muted) = (pane.generation, pane.muted);
        let looping = pane.repeats_video();
        let back = pane.back_at.as_ref().map(|b| b.at);
        let start = back.or_else(|| self.base.lib.resume_at(entry_ix)).unwrap_or(0.0);
        let (volume, speed, px_size) = (pane.volume, pane.speed, pane.px_size);
        let started = match pane.reel_mut() {
            Some(playing) => playing.open(&entry, (muted, volume, speed), px_size),
            None => Video::start(&entry.path, muted, looping, volume, speed, start),
        };
        match started {
            Ok((video, rx)) => {
                let of = entry.clone();
                pane.start_video(video, entry, hidden, self.base.lib.loop_of(entry_ix));
                clear_image(pane.seek_preview_mut().image.take().map(|v| v.1), cx);
                jobs::listen(cx, rx, move |this, msg, cx| this.on_video(generation, msg, cx));
                self.viewer.know_a_growing_file(ix, of, cx);
            }
            Err(_) => {
                let path = entry.path;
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
    /// show it, and also for one it came back on from the last session, until the
    /// rescan tells whether it was renamed.
    pub(crate) fn load_failed(&mut self, ix: usize, path: &Path, failure: Failure, cx: &mut Context<Self>) -> bool {
        let Failure { error, gone, folder_gone } = failure;
        if !gone {
            self.viewer.panes[ix].fail(error);
            return false;
        }
        let place = self.viewer.panes[ix].place;
        if self.viewer.came_back_on.remove(&place).is_some_and(|file| file == path) {
            self.viewer.panes[ix].fail(error);
            self.base.rescan(cx);
            return false;
        }
        let lib = &self.base.lib;
        let pane = &mut self.viewer.panes[ix];
        let keep = |k: EntryIx| lib.path(k).is_some_and(|p| p != path && !(folder_gone && p.parent() == path.parent()));
        let kept_before = pane.queue_mut().retain(keep);
        // The library catches up in the background.
        self.base.rescan(cx);
        if self.viewer.panes[ix].items.is_empty() {
            self.viewer.panes[ix].fail(error);
            if self.viewer.panes.iter().all(|p| p.items.is_empty()) {
                self.go_browse(None, cx);
            }
            return true;
        }
        let pane = &mut self.viewer.panes[ix];
        pane.jump(kept_before.min(pane.items.len() - 1));
        pane.forget_shown();
        self.load_current(ix, cx);
        true
    }

    /// Puts a decoded picture on screen in pane `ix`.
    pub(crate) fn show_ready(&mut self, ix: usize, r: Ready, cx: &mut Context<Self>) {
        #[cfg(feature = "devtools")]
        crate::optrace::decoded(self, ix, &r);
        // For packaging/macos/check-open.sh.
        if let Some(path) = r.entry.and_then(|i| self.base.lib.path(i)) {
            log::info!("shows {}", self.base.name_in_log(path));
        }
        let pane = &mut self.viewer.panes[ix];
        // A picture new on screen that says it is a 360° one (a sharper
        // decode of the same picture keeps the mode the user chose).
        let detect =
            pane.shown != r.entry && pane.around.mode.is_none() && pane.book.is_none() && pane.layout.is_none();
        let (sphere, partial) = (r.sphere, r.partial);
        let old = pane.put_up(r);
        // Turned, an animation stays at its frame.
        if pane.turning.is_none() {
            pane.restart_frames();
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
        if let Some(o) = pane.fade_out(fading_out)
            && !gone.iter().any(|i| Arc::ptr_eq(i, &o))
        {
            gone.push(o);
        }
        gone.retain(|o| !pane.retains_image(o));
        drop_images(gone, cx);
        self.viewer.refresh_glass(&self.base.settings, ix, cx);
        // Zoom and pan in sync (Y): the new picture takes the view the other
        // panes show, instead of the fitted view a step starts from.
        if let Some(view) = self.viewer.synced_view(ix) {
            self.viewer.panes[ix].set_view(view);
        }
        // A view kept from the picture before (Z, or sync) may be panned
        // further than this one reaches past the pane, zoomed in or not:
        // keep it in view.
        self.viewer.panes[ix].clamp_pan();
        // A locked, zoomed-in view, a fit that shows more than the pane, or a pane that grew
        // while it was read: decode the new picture as sharp as it is drawn, and cut its
        // full-size part past 8K.
        let sharpening = self.viewer.sharpen_for_size(&mut self.base, ix, cx);
        if self.viewer.panes[ix].zoom > 1.0 || self.viewer.panes[ix].wants_detail() {
            self.viewer.update_detail(&mut self.base, ix, cx);
        }
        // An animation shows its first frame at once; every frame follows.
        if partial && !sharpening {
            let long = self.viewer.panes[ix].decoded_long;
            self.viewer.sharpen(&self.base.lib, ix, long, cx);
        }
        if let Some(mode) = sphere.filter(|_| detect) {
            self.viewer.panes[ix].around_mut().look_in(mode);
            self.viewer.apply_sphere(&mut self.base, ix, cx);
        } else if self.viewer.panes[ix].around.mode.is_some() {
            self.viewer.update_sphere(&mut self.base, ix, cx);
        }
        if !self.viewer.panes[ix].motion.has && self.viewer.panes[ix].around.mode.is_none() {
            self.viewer.start_motion(&mut self.base, ix, cx);
        }
        cx.notify();
    }

    /// Sets how pane `ix`'s picture fills it, from the fit menu. The zoom
    /// starts over from the new fit.
    pub(crate) fn set_fit(&mut self, ix: usize, fit: crate::pane::Fit, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        p.set_fit(fit);
        self.shell.menus.close_pane_menu_if(|_, menu| menu == PaneMenu::Fit);
        // Actual size and fill can show more of a big picture than was
        // decoded: decode again and cut the full-size part as zooming does.
        self.viewer.sharpen_for_size(&mut self.base, ix, cx);
        self.viewer.update_detail(&mut self.base, ix, cx);
        self.viewer.mirror_view(&mut self.base, ix, cx);
        cx.notify();
    }

    /// Turns the picture in pane `ix` by `by`, a number of quarters or `turn::MIRROR` (Ctrl+R, and
    /// Ctrl+Shift+R back).
    ///
    /// The turn is kept in the library database and the file is left as it is.
    /// Its thumbnail is made again turned.
    pub(crate) fn turn_picture(&mut self, ix: usize, by: u8, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let Some(i) = p.current() else { return };
        let Some(entry) = self.base.lib.entries().get(i).filter(|e| e.kind == Kind::Image).cloned() else { return };
        // Only the picture on screen: right after a step, the one before
        // still shows while the next loads. The picture being turned is on
        // screen though it loads again: a quick second press turns it on.
        let turning = p.turning.as_ref() == Some(&entry.path);
        if p.layout.is_some() || p.video.is_some() || !(p.on_screen() || turning) {
            return;
        }
        self.viewer.panes[ix].turned(entry.path.clone());
        let marked = self.base.lib.turn(i, by);
        // Read ahead as its tile was pressed, it has the turn before.
        self.viewer.early.take_if(|e| e.is_of(&entry));
        marked.into_iter().for_each(|m| self.marked(m));
        // Each turn has thumbnails of its own in the cache, so none is deleted.
        // A quarter turn swaps its sides in the justified grid, and what the
        // orientation filter makes of it.
        self.browser.pack_again();
        if self.browser.sifts_shapes() {
            self.reshow();
        }
        drop_images(self.base.pictures.make_again(i), cx);
        // What every pane decoded ahead (another may hold it), and every
        // pane showing it.
        for j in 0..self.viewer.panes.len() {
            let p = &mut self.viewer.panes[j];
            let old = p.clear_ready();
            drop_images(old, cx);
            // A page of its column.
            p.column_mut().aspects.remove(&entry.path);
            p.column_mut().loading.retain(|path| *path != entry.path);
            let mut pages: Vec<_> =
                p.column_mut().pages.extract_if(.., |s| s.path == entry.path).map(|s| s.image).collect();
            pages.retain(|image| !p.retains_image(image));
            drop_images(pages, cx);
            let beside = self.viewer.strip_at(&self.base.lib, j).is_none()
                && self
                    .viewer
                    .pair_versions(&self.base.lib, j)
                    .is_some_and(|pair| pair.iter().any(|e| e.path == entry.path));
            // Shown again as it was opened, in private mode or not.
            if self.viewer.panes[j].current() == Some(i) || beside {
                // Another pane's animation stays at its frame as well.
                if self.viewer.panes[j].current() == Some(i) {
                    self.viewer.panes[j].turned(entry.path.clone());
                }
                self.reload_current(j, cx);
            } else if self.viewer.strip_at(&self.base.lib, j).is_some() {
                self.viewer.fill_strip(&mut self.base, j, cx);
            }
        }
        cx.notify();
    }
}

impl crate::viewer::Viewer {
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
}

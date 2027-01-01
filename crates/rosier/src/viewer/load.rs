//! What a pane shows, which is decoding the picture (or the pages of a book view) and keeping
//! the next one ready.

use crate::both::Marker;
use crate::library::Library;
use crate::viewer::Viewer;
use crate::viewer::jobs_on_a_pane::{Opener, Sight};
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui::Context;

use super::decode::decode_ready;
use super::early::{Early, EarlyFile};
use super::scenes;
use super::work::{listen_for, run_for, wait_for_file};
use crate::app::{PaneMenu, Rosier};
use crate::entries::EntryIx;
use crate::i18n;
use crate::jobs;
use crate::open_book::OpenBook;
use crate::pane::FADE;
use crate::pane::{Pane, PaneError, Ready};
use crate::render_images::to_render_image;
use rosier_media::media::{Entry, Kind};
use rosier_media::video::Video;

/// Why `path` cannot be shown, as said under "Can't open this file". It asks the disk, which may
/// take half a minute for a share that is gone, so it belongs in the background.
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

    /// Asks the disk about `path` in the background, as a share that is gone answers after half a
    /// minute.
    pub(super) fn ask(path: PathBuf, cx: &Context<Rosier>) -> impl Future<Output = Self> + use<> {
        let gate = crate::probe::gate("failure");
        let background = cx.background_executor().clone();
        gate.hold(async move { background.spawn(async move { Self::of(&path) }).await })
    }
}

/// How long a step by hand shows where it landed.
pub(crate) const NOTE_TIME: std::time::Duration = std::time::Duration::from_millis(1500);

/// Long side to decode a picture at for pane `p`, which is that of the pane in
/// pixels.
pub(crate) fn view_long(p: &Pane) -> u32 {
    p.view.px_size.0.max(p.view.px_size.1).max(256)
}

/// Long side to decode each of `n` pages of a book view at. A page of a spread
/// needs the pane's height, or its share of the width.
pub(crate) fn page_long(p: &Pane, n: usize) -> u32 {
    let (w, h) = p.view.px_size;
    h.max(w / n.max(1) as u32).max(256)
}

/// How long a pressed picture is held for a click that does not come (a drag).
pub(crate) const PRESS_HELD: std::time::Duration = std::time::Duration::from_secs(1);

impl Viewer {
    /// Lets go of pictures that finished fading out.
    pub(crate) fn end_fades(&mut self, cx: &mut Context<Rosier>) {
        for p in self.panes.iter_mut() {
            // Its sharp picture goes with the next frame, and may have kept
            // another from being made.
            if p.end_fade(FADE) {
                cx.notify();
            }
        }
    }
}

impl Viewer {
    /// Starts decoding the picture at `i`, which the mouse button went down on in
    /// the library. Most of a click is over by the time the button is let go.
    pub(crate) fn press_picture(&mut self, lib: &Library, i: EntryIx, cx: &mut Context<Rosier>) {
        let ix = self.picking_for.unwrap_or(self.panes.focused).min(self.panes.len() - 1);
        let (Some(entry), Some(pane)) = (lib.entries().get(i), self.panes.get(ix)) else { return };
        // The one given on the command line waits for the library to be read.
        if entry.kind != Kind::Image
            || pane.ahead.is_ready(i)
            || self.early.as_ref().is_some_and(|e| e.pressed.is_none())
        {
            return;
        }
        // Read as pages, it is decoded with the one beside it.
        if pane.reading.folder_layout.is_some() || entry.path.parent().is_some_and(|d| lib.kept.layout_of(d).is_some())
        {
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
        p.screen_mut().toggle_gray(of);
        cx.notify();
    }
}

impl Viewer {
    /// Shows a note over pane `ix` for a moment. It says that a step went
    /// round, or what `note_key` puts there (see `note_over`).
    pub(crate) fn note(&mut self, ix: usize, round_to_first: Option<bool>, cx: &mut Context<Rosier>) {
        let at = Instant::now();
        self.panes[ix].put_note(at, round_to_first);
        jobs::later(cx, NOTE_TIME, move |this, cx| {
            // Found by its note: the pane may have moved (see `set_split`).
            if let Some(p) = this.viewer.panes.iter_mut().find(|p| p.notes.note.is_some_and(|note| note.at == at)) {
                p.notes_mut().end_note();
                cx.notify();
            }
        });
        cx.notify();
    }

    /// Shows what a key just did ("1.5×", "Volume 60", a subtitle's name) over
    /// pane `ix`, where a note goes and for as long.
    pub(crate) fn note_key(&mut self, ix: usize, text: String, cx: &mut Context<Rosier>) {
        self.note(ix, None, cx);
        self.panes[ix].notes_mut().say(text);
    }
}

impl Viewer {
    /// What the title bar says in the viewer, which is the name of the file in
    /// the chosen pane, and its place when there is more than one. With file names
    /// hidden it is the place alone.
    pub(crate) fn title(
        &self,
        lib: &Library,
        settings: &crate::prefs::Settings,
        nav: &crate::navigation::Navigation,
    ) -> Option<(String, Option<String>)> {
        if !nav.in_player() {
            return None;
        }
        let p = self.panes.get(self.panes.focused)?;
        let path = lib.path(p.current()?)?;
        let n = p.play.reel.as_ref().map_or_else(|| p.place().1, |playing| playing.reel.len());
        let place = (n > 1).then(|| self.panes[self.panes.focused].pages(lib).counter());
        match (crate::names::Names { lib, settings }).file_name_of(path) {
            Some(name) => Some((name, place)),
            None => Some((place?, None)),
        }
    }
}

impl Viewer {
    /// The note over pane `ix` while it shows. It is what a key just did, or
    /// "Back to the first" (or "To the last") when a step went round.
    pub(crate) fn note_over(&self, ix: usize) -> Option<String> {
        let p = &self.panes[ix];
        let note = p.notes.note?;
        if let Some((key_at, text)) = &p.notes.key_note
            && *key_at == note.at
        {
            return Some(text.clone());
        }
        // Moved on since, it is no longer there.
        note.round_to_first
            .filter(|_| note.over == (p.current(), p.reading.page))
            .map(|first| i18n::t(if first { "pane.wrapped_first" } else { "pane.wrapped_last" }).to_string())
    }
}

impl Sight<'_> {
    /// Sets how the pane's picture fills it, from the fit menu. The zoom
    /// starts over from the new fit.
    pub(crate) fn set_fit(&mut self, fit: crate::pane::Fit, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        p.view_mut().set_fit(fit);
        self.viewer.controls.close_menu_if(|_, menu| menu == PaneMenu::Fit);
        // Actual size and fill can show more of a big picture than was
        // decoded: decode again and cut the full-size part as zooming does.
        self.sharpen_for_size(cx);
        self.update_detail(cx);
        self.mirror_view(cx);
        cx.notify();
    }
}

impl Opener<'_> {
    /// Looks for the motion of the pane's picture in the background and,
    /// for a motion photo, plays it once over the still (muted).
    pub(crate) fn start_motion(&mut self, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get(self.ix) else { return };
        let Some(i) = p.current() else { return };
        let entry = &self.lib.entries()[i];
        if entry.kind != Kind::Image || p.reading.layout.is_some() {
            return;
        }
        let path = entry.path.clone();
        let turn = rosier_media::turn::of(&path);
        let private = self.record.private();
        let keep = private.leaves(private.origin(), p.opened_private, self.lib, &path).is_some();
        run_for(
            &self.viewer.panes[self.ix],
            cx,
            async move {
                rosier_media::motion::find(&path)
                    .and_then(|c| rosier_media::motion::playable(&path, &c, &crate::dirs::motion_clips(), keep))
            },
            move |this, ix, clip, cx| {
                let p = &mut this.viewer.panes[ix];
                let Some(clip) = clip else { return };
                p.motion_mut().has = true;
                // Asked for twice while it was looked for, it plays once.
                if p.motion.video.is_some() {
                    return;
                }
                let Ok((video, rx)) = Video::start(&clip, true, false, p.play.volume, 1.0, 0.0) else { return };
                video.set_target(p.view.px_size.0, p.view.px_size.1);
                video.set_turn(turn);
                p.motion_mut().video = Some(video);
                cx.notify();
                listen_for(&this.viewer.panes[ix], cx, rx, |this, ix, msg, cx| {
                    let p = &mut this.viewer.panes[ix];
                    match msg {
                        rosier_media::video::Msg::Frame { image: b, .. } => {
                            if let Some(image) = to_render_image(b) {
                                p.motion_mut().frame = Some(image);
                            }
                            cx.notify();
                            true
                        }
                        // Played once: back to the still.
                        _ => {
                            p.motion_mut().end();
                            cx.notify();
                            false
                        }
                    }
                });
            },
        );
    }

    /// Lists the pages of the book `entry`, the `entry_ix`th file, and shows
    /// it in the pane.
    fn read_book(&mut self, entry_ix: EntryIx, entry: Entry, cx: &mut Context<Rosier>) {
        let path = entry.path.clone();
        let upto = self.viewer.sizes_to_open(self.lib, self.settings, self.ix, entry_ix);
        let early = match self.viewer.early.take_if(|e| e.is_of(&entry)).map(|e| e.what) {
            Some(EarlyFile::Book(book)) => {
                self.viewer.early_page = Some(book.first);
                Some(book.pages)
            }
            _ => None,
        };
        let gate = crate::probe::gate("book");
        let work_path = path.clone();
        // The sizes that decide which pages show first, too: pairs
        // made again once they came would move the page on screen.
        wait_for_file(
            &self.viewer.panes[self.ix],
            entry,
            cx,
            cx.background_executor().spawn(gate.hold(async move {
                let listed = match early {
                    Some(rx) => rx.recv().await.ok(),
                    None => None,
                };
                listed
                    .unwrap_or_else(|| rosier_media::book::pages(&work_path))
                    .map(|pages| {
                        let (wide, unread) = rosier_media::book::wide_pages(&work_path, &pages, upto);
                        let comic = rosier_media::book::comic_info(&work_path, pages.first().map(String::as_str));
                        let says = rosier_media::book::says(&work_path, comic.as_ref());
                        (pages, wide, unread, says, comic)
                    })
                    .map_err(|_| cannot_open(&work_path))
            })),
            move |this, (ix, entry_ix), res, cx| {
                // Written over, it has other pages now. Under its old name it may not have been
                // read.
                let Some(res) = res else {
                    let entry = this.base.lib.entries()[entry_ix].clone();
                    return this
                        .viewer
                        .opener_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .read_book(entry_ix, entry, cx);
                };
                let p = &mut this.viewer.panes[ix];
                match res {
                    Ok((pages, wide, unread, says, comic)) => {
                        // As the book has them (not cut in halves).
                        let known = unread.map(|from| wide[..from.min(wide.len())].to_vec());
                        let book = OpenBook::new(entry_ix, pages, wide, says);
                        let pages = book.own_pages().clone();
                        p.reading_mut().show_pages_of(book);
                        if comic.is_some() {
                            p.tell(entry_ix, rosier_media::camera::Info { comic, ..Default::default() });
                        }
                        this.viewer
                            .reader_of(
                                &mut this.base.lib,
                                &this.base.settings,
                                &mut this.base.record,
                                &this.base.nav,
                                &mut this.base.ingest,
                                &this.base.home,
                                &mut this.base.window,
                                &mut this.base.tagging,
                                ix,
                            )
                            .split();
                        // Same item: keep the generation, show it now.
                        this.viewer
                            .reader_of(
                                &mut this.base.lib,
                                &this.base.settings,
                                &mut this.base.record,
                                &this.base.nav,
                                &mut this.base.ingest,
                                &this.base.home,
                                &mut this.base.window,
                                &mut this.base.tagging,
                                ix,
                            )
                            .open(entry_ix);
                        this.viewer
                            .reader_of(
                                &mut this.base.lib,
                                &this.base.settings,
                                &mut this.base.record,
                                &this.base.nav,
                                &mut this.base.ingest,
                                &this.base.home,
                                &mut this.base.window,
                                &mut this.base.tagging,
                                ix,
                            )
                            .show(cx);
                        super::pages::read_contents(path.clone(), pages.clone(), cx);
                        if let Some(known) = known {
                            super::pages::read_wide_pages(path, pages, known, cx);
                        }
                    }
                    Err(why) => p.notes_mut().fail(why),
                }
                cx.notify();
            },
        );
    }

    /// Shows the picture `entry`, the `entry_ix`th file, in the pane. One
    /// decoded ahead shows at once, another once it is decoded.
    fn read_picture(&mut self, entry_ix: EntryIx, entry: Entry, cx: &mut Context<Rosier>) {
        let pane = &mut self.viewer.panes[self.ix];
        let long = view_long(pane);
        let early = match self.viewer.early.take().filter(|e| e.is_of(&entry)).map(|e| e.what) {
            Some(EarlyFile::Picture(rx)) => Some(rx),
            _ => None,
        };
        if let Some(r) = pane.ahead_mut().take_ready(entry_ix, long) {
            self.show_ready(r, cx);
            self.viewer
                .stepper_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .prefetch(cx);
        } else {
            let (path, read, read_from) = (entry.path.clone(), entry.path.clone(), entry.clone());
            let gate = crate::probe::gate("picture");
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
            wait_for_file(&self.viewer.panes[self.ix], read_from, cx, decoded, move |this, (ix, entry), res, cx| {
                // Written over while it was read, it is read again as it is now.
                let Some(res) = res else {
                    return this
                        .viewer
                        .opener_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .reload(cx);
                };
                match res {
                    Ok(mut r) => {
                        r.entry = Some(entry);
                        // The early picture can be smaller than a
                        // large screen needs: shown now, sharpened.
                        let short = r.long < long;
                        this.viewer
                            .opener_of(
                                &mut this.base.lib,
                                &this.base.settings,
                                &mut this.base.record,
                                &this.base.nav,
                                &mut this.base.ingest,
                                &this.base.home,
                                &mut this.base.window,
                                &mut this.base.tagging,
                                ix,
                            )
                            .show_ready(r, cx);
                        if short && this.viewer.panes[ix].screen.decoded_long < long {
                            this.viewer.panes[ix].screen_mut().expect_long(long);
                            this.viewer.sharpen(&this.base.lib, ix, long, cx);
                        }
                    }
                    Err(failure) => {
                        if this
                            .viewer
                            .opener_of(
                                &mut this.base.lib,
                                &this.base.settings,
                                &mut this.base.record,
                                &this.base.nav,
                                &mut this.base.ingest,
                                &this.base.home,
                                &mut this.base.window,
                                &mut this.base.tagging,
                                ix,
                            )
                            .failed(&path, failure, cx)
                        {
                            return;
                        }
                    }
                }
                this.viewer
                    .stepper_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        ix,
                    )
                    .prefetch(cx);
                cx.notify();
            });
        }
    }

    /// Puts a decoded picture on screen in the pane.
    pub(crate) fn show_ready(&mut self, r: Ready, cx: &mut Context<Rosier>) {
        #[cfg(feature = "devtools")]
        crate::optrace::decoded(self.viewer, self.lib, self.ix, &r);
        // For packaging/macos/check-open.sh.
        if let Some(path) = r.entry.and_then(|i| self.lib.path(i)) {
            log::info!("shows {}", crate::ingest::name_in_log(self.record.private(), self.lib, path));
        }
        let pane = &mut self.viewer.panes[self.ix];
        // A picture new on screen that says it is a 360° one (a sharper
        // decode of the same picture keeps the mode the user chose).
        let detect = pane.screen.shown != r.entry
            && pane.around.mode.is_none()
            && pane.reading.book.is_none()
            && pane.reading.layout.is_none();
        let (sphere, partial) = (r.sphere, r.partial);
        // Only a slideshow fades; a picture the user steps to shows at once.
        let fades = self.viewer.fade && pane.view.zoom <= 1.0 && pane.reading.auto_step;
        pane.put_up(r, fades);
        // Turned, an animation stays at its frame.
        if pane.turning.is_none() {
            pane.screen_mut().restart_frames();
        }
        self.viewer.refresh_glass(self.settings, self.ix, cx);
        // Zoom and pan in sync (Y): the new picture takes the view the other
        // panes show, instead of the fitted view a step starts from.
        if let Some(view) = self.viewer.panes.synced_view(self.ix) {
            self.pane().view_mut().set(view);
        }
        // A view kept from the picture before (Z, or sync) may be panned
        // further than this one reaches past the pane, zoomed in or not:
        // keep it in view.
        self.pane().view_mut().clamp_pan();
        // A locked, zoomed-in view, a fit that shows more than the pane, or a pane that grew
        // while it was read: decode the new picture as sharp as it is drawn, and cut its
        // full-size part past 8K.
        let sharpening = self
            .viewer
            .sight_of(
                self.lib,
                self.settings,
                self.record,
                self.nav,
                self.ingest,
                self.home,
                self.window,
                self.tagging,
                self.ix,
            )
            .sharpen_for_size(cx);
        if self.viewer.panes[self.ix].view.zoom > 1.0 || self.viewer.panes[self.ix].wants_detail() {
            self.viewer
                .sight_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .update_detail(cx);
        }
        // An animation shows its first frame at once; every frame follows.
        if partial && !sharpening {
            let long = self.viewer.panes[self.ix].screen.decoded_long;
            self.viewer.sharpen(self.lib, self.ix, long, cx);
        }
        if let Some(mode) = sphere.filter(|_| detect) {
            self.pane().around_mut().mode = Some(mode);
            self.viewer
                .sight_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .apply_sphere(cx);
        } else if self.viewer.panes[self.ix].around.mode.is_some() {
            self.viewer
                .sight_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .update_sphere(cx);
        }
        if !self.viewer.panes[self.ix].motion.has && self.viewer.panes[self.ix].around.mode.is_none() {
            self.start_motion(cx);
        }
        cx.notify();
    }

    /// Shows the pane's item again, by itself (written over, or its book's
    /// pages grouped anew). It counts as opened in private mode or not as it
    /// was before, whatever the mode is now.
    pub(crate) fn reload(&mut self, cx: &mut Context<Rosier>) {
        let (private, item) = (self.viewer.panes[self.ix].opened_private, self.viewer.panes[self.ix].current());
        self.pane().screen_mut().forget_shown();
        self.load(cx);
        // Another item now (a folder's spread starting elsewhere) is one
        // shown in the mode it is now.
        if self.viewer.panes[self.ix].current() == item {
            self.pane().seen_in(private);
        }
    }

    /// Shows `panes[ix].items[pos]`, by decoding an image, listing a book's
    /// pages or starting a video.
    pub(crate) fn load(&mut self, cx: &mut Context<Rosier>) {
        crate::probe::count(crate::probe::Count::Loads);
        // A note is of the item it came up over.
        if let Some(p) = self.viewer.panes.get_mut(self.ix) {
            p.drop_note_of_another();
        }
        let synced = self.viewer.panes.synced_view(self.ix);
        self.viewer.controls.let_go_of_seek_bar(self.ix);
        let pane = &mut self.viewer.panes[self.ix];
        scenes::meet_scene(pane, self.lib);
        let ix = pane.current();
        let item = ix.and_then(|i| self.lib.entries().get(i));
        pane.begin_item(crate::pane::Starting { item, private: self.record.private().on(), synced });
        let Some(entry_ix) = ix else { return };
        let entry = self.lib.entries()[entry_ix].clone();
        let opened = self
            .viewer
            .reader_of(
                self.lib,
                self.settings,
                self.record,
                self.nav,
                self.ingest,
                self.home,
                self.window,
                self.tagging,
                self.ix,
            )
            .open(entry_ix);
        // After the book view is known, as the pane then goes to the first of the two pictures.
        if self.viewer.details.show_info {
            self.viewer.details.read_info(&self.viewer.panes[self.ix], self.lib, cx);
        }
        if !opened {
            self.read_book(entry_ix, entry, cx);
            cx.notify();
            return;
        }
        if self
            .viewer
            .reader_of(
                self.lib,
                self.settings,
                self.record,
                self.nav,
                self.ingest,
                self.home,
                self.window,
                self.tagging,
                self.ix,
            )
            .show(cx)
        {
            return;
        }
        match entry.kind {
            Kind::Book => {
                let why = async move { cannot_open(&entry.path) };
                run_for(&self.viewer.panes[self.ix], cx, why, |this, ix, why, cx| {
                    this.viewer.panes[ix].notes_mut().fail(why);
                    cx.notify();
                });
            }
            Kind::Image => self.read_picture(entry_ix, entry, cx),
            Kind::Video => self.start_video(entry_ix, entry, cx),
        }
        cx.notify();
    }

    /// Plays the video `entry`, the `entry_ix`th file, in the pane.
    fn start_video(&mut self, entry_ix: EntryIx, entry: Entry, cx: &mut Context<Rosier>) {
        // A pane behind the library (its file went in a rescan) gets its
        // next video paused, as going to the library paused the one before;
        // going back to the player resumes it.
        let hidden = !self.viewer.panes_show(self.nav);
        let pane = &mut self.viewer.panes[self.ix];
        let (generation, muted) = (pane.generation, pane.play.muted);
        let looping = pane.repeats_video();
        let back = pane.reading.back_at.as_ref().map(|b| b.at);
        let start = back.or_else(|| self.lib.resume_at(entry_ix)).unwrap_or(0.0);
        let (volume, speed, px_size) = (pane.play.volume, pane.play.speed, pane.view.px_size);
        let started = match pane.play_mut().reel_mut() {
            Some(playing) => playing.open(&entry, (muted, volume, speed), px_size),
            None => Video::start(&entry.path, muted, looping, volume, speed, start),
        };
        match started {
            Ok((video, rx)) => {
                let of = entry.clone();
                pane.start_video(video, entry, hidden, self.lib.loop_of(entry_ix));
                pane.play_mut().seek_preview_mut().image = None;
                jobs::listen(cx, rx, move |this, msg, cx| {
                    this.viewer.on_video(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        &mut this.base.input,
                        generation,
                        msg,
                        cx,
                    )
                });
                self.viewer
                    .follower_of(
                        self.lib,
                        self.settings,
                        self.record,
                        self.nav,
                        self.ingest,
                        self.home,
                        self.window,
                        self.tagging,
                        self.ix,
                    )
                    .know_a_growing_file(of, cx);
            }
            Err(_) => {
                let path = entry.path.clone();
                let why = Failure::ask(path.clone(), cx);
                wait_for_file(&self.viewer.panes[self.ix], entry, cx, why, move |this, (ix, _), why, cx| {
                    let Some(why) = why else {
                        return this
                            .viewer
                            .opener_of(
                                &mut this.base.lib,
                                &this.base.settings,
                                &mut this.base.record,
                                &this.base.nav,
                                &mut this.base.ingest,
                                &this.base.home,
                                &mut this.base.window,
                                &mut this.base.tagging,
                                ix,
                            )
                            .reload(cx);
                    };
                    this.viewer
                        .opener_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .failed(&path, why, cx);
                    cx.notify();
                });
            }
        }
    }

    /// Handles the pane not being able to show `path`. Returns whether the
    /// pane moved on (or the library opened).
    ///
    /// A file gone from disk (moved or deleted since the last scan) leaves the
    /// pane's list, with the rest of its folder if that went too, and the next
    /// file shows at once instead of after a rescan. With nothing left in any
    /// pane the library opens. For a file still there the pane says it cannot
    /// show it, and also for one it came back on from the last session, until the
    /// rescan tells whether it was renamed.
    pub(crate) fn failed(&mut self, path: &Path, failure: Failure, cx: &mut Context<Rosier>) -> bool {
        let Failure { error, gone, folder_gone } = failure;
        if !gone {
            self.pane().notes_mut().fail(error);
            return false;
        }
        let place = self.viewer.panes[self.ix].place;
        if self.viewer.came_back.files.remove(&place).is_some_and(|file| file == path) {
            self.pane().notes_mut().fail(error);
            self.ingest.rescan(self.lib, self.record, self.home, cx);
            return false;
        }
        let lib = &self.lib;
        let pane = &mut self.viewer.panes[self.ix];
        let keep = |k: EntryIx| lib.path(k).is_some_and(|p| p != path && !(folder_gone && p.parent() == path.parent()));
        let kept_before = pane.list_mut().queue_mut().retain(keep);
        // The library catches up in the background.
        self.ingest.rescan(self.lib, self.record, self.home, cx);
        if self.viewer.panes[self.ix].items.is_empty() {
            self.pane().notes_mut().fail(error);
            // After the caller is done, which may still set up what it opened.
            jobs::next(cx, |this, cx| {
                if this.viewer.panes.iter().all(|p| p.items.is_empty()) {
                    this.screens().browse(None, cx);
                }
            });
            return true;
        }
        let pane = &mut self.viewer.panes[self.ix];
        pane.jump(kept_before.min(pane.items.len() - 1));
        pane.screen_mut().forget_shown();
        self.load(cx);
        true
    }
}

impl Marker<'_> {
    /// Turns the picture in pane `ix` by `by`, a number of quarters or `turn::MIRROR` (Ctrl+R, and
    /// Ctrl+Shift+R back).
    ///
    /// The turn is kept in the library database and the file is left as it is.
    /// Its thumbnail is made again turned.
    pub(crate) fn turn(&mut self, ix: usize, by: u8, cx: &mut Context<Rosier>) {
        let target = self.viewer.panes.pages(&self.base.lib, ix).and_then(|p| p.turn_target());
        let Some((i, entry)) = target.and_then(|i| Some((i, self.base.lib.entries().get(i)?.clone()))) else { return };
        self.viewer.panes[ix].turned(entry.path);
        let marked = self.base.lib.turn(i, by);
        self.base.keep(marked);
        self.show_turned(i, cx);
    }

    /// Shows the picture at `i` with the turn it has now, in the grid and in the panes.
    pub(crate) fn show_turned(&mut self, i: EntryIx, cx: &mut Context<Rosier>) {
        let Some(entry) = self.base.lib.entries().get(i).cloned() else { return };
        // Read ahead as its tile was pressed, it has the turn before.
        self.viewer.early.take_if(|e| e.is_of(&entry));
        // Each turn has thumbnails of its own in the cache, so none is deleted.
        // A quarter turn swaps its sides in the justified grid, and what the
        // orientation filter makes of it.
        self.browser.grid.pack_again();
        if self.browser.listing().sifts_shapes() {
            self.browser.reshow(&self.base.lib, &self.base.settings, &mut self.base.record, &mut self.base.tagging);
        }
        self.base.pictures.make_again(i);
        // What every pane decoded ahead (another may hold it), and every
        // pane showing it.
        for j in 0..self.viewer.panes.len() {
            let p = &mut self.viewer.panes[j];
            p.ahead_mut().clear();
            // A page of its column.
            p.reading_mut().column_mut().aspects.remove(&entry.path);
            p.reading_mut().column_mut().loading.retain(|path| *path != entry.path);
            p.reading_mut().column_mut().pages.retain(|s| s.path != entry.path);
            let beside = !self.viewer.panes.in_column(&self.base.lib, j)
                && self.viewer.panes[j]
                    .pages(&self.base.lib)
                    .pair_versions()
                    .is_some_and(|pair| pair.iter().any(|e| e.path == entry.path));
            // Shown again as it was opened, in private mode or not.
            if self.viewer.panes[j].current() == Some(i) || beside {
                // Another pane's animation stays at its frame as well.
                if self.viewer.panes[j].current() == Some(i) {
                    self.viewer.panes[j].turned(entry.path.clone());
                }
                self.viewer
                    .opener_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        j,
                    )
                    .reload(cx);
            } else if self.viewer.panes.in_column(&self.base.lib, j) {
                self.viewer
                    .strip_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        j,
                    )
                    .fill(cx);
            }
        }
        cx.notify();
    }
}

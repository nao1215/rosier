//! What the viewer has a pane take in or let go of, a field or two at a time.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, RenderImage};

use super::{BackAt, Crisp, Pane, PaneError, PaneSource, Tones};
use crate::entries::EntryIx;
use crate::reel::Playing;
use crate::render_images::swap_image;

impl Pane {
    /// Puts `image` up in place of the frame there.
    pub fn swap_frame<T: 'static>(&mut self, image: Arc<RenderImage>, cx: &mut Context<T>) {
        swap_image(&mut self.state.frame, image, cx);
    }

    /// Puts `image` under the glass controls.
    pub fn swap_glass<T: 'static>(&mut self, image: Arc<RenderImage>, cx: &mut Context<T>) {
        swap_image(&mut self.state.glass, image, cx);
    }

    /// Fades `from` out from its moment on, or nothing. Returns what still did.
    pub fn fade_out(&mut self, from: Option<(Arc<RenderImage>, Instant)>) -> Option<Arc<RenderImage>> {
        std::mem::replace(&mut self.state.fade_from, from).map(|(image, _)| image)
    }

    /// The picture that faded out, once `over` says so of when it began.
    pub fn take_faded(&mut self, over: impl Fn(Instant) -> bool) -> Option<Arc<RenderImage>> {
        self.state.fade_from.take_if(|(_, at)| over(*at)).map(|(image, _)| image)
    }

    /// Starts an animation at its first frame.
    pub fn restart_frames(&mut self) {
        self.state.frames.restart();
    }

    /// Lets go of the sharp pictures `goes` picks.
    pub fn drop_crisps(&mut self, goes: impl FnMut(&mut Crisp) -> bool) -> Vec<Arc<RenderImage>> {
        self.state.crisps.extract_if(.., goes).filter_map(|c| c.image).collect()
    }

    /// Takes a sharp picture in place of those of the same one, which are returned.
    pub fn take_crisp(&mut self, crisp: Crisp) -> Vec<Arc<RenderImage>> {
        let old = self.drop_crisps(|c| c.of == crisp.of);
        self.state.crisps.push(crisp);
        old
    }

    /// Takes the tones of the picture on screen, and returns those before.
    pub fn take_tones(&mut self, tones: Tones) -> Option<Tones> {
        self.state.tones.replace(tones)
    }

    /// Says why nothing shows.
    pub fn says(&mut self, error: PaneError) {
        self.state.error = Some(error);
    }

    /// Takes the note down unless it came up over the item there now.
    pub fn drop_note_of_another(&mut self) {
        let current = self.current();
        self.state.note.take_if(|note| note.over.0 != current);
    }

    /// Forgets the place to come back to unless it is one in `file`.
    pub fn keep_place_in(&mut self, file: Option<&Path>) {
        self.state.back_at.take_if(|b| file != Some(b.path.as_path()));
    }

    pub fn take_place(&mut self) -> Option<BackAt> {
        self.state.back_at.take()
    }

    /// Follows the file the pane comes back to, which has the name `path` now.
    pub fn place_is_in(&mut self, path: &Path) {
        if let Some(back) = &mut self.state.back_at {
            back.path = path.to_path_buf();
        }
    }

    /// Follows the file that plays, which has the name of `now`.
    pub fn video_is_of(&mut self, now: &rosier_media::media::Entry) {
        if let Some(was) = &mut self.state.video_of
            && was.id == now.id
            && was.same_version(now)
        {
            was.path.clone_from(&now.path);
        }
    }

    /// Follows the folder whose files it goes through, as `now` says what it is called.
    pub fn folder_renamed(&mut self, now: impl Fn(&Path) -> Option<std::path::PathBuf>) {
        if let Some(PaneSource::Folder(dir)) = &mut self.state.source
            && let Some(now) = now(dir)
        {
            *dir = now;
        }
    }

    /// The A and B marks of a loop that is off, for `fits` to say whether they still do.
    pub fn take_loop(&mut self, fits: impl Fn((f64, f64)) -> bool) -> Option<(f64, f64)> {
        self.state.ab_off.take().filter(|ab| fits(*ab))
    }

    /// Forgets those marks.
    pub fn forget_loop(&mut self) {
        self.state.ab_off = None;
    }

    /// Reads its book in `layout`, and returns the one before.
    pub fn read_in(&mut self, layout: rosier_media::book::Layout) -> Option<rosier_media::book::Layout> {
        self.state.layout.replace(layout)
    }

    /// Takes the scenes it plays, for the caller to change and give back.
    pub fn take_reel(&mut self) -> Option<Playing> {
        self.state.reel.take()
    }

    /// Whether the last step from one book to another went round the list, told once.
    pub fn take_went_round(&mut self) -> Option<bool> {
        self.state.went_round.take()
    }

    /// Has the place in a video or book noted from where the pane comes back to, once it moved on.
    pub fn quiet_at_place(&mut self) {
        let at = self.state.back_at.as_ref().map(|b| b.at);
        self.state.noted.quiet(at);
    }

    /// Has the place in the video noted once it moved on from where it is.
    pub fn quiet_here(&mut self) {
        let at = self.state.video.as_ref().map(|v| v.status().0);
        self.state.noted.quiet(at);
    }

    /// Has the scenes be at the video `item`.
    pub fn meet_in_reel(&mut self, item: i64) {
        let at = self.state.back_at.as_ref().map(|b| b.at);
        if let Some(playing) = &mut self.state.reel {
            playing.meet(item, at);
        }
    }

    /// Turns the view of a 360° picture by as much as the pointer moved.
    pub fn turn_view(&mut self, dx: f32, dy: f32) {
        let w = self.state.rect.2;
        self.state.around.view.drag(dx, dy, w);
    }

    /// Keeps that view within what the picture covers.
    pub fn keep_view_in(&mut self, cover: rosier_media::sphere::Cover) {
        let (w, h) = (self.state.rect.2, self.state.rect.3);
        self.state.around.view.keep_in(cover, w, h);
    }

    /// Has `image` wait for the frame before it to be drawn.
    pub fn frame_waits(&mut self, image: Arc<RenderImage>) {
        self.state.next_frame.wait(self.state.generation, image);
    }

    /// Whether the item is `i`, or its book.
    pub fn is_of(&self, i: EntryIx) -> bool {
        self.current() == Some(i) || self.book.as_ref().is_some_and(|b| b.entry == i)
    }

    /// What the traces of the devtools build note.
    #[cfg(feature = "devtools")]
    pub fn trace_mut(&mut self) -> &mut crate::optrace::PaneTrace {
        &mut self.state.trace
    }

    #[cfg(test)]
    pub fn state_mut(&mut self) -> &mut super::State {
        &mut self.state
    }
}

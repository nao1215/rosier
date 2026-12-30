//! What the viewer has a pane take in or let go of, a field or two at a time.

use std::sync::Arc;

use gpui::RenderImage;

use super::{Crisp, Pane, Tones};
use crate::entries::EntryIx;

impl Pane {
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

    /// Takes the note down unless it came up over the item there now.
    pub fn drop_note_of_another(&mut self) {
        let current = self.current();
        self.state.notes.s.note.take_if(|note| note.over.0 != current);
    }

    /// Has the place in the video noted once it moved on from where it is.
    pub fn quiet_here(&mut self) {
        let at = self.state.play.s.video.as_ref().map(|v| v.status().0);
        self.state.reading.s.noted.quiet_at = at;
    }

    /// Has the scenes be at the video `item`.
    pub fn meet_in_reel(&mut self, item: i64) {
        let at = self.state.reading.s.back_at.as_ref().map(|b| b.at);
        if let Some(playing) = &mut self.state.play.s.reel {
            playing.meet(item, at);
        }
    }

    /// Turns the view of a 360° picture by as much as the pointer moved.
    pub fn turn_view(&mut self, dx: f32, dy: f32) {
        let w = self.state.view.s.rect.2;
        self.state.around.view.drag(dx, dy, w);
    }

    /// Keeps that view within what the picture covers.
    pub fn keep_view_in(&mut self, cover: rosier_media::sphere::Cover) {
        let (w, h) = (self.state.view.s.rect.2, self.state.view.s.rect.3);
        self.state.around.view.keep_in(cover, w, h);
    }

    /// Has `image` wait for the frame before it to be drawn.
    pub fn frame_waits(&mut self, image: Arc<RenderImage>) {
        self.state.screen.s.next_frame.wait(self.state.generation, image);
    }

    /// Whether the item is `i`, or its book.
    pub fn is_of(&self, i: EntryIx) -> bool {
        self.current() == Some(i) || self.reading.book.as_ref().is_some_and(|b| b.entry == i)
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

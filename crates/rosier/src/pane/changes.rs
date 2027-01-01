//! What the viewer has a pane take in or let go of, a field or two at a time.

use super::Pane;
use crate::entries::EntryIx;
use crate::render_images::Drawable;

impl Pane {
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

    /// Puts the next frame of the video up, or has it wait while the one before was not drawn yet
    /// (no window drawing this pane). The first frame of an item always goes up. Returns whether
    /// it did.
    ///
    /// Handed to the renderer one after the other, the frames of a minimized player were held for
    /// 5 s each, which came to about 1 GiB at 30 frames a second in 1080p.
    pub fn take_frame(&mut self, image: Drawable) -> bool {
        let (generation, screen) = (self.state.generation, &mut self.state.screen.s);
        if screen.shown_gen == generation && screen.frame.is_some() && !screen.next_frame.may_show() {
            screen.next_frame.wait(generation, image);
            return false;
        }
        screen.frame = Some(image);
        screen.next_frame.shown();
        self.frame_arrived();
        self.screen_mut().end_stand_in();
        true
    }

    /// Puts the frame up that waited, once the one before was drawn. Returns whether it did. One
    /// of another item is let go.
    pub fn put_waiting_up(&mut self) -> bool {
        let screen = &mut self.state.screen.s;
        if !screen.next_frame.may_show() {
            return false;
        }
        let Some((_, image)) = screen.next_frame.take().filter(|(of, _)| *of == self.state.generation) else {
            return false;
        };
        screen.frame = Some(image);
        screen.next_frame.shown();
        true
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

//! A pane whose file went to another number, or that goes on to another file.

use super::{Ahead, AheadState, Around, Making, Motion, Pane, Ready, Sharp, State};
use crate::library::Replaced;
use rosier_media::media::{Entry, Kind};

/// What a pane is to load next.
#[derive(Default)]
pub struct Starting<'a> {
    /// None in an empty pane.
    pub item: Option<&'a Entry>,
    /// Whether it is opened in private mode.
    pub private: bool,
    /// The zoom and pan of the panes in sync with this one.
    pub synced: Option<(f32, (f32, f32))>,
}

impl Pane {
    /// Points what is known of the file on screen at the same file after the library was
    /// replaced. The caller has the list and the book follow (see `replace_items`).
    pub fn follow(&mut self, to: &Replaced) {
        let State {
            list,
            view,
            play,
            reading,
            notes,
            screen,
            info,
            sharp,
            // These hold no number of a file.
            #[cfg(feature = "devtools")]
                trace: _,
            generation: _,
            turning: _,
            opened_private: _,
            place: _,
            tones: _,
            crisps: _,
            around: _,
            motion: _,
            ahead: Ahead { s: AheadState { ready, book_ready } },
        } = &mut self.state;
        debug_assert!(ready.is_empty() && book_ready.is_empty(), "let go of before");
        list.follow(to);
        view.follow();
        play.follow();
        reading.follow();
        screen.follow(to);
        notes.follow(to);
        // So does its full-size picture. Decoded again, it took a second and
        // hundreds of MB beside the one it had.
        let same = |i| to.lib.same_file(to.old.get(i)?);
        sharp.whole = sharp.whole.take().and_then(|(i, full)| Some((same(i)?, full)));
        sharp.loading = sharp.loading.and_then(same);
        // The info panel's details follow their file to its new place.
        // Left at the old one, they were shown for another file there.
        *info = info.take().and_then(|(i, details)| Some((same(i)?, details)));
    }

    /// Lets go of all that belongs to the file on screen but its images, and of
    /// what is still being read for it.
    pub(super) fn forget_item(&mut self) {
        self.invalidate();
        #[cfg(feature = "devtools")]
        crate::optrace::reset(self);
        let State {
            notes,
            screen,
            reading,
            play,
            view,
            turning,
            info,
            around,
            sharp,
            motion,
            // These stay, to go on with when the file opens again.
            #[cfg(feature = "devtools")]
                trace: _,
            generation: _,
            opened_private: _,
            place: _,
            tones: _,
            crisps: _,
            list: _,
            ahead: Ahead { s: AheadState { ready: _, book_ready: _ } },
        } = &mut self.state;
        play.forget_item();
        motion.video = None;
        reading.forget_item();
        screen.forget_item();
        // What is still under way ends without saying so to this pane.
        *sharp = Sharp::default();
        around.making = Making::default();
        *info = None;
        notes.forget_item();
        view.forget_item();
        *turning = None;
    }

    /// Begins loading the selected item, which is `next`, without changing the queue or book page.
    pub fn begin_item(&mut self, next: Starting) {
        let video_next = next.item.is_some_and(|e| e.kind == Kind::Video);
        self.come_to(next.item.map(|e| e.path.as_path()), next.private);
        self.state.reading.begin_with(next.item);
        self.keep_leaving();
        self.invalidate();
        #[cfg(feature = "devtools")]
        crate::optrace::reset(self);
        let State {
            notes,
            screen,
            reading,
            play,
            view,
            tones,
            around,
            sharp,
            motion,
            // These stay, or are set as the item loads.
            #[cfg(feature = "devtools")]
                trace: _,
            generation: _,
            turning: _,
            info: _,
            opened_private: _,
            place: _,
            crisps: _,
            list: _,
            ahead: Ahead { s: AheadState { ready: _, book_ready: _ } },
        } = &mut self.state;
        screen.begin_item();
        view.begin_item(video_next);
        // The full-size picture and its cut-outs belong to the one leaving.
        *sharp = Sharp::default();
        // Each item says for itself whether it is a sphere.
        *around = Around::default();
        play.begin_item();
        *motion = Motion::default();
        *tones = None;
        notes.begin_item();
        reading.begin_item(next.item);
        // In sync, it keeps the view it has with the others: when all of
        // them step, none is left to take it from once its picture comes.
        if let Some(synced) = next.synced.filter(|_| !video_next) {
            view.set(synced);
        }
    }

    /// Keeps the picture leaving the screen, for stepping back to it.
    fn keep_leaving(&mut self) {
        let (Some(entry), Some(image), Some(strip)) = (self.screen.shown, &self.screen.frame, &self.screen.glass_src)
        else {
            return;
        };
        if self.ahead.is_ready(entry) {
            return;
        }
        let r = Ready {
            sphere: self.around.told,
            complete: true,
            first_missing: false,
            entry: Some(entry),
            // Not what is asked for, as a sharper one on the way is
            // dropped with the step.
            long: self.screen.frame_long,
            image: image.clone(),
            strip: strip.clone(),
            full: self.view.full,
            partial: self.screen.partial,
        };
        self.state.ahead.keep(r);
    }
}

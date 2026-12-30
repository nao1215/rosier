//! A pane whose file went to another number, or that goes on to another file.

use std::sync::Arc;
use std::time::Instant;

use gpui::RenderImage;

use super::{Pane, Ready, Sharp, State};
use crate::library::Replaced;

impl Pane {
    /// Points what is known of the file on screen at the same file after the library was
    /// replaced. The caller has the list and the book follow (see `replace_items`).
    pub fn follow(&mut self, to: &Replaced) {
        let State {
            queue,
            note,
            shown,
            ready,
            info,
            book,
            book_ready,
            sharp,
            // These hold no number of a file.
            #[cfg(feature = "devtools")]
                trace: _,
            source: _,
            listed: _,
            given: _,
            opened_from: _,
            private_list: _,
            begun: _,
            asked: _,
            slideshow: _,
            order: _,
            lock_view: _,
            gray: _,
            gray_left: _,
            fades_gray: _,
            fit: _,
            stretched: _,
            first_missing: _,
            page_missing: _,
            muted: _,
            interval: _,
            paused: _,
            frame: _,
            glass: _,
            glass_src: _,
            video: _,
            video_of: _,
            video_tail: _,
            time: _,
            volume: _,
            speed: _,
            ab: _,
            ab_off: _,
            generation: _,
            shown_gen: _,
            shown_at: _,
            key_note: _,
            error: _,
            px_size: _,
            zoom: _,
            pan: _,
            drag: _,
            rect: _,
            laid_out: _,
            decoded_long: _,
            frame_long: _,
            partial: _,
            full: _,
            went_back: _,
            tracks: _,
            chapters: _,
            fade_from: _,
            frames: _,
            turning: _,
            layout: _,
            folder_layout: _,
            page: _,
            back_at: _,
            compared: _,
            reel: _,
            resumed: _,
            end_seen: _,
            auto_step: _,
            auto_step_next: _,
            went_round: _,
            opened_private: _,
            place: _,
            tones: _,
            crisps: _,
            around: _,
            column: _,
            motion: _,
            seek_preview: _,
            noted: _,
            next_frame: _,
        } = &mut self.state;
        let _ = (queue, book);
        debug_assert!(ready.is_empty() && book_ready.is_empty(), "let go of before");
        *shown = shown.and_then(|i| to.now(i));
        if let Some(note) = note {
            note.over.0 = note.over.0.and_then(|i| to.now(i));
        }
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
            glass_src,
            video,
            video_of,
            video_tail,
            shown_gen,
            note,
            key_note,
            error,
            drag,
            shown,
            turning,
            info,
            book,
            around,
            sharp,
            motion,
            seek_preview,
            // These stay, to go on with when the file opens again.
            #[cfg(feature = "devtools")]
                trace: _,
            source: _,
            queue: _,
            listed: _,
            given: _,
            opened_from: _,
            private_list: _,
            begun: _,
            asked: _,
            slideshow: _,
            order: _,
            lock_view: _,
            gray: _,
            gray_left: _,
            fades_gray: _,
            fit: _,
            stretched: _,
            first_missing: _,
            page_missing: _,
            muted: _,
            interval: _,
            paused: _,
            frame: _,
            glass: _,
            time: _,
            volume: _,
            speed: _,
            ab: _,
            ab_off: _,
            generation: _,
            shown_at: _,
            px_size: _,
            zoom: _,
            pan: _,
            rect: _,
            laid_out: _,
            decoded_long: _,
            frame_long: _,
            partial: _,
            full: _,
            ready: _,
            went_back: _,
            tracks: _,
            chapters: _,
            fade_from: _,
            frames: _,
            layout: _,
            folder_layout: _,
            page: _,
            back_at: _,
            compared: _,
            reel: _,
            resumed: _,
            end_seen: _,
            auto_step: _,
            auto_step_next: _,
            went_round: _,
            opened_private: _,
            place: _,
            tones: _,
            book_ready: _,
            crisps: _,
            column: _,
            noted: _,
            next_frame: _,
        } = &mut self.state;
        (*video, *video_of, *video_tail) = (None, None, None);
        motion.video = None;
        *book = None;
        (*shown, *shown_gen, *glass_src) = (None, 0, None);
        // What is still under way ends without saying so to this pane.
        *sharp = Sharp::default();
        (around.busy, around.again) = (false, false);
        (seek_preview.busy, seek_preview.at) = (false, None);
        *info = None;
        (*error, *note, *key_note) = (None, None, None);
        (*drag, *turning) = (None, None);
    }

    /// Begins loading the selected item without changing the queue or book page.
    /// Returns uploaded images that the caller must release.
    pub fn begin_item(&mut self, video_next: bool) -> Vec<Arc<RenderImage>> {
        let mut gone = self.keep_leaving();
        // A locked view keeps zoom and pan for the next picture. A video
        // always starts fitted.
        if !self.lock_view || video_next {
            self.reset_view();
            self.state.fit = self.state.stretched.take().unwrap_or(self.fit);
        }
        self.invalidate();
        #[cfg(feature = "devtools")]
        crate::optrace::reset(self);
        let State {
            first_missing,
            page_missing,
            video,
            time,
            ab,
            ab_off,
            shown_at,
            error,
            drag,
            shown,
            tones,
            around,
            column,
            sharp,
            motion,
            seek_preview,
            noted,
            // These stay, or are set as the item loads.
            #[cfg(feature = "devtools")]
                trace: _,
            source: _,
            queue: _,
            listed: _,
            given: _,
            opened_from: _,
            private_list: _,
            begun: _,
            asked: _,
            slideshow: _,
            order: _,
            lock_view: _,
            gray: _,
            gray_left: _,
            fades_gray: _,
            fit: _,
            stretched: _,
            muted: _,
            interval: _,
            paused: _,
            frame: _,
            glass: _,
            glass_src: _,
            video_of: _,
            video_tail: _,
            volume: _,
            speed: _,
            generation: _,
            shown_gen: _,
            note: _,
            key_note: _,
            px_size: _,
            zoom: _,
            pan: _,
            rect: _,
            laid_out: _,
            decoded_long: _,
            frame_long: _,
            partial: _,
            full: _,
            ready: _,
            went_back: _,
            tracks: _,
            chapters: _,
            fade_from: _,
            frames: _,
            turning: _,
            info: _,
            layout: _,
            folder_layout: _,
            book: _,
            page: _,
            back_at: _,
            compared: _,
            reel: _,
            resumed: _,
            end_seen: _,
            auto_step: _,
            auto_step_next: _,
            went_round: _,
            opened_private: _,
            place: _,
            book_ready: _,
            crisps: _,
            next_frame: _,
        } = &mut self.state;
        *shown = None;
        // The full-size picture and its cut-outs belong to the one leaving.
        gone.extend(std::mem::take(sharp).cut.map(|v| v.0));
        // Each item says for itself whether it is a sphere.
        gone.extend(std::mem::take(around).image);
        *video = None;
        noted.sought_start = false;
        gone.extend(std::mem::take(motion).frame);
        gone.extend(tones.take().and_then(|t| t.mask));
        *error = None;
        *time = (0.0, 0.0);
        (*first_missing, *page_missing) = (false, false);
        (*ab, *ab_off) = (None, None);
        *drag = None;
        column.begin();
        seek_preview.busy = false;
        *shown_at = Instant::now();
        gone
    }

    /// Keeps the picture leaving the screen, for stepping back to it. Returns the images let
    /// go for it.
    fn keep_leaving(&mut self) -> Vec<Arc<RenderImage>> {
        let (Some(entry), Some(image), Some(strip)) = (self.shown, &self.frame, &self.glass_src) else {
            return Vec::new();
        };
        if self.is_ready(entry) {
            return Vec::new();
        }
        let r = Ready {
            sphere: self.around.told,
            complete: true,
            first_missing: false,
            entry: Some(entry),
            // Not what is asked for, as a sharper one on the way is
            // dropped with the step.
            long: self.frame_long,
            image: image.clone(),
            strip: strip.clone(),
            full: self.full,
            partial: self.partial,
        };
        self.keep(r)
    }
}

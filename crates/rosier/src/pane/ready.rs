//! The images a pane holds, both on screen and decoded ahead, and when it lets go of them.

use std::path::PathBuf;
use std::time::Duration;

use super::parts::Column;
use super::{Ahead, Crisp, Pane, READY_MAX, Ready, StripPage, Tones};

/// A book view's pages, direction and decode size.
pub type BookKey = (Vec<PathBuf>, bool, u32, bool);

impl Ahead {
    /// Keeps a book view decoded ahead.
    pub fn keep_book(&mut self, key: BookKey, r: Ready) {
        let kept = &mut self.s.book_ready;
        kept.retain(|(k, _)| *k != key);
        kept.push((key, r));
        kept.drain(..kept.len().saturating_sub(2));
    }

    /// Keeps `r` ready, replacing an older copy of the same entry.
    pub fn keep(&mut self, r: Ready) {
        let kept = &mut self.s.ready;
        kept.retain(|o| o.entry != r.entry);
        kept.push(r);
        kept.drain(..kept.len().saturating_sub(READY_MAX));
    }

    /// Lets go of all that is kept ready.
    pub fn clear(&mut self) {
        (self.s.ready, self.s.book_ready) = Default::default();
    }
}

impl Column {
    /// Takes a page, or a sharper decode of one it has.
    pub fn take_page(&mut self, page: StripPage) {
        match self.pages.iter_mut().find(|s| s.path == page.path) {
            Some(s) => *s = page,
            None => self.pages.push(page),
        }
    }
}

impl Pane {
    /// Lets go of the sharp pictures `goes` picks. Returns whether there were any.
    pub fn drop_crisps(&mut self, goes: impl FnMut(&mut Crisp) -> bool) -> bool {
        self.state.crisps.extract_if(.., goes).filter(|c| c.image.is_some()).count() > 0
    }

    /// Takes a sharp picture in place of those of the same one.
    pub fn take_crisp(&mut self, crisp: Crisp) {
        self.drop_crisps(|c| c.of == crisp.of);
        self.state.crisps.push(crisp);
    }

    /// Takes the tones of the picture on screen.
    pub fn take_tones(&mut self, tones: Tones) {
        self.state.tones = Some(tones);
    }

    /// Lets go of a picture that began to fade out more than `after` ago. Returns whether it had
    /// a sharp one.
    pub fn end_fade(&mut self, after: Duration) -> bool {
        let old = self.state.screen.s.fade_from.take_if(|(_, at)| at.elapsed() >= after);
        old.is_some_and(|(old, _)| self.crisps.iter().any(|c| c.of == old.id))
    }

    /// Lets go of every image.
    pub fn drop_every_image(&mut self) {
        let screen = &mut self.state.screen.s;
        (screen.frame, screen.glass, screen.fade_from) = (None, None, None);
        screen.next_frame.take();
        self.state.motion.frame = None;
        self.state.tones = None;
        self.state.sharp.cut = None;
        self.state.around.image = None;
        self.state.play.s.seek_preview.image = None;
        self.state.reading.s.column.pages.clear();
        self.state.ahead.clear();
        self.state.crisps.clear();
    }
}

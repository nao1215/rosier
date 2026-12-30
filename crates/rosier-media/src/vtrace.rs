//! Which seek a video frame belongs to, for the operation traces (`optrace`).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

/// Whether operations are traced.
pub static ON: AtomicBool = AtomicBool::new(false);

/// What tells which seek a frame belongs to.
///
/// Each seek needs a SEEK → PLAYBACK_RESTART → rendered frame sequence. Epochs
/// travel with frames, so a queued pre-seek frame cannot satisfy it.
#[derive(Default)]
pub struct VideoTrace {
    pub requested: AtomicU64,
}
impl VideoTrace {
    pub fn request(&self) {
        if ON.load(SeqCst) {
            self.requested.fetch_add(1, SeqCst);
        }
    }
}
#[derive(Default)]
pub(crate) struct VideoEpochs {
    seeking: Option<u64>,
    pub ready: u64,
}
impl VideoEpochs {
    pub fn event(&mut self, event: &crate::mpv::Event, trace: &VideoTrace) -> bool {
        match event {
            crate::mpv::Event::Seeking => self.seeking = Some(trace.requested.load(SeqCst)),
            crate::mpv::Event::Restarted => {
                if let Some(epoch) = self.seeking.take() {
                    self.ready = epoch;
                    return epoch > 0;
                }
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_requires_restart_after_seeking() {
        let t = VideoTrace::default();
        t.requested.store(1, SeqCst);
        let mut e = VideoEpochs::default();
        assert!(!e.event(&crate::mpv::Event::Restarted, &t));
        assert_eq!(e.ready, 0);
        e.event(&crate::mpv::Event::Seeking, &t);
        assert_eq!(e.ready, 0);
        assert!(e.event(&crate::mpv::Event::Restarted, &t));
        assert_eq!(e.ready, 1);
        t.requested.store(2, SeqCst);
        assert_ne!(e.ready, t.requested.load(SeqCst));
    }
}

//! A line of the status bar, said for a while or until it is closed.

/// What the status bar says. A line said for a while is taken back only by
/// its own time: said again since, even in the same words, it stays its full
/// time.
#[derive(Debug, Default)]
pub(crate) struct Note {
    text: Option<String>,
    said: u64,
}

/// Which saying of a note a time was set for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub(crate) struct Said(u64);

impl Note {
    pub(crate) fn text(&self) -> Option<&String> {
        self.text.as_ref()
    }

    /// Says `text` until it is closed or taken back.
    pub(crate) fn say(&mut self, text: String) -> Said {
        self.said += 1;
        self.text = Some(text);
        Said(self.said)
    }

    pub(crate) fn close(&mut self) {
        self.text = None;
    }

    /// Takes back what was `said`, unless something was said since. True when
    /// that changed what is shown.
    pub(crate) fn take_back(&mut self, said: Said) -> bool {
        if said.0 != self.said || self.text.is_none() {
            return false;
        }
        self.text = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_saying_is_taken_back() {
        let mut note = Note::default();
        let first = note.say("a".into());
        let second = note.say("a".into());
        assert!(!note.take_back(first), "said again since");
        assert_eq!(note.text().map(String::as_str), Some("a"));
        assert!(note.take_back(second));
        assert_eq!(note.text(), None);
        assert!(!note.take_back(second), "already gone");
    }

    #[test]
    fn a_closed_note_is_not_taken_back_twice() {
        let mut note = Note::default();
        let said = note.say("a".into());
        note.close();
        assert!(!note.take_back(said));
    }
}

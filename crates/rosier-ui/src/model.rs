//! The fixture's state and edits. Platform text services use UTF-16 offsets.
use std::ops::Range;

const ITEMS: usize = 10_000;

pub fn title(id: usize) -> String {
    let name = ["朝日", "夕日"][id % 2];
    format!("{name} {id:04}")
}

pub struct Library {
    pub query: String,
    pub selection: Range<usize>,
    pub marked: Option<Range<usize>>,
    pub results: Vec<usize>,
    pub preview: Option<usize>,
}

impl Default for Library {
    fn default() -> Self {
        Self { query: String::new(), selection: 0..0, marked: None, results: (0..ITEMS).collect(), preview: None }
    }
}

impl Library {
    // Round a split surrogate pair down to the start of its scalar.
    fn byte(&self, offset: usize) -> usize {
        let mut units = 0;
        for (byte, ch) in self.query.char_indices() {
            units += ch.len_utf16();
            if units > offset {
                return byte;
            }
        }
        self.query.len()
    }

    pub fn bytes(&self, range: Range<usize>) -> Range<usize> {
        let start = self.byte(range.start);
        start..self.byte(range.end).max(start)
    }

    pub fn utf16(&self, range: Range<usize>) -> Range<usize> {
        let units = |byte| self.query[..byte].encode_utf16().count();
        units(range.start)..units(range.end)
    }

    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str, composing: bool, caret: Option<Range<usize>>) {
        let range = range.or(self.marked.take()).unwrap_or_else(|| self.selection.clone());
        let bytes = self.bytes(range);
        let start = self.utf16(bytes.clone()).start;
        let text = text.replace(['\r', '\n'], "");
        self.query.replace_range(bytes, &text);
        let len = text.encode_utf16().count();
        self.marked = (composing && len > 0).then_some(start..start + len);
        let caret = caret.unwrap_or(len..len);
        let selection = start + caret.start.min(len)..start + caret.end.min(len);
        self.selection = self.utf16(self.bytes(selection));
        self.results = (0..ITEMS).filter(|&id| title(id).contains(&self.query)).collect();
    }

    pub fn backspace(&mut self) {
        if self.selection.is_empty() && self.marked.is_none() {
            let before = &self.query[..self.byte(self.selection.start)];
            if let Some(ch) = before.chars().next_back() {
                self.selection.start -= ch.len_utf16();
            }
        }
        self.replace(None, "", false, None);
    }
}

#[cfg(test)]
mod tests {
    use super::Library;

    #[test]
    fn commit_replaces_the_composition_and_keeps_original_ids() {
        let mut library = Library::default();
        library.replace(None, "ゆ", true, None);
        library.replace(None, "ゆうひ", true, Some(0..3));
        assert_eq!(library.marked, Some(0..3));
        library.replace(None, "夕日", false, None);
        assert_eq!(library.query, "夕日");
        assert_eq!(library.selection, 2..2);
        assert_eq!(library.marked, None);
        assert_eq!(library.results.len(), 5000);
        assert_eq!(library.results[0], 1);
        library.replace(Some(0..2), "", false, None);
        assert_eq!(library.results.len(), 10_000);
    }

    #[test]
    fn edits_respect_utf16_boundaries() {
        let mut library = Library::default();
        library.replace(None, "朝🌅", false, None);
        assert_eq!(library.selection, 3..3);
        assert_eq!(library.bytes(2..99), 3..7);
        library.backspace();
        assert_eq!(library.query, "朝");
        library.replace(Some(0..1), "夕\n日", false, None);
        assert_eq!(library.query, "夕日");
    }
}

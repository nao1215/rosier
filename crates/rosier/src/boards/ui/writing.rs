//! Writing on the board: sticky notes, their colors, and its name.

use super::*;

/// How tall note `i` is with just the room that its text takes.
fn height_of(i: &Item, window: &Window) -> f32 {
    let style = window.text_style();
    let run = gpui::TextRun {
        len: i.note.len(),
        font: style.font(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let (text, wide) = (i.note.clone().into(), px(i.w - 2.0 * NOTE_PAD));
    let lines = window.text_system().shape_text(text, px(NOTE_TEXT), &[run], Some(wide), None).unwrap_or_default();
    let rows: usize = lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum();
    rows as f32 * NOTE_TEXT * 1.4 + 2.0 * NOTE_PAD
}

impl Draft {
    /// Note `of` as it is in `input` now, at `zoom`.
    fn of(of: Note, input: &NoteInput, zoom: f32) -> Self {
        Self { of, text: input.written().to_owned(), tall: input.height() / note_zoom(zoom) + 2.0 * NOTE_PAD }
    }
}

impl BoardView {
    /// Starts writing the board's name.
    pub(super) fn write_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_writing(true, cx);
        let b = &self.rosier.read(cx).boards;
        if b.private() {
            return;
        }
        let (back, name) = (self.focus.clone(), b.desk.name.clone());
        let input = cx.new(|cx| {
            let mut input = SearchInput::new(t("board.rename").into(), back, cx).in_dialog();
            input.start_with(&name);
            input
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        cx.subscribe(&input, |this, _, ev, cx| match ev {
            SearchEvent::Confirm => this.finish_writing(true, cx),
            SearchEvent::Leave => this.finish_writing(false, cx),
            _ => {}
        })
        .detach();
        (self.menu, self.writing, self.keys_back) = (false, Some(Writing::Name(input)), None);
        cx.notify();
    }

    /// Starts writing a note.
    pub(super) fn write_note(&mut self, of: Note, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_writing(true, cx);
        let b = &self.rosier.read(cx).boards;
        if b.desk.board.locked {
            return;
        }
        let (text, picked) = match of {
            Note::There(id) => (b.desk.board.item(id).map_or_default(|i| i.note.clone()), HashSet::from([id])),
            Note::New { .. } => Default::default(),
        };
        let input = cx.new(|cx| NoteInput::new(&text, cx));
        input.update(cx, |i, cx| i.focus(window, cx));
        cx.observe(&input, |this, _, cx| {
            this.note_draft(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&input, window, |this, _, NoteEvent::Done, window, cx| {
            this.finish_writing(true, cx);
            window.focus(&this.focus, cx);
        })
        .detach();
        self.rosier.update(cx, |r, _| (r.boards.desk.picked, r.boards.desk.notes_hidden) = (picked, false));
        (self.menu, self.writing, self.keys_back) = (false, Some(Writing::Note(of, input)), None);
        self.note_draft(cx);
        cx.notify();
    }

    /// Tells rosier what is written so far, which outlives this view.
    fn note_draft(&self, cx: &mut Context<Self>) {
        let Some(Writing::Note(of, input)) = &self.writing else { return };
        if self.rosier.read(cx).boards.desk.turn == self.turn {
            let draft = Draft::of(*of, input.read(cx), self.view(cx).zoom);
            self.rosier.update(cx, |r, _| r.boards.desk.draft = Some(draft));
        }
    }

    /// Ends the writing, and keeps what was written with `keep`.
    pub(super) fn finish_writing(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some(writing) = self.writing.take() else { return };
        self.keys_back = Some(writing.focus(cx));
        cx.notify();
        // Begun on a board that is not on screen any more, such as private mode's.
        let here = self.rosier.read(cx).boards.desk.turn == self.turn;
        match writing {
            Writing::Name(input) if keep && here => {
                let name = input.read(cx).written();
                self.rosier.update(cx, |r, cx| r.boards.rename_board(&r.base.record, &name, cx));
            }
            Writing::Note(of, input) if keep && here => {
                // Kept already when the board or its window went away.
                let draft = Draft::of(of, input.read(cx), self.view(cx).zoom);
                self.rosier.update(cx, |r, cx| {
                    if r.boards.desk.draft.is_some() {
                        r.boards.desk.draft = Some(draft);
                        r.boards.keep_draft(&mut r.base.ingest, &r.base.record, cx);
                    }
                });
            }
            Writing::Note(..) if !keep => self.rosier.update(cx, |r, _| r.boards.desk.draft = None),
            Writing::Name(_) | Writing::Note(..) => {}
        }
    }

    /// The Note button. It has the note picked be written, or sticks a new one on the
    /// picture picked or in the middle of what is seen.
    pub(super) fn note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = &self.rosier.read(cx).boards;
        if b.desk.board.locked {
            return self.say("board.closed", cx);
        }
        let picked =
            b.desk.picked.iter().next().filter(|_| b.desk.picked.len() == 1).and_then(|id| b.desk.board.item(*id));
        let (w, h) = NOTE_SIZE;
        let of = match picked {
            Some(i) if i.source.is_none() => Note::There(i.id),
            Some(i) => {
                // At its lower right, and so that most of it is still seen. On a small one its
                // middle is over that of the picture, to be stuck on it.
                let (w, h) = ((i.w * 0.5).clamp(90.0, w.max(90.0)), (i.h * 0.32).clamp(44.0, h));
                let at = |from: f32, long: f32, note: f32| from + (long * 0.95 - note).max((long - note) / 2.0);
                Note::New { at: (at(i.x, i.w, w), at(i.y, i.h, h), w, h), color: b.desk.color, on: Some(i.id) }
            }
            None => {
                let plane = self.plane(window);
                let (x, y) = b.desk.board.view.on_board((plane.0 / 2.0, plane.1 / 2.0));
                // Written at 100% or larger it can be read.
                let by = 1.0 / b.desk.board.view.zoom.min(1.0);
                Note::New { at: (x - w * by / 2.0, y - h * by / 2.0, w * by, h * by), color: b.desk.color, on: None }
            }
        };
        self.write_note(of, window, cx);
    }

    /// Gives the note that is written, or those picked, `color`. The next one has it too.
    pub(super) fn color_notes(&mut self, color: u8, window: &Window, cx: &mut Context<Self>) {
        if let Some(Writing::Note(Note::New { color: of, .. }, _)) = &mut self.writing {
            *of = color;
        }
        self.note_draft(cx);
        self.on_board(
            |b| {
                b.desk.color = color;
                b.desk.board.set_color(&b.desk.picked, color, |i| height_of(i, window))
            },
            cx,
        );
        cx.notify();
    }
}

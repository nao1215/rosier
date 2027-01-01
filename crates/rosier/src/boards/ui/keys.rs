//! The keys on a board.
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, KeyDownEvent, PathPromptOptions, Window};

use super::BoardView;
use crate::board::Item;
use crate::jobs;

impl BoardView {
    pub(super) fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, m) = (ev.keystroke.key.as_str(), ev.keystroke.modifiers);
        self.awake = Instant::now();
        // The letters of a note are the note's, and a dialog over the board has all keys.
        if self.writing.is_some() || self.docked && self.rosier.read(cx).shell.dialog_open() {
            return;
        }
        let held = self.rosier.read(cx).base.input.repeats_now();
        if crate::shell::lock_screen::is_lock_key(&ev.keystroke) && !held {
            self.rosier.update(cx, |r, cx| r.lock(cx));
            // The library around it would take the same press for the one that unlocks.
            cx.stop_propagation();
            return;
        }
        let ctrl = if cfg!(target_os = "macos") { m.platform } else { m.control };
        // What is held is what the next keys would be for.
        if self.drag.is_some() && key != "escape" {
            return;
        }
        let looking = self.rosier.read(cx).boards.desk.looking.is_some();
        if self.help || self.menu || self.more {
            if matches!(key, "escape" | "?" | "/") {
                (self.help, self.menu, self.more) = (false, false, false);
                cx.notify();
            } else if self.help
                && let Some(by) = crate::ui::key_scroll(key, f32::from(self.help_scroll.bounds().size.height))
            {
                crate::ui::scroll_by_key(&self.help_scroll, by);
                cx.notify();
            }
            return;
        }
        match key {
            "escape" if looking => self.look_at(None, cx),
            "escape" => {
                self.drag = None;
                self.rosier.update(cx, |r, cx| {
                    r.boards.desk.board.drag_dropped();
                    r.boards.desk.picked.clear();
                    cx.notify();
                });
            }
            "left" | "up" if looking => self.look_on(false, cx),
            "right" | "down" if looking => self.look_on(true, cx),
            // What it would change is not on screen.
            _ if looking && ctrl => return,
            "v" if ctrl && !held => self.paste(window, cx),
            "z" if ctrl && m.shift => self.on_board(|b| b.desk.board.redo(), cx),
            "y" if ctrl => self.on_board(|b| b.desk.board.redo(), cx),
            "z" if ctrl => self.on_board(|b| b.desk.board.undo(), cx),
            "a" if ctrl => self.rosier.update(cx, |r, cx| {
                let b = &mut r.boards;
                let seen = |i: &&Arc<Item>| i.source.is_some() || !b.desk.notes_hidden;
                b.desk.picked = b.desk.board.items().iter().filter(seen).map(|i| i.id).collect();
                cx.notify();
            }),
            _ if ctrl || m.alt || held => return,
            "?" => self.help = true,
            "/" if m.shift => self.help = true,
            "z" => self.padlock(cx),
            // Beside the library it would keep all of rosier above the others.
            "t" if !self.docked => self.pin(window, cx),
            "0" if !looking => self.show_all(window, cx),
            "n" if m.shift => self.rosier.update(cx, |r, cx| r.boards.desk.toggle_notes(cx)),
            "n" if !looking => self.note(window, cx),
            "delete" | "backspace" if !looking => self.take_off(cx),
            "p" if !looking => self.open_in_panes(cx),
            "a" if !looking => self.tidy(window, cx),
            "space" => self.play_picked(cx),
            "r" if !looking => self.turn(if m.shift { 3 } else { 1 }, cx),
            "h" if m.shift && !looking => self.turn(rosier_media::turn::MIRROR, cx),
            "b" if !looking => self.toggle_gray(cx),
            "tab" if !looking => self.pick_next(!m.shift, cx),
            "enter" if !looking => {
                let picked = self.rosier.read(cx).boards.desk.picked_pictures();
                if let [id] = picked[..] {
                    self.look_at(Some(id), cx);
                }
            }
            "=" | "+" | "-" if !looking => {
                let plane = self.plane(window);
                self.zoom(if key == "-" { 0.8 } else { 1.25 }, (plane.0 / 2.0, plane.1 / 2.0), cx);
            }
            _ => return,
        }
        // It is no key of the library's or the viewer's as well, which may be there by now.
        cx.stop_propagation();
        cx.notify();
    }

    /// Pastes what was copied, under the pointer where that is on the board.
    fn paste(&mut self, window: &Window, cx: &mut Context<Self>) {
        let ((w, h), (x, y)) = (self.plane(window), self.pointer);
        let over = (0.0..w).contains(&x) && (0.0..h).contains(&y);
        let at = over.then(|| self.view(cx).on_board((x, y)));
        self.rosier.update(cx, |r, cx| {
            r.boards.paste(&r.base.lib, &r.base.settings, &mut r.base.ingest, &r.base.record, &r.base.home, at, cx);
        });
    }

    /// Plays or pauses the videos picked, or the one looked at (Space).
    pub(super) fn play_picked(&mut self, cx: &mut Context<Self>) {
        let b = &self.rosier.read(cx).boards;
        let ids = b.desk.looking.map_or_else(|| b.desk.picked_pictures(), |id| vec![id]);
        self.rosier.update(cx, |r, cx| {
            for id in ids
                .into_iter()
                .filter(|id| r.boards.plays_on_board(&r.base.lib, &r.base.ingest, *id))
                .collect::<Vec<_>>()
            {
                r.boards.play_on_board(&r.base.lib, &r.base.ingest, id, cx);
            }
        });
    }

    /// Picks the picture added after the one picked, or before it, and brings it into
    /// view.
    fn pick_next(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.rosier.update(cx, |r, cx| {
            let all = r.boards.desk.board.as_added();
            let last = r.boards.desk.picked_pictures().last().and_then(|id| all.iter().position(|k| k == id));
            let next = match last {
                Some(at) if forward => (at + 1) % all.len(),
                Some(at) => (at + all.len() - 1) % all.len(),
                None => 0,
            };
            if let Some(&id) = all.get(next) {
                r.boards.desk.picked = HashSet::from([id]);
                r.boards.desk.show = Some(HashSet::from([id]));
                cx.notify();
            }
        });
    }

    pub(super) fn find_file(&mut self, id: u64, cx: &mut Context<Self>) {
        let file = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
        let of = (id, self.turn);
        // Rosier waits for it, as the board may move to another window meanwhile.
        self.rosier.update(cx, |_, cx| {
            jobs::pick(cx, file, move |r, paths, cx| {
                r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, of, &paths[0], cx);
            });
        });
    }
}

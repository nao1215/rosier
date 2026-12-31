//! Picks, drags, zooms and moves the view of a board with the pointer.
use std::collections::HashSet;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollDelta, ScrollEvent,
    Window,
};

use super::{BAR, BoardView, CORNERS, Drag, HOLD, SLACK, apart, awake_for, between, point_of};
use crate::board::Corner;
use crate::boards::Note;

/// Hears the pointer everywhere in the window, over the bars too. A drag goes on
/// across them, and the buttons stay while it is on one.
pub(super) fn watch_pointer(view: gpui::WeakEntity<BoardView>) -> impl IntoElement {
    crate::ui::on_window(move |window| {
        let up = view.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, app| {
            if phase == gpui::DispatchPhase::Capture {
                let _ = view.update(app, |this, cx| {
                    this.name_held.take_if(|_| ev.pressed_button.is_none());
                    let far = |at: &mut gpui::Point<Pixels>| apart(point_of(*at), point_of(ev.position)) >= SLACK;
                    if let Some(at) = this.name_held.take_if(far) {
                        this.held_at = Some(at);
                        crate::ui::move_window(window);
                    }
                    this.moved(ev, cx);
                });
            }
        });
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, app| {
            if phase == gpui::DispatchPhase::Capture {
                let inside = Bounds { origin: gpui::Point::default(), size: window.viewport_size() };
                let _ = up.update(app, |this, cx| {
                    if ev.button != this.held_by {
                        return;
                    }
                    if matches!(this.drag, Some(Drag::Out)) && !inside.contains(&ev.position) {
                        let at = window.bounds().origin + ev.position;
                        return this.rosier.update(cx, |r, cx| r.pull_board_out(at, cx));
                    }
                    if this.drag.is_some() {
                        this.let_go(cx);
                    }
                });
            }
        });
    })
}

impl BoardView {
    /// The corner of the only picture picked that is at `at` of the window.
    pub(super) fn corner_at(&self, at: (f32, f32), cx: &App) -> Option<(u64, Corner)> {
        let b = &self.rosier.read(cx).boards;
        if b.desk.board.locked || b.desk.picked.len() != 1 {
            return None;
        }
        let i =
            b.desk.board.item(*b.desk.picked.iter().next()?).filter(|i| i.source.is_some() || !b.desk.notes_hidden)?;
        let (x, y, w, h) = b.desk.board.view.on_screen((i.x, i.y, i.w, i.h));
        let of = |c: Corner| (if c.right { x + w } else { x }, if c.bottom { y + h } else { y });
        // Much of what is small is left to move it by.
        let inside = (x..x + w).contains(&at.0) && (y..y + h).contains(&at.1);
        let hold = if inside { HOLD.min(w.min(h) / 4.0) } else { HOLD };
        let corner = CORNERS.into_iter().rev().find(|&c| apart(of(c), at) <= hold)?;
        Some((i.id, corner))
    }

    /// Whether what `button` presses now can be dragged by it. Another button may hold
    /// something already, which then goes on.
    pub(super) fn may_hold(&mut self, button: MouseButton, cx: &mut Context<Self>) -> bool {
        if self.drag.is_some() {
            if self.held_by != button {
                return false;
            }
            // It was let go of where it was not heard.
            self.let_go(cx);
        }
        self.held_by = button;
        true
    }

    pub(super) fn pressed(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_hold(ev.button, cx) {
            return;
        }
        self.finish_writing(true, cx);
        (self.menu, self.more) = (false, false);
        window.focus(&self.focus, cx);
        let (x, y) = self.local(ev.position);
        let at = (x, y - BAR);
        self.pointer = at;
        self.awake = Instant::now();
        cx.notify();
        if self.rosier.read(cx).boards.desk.looking.is_some() {
            return;
        }
        if ev.button == MouseButton::Middle {
            self.drag = Some(Drag::View { last: at, picks: None, more: false });
            return;
        }
        let r = self.rosier.read(cx);
        let on_plane = r.boards.desk.board.view.on_board(at);
        let (locked, hit) = (r.boards.desk.board.locked, self.item_at(at, cx));
        if ev.click_count == 2 && !locked {
            if let Some(id) = hit {
                if self.rosier.read(cx).boards.desk.board.item(id).is_some_and(|i| i.source.is_none()) {
                    self.write_note(Note::There(id), window, cx);
                    // Or the press would give the keys to the board after all.
                    window.prevent_default();
                } else {
                    self.look_at(Some(id), cx);
                }
            }
            return;
        }
        let more = ev.modifiers.shift || crate::keys::shortcut(&ev.modifiers);
        if locked {
            self.drag = Some(Drag::View { last: at, picks: Some(hit), more });
            return;
        }
        if let Some((id, corner)) = self.corner_at(at, cx) {
            if self.rosier.update(cx, |r, _| r.boards.desk.board.drag_began()) {
                self.drag = Some(Drag::Size { id, corner });
            }
            return;
        }
        let Some(id) = hit else {
            let also = if more { self.rosier.read(cx).boards.desk.picked.clone() } else { HashSet::new() };
            self.rosier.update(cx, |r, cx| {
                r.boards.desk.picked.clone_from(&also);
                cx.notify();
            });
            self.drag = Some(Drag::Band { from: on_plane, now: on_plane, also });
            return;
        };
        let was_picked = self.rosier.read(cx).boards.desk.picked.contains(&id);
        self.rosier.update(cx, |r, cx| {
            if !was_picked {
                if !more {
                    r.boards.desk.picked.clear();
                }
                r.boards.desk.picked.insert(id);
            }
            r.boards.desk.board.drag_began();
            cx.notify();
        });
        let ids = self.rosier.read(cx).boards.desk.picked.clone();
        self.drag = Some(Drag::Pictures { from: on_plane, pressed: at, moved: false, was_picked, more, on: id, ids });
    }

    /// The item at `at` of the plane in the window.
    fn item_at(&self, at: (f32, f32), cx: &App) -> Option<u64> {
        let b = &self.rosier.read(cx).boards;
        b.desk.board.at(b.desk.board.view.on_board(at), !b.desk.notes_hidden)
    }

    fn moved(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        // The window is not moved any more once this is heard without a button.
        if self.held_at.is_some() && ev.pressed_button.is_none() {
            self.held_at = None;
            self.rosier.update(cx, |r, cx| r.board_let_go_of(cx));
        }
        let (x, y) = self.local(ev.position);
        let at = (x, y - BAR);
        // Over the library it is nothing to the board, unless a drag began here.
        if self.docked && self.drag.is_none() && !self.area.contains(&ev.position) {
            self.pointer = at;
            return;
        }
        let slept = self.awake.elapsed() >= awake_for();
        (self.pointer, self.awake) = (at, Instant::now());
        // Let go of where it was not heard.
        if self.drag.is_some() && ev.pressed_button.is_none() {
            self.let_go(cx);
        }
        let view = self.view(cx);
        match &mut self.drag {
            None => {
                if slept {
                    cx.notify();
                }
            }
            Some(Drag::View { last, picks, .. }) => {
                let by = (at.0 - last.0, at.1 - last.1);
                if picks.is_none() || by.0.hypot(by.1) >= SLACK {
                    (*last, *picks) = (at, None);
                    self.rosier.update(cx, |r, cx| {
                        let v = &mut r.boards.desk.board.view;
                        (v.x, v.y) = (v.x - by.0 / v.zoom, v.y - by.1 / v.zoom);
                        r.boards.desk.view_moved(cx);
                    });
                }
            }
            Some(Drag::Pictures { from, pressed, moved, ids, .. }) => {
                *moved |= apart(*pressed, at) >= SLACK;
                if *moved {
                    let to = view.on_board(at);
                    let by = (to.0 - from.0, to.1 - from.1);
                    self.rosier.update(cx, |r, cx| {
                        r.boards.desk.board.drag_to(ids, by);
                        cx.notify();
                    });
                }
            }
            Some(Drag::Size { id, corner }) => {
                let (id, corner) = (*id, *corner);
                self.rosier.update(cx, |r, cx| {
                    let to = r.boards.desk.board.view.on_board(at);
                    r.boards.desk.board.size_to(id, corner, to);
                    cx.notify();
                });
            }
            Some(Drag::Out) => {}
            Some(Drag::Band { from, now, also }) => {
                self.rosier.update(cx, |r, cx| {
                    *now = r.boards.desk.board.view.on_board(at);
                    r.boards.desk.picked =
                        r.boards.desk.board.within(between(*from, *now), !r.boards.desk.notes_hidden);
                    r.boards.desk.picked.extend(also.iter().copied());
                    cx.notify();
                });
            }
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(Drag::Pictures { moved, was_picked, more, on, .. }) => {
                if moved {
                    self.on_board(|b| b.desk.board.drag_ended(), cx);
                } else {
                    self.rosier.update(cx, |r, cx| {
                        r.boards.desk.board.drag_dropped();
                        // A second click with Shift takes it from those picked, and a
                        // plain one on one of several picks it alone.
                        if more && was_picked {
                            r.boards.desk.picked.remove(&on);
                        } else if !more {
                            r.boards.desk.picked = HashSet::from([on]);
                        }
                        cx.notify();
                    });
                }
            }
            Some(Drag::Size { .. }) => self.on_board(|b| b.desk.board.drag_ended(), cx),
            Some(Drag::View { picks: Some(hit), more, .. }) => {
                self.rosier.update(cx, |r, cx| {
                    let picked = &mut r.boards.desk.picked;
                    match hit {
                        Some(id) if more && picked.contains(&id) => _ = picked.remove(&id),
                        Some(id) => {
                            if !more {
                                picked.clear();
                            }
                            picked.insert(id);
                        }
                        None => picked.clear(),
                    }
                    cx.notify();
                });
            }
            Some(Drag::View { .. } | Drag::Band { .. } | Drag::Out) | None => {}
        }
        cx.notify();
    }

    pub(super) fn zoom(&mut self, by: f32, at: (f32, f32), cx: &mut Context<Self>) {
        self.awake = Instant::now();
        self.rosier.update(cx, |r, cx| {
            if r.boards.desk.looking.is_none() {
                r.boards.desk.board.view.zoom_at(at, by);
                r.boards.desk.view_moved(cx);
            }
        });
    }

    pub(super) fn scrolled(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let y = match ev.delta {
            ScrollDelta::Lines(l) => l.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / 40.0,
        };
        let (px, py) = self.local(ev.position);
        self.zoom(1.15f32.powf(y.clamp(-6.0, 6.0)), (px, py - BAR), cx);
    }
}

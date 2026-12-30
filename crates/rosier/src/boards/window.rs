//! Where the board is: beside the library, in a window of its own, or away.

use super::*;
use crate::app::{Base, Rosier};
use crate::session::BoardSide;

/// How long the board's window stays black as rosier locks, before it closes.
const CLOSED_AFTER: Duration = Duration::from_millis(80);

/// How close to the right edge of the main window the board's goes back into it.
const HOME: f32 = 160.0;

impl Boards {
    /// Whether a window of its own is open for the board.
    pub(crate) fn has_window(&self) -> bool {
        self.window.is_some()
    }

    /// Takes over where the board was in the last session.
    pub(crate) fn restore(&mut self, side: &BoardSide) {
        (self.apart, self.dock_w) = (side.apart, side.width as f32);
    }

    /// Does not open the board of the last session yet. The one beside the library comes with
    /// that, and the window, `at` its place, with the next start.
    pub(crate) fn wait(&mut self, at: Option<[i32; 4]>, side: &BoardSide) {
        (self.waits, self.dock_waits) = (at, side.open && !side.apart);
    }

    /// Where the window is to be at the next start, if it waits for that.
    pub(crate) fn waits_for_next_start(&self) -> Option<[i32; 4]> {
        self.waits
    }

    /// Whether the board beside the library waited for it, which it does no more.
    pub(crate) fn takes_place_now(&mut self) -> bool {
        std::mem::take(&mut self.dock_waits)
    }
}

impl Boards {
    pub(crate) fn board_held_over(&mut self, at: gpui::Point<Pixels>, main: Bounds<Pixels>, cx: &mut Context<Rosier>) {
        let edge = gpui::px(HOME);
        let near = at.x > main.right() - edge && at.x < main.right() + edge / 2.0;
        let homing = near && at.y > main.top() && at.y < main.bottom();
        if self.homing != homing {
            self.homing = homing;
            cx.notify();
        }
    }

    /// Whether the board is on screen, for the button on the tiles.
    pub(crate) fn board_open(&self) -> bool {
        self.window.is_some() || self.dock.is_some()
    }

    /// Gives the board that is on screen the keys.
    pub(crate) fn board_takes_keys(&mut self, cx: &mut Context<Rosier>) {
        if let Some(window) = self.window {
            cx.defer(move |app| _ = window.update(app, |_, window, _| window.activate_window()));
        } else if let Some(dock) = &self.dock {
            dock.update(cx, |board, cx| board.wants_keys(cx));
        }
    }
}

impl crate::window::MainWindow {
    /// The board's window is held at `at` of the desktop (see `ui::desk_scale`), by its bar. Close to the right
    /// edge of the main window, where the board was, it is about to go back.
    pub(crate) fn board_held_at(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Rosier>) {
        let Some(main) = self.main() else { return };
        let me = cx.entity();
        cx.defer(move |app| {
            let on_desk = |window: &gpui::Window| crate::ui::on_desk(window.bounds(), crate::ui::desk_scale(window));
            let Ok(main) = main.update(app, |_, window, _| on_desk(window)) else { return };
            me.update(app, |this, cx| this.boards.board_held_over(at, main, cx));
        });
    }
}

impl crate::boards::Boards {
    /// Whether the board is on screen. The viewer covers the one beside the library.
    pub(crate) fn board_seen(&self, base: &Base) -> bool {
        self.window.is_some() || self.dock.is_some() && base.screen == Screen::Browse
    }
}

impl Rosier {
    /// Where the board is, for the next start. First the place of its window, while that is open.
    pub(crate) fn board_places(&self) -> (Option<[i32; 4]>, BoardSide) {
        let whole = |p: Pixels| f32::from(p).round() as i32;
        let at = self.boards.place.filter(|_| self.board_shown());
        let at = at.map(|b| [whole(b.origin.x), whole(b.origin.y), whole(b.size.width), whole(b.size.height)]);
        let (apart, width) = (self.boards.apart, self.boards.dock_w.round() as i32);
        (at, BoardSide { apart, open: self.board_docked(), width })
    }

    /// Opens the board's window, or brings it to the front (G).
    pub(crate) fn open_board(&mut self, cx: &mut Context<Self>) {
        if self.shell.lock.is_locked() || self.boards.opening {
            return;
        }
        if let Some(window) = self.boards.window {
            cx.defer(move |app| {
                let _ = window.update(app, |_, window, _| window.activate_window());
            });
            return;
        }
        // On the first screen there is nothing to put on one, unless it was open
        // before.
        let no_library = self.base.lib.sources().is_empty() && self.base.screen == Screen::Onboarding;
        if no_library && self.boards.place.is_none() {
            return;
        }
        self.boards.have_board(&mut self.base);
        if self.boards.unread == Some(ELSEWHERE) {
            return self.board_note(ELSEWHERE, cx);
        }
        (self.boards.opened, self.boards.waits) = (self.boards.opened + 1, None);
        if !self.boards.apart {
            if self.boards.dock.is_none() {
                let (me, number) = (cx.entity(), self.boards.opened);
                self.boards.dock = Some(cx.new(|cx| BoardView::new(me, number, true, cx)));
                cx.notify();
            }
            return;
        }
        self.boards.opening = true;
        let (me, at, above) = (cx.entity(), self.boards.place, !self.boards.unpinned);
        let main = self.base.window.main();
        cx.defer(move |app| {
            let beside = main.and_then(|main| main.update(app, |_, window, _| window.bounds()).ok());
            let opening = ui::open(me.clone(), at, beside, above, app);
            app.spawn(async move |cx| {
                let opened = opening.await;
                me.update(cx, |this, cx| {
                    this.boards.opening = false;
                    this.boards.window = opened;
                    if std::mem::take(&mut this.boards.to_front)
                        && let Some(window) = opened
                    {
                        cx.defer(move |app| _ = window.update(app, |_, window, _| window.activate_window()));
                    }
                    if this.shell.lock.is_locked() {
                        this.hide_board(cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        });
    }

    /// Shows the board as someone asks for it. It begins beside the library, also when it
    /// was last closed in a window of its own. That window comes back with a start of
    /// rosier and the end of the lock alone.
    pub(crate) fn bring_board(&mut self, cx: &mut Context<Self>) {
        if self.boards.window.is_none() && !self.boards.opening && !self.shell.lock.is_locked() {
            self.boards.apart = false;
        }
        self.open_board(cx);
    }

    /// Whether the board is beside the library, also behind the lock.
    pub(crate) fn board_docked(&self) -> bool {
        !self.boards.apart && (self.boards.dock.is_some() || self.boards.ends_open || self.shell.lock.board_is_behind())
    }

    /// Shows the board, or puts it away where it is beside the library (G and the button
    /// in the title bar). From the viewer it goes to the library, which has it.
    pub(crate) fn toggle_board(&mut self, cx: &mut Context<Self>) {
        if self.boards.apart || self.boards.dock.is_none() {
            self.bring_board(cx);
        } else if self.base.screen == Screen::Browse {
            return self.close_dock(cx);
        }
        if self.boards.dock.is_some() && self.base.screen == Screen::Split {
            self.go_browse(None, cx);
        }
    }

    /// Ends what is under way on the board, saves it and lets go of its pictures.
    pub(crate) fn board_leaves_the_screen(&mut self, cx: &mut Context<Self>) {
        self.boards.board.drag_dropped();
        self.flush_board(cx);
        self.boards.drop_board_pictures(cx);
        self.boards.drop_tiny_boards(cx);
    }

    /// Takes the board from beside the library. What is on it stays.
    pub(crate) fn close_dock(&mut self, cx: &mut Context<Self>) {
        if self.boards.dock.take().is_none() {
            return;
        }
        self.board_leaves_the_screen(cx);
        // The library has the keys again.
        self.base.window.give_keys_back();
        cx.notify();
    }

    /// Makes the board a window of its own, or has it beside the library again.
    pub(crate) fn set_board_apart(&mut self, apart: bool, cx: &mut Context<Self>) {
        self.close_dock(cx);
        if let Some(window) = self.boards.window.take() {
            self.board_leaves_the_screen(cx);
            cx.defer(move |app| {
                let _ = window.update(app, |_, window, _| window.remove_window());
            });
        }
        (self.boards.apart, self.boards.homing, self.boards.to_front) = (apart, false, apart);
        self.open_board(cx);
        if !apart {
            if self.base.screen == Screen::Split {
                self.go_browse(None, cx);
            }
            self.base.window.to_front(cx);
        }
    }

    /// The board's window was let go of.
    pub(crate) fn board_let_go_of(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.boards.homing) {
            self.set_board_apart(false, cx);
        }
    }

    /// Pulled out of the main window by its bar to `at` of the screen, the board is a
    /// window of its own there.
    pub(crate) fn pull_board_out(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let size = self.boards.place.map_or(gpui::size(gpui::px(900.0), gpui::px(680.0)), |b| b.size);
        let origin = at - gpui::point(size.width / 2.0, gpui::px(ui::BAR / 2.0));
        self.boards.place = Some(Bounds { origin, size });
        self.set_board_apart(true, cx);
    }

    pub(crate) fn restore_docked_board(&mut self, cx: &mut Context<Self>) {
        if !self.shell.lock.board_comes_back() {
            self.open_board(cx);
        }
    }

    /// Whether the window is open, or comes back with the end of the lock.
    pub(crate) fn board_shown(&self) -> bool {
        self.boards.apart
            && (self.boards.window.is_some() || self.boards.ends_open || self.shell.lock.board_is_behind())
    }

    /// The board's window, to close as rosier ends. It is open again at the next
    /// start.
    pub(crate) fn board_ends(&mut self, cx: &mut Context<Self>) -> Option<WindowHandle<BoardView>> {
        self.flush_boards_at_quit(cx);
        // It holds on to rosier, which would never end with it there.
        if self.boards.dock.take().is_some() {
            self.boards.ends_open = true;
        }
        let window = self.boards.window.take()?;
        self.boards.ends_open = true;
        Some(window)
    }

    /// Opens the board's window where the last session had it.
    pub(crate) fn restore_board(&mut self, [x, y, w, h]: [i32; 4], cx: &mut Context<Self>) {
        self.boards.apart = true;
        let at = |n: i32| gpui::px(n as f32);
        self.boards.place =
            Some(Bounds { origin: gpui::point(at(x), at(y)), size: gpui::size(at(w.max(420)), at(h.max(260))) });
        if self.boards.board_open() {
            // Asked for before the library was read, it stays where it is.
            self.boards.apart = self.boards.window.is_some();
        } else if !self.shell.lock.board_comes_back() {
            self.open_board(cx);
        }
    }

    /// Closes the window as rosier locks. It opens again where it was with the
    /// unlocking.
    pub(crate) fn hide_board(&mut self, cx: &mut Context<Self>) {
        if self.boards.dock.is_some() {
            self.close_dock(cx);
            self.shell.lock.board_comes_back();
        }
        let Some(window) = self.boards.window.take() else { return };
        self.shell.lock.board_comes_back();
        self.board_leaves_the_screen(cx);
        // It is black from the next frame on. Closed right away, it would hold up the
        // lock's own picture in the main window for as long as closing takes.
        jobs::steps(cx, async move |_, cx| {
            cx.background_executor().timer(CLOSED_AFTER).await;
            let _ = window.update(cx, |_, window, _| window.remove_window());
        });
    }
}

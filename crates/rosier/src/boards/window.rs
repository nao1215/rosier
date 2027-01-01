//! Where the board is: beside the library, in a window of its own, or away.

use super::*;
use crate::app::Rosier;
use crate::home::Home;
use crate::ingest::Ingest;
use crate::navigation::Navigation;
use crate::record::Record;
use crate::session::BoardSide;
use crate::shell::Lock;
use crate::undo::Undo;
use crate::window::MainWindow;

/// Where the board is. It has a window of its own, is beside the library, or is away.
#[derive(Default)]
pub(crate) struct Stand {
    /// A window of its own has the board, when it is open and `apart`.
    pub(in crate::boards) window: Option<WindowHandle<BoardView>>,
    /// The board beside the library, when it is open and not `apart`.
    pub(in crate::boards) dock: Option<Entity<BoardView>>,
    pub(in crate::boards) apart: bool,
    /// The window was asked for just now, and takes the keys as it opens. After a start or
    /// the lock it leaves them where they are.
    pub(in crate::boards) to_front: bool,
    /// The window is held where it goes back beside the library when it is let go of.
    pub(in crate::boards) homing: bool,
    /// How wide it is there. 0 is as wide as it is at first.
    pub(in crate::boards) dock_w: f32,
    /// How wide it is drawn now, and where a drag of its edge began, with the width.
    pub(in crate::boards) dock_shown: f32,
    pub(in crate::boards) dock_drag: Option<(f32, f32)>,
    /// Where the window was when rosier ended. It was not opened again, as rosier was
    /// started to show a file, and is noted for the start after.
    pub(in crate::boards) waits: Option<[i32; 4]>,
    /// The board is to be shown beside the library once that is read.
    pub(in crate::boards) dock_waits: bool,
    pub(in crate::boards) opening: bool,
    /// Counts the windows opened. The lock closes one a moment after it is let go of.
    pub(in crate::boards) opened: u64,
    /// The size of the plane in the window, once it was drawn.
    pub(in crate::boards) plane: Option<(f32, f32)>,
    /// Where the window is, for the next start.
    pub(in crate::boards) place: Option<Bounds<Pixels>>,
    /// Its `ui::desk_scale`, once it was drawn.
    pub(in crate::boards) desk_scale: Option<f32>,
    /// rosier ends with the window open, which then comes back at the next start.
    pub(in crate::boards) ends_open: bool,
    /// Not above other windows. Said this way round for it to be so at first.
    pub(in crate::boards) unpinned: bool,
}

/// How long the board's window stays black as rosier locks, before it closes.
const CLOSED_AFTER: Duration = Duration::from_millis(80);

/// How close to the right edge of the main window the board's goes back into it.
const HOME: f32 = 160.0;

impl Stand {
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

impl Stand {
    pub(crate) fn held_over(&mut self, at: gpui::Point<Pixels>, main: Bounds<Pixels>, cx: &mut Context<Rosier>) {
        let edge = gpui::px(HOME);
        let near = at.x > main.right() - edge && at.x < main.right() + edge / 2.0;
        let homing = near && at.y > main.top() && at.y < main.bottom();
        if self.homing != homing {
            self.homing = homing;
            cx.notify();
        }
    }

    /// Whether the board is on screen, for the button on the tiles.
    pub(crate) fn is_open(&self) -> bool {
        self.window.is_some() || self.dock.is_some()
    }

    /// Gives the board that is on screen the keys.
    pub(crate) fn take_keys(&mut self, cx: &mut Context<Rosier>) {
        if let Some(window) = self.window {
            cx.defer(move |app| _ = window.update(app, |_, window, _| window.activate_window()));
        } else if let Some(dock) = &self.dock {
            dock.update(cx, |board, cx| board.wants_keys(cx));
        }
    }
}

impl MainWindow {
    /// The board's window is held at `at` of the desktop (see `ui::desk_scale`), by its bar. Close to the right
    /// edge of the main window, where the board was, it is about to go back.
    pub(crate) fn board_held_at(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Rosier>) {
        let Some(main) = self.main() else { return };
        let me = cx.entity();
        cx.defer(move |app| {
            let on_desk = |window: &gpui::Window| crate::ui::on_desk(window.bounds(), crate::ui::desk_scale(window));
            let Ok(main) = main.update(app, |_, window, _| on_desk(window)) else { return };
            me.update(app, |this, cx| this.boards.stand.held_over(at, main, cx));
        });
    }
}

impl Stand {
    /// Whether the board is on screen. The viewer covers the one beside the library.
    pub(crate) fn is_seen(&self, nav: &Navigation) -> bool {
        self.window.is_some() || self.dock.is_some() && nav.in_library()
    }
}

impl Rosier {
    /// Shows the board, or puts it away where it is beside the library (G and the button
    /// in the title bar). From the viewer it goes to the library, which has it.
    pub(crate) fn toggle_board(&mut self, cx: &mut Context<Self>) {
        // With the boards turned off, there is none to show.
        let Some(on) = self.settings.features().boards() else { return };
        if self.boards.stand.apart || self.boards.stand.dock.is_none() {
            self.board_place().bring(on, cx);
        } else if self.nav.in_library() {
            return self.boards.close_dock(&mut self.window, &mut self.ingest, &self.record, cx);
        }
        if self.boards.stand.dock.is_some() && self.nav.in_player() {
            self.screens().browse(None, cx);
        }
    }

    /// Makes the board a window of its own, or has it beside the library again.
    pub(crate) fn set_board_apart(&mut self, apart: bool, cx: &mut Context<Self>) {
        self.boards.put_away(&mut self.window, &mut self.ingest, &self.record, cx);
        (self.boards.stand.apart, self.boards.stand.homing, self.boards.stand.to_front) = (apart, false, apart);
        if let Some(on) = self.settings.features().boards() {
            self.board_place().open(on, cx);
        }
        if !apart {
            if self.nav.in_player() {
                self.screens().browse(None, cx);
            }
            self.window.to_front(cx);
        }
    }

    /// The board's window was let go of.
    pub(crate) fn board_let_go_of(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.boards.stand.homing) {
            self.set_board_apart(false, cx);
        }
    }

    /// Pulled out of the main window by its bar to `at` of the screen, the board is a
    /// window of its own there.
    pub(crate) fn pull_board_out(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let size = self.boards.stand.place.map_or(gpui::size(gpui::px(900.0), gpui::px(680.0)), |b| b.size);
        let origin = at - gpui::point(size.width / 2.0, gpui::px(ui::BAR / 2.0));
        self.boards.stand.place = Some(Bounds { origin, size });
        self.set_board_apart(true, cx);
    }
}

impl crate::boards::Boards {
    /// Ends what is under way on the board, saves it and lets go of its pictures.
    pub(crate) fn leave_the_screen(&mut self, ingest: &mut Ingest, record: &Record, cx: &mut Context<Rosier>) {
        self.desk.board.drag_dropped();
        self.flush(ingest, record, cx);
        self.drop_board_pictures(cx);
        self.gallery.drop_tiny();
    }

    /// Takes the board from beside the library. What is on it stays.
    /// Takes the board off the screen, beside the library or a window of its own.
    pub(crate) fn put_away(
        &mut self,
        window: &mut MainWindow,
        ingest: &mut Ingest,
        record: &Record,
        cx: &mut Context<Rosier>,
    ) {
        self.close_dock(window, ingest, record, cx);
        if let Some(window) = self.stand.window.take() {
            self.leave_the_screen(ingest, record, cx);
            cx.defer(move |app| {
                let _ = window.update(app, |_, window, _| window.remove_window());
            });
        }
    }

    pub(crate) fn close_dock(
        &mut self,
        window: &mut MainWindow,
        ingest: &mut Ingest,
        record: &Record,
        cx: &mut Context<Rosier>,
    ) {
        if self.stand.dock.take().is_none() {
            return;
        }
        self.leave_the_screen(ingest, record, cx);
        // The library has the keys again.
        window.give_keys_back();
        cx.notify();
    }

    /// The board's window, to close as rosier ends. It is open again at the next
    /// start.
    pub(crate) fn ends(
        &mut self,
        ingest: &mut Ingest,
        record: &Record,
        undo: &mut Undo,
        cx: &mut Context<Rosier>,
    ) -> Option<WindowHandle<BoardView>> {
        self.flush_at_quit(ingest, record, undo, cx);
        // It holds on to rosier, which would never end with it there.
        if self.stand.dock.take().is_some() {
            self.stand.ends_open = true;
        }
        let window = self.stand.window.take()?;
        self.stand.ends_open = true;
        Some(window)
    }
}

impl Stand {
    /// Where the board is, for the next start. First the place of its window, while that is open.
    pub(crate) fn places(&self, lock: &Lock) -> (Option<[i32; 4]>, BoardSide) {
        let whole = |p: Pixels| f32::from(p).round() as i32;
        let at = self.place.filter(|_| self.has_place_apart(lock));
        let at = at.map(|b| [whole(b.origin.x), whole(b.origin.y), whole(b.size.width), whole(b.size.height)]);
        let (apart, width) = (self.apart, self.dock_w.round() as i32);
        (at, BoardSide { apart, open: self.is_docked(lock), width })
    }

    /// Whether the board is beside the library, also behind the lock.
    pub(crate) fn is_docked(&self, lock: &Lock) -> bool {
        !self.apart && (self.dock.is_some() || self.ends_open || lock.board_is_behind())
    }

    /// Whether the window is open, or comes back with the end of the lock.
    pub(crate) fn has_place_apart(&self, lock: &Lock) -> bool {
        self.apart && (self.window.is_some() || self.ends_open || lock.board_is_behind())
    }
}

/// Puts the board in its place and takes it away. A lock keeps it from showing.
pub(crate) struct BoardPlace<'a> {
    lib: &'a Library,
    nav: &'a Navigation,
    record: &'a Record,
    home: &'a Home,
    undo: &'a Undo,
    ingest: &'a mut Ingest,
    window: &'a mut MainWindow,
    boards: &'a mut Boards,
    lock: &'a mut Lock,
}

impl Rosier {
    pub(crate) fn board_place(&mut self) -> BoardPlace<'_> {
        BoardPlace {
            lib: &self.lib,
            nav: &self.nav,
            record: &self.record,
            home: &self.home,
            undo: &self.undo,
            ingest: &mut self.ingest,
            window: &mut self.window,
            boards: &mut self.boards,
            lock: &mut self.shell.lock,
        }
    }
}

impl BoardPlace<'_> {
    /// Opens the board's window, or brings it to the front (G).
    pub(crate) fn open(&mut self, _: On<features::Boards>, cx: &mut Context<Rosier>) {
        let Some(unlocked) = self.lock.unlocked().filter(|_| !self.boards.stand.opening) else { return };
        if let Some(window) = self.boards.stand.window {
            cx.defer(move |app| {
                let _ = window.update(app, |_, window, _| window.activate_window());
            });
            return;
        }
        // On the first screen there is nothing to put on one, unless it was open
        // before.
        let no_library = self.lib.sources().is_empty() && self.nav.onboarding();
        if no_library && self.boards.stand.place.is_none() {
            return;
        }
        self.boards.have_board(self.record, self.home);
        if self.boards.shelf.unread == Some(ELSEWHERE) {
            return self.boards.say(self.ingest, ELSEWHERE, cx);
        }
        (self.boards.stand.opened, self.boards.stand.waits) = (self.boards.stand.opened + 1, None);
        if !self.boards.stand.apart {
            if self.boards.stand.dock.is_none() {
                let (me, number) = (cx.entity(), self.boards.stand.opened);
                self.boards.stand.dock = Some(cx.new(|cx| BoardView::new(me, number, true, cx)));
                cx.notify();
            }
            return;
        }
        self.boards.stand.opening = true;
        let (me, at, above) = (cx.entity(), self.boards.stand.place, !self.boards.stand.unpinned);
        let main = self.window.main();
        cx.defer(move |app| {
            let beside = main.and_then(|main| main.update(app, |_, window, _| window.bounds()).ok());
            let opening = ui::open(me.clone(), at, beside, above, unlocked, app);
            app.spawn(async move |cx| {
                let opened = opening.await;
                me.update(cx, |this, cx| {
                    this.boards.stand.opening = false;
                    this.boards.stand.window = opened;
                    if std::mem::take(&mut this.boards.stand.to_front)
                        && let Some(window) = opened
                    {
                        cx.defer(move |app| _ = window.update(app, |_, window, _| window.activate_window()));
                    }
                    if this.shell.lock.covers() {
                        this.board_place().hide(cx);
                    }
                    // Turned off while it opened.
                    if this.settings.features().boards().is_none() {
                        this.boards.put_away(&mut this.window, &mut this.ingest, &this.record, cx);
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
    pub(crate) fn bring(&mut self, on: On<features::Boards>, cx: &mut Context<Rosier>) {
        if self.boards.stand.window.is_none() && !self.boards.stand.opening && !self.lock.covers() {
            self.boards.stand.apart = false;
        }
        self.open(on, cx);
    }

    pub(crate) fn open_after_lock(&mut self, on: On<features::Boards>, cx: &mut Context<Rosier>) {
        if !self.lock.board_comes_back() {
            self.open(on, cx);
        }
    }

    /// Opens the board's window where the last session had it.
    pub(crate) fn restore(&mut self, on: On<features::Boards>, [x, y, w, h]: [i32; 4], cx: &mut Context<Rosier>) {
        self.boards.stand.apart = true;
        let at = |n: i32| gpui::px(n as f32);
        self.boards.stand.place =
            Some(Bounds { origin: gpui::point(at(x), at(y)), size: gpui::size(at(w.max(420)), at(h.max(260))) });
        if self.boards.stand.is_open() {
            // Asked for before the library was read, it stays where it is.
            self.boards.stand.apart = self.boards.stand.window.is_some();
        } else if !self.lock.board_comes_back() {
            self.open(on, cx);
        }
    }

    /// Closes the window as rosier locks. It opens again where it was with the
    /// unlocking.
    pub(crate) fn hide(&mut self, cx: &mut Context<Rosier>) {
        if self.boards.stand.dock.is_some() {
            self.boards.close_dock(self.window, self.ingest, self.record, cx);
            self.lock.board_comes_back();
        }
        let Some(window) = self.boards.stand.window.take() else { return };
        self.lock.board_comes_back();
        self.boards.leave_the_screen(self.ingest, self.record, cx);
        // It is black from the next frame on. Closed right away, it would hold up the
        // lock's own picture in the main window for as long as closing takes.
        jobs::steps(cx, async move |_, cx| {
            cx.background_executor().timer(CLOSED_AFTER).await;
            let _ = window.update(cx, |_, window, _| window.remove_window());
        });
    }

    /// Leaves the boards to another rosier once this one shows none and all is saved.
    /// Nothing is lost here by it, should no other want them.
    pub(crate) fn let_go(&mut self) {
        let b = &mut *self.boards;
        let busy = b.stand.window.is_some()
            || b.stand.dock.is_some()
            || b.stand.opening
            || b.work.measuring > 0
            || b.shelf.aside.is_some()
            || b.shelf.saving.owes();
        let locked = self.lock.board_is_behind();
        if b.shelf.held.is_none() || busy || locked || b.desk.view_unsaved || self.undo.board().is_some() || b.private()
        {
            return;
        }
        b.put_by();
        b.shelf.loaded = false;
        b.desk.turn += 1;
        b.shelf.held = None;
    }
}

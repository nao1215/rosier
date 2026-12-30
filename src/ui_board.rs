//! The board's window (#456). Pictures lie on it wherever the user put them, each at
//! its own size.
//!
//! What is on the board belongs to `Rosier` (`app::boards`), and this window draws it
//! and hands on what is done to it. All of it works with the tip of a pen alone, so
//! everything that has a key has a button too.

mod bars;
pub(crate) use items::{note_says, sticky};
mod items;
mod keys;
mod pointer;
mod window;
mod writing;

pub use window::open;

use pointer::watch_pointer;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Div, Entity, ExternalPaths, FocusHandle, Focusable as _,
    KeyDownEvent, MouseButton, MouseDownEvent, PinchEvent, Pixels, ScrollEvent, SharedString, Window, div, prelude::*,
    px,
};

use crate::app::Rosier;
use crate::app::boards::{Boards, Draft, Shows};
use crate::assets::Icon;
use crate::board::{CLEAR, Corner, Item, Rect, Source, View};
use crate::i18n::{t, tf};
use crate::search::{SearchEvent, SearchInput};
use crate::ui::{DrawnAs as _, icon, tip};
use crate::ui_note::{NoteEvent, NoteInput};
use crate::{pip, theme};

const TITLE: &str = "Rosier Board";
/// How high the bar at the top is.
pub(crate) const BAR: f32 = 42.0;
/// How far from a corner it is taken hold of. Wide enough for a pen.
const HOLD: f32 = 14.0;
/// How far the pointer goes before a press is a drag.
const SLACK: f32 = 4.0;
/// How long the buttons stay once nothing touches the board. A shot of them may take
/// longer (see `controls_idle`).
fn awake_for() -> Duration {
    crate::app::controls_idle().max(Duration::from_secs(4))
}
/// How large a board is in the list of them.
const SMALL_BOARD: f32 = 48.0;
/// How large the text of a sticky note is, the room around it and how large a new one
/// is, all at 100%.
const NOTE_TEXT: f32 = 17.0;
const NOTE_PAD: f32 = 10.0;
const NOTE_SIZE: (f32, f32) = (170.0, 110.0);
/// The colors of the sticky notes, and what is written on them with. After them comes
/// `CLEAR`, which has no paper.
const NOTES: [u32; 5] = [0xfadd6e, 0xf7a8be, 0x96ccf0, 0xacdca0, 0xeceae4];
const NOTE_INK: u32 = 0x282622;

const CORNERS: [Corner; 4] = [
    Corner { right: false, bottom: false },
    Corner { right: true, bottom: false },
    Corner { right: false, bottom: true },
    Corner { right: true, bottom: true },
];

/// A tile of the library on its way to the board.
pub struct TileDrag {
    /// The one held. Those picked with it are in `Boards::dragged`.
    pub own: std::path::PathBuf,
}

/// The picture of the tile under the pointer as it is dragged.
pub struct TileGhost {
    pub image: Option<Arc<gpui::RenderImage>>,
    /// How many are dragged with it.
    pub many: usize,
    /// The window it is dragged in. gpui draws it in every one.
    pub of: gpui::WindowId,
    pub rosier: gpui::WeakEntity<Rosier>,
}

/// `image`, as large as it is under the pointer, with how `many` it stands for.
fn ghost(image: Option<&Arc<gpui::RenderImage>>, many: usize) -> Div {
    const LONG: f32 = 132.0;
    let (w, h) = image.map_or((LONG, LONG), |i| crate::render_images::size_of(i));
    let by = LONG / w.max(h).max(1.0);
    let (w, h) = (w * by, h * by);
    div()
        .w(px(w))
        .h(px(h))
        .opacity(0.85)
        .shadow_lg()
        .bg(theme::raised())
        .children(image.map(|image| crate::ui::media(image, w, h, true, Some(0), false)))
        .when(many > 1, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(-8.0))
                    .right(px(-8.0))
                    .px_2()
                    .rounded_full()
                    .bg(theme::media_accent())
                    .text_sm()
                    .text_color(gpui::white())
                    .child(many.to_string()),
            )
        })
}

impl Render for TileGhost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // gpui goes on drawing it over all else until the button is let go of, also over the
        // lock (see `drop_dragged_tiles`).
        let dragged = self.rosier.read_with(cx, |r, _| r.boards.dragged.is_some()).unwrap_or(false);
        if dragged && window.window_handle().window_id() == self.of {
            ghost(self.image.as_ref(), self.many)
        } else {
            div()
        }
    }
}

/// What the pressed pointer does.
#[derive(Clone, Debug)]
enum Drag {
    /// Moves the view. `picks` is what a press without a move picks.
    View {
        last: (f32, f32),
        picks: Option<Option<u64>>,
        more: bool,
    },
    Pictures {
        /// The point of the board taken hold of, which stays under the pointer as the
        /// view zooms.
        from: (f32, f32),
        /// Where in the window that was.
        pressed: (f32, f32),
        moved: bool,
        was_picked: bool,
        more: bool,
        on: u64,
        /// Those that are moved, whatever is picked meanwhile.
        ids: HashSet<u64>,
    },
    Size {
        id: u64,
        corner: Corner,
    },
    /// Pulls the board from beside the library, out of the window.
    Out,
    /// Picks what the rectangle from there covers.
    Band {
        from: (f32, f32),
        now: (f32, f32),
        also: HashSet<u64>,
    },
}

/// What is being written.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Writes {
    Note(u64),
    /// A note that is not there yet, at this place of the board and in this color.
    New(Rect, u8),
    Name,
}

/// Where it is written.
enum Field {
    Name(Entity<SearchInput>),
    Note(Entity<NoteInput>),
}

impl Field {
    fn focus(&self, cx: &App) -> FocusHandle {
        match self {
            Field::Name(input) => input.focus_handle(cx),
            Field::Note(input) => input.focus_handle(cx),
        }
    }
}

pub struct BoardView {
    rosier: Entity<Rosier>,
    /// Beside the library, in the main window. Else it has a window to itself.
    docked: bool,
    /// Where it was drawn last in the window.
    area: Bounds<Pixels>,
    /// Where the bar was pressed, while the system moves the window by it.
    held_at: Option<gpui::Point<Pixels>>,
    /// Where the name in it is pressed, which moves the window as well.
    name_held: Option<gpui::Point<Pixels>>,
    focus: FocusHandle,
    drag: Option<Drag>,
    /// The button that holds what is dragged. Only its release ends that.
    held_by: MouseButton,
    /// Where the pointer is over the board, from the top left of the window.
    pointer: (f32, f32),
    menu: bool,
    /// It was drawn with the list of boards open.
    had_menu: bool,
    /// The "…" menu of the bar at the bottom is open.
    more: bool,
    help: bool,
    help_scroll: gpui::ScrollHandle,
    writing: Option<(Writes, Field)>,
    /// The name is written, and a press is under way that is not in its box.
    leaves_name: bool,
    /// The writing ended in this box. If that had the keys, the board has them again.
    keys_back: Option<FocusHandle>,
    /// The keys are to go to the board, whoever has them.
    asked_for_keys: bool,
    /// What was brought into view as it was drawn, until it is known that the board was as
    /// large as it was taken to be.
    revealed: Option<HashSet<u64>>,
    /// The board that is written on and dragged (see `Boards::turn`). What was begun is
    /// not done to another.
    turn: u64,
    /// A line that says why something was not done.
    says: Option<(&'static str, Instant)>,
    awake: Instant,
    /// The buttons were not faded yet when it was drawn last.
    drawn_awake: bool,
}

fn point_of(p: gpui::Point<Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
}

fn apart(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// How large the text of notes is drawn at `zoom`. It can be read in the smallest view.
fn note_zoom(zoom: f32) -> f32 {
    zoom.max(0.2)
}

/// The rectangle between two points.
fn between(a: (f32, f32), b: (f32, f32)) -> Rect {
    (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

impl BoardView {
    /// Window number `number`, or beside the library with `docked`.
    pub(crate) fn new(rosier: Entity<Rosier>, number: u64, docked: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&rosier, |_, _, cx| cx.notify()).detach();
        let r = rosier.clone();
        cx.on_release(move |_, app| {
            // Deferred: the window may close while Rosier is mid-update.
            app.defer(move |app| {
                r.update(app, |this, cx| {
                    // Let go of by the lock already, and another may be open since.
                    if docked || this.boards.window.is_none() || this.boards.opened != number {
                        return;
                    }
                    this.boards.window = None;
                    // Closed in the middle of a drag, or as a note was written.
                    this.board_leaves_the_screen(cx);
                    cx.notify();
                });
            });
        })
        .detach();
        // Wakes up for the buttons to fade while nothing else redraws, and looks for
        // files that were away.
        cx.spawn(async move |this, cx| {
            for k in 1u32.. {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let alive = this.update(cx, |this, cx| {
                    let sleeps = this.drawn_awake && this.awake.elapsed() >= awake_for();
                    if this.says.take_if(|(_, at)| at.elapsed() >= awake_for()).is_some() || sleeps {
                        cx.notify();
                    }
                    if this.rosier.update(cx, |r, _| r.look_if_boards_are_saved()) {
                        cx.notify();
                    }
                    // Where it is looked at from is kept soon after it moved.
                    if k.is_multiple_of(2) && this.drag.is_none() {
                        this.rosier.update(cx, |r, _| r.save_board_view());
                    }
                    if k.is_multiple_of(10) {
                        this.rosier.update(cx, |r, cx| r.look_after_board(cx));
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        BoardView {
            rosier,
            docked,
            area: Bounds::default(),
            held_at: None,
            name_held: None,
            focus: cx.focus_handle(),
            drag: None,
            held_by: MouseButton::Left,
            pointer: (0.0, 0.0),
            menu: false,
            had_menu: false,
            more: false,
            help: false,
            help_scroll: gpui::ScrollHandle::new(),
            writing: None,
            leaves_name: false,
            keys_back: None,
            asked_for_keys: false,
            revealed: None,
            turn: 0,
            says: None,
            awake: Instant::now(),
            drawn_awake: true,
        }
    }

    /// Whether a note, a heading or a name is being written.
    pub(crate) fn writes(&self) -> bool {
        self.writing.is_some()
    }

    /// Whether a key would go nowhere, for the tests. Something is written, and the board
    /// around it has the keys.
    #[cfg(test)]
    pub(crate) fn loses_keys(&self, window: &Window) -> bool {
        self.writing.is_some() && self.focus.is_focused(window)
    }

    #[cfg(test)]
    pub(crate) fn note_input(&self) -> Option<Entity<NoteInput>> {
        match &self.writing {
            Some((_, Field::Note(input))) => Some(input.clone()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn drags(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn say(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.says = Some((key, Instant::now()));
        cx.notify();
    }

    /// Does `change` to the board, which is saved when it says that something changed.
    fn on_board(&mut self, change: impl FnOnce(&mut Boards) -> bool, cx: &mut Context<Self>) {
        self.rosier.update(cx, |r, cx| r.on_board(change, cx));
    }

    /// The system moved the window. Held at the right edge of the main one, it goes back
    /// there when it is let go of.
    fn window_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = self.held_at.filter(|_| cx.compositor_name() != "Wayland") else { return };
        let at = (window.bounds().origin + held) * crate::ui::desk_scale(window);
        self.rosier.update(cx, |r, cx| r.board_held_at(at, cx));
    }

    /// The size of the plane.
    fn plane(&self, window: &Window) -> (f32, f32) {
        let size = if self.docked { self.area.size } else { window.viewport_size() };
        (f32::from(size.width), (f32::from(size.height) - BAR).max(1.0))
    }

    /// Where `p` of the window is, from the top left of the board.
    fn local(&self, p: gpui::Point<Pixels>) -> (f32, f32) {
        point_of(if self.docked { p - self.area.origin } else { p })
    }

    pub(crate) fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// The bounds the board is drawn at, which a view inside another learns only then.
    fn measure(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity().downgrade();
        gpui::canvas(
            move |bounds, _, app| {
                let moved = view.update(app, |this, cx| {
                    let moved = std::mem::replace(&mut this.area, bounds) != bounds;
                    // It was shown in a board of another size.
                    if let Some(shown) = this.revealed.take().filter(|_| moved) {
                        this.rosier.update(cx, |r, _| _ = r.boards.show.get_or_insert(shown));
                    }
                    moved
                });
                // While it draws, gpui does not hear that it has to draw again.
                if moved.unwrap_or(false) {
                    let view = view.clone();
                    app.defer(move |app| _ = view.update(app, |_, cx| cx.notify()));
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn view(&self, cx: &App) -> View {
        self.rosier.read(cx).boards.board.view
    }

    /// Gives the keys to what is pressed on the board, also by a button that keeps the
    /// press to itself. A note that is written goes on.
    fn takes_keys(&self, cx: &Context<Self>) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(|this, ev: &MouseDownEvent, window, cx| match &this.writing {
            None => window.focus(&this.focus, cx),
            // The name is done with a press of the left button outside of its box, whatever
            // is pressed there, and goes on with the other buttons.
            Some((_, Field::Name(_))) if ev.button == MouseButton::Left => {
                this.leaves_name = true;
                cx.defer_in(window, |this, _, cx| {
                    if std::mem::take(&mut this.leaves_name) {
                        this.finish_writing(true, cx);
                    }
                });
            }
            Some((_, field)) => {
                window.focus(&field.focus(cx), cx);
                window.prevent_default();
            }
        })
    }

    /// Nothing was done here since `then`, for the tests.
    #[cfg(test)]
    pub(crate) fn sleep_since(&mut self, then: Instant) {
        self.awake = then;
    }

    /// Shows all of the board.
    fn show_all(&mut self, window: &Window, cx: &mut Context<Self>) {
        let plane = self.plane(window);
        self.rosier.update(cx, |r, cx| {
            let around = r.boards.board.bounds(None).unwrap_or((0.0, 0.0, plane.0, plane.1));
            r.boards.board.view.show(around, plane);
            r.board_view_moved(cx);
        });
    }

    /// Fills the window with picture `id`, or goes back to the board.
    fn look_at(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        self.rosier.update(cx, |r, cx| {
            r.boards.looking = id.filter(|id| r.can_look_at(*id));
            if let Some(id) = r.boards.looking {
                r.boards.picked = HashSet::from([id]);
            }
            cx.notify();
        });
    }

    /// Goes to the picture added after the one looked at, or before it.
    fn look_on(&mut self, forward: bool, cx: &mut Context<Self>) {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let all = b.board.as_added();
        let Some(at) = b.looking.and_then(|id| all.iter().position(|&k| k == id)) else { return };
        let n = all.len();
        // The next that may be shown, also from one that was hidden meanwhile.
        let next = (1..=n).map(|k| all[if forward { at + k } else { at + n - k } % n]).find(|id| r.can_look_at(*id));
        self.look_at(next, cx);
    }

    fn open_in_panes(&mut self, cx: &mut Context<Self>) {
        let n = self.rosier.read(cx).boards.picked_count();
        if n > 4 {
            return self.say("board.fewer", cx);
        }
        if n > 0 && !self.rosier.update(cx, |r, cx| r.board_to_panes(cx)) {
            self.say("board.unreadable", cx);
        }
    }

    fn padlock(&mut self, cx: &mut Context<Self>) {
        self.finish_writing(true, cx);
        self.drag = None;
        self.on_board(
            |b| {
                b.board.drag_dropped();
                b.board.locked = !b.board.locked;
                true
            },
            cx,
        );
    }

    fn pin(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !pip::can_be_above(cx) {
            return self.say("board.pin-elsewhere", cx);
        }
        let above = self.rosier.update(cx, |r, cx| {
            r.boards.unpinned = !r.boards.unpinned;
            cx.notify();
            !r.boards.unpinned
        });
        pip::set_above(window, TITLE, above, cx);
    }

    /// Has the keys go to the board with the next drawing.
    pub(crate) fn wants_keys(&mut self, cx: &mut Context<Self>) {
        self.asked_for_keys = true;
        cx.notify();
    }

    /// Applies `change` to the picked items, unless the board is locked.
    fn change_picked(&mut self, change: impl FnOnce(&mut Boards) -> bool, cx: &mut Context<Self>) {
        if self.rosier.read(cx).boards.board.locked {
            return self.say("board.closed", cx);
        }
        self.on_board(change, cx);
    }

    /// Turns or mirrors the pictures picked.
    fn turn(&mut self, by: u8, cx: &mut Context<Self>) {
        self.change_picked(|b| b.board.turn(&b.picked, by), cx);
    }

    /// Shows the pictures picked in black and white, or in color again.
    fn toggle_gray(&mut self, cx: &mut Context<Self>) {
        self.change_picked(|b| b.board.toggle_gray(&b.picked), cx);
    }

    /// Lines up the pictures picked, or all of them when there are not two, which are then
    /// all in view. What was pasted last is still picked, alone.
    fn tidy(&mut self, window: &Window, cx: &mut Context<Self>) {
        let b = &self.rosier.read(cx).boards;
        if b.board.locked {
            return self.say("board.closed", cx);
        }
        let all = b.picked_count() < 2;
        self.on_board(|b| b.board.tidy((!all).then_some(&b.picked)), cx);
        if all {
            self.show_all(window, cx);
        }
    }

    fn take_off(&mut self, cx: &mut Context<Self>) {
        self.change_picked(|b| b.board.take_off(&b.picked), cx);
    }
}

impl BoardView {
    /// Catches up with what changed since the last frame. `plane` is the size of the board on
    /// screen.
    fn settle(&mut self, plane: (f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        let turn = self.rosier.read(cx).boards.turn;
        if self.turn != turn {
            // Another board, on which nothing was begun yet.
            self.turn = turn;
            self.drag = None;
            self.keys_back = self.writing.take().map(|(_, field)| field.focus(cx)).or(self.keys_back.take());
        }
        // Pressed in the library since, that keeps the keys.
        if let Some(of) = self.keys_back.take()
            && window.focused(cx).is_none_or(|now| now == of)
        {
            window.focus(&self.focus, cx);
        }
        if std::mem::take(&mut self.asked_for_keys) {
            // A note that is still written goes on.
            let to = self.writing.as_ref().map_or_else(|| self.focus.clone(), |(_, field)| field.focus(cx));
            window.focus(&to, cx);
        }
        let scale = window.scale_factor();
        self.revealed = self.rosier.update(cx, |r, cx| {
            theme::set_light(r.light_scheme(window));
            let b = &mut r.boards;
            // What was just put there is in view, with all the rest if it was not.
            let show = b.show.take();
            if let Some(added) = &show
                && let Some(around) = b.board.bounds(Some(added))
            {
                b.board.view.reveal(around, plane);
                b.view_unsaved = true;
            }
            r.read_board_pictures(plane, scale, cx);
            if !self.docked {
                r.boards.place = Some(window.bounds());
                r.boards.desk_scale = Some(crate::ui::desk_scale(window));
            }
            r.boards.plane = Some(plane);
            show
        });
        // Another view of the board may have its list open.
        if !self.menu && std::mem::take(&mut self.had_menu) {
            self.rosier.update(cx, |r, cx| r.drop_tiny_boards(cx));
        }
        self.had_menu |= self.menu;
        let b = &self.rosier.read(cx).boards;
        self.more &= !b.picked.is_empty() && !b.board.locked && b.looking.is_none();
        self.drawn_awake = self.awake.elapsed() < awake_for();
    }

    /// The box drawn while dragging to pick several items.
    fn band(&self, cx: &Context<Self>) -> Option<Div> {
        let Some(Drag::Band { from, now, .. }) = &self.drag else { return None };
        let (x, y, w, h) = self.rosier.read(cx).boards.board.view.on_screen(between(*from, *now));
        let band = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        Some(band.bg(theme::accent_soft()).border_1().border_color(theme::accent()))
    }

    /// The message at the top, such as after deleting a board.
    fn said(&self, cx: &Context<Self>) -> Option<Div> {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let stays = b.unread.or_else(|| b.unsaved().then_some("board.unsaved"));
        let line = self
            .says
            .map(|(key, _)| key)
            .or(stays)
            .map(|key| t(key).to_string())
            .or_else(|| r.saver.save_error.clone());
        let deleted = b.deleted.as_ref().map(|(_, name, _)| {
            div().flex().flex_row().items_center().gap_2().child(tf("board.deleted", &[("name", name.clone())])).child(
                crate::ui::button("board-undelete")
                    .h(px(26.0))
                    .bg(theme::raised_active())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(t("board.undo"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rosier.update(cx, |r, cx| r.bring_board_back(cx));
                    })),
            )
        });
        (line.is_some() || deleted.is_some()).then(|| {
            div().absolute().top(px(10.0)).left_0().w_full().flex().justify_center().child(
                crate::ui::menu_surface()
                    .px_3()
                    .py_1p5()
                    .text_sm()
                    .text_color(theme::text())
                    .children(line)
                    .children(deleted),
            )
        })
    }

    fn cursor(&self, cx: &Context<Self>) -> CursorStyle {
        let over_corner = self.corner_at(self.pointer, cx).map(|(_, c)| c);
        let corner = match &self.drag {
            Some(Drag::Size { corner, .. }) => Some(*corner),
            None => over_corner,
            _ => None,
        };
        match corner {
            Some(c) if c.right == c.bottom => CursorStyle::ResizeUpLeftDownRight,
            Some(_) => CursorStyle::ResizeUpRightDownLeft,
            None if matches!(self.drag, Some(Drag::View { .. })) => CursorStyle::ClosedHand,
            None => CursorStyle::Arrow,
        }
    }
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.docked && self.area.size.width <= px(0.0) {
            // Measured first, and drawn in the next frame.
            return div().id("board").size_full().bg(theme::board()).child(self.measure(cx));
        }
        let plane = self.plane(window);
        let r = self.rosier.read(cx);
        if r.shell.locked.is_some() {
            // It closes in a moment, and nothing of it shows until then.
            return div().id("board").size_full().bg(gpui::black());
        }
        self.settle(plane, window, cx);
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let awake = self.drawn_awake
            || self.drag.is_some()
            || self.menu
            || self.more
            || self.writing.is_some()
            || b.board.items().is_empty();
        let near = |i: &&Arc<Item>| {
            let (x, y, w, h) = b.board.view.on_screen((i.x, i.y, i.w, i.h));
            x < plane.0 && y < plane.1 && x + w > 0.0 && y + h > 0.0
        };
        let drawn = |i: &Arc<Item>| self.item(i, cx).into_iter().chain(self.frame(i, cx));
        let items: Vec<AnyElement> = b.board.items().iter().filter(near).flat_map(drawn).collect();
        let written = self.written_note(cx);
        let note_bar = self.note_bar(plane, written.as_ref().map(|(r, _)| *r), cx);
        let some = !b.board.items().is_empty();
        div()
            .id("board")
            .track_focus(&self.focus)
            // Beside the library, its window has heard it.
            .when(!self.docked, |d| {
                d.capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                    this.rosier.update(cx, |r, _| r.key_goes_down(ev));
                }))
            })
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, cx| this.rosier.update(cx, |r, _| r.key_went_up())))
            .capture_any_mouse_down(self.takes_keys(cx))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme::board())
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // The box itself empties with the first Esc.
                // While the IME composes, the key is the IME's.
                let name = |f: &Field| matches!(f, Field::Name(input) if !input.read(cx).composes());
                if ev.keystroke.key == "escape" && this.writing.as_ref().is_some_and(|(_, f)| name(f)) {
                    this.finish_writing(false, cx);
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }
            }))
            .when(self.docked, |d| d.child(self.measure(cx)))
            .when(!self.docked, |d| {
                d.child(crate::ui_lock::watch_mouse(self.rosier.downgrade())).child(crate::ui::files_after_a_key())
            })
            .child(
                div()
                    .id("board-plane")
                    .floats_as(|| "board-plane".into())
                    .absolute()
                    .top(px(BAR))
                    .left_0()
                    .w(px(plane.0))
                    .h(px(plane.1))
                    .overflow_hidden()
                    .cursor(self.cursor(cx))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::pressed))
                    .on_mouse_down(MouseButton::Middle, cx.listener(Self::pressed))
                    .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| this.scrolled(ev, cx)))
                    .on_pinch(cx.listener(|this, ev: &PinchEvent, _, cx| {
                        let (x, y) = this.local(ev.position);
                        this.zoom(1.0 + ev.delta, (x, y - BAR), cx);
                    }))
                    .when(self.docked, |d| d.drag_over::<TileDrag>(|style, _, _, _| style.bg(theme::accent_soft())))
                    .when(b.over.is_some() || b.above, |d| d.bg(theme::accent_soft()))
                    .on_drop(cx.listener(|this, _: &TileDrag, window, cx| {
                        let (x, y) = this.local(window.mouse_position());
                        let at = this.view(cx).on_board((x, y - BAR));
                        this.finish_writing(true, cx);
                        window.focus(&this.focus, cx);
                        this.rosier.update(cx, |r, cx| {
                            if let Some((paths, _)) = r.boards.dragged.take() {
                                r.drop_tiles(&paths, Some(at), cx);
                            }
                        });
                    }))
                    .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(theme::accent_soft()))
                    .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                        let (x, y) = this.local(window.mouse_position());
                        let at = this.view(cx).on_board((x, y - BAR));
                        this.finish_writing(true, cx);
                        window.focus(&this.focus, cx);
                        this.rosier.update(cx, |r, cx| r.drop_files_on_board(files.paths(), at, cx));
                    }))
                    .when(!some, |d| d.child(self.empty(plane)))
                    .children(items)
                    .children(self.corners(cx))
                    .children(self.band(cx))
                    // A tile dragged here from the main window.
                    .children(b.over.map(|(x, y)| {
                        let image = b.dragged.as_ref().and_then(|(_, image)| image.as_ref());
                        ghost(image, b.dragged.as_ref().map_or(1, |(all, _)| all.len()))
                            .absolute()
                            .left(px(x + 4.0))
                            .top(px(y - BAR + 4.0))
                    }))
                    .children(b.looking.map(|id| self.closer(id, plane, cx)))
                    .children(written.map(|(_, note)| note))
                    .children(note_bar)
                    .children(self.drop_hint(cx))
                    .children(self.said(cx))
                    .when(awake, |d| d.children(self.picked_bar(cx)).children(self.tidy_bar(cx)))
                    // A narrow window has room for one of the two.
                    .when(awake && some && b.looking.is_none() && (plane.0 > 480.0 || b.picked.is_empty()), |d| {
                        d.child(self.zoom_bar(cx))
                    }),
            )
            .child(watch_pointer(cx.entity().downgrade()))
            .child(self.bar(window, cx).when(!awake, |d| d.opacity(0.35)))
            .when(self.menu, |d| d.child(self.name_menu(plane.1 - 12.0, cx)))
            .when(self.help, |d| d.child(self.help_card(plane.0, cx)))
            .children((!self.docked).then(|| crate::ui::resize_edges(window)).into_iter().flatten())
    }
}

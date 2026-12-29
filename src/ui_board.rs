//! The board's window (#456). Pictures lie on it wherever the user put them, each at
//! its own size.
//!
//! What is on the board belongs to `Rosier` (`app::boards`), and this window draws it
//! and hands on what is done to it. All of it works with the tip of a pen alone, so
//! everything that has a key has a button too.

mod bars;
pub(crate) use items::{note_says, sticky};
mod items;
mod writing;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Div, Entity, ExternalPaths, FocusHandle, Focusable as _,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, PinchEvent, Pixels,
    ScrollDelta, ScrollEvent, SharedString, Task, Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*,
    px, size,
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
pub(crate) fn note_zoom(zoom: f32) -> f32 {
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

    /// The corner of the only picture picked that is at `at` of the window.
    fn corner_at(&self, at: (f32, f32), cx: &App) -> Option<(u64, Corner)> {
        let b = &self.rosier.read(cx).boards;
        if b.board.locked || b.picked.len() != 1 {
            return None;
        }
        let i = b.board.item(*b.picked.iter().next()?).filter(|i| i.source.is_some() || !b.notes_hidden)?;
        let (x, y, w, h) = b.board.view.on_screen((i.x, i.y, i.w, i.h));
        let of = |c: Corner| (if c.right { x + w } else { x }, if c.bottom { y + h } else { y });
        // Much of what is small is left to move it by.
        let inside = (x..x + w).contains(&at.0) && (y..y + h).contains(&at.1);
        let hold = if inside { HOLD.min(w.min(h) / 4.0) } else { HOLD };
        let corner = CORNERS.into_iter().rev().find(|&c| apart(of(c), at) <= hold)?;
        Some((i.id, corner))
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

    /// Whether what `button` presses now can be dragged by it. Another button may hold
    /// something already, which then goes on.
    fn may_hold(&mut self, button: MouseButton, cx: &mut Context<Self>) -> bool {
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

    fn pressed(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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
        if self.rosier.read(cx).boards.looking.is_some() {
            return;
        }
        if ev.button == MouseButton::Middle {
            self.drag = Some(Drag::View { last: at, picks: None, more: false });
            return;
        }
        let r = self.rosier.read(cx);
        let on_plane = r.boards.board.view.on_board(at);
        let (locked, hit) = (r.boards.board.locked, self.item_at(at, cx));
        if ev.click_count == 2 && !locked {
            if let Some(id) = hit {
                if self.rosier.read(cx).boards.board.item(id).is_some_and(|i| i.source.is_none()) {
                    self.write(Writes::Note(id), window, cx);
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
            if self.rosier.update(cx, |r, _| r.boards.board.drag_began()) {
                self.drag = Some(Drag::Size { id, corner });
            }
            return;
        }
        let Some(id) = hit else {
            let also = if more { self.rosier.read(cx).boards.picked.clone() } else { HashSet::new() };
            self.rosier.update(cx, |r, cx| {
                r.boards.picked.clone_from(&also);
                cx.notify();
            });
            self.drag = Some(Drag::Band { from: on_plane, now: on_plane, also });
            return;
        };
        let was_picked = self.rosier.read(cx).boards.picked.contains(&id);
        self.rosier.update(cx, |r, cx| {
            if !was_picked {
                if !more {
                    r.boards.picked.clear();
                }
                r.boards.picked.insert(id);
            }
            r.boards.board.drag_began();
            cx.notify();
        });
        let ids = self.rosier.read(cx).boards.picked.clone();
        self.drag = Some(Drag::Pictures { from: on_plane, pressed: at, moved: false, was_picked, more, on: id, ids });
    }

    /// The item at `at` of the plane in the window.
    fn item_at(&self, at: (f32, f32), cx: &App) -> Option<u64> {
        let b = &self.rosier.read(cx).boards;
        b.board.at(b.board.view.on_board(at), !b.notes_hidden)
    }

    /// Nothing was done here since `then`, for the tests.
    #[cfg(test)]
    pub(crate) fn sleep_since(&mut self, then: Instant) {
        self.awake = then;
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
                        let v = &mut r.boards.board.view;
                        (v.x, v.y) = (v.x - by.0 / v.zoom, v.y - by.1 / v.zoom);
                        r.board_view_moved(cx);
                    });
                }
            }
            Some(Drag::Pictures { from, pressed, moved, ids, .. }) => {
                *moved |= apart(*pressed, at) >= SLACK;
                if *moved {
                    let to = view.on_board(at);
                    let by = (to.0 - from.0, to.1 - from.1);
                    self.rosier.update(cx, |r, cx| {
                        r.boards.board.drag_to(ids, by);
                        cx.notify();
                    });
                }
            }
            Some(Drag::Size { id, corner }) => {
                let (id, corner) = (*id, *corner);
                self.rosier.update(cx, |r, cx| {
                    let to = r.boards.board.view.on_board(at);
                    r.boards.board.size_to(id, corner, to);
                    cx.notify();
                });
            }
            Some(Drag::Out) => {}
            Some(Drag::Band { from, now, also }) => {
                self.rosier.update(cx, |r, cx| {
                    *now = r.boards.board.view.on_board(at);
                    r.boards.picked = r.boards.board.within(between(*from, *now), !r.boards.notes_hidden);
                    r.boards.picked.extend(also.iter().copied());
                    cx.notify();
                });
            }
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(Drag::Pictures { moved, was_picked, more, on, .. }) => {
                if moved {
                    self.on_board(|b| b.board.drag_ended(), cx);
                } else {
                    self.rosier.update(cx, |r, cx| {
                        r.boards.board.drag_dropped();
                        // A second click with Shift takes it from those picked, and a
                        // plain one on one of several picks it alone.
                        if more && was_picked {
                            r.boards.picked.remove(&on);
                        } else if !more {
                            r.boards.picked = HashSet::from([on]);
                        }
                        cx.notify();
                    });
                }
            }
            Some(Drag::Size { .. }) => self.on_board(|b| b.board.drag_ended(), cx),
            Some(Drag::View { picks: Some(hit), more, .. }) => {
                self.rosier.update(cx, |r, cx| {
                    let picked = &mut r.boards.picked;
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

    fn zoom(&mut self, by: f32, at: (f32, f32), cx: &mut Context<Self>) {
        self.awake = Instant::now();
        self.rosier.update(cx, |r, cx| {
            if r.boards.looking.is_none() {
                r.boards.board.view.zoom_at(at, by);
                r.board_view_moved(cx);
            }
        });
    }

    fn scrolled(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let y = match ev.delta {
            ScrollDelta::Lines(l) => l.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / 40.0,
        };
        let (px, py) = self.local(ev.position);
        self.zoom(1.15f32.powf(y.clamp(-6.0, 6.0)), (px, py - BAR), cx);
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

    fn find_file(&mut self, id: u64, cx: &mut Context<Self>) {
        let rx =
            cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        // Rosier may end with the chooser open.
        let rosier = self.rosier.downgrade();
        let of = (id, self.turn);
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.first()
            {
                let _ = rosier.update(cx, |r, cx| r.board_file_found(of, path, cx));
            }
        })
        .detach();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, m) = (ev.keystroke.key.as_str(), ev.keystroke.modifiers);
        self.awake = Instant::now();
        // The letters of a note are the note's, and a dialog over the board has all keys.
        if self.writing.is_some() || self.docked && self.rosier.read(cx).dialog_open() {
            return;
        }
        let held = self.rosier.read(cx).key_repeats;
        if crate::ui_lock::is_lock_key(&ev.keystroke) && !held {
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
        let looking = self.rosier.read(cx).boards.looking.is_some();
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
                    r.boards.board.drag_dropped();
                    r.boards.picked.clear();
                    cx.notify();
                });
            }
            "left" | "up" if looking => self.look_on(false, cx),
            "right" | "down" if looking => self.look_on(true, cx),
            // What it would change is not on screen.
            _ if looking && ctrl => return,
            "v" if ctrl && !ev.is_held => self.paste(window, cx),
            "z" if ctrl && m.shift => self.on_board(|b| b.board.redo(), cx),
            "y" if ctrl => self.on_board(|b| b.board.redo(), cx),
            "z" if ctrl => self.on_board(|b| b.board.undo(), cx),
            "a" if ctrl => self.rosier.update(cx, |r, cx| {
                let b = &mut r.boards;
                let seen = |i: &&Arc<Item>| i.source.is_some() || !b.notes_hidden;
                b.picked = b.board.items().iter().filter(seen).map(|i| i.id).collect();
                cx.notify();
            }),
            _ if ctrl || m.alt || ev.is_held => return,
            "?" => self.help = true,
            "/" if m.shift => self.help = true,
            "z" => self.padlock(cx),
            // Beside the library it would keep all of rosier above the others.
            "t" if !self.docked => self.pin(window, cx),
            "0" if !looking => self.show_all(window, cx),
            "n" if m.shift => self.rosier.update(cx, |r, cx| r.toggle_notes(cx)),
            "n" if !looking => self.note(window, cx),
            "delete" | "backspace" if !looking => self.take_off(cx),
            "p" if !looking => self.open_in_panes(cx),
            "a" if !looking => self.tidy(window, cx),
            "space" => self.play_picked(cx),
            "r" if !looking => self.turn(if m.shift { 3 } else { 1 }, cx),
            "h" if m.shift && !looking => self.turn(crate::turn::MIRROR, cx),
            "b" if !looking => self.toggle_gray(cx),
            "tab" if !looking => self.pick_next(!m.shift, cx),
            "enter" if !looking => {
                let picked = self.rosier.read(cx).boards.picked_pictures();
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
        self.rosier.update(cx, |r, cx| r.paste_on_board(at, cx));
    }

    /// Has the keys go to the board with the next drawing.
    pub(crate) fn wants_keys(&mut self, cx: &mut Context<Self>) {
        self.asked_for_keys = true;
        cx.notify();
    }

    /// Plays or pauses the videos picked, or the one looked at (Space).
    fn play_picked(&mut self, cx: &mut Context<Self>) {
        let b = &self.rosier.read(cx).boards;
        let ids = b.looking.map_or_else(|| b.picked_pictures(), |id| vec![id]);
        self.rosier.update(cx, |r, cx| {
            for id in ids.into_iter().filter(|id| r.plays_on_board(*id)).collect::<Vec<_>>() {
                r.play_on_board(id, cx);
            }
        });
    }

    /// Picks the picture added after the one picked, or before it, and brings it into
    /// view.
    fn pick_next(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.rosier.update(cx, |r, cx| {
            let all = r.boards.board.as_added();
            let last = r.boards.picked_pictures().last().and_then(|id| all.iter().position(|k| k == id));
            let next = match last {
                Some(at) if forward => (at + 1) % all.len(),
                Some(at) => (at + all.len() - 1) % all.len(),
                None => 0,
            };
            if let Some(&id) = all.get(next) {
                r.boards.picked = HashSet::from([id]);
                r.boards.show = Some(HashSet::from([id]));
                cx.notify();
            }
        });
    }

    /// Turns or mirrors the pictures picked.
    fn turn(&mut self, by: u8, cx: &mut Context<Self>) {
        if self.rosier.read(cx).boards.board.locked {
            return self.say("board.closed", cx);
        }
        self.on_board(|b| b.board.turn(&b.picked, by), cx);
    }

    /// Shows the pictures picked in black and white, or in color again.
    fn toggle_gray(&mut self, cx: &mut Context<Self>) {
        if self.rosier.read(cx).boards.board.locked {
            return self.say("board.closed", cx);
        }
        self.on_board(|b| b.board.toggle_gray(&b.picked), cx);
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
        if self.rosier.read(cx).boards.board.locked {
            return self.say("board.closed", cx);
        }
        self.on_board(|b| b.board.take_off(&b.picked), cx);
    }
}

/// Hears the pointer everywhere in the window, over the bars too. A drag goes on
/// across them, and the buttons stay while it is on one.
fn watch_pointer(view: gpui::WeakEntity<BoardView>) -> impl IntoElement {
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

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.docked && self.area.size.width <= px(0.0) {
            // Measured first, and drawn in the next frame.
            return div().id("board").size_full().bg(theme::board()).child(self.measure(cx));
        }
        let plane = self.plane(window);
        let scale = window.scale_factor();
        let r = self.rosier.read(cx);
        if r.locked.is_some() {
            // It closes in a moment, and nothing of it shows until then.
            return div().id("board").size_full().bg(gpui::black());
        }
        let turn = r.boards.turn;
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
        let band = match &self.drag {
            Some(Drag::Band { from, now, .. }) => {
                let (x, y, w, h) = b.board.view.on_screen(between(*from, *now));
                Some(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(w))
                        .h(px(h))
                        .bg(theme::accent_soft())
                        .border_1()
                        .border_color(theme::accent()),
                )
            }
            _ => None,
        };
        let written = self.written_note(cx);
        let note_bar = self.note_bar(plane, written.as_ref().map(|(r, _)| *r), cx);
        let stays = b.unread.or_else(|| b.unsaved().then_some("board.unsaved"));
        let line =
            self.says.map(|(key, _)| key).or(stays).map(|key| t(key).to_string()).or_else(|| r.save_error.clone());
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
        let says = (line.is_some() || deleted.is_some()).then(|| {
            div().absolute().top(px(10.0)).left_0().w_full().flex().justify_center().child(
                crate::ui::menu_surface()
                    .px_3()
                    .py_1p5()
                    .text_sm()
                    .text_color(theme::text())
                    .children(line)
                    .children(deleted),
            )
        });
        let over_corner = self.corner_at(self.pointer, cx).map(|(_, c)| c);
        let corner = match &self.drag {
            Some(Drag::Size { corner, .. }) => Some(*corner),
            None => over_corner,
            _ => None,
        };
        let cursor = match corner {
            Some(c) if c.right == c.bottom => CursorStyle::ResizeUpLeftDownRight,
            Some(_) => CursorStyle::ResizeUpRightDownLeft,
            None if matches!(self.drag, Some(Drag::View { .. })) => CursorStyle::ClosedHand,
            None => CursorStyle::Arrow,
        };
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
                    .cursor(cursor)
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
                        this.rosier.update(cx, |r, cx| r.drop_files_on_board(files.paths(), Some(at), cx));
                    }))
                    .when(!some, |d| d.child(self.empty(plane)))
                    .children(items)
                    .children(self.corners(cx))
                    .children(band)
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
                    .children(says)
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

/// How much of the window has to be on a screen, for its bar to be taken hold of.
const REACH: f32 = 120.0;

/// Where the window opens. It is where it was, when its bar can be reached there, or
/// beside the main window, or in the middle where there is no room.
fn place(
    at: Option<Bounds<Pixels>>,
    beside: Option<Bounds<Pixels>>,
    screens: &[Bounds<Pixels>],
) -> Option<Bounds<Pixels>> {
    let reached = |b: &Bounds<Pixels>| {
        screens.iter().any(|s| {
            let bar = Bounds { origin: b.origin, size: size(b.size.width, px(BAR)) }.intersect(s);
            bar.size.width >= px(REACH) && bar.size.height >= px(BAR / 2.0)
        })
    };
    if let Some(at) = at.filter(reached) {
        return Some(at);
    }
    let main = beside?;
    let screen = screens.iter().find(|s| s.contains(&main.center()))?;
    let (left, right) = (main.left() - screen.left(), screen.right() - main.right());
    let room = left.max(right);
    let (w, h) = (room.min(px(900.0)), main.size.height.min(px(900.0)).max(px(260.0)));
    (w >= px(420.0)).then(|| {
        let x = if right >= left { main.right() } else { main.left() - w };
        Bounds { origin: gpui::point(x, main.top()), size: size(w, h) }
    })
}

/// Opens the window, at `at` when it was open there before, and `pinned` above others
/// or not. The first time it goes beside the main window (`beside`).
pub fn open(
    rosier: Entity<Rosier>,
    at: Option<Bounds<Pixels>>,
    beside: Option<Bounds<Pixels>>,
    pinned: bool,
    cx: &mut App,
) -> Task<Option<WindowHandle<BoardView>>> {
    let displays = cx.displays();
    let screens: Vec<Bounds<Pixels>> = displays.iter().map(|d| d.bounds()).collect();
    let bounds = place(at, beside, &screens).unwrap_or_else(|| Bounds::centered(None, size(px(900.0), px(680.0)), cx));
    let display_id = displays.iter().find(|d| d.bounds().contains(&bounds.center())).map(|d| d.id());
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(gpui::TitlebarOptions { title: Some(TITLE.into()), ..crate::ui::titlebar_options() }),
            window_decorations: Some(gpui::WindowDecorations::Client),
            app_id: Some("rosier".into()),
            window_min_size: Some(size(px(420.0), px(260.0))),
            // It leaves the keys to the window that is worked in.
            focus: false,
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title(TITLE);
            let number = rosier.read(cx).boards.opened;
            let view = cx.new(|cx| BoardView::new(rosier, number, false, cx));
            view.update(cx, |_, cx| cx.observe_window_bounds(window, BoardView::window_moved).detach());
            // The keys work as soon as the window has them, without a click first.
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        },
    );
    cx.spawn(async move |cx| {
        let handle = opening.await.ok()?;
        if pinned {
            let _ = handle.update(cx, |_, window, cx| pip::set_above(window, TITLE, true, cx));
        }
        Some(handle)
    })
}

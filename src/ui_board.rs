//! The board's window (#456). Pictures lie on it wherever the user put them, each at
//! its own size.
//!
//! What is on the board belongs to `Rosier` (`app::boards`), and this window draws it
//! and hands on what is done to it. All of it works with the tip of a pen alone, so
//! everything that has a key has a button too.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Div, Entity, ExternalPaths, FocusHandle, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, PinchEvent, Pixels, ScrollDelta, ScrollEvent,
    SharedString, Stateful, Task, Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*, px, size,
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
    pub image: Option<std::sync::Arc<gpui::RenderImage>>,
    /// How many are dragged with it.
    pub many: usize,
    /// The window it is dragged in. gpui draws it in every one.
    pub of: gpui::WindowId,
}

/// `image`, as large as it is under the pointer, with how `many` it stands for.
fn ghost(image: Option<&std::sync::Arc<gpui::RenderImage>>, many: usize) -> Div {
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
        .children(image.map(|image| crate::ui::media(image, w, h, true, Some(0))))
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
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let here = window.window_handle().window_id() == self.of;
        if here { ghost(self.image.as_ref(), self.many) } else { div() }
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
    /// Where the pointer is over the board, from the top left of the window.
    pointer: (f32, f32),
    menu: bool,
    help: bool,
    writing: Option<(Writes, Field)>,
    /// The board that is written on and dragged (see `Boards::turn`). What was begun is
    /// not done to another.
    turn: u64,
    /// A line that says why something was not done.
    says: Option<(&'static str, Instant)>,
    awake: Instant,
}

fn point_of(p: gpui::Point<Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
}

fn apart(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// How large the text of notes is drawn at `zoom`. It can be read in the smallest view.
fn note_ink(color: u8) -> gpui::Rgba {
    if color == CLEAR { theme::text() } else { gpui::rgb(NOTE_INK) }
}

/// The text of a note that lies on the board. Without paper it has an edge the color of
/// the board, to be read on any picture.
fn note_says(text: &str, color: u8, zoom: f32) -> Div {
    let text = SharedString::from(text.to_owned());
    let d = div().relative().w_full();
    if color != CLEAR {
        return d.child(text);
    }
    let by = (1.4 * note_zoom(zoom)).max(0.8);
    let around = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)];
    d.children(around.map(|(x, y)| {
        div().absolute().left(px(x * by)).top(px(y * by)).w_full().text_color(theme::board()).child(text.clone())
    }))
    .child(div().relative().w_full().child(text))
}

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
                    this.boards.board.drag_dropped();
                    this.keep_draft(cx);
                    this.save_board_view();
                    this.drop_board_pictures(cx);
                    this.drop_tiny_boards(cx);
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
                    if this.awake.elapsed() >= awake_for() || this.says.is_some() {
                        this.says.take_if(|(_, at)| at.elapsed() >= awake_for());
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
            pointer: (0.0, 0.0),
            menu: false,
            help: false,
            writing: None,
            turn: 0,
            says: None,
            awake: Instant::now(),
        }
    }

    /// Whether a note, a heading or a name is being written.
    pub(crate) fn writes(&self) -> bool {
        self.writing.is_some()
    }

    fn say(&mut self, key: &'static str, cx: &mut Context<Self>) {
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
        let at = window.bounds().origin + held;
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
                let moved = view.update(app, |this, _| std::mem::replace(&mut this.area, bounds) != bounds);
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
        let corner = CORNERS.into_iter().rev().find(|&c| apart(of(c), at) <= HOLD)?;
        Some((i.id, corner))
    }

    fn pressed(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_writing(true, cx);
        self.menu = false;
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
        self.drag = Some(Drag::Pictures { from: on_plane, pressed: at, moved: false, was_picked, more, on: id });
    }

    /// The item at `at` of the plane in the window.
    fn item_at(&self, at: (f32, f32), cx: &App) -> Option<u64> {
        let b = &self.rosier.read(cx).boards;
        b.board.at(b.board.view.on_board(at), !b.notes_hidden)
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
            Some(Drag::Pictures { from, pressed, moved, .. }) => {
                *moved |= apart(*pressed, at) >= SLACK;
                if *moved {
                    let to = view.on_board(at);
                    let by = (to.0 - from.0, to.1 - from.1);
                    self.rosier.update(cx, |r, cx| {
                        let Boards { board, picked, .. } = &mut r.boards;
                        board.drag_to(picked, by);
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

    /// Has the board's name or a note be written.
    fn write(&mut self, what: Writes, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_writing(true, cx);
        let b = &self.rosier.read(cx).boards;
        if (b.board.locked && what != Writes::Name) || (what == Writes::Name && b.private()) {
            return;
        }
        let field = if what == Writes::Name {
            let (back, name) = (self.focus.clone(), b.name.clone());
            let input = cx.new(|cx| {
                let mut input = SearchInput::new(t("board.rename").into(), back, cx).in_dialog();
                input.start_with(&name);
                input
            });
            input.update(cx, |i, cx| i.focus(window, cx));
            cx.subscribe(&input, |this, _, ev, cx| match ev {
                SearchEvent::Confirm => this.finish_writing(true, cx),
                SearchEvent::Leave => this.finish_writing(false, cx),
                SearchEvent::Changed | SearchEvent::Enter => {}
            })
            .detach();
            Field::Name(input)
        } else {
            let text = match what {
                Writes::Note(id) => b.board.item(id).map_or_default(|i| i.note.clone()),
                _ => String::new(),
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
            Field::Note(input)
        };
        let picked = if let Writes::Note(id) = what { HashSet::from([id]) } else { HashSet::new() };
        if what != Writes::Name {
            self.rosier.update(cx, |r, _| (r.boards.picked, r.boards.notes_hidden) = (picked, false));
        }
        self.menu = false;
        self.writing = Some((what, field));
        self.note_draft(cx);
        cx.notify();
    }

    /// The note that is written, as it is now.
    fn draft(what: &Writes, input: &Entity<NoteInput>, zoom: f32, cx: &App) -> Option<Draft> {
        let input = input.read(cx);
        let (text, tall) = (input.written().to_owned(), input.height() / note_zoom(zoom) + 2.0 * NOTE_PAD);
        let (id, at, color) = match *what {
            Writes::Note(id) => (Some(id), Rect::default(), 0),
            Writes::New(at, color) => (None, at, color),
            Writes::Name => return None,
        };
        Some(Draft { id, at, color, text, tall })
    }

    /// Tells rosier what is written so far, which outlives this view.
    fn note_draft(&self, cx: &mut Context<Self>) {
        let Some((what, Field::Note(input))) = &self.writing else { return };
        if self.rosier.read(cx).boards.turn == self.turn {
            let draft = Self::draft(what, input, self.view(cx).zoom, cx);
            self.rosier.update(cx, |r, _| r.boards.draft = draft);
        }
    }

    /// Ends the writing, and keeps what was written with `keep`.
    fn finish_writing(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some((what, field)) = self.writing.take() else { return };
        cx.notify();
        if !keep && what != Writes::Name {
            self.rosier.update(cx, |r, _| r.boards.draft = None);
        }
        // Begun on a board that is not on screen any more, such as private mode's.
        if !keep || self.rosier.read(cx).boards.turn != self.turn {
            return;
        }
        let zoom = self.view(cx).zoom;
        match (what, field) {
            (_, Field::Name(input)) => {
                let name = input.read(cx).written();
                self.rosier.update(cx, |r, cx| r.rename_board(&name, cx));
            }
            (what, Field::Note(input)) => {
                // Kept already when the board or its window went away.
                let draft = Self::draft(&what, &input, zoom, cx);
                self.rosier.update(cx, |r, cx| {
                    if r.boards.draft.is_some() {
                        r.boards.draft = draft;
                        r.keep_draft(cx);
                    }
                });
            }
        }
    }

    /// The Note button. It has the note picked be written, or sticks a new one on the
    /// picture picked or in the middle of what is seen.
    fn note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = &self.rosier.read(cx).boards;
        if b.board.locked {
            return self.say("board.closed", cx);
        }
        let picked = b.picked.iter().next().filter(|_| b.picked.len() == 1).and_then(|id| b.board.item(*id));
        let (w, h) = NOTE_SIZE;
        let what = match picked {
            Some(i) if i.source.is_none() => Writes::Note(i.id),
            Some(i) => {
                // At its lower right, and so that most of it is still seen.
                let (w, h) = ((i.w * 0.5).clamp(90.0, w.max(90.0)), (i.h * 0.32).clamp(44.0, h));
                Writes::New((i.x + i.w * 0.95 - w, i.y + i.h * 0.95 - h, w, h), b.color)
            }
            None => {
                let plane = self.plane(window);
                let (x, y) = b.board.view.on_board((plane.0 / 2.0, plane.1 / 2.0));
                // Written at 100% or larger it can be read.
                let by = 1.0 / b.board.view.zoom.min(1.0);
                Writes::New((x - w * by / 2.0, y - h * by / 2.0, w * by, h * by), b.color)
            }
        };
        self.write(what, window, cx);
    }

    /// Gives the note that is written, or those picked, `color`. The next one has it too.
    fn color_notes(&mut self, color: u8, cx: &mut Context<Self>) {
        if let Some((Writes::New(_, of), _)) = &mut self.writing {
            *of = color;
        }
        self.note_draft(cx);
        self.on_board(
            |b| {
                b.color = color;
                b.board.set_color(&b.picked, color)
            },
            cx,
        );
        cx.notify();
    }

    fn open_in_panes(&mut self, cx: &mut Context<Self>) {
        let n = self.rosier.read(cx).boards.picked_pictures().len();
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
        let rosier = self.rosier.clone();
        let of = (id, self.turn);
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.first()
            {
                rosier.update(cx, |r, cx| r.board_file_found(of, path, cx));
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
        if crate::ui_lock::is_lock_key(&ev.keystroke) && !ev.is_held {
            self.rosier.update(cx, |r, cx| r.lock(cx));
            // The library around it would take the same press for the one that unlocks.
            cx.stop_propagation();
            return;
        }
        let ctrl = if cfg!(target_os = "macos") { m.platform } else { m.control };
        let looking = self.rosier.read(cx).boards.looking.is_some();
        if self.help || self.menu {
            if matches!(key, "escape" | "?" | "/") {
                (self.help, self.menu) = (false, false);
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
            _ if looking && ctrl => {}
            "z" if ctrl && m.shift => self.on_board(|b| b.board.redo(), cx),
            "y" if ctrl => self.on_board(|b| b.board.redo(), cx),
            "z" if ctrl => self.on_board(|b| b.board.undo(), cx),
            "a" if ctrl => self.rosier.update(cx, |r, cx| {
                let b = &mut r.boards;
                let seen = |i: &&Item| i.source.is_some() || !b.notes_hidden;
                b.picked = b.board.items().iter().filter(seen).map(|i| i.id).collect();
                cx.notify();
            }),
            _ if ctrl || m.alt || ev.is_held => {}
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
            "space" => self.play_picked(cx),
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

    fn take_off(&mut self, cx: &mut Context<Self>) {
        if self.rosier.read(cx).boards.board.locked {
            return self.say("board.closed", cx);
        }
        self.on_board(|b| b.board.take_off(&b.picked), cx);
    }
}

type Act = fn(&mut BoardView, &mut Window, &mut Context<BoardView>);

impl BoardView {
    /// A button of the bars. `on` is lit, and None cannot be pressed now.
    fn tool(
        &self,
        id: &'static str,
        ic: Icon,
        (label, key): (&'static str, &str),
        on: Option<bool>,
        act: Act,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let color = if on == Some(true) { theme::accent() } else { theme::text_dim() };
        let key = if cfg!(target_os = "macos") { key.replace("Ctrl+", "⌘") } else { key.to_string() };
        let hint = if key.is_empty() { t(label).to_string() } else { format!("{} ({key})", t(label)) };
        crate::ui::identified(id)
            .size(px(30.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(theme::R_SMALL))
            .when(on == Some(true), |d| d.bg(theme::accent_soft()))
            .when(on.is_none(), |d| d.opacity(0.35))
            .when(on.is_some(), |d| {
                d.cursor_pointer().hover(|s| s.bg(theme::raised_hover())).on_click(cx.listener(
                    move |this, _, window, cx| {
                        // A press elsewhere keeps what was being written.
                        if !matches!(id, "board-done" | "board-cancel") {
                            this.finish_writing(true, cx);
                            window.focus(&this.focus, cx);
                        }
                        act(this, window, cx);
                    },
                ))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .tooltip(tip(hint))
            .child(icon(ic, 17.0, color))
    }

    /// The bar at the top, which moves the window.
    fn bar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let b = &self.rosier.read(cx).boards;
        let open = !b.board.locked;
        let can = |yes: bool| yes.then_some(false);
        let named = match &self.writing {
            Some((_, Field::Name(input))) => self.writing_box(input, 200.0, cx).into_any_element(),
            _ => crate::ui::identified("board-name")
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(30.0))
                .px_2()
                .max_w(px(260.0))
                .rounded(px(theme::R_SMALL))
                .cursor_pointer()
                .hover(|s| s.bg(theme::raised_hover()))
                // The board is moved by it too, once the pointer goes on.
                .when(!self.docked, |d| {
                    d.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                            this.name_held = Some(ev.position);
                            cx.stop_propagation();
                        }),
                    )
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.menu = !this.menu;
                    if this.menu {
                        this.rosier.update(cx, |r, cx| r.read_tiny_boards(cx));
                    }
                    cx.notify();
                }))
                .child(div().text_sm().text_color(theme::text()).truncate().child(b.name.clone()))
                .child(
                    icon(Icon::Chevron, 11.0, theme::text_faint())
                        .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.25))),
                )
                .into_any_element(),
        };
        let mac = cfg!(target_os = "macos") && !self.docked;
        let lit = !b.unpinned && pip::can_be_above(cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(BAR))
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
            .pl(px(if mac { 78.0 } else { 6.0 }))
            .pr(px(6.0))
            .bg(theme::menu_fill())
            .border_b_1()
            .border_color(theme::line())
            .when(self.docked, |d| {
                d.on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.drag = Some(Drag::Out)))
            })
            .when(!self.docked, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, _| {
                        this.held_at = Some(ev.position);
                        // gpui's test windows cannot be moved.
                        if !cfg!(test) {
                            window.start_window_move();
                        }
                    }),
                )
                // On Windows the system moves it by this.
                .window_control_area(gpui::WindowControlArea::Drag)
            })
            .child(named)
            .child(div().flex_1().min_w_0())
            .child(self.tool(
                "board-undo",
                Icon::Undo,
                ("board.undo", "Ctrl+Z"),
                can(b.board.can_undo()),
                |this, _, cx| {
                    this.on_board(|b| b.board.undo(), cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-redo",
                Icon::Redo,
                ("board.redo", "Ctrl+Shift+Z"),
                can(b.board.can_redo()),
                |this, _, cx| {
                    this.on_board(|b| b.board.redo(), cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-note",
                Icon::Note,
                ("board.note", "N"),
                can(open && b.picked.len() < 2),
                |this, w, cx| {
                    this.note(w, cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-notes",
                if b.notes_hidden { Icon::EyeOff } else { Icon::Eye },
                (if b.notes_hidden { "board.notes-show" } else { "board.notes-hide" }, "Shift+N"),
                Some(b.notes_hidden),
                |this, _, cx| {
                    this.rosier.update(cx, |r, cx| r.toggle_notes(cx));
                },
                cx,
            ))
            .child(self.tool(
                "board-lock",
                if open { Icon::LockOpen } else { Icon::Lock },
                ("board.keep", "Z"),
                Some(!open),
                |this, _, cx| this.padlock(cx),
                cx,
            ))
            .when(!self.docked, |d| {
                d.child(self.tool(
                    "board-pin",
                    Icon::Pin,
                    ("board.above", "T"),
                    Some(lit),
                    |this, w, cx| this.pin(w, cx),
                    cx,
                ))
            })
            .child(self.tool(
                "board-help",
                Icon::Help,
                ("help.title", "?"),
                Some(self.help),
                |this, _, cx| {
                    this.help = !this.help;
                    cx.notify();
                },
                cx,
            ))
            .child(self.tool(
                "board-apart",
                if self.docked { Icon::External } else { Icon::Attach },
                (if self.docked { "board.apart" } else { "board.attach" }, ""),
                Some(false),
                |this, _, cx| {
                    let apart = this.docked;
                    this.rosier.update(cx, |r, cx| r.set_board_apart(apart, cx));
                },
                cx,
            ))
            .when(self.docked || !mac && crate::ui::own_titlebar(window), |d| {
                d.child(self.tool(
                    "board-close",
                    Icon::Close,
                    ("board.close", ""),
                    Some(false),
                    |this, window, cx| {
                        if this.docked {
                            this.rosier.update(cx, |r, cx| r.close_dock(cx));
                        } else {
                            window.remove_window();
                        }
                    },
                    cx,
                ))
            })
    }

    /// The boards to choose from, under the name.
    fn name_menu(&self, room: f32, cx: &Context<Self>) -> Stateful<Div> {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let small = |of: i64| {
            let tiny = b.tiny.get(&of).into_iter().flatten().map(|t| {
                let ((x, y, w, h), side) = (t.at, SMALL_BOARD - 4.0);
                let (w, h) = ((w * side).max(2.0), (h * side).max(2.0));
                div()
                    .absolute()
                    .left(px(2.0 + x * side))
                    .top(px(2.0 + y * side))
                    .w(px(w))
                    .h(px(h))
                    .bg(theme::raised_active())
                    .children(
                        t.image
                            .as_ref()
                            .filter(|_| !r.hidden_on_board(&t.source))
                            .map(|image| crate::ui::media(image, w, h, true, Some(0))),
                    )
            });
            div()
                .relative()
                .flex_none()
                .size(px(SMALL_BOARD))
                .rounded(px(theme::R_BADGE))
                .overflow_hidden()
                .bg(theme::board())
                .children(tiny)
        };
        let row = |id: SharedString, label: SharedString, ic: Option<Icon>, on: bool| {
            crate::ui::identified(id)
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .min_h(px(32.0))
                .px_2()
                .rounded(px(theme::R_SMALL))
                .cursor_pointer()
                .text_sm()
                .text_color(theme::text())
                .when(on, |d| d.bg(theme::raised_active()))
                .hover(|s| s.bg(theme::raised_hover()))
                .children(ic.map(|ic| icon(ic, 15.0, theme::text_dim())))
                .when(!label.is_empty(), |d| d.child(div().truncate().child(label)))
        };
        let boards = b.list.iter().map(|of| {
            let id = of.id;
            let name = of.name.clone();
            let row = row(format!("board-of-{id}").into(), "".into(), None, b.current() == Some(id)).py_1();
            row.child(small(id)).child(div().truncate().child(name)).on_click(cx.listener(move |this, _, _, cx| {
                this.menu = false;
                this.rosier.update(cx, |r, cx| r.show_board(id, cx));
            }))
        });
        let act = |id: &'static str, label: &'static str, ic: Icon, act: Act| {
            row(id.into(), t(label).into(), Some(ic), false).on_click(cx.listener(move |this, _, window, cx| {
                this.menu = false;
                act(this, window, cx);
                cx.notify();
            }))
        };
        crate::ui::menu_surface()
            .id("board-menu")
            .occlude()
            .absolute()
            .top(px(BAR + 4.0))
            .left(px(8.0))
            .w(px(240.0))
            .max_h(px(room.min(420.0)))
            .overflow_y_scroll()
            .p_1()
            .flex()
            .flex_col()
            .when(!b.private(), |d| {
                d.children(boards)
                    .child(div().my_1().h(px(1.0)).flex_none().bg(theme::line()))
                    .child(act("board-new", "board.new", Icon::Plus, |this, _, cx| {
                        this.rosier.update(cx, |r, cx| r.new_board(cx));
                    }))
                    .child(act("board-rename", "board.rename", Icon::Note, |this, w, cx| {
                        this.write(Writes::Name, w, cx);
                    }))
            })
            .when(!b.board.locked && !b.board.items().is_empty(), |d| {
                d.child(act("board-empty", "board.empty", Icon::Close, |this, _, cx| {
                    this.on_board(|b| b.board.empty(), cx);
                }))
            })
            .when(!b.private() && !b.board.locked, |d| {
                d.child(act("board-delete", "board.delete", Icon::Close, |this, _, cx| {
                    this.rosier.update(cx, |r, cx| r.delete_board(cx));
                }))
            })
    }

    /// What can be done with the picked pictures.
    fn picked_bar(&self, cx: &Context<Self>) -> Option<Div> {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let pictures = b.picked_pictures().len();
        // Notes have their own (`note_bar`).
        if pictures == 0 || b.looking.is_some() {
            return None;
        }
        let open = !b.board.locked;
        let can = |yes: bool| yes.then_some(false);
        let line = || div().w(px(1.0)).h(px(18.0)).mx_1().flex_none().bg(theme::line());
        let named = |id: &'static str, label: &'static str| {
            crate::ui::primary_button(id, t(label))
                .h(px(30.0))
                .px_3()
                .text_sm()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        Some(
            crate::ui::menu_surface()
                .absolute()
                .bottom(px(12.0))
                .left(px(12.0))
                .occlude()
                .flex()
                .flex_row()
                .items_center()
                .p_1()
                // One is looked at larger, and more are looked at beside each other.
                .when(pictures == 1, |d| {
                    d.child(named("board-look", "board.look").on_click(cx.listener(|this, _, _, cx| {
                        let picked = this.rosier.read(cx).boards.picked_pictures();
                        this.look_at(picked.first().copied(), cx);
                    })))
                })
                .when(pictures > 1, |d| {
                    d.child(
                        named("board-panes", "board.panes")
                            .on_click(cx.listener(|this, _, _, cx| this.open_in_panes(cx))),
                    )
                })
                .when(pictures > 0, |d| d.child(line()))
                .child(self.tool(
                    "board-in-library",
                    Icon::Library,
                    ("board.in-library", ""),
                    can(r.board_tile().is_some()),
                    |this, _, cx| {
                        this.rosier.update(cx, |r, cx| r.board_in_library(cx));
                    },
                    cx,
                ))
                .child(line())
                .child(self.tool(
                    "board-tidy-picked",
                    Icon::Tidy,
                    ("board.tidy", ""),
                    can(open && pictures > 1),
                    |this, _, cx| {
                        this.on_board(|b| b.board.tidy(Some(&b.picked)), cx);
                    },
                    cx,
                ))
                .child(self.tool(
                    "board-front",
                    Icon::ToFront,
                    ("board.front", ""),
                    can(open),
                    |this, _, cx| {
                        this.on_board(|b| b.board.restack(&b.picked, true), cx);
                    },
                    cx,
                ))
                .child(self.tool(
                    "board-back",
                    Icon::ToBack,
                    ("board.back", ""),
                    can(open),
                    |this, _, cx| {
                        this.on_board(|b| b.board.restack(&b.picked, false), cx);
                    },
                    cx,
                ))
                .when(open, |d| {
                    d.child(line()).child(
                        crate::ui::button("board-off")
                            .h(px(30.0))
                            .px_2()
                            .text_sm()
                            .tooltip(tip(format!("{} (Delete)", t("board.off"))))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| this.take_off(cx)))
                            .child(t("board.off-short")),
                    )
                }),
        )
    }

    fn zoom_bar(&self, cx: &Context<Self>) -> Div {
        let zoom = self.view(cx).zoom;
        crate::ui::menu_surface()
            .absolute()
            .bottom(px(12.0))
            .right(px(12.0))
            .occlude()
            .flex()
            .flex_row()
            .items_center()
            .p_1()
            .child(self.tool(
                "board-minus",
                Icon::Minus,
                ("board.smaller", "−"),
                Some(false),
                |this, w, cx| {
                    let p = this.plane(w);
                    this.zoom(0.8, (p.0 / 2.0, p.1 / 2.0), cx);
                },
                cx,
            ))
            .child(
                div()
                    .w(px(44.0))
                    .text_xs()
                    .text_center()
                    .text_color(theme::text_dim())
                    .child(format!("{:.0}%", zoom * 100.0)),
            )
            .child(self.tool(
                "board-plus",
                Icon::Plus,
                ("board.larger", "+"),
                Some(false),
                |this, w, cx| {
                    let p = this.plane(w);
                    this.zoom(1.25, (p.0 / 2.0, p.1 / 2.0), cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-all",
                Icon::Fit,
                ("board.all", "0"),
                Some(false),
                |this, w, cx| this.show_all(w, cx),
                cx,
            ))
    }

    /// The box for `input`, with the buttons that a pen has in place of Enter and Esc.
    fn writing_box(&self, input: &Entity<SearchInput>, w: f32, cx: &Context<Self>) -> Div {
        crate::ui::menu_surface()
            .occlude()
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
            .p_1()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().w(px(w)).child(input.clone()))
            .child(self.tool(
                "board-done",
                Icon::Check,
                ("board.done", "Enter"),
                Some(false),
                |this, w, cx| {
                    this.finish_writing(true, cx);
                    w.focus(&this.focus, cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-cancel",
                Icon::Close,
                ("board.cancel", "Esc"),
                Some(false),
                |this, w, cx| {
                    this.finish_writing(false, cx);
                    w.focus(&this.focus, cx);
                },
                cx,
            ))
    }

    /// A sticky note of `color` at `r` of the window with `inside`.
    fn sticky(&self, r: Rect, color: u8, zoom: f32, inside: impl IntoElement) -> Div {
        let (clear, zoom) = (color == CLEAR, note_zoom(zoom));
        div()
            .absolute()
            .left(px(r.0))
            .top(px(r.1))
            .w(px(r.2))
            .h(px(r.3))
            .p(px(NOTE_PAD * zoom))
            .overflow_hidden()
            .when(!clear, |d| d.bg(gpui::rgb(NOTES[usize::from(color) % NOTES.len()])).shadow_md())
            .text_size(px(NOTE_TEXT * zoom))
            .line_height(px(NOTE_TEXT * 1.4 * zoom))
            .text_color(note_ink(color))
            .child(inside)
    }

    /// The note that is written, over all others, and as tall as it takes.
    fn written_note(&self, cx: &Context<Self>) -> Option<(Rect, Div)> {
        let b = &self.rosier.read(cx).boards;
        let (what, Field::Note(input)) = self.writing.as_ref()? else { return None };
        let (r, color) = match *what {
            Writes::Note(id) => b.board.item(id).map(|i| ((i.x, i.y, i.w, i.h), i.color))?,
            Writes::New(r, color) => (r, color),
            Writes::Name => return None,
        };
        let (view, (x, y, w, h)) = (b.board.view, b.board.view.on_screen(r));
        let h = h.max(input.read(cx).height() + 2.0 * NOTE_PAD * note_zoom(view.zoom));
        let text = crate::ui_note::note_text(input, note_ink(color), cx);
        let note = self.sticky((x, y, w, h), color, view.zoom, text);
        // Without paper it shows where it is as long as it is written. The edge takes no
        // room, or the text would wrap in another way than it does after.
        let paper = gpui::Rgba { a: 0.72, ..theme::board() };
        let note = note.when(color == CLEAR, |d| {
            d.bg(paper).child(div().absolute().inset_0().border_1().border_color(theme::line()))
        });
        let note = note
            .floats_as(|| "board-written".into())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        Some(((x, y, w, h), note))
    }

    /// The colors to choose from, under the note that is written or those picked, when
    /// nothing else is.
    fn note_bar(&self, plane: (f32, f32), written: Option<Rect>, cx: &Context<Self>) -> Option<Div> {
        let b = &self.rosier.read(cx).boards;
        let notes: Vec<&Item> = b.board.items().iter().filter(|i| b.picked.contains(&i.id)).collect();
        let only = !notes.is_empty() && notes.iter().all(|i| i.source.is_none());
        let picked = if only && !b.notes_hidden { b.board.bounds(Some(&b.picked)) } else { None };
        let (x, y, _, h) = written.or_else(|| picked.map(|r| b.board.view.on_screen(r)))?;
        if b.board.locked || self.drag.is_some() || b.looking.is_some() {
            return None;
        }
        let now = match self.writing {
            Some((Writes::New(_, color), _)) => Some(color),
            _ => notes.first().map(|i| i.color).filter(|c| notes.iter().all(|i| i.color == *c)),
        };
        let dot = |k: usize| {
            crate::ui::round_button(SharedString::from(format!("board-color-{k}")), 26.0)
                .border_2()
                .border_color(if now == Some(k as u8) {
                    theme::media_accent().into()
                } else {
                    gpui::transparent_black()
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| this.color_notes(k as u8, cx)))
                .map(|d| match NOTES.get(k) {
                    Some(&color) => d.child(div().size(px(18.0)).rounded_full().bg(gpui::rgb(color))),
                    None => d.tooltip(tip(t("board.clear"))).child(
                        div()
                            .size(px(18.0))
                            .rounded_full()
                            .border_1()
                            .border_color(theme::text_dim())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.0))
                            .line_height(px(11.0))
                            .text_color(theme::text())
                            .child("A"),
                    ),
                })
        };
        const WIDE: f32 = 238.0;
        let at = (x.clamp(4.0, (plane.0 - WIDE).max(4.0)), (y + h + 8.0).clamp(4.0, (plane.1 - 48.0).max(4.0)));
        Some(
            crate::ui::menu_surface()
                .absolute()
                .left(px(at.0))
                .top(px(at.1))
                .occlude()
                .flex()
                .flex_row()
                .items_center()
                .gap_0p5()
                .p_1()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children((0..=NOTES.len()).map(dot))
                .when(written.is_none(), |d| {
                    d.child(div().w(px(1.0)).h(px(18.0)).mx_1().flex_none().bg(theme::line())).child(
                        crate::ui::button("board-note-off")
                            .h(px(26.0))
                            .px_2()
                            .text_sm()
                            .tooltip(tip(format!("{} (Delete)", t("board.off"))))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| this.take_off(cx)))
                            .child(t("board.off-short")),
                    )
                }),
        )
    }

    /// Item `i` where it lies.
    fn item(&self, i: &Item, cx: &Context<Self>) -> Vec<AnyElement> {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let (x, y, w, h) = b.board.view.on_screen((i.x, i.y, i.w, i.h));
        let id = i.id;
        let Some(source) = &i.source else {
            let written = matches!(&self.writing, Some((Writes::Note(k), _)) if *k == i.id);
            if b.notes_hidden || written {
                return Vec::new();
            }
            let note =
                self.sticky((x, y, w, h), i.color, b.board.view.zoom, note_says(&i.note, i.color, b.board.view.zoom));
            return vec![note.floats_as(move || format!("board-item-{id}")).into_any_element()];
        };
        let known = b.pictures.get(&i.id);
        let shows = known.map_or(Shows::Nothing, |p| p.shows);
        // A file hidden from the library, or in a folder that is, leaves its place
        // blank.
        let hidden = r.hidden_on_board(source);
        let play = r.board_play(id).filter(|_| !hidden);
        let image = play.and_then(|p| p.frame.as_ref()).or(known.and_then(|p| p.image.as_ref()));
        let inside = match image.filter(|_| !hidden) {
            Some(image) => crate::ui::media(image, w, h, true, Some(0)).into_any_element(),
            None => self.blank(i, source, shows, hidden, (w, h), cx),
        };
        let mut out = vec![
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .bg(theme::raised())
                .shadow_md()
                .floats_as(move || format!("board-item-{id}"))
                .child(inside)
                .into_any_element(),
        ];
        if r.plays_on_board(id) && w > 60.0 && h > 40.0 {
            out.extend(self.play_buttons(id, (x, y, w, h), cx));
        }
        if !hidden && w > 90.0 && h > 60.0 {
            out.extend(self.page_buttons(id, (x, y, w, h), cx));
        }
        out
    }

    /// Whether something in front of item `id` lies over a part of `r` of the window.
    fn covered(&self, id: u64, (x, y, w, h): Rect, cx: &App) -> bool {
        let b = &self.rosier.read(cx).boards;
        let ((l, t), (r, d)) = (b.board.view.on_board((x, y)), b.board.view.on_board((x + w, y + h)));
        b.board.covered(id, (l, t, r - l, d - t), !b.notes_hidden)
    }

    /// The buttons that turn the pages of book `id`, which lies at `r` of the window,
    /// under the pointer. The one at the side the book is read to goes on.
    fn page_buttons(&self, id: u64, (x, y, w, h): Rect, cx: &Context<Self>) -> Option<AnyElement> {
        let r = self.rosier.read(cx);
        let (page, pages, rtl) = r.board_book(id)?;
        let (px_, py) = self.pointer;
        let over = (x..x + w).contains(&px_) && (y..y + h).contains(&py) && self.awake.elapsed() < awake_for();
        if !over || r.boards.board.locked || self.drag.is_some() {
            return None;
        }
        if self.covered(id, (x + w / 2.0 - 60.0, y + h - 36.0, 120.0, 28.0), cx) {
            return None;
        }
        let turn = |name: &str, ic: Icon, on: bool| {
            crate::ui::round_button(SharedString::from(format!("{name}-{id}")), 26.0)
                .hover(|s| s.bg(theme::scrim()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.rosier.update(cx, |r, cx| r.turn_on_board(id, on, cx));
                }))
                .child(icon(ic, 13.0, gpui::white()))
        };
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y + h - 36.0))
                .w(px(w))
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .rounded_full()
                        .bg(theme::scrim_light())
                        .text_xs()
                        .text_color(gpui::white())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(turn("board-page-left", Icon::Prev, rtl))
                        .child(format!("{} / {pages}", page + 1))
                        .child(turn("board-page-right", Icon::Next, !rtl)),
                )
                .into_any_element(),
        )
    }

    /// The button that plays video `id`, which lies at `r` of the window. While it plays,
    /// those to pause it and for its sound show under the pointer.
    fn play_buttons(&self, id: u64, (x, y, w, h): Rect, cx: &Context<Self>) -> Vec<AnyElement> {
        let play = self.rosier.read(cx).board_play(id);
        // One that another picture lies over would take the press from that.
        let covered = |r: Rect| self.covered(id, r, cx);
        let round = |name: &str, side: f32, ic: Icon| {
            crate::ui::round_button(SharedString::from(format!("{name}-{id}")), side)
                .absolute()
                .bg(theme::scrim_light())
                .hover(|s| s.bg(theme::scrim()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(ic, side * 0.5, gpui::white()))
        };
        let toggle = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
            this.rosier.update(cx, |r, cx| r.play_on_board(id, cx));
        });
        let Some(play) = play.filter(|p| !p.paused) else {
            let side = (w.min(h) * 0.4).clamp(24.0, 52.0);
            if covered((x + (w - side) / 2.0, y + (h - side) / 2.0, side, side)) {
                return Vec::new();
            }
            return vec![
                round("board-play", side, Icon::Play)
                    .left(px(x + (w - side) / 2.0))
                    .top(px(y + (h - side) / 2.0))
                    .floats_as(move || format!("board-play-{id}"))
                    .on_click(toggle)
                    .into_any_element(),
            ];
        };
        let (px_, py) = self.pointer;
        let over = (x..x + w).contains(&px_) && (y..y + h).contains(&py) && self.awake.elapsed() < awake_for();
        if !over || covered((x + 8.0, y + h - 36.0, 64.0, 28.0)) {
            return Vec::new();
        }
        let sound = if play.muted { Icon::Mute } else { Icon::Volume };
        vec![
            round("board-play", 28.0, Icon::Pause)
                .left(px(x + 8.0))
                .top(px(y + h - 36.0))
                .floats_as(move || format!("board-play-{id}"))
                .on_click(toggle)
                .into_any_element(),
            round("board-sound", 28.0, sound)
                .left(px(x + 42.0))
                .top(px(y + h - 36.0))
                .floats_as(move || format!("board-sound-{id}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.rosier.update(cx, |r, cx| r.sound_on_board(id, cx));
                }))
                .into_any_element(),
        ]
    }

    /// The edge that says a tile dragged now can be let go of here, from where the drag
    /// begins on.
    fn drop_hint(&self, cx: &App) -> Option<Div> {
        self.rosier.read(cx).boards.dragged.as_ref()?;
        let edge = div().absolute().top_0().left_0().size_full();
        Some(edge.border_2().border_color(theme::media_accent()))
    }

    /// The frames of the picked items, over everything on the board, with the corners of
    /// a single picture to take hold of.
    fn frames(&self, cx: &App) -> Vec<Div> {
        let b = &self.rosier.read(cx).boards;
        let mut out = Vec::new();
        for i in b.board.items().iter().filter(|i| b.picked.contains(&i.id)) {
            if i.source.is_none() && b.notes_hidden {
                continue;
            }
            let (x, y, w, h) = b.board.view.on_screen((i.x, i.y, i.w, i.h));
            let frame = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
            out.push(frame.border_2().border_color(theme::media_accent()));
            if b.picked.len() > 1 || b.board.locked {
                continue;
            }
            out.extend(CORNERS.map(|c| {
                let at = (if c.right { x + w } else { x }, if c.bottom { y + h } else { y });
                div()
                    .absolute()
                    .left(px(at.0 - 6.0))
                    .top(px(at.1 - 6.0))
                    .size(px(12.0))
                    .rounded(px(3.0))
                    .bg(gpui::white())
                    .border_2()
                    .border_color(theme::media_accent())
            }));
        }
        out
    }

    /// The place of a picture that cannot be drawn, and what can be done about it.
    fn blank(
        &self,
        i: &Item,
        source: &Source,
        shows: Shows,
        hidden: bool,
        (w, h): (f32, f32),
        cx: &Context<Self>,
    ) -> AnyElement {
        let says = match shows {
            _ if hidden => self.rosier.read(cx).kept_off_board(source),
            Shows::Missing => Some("board.missing"),
            Shows::Another => Some("board.another"),
            Shows::Broken => Some("board.unreadable"),
            Shows::Nothing | Shows::Picture => None,
        };
        let name = self.rosier.read(cx).file_name_of(&source.path);
        let base = div().absolute().top_0().left_0().w(px(w)).h(px(h)).overflow_hidden();
        let Some(says) = says.filter(|_| w > 90.0 && h > 50.0) else { return base.into_any_element() };
        let open = !self.rosier.read(cx).boards.board.locked && !hidden;
        let (id, path) = (i.id, source.path.clone());
        let act = |name: &'static str, label: &'static str| {
            crate::ui::button(SharedString::from(format!("{name}-{id}")))
                .h(px(26.0))
                .bg(theme::raised_active())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(t(label))
        };
        base.flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .p_2()
            .text_xs()
            .text_color(theme::text_dim())
            .child(div().text_center().child(t(says)))
            .children(
                name.filter(|_| !hidden)
                    .map(|n| div().max_w_full().truncate().text_color(theme::text_faint()).child(n)),
            )
            .when(open && shows == Shows::Another, |d| {
                d.child(act("board-take", "board.take").on_click(cx.listener(move |this, _, _, cx| {
                    let of = (id, this.turn);
                    this.rosier.update(cx, |r, cx| r.board_file_found(of, &path, cx));
                })))
            })
            .when(open && matches!(shows, Shows::Missing | Shows::Another | Shows::Broken), |d| {
                d.child(
                    act("board-find", "board.find").on_click(cx.listener(move |this, _, _, cx| this.find_file(id, cx))),
                )
            })
            .into_any_element()
    }

    /// The board with nothing on it, which shows what can be done with one.
    fn empty(&self, plane: (f32, f32)) -> Div {
        let light = theme::is_light();
        let w = (plane.0 - 60.0).min(860.0).min((plane.1 - 130.0) * 928.0 / 470.0).max(120.0);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            .children(empty_picture(light).map(|p| gpui::img(p).w(px(w)).h(px(w * 470.0 / 928.0))))
            .child(
                div().flex().flex_col().items_center().gap_1().child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::text())
                        .child(t("board.from-library")),
                ),
            )
    }

    /// One picture as large as the window.
    fn closer(&self, id: u64, plane: (f32, f32), cx: &Context<Self>) -> Div {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let shown = b.board.item(id).filter(|_| r.can_look_at(id)).map(|i| {
            let s = (plane.0 / i.w).min(plane.1 / i.h);
            let (w, h) = (i.w * s, i.h * s);
            let still = b.pictures.get(&id).and_then(|p| p.image.as_ref());
            let image = r.board_play(id).and_then(|p| p.frame.as_ref()).or(still);
            div()
                .absolute()
                .left(px((plane.0 - w) / 2.0))
                .top(px((plane.1 - h) / 2.0))
                .w(px(w))
                .h(px(h))
                .children(image.map(|image| crate::ui::media(image, w, h, true, Some(0))))
        });
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(theme::board())
            .floats_as(|| "board-closer".into())
            .children(shown)
            .child(
                crate::ui::menu_surface()
                    .absolute()
                    .bottom(px(12.0))
                    .left(px(12.0))
                    .occlude()
                    .flex()
                    .flex_row()
                    .items_center()
                    .p_1()
                    .child(self.tool(
                        "board-to-all",
                        Icon::Board,
                        ("board.back-to-all", "Esc"),
                        Some(false),
                        |this, _, cx| {
                            this.look_at(None, cx);
                        },
                        cx,
                    ))
                    .child(self.tool(
                        "board-prev",
                        Icon::Prev,
                        ("tip.prev", "←"),
                        Some(false),
                        |this, _, cx| this.look_on(false, cx),
                        cx,
                    ))
                    .child(self.tool(
                        "board-next",
                        Icon::Next,
                        ("tip.next", "→"),
                        Some(false),
                        |this, _, cx| this.look_on(true, cx),
                        cx,
                    ))
                    .when(r.plays_on_board(id), |d| {
                        let play = r.board_play(id);
                        let on = play.is_some_and(|p| !p.paused);
                        d.child(self.tool(
                            "board-closer-play",
                            if on { Icon::Pause } else { Icon::Play },
                            ("board.play", "Space"),
                            Some(false),
                            |this, _, cx| this.play_picked(cx),
                            cx,
                        ))
                        .when(on, |d| {
                            d.child(self.tool(
                                "board-closer-sound",
                                if play.is_some_and(|p| p.muted) { Icon::Mute } else { Icon::Volume },
                                ("board.sound", ""),
                                Some(false),
                                |this, _, cx| {
                                    if let Some(id) = this.rosier.read(cx).boards.looking {
                                        this.rosier.update(cx, |r, cx| r.sound_on_board(id, cx));
                                    }
                                },
                                cx,
                            ))
                        })
                    }),
            )
    }

    fn help_card(&self, cx: &Context<Self>) -> Stateful<Div> {
        const KEYS: [(&[&str], &str); 16] = [
            (&["Z"], "board.keep"),
            (&["T"], "board.above"),
            (&["Enter"], "board.look"),
            (&["Esc"], "board.back-to-all"),
            (&["0"], "board.all"),
            (&["N"], "board.note"),
            (&["Shift", "N"], "board.notes-hide"),
            (&["Ctrl", "Click"], "board.several"),
            (&["Space"], "board.play"),
            (&["Tab"], "tip.next"),
            (&["P"], "board.panes"),
            (&["Delete"], "board.off"),
            (&["Ctrl", "A"], "board.pick-all"),
            (&["Ctrl", "Z"], "board.undo"),
            (&["Ctrl", "Shift", "Z"], "board.redo"),
            (&["Q"], "help.lock"),
        ];
        crate::ui::modal_backdrop("board-help-back")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.help = false;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(crate::ui::menu_surface().p_4().w(px(340.0)).flex().flex_col().gap_1p5().children(KEYS.map(
                |(keys, what)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_sm()
                        .text_color(theme::text())
                        .child(t(what))
                        .child(div().flex().flex_row().gap_1().children(keys.iter().map(|k| crate::ui::keycap(k))))
                },
            )))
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
                        // gpui's test windows cannot be moved.
                        if !cfg!(test) {
                            window.start_window_move();
                        }
                    }
                    this.moved(ev, cx);
                });
            }
        });
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, app| {
            if phase == gpui::DispatchPhase::Capture && ev.button != MouseButton::Right {
                let inside = Bounds { origin: gpui::Point::default(), size: window.viewport_size() };
                let _ = up.update(app, |this, cx| {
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

/// The drawing on an empty board.
fn empty_picture(light: bool) -> Option<std::sync::Arc<gpui::RenderImage>> {
    use std::sync::{Arc, LazyLock};
    type Drawn = LazyLock<Option<Arc<gpui::RenderImage>>>;
    fn read(bytes: &[u8]) -> Option<Arc<gpui::RenderImage>> {
        let mut image = image::load_from_memory(bytes).ok()?.into_rgba8();
        // gpui takes the blue first.
        image.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(image)])))
    }
    static DARK: Drawn = LazyLock::new(|| read(include_bytes!("../assets/board/empty-dark.webp")));
    static LIGHT: Drawn = LazyLock::new(|| read(include_bytes!("../assets/board/empty-light.webp")));
    if light { LIGHT.clone() } else { DARK.clone() }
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
            if self.writing.take().is_some() {
                window.focus(&self.focus, cx);
            }
        }
        self.rosier.update(cx, |r, cx| {
            theme::set_light(r.light_scheme(window));
            let b = &mut r.boards;
            // What was just put there is in view, with all the rest if it was not.
            if let Some(added) = b.show.take()
                && let Some(around) = b.board.bounds(Some(&added))
            {
                b.board.view.reveal(around, plane);
                b.view_unsaved = true;
            }
            r.read_board_pictures(plane, scale, cx);
            if !self.docked {
                r.boards.place = Some(window.bounds());
            }
            r.boards.plane = Some(plane);
        });
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let awake = self.awake.elapsed() < awake_for()
            || self.drag.is_some()
            || self.menu
            || self.writing.is_some()
            || b.board.items().is_empty();
        let near = |i: &&Item| {
            let (x, y, w, h) = b.board.view.on_screen((i.x, i.y, i.w, i.h));
            x < plane.0 && y < plane.1 && x + w > 0.0 && y + h > 0.0
        };
        let items: Vec<AnyElement> = b.board.items().iter().filter(near).flat_map(|i| self.item(i, cx)).collect();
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
            .on_key_down(cx.listener(Self::on_key))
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
            .when(!self.docked, |d| d.child(crate::ui_lock::watch_mouse(self.rosier.downgrade())))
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
                        window.focus(&this.focus, cx);
                        this.rosier.update(cx, |r, cx| {
                            if let Some((paths, _)) = r.boards.dragged.take() {
                                r.drop_tiles(&paths, Some(at), cx);
                            }
                        });
                    }))
                    .on_drop(cx.listener(|this, _: &ExternalPaths, _, cx| this.say("board.only-library", cx)))
                    .when(!some, |d| d.child(self.empty(plane)))
                    .children(items)
                    .children((b.looking.is_none()).then(|| self.frames(cx)).into_iter().flatten())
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
                    .when(awake, |d| d.children(self.picked_bar(cx)))
                    // A narrow window has room for one of the two.
                    .when(awake && some && b.looking.is_none() && (plane.0 > 480.0 || b.picked.is_empty()), |d| {
                        d.child(self.zoom_bar(cx))
                    }),
            )
            .child(watch_pointer(cx.entity().downgrade()))
            .child(self.bar(window, cx).when(!awake, |d| d.opacity(0.35)))
            .when(self.menu, |d| d.child(self.name_menu(plane.1 - 12.0, cx)))
            .when(self.help, |d| d.child(self.help_card(cx)))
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

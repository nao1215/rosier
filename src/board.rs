//! A board, which is a plane where pictures lie wherever the user put them, each at
//! its own size, over one another or apart (#456).
//!
//! This is what is on it and what can be done with it. The window that shows it is
//! `ui_board`. Places and sizes are in the board's own units, which are pixels at
//! 100%.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// The space left around a picture that is added without a place of its own.
const GAP: f32 = 16.0;
/// How large a picture is made on an empty board, whatever its size in pixels.
const USUAL_AREA: f32 = 320.0 * 240.0;
/// The shortest side a picture can be made.
const LEAST: f32 = 24.0;
/// The longest side.
const MOST: f32 = 20_000.0;
/// How many steps can be undone.
const STEPS: usize = 200;
/// How far the view zooms out and in.
pub const ZOOM: (f32, f32) = (0.02, 16.0);

/// A picture file, or one page of a book.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Source {
    pub path: PathBuf,
    /// Counted from 0.
    pub page: Option<usize>,
}

/// The size, the time in seconds and its nanoseconds of a file when it was put on a
/// board. Another file under its name has others.
pub type Stamp = (u64, u64, u32);

/// A picture to put on a board.
#[derive(Clone, Debug)]
pub struct New {
    pub source: Source,
    /// Its width and height, of which only the shape counts.
    pub pixels: (u32, u32),
    pub stamp: Option<Stamp>,
}

/// What lies on a board, a picture or a heading.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its number on this board. Later ones are higher.
    pub id: u64,
    /// None for a heading, which is its note alone.
    pub source: Option<Source>,
    pub stamp: Option<Stamp>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// One line under the picture.
    pub note: String,
}

impl Item {
    fn contains(&self, (x, y): (f32, f32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    /// Whether it and the rectangle `(x, y, w, h)` share any of the plane.
    fn meets(&self, (x, y, w, h): Rect) -> bool {
        self.x < x + w && x < self.x + self.w && self.y < y + h && y < self.y + self.h
    }
}

/// The width over the height of a picture of `(w, h)` pixels.
fn shape_of((w, h): (u32, u32)) -> f32 {
    (w.max(1) as f32 / h.max(1) as f32).clamp(0.02, 50.0)
}

/// The width and height that cover `area` in `shape`.
fn sides(area: f32, shape: f32) -> (f32, f32) {
    ((area * shape).sqrt(), (area / shape).sqrt())
}

/// Left, top, width and height.
pub type Rect = (f32, f32, f32, f32);

/// Where new pictures go. `alone` is one picture that came by itself.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    /// Beside the others, as nobody looks at the board.
    Beside,
    /// Where they were let go of. One goes there exactly.
    At { at: (f32, f32), alone: bool },
    /// Where they are seen, in this part of the plane.
    Seen { part: Rect, alone: bool },
}

/// How many pictures of the first one's size a window has room for, about.
const FIT: f32 = 12.0;
/// How small a new picture is made to find a place in sight.
const SMALLER: [f32; 4] = [1.0, 0.8, 0.65, 0.5];

/// How far apart pictures lie that are put on one another.
const PILE: f32 = 28.0;

/// A corner of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner {
    pub right: bool,
    pub bottom: bool,
}

/// What part of the plane the window shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The point of the plane at the top left of the window.
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        View { x: 0.0, y: 0.0, zoom: 1.0 }
    }
}

impl View {
    /// The point of the plane under `at` in the window.
    pub fn on_board(&self, at: (f32, f32)) -> (f32, f32) {
        (self.x + at.0 / self.zoom, self.y + at.1 / self.zoom)
    }

    /// Where `r` of the plane is in the window.
    pub fn on_screen(&self, (x, y, w, h): Rect) -> Rect {
        ((x - self.x) * self.zoom, (y - self.y) * self.zoom, w * self.zoom, h * self.zoom)
    }

    /// Zooms by `by`. What is under `at` in the window stays there.
    pub fn zoom_at(&mut self, at: (f32, f32), by: f32) {
        let under = self.on_board(at);
        self.zoom = (self.zoom * by).clamp(ZOOM.0, ZOOM.1);
        (self.x, self.y) = (under.0 - at.0 / self.zoom, under.1 - at.1 / self.zoom);
    }

    /// The part of the plane that a window of `size` shows.
    pub fn seen(&self, size: (f32, f32)) -> Rect {
        (self.x, self.y, size.0 / self.zoom, size.1 / self.zoom)
    }

    /// Brings `r` into a window of `size`. The view moves no further than it has to, and
    /// what was seen stays where `r` is too large for it.
    pub fn reveal(&mut self, r: Rect, size: (f32, f32)) {
        const EDGE: f32 = 24.0;
        let (x, y, w, h) = self.on_screen(r);
        let past = |at: f32, long: f32, room: f32| {
            if at < EDGE { at - EDGE } else { (at + long + EDGE - room).max(0.0) }
        };
        if x >= 0.0 && y >= 0.0 && x + w <= size.0 && y + h <= size.1 {
            return;
        }
        if w + 2.0 * EDGE <= size.0 && h + 2.0 * EDGE <= size.1 {
            (self.x, self.y) = (self.x + past(x, w, size.0) / self.zoom, self.y + past(y, h, size.1) / self.zoom);
            return;
        }
        let seen = self.seen(size);
        let (left, top) = (r.0.min(seen.0), r.1.min(seen.1));
        let (right, bottom) = ((r.0 + r.2).max(seen.0 + seen.2), (r.1 + r.3).max(seen.1 + seen.3));
        self.show((left, top, right - left, bottom - top), size);
    }

    /// Shows all of `r` in a window of `size`, no larger than it is.
    pub fn show(&mut self, (x, y, w, h): Rect, size: (f32, f32)) {
        // With room for the note under the lowest picture.
        let margin = 72.0;
        let fit = ((size.0 - margin) / w.max(1.0)).min((size.1 - margin) / h.max(1.0));
        self.zoom = fit.clamp(ZOOM.0, 1.0);
        (self.x, self.y) = (x + w / 2.0 - size.0 / 2.0 / self.zoom, y + h / 2.0 - size.1 / 2.0 / self.zoom);
    }
}

/// A board and what was done to it.
#[derive(Clone, Debug, Default)]
pub struct Board {
    /// From the one at the back to the one in front.
    items: Vec<Item>,
    pub view: View,
    /// Nothing on it moves, changes or goes away. New pictures still come in.
    pub locked: bool,
    last_id: u64,
    undo: Vec<Vec<Item>>,
    redo: Vec<Vec<Item>>,
    /// The items as a drag began, until it ends.
    before_drag: Option<Vec<Item>>,
    /// The drop whose pictures the last step put here. More of them join it.
    joins: Option<u64>,
}

impl Board {
    /// A board with `items` on it, from the back to the front, as it was kept.
    pub fn with(items: Vec<Item>, view: View, locked: bool) -> Board {
        let last_id = items.iter().map(|i| i.id).max().unwrap_or(0);
        Board { items, view, locked, last_id, ..Board::default() }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The item that shows `source`.
    pub fn find(&self, source: &Source) -> Option<u64> {
        self.items.iter().find(|i| i.source.as_ref() == Some(source)).map(|i| i.id)
    }

    /// The one in front at `at` of the plane, `headings` counted or not.
    pub fn at(&self, at: (f32, f32), headings: bool) -> Option<u64> {
        self.items.iter().rev().find(|i| (headings || i.source.is_some()) && i.contains(at)).map(|i| i.id)
    }

    /// Those that `r` covers any part of.
    pub fn within(&self, r: Rect) -> HashSet<u64> {
        self.items.iter().filter(|i| i.meets(r)).map(|i| i.id).collect()
    }

    /// The smallest rectangle around the items `of`, or around all of them.
    pub fn bounds(&self, of: Option<&HashSet<u64>>) -> Option<Rect> {
        let mut around: Option<(f32, f32, f32, f32)> = None;
        for i in self.items.iter().filter(|i| of.is_none_or(|of| of.contains(&i.id))) {
            let (l, t, r, b) = around.unwrap_or((i.x, i.y, i.x + i.w, i.y + i.h));
            around = Some((l.min(i.x), t.min(i.y), r.max(i.x + i.w), b.max(i.y + i.h)));
        }
        around.map(|(l, t, r, b)| (l, t, r - l, b - t))
    }

    /// The pictures in the order they were added.
    pub fn as_added(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.items.iter().filter(|i| i.source.is_some()).map(|i| i.id).collect();
        ids.sort_unstable();
        ids
    }

    /// Puts `pictures` on the board and returns the number each has. One that is
    /// there already stays as it is.
    ///
    /// They go to free space at `place`, and no other picture moves. This works with the padlock closed too. Those that come
    /// one after another with the same `drop` are one step to undo, and a drag under
    /// way does not take them along.
    pub fn add(&mut self, pictures: Vec<New>, place: Place, drop: u64) -> Vec<u64> {
        let before = self.before_drag.clone().unwrap_or_else(|| self.items.clone());
        let area = match place {
            // The first ones leave room for more in the window.
            Place::Seen { part, .. } if self.items.iter().all(|i| i.source.is_none()) => part.2 * part.3 / FIT,
            _ => self.usual_area(),
        };
        let middle = |(x, y, w, h): Rect| (x + w / 2.0, y + h / 2.0);
        let near = match place {
            Place::At { at, .. } => at,
            Place::Seen { part, .. } => middle(part),
            Place::Beside => self.bounds(None).map_or((0.0, 0.0), middle),
        };
        let mut ids = Vec::with_capacity(pictures.len());
        // How far out the last one of a size went. All is taken up to there for the
        // next of that size.
        let mut out_to: HashMap<(u32, u32), i32> = HashMap::new();
        let mut room = true;
        for New { source, pixels, stamp } in pictures {
            if let Some(id) = self.find(&source) {
                ids.push(id);
                continue;
            }
            let (mut w, mut h) = sides(area, shape_of(pixels));
            let ring = out_to.entry((w.to_bits(), h.to_bits())).or_default();
            let exactly = (near.0 - w / 2.0, near.1 - h / 2.0);
            let (x, y) = match place {
                Place::At { alone: true, .. } => exactly,
                Place::Seen { part, alone } => {
                    // Once there is no more room in sight, the rest goes around.
                    let there = room
                        .then(|| {
                            // Smaller where that finds it a place among the others.
                            let by = if alone { &SMALLER[..] } else { &SMALLER[..1] };
                            by.iter().find_map(|by| Some((*by, self.free_in(part, (w * by, h * by))?)))
                        })
                        .flatten();
                    room = there.is_some();
                    let there = there.map(|(by, at)| {
                        (w, h) = (w * by, h * by);
                        at
                    });
                    match there {
                        Some(at) => at,
                        None if alone => self.on_the_pile(exactly),
                        None => self.free_space(near, (w, h), ring),
                    }
                }
                _ => self.free_space(near, (w, h), ring),
            };
            let id = self.put(Item { id: 0, source: Some(source), stamp, x, y, w, h, note: String::new() });
            ids.push(id);
            if let Some(before) = &mut self.before_drag {
                before.extend(self.items.last().cloned());
            }
        }
        if self.joins == Some(drop) {
            self.redo.clear();
        } else if self.done_since(before) {
            self.joins = Some(drop);
        }
        ids
    }

    /// Puts a heading `text` of the size `(w, h)` with its middle at `at`.
    pub fn add_heading(&mut self, text: &str, at: (f32, f32), (w, h): (f32, f32)) -> Option<u64> {
        let text = one_line(text);
        if self.locked || text.is_empty() {
            return None;
        }
        let before = self.items.clone();
        let id =
            self.put(Item { id: 0, source: None, stamp: None, x: at.0 - w / 2.0, y: at.1 - h / 2.0, w, h, note: text });
        self.done_since(before);
        Some(id)
    }

    fn put(&mut self, item: Item) -> u64 {
        self.last_id += 1;
        self.items.push(Item { id: self.last_id, ..item });
        self.last_id
    }

    /// The area in the middle of those of the pictures here, so that a new one is
    /// about as large as they are.
    fn usual_area(&self) -> f32 {
        let mut areas: Vec<f32> = self.items.iter().filter(|i| i.source.is_some()).map(|i| i.w * i.h).collect();
        areas.sort_by(f32::total_cmp);
        areas.get(areas.len() / 2).copied().unwrap_or(USUAL_AREA)
    }

    /// `at`, or a little aside where a picture has that place, so that both are seen.
    fn on_the_pile(&self, at: (f32, f32)) -> (f32, f32) {
        let taken = |(x, y): (f32, f32)| {
            self.items.iter().any(|i| (i.x - x).abs() < PILE / 2.0 && (i.y - y).abs() < PILE / 2.0)
        };
        // Down to the right, then from beside the first again.
        let spot = |k: usize| (at.0 + PILE * (k % 6) as f32, at.1 + PILE * ((k / 6 + k % 6) % 6) as f32);
        (0..36).map(spot).find(|at| !taken(*at)).unwrap_or(at)
    }

    /// The place in `part` nearest to its middle where one of `(w, h)` lies over nothing.
    fn free_in(&self, part: Rect, (w, h): (f32, f32)) -> Option<(f32, f32)> {
        let (across, down) = (part.2 - w - 2.0 * GAP, part.3 - h - 2.0 * GAP);
        if across < 0.0 || down < 0.0 {
            return None;
        }
        const N: usize = 24;
        let spot = |k: usize, room: f32| GAP + room * k as f32 / N as f32;
        let mut best: Option<(f32, (f32, f32))> = None;
        for k in 0..=N * (N + 2) {
            let (i, j) = (k % (N + 1), k / (N + 1));
            let (dx, dy) = (spot(i, across), spot(j, down));
            let apart = (dx - GAP - across / 2.0).hypot(dy - GAP - down / 2.0);
            let at = (part.0 + dx, part.1 + dy);
            if best.is_none_or(|(b, _)| apart < b) && self.is_free((at.0, at.1, w, h)) {
                best = Some((apart, at));
            }
        }
        best.map(|(_, at)| at)
    }

    /// Whether nothing lies in `r` or close to it, nor a picture dragged now that goes
    /// back there when that is given up.
    fn is_free(&self, (x, y, w, h): Rect) -> bool {
        let r = (x - GAP, y - GAP, w + 2.0 * GAP, h + 2.0 * GAP);
        !self.items.iter().chain(self.before_drag.iter().flatten()).any(|i| i.meets(r))
    }

    /// The top left of the place nearest to `near` where one of `(w, h)` lies over
    /// nothing. Looked for in rings around it, from `first` on, which is then the one
    /// it was found in.
    fn free_space(&self, near: (f32, f32), (w, h): (f32, f32), first: &mut i32) -> (f32, f32) {
        let start = (near.0 - w / 2.0, near.1 - h / 2.0);
        let step = (w.min(h) / 4.0).max(8.0);
        let free = |x: f32, y: f32| self.is_free((x, y, w, h));
        // Past the farthest item every place is free.
        let far = self.items.iter().fold(0.0f32, |far, i| {
            let across = (i.x - start.0).abs().max((i.x + i.w - start.0).abs());
            far.max(across).max((i.y - start.1).abs()).max((i.y + i.h - start.1).abs())
        });
        let rings = ((far + w.max(h) + 2.0 * GAP) / step).ceil() as i32 + 1;
        for ring in *first..=rings {
            let mut best: Option<(f32, (f32, f32))> = None;
            let mut look = |i: i32, k: i32| {
                let (dx, dy) = (i as f32 * step, k as f32 * step);
                let apart = dx * dx + dy * dy;
                if best.is_none_or(|(b, _)| apart < b) && free(start.0 + dx, start.1 + dy) {
                    best = Some((apart, (start.0 + dx, start.1 + dy)));
                }
            };
            for i in -ring..=ring {
                look(i, -ring);
                look(i, ring);
                look(-ring, i);
                look(ring, i);
            }
            if let Some((_, at)) = best {
                *first = ring;
                return at;
            }
        }
        (start.0 + rings as f32 * step, start.1)
    }

    /// Notes the items as a drag begins, to undo all of it as one step. False with
    /// the padlock closed.
    pub fn drag_began(&mut self) -> bool {
        if self.locked {
            return false;
        }
        self.before_drag = Some(self.items.clone());
        true
    }

    /// The items as they are to be kept, which is without a drag that is not over.
    pub fn settled(&self) -> &[Item] {
        self.before_drag.as_deref().unwrap_or(&self.items)
    }

    /// Whether a drag is under way.
    pub fn dragging(&self) -> bool {
        self.before_drag.is_some()
    }

    /// Moves `ids` to `(dx, dy)` from where they were as the drag began. They come in
    /// front of the others, so that none is lost behind one it is put on.
    pub fn drag_to(&mut self, ids: &HashSet<u64>, (dx, dy): (f32, f32)) {
        let Some(before) = &self.before_drag else { return };
        self.items.sort_by_key(|i| ids.contains(&i.id));
        for i in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
            if let Some(was) = before.iter().find(|was| was.id == i.id) {
                (i.x, i.y) = (was.x + dx, was.y + dy);
            }
        }
    }

    /// Sizes picture `id` so that `corner` comes to `to`, as near as its shape
    /// allows. The corner across stays where it was.
    pub fn size_to(&mut self, id: u64, corner: Corner, to: (f32, f32)) {
        let Some(before) = &self.before_drag else { return };
        let Some((i, was)) = self.items.iter_mut().zip(before).find(|(i, _)| i.id == id) else { return };
        let fixed =
            (if corner.right { was.x } else { was.x + was.w }, if corner.bottom { was.y } else { was.y + was.h });
        let (dx, dy) = (
            if corner.right { to.0 - fixed.0 } else { fixed.0 - to.0 },
            if corner.bottom { to.1 - fixed.1 } else { fixed.1 - to.1 },
        );
        // How far along the diagonal the pointer is.
        let by = (dx * was.w + dy * was.h) / (was.w * was.w + was.h * was.h);
        let (least, most) = (LEAST / was.w.min(was.h), MOST / was.w.max(was.h));
        let by = by.clamp(least.min(1.0), most.max(1.0));
        (i.w, i.h) = (was.w * by, was.h * by);
        i.x = if corner.right { fixed.0 } else { fixed.0 - i.w };
        i.y = if corner.bottom { fixed.1 } else { fixed.1 - i.h };
    }

    /// Ends a drag. Returns whether it changed anything.
    pub fn drag_ended(&mut self) -> bool {
        self.before_drag.take().is_some_and(|before| self.done_since(before))
    }

    /// Puts everything back as it was when the drag began.
    pub fn drag_dropped(&mut self) {
        if let Some(before) = self.before_drag.take() {
            self.items = before;
        }
    }

    /// Puts `ids` in front of all others, or behind them, in the order they have.
    pub fn restack(&mut self, ids: &HashSet<u64>, front: bool) -> bool {
        self.change(|items| items.sort_by_key(|i| ids.contains(&i.id) == front))
    }

    pub fn take_off(&mut self, ids: &HashSet<u64>) -> bool {
        self.change(|items| items.retain(|i| !ids.contains(&i.id)))
    }

    pub fn empty(&mut self) -> bool {
        self.change(Vec::clear)
    }

    /// Writes `note` under picture `id`, or has the heading say it, which is then
    /// `wide`. A heading left without text goes.
    pub fn set_note(&mut self, id: u64, note: &str, wide: f32) -> bool {
        let note = one_line(note);
        self.change(|items| {
            let Some(at) = items.iter().position(|i| i.id == id) else { return };
            let heading = items[at].source.is_none();
            if note.is_empty() && heading {
                items.remove(at);
            } else if items[at].note != note {
                items[at].note = note;
                if heading {
                    items[at].w = wide;
                }
            }
        })
    }

    /// Has picture `id` be `new` from now on. It keeps its middle and its area, and
    /// takes the shape of what it shows. False when that is on the board already.
    pub fn relink(&mut self, id: u64, new: New) -> bool {
        if self.find(&new.source).is_some_and(|k| k != id) {
            return false;
        }
        self.change(|items| {
            let Some(i) = items.iter_mut().find(|i| i.id == id && i.source.is_some()) else { return };
            let shape = shape_of(new.pixels);
            if (i.w / i.h / shape - 1.0).abs() > 0.02 {
                let (middle, (w, h)) = ((i.x + i.w / 2.0, i.y + i.h / 2.0), sides(i.w * i.h, shape));
                (i.x, i.y, i.w, i.h) = (middle.0 - w / 2.0, middle.1 - h / 2.0, w, h);
            }
            (i.source, i.stamp) = (Some(new.source), new.stamp);
        })
    }

    /// Lays the pictures `ids`, or all of them, in rows of one height with nothing
    /// over another, from where the first of them is. Headings stay. Pictures left
    /// out are not covered.
    pub fn tidy(&mut self, ids: Option<&HashSet<u64>>) -> bool {
        let of = |i: &Item| i.source.is_some() && ids.is_none_or(|ids| ids.contains(&i.id));
        let all: HashSet<u64> = self.items.iter().filter(|i| of(i)).map(|i| i.id).collect();
        let Some((left, top, _, _)) = self.bounds(Some(&all)) else { return false };
        // The height at which they cover as much as now, so that a second time
        // changes nothing.
        let (mut area, mut shapes) = (0.0, 0.0);
        for i in self.items.iter().filter(|i| of(i)) {
            (area, shapes) = (area + i.w * i.h, shapes + i.w / i.h);
        }
        let height = (area / shapes).sqrt().max(LEAST);
        // About as wide as four thirds of its height.
        let across = shapes * height + all.len() as f32 * GAP;
        let row_w = (across * height * 4.0 / 3.0).sqrt().max(height);
        let mut order: Vec<usize> = (0..self.items.len()).filter(|&k| all.contains(&self.items[k].id)).collect();
        order.sort_by_key(|&k| self.items[k].id);
        let (mut x, mut y, mut noted) = (left, top, false);
        let mut to = Vec::with_capacity(order.len());
        for k in order {
            let i = &self.items[k];
            let w = i.w / i.h * height;
            if x > left && x + w > left + row_w {
                (x, y) = (left, y + height + GAP + if noted { NOTE_H } else { 0.0 });
                noted = false;
            }
            to.push((k, (x, y, w, height)));
            noted |= !i.note.is_empty();
            x += w + GAP;
        }
        // A few of them go beside the others when they would lie over those.
        if ids.is_some() {
            let (w, h) =
                to.iter().fold((0.0f32, 0.0f32), |(w, h), (_, r)| (w.max(r.0 + r.2 - left), h.max(r.1 + r.3 - top)));
            let others = Board {
                items: self.items.iter().filter(|i| !all.contains(&i.id)).cloned().collect(),
                ..Board::default()
            };
            let at = others.free_space((left + w / 2.0, top + h / 2.0), (w, h), &mut 0);
            for (_, r) in &mut to {
                (r.0, r.1) = (r.0 + at.0 - left, r.1 + at.1 - top);
            }
        }
        let there = |i: &Item, r: Rect| {
            [(i.x, r.0), (i.y, r.1), (i.w, r.2), (i.h, r.3)].iter().all(|(a, b)| (a - b).abs() < 0.1)
        };
        if to.iter().all(|&(k, r)| there(&self.items[k], r)) {
            return false;
        }
        self.change(|items| {
            for (k, r) in to {
                let i = &mut items[k];
                (i.x, i.y, i.w, i.h) = r;
            }
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.locked && !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.locked && !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        if self.locked || self.before_drag.is_some() {
            return false;
        }
        let Some(before) = self.undo.pop() else { return false };
        self.joins = None;
        self.redo.push(std::mem::replace(&mut self.items, before));
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.locked || self.before_drag.is_some() {
            return false;
        }
        let Some(after) = self.redo.pop() else { return false };
        self.joins = None;
        self.undo.push(std::mem::replace(&mut self.items, after));
        true
    }

    /// Makes one step of `change`, unless the padlock is closed. Returns whether it
    /// changed anything.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Item>)) -> bool {
        if self.locked || self.before_drag.is_some() {
            return false;
        }
        let before = self.items.clone();
        change(&mut self.items);
        self.done_since(before)
    }

    /// Makes what changed since `before` one step to undo.
    fn done_since(&mut self, before: Vec<Item>) -> bool {
        if before == self.items {
            return false;
        }
        self.redo.clear();
        self.joins = None;
        self.undo.push(before);
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        true
    }
}

/// The room under a picture for its note.
pub const NOTE_H: f32 = 24.0;

/// `text` as one line, without space around it.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(n: usize) -> Source {
        Source { path: format!("/p/{n}.jpg").into(), page: None }
    }

    fn new(source: Source, pixels: (u32, u32)) -> New {
        New { source, pixels, stamp: None }
    }

    /// Puts `pictures` there as a drop of their own.
    fn put(b: &mut Board, pictures: Vec<New>, near: Option<(f32, f32)>) -> Vec<u64> {
        let drop = b.last_id + 1000;
        b.add(pictures, near.map_or(Place::Beside, |at| Place::At { at, alone: false }), drop)
    }

    fn with(n: usize) -> Board {
        let mut b = Board::default();
        let sizes = [(4000, 3000), (32, 32), (600, 1800), (8000, 1000), (1920, 1080)];
        put(&mut b, (0..n).map(|k| new(source(k), sizes[k % 5])).collect(), None);
        b
    }

    fn one(id: u64) -> HashSet<u64> {
        HashSet::from([id])
    }

    fn apart(b: &Board) -> bool {
        b.items().iter().enumerate().all(|(k, i)| b.items()[k + 1..].iter().all(|o| !o.meets((i.x, i.y, i.w, i.h))))
    }

    /// Twenty files dropped at once lie apart, move nothing, and one undo takes
    /// off those twenty and nothing else.
    #[test]
    fn many_added_at_once_lie_apart_and_go_as_one_step() {
        let mut b = with(12);
        let before = b.items().to_vec();
        put(&mut b, (100..120).map(|k| new(source(k), (300, 200))).collect(), Some((50.0, 50.0)));
        assert_eq!(b.items().len(), 32);
        assert_eq!(b.items()[..12], before[..]);
        assert!(apart(&b));
        assert!(b.undo());
        assert_eq!(b.items(), before);
        assert!(b.redo() && b.items().len() == 32);
    }

    /// An icon and a 50 MP photo are about as large as each other, in their own
    /// shapes.
    #[test]
    fn a_new_picture_is_as_large_as_the_others() {
        let mut b = with(5);
        let areas: Vec<f32> = b.items().iter().map(|i| i.w * i.h).collect();
        assert!(areas.iter().all(|a| (a / areas[0] - 1.0).abs() < 0.01), "{areas:?}");
        assert!((b.items()[2].w / b.items()[2].h - 1.0 / 3.0).abs() < 0.01);
        // Once most are larger, so is the next.
        for id in 1..=5 {
            let i = b.item(id).unwrap().clone();
            b.drag_began();
            b.size_to(id, Corner { right: true, bottom: true }, (i.x + i.w * 2.0, i.y + i.h * 2.0));
            b.drag_ended();
        }
        let id = put(&mut b, vec![new(source(9), (100, 100))], None)[0];
        let i = b.item(id).unwrap();
        assert!((i.w * i.h / (areas[0] * 4.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn one_already_there_is_not_added_again() {
        let mut b = with(3);
        let before = b.items().to_vec();
        assert_eq!(put(&mut b, vec![new(source(1), (10, 10))], Some((900.0, 900.0))), vec![2]);
        assert_eq!(b.items(), before);
        // Two pages of a book are two pictures.
        let page = |page| Source { path: "/b.cbz".into(), page: Some(page) };
        assert_eq!(put(&mut b, vec![new(page(12), (10, 20)), new(page(13), (10, 20))], None), vec![4, 5]);
    }

    /// Each corner sizes the picture in its shape while the one across stays.
    #[test]
    fn a_corner_sizes_a_picture_in_its_shape() {
        for corner in [(true, true), (false, true), (true, false), (false, false)] {
            let corner = Corner { right: corner.0, bottom: corner.1 };
            let mut b = with(1);
            let was = b.items()[0].clone();
            let across =
                |i: &Item| (if corner.right { i.x } else { i.x + i.w }, if corner.bottom { i.y } else { i.y + i.h });
            let to = (
                if corner.right { was.x + was.w * 1.5 } else { was.x - was.w * 0.5 },
                if corner.bottom { was.y + was.h * 1.5 } else { was.y - was.h * 0.5 },
            );
            b.drag_began();
            // Past the corner across it stops at the least size.
            b.size_to(1, corner, across(&was));
            assert!(b.items()[0].w.min(b.items()[0].h) >= LEAST - 0.01);
            b.size_to(1, corner, to);
            let now = &b.items()[0];
            assert!((now.w / was.w - 1.5).abs() < 0.001 && (now.w / now.h - was.w / was.h).abs() < 0.001);
            let (a, c) = (across(now), across(&was));
            assert!((a.0 - c.0).abs() < 0.01 && (a.1 - c.1).abs() < 0.01, "{corner:?}");
            assert!(b.drag_ended() && b.undo());
            assert_eq!(b.items()[0], was, "one step");
        }
    }

    /// Pictures can lie over one another. A drag moves those picked and is one step,
    /// and one let go of where it began is none.
    #[test]
    fn a_drag_moves_the_picked_ones_anywhere() {
        let mut b = with(3);
        let (first, second) = (b.items()[0].clone(), b.items()[1].clone());
        assert!(b.drag_began());
        for k in 1..=10 {
            let part = k as f32 / 10.0;
            b.drag_to(&one(1), ((second.x - first.x) * part, (second.y - first.y) * part));
        }
        assert!(b.drag_ended() && !apart(&b));
        assert_eq!(b.at((second.x + 5.0, second.y + 5.0), true), Some(1), "the one moved is in front");
        assert!(b.restack(&one(1), false));
        assert_eq!(b.at((second.x + 5.0, second.y + 5.0), true), Some(2));
        assert!(b.undo() && b.undo());
        assert_eq!(b.item(1), Some(&first));
        b.drag_began();
        b.drag_to(&one(3), (5.0, 0.0));
        b.drag_to(&one(3), (0.0, 0.0));
        assert!(!b.drag_ended());
        b.drag_began();
        b.drag_to(&one(1), (5.0, 0.0));
        b.drag_dropped();
        assert_eq!(b.item(1), Some(&first));
    }

    /// With the padlock closed nothing moves, changes or goes away. New pictures
    /// come in.
    #[test]
    fn a_closed_padlock_keeps_everything() {
        let mut b = with(4);
        b.set_note(1, "hands", 50.0);
        b.locked = true;
        let before = b.items().to_vec();
        let all: HashSet<u64> = (1..=4).collect();
        assert!(!b.drag_began());
        b.drag_to(&all, (9.0, 9.0));
        b.size_to(1, Corner { right: true, bottom: true }, (900.0, 900.0));
        assert!(!b.drag_ended());
        assert!(!b.restack(&one(1), true) && !b.take_off(&all) && !b.empty() && !b.tidy(None));
        assert!(!b.set_note(1, "feet", 50.0) && b.add_heading("A", (0.0, 0.0), (50.0, 20.0)).is_none());
        assert!(!b.undo() && !b.redo() && !b.can_undo());
        assert_eq!(b.items(), before);
        assert_eq!(put(&mut b, vec![new(source(50), (10, 10))], None), vec![5]);
        assert_eq!(b.items()[..4], before[..]);
    }

    /// Tidy up lays all in rows of one height, apart and in the order they were
    /// added. Emptied by mistake, all of it comes back.
    #[test]
    fn tidy_and_empty_are_one_step_each() {
        let mut b = with(20);
        b.set_note(3, "  too \n dark ", 50.0);
        assert_eq!(b.item(3).unwrap().note, "too dark");
        b.drag_began();
        b.drag_to(&(1..=20).collect(), (0.0, 0.0));
        b.drag_ended();
        assert!(b.tidy(None) && apart(&b));
        let h = b.items()[0].h;
        assert!(b.items().iter().all(|i| (i.h - h).abs() < 0.01));
        let (_, _, w, all_h) = b.bounds(None).unwrap();
        assert!((0.5..4.0).contains(&(w / all_h)), "{w} x {all_h}");
        let tidied = b.items().to_vec();
        assert!(!b.tidy(None), "nothing left to do");
        assert!(b.empty() && b.items().is_empty() && b.undo());
        assert_eq!(b.items(), tidied);
        // A heading without text goes, a picture without a note stays.
        let id = b.add_heading("birds", (0.0, -90.0), (80.0, 30.0)).unwrap();
        assert!(b.set_note(id, " ", 50.0) && b.item(id).is_none());
        assert!(b.set_note(3, "", 50.0) && b.item(3).is_some());
    }

    /// What is under the pointer stays there as the view zooms, and the whole board
    /// fits the window.
    #[test]
    fn the_view_zooms_around_the_pointer() {
        let mut v = View { x: 40.0, y: -10.0, zoom: 0.7 };
        let under = v.on_board((300.0, 200.0));
        for by in [1.2, 1.2, 0.5, 90.0, 0.0001] {
            v.zoom_at((300.0, 200.0), by);
            let now = v.on_board((300.0, 200.0));
            assert!((now.0 - under.0).abs() < 0.1 && (now.1 - under.1).abs() < 0.1, "{by}");
        }
        let b = with(20);
        let all = b.bounds(None).unwrap();
        v.show(all, (800.0, 600.0));
        let (x, y, w, h) = v.on_screen(all);
        assert!(x >= 0.0 && y >= 0.0 && x + w <= 800.0 && y + h <= 600.0);
        assert_eq!(b.within(all).len(), 20);
    }

    /// Any run of steps undoes to the beginning and redoes to the end.
    #[test]
    fn every_step_undoes_and_redoes() {
        for seed in 0..40u64 {
            let mut n = seed * 7919 + 1;
            let mut next = |m: u64| {
                n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (n >> 33) % m
            };
            let mut b = with(6);
            let mut seen = vec![b.items().to_vec()];
            for step in 0..60 {
                let id = next(12) + 1;
                let changed = match next(7) {
                    0 => put(&mut b, vec![new(source(step + 200), (next(900) as u32, next(900) as u32))], None)
                        .is_empty(),
                    1 => b.restack(&one(id), next(2) == 0),
                    2 => b.take_off(&one(id)),
                    3 => b.set_note(id, ["", "a", "b"][next(3) as usize], 50.0),
                    4 => b.tidy(None),
                    5 => {
                        b.drag_began();
                        b.size_to(id, Corner { right: next(2) == 0, bottom: next(2) == 0 }, (next(999) as f32, 9.0));
                        b.drag_ended()
                    }
                    _ => {
                        b.drag_began();
                        b.drag_to(&one(id), (next(99) as f32, next(99) as f32));
                        b.drag_ended()
                    }
                };
                if changed || b.items() != seen.last().unwrap() {
                    seen.push(b.items().to_vec());
                }
                assert!(b.items().iter().all(|i| i.w.is_finite() && i.w > 0.0 && i.h > 0.0));
            }
            let end = b.items().to_vec();
            for was in seen[..seen.len() - 1].iter().rev() {
                assert!(b.undo());
                assert_eq!(b.items(), was);
            }
            while b.redo() {}
            assert_eq!(b.items(), end);
        }
    }

    /// Files that come one after another from one drop are one step, whatever is
    /// dragged meanwhile. The drag is a step of its own, and dropping it takes none
    /// of them away.
    #[test]
    fn a_drop_that_comes_in_parts_is_one_step() {
        let mut b = with(2);
        let before = b.items().to_vec();
        let part = |k: usize| vec![new(source(k), (300, 200))];
        b.add(part(10), Place::Beside, 1);
        b.drag_began();
        b.drag_to(&one(1), (500.0, 0.0));
        b.add(part(11), Place::Beside, 1);
        b.add(part(12), Place::Beside, 1);
        b.drag_dropped();
        assert_eq!(b.items().len(), 5);
        assert_eq!(b.items()[..2], before[..]);
        b.drag_began();
        b.drag_to(&one(1), (500.0, 0.0));
        b.add(part(13), Place::Beside, 2);
        assert!(!b.undo() && !b.take_off(&one(2)), "not in the middle of a drag");
        assert!(b.drag_ended() && b.undo());
        assert_eq!((b.item(1), b.items().len()), (Some(&before[0]), 6));
        assert!(b.undo() && b.items().len() == 5 && b.undo());
        assert_eq!(b.items(), before);
        assert!(b.redo() && b.items().len() == 5);
        // What comes while one is dragged away does not take its place.
        b.drag_began();
        b.drag_to(&one(1), (5000.0, 0.0));
        b.add(part(14), Place::At { at: (before[0].x + 50.0, before[0].y + 50.0), alone: false }, 4);
        b.drag_dropped();
        assert!(apart(&b));
        b.undo();
        // Past a step in between, the rest of a drop is one of its own.
        b.add(part(20), Place::Beside, 3);
        b.restack(&one(1), true);
        b.add(part(21), Place::Beside, 3);
        assert!(b.undo() && b.items().len() == 6);
    }

    /// A picture that is another file now has that one's shape, around the same
    /// middle, and none is there twice.
    #[test]
    fn a_found_file_takes_its_own_shape() {
        let mut b = with(3);
        let was = b.items()[0].clone();
        assert!(!b.relink(1, new(source(1), (10, 10))), "it is there already");
        assert!(b.relink(1, new(source(70), (500, 1000))));
        let i = b.item(1).unwrap();
        assert_eq!(i.source, Some(source(70)));
        assert!((i.w / i.h - 0.5).abs() < 0.01 && (i.w * i.h / (was.w * was.h) - 1.0).abs() < 0.01);
        assert!((i.x + i.w / 2.0 - was.x - was.w / 2.0).abs() < 0.1);
        assert!(b.undo());
        assert_eq!(b.items()[0], was);
    }

    /// A few pictures laid in rows do not come to lie over those left out.
    #[test]
    fn tidying_a_few_covers_no_other() {
        for n in [4, 9, 20] {
            let mut b = with(n);
            let few: HashSet<u64> = (1..=n as u64).filter(|id| id % 2 == 1).collect();
            assert!(b.tidy(Some(&few)));
            assert!(apart(&b), "{n}");
            assert!(!b.tidy(Some(&few)));
        }
    }

    /// Three hundred files of one shape find their places without looking through
    /// what is taken each time.
    #[test]
    fn three_hundred_at_once_find_their_places() {
        let mut b = Board::default();
        let began = std::time::Instant::now();
        put(&mut b, (0..300).map(|k| new(source(k), (400, 300))).collect(), Some((0.0, 0.0)));
        assert!(apart(&b) && b.items().len() == 300);
        assert!(began.elapsed() < std::time::Duration::from_secs(2), "{:?}", began.elapsed());
    }

    /// A picture added goes where it is seen, and the view and the others stay. Without
    /// room it lies on the others, a little apart from the last. One let go of somewhere
    /// goes there.
    #[test]
    fn a_new_picture_is_seen_without_moving_the_view() {
        let mut b = with(1);
        let part = (-500.0, -400.0, 1000.0, 800.0);
        let seen =
            |i: &Item| i.x >= part.0 && i.y >= part.1 && i.x + i.w <= part.0 + part.2 && i.y + i.h <= part.1 + part.3;
        for k in 10..30 {
            b.add(vec![new(source(k), (400, 300))], Place::Seen { part, alone: true }, k as u64);
            assert!(seen(b.items().last().unwrap()), "{k}");
        }
        let places: Vec<_> = b.items().iter().map(|i| (i.x as i32, i.y as i32)).collect();
        assert!(places.iter().enumerate().all(|(k, p)| !places[k + 1..].contains(p)), "{places:?}");
        // Many at once lie apart, past the edge too.
        let mut b = with(1);
        b.add((0..30).map(|k| new(source(k + 50), (400, 300))).collect(), Place::Seen { part, alone: false }, 1);
        assert!(apart(&b));
        let id = b.add(vec![new(source(99), (400, 300))], Place::At { at: (7.0, 9.0), alone: true }, 2)[0];
        let i = b.item(id).unwrap();
        assert!((i.x + i.w / 2.0 - 7.0).abs() < 0.1 && (i.y + i.h / 2.0 - 9.0).abs() < 0.1);
    }

    /// The view moves no further than it has to.
    #[test]
    fn the_view_moves_as_little_as_it_can() {
        let size = (1000.0, 800.0);
        let mut v = View { x: 0.0, y: 0.0, zoom: 1.0 };
        v.reveal((10.0, 10.0, 300.0, 200.0), size);
        assert_eq!(v, View { x: 0.0, y: 0.0, zoom: 1.0 });
        v.reveal((900.0, 10.0, 300.0, 200.0), size);
        assert_eq!((v.y, v.zoom), (-14.0, 1.0));
        assert!((v.x - 224.0).abs() < 0.1, "{v:?}");
        // Too large for the window, it shows with all that was seen.
        let seen = v.seen(size);
        v.reveal((0.0, 0.0, 5000.0, 200.0), size);
        let (x, y, w, h) = v.on_screen(seen);
        assert!(x >= 0.0 && y >= 0.0 && x + w <= size.0 && y + h <= size.1);
    }
}

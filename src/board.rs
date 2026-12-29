//! A board, which is a plane where pictures lie wherever the user put them, each at
//! its own size, over one another or apart (#456).
//!
//! This is what is on it and what can be done with it. The window that shows it is
//! `ui_board`. Places and sizes are in the board's own units, which are pixels at
//! 100%.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The space left around a picture that is added without a place of its own.
const GAP: f32 = 16.0;
/// How large a picture is made on an empty board, whatever its size in pixels.
const USUAL_AREA: f32 = 320.0 * 240.0;
/// The shortest side a picture can be made.
const LEAST: f32 = 24.0;
/// The color of a note without paper, its text alone.
pub const CLEAR: u8 = 5;
/// The least a note is wide and tall.
const NOTE_LEAST: (f32, f32) = (60.0, 36.0);
/// The longest side.
const MOST: f32 = 20_000.0;
/// How many steps can be undone.
const STEPS: usize = 200;
/// How far the view zooms out and in.
pub const ZOOM: (f32, f32) = (0.02, 16.0);

/// A picture file, or one page of a book.
#[derive(Clone, Debug, Eq)]
pub struct Source {
    pub path: PathBuf,
    /// Counted from 0.
    pub page: Option<usize>,
}

/// As the bytes of the path. Every tile asks for itself among all of a board, and
/// `Path` compares folder by folder.
impl PartialEq for Source {
    fn eq(&self, other: &Source) -> bool {
        self.page == other.page && self.of_file(&other.path)
    }
}

impl std::hash::Hash for Source {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.path.as_os_str(), self.page).hash(state);
    }
}

impl Source {
    /// Whether it shows the file at `path`, or a page of it.
    pub fn of_file(&self, path: &Path) -> bool {
        self.path.as_os_str() == path.as_os_str()
    }

    pub fn is_video(&self) -> bool {
        self.page.is_none() && crate::media::kind_of(&self.path) == Some(crate::media::Kind::Video)
    }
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
    /// The turn it is put here with, which is the one the viewer has for it. Whatever the
    /// viewer does later, it stays that way here.
    pub turn: u8,
    pub stamp: Option<Stamp>,
}

/// What lies on a board, a picture or a sticky note.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its number on this board. Later ones are higher.
    pub id: u64,
    /// None for a sticky note.
    pub source: Option<Source>,
    pub stamp: Option<Stamp>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// What a sticky note says, in as many lines as it has.
    pub note: String,
    /// Which of the colors a sticky note has.
    pub color: u8,
    /// How the picture in the file is turned here (see `turn`). The viewer has its own.
    pub turn: u8,
    /// It shows in black and white.
    pub gray: bool,
    /// The picture that a note is stuck on, with which it goes wherever that is put.
    pub on: Option<u64>,
}

impl Item {
    fn new(source: Option<Source>, stamp: Option<Stamp>, (x, y, w, h): Rect) -> Item {
        Item { id: 0, source, stamp, x, y, w, h, note: String::new(), color: 0, turn: 0, gray: false, on: None }
    }

    fn middle(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Takes the shape of a file of `pixels`, turned as it is here, around its middle and as
    /// large as before. Returns whether it had another.
    fn take_shape(&mut self, pixels: (u32, u32)) -> bool {
        let shape = shape_of(crate::turn::size(pixels, self.turn));
        let ill = (self.w / self.h / shape - 1.0).abs() > 0.02;
        if ill {
            let (mx, my) = self.middle();
            (self.w, self.h) = sides(self.w * self.h, shape);
            (self.x, self.y) = (mx - self.w / 2.0, my - self.h / 2.0);
        }
        ill
    }

    fn contains(&self, (x, y): (f32, f32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    /// Whether a note whose middle is at `(x, y)` is on it. Its edges count, as a picture
    /// that is turned or mirrored has them on other sides.
    fn holds(&self, (x, y): (f32, f32)) -> bool {
        const NEAR: f32 = 0.01;
        let ((mx, my), (w, h)) = (self.middle(), (self.w / 2.0 + NEAR, self.h / 2.0 + NEAR));
        (x - mx).abs() <= w && (y - my).abs() <= h
    }

    /// Where it comes to when `from` goes to `to`, for its middle to stay over the same part
    /// of that.
    fn along(&self, from: &Item, to: Rect) -> (f32, f32) {
        let (mx, my) = self.middle();
        let (x, y) = ((mx - from.x) / from.w, (my - from.y) / from.h);
        (to.0 + x * to.2 - self.w / 2.0, to.1 + y * to.3 - self.h / 2.0)
    }

    /// Whether it and the rectangle `(x, y, w, h)` share any of the plane.
    fn meets(&self, (x, y, w, h): Rect) -> bool {
        self.x < x + w && x < self.x + self.w && self.y < y + h && y < self.y + self.h
    }
}

/// Rows of pictures of `shapes`, each `height` tall, from (0, 0), and how large all of it
/// is. Of the ways to break them it is the one nearest to 4 : 3 that is no larger than
/// `most`, if there is one.
fn rows(shapes: &[f32], height: f32, most: (f32, f32)) -> Option<(Vec<Rect>, (f32, f32))> {
    let broken = |row_w: f32| {
        let (mut x, mut y, mut wide) = (0.0, 0.0, 0.0f32);
        let mut out = Vec::with_capacity(shapes.len());
        for shape in shapes {
            let w = shape * height;
            if x > 0.0 && x + w > row_w {
                (x, y) = (0.0, y + height + GAP);
            }
            out.push((x, y, w, height));
            wide = wide.max(x + w);
            x += w + GAP;
        }
        (out, (wide, y + height))
    };
    // As wide as the first one, the first two and so on, past what a square of them takes.
    let few = 2 * shapes.len().isqrt() + 2;
    let widths = shapes.iter().take(few).scan(-GAP, |w, shape| {
        *w += shape * height + GAP;
        Some(*w + 0.5)
    });
    let off = |(w, h): (f32, f32)| (w / h * 0.75).ln().abs();
    let all = widths.map(broken).filter(|(_, (w, h))| *w <= most.0 && *h <= most.1);
    all.min_by(|a, b| off(a.1).total_cmp(&off(b.1)))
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
    /// From the one at the back to the one in front. What a step leaves as it was is shared
    /// with the steps to undo, of which there are many.
    items: Vec<Arc<Item>>,
    pub view: View,
    /// Nothing on it moves, changes or goes away. New pictures still come in.
    pub locked: bool,
    last_id: u64,
    undo: Vec<Vec<Arc<Item>>>,
    redo: Vec<Vec<Arc<Item>>>,
    /// The book whose page the last step turned.
    turned: Option<u64>,
    /// The items as a drag began, until it ends.
    before_drag: Option<Vec<Arc<Item>>>,
    /// What is dragged, and that with the notes stuck on it.
    taken: Option<(HashSet<u64>, HashSet<u64>)>,
}

/// The smallest rectangle around `items`.
pub fn around<'a>(items: impl IntoIterator<Item = &'a Arc<Item>>) -> Option<Rect> {
    let ends = items.into_iter().map(|i| (i.x, i.y, i.x + i.w, i.y + i.h));
    let all = ends.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
    all.map(|(l, t, r, b)| (l, t, r - l, b - t))
}

impl Board {
    /// A board with `items` on it, from the back to the front, as it was kept.
    pub fn with(items: Vec<Arc<Item>>, view: View, locked: bool) -> Board {
        let last_id = items.iter().map(|i| i.id).max().unwrap_or(0);
        let mut board = Board { items, view, locked, last_id, ..Board::default() };
        board.stick();
        board
    }

    pub fn items(&self) -> &[Arc<Item>] {
        &self.items
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id).map(Arc::as_ref)
    }

    /// The item that shows `source`.
    pub fn find(&self, source: &Source) -> Option<u64> {
        self.items.iter().find(|i| i.source.as_ref() == Some(source)).map(|i| i.id)
    }

    /// The one in front at `at` of the plane, sticky `notes` counted or not.
    pub fn at(&self, at: (f32, f32), notes: bool) -> Option<u64> {
        self.items.iter().rev().find(|i| (notes || i.source.is_some()) && i.contains(at)).map(|i| i.id)
    }

    /// Those that `r` covers any part of, sticky `notes` counted or not.
    pub fn within(&self, r: Rect, notes: bool) -> HashSet<u64> {
        self.items.iter().filter(|i| (notes || i.source.is_some()) && i.meets(r)).map(|i| i.id).collect()
    }

    /// Whether anything in front of item `id` lies over a part of `r`.
    pub fn covered(&self, id: u64, r: Rect, notes: bool) -> bool {
        self.items.iter().rev().take_while(|i| i.id != id).any(|i| (notes || i.source.is_some()) && i.meets(r))
    }

    /// Has the pictures of the files `renamed`, by the name they had, follow them, on every
    /// step to undo too. Returns whether one shows any.
    pub fn renamed(&mut self, renamed: &HashMap<&Path, &Path>) -> bool {
        let follow = |i: &mut Arc<Item>| {
            let to = i.source.as_ref().and_then(|s| Some((*renamed.get(s.path.as_path())?, s.page)));
            if let Some((to, page)) = to {
                Arc::make_mut(i).source = Some(Source { path: to.to_path_buf(), page });
            }
            to.is_some()
        };
        let mut any = false;
        self.items.iter_mut().for_each(|i| any |= follow(i));
        let steps = self.undo.iter_mut().chain(&mut self.redo).chain(&mut self.before_drag);
        steps.flatten().for_each(|i| _ = follow(i));
        any
    }

    /// The smallest rectangle around the items `of`, or around all of them.
    pub fn bounds(&self, of: Option<&HashSet<u64>>) -> Option<Rect> {
        around(self.items.iter().filter(|i| of.is_none_or(|of| of.contains(&i.id))))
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
    /// They go to `at` when they were let go of there. Else to free space in `seen`, the
    /// part of the plane that shows, or beside the others when nobody looks. No other picture moves. This works with the padlock
    /// closed too, and a drag under way does not take them along.
    pub fn add(&mut self, pictures: Vec<New>, seen: Option<Rect>, at: Option<(f32, f32)>) -> Vec<u64> {
        let before = self.before_drag.clone().unwrap_or_else(|| self.items.clone());
        let alone = pictures.len() == 1;
        let area = match seen {
            // The first ones leave room for more in the window.
            Some(part) if self.items.iter().all(|i| i.source.is_none()) => part.2 * part.3 / FIT,
            _ => self.usual_area(),
        };
        let middle = |(x, y, w, h): Rect| (x + w / 2.0, y + h / 2.0);
        let near = at.unwrap_or_else(|| seen.or_else(|| self.bounds(None)).map_or((0.0, 0.0), middle));
        let mut block = seen.zip(at).and_then(|(part, at)| self.block(&pictures, area, part, at)).into_iter().flatten();
        let mut ids = Vec::with_capacity(pictures.len());
        // How far out the last one of a size went. All is taken up to there for the
        // next of that size.
        let mut out_to: HashMap<(u32, u32), i32> = HashMap::new();
        let mut room = true;
        for New { source, pixels, turn, stamp } in pictures {
            if let Some(id) = self.find(&source) {
                ids.push(id);
                continue;
            }
            let (mut w, mut h) = sides(area, shape_of(crate::turn::size(pixels, turn)));
            let ring = out_to.entry((w.to_bits(), h.to_bits())).or_default();
            // Smaller where that finds one alone a place among the others. Once there is
            // no more room in sight for many, the rest goes around.
            let by = if alone { &SMALLER[..] } else { &SMALLER[..1] };
            let part = seen.filter(|_| room && at.is_none());
            let there =
                part.and_then(|part| by.iter().find_map(|by| Some((*by, self.free_in(part, near, (w * by, h * by))?))));
            room = there.is_some();
            let (x, y) = match there {
                _ if let Some(r) = block.next() => {
                    (w, h) = (r.2, r.3);
                    (r.0, r.1)
                }
                _ if let Some(at) = at => {
                    let at = (at.0 - w / 2.0, at.1 - h / 2.0);
                    // The rest of several goes around the first.
                    if ids.is_empty() { at } else { self.free_space(near, (w, h), ring) }
                }
                Some((by, at)) => {
                    (w, h) = (w * by, h * by);
                    at
                }
                None if alone && seen.is_some() => self.on_the_pile((near.0 - w / 2.0, near.1 - h / 2.0)),
                None => self.free_space(near, (w, h), ring),
            };
            let id = self.put(Item { turn, ..Item::new(Some(source), stamp, (x, y, w, h)) });
            ids.push(id);
            if let Some(before) = &mut self.before_drag {
                before.extend(self.items.last().cloned());
            }
        }
        self.done_since(before);
        ids
    }

    /// Sticks a note that says `text` at `r`, in front of all others.
    pub fn add_note(&mut self, text: &str, r: Rect, color: u8) -> Option<u64> {
        if self.locked || self.before_drag.is_some() || text.trim().is_empty() {
            return None;
        }
        let before = self.items.clone();
        let (x, y, w, h) = r;
        let id = self.put(Item { note: text.trim_end().into(), color, ..Item::new(None, None, (x, y, w, h)) });
        self.stick();
        self.done_since(before);
        Some(id)
    }

    /// The sticky notes that are stuck on the pictures `ids` and go where those go.
    pub fn stuck_on(&self, ids: &HashSet<u64>) -> HashSet<u64> {
        self.stuck().filter(|(_, on)| ids.contains(on)).map(|(note, _)| note).collect()
    }

    /// Each sticky note that is stuck on a picture, with that picture.
    fn stuck(&self) -> impl Iterator<Item = (u64, u64)> {
        self.settled().iter().filter_map(|i| Some((i.id, i.on?)))
    }

    /// Sticks each note that is on no picture, or no more, on the one that its middle lies
    /// on. From then on it stays with that, also as the picture is sized or the text grows.
    fn stick(&mut self) {
        let there: HashSet<u64> = self.items.iter().filter(|i| i.source.is_some()).map(|i| i.id).collect();
        for z in 0..self.items.len() {
            let n = &self.items[z];
            if n.source.is_some() || n.on.is_some_and(|on| there.contains(&on)) {
                continue;
            }
            let under = self.items[..z].iter().rev().find(|i| i.source.is_some() && i.holds(n.middle()));
            let on = under.map(|i| i.id);
            if n.on != on {
                Arc::make_mut(&mut self.items[z]).on = on;
            }
        }
    }

    /// The sticky notes on each picture that has any.
    fn notes_of_each(&self) -> HashMap<u64, HashSet<u64>> {
        let mut each: HashMap<u64, HashSet<u64>> = HashMap::new();
        self.stuck().for_each(|(note, on)| _ = each.entry(on).or_default().insert(note));
        each
    }

    fn put(&mut self, item: Item) -> u64 {
        self.last_id += 1;
        self.items.push(Arc::new(Item { id: self.last_id, ..item }));
        self.last_id
    }

    /// The area in the middle of those of the pictures here, so that a new one is
    /// about as large as they are.
    fn usual_area(&self) -> f32 {
        let mut areas: Vec<f32> = self.items.iter().filter(|i| i.source.is_some()).map(|i| i.w * i.h).collect();
        areas.sort_by(f32::total_cmp);
        areas.get(areas.len() / 2).copied().unwrap_or(USUAL_AREA)
    }

    /// Where several of `pictures` let go of at `at` lie together, in rows that cover about
    /// `area` each. The first is the one held and lies at `at`, moved as far as it takes for
    /// all to be in `part`. None when they are not free to lie there, nor close to it.
    fn block(&self, pictures: &[New], area: f32, part: Rect, at: (f32, f32)) -> Option<Vec<Rect>> {
        // One that is there twice has one place.
        let mut once = HashSet::new();
        let new = pictures.iter().filter(|p| self.find(&p.source).is_none() && once.insert(&p.source));
        let shapes: Vec<f32> = new.map(|p| shape_of(crate::turn::size(p.pixels, p.turn))).collect();
        if shapes.len() < 2 {
            return None;
        }
        let height = (area * shapes.len() as f32 / shapes.iter().sum::<f32>()).sqrt().max(LEAST);
        let (most_w, most_h) = (part.2 - 2.0 * GAP, part.3 - 2.0 * GAP);
        let (mut all, (w, h)) = rows(&shapes, height, (most_w, most_h))?;
        let (across, down) = (most_w - w, most_h - h);
        let held = all[0];
        let (left, top) = (part.0 + GAP, part.1 + GAP);
        let x = (at.0 - held.0 - held.2 / 2.0).clamp(left, left + across);
        let y = (at.1 - held.1 - held.3 / 2.0).clamp(top, top + down);
        let to = if self.is_free((x, y, w, h)) { (x, y) } else { self.free_in(part, at, (w, h))? };
        for r in &mut all {
            (r.0, r.1) = (r.0 + to.0, r.1 + to.1);
        }
        Some(all)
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

    /// The place in `part` nearest to `near` where one of `(w, h)` lies over nothing.
    fn free_in(&self, part: Rect, near: (f32, f32), (w, h): (f32, f32)) -> Option<(f32, f32)> {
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
            let at = (part.0 + dx, part.1 + dy);
            let apart = (at.0 + w / 2.0 - near.0).hypot(at.1 + h / 2.0 - near.1);
            if best.is_none_or(|(b, _)| apart < b) && self.is_free((at.0, at.1, w, h)) {
                best = Some((apart, at));
            }
        }
        best.map(|(_, at)| at)
    }

    /// Whether nothing lies in `r` or close to it, nor a picture dragged now that goes
    /// back there when that is given up.
    fn is_free(&self, (x, y, w, h): Rect) -> bool {
        // What lies a gap away is not in it, however that was rounded.
        let gap = GAP - 0.1;
        let r = (x - gap, y - gap, w + 2.0 * gap, h + 2.0 * gap);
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
        (self.before_drag, self.taken) = (Some(self.items.clone()), None);
        true
    }

    /// The items as they are to be kept, which is without a drag that is not over.
    pub fn settled(&self) -> &[Arc<Item>] {
        self.before_drag.as_deref().unwrap_or(&self.items)
    }

    /// The texts of the notes, also of those that Redo brings, for the tests.
    #[cfg(test)]
    pub(crate) fn notes_known(&self) -> Vec<String> {
        let all = self.items.iter().chain(self.redo.iter().flatten());
        all.filter(|i| i.source.is_none()).map(|i| i.note.clone()).collect()
    }

    /// Whether a drag is under way.
    pub fn dragging(&self) -> bool {
        self.before_drag.is_some()
    }

    /// Moves `ids` to `(dx, dy)` from where they were as the drag began. They come in
    /// front of the others, so that none is lost behind one it is put on. The notes
    /// stuck on them come along.
    pub fn drag_to(&mut self, ids: &HashSet<u64>, (dx, dy): (f32, f32)) {
        if self.before_drag.is_none() {
            return;
        }
        let ids = self.with_notes(ids);
        let Some(before) = &self.before_drag else { return };
        self.items.sort_by_key(|i| ids.contains(&i.id));
        let was: HashMap<u64, &Arc<Item>> = before.iter().filter(|i| ids.contains(&i.id)).map(|i| (i.id, i)).collect();
        for i in &mut self.items {
            if let Some(was) = was.get(&i.id) {
                let i = Arc::make_mut(i);
                (i.x, i.y) = (was.x + dx, was.y + dy);
            }
        }
    }

    /// Sizes picture `id` so that `corner` comes to `to`, as near as its shape
    /// allows. The corner across stays where it was.
    pub fn size_to(&mut self, id: u64, corner: Corner, to: (f32, f32)) {
        let notes = self.with_notes(&HashSet::from([id]));
        let Some(before) = &self.before_drag else { return };
        let Some((i, was)) = self.items.iter_mut().zip(before).find(|(i, _)| i.id == id) else { return };
        let i = Arc::make_mut(i);
        let fixed =
            (if corner.right { was.x } else { was.x + was.w }, if corner.bottom { was.y } else { was.y + was.h });
        let (dx, dy) = (
            if corner.right { to.0 - fixed.0 } else { fixed.0 - to.0 },
            if corner.bottom { to.1 - fixed.1 } else { fixed.1 - to.1 },
        );
        if i.source.is_none() {
            // A note takes any shape.
            (i.w, i.h) = (dx.clamp(NOTE_LEAST.0, MOST), dy.clamp(NOTE_LEAST.1, MOST));
            i.x = if corner.right { fixed.0 } else { fixed.0 - i.w };
            i.y = if corner.bottom { fixed.1 } else { fixed.1 - i.h };
            return;
        }
        // How far along the diagonal the pointer is.
        let by = (dx * was.w + dy * was.h) / (was.w * was.w + was.h * was.h);
        let (least, most) = (LEAST / was.w.min(was.h), MOST / was.w.max(was.h));
        let by = by.clamp(least.min(1.0), most.max(1.0));
        (i.w, i.h) = (was.w * by, was.h * by);
        i.x = if corner.right { fixed.0 } else { fixed.0 - i.w };
        i.y = if corner.bottom { fixed.1 } else { fixed.1 - i.h };
        // The notes stay on the same part of it.
        let to = (i.x, i.y, i.w, i.h);
        for (n, had) in self.items.iter_mut().zip(before).filter(|(n, _)| n.id != id && notes.contains(&n.id)) {
            let n = Arc::make_mut(n);
            (n.x, n.y) = had.along(was, to);
        }
    }

    /// `ids` with the notes stuck on them, as they were when the drag began. They are
    /// looked for once.
    fn with_notes(&mut self, ids: &HashSet<u64>) -> HashSet<u64> {
        if let Some((_, all)) = self.taken.as_ref().filter(|(of, _)| of == ids) {
            return all.clone();
        }
        let all: HashSet<u64> = ids.union(&self.stuck_on(ids)).copied().collect();
        self.taken = Some((ids.clone(), all.clone()));
        all
    }

    /// Ends a drag. Returns whether it changed anything.
    pub fn drag_ended(&mut self) -> bool {
        let Some(before) = self.before_drag.take() else { return false };
        let (of, _) = self.taken.take().unwrap_or_default();
        // A note that was moved itself is where it was let go of, unless its picture went
        // along.
        let was: HashMap<u64, (f32, f32)> = before.iter().map(|i| (i.id, (i.x, i.y))).collect();
        for i in self.items.iter_mut().filter(|i| i.source.is_none() && of.contains(&i.id)) {
            if i.on.is_some_and(|on| !of.contains(&on)) && was.get(&i.id).is_some_and(|was| *was != (i.x, i.y)) {
                Arc::make_mut(i).on = None;
            }
        }
        self.stick();
        self.done_since(before)
    }

    /// Puts everything back as it was when the drag began.
    pub fn drag_dropped(&mut self) {
        self.taken = None;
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

    /// Has note `id` say `text`, for which it is at least `tall`. One without paper is no
    /// taller, so that nothing is hit where nothing is seen. One left empty goes.
    pub fn set_note(&mut self, id: u64, text: &str, tall: f32) -> bool {
        self.change(|items| {
            let Some(at) = items.iter().position(|i| i.id == id && i.source.is_none()) else { return };
            if text.trim().is_empty() {
                items.remove(at);
            } else if items[at].note != text.trim_end() {
                let i = Arc::make_mut(&mut items[at]);
                i.note = text.trim_end().into();
                i.h = if i.color == CLEAR { tall } else { i.h.max(tall) };
            }
        })
    }

    /// Gives the notes `ids` the color. Without paper one is as tall as its text, which
    /// `tall` tells.
    pub fn set_color(&mut self, ids: &HashSet<u64>, color: u8, tall: impl Fn(&Item) -> f32) -> bool {
        self.change(|items| {
            for i in items.iter_mut().filter(|i| i.source.is_none() && ids.contains(&i.id) && i.color != color) {
                let i = Arc::make_mut(i);
                i.color = color;
                if color == CLEAR {
                    i.h = tall(i);
                }
            }
        })
    }

    /// Turns the book that is picture `id` to `page`, unless that lies here already. Pages
    /// turned one after another are one step.
    pub fn turn_to(&mut self, id: u64, page: usize) -> bool {
        let Some(source) = self.item(id).and_then(|i| i.source.clone()).filter(|s| s.page.is_some()) else {
            return false;
        };
        let to = Source { page: Some(page), ..source };
        if self.find(&to).is_some() {
            return false;
        }
        let again = self.turned == Some(id);
        let changed = self.change(|items| {
            items.iter_mut().filter(|i| i.id == id).for_each(|i| Arc::make_mut(i).source = Some(to.clone()));
        });
        if changed && again {
            // What was there before the first of them is what Undo brings.
            self.undo.pop();
            let back = |was: &mut Vec<Arc<Item>>| was.iter().any(|i| i.id == id && i.source.as_ref() == Some(&to));
            if let Some(before) = self.undo.pop_if(back) {
                // Turned back to where it was, there is no step to undo.
                (self.items, self.turned) = (before, None);
                return true;
            }
        }
        self.turned = changed.then_some(id);
        changed
    }

    /// Gives picture `id` the shape of `(w, h)` pixels in the file, around its middle. It is no step of
    /// its own, as it is known only once the page was read. The steps made before that
    /// have the page in its old shape, and get the right one too.
    pub fn shape_as(&mut self, id: u64, pixels: (u32, u32)) -> bool {
        let Some((source, stamp)) = self.item(id).map(|i| (i.source.clone(), i.stamp)) else { return false };
        let of = |i: &Item| i.id == id && i.source == source && i.stamp == stamp;
        let shape_it = |i: &mut Arc<Item>| of(i) && Arc::make_mut(i).take_shape(pixels);
        let steps = self.undo.iter_mut().chain(&mut self.redo).chain(&mut self.before_drag);
        steps.flatten().for_each(|i| _ = shape_it(i));
        self.items.iter_mut().any(shape_it)
    }

    /// Turns the pictures `ids` by `by` (see `turn`), each around its middle. The notes
    /// stuck on one stay on the same part of it.
    pub fn turn(&mut self, ids: &HashSet<u64>, by: u8) -> bool {
        let mut notes = self.notes_of_each();
        let with: Vec<(u64, HashSet<u64>)> = ids
            .iter()
            .filter(|id| self.is_picture(**id))
            .map(|id| (*id, notes.remove(id).unwrap_or_default()))
            .collect();
        self.change(|items| {
            for (id, notes) in with {
                let Some(i) = items.iter_mut().find(|i| i.id == id) else { continue };
                let i = Arc::make_mut(i);
                let (mx, my) = i.middle();
                i.turn = crate::turn::then(i.turn, by);
                if by % 2 == 1 {
                    (i.w, i.h) = (i.h, i.w);
                    (i.x, i.y) = (mx - i.w / 2.0, my - i.h / 2.0);
                }
                for n in items.iter_mut().filter(|n| notes.contains(&n.id)) {
                    let n = Arc::make_mut(n);
                    let (nx, ny) = n.middle();
                    let (mut dx, mut dy) = (nx - mx, ny - my);
                    for _ in 0..by % 4 {
                        (dx, dy) = (-dy, dx);
                    }
                    if by & crate::turn::MIRROR != 0 {
                        dx = -dx;
                    }
                    (n.x, n.y) = (mx + dx - n.w / 2.0, my + dy - n.h / 2.0);
                }
            }
        })
    }

    /// Shows the pictures `ids` in black and white, or all of them in color again when
    /// they are gray already.
    pub fn toggle_gray(&mut self, ids: &HashSet<u64>) -> bool {
        let on = !self.is_gray(ids);
        self.change(|items| {
            let these = items.iter_mut().filter(|i| i.source.is_some() && ids.contains(&i.id) && i.gray != on);
            these.for_each(|i| Arc::make_mut(i).gray = on);
        })
    }

    /// Whether there are pictures among `ids`, and all are in black and white.
    pub fn is_gray(&self, ids: &HashSet<u64>) -> bool {
        let mut all = self.items.iter().filter(|i| i.source.is_some() && ids.contains(&i.id)).peekable();
        all.peek().is_some() && all.all(|i| i.gray)
    }

    fn is_picture(&self, id: u64) -> bool {
        self.item(id).is_some_and(|i| i.source.is_some())
    }

    /// Has picture `id` be `new` from now on. It keeps its middle and its area, and
    /// takes the shape of what it shows. False when that is on the board already.
    pub fn relink(&mut self, id: u64, new: New) -> bool {
        if self.find(&new.source).is_some_and(|k| k != id) {
            return false;
        }
        self.change(|items| {
            let Some(i) = items.iter_mut().find(|i| i.id == id && i.source.is_some()) else { return };
            let i = Arc::make_mut(i);
            i.take_shape(new.pixels);
            (i.source, i.stamp) = (Some(new.source), new.stamp);
        })
    }

    /// Lays the pictures `ids`, or all of them, in rows of one height with nothing
    /// over another, from where the first of them is. The notes stuck on them come
    /// along, and pictures left out are not covered.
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
        let mut order: Vec<usize> = (0..self.items.len()).filter(|&k| all.contains(&self.items[k].id)).collect();
        order.sort_by_key(|&k| self.items[k].id);
        let each: Vec<f32> = order.iter().map(|&k| self.items[k].w / self.items[k].h).collect();
        let Some((placed, (w, h))) = rows(&each, height, (f32::MAX, f32::MAX)) else { return false };
        let mut to: Vec<(usize, Rect)> =
            order.into_iter().zip(placed).map(|(k, r)| (k, (r.0 + left, r.1 + top, r.2, r.3))).collect();
        // A few of them go beside the others when they would lie over those.
        if ids.is_some() {
            // Their own notes go with them, and are not in the way.
            let with: HashSet<u64> = all.union(&self.stuck_on(&all)).copied().collect();
            let others = Board {
                items: self.items.iter().filter(|i| !with.contains(&i.id)).cloned().collect(),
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
        let mut notes = self.notes_of_each();
        let stuck: Vec<HashSet<u64>> =
            to.iter().map(|&(k, _)| notes.remove(&self.items[k].id).unwrap_or_default()).collect();
        self.change(|items| {
            for ((k, r), notes) in to.into_iter().zip(stuck) {
                // A note stays on the same part of it, also as that gets smaller.
                let was = Arc::clone(&items[k]);
                for n in items.iter_mut().filter(|i| notes.contains(&i.id)) {
                    let n = Arc::make_mut(n);
                    (n.x, n.y) = n.along(&was, r);
                }
                let i = Arc::make_mut(&mut items[k]);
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
        self.turned = None;
        self.redo.push(std::mem::replace(&mut self.items, before));
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.locked || self.before_drag.is_some() {
            return false;
        }
        let Some(after) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.items, after));
        true
    }

    /// Makes one step of `change`, unless the padlock is closed. Returns whether it
    /// changed anything.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Arc<Item>>)) -> bool {
        if self.locked || self.before_drag.is_some() {
            return false;
        }
        let before = self.items.clone();
        change(&mut self.items);
        self.stick();
        self.done_since(before)
    }

    /// Makes what changed since `before` one step to undo.
    fn done_since(&mut self, before: Vec<Arc<Item>>) -> bool {
        if before == self.items {
            return false;
        }
        self.redo.clear();
        self.turned = None;
        self.undo.push(before);
        // One more, as a page that is turned on takes its own away again.
        if self.undo.len() > STEPS + 1 {
            self.undo.remove(0);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(n: usize) -> Source {
        Source { path: format!("/p/{n}.jpg").into(), page: None }
    }

    fn new(source: Source, pixels: (u32, u32)) -> New {
        New { source, pixels, turn: 0, stamp: None }
    }

    fn with(n: usize) -> Board {
        let mut b = Board::default();
        let sizes = [(4000, 3000), (32, 32), (600, 1800), (8000, 1000), (1920, 1080)];
        b.add((0..n).map(|k| new(source(k), sizes[k % 5])).collect(), None, None);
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
        b.add((100..120).map(|k| new(source(k), (300, 200))).collect(), None, None);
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
        let id = b.add(vec![new(source(9), (100, 100))], None, None)[0];
        let i = b.item(id).unwrap();
        assert!((i.w * i.h / (areas[0] * 4.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn one_already_there_is_not_added_again() {
        let mut b = with(3);
        let before = b.items().to_vec();
        assert_eq!(b.add(vec![new(source(1), (10, 10))], None, None), vec![2]);
        assert_eq!(b.items(), before);
        // Two pages of a book are two pictures.
        let page = |page| Source { path: "/b.cbz".into(), page: Some(page) };
        assert_eq!(b.add(vec![new(page(12), (10, 20)), new(page(13), (10, 20))], None, None), vec![4, 5]);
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
        assert_eq!(b.item(1), Some(&*first));
        b.drag_began();
        b.drag_to(&one(3), (5.0, 0.0));
        b.drag_to(&one(3), (0.0, 0.0));
        assert!(!b.drag_ended());
        b.drag_began();
        b.drag_to(&one(1), (5.0, 0.0));
        b.drag_dropped();
        assert_eq!(b.item(1), Some(&*first));
    }

    /// With the padlock closed nothing moves, changes or goes away. New pictures
    /// come in.
    #[test]
    fn a_closed_padlock_keeps_everything() {
        let mut b = with(4);
        b.add_note("hands", (0.0, 0.0, 90.0, 60.0), 1);
        b.locked = true;
        let before = b.items().to_vec();
        let all: HashSet<u64> = (1..=5).collect();
        assert!(!b.drag_began());
        b.drag_to(&all, (9.0, 9.0));
        b.size_to(1, Corner { right: true, bottom: true }, (900.0, 900.0));
        assert!(!b.drag_ended());
        assert!(!b.restack(&one(1), true) && !b.take_off(&all) && !b.empty() && !b.tidy(None));
        assert!(!b.set_note(5, "feet", 50.0) && !b.set_color(&one(5), 2, |_| 1.0));
        assert!(b.add_note("A", (0.0, 0.0, 50.0, 20.0), 0).is_none());
        assert!(!b.undo() && !b.redo() && !b.can_undo());
        assert_eq!(b.items(), before);
        assert_eq!(b.add(vec![new(source(50), (10, 10))], None, None), vec![6]);
        assert_eq!(b.items()[..5], before[..]);
    }

    /// Tidy up lays all in rows of one height, apart and in the order they were
    /// added. Emptied by mistake, all of it comes back.
    #[test]
    fn tidy_and_empty_are_one_step_each() {
        let mut b = with(20);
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
        assert_eq!(b.within(all, true).len(), 20);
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
                    0 => b
                        .add(vec![new(source(step + 200), (next(900) as u32, next(900) as u32))], None, None)
                        .is_empty(),
                    1 => b.restack(&one(id), next(2) == 0),
                    2 => b.take_off(&one(id)),
                    3 if next(2) == 0 => b.set_note(id, ["", "a", "b"][next(3) as usize], 50.0),
                    3 => b.add_note("n", (next(900) as f32, next(900) as f32, 80.0, 60.0), 2).is_some(),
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

    /// A picture that comes during a drag is a step of its own, and neither ending the
    /// drag nor giving it up takes it away or covers it.
    #[test]
    fn a_picture_comes_during_a_drag() {
        let mut b = with(2);
        let before = b.items().to_vec();
        b.drag_began();
        b.drag_to(&one(1), (5000.0, 0.0));
        b.add(vec![new(source(11), (300, 200))], None, None);
        b.drag_dropped();
        assert!(apart(&b));
        assert_eq!((b.items().len(), &b.items()[..2]), (3, &before[..]));
        b.drag_began();
        b.drag_to(&one(1), (500.0, 0.0));
        b.add(vec![new(source(13), (300, 200))], None, None);
        assert!(!b.undo() && !b.take_off(&one(2)), "not in the middle of a drag");
        assert!(b.drag_ended() && b.undo());
        assert_eq!((b.item(1), b.items().len()), (Some(&*before[0]), 4));
        assert!(b.undo() && b.items().len() == 3 && b.undo());
        assert_eq!(b.items(), before);
        assert!(b.redo() && b.items().len() == 3);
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
        b.add((0..300).map(|k| new(source(k), (400, 300))).collect(), None, None);
        assert!(apart(&b) && b.items().len() == 300);
        assert!(began.elapsed() < std::time::Duration::from_secs(2), "{:?}", began.elapsed());
    }

    /// A picture added goes where it is seen, and the view and the others stay. Without
    /// room it lies on the others, a little apart from the last.
    #[test]
    fn a_new_picture_is_seen_without_moving_the_view() {
        let mut b = with(1);
        let part = (-500.0, -400.0, 1000.0, 800.0);
        let seen =
            |i: &Item| i.x >= part.0 && i.y >= part.1 && i.x + i.w <= part.0 + part.2 && i.y + i.h <= part.1 + part.3;
        for k in 10..30 {
            b.add(vec![new(source(k), (400, 300))], Some(part), None);
            assert!(seen(b.items().last().unwrap()), "{k}");
        }
        let places: Vec<_> = b.items().iter().map(|i| (i.x as i32, i.y as i32)).collect();
        assert!(places.iter().enumerate().all(|(k, p)| !places[k + 1..].contains(p)), "{places:?}");
        // Many at once lie apart, past the edge too.
        let mut b = with(1);
        b.add((0..30).map(|k| new(source(k + 50), (400, 300))).collect(), Some(part), None);
        assert!(apart(&b));
    }

    /// One let go of somewhere goes there, over another too.
    #[test]
    fn a_picture_goes_where_it_is_let_go_of() {
        let mut b = with(2);
        let part = (-500.0, -400.0, 1000.0, 800.0);
        let id = b.add(vec![new(source(99), (400, 300))], Some(part), Some((7.0, 9.0)))[0];
        let i = b.item(id).unwrap();
        assert!((i.x + i.w / 2.0 - 7.0).abs() < 0.1 && (i.y + i.h / 2.0 - 9.0).abs() < 0.1);
        assert_eq!(b.items().last().unwrap().id, id);
    }

    /// The rest of several let go of near an edge is in sight, and past what there is room
    /// for it lies apart all the same.
    #[test]
    fn several_let_go_of_stay_in_sight() {
        let part = (0.0, 0.0, 540.0, 620.0);
        let seen = |i: &Arc<Item>| i.x >= 0.0 && i.y >= 0.0 && i.x + i.w <= part.2 && i.y + i.h <= part.3;
        let mut b = Board::default();
        b.add((0..4).map(|k| new(source(k), (300, 200))).collect(), Some(part), Some((270.0, 150.0)));
        assert!(b.items().iter().all(seen) && apart(&b), "{:?}", b.items());
        // The one held is where it was let go of, as far as the others leave it there.
        let mut wide = Board::default();
        let large = (0.0, 0.0, 1600.0, 1200.0);
        wide.add((0..3).map(|k| new(source(k), (300, 200))).collect(), Some(large), Some((600.0, 500.0)));
        let i = &wide.items()[0];
        assert!((i.x + i.w / 2.0 - 600.0).abs() < 0.1 && (i.y + i.h / 2.0 - 500.0).abs() < 0.1, "{i:?}");
        b.add((4..40).map(|k| new(source(k), (300, 200))).collect(), Some(part), Some((270.0, 450.0)));
        assert_eq!(b.items().len(), 40);
        // Without room in sight the one held goes where it is let go of, over others too.
        let others: Vec<Arc<Item>> = b.items().iter().filter(|i| i.id != 5).cloned().collect();
        assert!(apart(&Board { items: others, ..Board::default() }));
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

    /// A note stuck on a picture goes where that goes, and one beside it stays. It takes
    /// any shape, and goes when it is left empty.
    #[test]
    fn a_note_goes_with_its_picture() {
        let mut b = with(3);
        let (first, third) = (b.items()[0].clone(), b.items()[2].clone());
        let on = |i: &Item| (i.x + 10.0, i.y + 10.0, 80.0, 40.0);
        let (a, c) = (b.add_note(" eyes\nblue \n", on(&first), 4).unwrap(), b.add_note("x", on(&third), 0).unwrap());
        assert_eq!((b.item(a).unwrap().note.as_str(), b.item(a).unwrap().color), (" eyes\nblue", 4));
        assert_eq!(b.stuck_on(&one(1)), one(a));
        let was = b.item(c).unwrap().clone();
        b.drag_began();
        b.drag_to(&one(1), (40.0, 900.0));
        assert!(b.drag_ended());
        assert_eq!((b.item(a).unwrap().x, b.item(a).unwrap().y), (first.x + 50.0, first.y + 910.0));
        assert_eq!(b.item(c), Some(&was));
        assert_eq!(b.at((first.x + 60.0, first.y + 920.0), true), Some(a), "still over its picture");
        // Moved off, it is on its own.
        b.drag_began();
        b.drag_to(&one(a), (0.0, 5000.0));
        b.drag_ended();
        assert!(b.stuck_on(&one(1)).is_empty());
        b.drag_began();
        b.size_to(a, Corner { right: true, bottom: true }, (b.item(a).unwrap().x + 300.0, b.item(a).unwrap().y + 1.0));
        b.drag_ended();
        assert_eq!((b.item(a).unwrap().w, b.item(a).unwrap().h), (300.0, NOTE_LEAST.1));
        assert!(b.set_note(a, "longer", 77.0) && b.item(a).unwrap().h == 77.0);
        assert!(b.set_color(&one(a), 2, |_| 1.0) && !b.set_color(&one(1), 2, |_| 1.0));
        let h = b.item(a).unwrap().h;
        assert!(b.set_color(&one(a), CLEAR, |i| i.note.len() as f32 + 40.0) && b.item(a).unwrap().h == 46.0);
        assert!(b.undo() && b.item(a).unwrap().h == h);
        assert!(b.set_note(a, " \n", 0.0) && b.item(a).is_none() && b.undo());
        assert_eq!(b.item(a).unwrap().note, "longer");
    }

    /// Pages of a book are turned where it lies, as one step. None is there twice.
    #[test]
    fn a_book_is_turned_where_it_lies() {
        let page = |page| Source { path: "/b.cbz".into(), page: Some(page) };
        let mut b = Board::default();
        b.add(vec![new(page(0), (10, 20)), new(page(3), (10, 20)), new(source(1), (10, 20))], None, None);
        let was = b.items().to_vec();
        assert!(b.turn_to(1, 1) && b.turn_to(1, 2) && !b.turn_to(1, 3) && b.turn_to(1, 4));
        assert_eq!(b.item(1).unwrap().source, Some(page(4)));
        assert!(b.shape_as(1, (200, 100)) && b.item(1).unwrap().w > b.item(1).unwrap().h);
        assert!(b.undo());
        assert_eq!(b.items(), was);
        assert!(!b.turn_to(3, 1), "no book");
    }

    /// A page that was read only after the next step has its right shape there too, when
    /// that step is undone.
    #[test]
    fn undo_brings_no_page_in_the_shape_of_another() {
        let page = |page| Source { path: "/b.cbz".into(), page: Some(page) };
        let mut b = Board::default();
        b.add(vec![new(page(0), (10, 20)), new(source(1), (10, 20))], None, None);
        assert!(b.turn_to(1, 1));
        b.drag_began();
        b.drag_to(&one(2), (30.0, 0.0));
        assert!(b.drag_ended() && b.shape_as(1, (20, 10)));
        assert!(b.undo());
        let shape = |b: &Board| b.item(1).unwrap().w / b.item(1).unwrap().h;
        assert!((shape(&b) - 2.0).abs() < 0.01);
        assert!(b.undo());
        assert!((shape(&b) - 0.5).abs() < 0.01, "the page before is as it was");
    }

    /// Pictures with notes on them stay once they are tidied up.
    #[test]
    fn tidying_twice_is_tidying_once() {
        let mut b = with(3);
        let i = b.item(1).unwrap().clone();
        b.add_note("a", (i.x + i.w * 0.3, i.y + i.h * 0.3, i.w * 0.4, i.h * 0.4), 0).unwrap();
        let two: HashSet<u64> = [1, 2].into();
        b.tidy(Some(&two));
        let was = b.items().to_vec();
        assert!(!b.tidy(Some(&two)), "{was:?} {:?}", b.items());
        // One that gets much smaller keeps its note, which is at its corner.
        let mut b = with(2);
        Arc::make_mut(&mut b.items[0]).w = 1000.0;
        Arc::make_mut(&mut b.items[0]).h = 1000.0;
        Arc::make_mut(&mut b.items[1]).x = 1100.0;
        let i = b.item(1).unwrap().clone();
        b.add_note("a", (i.x + 790.0, i.y + 840.0, 170.0, 110.0), 0).unwrap();
        assert!(b.tidy(Some(&two)) && b.stuck_on(&one(1)) == one(3));
        assert!(!b.tidy(Some(&two)));
    }

    /// Notes that are not seen are not picked, and a picture says what lies over it. A
    /// renamed file is followed on the steps to undo as well.
    #[test]
    fn what_is_hidden_is_left_alone() {
        let mut b = with(1);
        let i = b.item(1).unwrap().clone();
        let (r, small) = ((i.x, i.y, i.w, i.h), (i.x + 5.0, i.y + 5.0, 60.0, 40.0));
        let note = b.add_note("a", small, 0).unwrap();
        assert_eq!((b.within(r, false).len(), b.within(r, true).len()), (1, 2));
        assert!(b.covered(1, small, true) && !b.covered(1, small, false) && !b.covered(note, small, true));
        let (from, to) = (i.source.unwrap().path, PathBuf::from("/Other.PNG"));
        let renamed = HashMap::from([(from.as_path(), to.as_path())]);
        assert!(b.renamed(&renamed) && !b.renamed(&renamed) && b.undo());
        assert_eq!(b.item(1).unwrap().source.as_ref().unwrap().path, to);
    }

    /// Turned, a picture keeps its middle and its note the part it is on. Four turns and
    /// two mirrors are none, and each is one step.
    #[test]
    fn pictures_are_turned_where_they_lie() {
        let mut b = with(1);
        let i = b.item(1).unwrap().clone();
        // At the upper left.
        b.add_note("a", (i.x + 4.0, i.y + 4.0, 40.0, 20.0), 0).unwrap();
        let was = b.items().to_vec();
        assert!(b.turn(&one(1), 1));
        let now = b.item(1).unwrap().clone();
        assert!((now.w, now.h, now.turn) == (i.h, i.w, 1) && now.middle() == i.middle());
        let note = b.item(2).unwrap().middle();
        assert!(note.0 > now.middle().0 && note.1 < now.middle().1, "it is at the upper right");
        assert_eq!(b.stuck_on(&one(1)), one(2));
        assert!(b.turn(&one(1), crate::turn::MIRROR) && b.item(2).unwrap().middle().0 < now.middle().0);
        assert!(b.undo() && b.undo());
        assert_eq!(b.items(), was);
        for by in [1, 1, crate::turn::MIRROR, 1, crate::turn::MIRROR, 3] {
            assert!(b.turn(&one(1), by));
        }
        assert_eq!(b.item(1).unwrap().turn, 0);
        assert!(!b.turn(&one(2), 1), "a note is not turned");
        assert!(b.toggle_gray(&[1, 2].into()) && b.is_gray(&one(1)) && !b.item(2).unwrap().gray);
        assert!(b.toggle_gray(&one(1)) && !b.is_gray(&one(1)) && !b.is_gray(&one(2)));
    }

    /// A page read again is no other shape for the steps in which it was turned otherwise.
    #[test]
    fn each_step_has_the_shape_of_its_turn() {
        let mut b = Board::default();
        b.add(vec![new(Source { path: "/p/a.cbz".into(), page: Some(0) }, (600, 900))], None, None);
        let was = b.items().to_vec();
        assert!(b.turn(&one(1), 1));
        assert!(!b.shape_as(1, (600, 900)), "it has it");
        assert!(b.undo());
        assert_eq!(b.items(), was);
        assert!(b.redo() && b.shape_as(1, (600, 600)) && b.undo());
        let i = b.item(1).unwrap();
        assert!((i.w - i.h).abs() < 0.01);
    }

    /// A note right on the edge of a picture stays on it through a mirror and back, and many
    /// notes on many pictures are no wait.
    #[test]
    fn notes_go_with_a_picture_from_its_edge() {
        let mut b = with(1);
        let i = b.item(1).unwrap().clone();
        b.add_note("a", (i.x - 20.0, i.y + 4.0, 40.0, 20.0), 0).unwrap();
        let was = b.items().to_vec();
        for _ in 0..2 {
            assert!(b.turn(&one(1), crate::turn::MIRROR));
            assert_eq!(b.stuck_on(&one(1)), one(2));
        }
        for (a, b) in b.items().iter().zip(&was) {
            assert!((a.x - b.x).abs() < 0.1 && (a.y - b.y).abs() < 0.1 && a.turn == b.turn);
        }
        let mut b = with(1000);
        for i in b.items().to_vec() {
            b.add_note("a", (i.x + 4.0, i.y + 4.0, 20.0, 10.0), 0).unwrap();
        }
        let all: HashSet<u64> = b.items().iter().map(|i| i.id).collect();
        let began = std::time::Instant::now();
        assert!(b.turn(&all, 1));
        assert!(began.elapsed() < std::time::Duration::from_secs(1), "{:?}", began.elapsed());
    }

    /// A note stays with the picture it was stuck on, as that is sized or the text grows.
    #[test]
    fn a_note_keeps_to_its_picture() {
        let mut b = with(2);
        let i = b.item(1).unwrap().clone();
        let note = b.add_note("mine", (i.x + i.w * 0.6, i.y + i.h * 0.6, 60.0, 40.0), 0).unwrap();
        let on = |b: &Board| {
            let (i, n) = (b.item(1).unwrap(), b.item(note).unwrap());
            ((n.middle().0 - i.x) / i.w, (n.middle().1 - i.y) / i.h)
        };
        let was = on(&b);
        b.drag_began();
        b.size_to(1, Corner { right: true, bottom: true }, (i.x + i.w / 3.0, i.y + i.h / 3.0));
        b.drag_ended();
        let now = on(&b);
        assert!((was.0 - now.0).abs() < 0.01 && (was.1 - now.1).abs() < 0.01, "{was:?} {now:?}");
        // Longer than the picture.
        b.set_note(note, "one\ntwo\nthree", 900.0);
        let (x, y) = (b.item(note).unwrap().x, b.item(note).unwrap().y);
        b.drag_began();
        b.drag_to(&one(1), (100.0, 50.0));
        b.drag_ended();
        assert_eq!((b.item(note).unwrap().x, b.item(note).unwrap().y), (x + 100.0, y + 50.0));
        let mut again = Board::with(b.items().to_vec(), b.view, false);
        again.turn(&one(1), 1);
        assert_ne!((again.item(note).unwrap().x, again.item(note).unwrap().y), (x + 100.0, y + 50.0));
        // Taken off and put down elsewhere it stays there.
        b.drag_began();
        b.drag_to(&one(note), (5000.0, 5000.0));
        b.drag_ended();
        let there = b.item(note).unwrap().x;
        b.drag_began();
        b.drag_to(&one(1), (10.0, 0.0));
        b.drag_ended();
        assert_eq!(b.item(note).unwrap().x, there);
        // Without its picture it is no other's, whatever number that gets.
        let mut b = with(1);
        let i = b.item(1).unwrap().clone();
        let note = b.add_note("mine", (i.x, i.y, 60.0, 40.0), 0).unwrap();
        b.take_off(&one(1));
        assert_eq!(b.stuck().count(), 0);
        b.undo();
        assert_eq!(b.stuck().collect::<Vec<_>>(), [(note, 1)]);
    }

    /// Pages turned one after another take no older step away.
    #[test]
    fn turning_pages_forgets_no_step() {
        let mut b = Board::default();
        b.add(
            vec![New { source: Source { page: Some(0), ..source(0) }, pixels: (3, 4), turn: 0, stamp: None }],
            None,
            None,
        );
        while b.undo.len() < STEPS - 1 {
            b.restack(&one(1), true);
            b.turn(&one(1), 1);
        }
        for page in 1..6 {
            b.turn_to(1, page);
        }
        assert_eq!(b.undo.len(), STEPS);
        b.turn_to(1, 0);
        assert_eq!(b.undo.len(), STEPS - 1);
    }

    /// How long a step takes on a large board: `ROSIER_BOARD_TIMES=1 cargo test --release
    /// time_of_a_step -- --nocapture`.
    #[test]
    fn time_of_a_step() {
        if std::env::var_os("ROSIER_BOARD_TIMES").is_none() {
            return;
        }
        let mut b = with(2000);
        b.tidy(None);
        let all: HashSet<u64> = b.items.iter().map(|i| i.id).collect();
        for i in b.items.clone().iter().take(300) {
            b.add_note("a note of a few words", (i.x + 5.0, i.y + 5.0, 60.0, 40.0), 1);
        }
        let timed = |what: &str, n: u32, f: &mut dyn FnMut()| {
            let began = std::time::Instant::now();
            (0..n).for_each(|_| f());
            println!("{what}: {:.3} ms", began.elapsed().as_secs_f64() * 1000.0 / f64::from(n));
        };
        b.drag_began();
        let mut k = 0.0;
        timed("one dragged", 50, &mut || {
            k += 1.0;
            b.drag_to(&one(7), (k, k));
        });
        timed("all dragged", 20, &mut || {
            k += 1.0;
            b.drag_to(&all, (k, k));
        });
        b.drag_ended();
        let around = b.bounds(None).unwrap();
        timed("a band over all", 50, &mut || assert!(b.within(around, true).len() > 2000));
        timed("one turned", 50, &mut || assert!(b.turn(&one(7), 1)));
        timed("all turned", 5, &mut || assert!(b.turn(&all, 1)));
        timed("kept", 50, &mut || _ = b.settled().to_vec());
    }

    /// The size in pixels of what each source shows, which are not all of one shape.
    fn pixels_of(s: &Source) -> (u32, u32) {
        let k = s.path.to_string_lossy().bytes().map(usize::from).sum::<usize>() + s.page.unwrap_or(0) * 3;
        [(400, 300), (300, 400), (1600, 200), (90, 1100), (500, 500)][k % 5]
    }

    /// `(x, y, w, h)` of all that lies on `b`, by its number.
    fn places(items: &[Arc<Item>]) -> HashMap<u64, Rect> {
        items.iter().map(|i| (i.id, (i.x, i.y, i.w, i.h))).collect()
    }

    fn same_places(a: &[Arc<Item>], b: &[Arc<Item>], slack: f32) -> bool {
        let (a, b) = (places(a), places(b));
        let near = |p: &Rect, q: &Rect| {
            [(p.0, q.0), (p.1, q.1), (p.2, q.2), (p.3, q.3)].iter().all(|(p, q)| (p - q).abs() <= slack)
        };
        a.len() == b.len() && a.iter().all(|(id, r)| b.get(id).is_some_and(|q| near(r, q)))
    }

    /// The laws of a board, held to over random runs of all that can be done to it.
    ///
    /// Undo is the inverse of every step and Redo that of Undo. Each step undone changes
    /// something. With the padlock closed only new pictures come. What is kept knows
    /// nothing of a drag. A picture always has the shape of what it shows, and is there once.
    #[test]
    fn the_laws_of_a_board_hold() {
        let seeds = std::env::var("ROSIER_BOARD_LAWS").ok().and_then(|s| s.parse().ok()).unwrap_or(150u64);
        for seed in 0..seeds {
            let mut rng = crate::queue::Rng::of(seed + 1);
            let mut next = |m: usize| rng.below(m);
            let mut b = Board::default();
            let mut done: Vec<String> = Vec::new();
            for _ in 0..120 {
                let before = b.items.clone();
                let steps = b.undo.len();
                let some: HashSet<u64> = b.items.iter().map(|i| i.id).filter(|_| next(3) == 0).collect();
                let one = if b.items.is_empty() { 0 } else { b.items[next(b.items.len())].id };
                let (x, y) = (next(1600) as f32 - 800.0, next(1200) as f32 - 600.0);
                let locked = b.locked;
                let what = next(17);
                let mut comes = false;
                match what {
                    0 | 1 => {
                        let many = 1 + next(4);
                        let new = (0..many).map(|_| {
                            let k = next(14);
                            let page = (k % 3 == 0).then(|| next(4));
                            let source = Source { path: format!("/p/{k}").into(), page };
                            New { pixels: pixels_of(&source), source, turn: next(8) as u8, stamp: None }
                        });
                        let new: Vec<New> = new.collect();
                        let at = (next(2) == 0).then_some((x, y));
                        let seen = (next(4) > 0).then(|| b.view.seen((900.0, 600.0)));
                        let of: Vec<Source> = new.iter().map(|n| n.source.clone()).collect();
                        let ids = b.add(new, seen, at);
                        assert!(ids.iter().zip(&of).all(|(id, s)| b.item(*id).unwrap().source.as_ref() == Some(s)));
                        // Those there stay where they are.
                        assert_eq!(b.items[..before.len()], before[..], "{seed} {done:?}");
                        comes = true;
                    }
                    2 => _ = b.add_note("a note", (x, y, 170.0, 110.0), next(6) as u8),
                    3 | 4 => {
                        if b.drag_began() {
                            for _ in 0..1 + next(3) {
                                b.drag_to(&some, (next(600) as f32 - 300.0, next(600) as f32 - 300.0));
                            }
                            assert_eq!(b.settled(), before, "{seed} {done:?}");
                            if next(4) == 0 {
                                b.drag_dropped();
                                assert_eq!(b.items, before);
                            } else {
                                b.drag_ended();
                            }
                        }
                    }
                    5 => {
                        if b.drag_began() {
                            let corner = Corner { right: next(2) == 0, bottom: next(2) == 0 };
                            b.size_to(one, corner, (x, y));
                            b.drag_ended();
                        }
                    }
                    6 => _ = b.restack(&some, next(2) == 0),
                    7 if next(3) == 0 => _ = b.take_off(&some),
                    8 => _ = b.set_note(one, ["", "more", "longer than before"][next(3)], 60.0),
                    9 => _ = b.set_color(&some, next(6) as u8, |_| 50.0),
                    10 => {
                        if b.turn_to(one, next(4)) {
                            let pixels = pixels_of(b.item(one).unwrap().source.as_ref().unwrap());
                            b.shape_as(one, pixels);
                        }
                    }
                    11 | 12 => {
                        let by = [1, 2, 3, 4, 5, 6, 7][next(7)];
                        let on: Vec<_> = b.stuck().collect();
                        if b.turn(&some, by) {
                            // The way back is as good as Undo,
                            // unless a note came to lie on another picture.
                            if b.stuck().collect::<Vec<_>>() == on {
                                let mut back = b.clone();
                                back.turn(&some, crate::turn::between(by, 0));
                                assert!(same_places(&back.items, &before, 0.05), "{seed} turn {by} {done:?}");
                            }
                        }
                    }
                    13 => {
                        let grays = b.is_gray(&some);
                        if b.toggle_gray(&some) {
                            assert_eq!(b.is_gray(&some), !grays);
                        }
                    }
                    14 => {
                        let ids = (next(2) == 0).then_some(&some);
                        if b.tidy(ids) {
                            let mut again = b.clone();
                            let twice = again.tidy(ids);
                            let (one, two) = (places(&b.items), places(&again.items));
                            assert!(!twice, "{seed} tidy twice {ids:?}\n{one:?}\n{two:?}");
                        }
                    }
                    15 => {
                        if b.undo() {
                            assert_ne!(b.items, before, "{seed} a step of nothing {done:?}");
                            let after = b.items.clone();
                            assert!(b.redo());
                            assert_eq!(b.items, before);
                            assert!(b.undo());
                            assert_eq!(b.items, after);
                        }
                    }
                    16 if next(3) == 0 || locked => b.locked = !b.locked,
                    _ => {}
                }
                done.push(format!("{what} {some:?} {one}"));
                if locked && !comes {
                    assert_eq!(b.items, before, "{seed} the padlock is closed {done:?}");
                }
                if b.undo.len() > steps {
                    let mut back = b.clone();
                    back.locked = false;
                    assert!(back.undo());
                    assert!(back.redo());
                    assert_eq!(back.items, b.items);
                }
                assert!(!b.dragging());
                let ids: HashSet<u64> = b.items.iter().map(|i| i.id).collect();
                assert_eq!(ids.len(), b.items.len(), "{seed} {done:?}");
                let sources: HashSet<&Source> = b.items.iter().filter_map(|i| i.source.as_ref()).collect();
                assert_eq!(sources.len(), b.items.iter().filter(|i| i.source.is_some()).count(), "{seed} {done:?}");
                for i in &b.items {
                    assert!([i.x, i.y, i.w, i.h].iter().all(|n| n.is_finite()), "{seed} {i:?} {done:?}");
                    let Some(s) = &i.source else { continue };
                    let shape = shape_of(crate::turn::size(pixels_of(s), i.turn));
                    assert!((i.w / i.h / shape - 1.0).abs() < 0.03, "{seed} {i:?} is not of shape {shape} {done:?}");
                    assert!(i.w.max(i.h) >= 4.0 && i.w.max(i.h) <= MOST * 1.01, "{seed} {i:?} {done:?}");
                }
            }
        }
    }
}

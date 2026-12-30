//! A board, which is a plane where pictures lie wherever the user put them, each at
//! its own size, over one another or apart (#456).
//!
//! This is what is on it and what can be done with it. The window that shows it is
//! `boards::ui`. Places and sizes are in the board's own units, which are pixels at
//! 100%.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod arrange;
mod view;

use arrange::{FIT, SMALLER, shape_of, sides};

pub use view::{Corner, Rect, View};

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
        self.page.is_none() && rosier_media::media::kind_of(&self.path) == Some(rosier_media::media::Kind::Video)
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
        let shape = shape_of(rosier_media::turn::size(pixels, self.turn));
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

/// Gives the picture at `at` of `items` the shape of a file of `pixels`. The notes stuck on it
/// stay on the same part of it. Returns whether it had another shape.
fn take_shape_in(items: &mut [Arc<Item>], at: usize, pixels: (u32, u32)) -> bool {
    let was = items[at].clone();
    if !Arc::make_mut(&mut items[at]).take_shape(pixels) {
        return false;
    }
    let now = (items[at].x, items[at].y, items[at].w, items[at].h);
    for n in items.iter_mut().filter(|n| n.on == Some(was.id)) {
        let n = Arc::make_mut(n);
        (n.x, n.y) = n.along(&was, now);
    }
    true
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
            let (mut w, mut h) = sides(area, shape_of(rosier_media::turn::size(pixels, turn)));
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
    #[cfg(test)]
    pub fn add_note(&mut self, text: &str, r: Rect, color: u8) -> Option<u64> {
        self.add_grown_note(text, r, r.3, color, None)
    }

    /// Sticks a note that says `text` in front of all others. It was begun at `r` and grew to be
    /// `tall`. It is stuck on the picture `on`, or else on the one it was begun over.
    pub fn add_grown_note(&mut self, text: &str, r: Rect, tall: f32, color: u8, on: Option<u64>) -> Option<u64> {
        if self.locked || self.before_drag.is_some() || text.trim().is_empty() {
            return None;
        }
        let before = self.items.clone();
        let (x, y, w, h) = r;
        let id = self.put(Item { note: text.trim_end().into(), color, on, ..Item::new(None, None, (x, y, w, h)) });
        self.stick();
        if let Some(note) = self.items.last_mut().filter(|n| n.h != tall) {
            Arc::make_mut(note).h = tall;
        }
        self.done_since(before);
        Some(id)
    }

    /// The sticky notes that are stuck on the pictures `ids` and go where those go.
    fn stuck_on(&self, ids: &HashSet<u64>) -> HashSet<u64> {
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
    /// have the page in its old shape, and get the right one too. The notes stuck on it stay on
    /// the same part of it.
    pub fn shape_as(&mut self, id: u64, pixels: (u32, u32)) -> bool {
        let Some((source, stamp)) = self.item(id).map(|i| (i.source.clone(), i.stamp)) else { return false };
        let of = |i: &Item| i.id == id && i.source == source && i.stamp == stamp;
        let shape_in = |items: &mut Vec<Arc<Item>>| {
            items.iter().position(|i| of(i)).is_some_and(|at| take_shape_in(items, at, pixels))
        };
        let steps = self.undo.iter_mut().chain(&mut self.redo).chain(&mut self.before_drag);
        steps.for_each(|items| _ = shape_in(items));
        shape_in(&mut self.items)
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
                i.turn = rosier_media::turn::then(i.turn, by);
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
                    if by & rosier_media::turn::MIRROR != 0 {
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
            let Some(at) = items.iter().position(|i| i.id == id && i.source.is_some()) else { return };
            take_shape_in(items, at, new.pixels);
            let i = Arc::make_mut(&mut items[at]);
            (i.source, i.stamp) = (Some(new.source), new.stamp);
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
mod tests;

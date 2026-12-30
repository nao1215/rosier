//! Finding a place for what is put on a board, and laying it out in rows.

use super::view::Rect;
use super::{Board, GAP, Item, LEAST, New, USUAL_AREA};
use std::collections::HashSet;
use std::sync::Arc;

/// Rows of pictures of `shapes`, each `height` tall, from (0, 0), and how large all of it
/// is. Of the ways to break them it is the one nearest to 4 : 3 that is no larger than
/// `most`, if there is one.
pub(super) fn rows(shapes: &[f32], height: f32, most: (f32, f32)) -> Option<(Vec<Rect>, (f32, f32))> {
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
pub(super) fn shape_of((w, h): (u32, u32)) -> f32 {
    (w.max(1) as f32 / h.max(1) as f32).clamp(0.02, 50.0)
}

/// The width and height that cover `area` in `shape`.
pub(super) fn sides(area: f32, shape: f32) -> (f32, f32) {
    ((area * shape).sqrt(), (area / shape).sqrt())
}

/// How many pictures of the first one's size a window has room for, about.
pub(super) const FIT: f32 = 12.0;

/// How small a new picture is made to find a place in sight.
pub(super) const SMALLER: [f32; 4] = [1.0, 0.8, 0.65, 0.5];

/// How far apart pictures lie that are put on one another.
const PILE: f32 = 28.0;

impl Board {
    /// The area in the middle of those of the pictures here, so that a new one is
    /// about as large as they are.
    pub(super) fn usual_area(&self) -> f32 {
        let mut areas: Vec<f32> = self.items.iter().filter(|i| i.source.is_some()).map(|i| i.w * i.h).collect();
        areas.sort_by(f32::total_cmp);
        areas.get(areas.len() / 2).copied().unwrap_or(USUAL_AREA)
    }

    /// Where several of `pictures` let go of at `at` lie together, in rows that cover about
    /// `area` each. The first is the one held and lies at `at`, moved as far as it takes for
    /// all to be in `part`. None when they are not free to lie there, nor close to it.
    pub(super) fn block(&self, pictures: &[New], area: f32, part: Rect, at: (f32, f32)) -> Option<Vec<Rect>> {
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
    pub(super) fn on_the_pile(&self, at: (f32, f32)) -> (f32, f32) {
        let taken = |(x, y): (f32, f32)| {
            self.items.iter().any(|i| (i.x - x).abs() < PILE / 2.0 && (i.y - y).abs() < PILE / 2.0)
        };
        // Down to the right, then from beside the first again.
        let spot = |k: usize| (at.0 + PILE * (k % 6) as f32, at.1 + PILE * ((k / 6 + k % 6) % 6) as f32);
        (0..36).map(spot).find(|at| !taken(*at)).unwrap_or(at)
    }

    /// The place in `part` nearest to `near` where one of `(w, h)` lies over nothing.
    pub(super) fn free_in(&self, part: Rect, near: (f32, f32), (w, h): (f32, f32)) -> Option<(f32, f32)> {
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
    pub(super) fn free_space(&self, near: (f32, f32), (w, h): (f32, f32), first: &mut i32) -> (f32, f32) {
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
}

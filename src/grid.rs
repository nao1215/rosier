//! Turns the list of shown files into what the grid draws.
//!
//! That is one continuous wall of rows with no headers, either `cols` square
//! tiles a row or pictures kept in shape and packed to fill each row
//! (justified).

use std::path::{Path, PathBuf};

use crate::db::Source;

const NOT_SHOWN: usize = usize::MAX;

/// Which tile is where in the grid.
#[derive(Default)]
pub struct Layout {
    /// Entry indices on each row, left to right.
    pub rows: Vec<Vec<usize>>,
    /// For every entry index, the row of its tile, or `NOT_SHOWN`.
    row_by_entry: Vec<usize>,
    /// Entry indices in the order the grid shows them.
    pub order: Vec<usize>,
    /// Position of each entry in `order` (`usize::MAX` when not shown).
    order_pos: Vec<usize>,
    /// For every entry index, where its slot (tile plus the gap after it)
    /// starts in its row and how wide it is, in px.
    spans: Vec<(f32, f32)>,
    /// The distance between columns in square rows, 0 for justified rows.
    pitch: f32,
}

/// The narrowest a picture's tile gets in the justified grid, as width over
/// height. `SHAPE_MAX` is the widest. A panorama or a long strip is cropped to
/// them instead of taking a whole row or a sliver of one.
pub const SHAPE_MIN: f32 = 1.0 / 3.0;
pub const SHAPE_MAX: f32 = 3.0;

/// How many tiles of about `target` px fit in `avail` px with `gap` between
/// them, and the resulting pitch (tile plus gap) so the row fills the width.
pub fn columns(avail: f32, target: f32, gap: f32) -> (usize, f32) {
    let cols = ((avail + gap) / (target + gap)).floor().max(1.0) as usize;
    (cols, ((avail + gap) / cols as f32).floor())
}

/// Splits a scroll position in pixels into a row index and the offset into
/// that row, for rows `row_h` px tall.
pub fn row_offset(top: f32, row_h: f32) -> (usize, f32) {
    let top = top.max(0.0);
    let ix = (top / row_h).floor();
    (ix as usize, top - ix * row_h)
}

/// The library's scrollbar, a thumb in a track `track` px tall, for a list
/// `content` px tall seen through `view` px and scrolled `top` px down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrollbar {
    /// Height of the thumb. It is the part of the list on screen, but at least
    /// 32 px (or the whole track, when shorter) so it can be grabbed.
    pub thumb: f32,
    /// How far the thumb's top is below the track's.
    pub thumb_y: f32,
    /// How far the thumb can move.
    pub room: f32,
    /// How far the list can scroll.
    pub max_scroll: f32,
}

impl Scrollbar {
    /// Lays the scrollbar out. None when the whole list fits and there is
    /// nothing to scroll.
    pub fn new(track: f32, view: f32, content: f32, top: f32) -> Option<Self> {
        if view <= 0.0 || content <= view + 1.0 {
            return None;
        }
        let max_scroll = content - view;
        let thumb = (track * view / content).clamp(32.0_f32.min(track), track.max(0.0));
        let room = (track - thumb).max(1.0);
        let thumb_y = room * top.clamp(0.0, max_scroll) / max_scroll;
        Some(Scrollbar { thumb, thumb_y, room, max_scroll })
    }

    /// The scroll position that puts the thumb's top at `y` (from the
    /// track's top) less `grab`, where the pointer holds the thumb.
    pub fn scroll_for(&self, y: f32, grab: f32) -> f32 {
        ((y - grab) / self.room).clamp(0.0, 1.0) * self.max_scroll
    }
}

/// Folder title as the user thinks of it, relative to its source, or the
/// source's own name for files at the source root.
pub fn folder_title(dir: &Path, sources: &[Source]) -> String {
    for s in sources {
        if let Ok(rel) = dir.strip_prefix(&s.path) {
            let name = source_name(s);
            return if rel.as_os_str().is_empty() { name } else { format!("{name} / {}", rel.display()) };
        }
    }
    dir.display().to_string()
}

/// The folders from `dir`'s source down to `dir`, each with its name, for
/// the breadcrumb. A folder outside every source is one step.
pub fn folder_crumbs(dir: &Path, sources: &[Source]) -> Vec<(String, PathBuf)> {
    let Some((s, rel)) = sources.iter().find_map(|s| Some((s, dir.strip_prefix(&s.path).ok()?))) else {
        return vec![(dir.display().to_string(), dir.to_path_buf())];
    };
    let mut path = s.path.clone();
    let mut crumbs = vec![(source_name(s), path.clone())];
    for part in rel.components() {
        path.push(part);
        crumbs.push((part.as_os_str().to_string_lossy().into_owned(), path.clone()));
    }
    crumbs
}

pub fn source_name(s: &Source) -> String {
    s.path.file_name().map_or_else(|| s.path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Wraps `shown` (entry indices, already in display order) into rows of
/// `cols` square tiles, `pitch` px apart.
pub fn build(entry_count: usize, shown: &[usize], cols: usize, pitch: f32) -> Layout {
    let cols = cols.max(1);
    let mut layout = Layout::for_entries(entry_count);
    layout.pitch = pitch;
    for chunk in shown.chunks(cols) {
        let row: Vec<(usize, f32, f32)> =
            chunk.iter().enumerate().map(|(c, &i)| (i, c as f32 * pitch, pitch)).collect();
        layout.push_row(&row);
    }
    layout
}

/// Packs `shown` into rows `pitch` px tall (tile plus gap) across `width` px
/// (the row's tiles and the gap after each), keeping each picture's shape.
/// `shape(i)` is entry `i`'s width over height.
///
/// A row takes pictures until the next would overflow it, or takes that one too
/// when squeezing is the smaller change. Then every tile in it stretches or
/// shrinks by the same factor to fill the width. The tile keeps the row's
/// height and crops the little that no longer fits. The last row is left at its
/// natural widths.
pub fn justify(
    entry_count: usize,
    shown: &[usize],
    shape: impl Fn(usize) -> f32,
    width: f32,
    pitch: f32,
    gap: f32,
) -> Layout {
    let mut layout = Layout::for_entries(entry_count);
    let tile_h = (pitch - gap).max(1.0);
    // Never wider than the grid, so nothing runs past its right edge.
    let room = width.max(gap + 1.0);
    // Natural slot widths of the row being filled.
    let mut row: Vec<(usize, f32)> = Vec::new();
    let mut used = 0.0;
    let natural = |i: usize| {
        let a = shape(i);
        let a = if a.is_finite() && a > 0.0 { a.clamp(SHAPE_MIN, SHAPE_MAX) } else { 1.0 };
        a * tile_h + gap
    };
    for &i in shown {
        let w = natural(i);
        if !row.is_empty() && used + w > room {
            // Close the row before `i` (stretch) or after it (squeeze),
            // whichever changes the tiles less.
            let stretch = fill_factor(room, used, row.len(), gap);
            let squeeze = fill_factor(room, used + w, row.len() + 1, gap);
            if squeeze.ln().abs() < stretch.ln().abs() {
                row.push((i, w));
                layout.push_filled(&row, room, gap);
                row.clear();
                used = 0.0;
                continue;
            }
            layout.push_filled(&row, room, gap);
            row.clear();
            used = 0.0;
        }
        row.push((i, w));
        used += w;
        if used >= room {
            layout.push_filled(&row, room, gap);
            row.clear();
            used = 0.0;
        }
    }
    if !row.is_empty() {
        let mut x = 0.0;
        let last: Vec<(usize, f32, f32)> = row
            .iter()
            .map(|&(i, w)| {
                let w = w.min(room).floor();
                let span = (i, x, w);
                x += w;
                span
            })
            .collect();
        layout.push_row(&last);
    }
    layout
}

/// How much the tiles of `n` slots `used` px wide in all must grow (over 1) or
/// shrink to fill `room`. The gaps stay as they are.
fn fill_factor(room: f32, used: f32, n: usize, gap: f32) -> f32 {
    let gaps = n as f32 * gap;
    ((room - gaps).max(1.0) / (used - gaps).max(1.0)).max(f32::MIN_POSITIVE)
}

impl Layout {
    fn for_entries(n: usize) -> Layout {
        Layout {
            row_by_entry: vec![NOT_SHOWN; n],
            order_pos: vec![usize::MAX; n],
            spans: vec![(0.0, 0.0); n],
            ..Default::default()
        }
    }

    /// Adds a row of (entry, x, width) slots.
    fn push_row(&mut self, row: &[(usize, f32, f32)]) {
        let r = self.rows.len();
        for &(i, x, w) in row {
            self.row_by_entry[i] = r;
            self.order_pos[i] = self.order.len();
            self.order.push(i);
            self.spans[i] = (x, w);
        }
        self.rows.push(row.iter().map(|s| s.0).collect());
    }

    /// Adds a row of (entry, natural width) slots, every tile scaled by the
    /// same factor so the slots fill `room` px to the pixel.
    fn push_filled(&mut self, row: &[(usize, f32)], room: f32, gap: f32) {
        let used: f32 = row.iter().map(|s| s.1).sum();
        let k = fill_factor(room, used, row.len(), gap);
        // Each edge where the exact widths put it, rounded to the pixel, so
        // no slot gathers the rounding of the ones before it.
        let (mut exact, mut x) = (0.0_f32, 0.0_f32);
        let mut slots = Vec::with_capacity(row.len());
        for (n, &(i, w)) in row.iter().enumerate() {
            exact += (w - gap) * k + gap;
            let end = if n + 1 == row.len() { room.floor() } else { exact.round() };
            slots.push((i, x, (end - x).max(1.0)));
            x = end;
        }
        self.push_row(&slots);
    }

    /// Sets square rows `pitch` px apart from now on, the slots keeping their
    /// columns at the new width.
    ///
    /// For the window resized with the same columns. Justified rows are packed
    /// again instead.
    pub fn set_pitch(&mut self, pitch: f32) {
        if self.pitch == 0.0 || (self.pitch - pitch).abs() < 0.01 {
            return;
        }
        self.pitch = pitch;
        for row in &self.rows {
            for (c, &i) in row.iter().enumerate() {
                self.spans[i] = (c as f32 * pitch, pitch);
            }
        }
    }

    /// Where entry `i`'s slot starts in its row and how wide it is (the
    /// tile and the gap after it), in px.
    pub fn span(&self, i: usize) -> (f32, f32) {
        self.spans.get(i).copied().unwrap_or_default()
    }

    pub fn contains(&self, i: usize) -> bool {
        self.row_of(i).is_some()
    }

    pub fn row_of(&self, i: usize) -> Option<usize> {
        self.row_by_entry.get(i).copied().filter(|&r| r != NOT_SHOWN)
    }

    pub fn position(&self, i: usize) -> Option<usize> {
        self.order_pos.get(i).copied().filter(|&p| p != usize::MAX)
    }

    /// The entry `step` rows away whose tile is nearest straight above or
    /// below. In square rows that is the same column (the last of a short last
    /// row), in justified ones the most overlapping tile.
    fn vertical(&self, from: usize, step: isize) -> Option<usize> {
        let r = self.row_of(from)?;
        let r = r.checked_add_signed(step)?;
        let items = self.rows.get(r)?;
        let (x, w) = self.span(from);
        let mid = x + w / 2.0;
        let dist = |i: usize| {
            let (x, w) = self.span(i);
            if mid < x {
                x - mid
            } else if mid >= x + w {
                mid - (x + w) + 0.5
            } else {
                0.0
            }
        };
        items.iter().copied().min_by(|&a, &b| dist(a).total_cmp(&dist(b)))
    }

    /// The entry at (`x`, `y`) in the list's viewport, with where in its tile
    /// the point falls (as a fraction of the row height).
    ///
    /// The list is scrolled `top` px down and rows are `row_h` px tall. Past
    /// the end of a short row it is the row's last tile.
    pub fn hit(&self, top: f32, x: f32, y: f32, row_h: f32) -> Option<(usize, f32)> {
        let s = top + y;
        let row = (s / row_h).floor().max(0.0) as usize;
        let frac = (s - row as f32 * row_h) / row_h;
        let items = self.rows.get(row)?;
        let i = items.iter().copied().find(|&i| x < self.span(i).0 + self.span(i).1).or(items.last().copied())?;
        Some((i, frac))
    }

    /// Like `vertical`, but stops at the first or last row instead of
    /// failing, for PageUp/PageDown.
    pub fn vertical_clamped(&self, from: usize, step: isize) -> usize {
        let Some(r) = self.row_of(from) else { return from };
        let last = self.rows.len().saturating_sub(1) as isize;
        let target = (r as isize + step).clamp(0, last) - r as isize;
        self.vertical(from, target).unwrap_or(from)
    }
}

/// How long after its last step the grid still counts as moving, and how
/// soon the step before must have been. A key held down repeats well within
/// it.
const STILL_MOVING: std::time::Duration = std::time::Duration::from_millis(300);

/// Which way the grid last scrolled, and when.
#[derive(Default)]
pub struct Motion {
    top: f32,
    last: Option<Step>,
}

struct Step {
    down: bool,
    at: std::time::Instant,
    /// Whether the step before went the same way, just before.
    again: bool,
}

impl Motion {
    /// Takes note of where the grid is now. Some(true) while it keeps moving
    /// down, and Some(false) while it keeps moving up. A single step does not
    /// count yet and gives None.
    pub fn at(&mut self, top: f32) -> Option<bool> {
        if top != self.top {
            let down = top > self.top;
            let again = self.last.as_ref().is_some_and(|l| l.down == down && l.at.elapsed() < STILL_MOVING);
            self.last = Some(Step { down, at: std::time::Instant::now(), again });
            self.top = top;
        }
        self.last.as_ref().filter(|l| l.again && l.at.elapsed() < STILL_MOVING).map(|l| l.down)
    }
}

/// Where `key` takes the keys in a list of large tiles, of which `last` is the last, in
/// `cols` columns. From none it is the first. None for a key that moves nothing.
pub fn step_in_tiles(key: &str, at: Option<usize>, cols: usize, last: usize) -> Option<usize> {
    let cols = cols.max(1);
    let to = match (key, at) {
        ("home", _) | ("right" | "l" | "left" | "h" | "down" | "j" | "up" | "k", None) => 0,
        ("end", _) => last,
        ("right" | "l", Some(at)) => at + 1,
        ("left" | "h", Some(at)) => at.saturating_sub(1),
        ("down" | "j", Some(at)) => at + cols,
        ("up" | "k", Some(at)) => at.checked_sub(cols).unwrap_or(at),
        _ => return None,
    };
    Some(to.min(last))
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_step_through_large_tiles() {
        // Seven of them in three columns.
        let step = |key, at| super::step_in_tiles(key, at, 3, 6);
        for key in ["right", "l", "left", "h", "down", "j", "up", "k", "home"] {
            assert_eq!(step(key, None), Some(0), "{key} from none");
        }
        assert_eq!([step("right", Some(6)), step("down", Some(5)), step("end", Some(1))], [Some(6); 3]);
        assert_eq!([step("left", Some(0)), step("up", Some(0)), step("home", Some(5))], [Some(0); 3]);
        assert_eq!((step("up", Some(2)), step("up", Some(5)), step("down", Some(1))), (Some(2), Some(2), Some(4)));
        assert_eq!((step("enter", Some(2)), step("x", None)), (None, None));
    }

    use super::*;

    #[test]
    fn motion_tells_which_way_until_it_rests() {
        let mut m = Motion::default();
        assert_eq!(m.at(0.0), None, "it starts at the top");
        assert_eq!(m.at(500.0), None, "one step is no motion");
        assert_eq!(m.at(900.0), Some(true));
        assert_eq!(m.at(900.0), Some(true), "between two repeats of the key");
        assert_eq!(m.at(400.0), None, "the first step back");
        assert_eq!(m.at(300.0), Some(false));
        let step = m.last.as_mut().unwrap();
        step.at = step.at.checked_sub(STILL_MOVING).unwrap();
        assert_eq!(m.at(300.0), None);
        assert_eq!(m.at(200.0), None, "a step after a rest is the first again");
    }

    #[test]
    fn the_scrollbar_thumb_shows_the_part_on_screen() {
        // Everything fits: no scrollbar.
        assert_eq!(Scrollbar::new(400.0, 500.0, 500.0, 0.0), None);
        assert_eq!(Scrollbar::new(400.0, 0.0, 900.0, 0.0), None);
        // A quarter on screen: a quarter-long thumb, at the bottom at the end.
        let s = Scrollbar::new(400.0, 500.0, 2000.0, 1500.0).unwrap();
        assert_eq!((s.thumb, s.thumb_y, s.room, s.max_scroll), (100.0, 300.0, 300.0, 1500.0));
        // A long list keeps a thumb big enough to grab.
        assert_eq!(Scrollbar::new(400.0, 500.0, 1_000_000.0, 0.0).unwrap().thumb, 32.0);
        // A track shorter than that: the thumb fills it.
        assert_eq!(Scrollbar::new(20.0, 500.0, 2000.0, 0.0).unwrap().thumb, 20.0);
        // Scrolled past the end (the list shrank): the thumb stays in the track.
        assert_eq!(Scrollbar::new(400.0, 500.0, 2000.0, 9999.0).unwrap().thumb_y, 300.0);
    }

    #[test]
    fn dragging_the_thumb_scrolls_in_step_and_stops_at_the_ends() {
        let s = Scrollbar::new(400.0, 500.0, 2000.0, 0.0).unwrap();
        // Held 10 px below its top, moved to 160: the thumb's top at 150.
        assert_eq!(s.scroll_for(160.0, 10.0), 750.0);
        assert_eq!(s.scroll_for(-50.0, 10.0), 0.0);
        assert_eq!(s.scroll_for(900.0, 10.0), 1500.0);
    }

    #[test]
    fn wraps_rows_and_moves_between_them() {
        let l = build(5, &[0, 1, 2, 3, 4], 2, 100.0);
        // [0,1], [2,3], [4]
        assert_eq!(l.rows, vec![vec![0, 1], vec![2, 3], vec![4]]);
        assert_eq!(l.row_of(4), Some(2));
        assert_eq!(l.order, vec![0, 1, 2, 3, 4]);
        assert_eq!(l.vertical(1, 1), Some(3));
        // The short last row keeps the nearest column.
        assert_eq!(l.vertical(3, 1), Some(4));
        assert_eq!(l.vertical(4, 1), None);
        assert_eq!(l.vertical(0, -1), None);
        assert_eq!(l.vertical_clamped(1, 10), 4);
        assert_eq!(l.vertical_clamped(4, -10), 0);
    }

    #[test]
    fn hidden_entries_are_not_placed() {
        let l = build(2, &[1], 4, 100.0);
        assert!(!l.contains(0));
        assert!(l.contains(1));
        assert_eq!(l.rows.len(), 1);
        assert_eq!(l.vertical(0, 1), None);
        assert_eq!(l.position(1), Some(0));
        assert_eq!(l.position(0), None);
    }

    #[test]
    fn columns_fill_the_width() {
        assert_eq!(columns(1000.0, 200.0, 8.0), (4, 252.0));
        // No gap after the last column: 4 x 200 and 3 gaps are just enough.
        assert_eq!(columns(824.0, 200.0, 8.0), (4, 208.0));
        assert_eq!(columns(823.0, 200.0, 8.0).0, 3);
        assert_eq!(columns(50.0, 200.0, 8.0), (1, 58.0), "always at least one column");
    }

    #[test]
    fn scroll_positions_split_into_row_and_offset() {
        assert_eq!(row_offset(250.0, 100.0), (2, 50.0));
        assert_eq!(row_offset(-5.0, 100.0), (0, 0.0));
    }

    #[test]
    fn hit_finds_the_tile_under_a_point() {
        let l = build(5, &[0, 1, 2, 3, 4], 2, 100.0);
        // Rows are 100 px; scrolled 150 px down.
        assert_eq!(l.hit(150.0, 120.0, 10.0, 100.0), Some((3, 0.6)));
        // Past the short last row's end: its last tile.
        assert_eq!(l.hit(0.0, 150.0, 250.0, 100.0), Some((4, 0.5)));
        assert_eq!(l.hit(0.0, 0.0, 400.0, 100.0), None);
    }

    /// The (x, width) slots of each row, for the justified tests.
    fn slots(l: &Layout) -> Vec<Vec<(f32, f32)>> {
        l.rows.iter().map(|r| r.iter().map(|&i| l.span(i)).collect()).collect()
    }

    #[test]
    fn justified_rows_keep_shapes_and_fill_the_width() {
        // Rows 110 px apart with 10 px gaps: tiles 100 px tall, in 1000 px.
        // Four 2.2:1 pictures take 920; a 3:1 (310) would overflow. The
        // four stretched to 1000 (x1.09) change less than five squeezed
        // (x0.81), so the 3:1 starts the next row.
        let shapes = [2.2, 2.2, 2.2, 2.2, 3.0, 1.0];
        let l = justify(6, &[0, 1, 2, 3, 4, 5], |i| shapes[i], 1000.0, 110.0, 10.0);
        assert_eq!(l.rows, vec![vec![0, 1, 2, 3], vec![4, 5]]);
        assert_eq!(slots(&l)[0], vec![(0.0, 250.0), (250.0, 250.0), (500.0, 250.0), (750.0, 250.0)]);
        // The last row keeps its natural widths, left aligned.
        assert_eq!(slots(&l)[1], vec![(0.0, 310.0), (310.0, 110.0)]);
    }

    #[test]
    fn justified_rows_squeeze_when_that_changes_less() {
        // Three 3:1 take 930; a 0.9:1 (100) overflows by 30. Squeezing it in
        // (x0.97) changes less than stretching the three (x1.08).
        let shapes = [3.0, 3.0, 3.0, 0.9, 1.0];
        let l = justify(5, &[0, 1, 2, 3, 4], |i| shapes[i], 1000.0, 110.0, 10.0);
        assert_eq!(l.rows, vec![vec![0, 1, 2, 3], vec![4]]);
        let (x, w) = l.span(3);
        assert_eq!(x + w, 1000.0, "the row ends at the width");
        // A fourth 3:1 instead would squeeze to x0.8: the three stretch.
        let l = justify(4, &[0, 1, 2, 3], |_| 3.0, 1000.0, 110.0, 10.0);
        assert_eq!(l.rows, vec![vec![0, 1, 2], vec![3]]);
        let (x, w) = l.span(2);
        assert_eq!(x + w, 1000.0);
    }

    #[test]
    fn odd_shapes_are_clamped_and_unknown_ones_are_square() {
        // A 10:1 panorama is as wide as a 3:1; 0 (not read yet) and NaN 1:1.
        let shapes = [10.0, 0.0, f32::NAN];
        let l = justify(3, &[0, 1, 2], |i| shapes[i], 10_000.0, 110.0, 10.0);
        assert_eq!(slots(&l)[0], vec![(0.0, 310.0), (310.0, 110.0), (420.0, 110.0)]);
        // A tile wider than the row gets the row to itself.
        let l = justify(2, &[0, 1], |_| 3.0, 200.0, 110.0, 10.0);
        assert_eq!(l.rows, vec![vec![0], vec![1]]);
        assert_eq!(l.span(0), (0.0, 200.0));
    }

    #[test]
    fn justified_rows_round_each_edge_and_stay_in_a_narrow_grid() {
        // 92 slots of 41.52 px: rounding each from the last rounded edge
        // left the last one a sliver; from the exact edges they all match.
        let l = justify(93, &(0..93).collect::<Vec<_>>(), |_| 1.0 / 3.0, 3820.0, 116.0, 4.0);
        let row = &slots(&l)[0];
        assert_eq!(row.last().map(|s| s.0 + s.1), Some(3820.0));
        let (lo, hi) = row.iter().fold((f32::MAX, 0.0_f32), |(lo, hi), s| (lo.min(s.1), hi.max(s.1)));
        assert!(hi - lo <= 1.0, "slots from {lo} to {hi} px");
        // A grid narrower than one tile: the tile shrinks to it.
        let l = justify(1, &[0], |_| 1.0, 300.0, 424.0, 4.0);
        assert_eq!(l.span(0), (0.0, 300.0));
    }

    /// A row takes one more picture only when squeezing it in changes the
    /// tiles less than stretching the row without it does. Each tile has a
    /// gap that does not stretch, which decides here.
    #[test]
    fn a_row_takes_one_more_only_when_that_changes_it_less() {
        let rows = |width| justify(3, &[0, 1, 2], |_| 1.0, width, 100.0, 8.0).rows;
        assert_eq!(rows(245.0), vec![vec![0, 1], vec![2]]);
        assert_eq!(rows(246.0), vec![vec![0, 1, 2]]);
        // A width between two pixels: the row ends on the one inside.
        let l = justify(3, &[0, 1, 2], |_| 1.0, 244.6, 100.0, 8.0);
        assert_eq!(l.span(1).0 + l.span(1).1, 244.0);
        // Narrower than a gap, a tile keeps a pixel.
        let l = justify(2, &[0, 1], |_| 1.0, 5.0, 100.0, 8.0);
        assert_eq!(slots(&l)[0], [(0.0, 9.0)]);
        // A long strip gets a third of the height, no less.
        let l = justify(1, &[0], |_| 0.01, 900.0, 100.0, 8.0);
        assert!((l.span(0).1 - (92.0 / 3.0 + 8.0)).abs() < 1.0, "{:?}", l.span(0));
    }

    #[test]
    fn square_rows_follow_a_new_pitch() {
        let mut l = build(4, &[0, 1, 2, 3], 2, 100.0);
        l.set_pitch(150.0);
        assert_eq!(l.span(3), (150.0, 150.0));
        // A point at 120 px is in the first column now.
        assert_eq!(l.hit(0.0, 120.0, 10.0, 150.0), Some((0, 10.0 / 150.0)));
        // The second starts right where the first ends.
        assert_eq!(l.hit(0.0, 150.0, 0.0, 150.0), Some((1, 0.0)));
        // Justified rows have no pitch to change.
        let mut l = justify(2, &[0, 1], |_| 1.0, 1000.0, 100.0, 8.0);
        let before = slots(&l);
        l.set_pitch(150.0);
        assert_eq!(slots(&l), before);
    }

    #[test]
    fn moving_between_justified_rows_takes_the_tile_below() {
        // Row 1: two 500 px slots; row 2: 250 then 750.
        let mut l = Layout::for_entries(4);
        l.push_row(&[(0, 0.0, 500.0), (1, 500.0, 500.0)]);
        l.push_row(&[(2, 0.0, 250.0), (3, 250.0, 750.0)]);
        // The right tile's middle (750) is over the wide tile.
        assert_eq!(l.vertical(1, 1), Some(3));
        assert_eq!(l.vertical(0, 1), Some(3), "250 is where tile 3 starts");
        assert_eq!(l.vertical(2, -1), Some(0));
        // Right of everything in a short last row: its last tile.
        let mut short = Layout::for_entries(5);
        short.push_row(&[(0, 0.0, 100.0), (1, 100.0, 100.0), (2, 200.0, 100.0)]);
        short.push_row(&[(3, 0.0, 50.0), (4, 50.0, 60.0)]);
        assert_eq!(short.vertical(2, 1), Some(4));
        // Hits follow the slots.
        assert_eq!(l.hit(0.0, 240.0, 150.0, 100.0), Some((2, 0.5)));
        assert_eq!(l.hit(0.0, 260.0, 150.0, 100.0), Some((3, 0.5)));
    }

    #[test]
    fn folder_titles_are_relative_to_their_source() {
        let s = vec![Source { id: 1, path: std::path::PathBuf::from("/media/Pictures") }];
        assert_eq!(folder_title(Path::new("/media/Pictures"), &s), "Pictures");
        assert_eq!(folder_title(Path::new("/media/Pictures/2024/Trip"), &s), "Pictures / 2024/Trip");
        assert_eq!(folder_title(Path::new("/elsewhere"), &s), "/elsewhere");
    }

    #[test]
    fn folder_crumbs_lead_from_the_source_down() {
        let s = vec![Source { id: 1, path: PathBuf::from("/media/Pictures") }];
        let names = |dir: &str| folder_crumbs(Path::new(dir), &s);
        assert_eq!(names("/media/Pictures"), vec![("Pictures".into(), PathBuf::from("/media/Pictures"))]);
        assert_eq!(
            names("/media/Pictures/2024/Trip"),
            vec![
                ("Pictures".into(), PathBuf::from("/media/Pictures")),
                ("2024".into(), PathBuf::from("/media/Pictures/2024")),
                ("Trip".into(), PathBuf::from("/media/Pictures/2024/Trip")),
            ]
        );
        assert_eq!(names("/elsewhere"), vec![("/elsewhere".into(), PathBuf::from("/elsewhere"))]);
    }
}

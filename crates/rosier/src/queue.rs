//! The files a pane goes through, where it is among them, and the way shuffle
//! took.

use crate::entries::EntryIx;
use std::collections::{HashMap, HashSet};

/// How many steps shuffle remembers, back and ahead.
const REMEMBERED: usize = 1000;

/// A pane's list. The pane lets others read it, and every change goes through
/// a method, so the place, the order from before a shuffle and the history
/// stay true to the list.
#[derive(Debug, Default)]
pub struct Queue {
    /// Entry indices to play, in order.
    pub items: Vec<EntryIx>,
    /// Position in `items` of what is shown now.
    pub pos: usize,
    /// The list's own order, to go back to, while a shuffled folder is read as
    /// pages (two side by side, or in vertical scroll).
    ///
    /// Its `items` are then in a random order made once, the picture on screen
    /// first, and steps go through them in that order, so the pages still pair
    /// and follow each other.
    pub unshuffled: Option<Vec<EntryIx>>,
    /// With shuffle on, the position the next step forward goes to, picked
    /// early so that picture can be decoded ahead.
    pub upcoming: Option<usize>,
    /// With shuffle on, the positions shown before, the latest last. Left goes
    /// back through them. Kept in memory only.
    pub shuffle_back: Vec<usize>,
    /// Where Right goes again after going back with Left, the nearest last.
    pub shuffle_ahead: Vec<usize>,
}

impl Queue {
    pub fn current(&self) -> Option<EntryIx> {
        self.items.get(self.pos).copied()
    }

    fn place_of(&self, item: Option<EntryIx>) -> Option<usize> {
        self.items.iter().position(|&k| Some(k) == item)
    }

    /// Takes another list, in its own order, at `pos`.
    pub fn open(&mut self, items: Vec<EntryIx>, pos: usize) {
        *self = Queue { items, pos, ..Queue::default() };
    }

    /// Goes to `pos` as a jump by the user. Shuffle picks the next step anew.
    pub fn jump(&mut self, pos: usize) {
        self.pos = pos;
        self.forget_shuffle();
    }

    /// Forgets where shuffle went and goes next, as the list changed under it.
    pub fn forget_shuffle(&mut self) {
        self.forget_history();
        self.upcoming = None;
    }

    pub fn forget_history(&mut self) {
        self.shuffle_back.clear();
        self.shuffle_ahead.clear();
    }

    /// Whether a step picks the next item at random. It does with `shuffle` on
    /// and the items not already in a random order (see `unshuffled`).
    pub fn at_random(&self, shuffle: bool) -> bool {
        shuffle && self.unshuffled.is_none()
    }

    /// Puts `items`, a list made anew, in the order they were in before
    /// (`order`), those new to it last.
    pub fn keep_order(&mut self, order: &[EntryIx]) {
        let on = self.current();
        let list = std::mem::take(&mut self.items);
        let there: HashSet<EntryIx> = list.iter().copied().collect();
        self.items = order.iter().copied().filter(|k| there.contains(k)).collect();
        let kept: HashSet<EntryIx> = self.items.iter().copied().collect();
        self.items.extend(list.iter().copied().filter(|k| !kept.contains(k)));
        self.pos = on.and_then(|on| self.place_of(Some(on))).unwrap_or(0);
        self.unshuffled = Some(list);
    }

    /// Takes `items`, the same source's list as it is now, in the random order
    /// the ones before were in, if they were.
    pub fn list_again(&mut self, items: Vec<EntryIx>) {
        if self.items != items {
            self.forget_shuffle();
        }
        let order = std::mem::replace(&mut self.items, items);
        if self.unshuffled.take().is_some() {
            self.keep_order(&order);
        }
    }

    /// Puts the items in a random order made once, the item on screen first
    /// (`random`), or back in the list's order. The item on screen stays.
    pub fn arrange(&mut self, random: bool, rng: &mut Rng) {
        let current = self.current();
        match (random, self.unshuffled.is_some()) {
            (true, false) => {
                let list = self.items.clone();
                if let Some(at) = self.place_of(current) {
                    self.items.swap(0, at);
                }
                // Fisher-Yates over all but the first.
                for k in (2..self.items.len()).rev() {
                    let j = 1 + rng.below(k);
                    self.items.swap(k, j);
                }
                self.unshuffled = Some(list);
            }
            (false, true) => self.items = self.unshuffled.take().unwrap_or_default(),
            _ => return,
        }
        if let Some(at) = self.place_of(current) {
            self.pos = at;
        }
        self.forget_shuffle();
    }

    /// Moves `delta` items along, wrapping at either end.
    ///
    /// With `shuffle` on, a step forward jumps to any other item, and a step
    /// back goes back through what was shown, in the order it was shown. Past
    /// the first of those it goes to another item picked at random.
    pub fn step(&mut self, delta: isize, shuffle: bool, rng: &mut Rng) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        if !self.at_random(shuffle) || n == 1 {
            self.forget_history();
            self.pos = (self.pos as isize + delta).rem_euclid(n as isize) as usize;
        } else if delta > 0 {
            let to = self.next(shuffle, rng).unwrap_or(0);
            if self.shuffle_ahead.last() == Some(&to) {
                self.shuffle_ahead.pop();
            } else {
                self.shuffle_ahead.clear();
            }
            remember(&mut self.shuffle_back, self.pos);
            self.pos = to;
        } else if delta < 0 {
            let pos = self.pos;
            let back = loop {
                match self.shuffle_back.pop() {
                    Some(b) if b < n && b != pos => break b,
                    Some(_) => {}
                    None => break (pos + 1 + rng.below(n - 1)) % n,
                }
            };
            remember(&mut self.shuffle_ahead, pos);
            self.pos = back;
        }
        self.upcoming = None;
    }

    /// Goes to `pos`, which the user picked. With `shuffle` on a step back returns to where it was.
    pub fn go_by_hand(&mut self, pos: usize, shuffle: bool) {
        if self.at_random(shuffle) && pos != self.pos {
            remember(&mut self.shuffle_back, self.pos);
            self.shuffle_ahead.clear();
            self.upcoming = None;
        }
        self.pos = pos;
    }

    /// The position one step forward will go to.
    pub fn next(&mut self, shuffle: bool, rng: &mut Rng) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        if !self.at_random(shuffle) || n == 1 {
            return Some((self.pos + 1) % n);
        }
        // Back through the history, then forward again: where it was.
        let pos = self.pos;
        if let Some(&a) = self.shuffle_ahead.last()
            && a < n
            && a != pos
        {
            return Some(a);
        }
        // Anything but the current item; picked anew when the list or the
        // position changed under the one picked before.
        if self.upcoming.is_some_and(|u| u >= n || u == pos) {
            self.upcoming = None;
        }
        Some(*self.upcoming.get_or_insert_with(|| (pos + 1 + rng.below(n - 1)) % n))
    }

    /// The position one step back will go to. None past the first item shuffle
    /// showed, as the step then picks at random.
    pub fn previous(&self, shuffle: bool) -> Option<usize> {
        let (n, pos) = (self.items.len(), self.pos);
        if self.at_random(shuffle) {
            return self.shuffle_back.iter().rev().copied().find(|&b| b < n && b != pos);
        }
        (n > 0).then(|| (pos + n - 1) % n)
    }

    /// Takes `items`, and the order from before a shuffle that goes with them,
    /// after the library or the favorites changed. The place stays as it was.
    /// The way shuffle took leads to the same files, which `moved` says where
    /// each is in the library now.
    pub fn replace(
        &mut self,
        items: Vec<EntryIx>,
        unshuffled: Option<Vec<EntryIx>>,
        moved: impl Fn(EntryIx) -> Option<EntryIx>,
    ) {
        let places: HashMap<EntryIx, usize> = if self.shuffle_back.is_empty() && self.shuffle_ahead.is_empty() {
            HashMap::new()
        } else {
            items.iter().enumerate().map(|(at, &k)| (k, at)).collect()
        };
        for way in [&mut self.shuffle_back, &mut self.shuffle_ahead] {
            let to = |at: &usize| places.get(&moved(*self.items.get(*at)?)?).copied();
            *way = way.iter().filter_map(to).collect();
        }
        self.items = items;
        self.unshuffled = unshuffled;
    }

    /// Takes the order to go back to with shuffle off, less what is no longer in
    /// the list.
    pub fn set_unshuffled(&mut self, order: Vec<EntryIx>) {
        let there: HashSet<EntryIx> = self.items.iter().copied().collect();
        self.unshuffled = Some(order.into_iter().filter(|k| there.contains(k)).collect());
    }

    /// Takes out the items `keep` says no to. Returns how many before the place
    /// stayed, which is where the item on screen or the one after it is now.
    pub fn retain(&mut self, keep: impl Fn(EntryIx) -> bool) -> usize {
        let before = self.items.iter().take(self.pos).filter(|&&k| keep(k)).count();
        let were = self.items.clone();
        self.items.retain(|&k| keep(k));
        self.move_way(&were, Some);
        if let Some(order) = &mut self.unshuffled {
            order.retain(|&k| keep(k));
        }
        before
    }

    /// Whether these are the files of `list`, whatever order they are in.
    pub fn is_of(&self, list: &[EntryIx]) -> bool {
        let own = self.unshuffled.as_ref().unwrap_or(&self.items);
        own == list || (own.len() == list.len() && own.iter().collect::<HashSet<_>>() == list.iter().collect())
    }

    /// Puts another file in the place of each that `to` gives one for. It is there
    /// once, in the place of the first.
    pub fn swap(&mut self, to: impl Fn(EntryIx) -> Option<EntryIx>) {
        let on = self.items.get(self.pos).map(|&k| to(k).unwrap_or(k));
        let were = self.items.clone();
        for list in std::iter::once(&mut self.items).chain(&mut self.unshuffled) {
            let mut seen = HashSet::new();
            list.iter_mut().for_each(|k| *k = to(*k).unwrap_or(*k));
            list.retain(|&k| seen.insert(k));
        }
        if self.items.len() < were.len() {
            self.pos = on.and_then(|k| self.place_of(Some(k))).unwrap_or(0);
            self.move_way(&were, |k| Some(to(k).unwrap_or(k)));
        }
    }

    /// Has the way shuffle took lead through the same items after the list changed
    /// from `were`. `to` gives the item each is now.
    fn move_way(&mut self, were: &[EntryIx], to: impl Fn(EntryIx) -> Option<EntryIx>) {
        if were.len() != self.items.len() {
            self.way_was(were, to);
        }
    }

    /// `move_way` for a list as long as before, in another order.
    fn way_was(&mut self, were: &[EntryIx], to: impl Fn(EntryIx) -> Option<EntryIx>) {
        let places: HashMap<EntryIx, usize> = self.items.iter().enumerate().map(|(at, &k)| (k, at)).collect();
        let now = |at: usize| places.get(&to(*were.get(at)?)?).copied();
        self.upcoming = self.upcoming.and_then(now);
        for way in [&mut self.shuffle_back, &mut self.shuffle_ahead] {
            *way = way.iter().filter_map(|&at| now(at)).collect();
        }
    }

    /// Takes in the files of `list` that are not here yet, each after the one it
    /// follows there. In a random order they come last. The item on screen and
    /// the way shuffle took stay.
    pub fn take_in(&mut self, list: &[EntryIx]) {
        let here: HashSet<EntryIx> = self.items.iter().copied().collect();
        let new: Vec<EntryIx> = list.iter().copied().filter(|k| !here.contains(k)).collect();
        if new.is_empty() {
            return;
        }
        let before = std::mem::take(&mut self.items);
        self.items = if let Some(order) = &mut self.unshuffled {
            *order = with_new(order, &here, list);
            before.iter().copied().chain(new).collect()
        } else {
            with_new(&before, &here, list)
        };
        let places: HashMap<EntryIx, usize> = self.items.iter().enumerate().map(|(at, &k)| (k, at)).collect();
        let to = |at: usize| before.get(at).and_then(|k| places.get(k)).copied();
        self.pos = to(self.pos).unwrap_or(0);
        self.upcoming = self.upcoming.and_then(to);
        for way in [&mut self.shuffle_back, &mut self.shuffle_ahead] {
            *way = way.iter().filter_map(|&at| to(at)).collect();
        }
    }

    /// Whether these are the files of `list` in the same order. For a shuffled queue, the
    /// order from before the shuffle counts.
    pub fn is_in_order_of(&self, list: &[EntryIx]) -> bool {
        self.own_order() == list
    }

    /// The items in the order from before a shuffle.
    pub fn own_order(&self) -> &[EntryIx] {
        self.unshuffled.as_deref().unwrap_or(&self.items)
    }

    /// Takes the order of `list`, which has the same files. The item on screen and the shuffle
    /// history stay. Returns whether the order changed.
    pub fn order_as(&mut self, list: &[EntryIx]) -> bool {
        if self.is_in_order_of(list) || !self.is_of(list) {
            return false;
        }
        if let Some(order) = &mut self.unshuffled {
            *order = list.to_vec();
            return false;
        }
        let before = std::mem::replace(&mut self.items, list.to_vec());
        let places: HashMap<EntryIx, usize> = self.items.iter().enumerate().map(|(at, &k)| (k, at)).collect();
        let to = |at: usize| before.get(at).and_then(|k| places.get(k)).copied();
        self.pos = to(self.pos).unwrap_or(0);
        self.upcoming = self.upcoming.and_then(to);
        for way in [&mut self.shuffle_back, &mut self.shuffle_ahead] {
            *way = way.iter().filter_map(|&at| to(at)).collect();
        }
        true
    }

    /// Has `item` be the last, added if the list lacks it. The one on screen stays.
    pub fn put_last(&mut self, item: EntryIx) {
        let (on, were) = (self.current(), self.items.clone());
        for list in std::iter::once(&mut self.items).chain(&mut self.unshuffled) {
            list.retain(|&k| k != item);
            list.push(item);
        }
        self.pos = self.place_of(on).unwrap_or(0);
        self.way_was(&were, Some);
    }

    /// Points at the same files after the library changed. `moved` says where
    /// each went, if it is still there. Where the one on screen went, the next
    /// one still there takes its place, or the last.
    pub fn follow(&mut self, moved: impl Fn(EntryIx) -> Option<EntryIx>) {
        let (next, were) = (self.items.iter().skip(self.pos).find_map(|&i| moved(i)), self.items.clone());
        for list in std::iter::once(&mut self.items).chain(&mut self.unshuffled) {
            let mut seen = HashSet::new();
            *list = list.iter().filter_map(|&i| moved(i)).filter(|&k| seen.insert(k)).collect();
        }
        let last = self.items.len().saturating_sub(1);
        self.pos = next.and_then(|on| self.place_of(Some(on))).unwrap_or(last);
        self.way_was(&were, moved);
    }
}

/// `order` with the files of `list` that are not `here`, each after the one
/// before it in `list`, or first.
fn with_new(order: &[EntryIx], here: &HashSet<EntryIx>, list: &[EntryIx]) -> Vec<EntryIx> {
    let mut first = Vec::new();
    let mut after: HashMap<EntryIx, Vec<EntryIx>> = HashMap::new();
    let mut last = None;
    for &k in list {
        if here.contains(&k) {
            last = Some(k);
        } else {
            last.map_or(&mut first, |on| after.entry(on).or_default()).push(k);
        }
    }
    let and_after = |&k: &EntryIx| std::iter::once(k).chain(after.remove(&k).unwrap_or_default());
    first.into_iter().chain(order.iter().flat_map(and_after)).collect()
}

/// Adds `pos` to `steps`, letting the oldest go.
fn remember(steps: &mut Vec<usize>, pos: usize) {
    if steps.len() >= REMEMBERED {
        steps.drain(..steps.len() + 1 - REMEMBERED);
    }
    steps.push(pos);
}

/// Tiny xorshift so shuffle needs no extra dependency.
pub struct Rng(u64);

impl Rng {
    /// Gives the same numbers each time for the same `seed`.
    #[cfg(test)]
    pub fn of(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn seeded() -> Self {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Rng(t | 1)
    }

    pub fn below(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x % n.max(1) as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::nr;

    #[test]
    fn new_files_go_in_their_place_and_the_way_back_stays() {
        let mut q =
            Queue { items: vec![nr(10), nr(20), nr(30), nr(40)], pos: 2, upcoming: Some(3), ..Queue::default() };
        q.shuffle_back = vec![0, 1];
        let list = [5, 10, 20, 25, 26, 30, 40, 50].map(nr);
        assert!(
            q.is_of(&[nr(40), nr(10), nr(20), nr(30)])
                && !q.is_of(&list)
                && !q.is_of(&[nr(10), nr(20), nr(30), nr(41)])
        );
        q.take_in(&list);
        assert_eq!(q.items, list);
        let at = |at: &usize| q.items[*at];
        assert_eq!((q.current(), q.upcoming.as_ref().map(at)), (Some(nr(30)), Some(nr(40))));
        assert_eq!(q.shuffle_back.iter().map(at).collect::<Vec<_>>(), [10, 20]);
    }

    /// Items that go, or give way to others, leave the rest of the way shuffle took.
    #[test]
    fn the_way_back_outlasts_a_change_of_the_list() {
        let on = |items: &[EntryIx]| {
            let mut q = Queue::default();
            q.open(items.to_vec(), 3);
            (q.shuffle_back, q.shuffle_ahead) = (vec![0, 1, 2], vec![4]);
            q
        };
        let way = |q: &Queue| {
            let of = |v: &[usize]| v.iter().map(|&at| q.items[at]).collect::<Vec<_>>();
            (of(&q.shuffle_back), of(&q.shuffle_ahead))
        };
        let mut q = on(&[nr(10), nr(11), nr(12), nr(13), nr(14)]);
        q.retain(|k| k != 11);
        assert_eq!(way(&q), ([10, 12].map(nr).to_vec(), vec![nr(14)]));
        // 11 is there under the name 12 already.
        let mut q = on(&[nr(10), nr(11), nr(12), nr(13), nr(14)]);
        q.swap(|k| (k == 11).then_some(nr(12)));
        assert_eq!((q.items.clone(), q.current()), ([10, 12, 13, 14].map(nr).to_vec(), Some(nr(13))));
        assert_eq!(way(&q), ([10, 12, 12].map(nr).to_vec(), vec![nr(14)]));
    }
}

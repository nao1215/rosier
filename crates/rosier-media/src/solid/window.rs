//! The files of a solid 7z too large to keep, those around the one being read.
//!
//! A thread goes through the archive and stops a little past the file read
//! last. Reading on finds the next files there. A file let go, or far ahead,
//! has it start again at the last place before the file where that can be done.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use anyhow::{Context as _, Result, bail};

/// How far past the file read last the thread goes, in bytes.
///
/// Twice that is kept before a file, of what is decoded on the way to it, for
/// going back.
const AHEAD: u64 = 64 << 20;

/// The most that is held, for each byte of `AHEAD`.
const KEEP: u64 = 4;

/// Larger files are not read, as no page or book inside a book is that large.
pub(crate) const FILE_MAX: u64 = 512 << 20;

/// A file of the archive, in the order stored.
#[derive(Clone, Debug)]
pub(crate) struct File {
    pub name: String,
    pub size: u64,
    /// The block it is packed in. None when it has no data.
    pub block: Option<usize>,
}

/// Is given a file by its place. Whether to go on with the next.
pub(crate) type Take<'a> = dyn FnMut(usize, &mut dyn Read) -> std::io::Result<bool> + 'a;

/// What unpacks the archive.
pub(crate) trait Decoder: Send + 'static {
    /// Whether `inside` may find anything in `block`.
    fn divides(&self, block: usize) -> bool;
    /// The files inside `block` decoding can start at, besides its first.
    fn inside(&mut self, block: usize) -> Vec<usize>;
    /// Gives the files from `from` to the end of its block to `take`.
    fn decode(&mut self, from: usize, take: &mut Take<'_>) -> Result<()>;
}

#[derive(Default)]
struct State {
    held: BTreeMap<usize, Vec<u8>>,
    held_bytes: u64,
    /// The file asked for last.
    center: usize,
    /// How many wait for each file.
    waited: BTreeMap<usize, usize>,
    /// The files decoding can start at.
    entries: BTreeSet<usize>,
    /// The blocks not looked through yet for such files (see `Decoder::inside`).
    whole: BTreeSet<usize>,
    /// The files lost to damage, from one to before another, and why.
    broken: Vec<(usize, usize, String)>,
    /// Why the thread ended, if it did.
    dead: Option<String>,
    closed: bool,
    /// The files decoding started at.
    #[cfg(any(test, feature = "testing"))]
    passes: Vec<usize>,
}

struct Shared {
    files: Vec<File>,
    /// Where each file starts, all files taken as one.
    starts: Vec<u64>,
    places: HashMap<String, usize>,
    /// `AHEAD`, less in tests.
    ahead: u64,
    state: Mutex<State>,
    changed: Condvar,
}

/// What the thread does with the file it has come to.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Take,
    Pass,
    Wait,
    /// Nothing more from here. Another start is nearer to what is wanted,
    /// or the book was closed.
    Over,
}

impl Shared {
    fn new(files: Vec<File>, ahead: u64) -> Self {
        let starts = files
            .iter()
            .scan(0u64, |end, f| {
                let start = *end;
                *end = end.saturating_add(f.size);
                Some(start)
            })
            .collect();
        let (mut state, mut places) = (State::default(), HashMap::new());
        let mut before = None;
        for (i, file) in files.iter().enumerate().filter(|(_, f)| f.block.is_some()) {
            if before != file.block {
                state.entries.insert(i);
            }
            before = file.block;
            // The last of those with the same name, as the library takes.
            places.insert(file.name.clone(), i);
        }
        Self { files, starts, places, ahead, state: Mutex::new(state), changed: Condvar::new() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed.wait(state).unwrap_or_else(|e| e.into_inner())
    }

    /// Where decoding starts to get to file `i`, and how far that is from it.
    fn entry(&self, state: &State, i: usize) -> (usize, u64) {
        let from = state.entries.range(..=i).next_back().copied().unwrap_or(i);
        (from, self.starts[i] - self.starts[from])
    }

    /// Why file `i` will never come.
    fn lost(&self, state: &State, i: usize) -> Option<String> {
        let broken = state.broken.iter().find(|(from, to, _)| (*from..*to).contains(&i));
        broken.map(|(_, _, error)| error.clone()).or_else(|| state.dead.clone())
    }

    /// Whether the block of file `i` is still to be looked through for a start
    /// nearer to a file so `far` off.
    fn looks(&self, state: &State, i: usize, far: u64) -> Option<usize> {
        self.files[i].block.filter(|b| far > self.ahead && state.whole.contains(b))
    }

    /// The first file somebody waits for that is still to come.
    fn missing(&self, state: &State) -> Option<usize> {
        state.waited.keys().copied().find(|i| !state.held.contains_key(i) && self.lost(state, *i).is_none())
    }

    /// What to do with file `i`, which the thread has come to.
    fn step(&self, state: &State, i: usize) -> Step {
        if state.closed {
            return Step::Over;
        }
        let missing = self.missing(state);
        if let Some(wanted) = missing {
            let far = self.starts[wanted].saturating_sub(self.starts[i]);
            // Not for little, as what was read ahead is lost.
            let nearer = far > self.entry(state, wanted).1.saturating_add(self.ahead / 8);
            if wanted < i || nearer || self.looks(state, wanted, far).is_some() {
                return Step::Over;
            }
        }
        if state.held.contains_key(&i) {
            return Step::Pass;
        }
        // Sizes are what the archive says, up to the largest number.
        let end = |i: usize| self.starts[i].saturating_add(self.files[i].size);
        let near = end(i) <= end(state.center).saturating_add(self.ahead)
            && self.starts[i].saturating_add(2 * self.ahead) >= self.starts[state.center];
        if near || state.waited.contains_key(&i) {
            Step::Take
        } else if missing.is_some() || i < state.center {
            Step::Pass
        } else {
            Step::Wait
        }
    }

    /// Holds file `i`, and lets go of those farthest from the one being read.
    fn put(&self, state: &mut State, i: usize, data: Vec<u8>) {
        state.held_bytes += data.len() as u64;
        state.held.insert(i, data);
        self.trim(state);
        self.changed.notify_all();
    }

    /// Lets go of what is past the room there is.
    fn trim(&self, state: &mut State) {
        while state.held_bytes > KEEP * self.ahead {
            // Those ahead count half: books are mostly read on, and one of
            // them let go has the thread start again.
            let away = |k: &usize| match (self.starts[*k], self.starts[state.center]) {
                (at, center) if at > center => (at - center) / 2,
                (at, center) => center - at,
            };
            let free = state.held.keys().filter(|k| **k != state.center && !state.waited.contains_key(k));
            let Some(far) = free.max_by_key(|k| away(k)).copied() else { break };
            state.held_bytes -= state.held.remove(&far).map_or(0, |d| d.len() as u64);
        }
    }

    /// Decodes from file `from` for as long as it is wanted. Whether to go on
    /// with the next block.
    fn pass(&self, from: usize, decoder: &mut impl Decoder) -> bool {
        #[cfg(any(test, feature = "testing"))]
        self.state().passes.push(from);
        let mut go_on = true;
        // The file being decoded, or the next.
        let mut at = from;
        let done = decoder.decode(from, &mut |i, data| {
            at = i;
            let mut state = self.state();
            let step = loop {
                match self.step(&state, i) {
                    Step::Wait => state = self.wait(state),
                    step => break step,
                }
            };
            drop(state);
            match step {
                Step::Take => {
                    let mut all = Vec::with_capacity(self.files[i].size.min(self.ahead) as usize);
                    data.read_to_end(&mut all)?;
                    self.put(&mut self.state(), i, all);
                }
                // Read here, as damage in it is then found at its place.
                Step::Pass => {
                    std::io::copy(data, &mut std::io::sink())?;
                }
                Step::Wait | Step::Over => go_on = false,
            }
            at = i + usize::from(go_on);
            Ok(go_on)
        });
        let Err(error) = done else { return go_on };
        // Past the block's last file, the error is one of its sizes and loses
        // nothing.
        let block = self.files[from].block;
        let left = self.files.iter().skip(at).find_map(|f| f.block) == block;
        if let Some(block) = block.filter(|_| left) {
            self.look(block, decoder);
            let mut state = self.state();
            let to = state.entries.range(at + 1..).next().copied().unwrap_or(self.files.len());
            state.broken.push((at, to, format!("{error:#}")));
            self.changed.notify_all();
        }
        false
    }

    /// Finds where decoding can start inside `block`, once.
    fn look(&self, block: usize, decoder: &mut impl Decoder) {
        if self.state().whole.remove(&block) {
            let inside = decoder.inside(block);
            self.state().entries.extend(inside);
        }
    }

    fn work(&self, decoder: &mut impl Decoder) {
        loop {
            let mut state = self.state();
            let wanted = loop {
                if state.closed {
                    return;
                }
                if let Some(wanted) = self.missing(&state) {
                    break wanted;
                }
                state = self.wait(state);
            };
            let far = self.entry(&state, wanted).1;
            if let Some(block) = self.looks(&state, wanted, far) {
                drop(state);
                self.look(block, decoder);
                state = self.state();
            }
            let mut from = Some(self.entry(&state, wanted).0);
            drop(state);
            while let Some(i) = from.filter(|&i| self.pass(i, decoder)) {
                let block = self.files[i].block;
                from = (i..self.files.len()).find(|&k| self.files[k].block.is_some_and(|b| Some(b) != block));
            }
        }
    }
}

/// The files held. Dropped, it ends the thread.
pub(crate) struct Window(Arc<Shared>);

/// Waits for one file, without holding the book.
pub(crate) struct Wait(Arc<Shared>, usize);

impl Window {
    pub(crate) fn start(files: Vec<File>, decoder: impl Decoder) -> Self {
        // The books of tests are small, but not those of its measurements.
        #[cfg(any(test, feature = "testing"))]
        if std::env::var_os("ROSIER_LARGE_BOOK").is_none() {
            return Self::with(files, decoder, 1 << 20);
        }
        Self::with(files, decoder, AHEAD)
    }

    fn with(files: Vec<File>, mut decoder: impl Decoder, ahead: u64) -> Self {
        let shared = Arc::new(Shared::new(files, ahead));
        shared.state().whole = shared.files.iter().filter_map(|f| f.block).filter(|b| decoder.divides(*b)).collect();
        let mine = shared.clone();
        let run = move || {
            // The readers get an error, not an endless wait, if it panics.
            let work = std::panic::AssertUnwindSafe(|| {
                mine.work(&mut decoder);
                Ok(())
            });
            let done = crate::decoder::guard(std::path::Path::new("a solid 7z"), work);
            let end = done.err().map_or_else(|| "the book was closed".to_owned(), |e| format!("{e:#}"));
            mine.state().dead = Some(end);
            mine.changed.notify_all();
        };
        if let Err(e) = std::thread::Builder::new().name("large 7z".into()).spawn(run) {
            shared.state().dead = Some(e.to_string());
        }
        Self(shared)
    }

    fn want(&self, name: &str) -> Result<Wait> {
        let i = *self.0.places.get(name).with_context(|| format!("{name} holds no data"))?;
        anyhow::ensure!(self.0.files[i].size <= FILE_MAX, "{name} is too large");
        let mut state = self.0.state();
        state.center = i;
        *state.waited.entry(i).or_default() += 1;
        self.0.changed.notify_all();
        Ok(Wait(self.0.clone(), i))
    }

    /// What to wait for before `name` can be taken. None when it is there.
    pub(crate) fn wait_for(&self, name: &str) -> Result<Option<Wait>> {
        let wait = self.want(name)?;
        let there = self.0.state().held.contains_key(&wait.1);
        Ok((!there).then_some(wait))
    }

    /// The bytes of `name`, waited for if they are still to come.
    pub(crate) fn take(&self, name: &str) -> Result<Vec<u8>> {
        let wait = self.want(name)?;
        let state = wait.until_there();
        match state.held.get(&wait.1) {
            Some(data) => Ok(data.clone()),
            None => bail!("{name}: {}", self.0.lost(&state, wait.1).unwrap_or_default()),
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn passes(&self) -> Vec<usize> {
        self.0.state().passes.clone()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.0.state().closed = true;
        self.0.changed.notify_all();
    }
}

impl Wait {
    fn until_there(&self) -> MutexGuard<'_, State> {
        let mut state = self.0.state();
        while !state.held.contains_key(&self.1) && self.0.lost(&state, self.1).is_none() {
            state = self.0.wait(state);
        }
        state
    }

    pub(crate) fn wait(self) {
        drop(self.until_there());
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        let mut state = self.0.state();
        if let Some(n) = state.waited.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                state.waited.remove(&self.1);
            }
        }
        // Those waited for are held whatever there is room for.
        self.0.trim(&mut state);
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Error;

    const SIZE: usize = 256 << 10;

    fn bytes(i: usize) -> Vec<u8> {
        vec![i as u8; SIZE]
    }

    /// An archive whose blocks have `each` files, damaged at `bad`. Decoding can
    /// also start at every file that `inside` divides.
    struct Fake {
        each: usize,
        inside: Option<usize>,
        bad: Option<usize>,
        /// An error at the end of each block.
        ends_badly: bool,
    }

    impl Decoder for Fake {
        fn divides(&self, _: usize) -> bool {
            self.inside.is_some()
        }
        fn inside(&mut self, block: usize) -> Vec<usize> {
            let n = self.inside.unwrap();
            (block * self.each..(block + 1) * self.each).filter(|i| i % n == 0).collect()
        }
        fn decode(&mut self, from: usize, take: &mut Take<'_>) -> Result<()> {
            for i in from..(from / self.each + 1) * self.each {
                if self.bad == Some(i) {
                    return Err(Error::other("damaged").into());
                }
                if !take(i, &mut bytes(i).as_slice())? {
                    return Ok(());
                }
            }
            anyhow::ensure!(!self.ends_badly, "the block's size is wrong");
            Ok(())
        }
    }

    fn fake(blocks: usize, fake: Fake) -> Window {
        let each = fake.each;
        let files = (0..blocks * each).map(|i| File { name: i.to_string(), size: SIZE as u64, block: Some(i / each) });
        Window::start(files.collect(), fake)
    }

    fn window(blocks: usize, each: usize, bad: Option<usize>) -> Window {
        fake(blocks, Fake { each, inside: None, bad, ends_badly: false })
    }

    fn take(w: &Window, i: usize) {
        assert!(w.take(&i.to_string()).unwrap() == bytes(i), "file {i}");
        assert!(w.0.state().held_bytes <= KEEP << 20);
    }

    /// Reading on, and back a little, goes through the archive once.
    #[test]
    fn reading_on_starts_once() {
        let w = window(1, 100, None);
        for i in 0..100 {
            take(&w, i);
            take(&w, i.saturating_sub(4));
        }
        assert_eq!(w.passes(), [0]);
    }

    /// The thread stops a little past the file read last.
    #[test]
    fn it_does_not_run_far_ahead() {
        let w = window(1, 100, None);
        take(&w, 0);
        while w.0.state().held.len() < 5 {
            std::thread::yield_now();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(w.0.state().held.len(), 5);
    }

    /// A file let go is had by starting again, with those before it kept for
    /// going farther back.
    #[test]
    fn going_far_back_starts_again_once() {
        let w = window(1, 100, None);
        (0..60).for_each(|i| take(&w, i));
        for i in (13..=20).rev() {
            take(&w, i);
        }
        assert_eq!(w.passes().len(), 2);
    }

    /// Far ahead or back, decoding starts at the last place before the file. It
    /// goes on where that is no farther.
    #[test]
    fn a_far_file_starts_near_it() {
        let w = fake(1, Fake { each: 100, inside: Some(20), bad: None, ends_badly: false });
        for i in [0, 1, 91, 92, 90, 99, 45, 50, 0] {
            take(&w, i);
        }
        assert_eq!(w.passes(), [0, 80, 40, 0]);
        // Nowhere inside: the way there is gone once, also from the middle.
        let w = fake(1, Fake { each: 100, inside: Some(100), bad: None, ends_badly: false });
        [0, 50, 99].into_iter().for_each(|i| take(&w, i));
        assert_eq!(w.passes(), [0, 0]);
    }

    /// At the end of the book, the pages before it are there too.
    #[test]
    fn the_last_file_comes_with_those_before_it() {
        let w = window(1, 100, None);
        for i in [0, 80, 99, 95, 92] {
            take(&w, i);
        }
        assert_eq!(w.passes(), [0]);
    }

    /// A file in another block does not wait for those between.
    #[test]
    fn another_block_starts_at_the_block() {
        let w = window(10, 10, None);
        take(&w, 0);
        take(&w, 71);
        take(&w, 25);
        // The last may go on into the next block, ahead of what is read.
        assert_eq!(w.passes()[..3], [0, 70, 20]);
    }

    /// The files before the damage come. Those after it are lost up to where
    /// decoding can start again.
    #[test]
    fn damage_loses_the_files_up_to_the_next_start() {
        for inside in [None, Some(25)] {
            let w = fake(3, Fake { each: 50, inside, bad: Some(5), ends_badly: false });
            take(&w, 4);
            for lost in [5, 6] {
                assert!(w.take(&lost.to_string()).unwrap_err().to_string().contains("damaged"));
            }
            take(&w, 0);
            take(&w, 120);
            assert!(w.take("none").is_err());
            assert_eq!(w.take("30").is_ok(), inside.is_some());
        }
    }

    /// An error past a block's last file loses none, nor any of the next block.
    #[test]
    fn a_block_that_ends_badly_loses_nothing() {
        let w = fake(3, Fake { each: 5, inside: None, bad: None, ends_badly: true });
        (0..15).for_each(|i| take(&w, i));
    }

    /// Sizes an archive makes up do not have the thread start over for ever, and
    /// a file too large is not unpacked.
    #[test]
    fn made_up_sizes_do_no_harm() {
        let sizes = [u64::MAX - 1, 1, 7];
        let files = sizes.iter().enumerate();
        let files = files.map(|(i, &size)| File { name: i.to_string(), size, block: Some(0) }).collect();
        let shared = Shared::new(files, 1 << 20);
        let mut state = State { center: 1, waited: BTreeMap::from([(1, 1)]), ..Default::default() };
        state.entries.insert(0);
        assert_eq!(shared.step(&state, 0), Step::Pass);
        assert_eq!(shared.step(&state, 1), Step::Take);
        let files = vec![File { name: "0".into(), size: FILE_MAX + 1, block: Some(0) }];
        assert!(Window::start(files, Panics).take("0").unwrap_err().to_string().contains("too large"));
    }

    /// Those between two that are waited for can go too.
    #[test]
    fn no_more_is_held_than_there_is_room_for() {
        let file = |i: usize| File { name: i.to_string(), size: 1, block: Some(0) };
        let shared = Shared::new((0..9).map(file).collect(), 1 << 20);
        let mut state = State { center: 8, waited: BTreeMap::from([(0, 1), (8, 1)]), ..Default::default() };
        for i in 0..9 {
            shared.put(&mut state, i, vec![0; 1 << 20]);
        }
        assert_eq!(state.held.keys().copied().collect::<Vec<_>>(), [0, 6, 7, 8]);
    }

    /// Files too large to be held together are let go once their readers are
    /// done.
    #[test]
    fn what_was_waited_for_is_let_go() {
        let w = window(1, 9, None);
        let waits = [0, 1].map(|i| w.want(&i.to_string()).unwrap());
        {
            let mut state = w.0.state();
            state.held.clear();
            state.held_bytes = 0;
            for i in 0..2 {
                w.0.put(&mut state, i, vec![0; 3 << 20]);
            }
            assert_eq!(state.held.len(), 2);
        }
        drop(waits);
        assert!(w.0.state().held_bytes <= KEEP << 20);
    }

    /// Readers all over the archive at once each get their file.
    #[test]
    fn readers_far_apart_all_get_theirs() {
        let w = fake(4, Fake { each: 40, inside: Some(10), bad: None, ends_badly: false });
        std::thread::scope(|s| {
            for t in 0..6u64 {
                let w = &w;
                s.spawn(move || {
                    let mut x = t + 1;
                    for _ in 0..60 {
                        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        let i = (x >> 33) as usize % 160;
                        assert!(w.take(&i.to_string()).unwrap() == bytes(i), "file {i}");
                    }
                });
            }
        });
    }

    struct Panics;

    impl Decoder for Panics {
        fn divides(&self, _: usize) -> bool {
            false
        }
        fn inside(&mut self, _: usize) -> Vec<usize> {
            Vec::new()
        }
        fn decode(&mut self, _: usize, _: &mut Take<'_>) -> Result<()> {
            panic!("a decoder that panics")
        }
    }

    #[test]
    fn a_decoder_that_panics_is_an_error() {
        let files = vec![File { name: "0".into(), size: 1, block: Some(0) }];
        let w = Window::start(files, Panics);
        assert!(w.take("0").unwrap_err().to_string().contains("panics"));
    }

    /// Closing the book ends the thread, also one that waits.
    #[test]
    fn closing_the_book_ends_the_thread() {
        let w = window(1, 100, None);
        take(&w, 0);
        let shared = w.0.clone();
        drop(w);
        let mut state = shared.state();
        while state.dead.is_none() {
            state = shared.wait(state);
        }
    }
}

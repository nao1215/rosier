//! Background workers that make grid thumbnails, nearest tiles first.
//!
//! The UI replaces the queue every frame with what is on screen (plus the band
//! just past it), so after a PageDown the workers move straight to the new rows
//! instead of finishing a backlog of rows the user already left.
//!
//! Slow work (video frames, PNGs that must be decoded at full size) runs on
//! separate workers so it can never hold up cache hits and JPEGs. There are as
//! many of them as of the others. The gate in `thumb` keeps their memory in
//! bounds, and a page of PNGs then decodes on every core.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};

use crate::entries::EntryIx;
use crate::thumb;
use rosier_media::media::Entry;
use rosier_media::pixels::Bgra;

/// The fewest heavy workers, for machines with few cores.
const MIN_HEAVY_WORKERS: usize = 4;
/// How many workers of each kind work while memory comes before speed. Each
/// holds the file it reads and the picture in it.
const FEW: usize = 4;

/// The bytes of files the heavy workers may hold read at once.
///
/// A heavy thumbnail reads its whole file before the gate in `thumb` counts its
/// pixels, so a page of 100 MB TIFFs would otherwise hold a file per worker.
const READ_BUDGET: u64 = 512 << 20;
static READS: rosier_media::picture::Gate = rosier_media::picture::Gate::new(READ_BUDGET);

/// Makes the thumbnail of a heavy job, once its file fits in `READ_BUDGET`
/// beside the files the other heavy workers hold.
fn make_heavy<T>(size: u64, make: impl FnOnce() -> T) -> T {
    let _read = READS.enter(size);
    make()
}

/// Whether making `e`'s thumbnail holds its whole file in memory, so it waits
/// for room in `READ_BUDGET`.
///
/// That is so for a picture, and for a PDF book, read whole when it opens.
/// Videos and the pictures mpv decodes are read by mpv, a frame at a time, and
/// other books a page at a time. Most TIFFs are not held either, which their
/// first bytes say (`rosier_media::picture::tiff_rows`).
fn reads_whole(e: &Entry) -> bool {
    use rosier_media::media::Kind;
    match e.kind {
        Kind::Image => !e.decoded_by_mpv(),
        Kind::Book => rosier_media::media::ext_lower(&e.path).is_some_and(|x| x == "pdf"),
        Kind::Video => false,
    }
}

/// How many heavy workers run beside `light` light ones.
fn heavy_workers(light: usize) -> usize {
    light.max(MIN_HEAVY_WORKERS)
}

/// The epoch, file and size of a thumbnail. The epoch comes first, because the numbers of files
/// from two epochs may be of different lists.
type Key = (u64, EntryIx, u32);

/// A thumbnail to make.
#[derive(Clone)]
pub struct Job {
    pub i: EntryIx,
    pub entry: Entry,
    pub side: u32,
    pub epoch: u64,
    /// Whether the thumbnail goes to the disk cache, which it does not in
    /// private mode.
    pub keep: bool,
    /// What it is blurred to before it is given out (see `Settings::blur`). The
    /// disk cache has it as it is.
    pub blur: Option<u32>,
}

impl Job {
    fn key(&self) -> Key {
        (self.epoch, self.i, self.side)
    }
}

/// A thumbnail made for the `Job` of the same numbers.
pub struct Done {
    pub i: EntryIx,
    pub side: u32,
    pub epoch: u64,
    /// None when the file could not be read.
    pub image: Option<Bgra>,
}

#[derive(Default)]
struct State {
    light: VecDeque<Job>,
    heavy: VecDeque<Job>,
    /// Keys the UI still wants, with their place in its order (0 first).
    /// Anything else is dropped when dequeued.
    wanted: HashMap<Key, usize>,
    /// Keys a worker is working on, so they are not started twice.
    running: HashSet<Key>,
    /// Set when the pool is gone, so its workers go too.
    closed: bool,
    /// Only the first `FEW` workers of each kind take work.
    few: bool,
}

struct Shared {
    state: Mutex<State>,
    light_cv: Condvar,
    heavy_cv: Condvar,
    /// How many times this pool's workers gave back freed memory.
    #[cfg(test)]
    collects: std::sync::atomic::AtomicUsize,
}

/// The threads that make thumbnails, light files and heavy ones apart.
pub struct Pool {
    shared: Arc<Shared>,
}

impl Pool {
    pub fn start(light_workers: usize) -> (Pool, async_channel::Receiver<Done>) {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            light_cv: Condvar::new(),
            heavy_cv: Condvar::new(),
            #[cfg(test)]
            collects: std::sync::atomic::AtomicUsize::new(0),
        });
        let (tx, rx) = async_channel::unbounded();
        // One worker for everything: thumbnails then reach the GPU in the
        // same order every run, which screenshot tests need (see serial()).
        let (light_workers, heavy_workers) =
            if serial() { (1, 0) } else { (light_workers, heavy_workers(light_workers)) };
        for k in 0..light_workers.max(1) {
            let (shared, tx) = (shared.clone(), tx.clone());
            let _ = std::thread::Builder::new()
                .name(format!("rosier-thumb-{k}"))
                .spawn(move || worker(&shared, &tx, false, k));
        }
        for k in 0..heavy_workers {
            let (shared, tx) = (shared.clone(), tx.clone());
            let _ = std::thread::Builder::new()
                .name(format!("rosier-thumb-heavy-{k}"))
                .spawn(move || worker(&shared, &tx, true, k));
        }
        (Pool { shared }, rx)
    }

    /// Has only a few workers take work, or all of them.
    pub fn set_few(&self, few: bool) {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).few = few;
        self.shared.light_cv.notify_all();
        self.shared.heavy_cv.notify_all();
    }

    /// Replaces all pending work with `jobs` (highest priority first).
    pub fn set_wanted(&self, jobs: Vec<Job>) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.wanted = jobs.iter().enumerate().map(|(rank, j)| (j.key(), rank)).collect();
        // Heavy work waiting for a slot is kept only if still wanted, and in
        // the new order, so after a Page Down the tiles on screen go before
        // the rows ahead of the page left.
        let State { heavy, wanted, .. } = &mut *st;
        rerank(heavy, wanted);
        st.light = not_waiting(jobs, heavy);
        drop(st);
        self.shared.light_cv.notify_all();
        self.shared.heavy_cv.notify_all();
    }
}

/// The workers end with the pool. Each UI test starts one, and with the workers
/// left waiting the test run had 1,700 threads, more than macOS allows.
impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        self.shared.light_cv.notify_all();
        self.shared.heavy_cv.notify_all();
    }
}

/// How long a worker waits with nothing to do before it gives back the memory
/// it freed.
///
/// mimalloc returns a thread's free pages to the system only when that thread
/// allocates again, and an idle worker never does. The thumbnails it made are
/// freed later on the UI thread, when the grid lets them go. After a scroll
/// through 3,000 pictures of mixed formats, rosier and its video helper went
/// from 361 MB to 334 MB.
const IDLE_COLLECT: std::time::Duration = std::time::Duration::from_secs(2);

/// The next job for worker `k`, once there is one. None when the pool is gone.
#[expect(unsafe_code, reason = "a call of the allocator")]
fn next(shared: &Shared, heavy: bool, k: usize) -> Option<Job> {
    let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
    let mut collected = false;
    // From the first time there was nothing to do, so a worker woken now and
    // then for work that is not its own still collects.
    let mut idle_since: Option<std::time::Instant> = None;
    loop {
        if st.closed {
            return None;
        }
        let rests = st.few && k >= FEW;
        let job = if rests {
            None
        } else if heavy {
            st.heavy.pop_front()
        } else {
            st.light.pop_front()
        };
        match job {
            Some(j) if st.wanted.contains_key(&j.key()) && !st.running.contains(&j.key()) => {
                st.running.insert(j.key());
                return Some(j);
            }
            Some(_) => continue,
            None => {
                let cv = if heavy { &shared.heavy_cv } else { &shared.light_cv };
                if collected {
                    st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                let since = *idle_since.get_or_insert_with(std::time::Instant::now);
                let left = IDLE_COLLECT.saturating_sub(since.elapsed());
                if !left.is_zero() {
                    st = cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
                }
                if since.elapsed() >= IDLE_COLLECT {
                    drop(st);
                    // SAFETY: mi_collect only frees this thread's unused pages.
                    unsafe { libmimalloc_sys::mi_collect(true) };
                    #[cfg(test)]
                    shared.collects.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    collected = true;
                    st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                }
            }
        }
    }
}

/// Keeps the heavy jobs still wanted, in the order the UI wants them.
fn rerank(heavy: &mut VecDeque<Job>, wanted: &HashMap<Key, usize>) {
    heavy.retain(|j| wanted.contains_key(&j.key()));
    heavy.make_contiguous().sort_by_key(|j| wanted[&j.key()]);
}

/// The `jobs` for the light workers, without those already handed on to the
/// heavy ones. A light worker looked for each of them again in the cache on the
/// disk, for every thumbnail that came in.
fn not_waiting(jobs: Vec<Job>, heavy: &VecDeque<Job>) -> VecDeque<Job> {
    let waiting: HashSet<_> = heavy.iter().map(Job::key).collect();
    jobs.into_iter().filter(|j| !waiting.contains(&j.key())).collect()
}

/// Puts `job` among the heavy jobs by its place in the UI's order, so a tile
/// on screen handed over late still goes before the rows ahead.
fn place(heavy: &mut VecDeque<Job>, job: Job, wanted: &HashMap<Key, usize>) {
    let rank = |j: &Job| wanted.get(&j.key()).copied().unwrap_or(usize::MAX);
    let at = heavy.partition_point(|j| rank(j) <= rank(&job));
    heavy.insert(at, job);
}

fn finish(shared: &Shared, key: Key) {
    let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
    st.running.remove(&key);
}

/// Whether every thumbnail is made on one thread, for the screenshot tests
/// (ROSIER_SERIAL_THUMBS, devtools builds).
///
/// gpui packs images into its texture atlas in the order they arrive and
/// samples a scaled image's edges together with its neighbors there, so a
/// different arrival order shifts a few edge pixels.
fn serial() -> bool {
    #[cfg(feature = "devtools")]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("ROSIER_SERIAL_THUMBS").is_some())
    }
    #[cfg(not(feature = "devtools"))]
    false
}

/// Reads the job's file when it is on a hard disk, in turn with the other
/// workers, so that it is in memory when it is decoded. A thumbnail made of a
/// larger one needs no file.
///
/// Returns false when the screen moved on while it waited for its turn. The job
/// is then done with, and the rows on screen now need not wait for its read.
fn read_ahead(shared: &Shared, job: &Job) -> bool {
    if job.entry.kind != rosier_media::media::Kind::Image {
        return true;
    }
    let Some(line) = crate::disk::line_of(&job.entry.path) else { return true };
    if thumb::has_larger(&job.entry, job.side) {
        return true;
    }
    read_in_turn(shared, job, line, thumb::read_ahead)
}

fn read_in_turn(shared: &Shared, job: &Job, line: &crate::disk::Line, read: impl FnOnce(&Entry) -> u64) -> bool {
    let mut wanted = true;
    line.take_turn(|| {
        let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        wanted = st.wanted.contains_key(&job.key());
        if !wanted {
            // Under the same lock, so that it is started again if it is wanted
            // again from now on.
            st.running.remove(&job.key());
            return 0;
        }
        drop(st);
        read(&job.entry)
    });
    wanted
}

fn worker(shared: &Shared, tx: &async_channel::Sender<Done>, heavy: bool, k: usize) {
    while let Some(job) = next(shared, heavy, k) {
        let key = job.key();
        let done = |image: Option<Bgra>| {
            let image = match job.blur {
                Some(side) => image.map(|b| rosier_media::glass::blurred(&b, side, (b.width, b.height))),
                None => image,
            };
            Done { i: job.i, side: job.side, epoch: job.epoch, image }
        };
        if !heavy {
            if let Some(b) = thumb::cached(&job.entry, job.side) {
                finish(shared, key);
                if tx.send_blocking(done(Some(b))).is_err() {
                    return;
                }
                continue;
            }
            if thumb::is_heavy(&job.entry) && !serial() {
                // Hand slow formats to the heavy workers and move on.
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                st.running.remove(&key);
                if !st.heavy.iter().any(|j| j.key() == key) {
                    let State { heavy, wanted, .. } = &mut *st;
                    place(heavy, job, wanted);
                }
                drop(st);
                // All of them, as the one woken may be one that rests.
                shared.heavy_cv.notify_all();
                continue;
            }
        }
        if !read_ahead(shared, &job) {
            continue;
        }
        let image = if heavy
            && reads_whole(&job.entry)
            && rosier_media::picture::tiff_rows(&job.entry, crate::thumb::px(job.side)).is_none()
        {
            make_heavy(job.entry.size, || thumb::make_kept(&job.entry, job.side, job.keep).ok())
        } else {
            thumb::make_kept(&job.entry, job.side, job.keep).ok()
        };
        finish(shared, key);
        if tx.send_blocking(done(image)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::{Entries, nr, nrs};

    fn job(i: EntryIx) -> Job {
        let entry = Entry {
            id: i.row() as i64,
            path: format!("/p/{i}.png").into(),
            kind: rosier_media::media::Kind::Image,
            size: 0,
            mtime: 0,
            mtime_ns: 0,
        };
        Job { i, entry, side: 320, epoch: 1, keep: true, blur: None }
    }

    #[test]
    fn work_handed_to_the_heavy_workers_is_not_looked_for_again() {
        let heavy: VecDeque<Job> = [job(nr(2)), job(nr(4))].into();
        let light = not_waiting(nrs(0..6).map(job).collect(), &heavy);
        assert_eq!(light.iter().map(|j| j.i).collect::<Vec<_>>(), vec![0, 1, 3, 5]);
        // A new size of the same picture is other work.
        assert_eq!(not_waiting(vec![Job { side: 512, ..job(nr(2)) }], &heavy).len(), 1);
    }

    /// The workers may still be on files of the last list when the library is read again.
    #[test]
    fn work_of_an_earlier_list_is_other_work() {
        let list = || Entries::new(vec![job(nr(0)).entry]).numbers().next().unwrap();
        assert!(Job { epoch: 2, ..job(list()) }.key() != job(list()).key());
    }

    /// Each worker holds a sender, so the results end when the last one is
    /// gone.
    #[test]
    fn the_workers_end_with_the_pool() {
        let (pool, rx) = Pool::start(3);
        drop(pool);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !rx.is_closed() {
            assert!(std::time::Instant::now() < deadline, "a worker still waits");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// While memory comes before speed the workers past the first few leave the
    /// work to them, and take it again after.
    #[test]
    fn only_a_few_workers_take_work_while_memory_comes_first() {
        let (pool, _rx) = Pool::start(1);
        let shared = Shared {
            state: Mutex::new(State::default()),
            light_cv: Condvar::new(),
            heavy_cv: Condvar::new(),
            collects: std::sync::atomic::AtomicUsize::new(0),
        };
        drop(pool);
        let pool = Pool { shared: Arc::new(shared) };
        pool.set_few(true);
        pool.set_wanted(nrs(0..4).map(job).collect());
        std::thread::scope(|s| {
            let late = s.spawn(|| next(&pool.shared, false, FEW).unwrap().i);
            assert_eq!(next(&pool.shared, false, 0).unwrap().i, 0);
            assert_eq!(next(&pool.shared, false, FEW - 1).unwrap().i, 1);
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(!late.is_finished(), "it rests");
            pool.set_few(false);
            assert_eq!(late.join().unwrap(), 2);
        });
    }

    fn order(heavy: &VecDeque<Job>) -> Vec<EntryIx> {
        heavy.iter().map(|j| j.i).collect()
    }

    #[test]
    fn an_idle_worker_gives_back_the_memory_it_freed() {
        use std::sync::atomic::Ordering;
        let (pool, rx) = Pool::start(1);
        pool.set_wanted(vec![job(nr(1))]);
        // The file does not exist, so the job fails at once.
        let done = rx.recv_blocking().unwrap();
        assert!(done.image.is_none());
        std::thread::sleep(IDLE_COLLECT + std::time::Duration::from_secs(1));
        assert!(pool.shared.collects.load(Ordering::SeqCst) > 0, "no worker collected after sitting idle");
    }

    #[test]
    fn a_worker_woken_for_others_work_still_collects() {
        use std::sync::atomic::Ordering;
        // Every new list wakes the heavy workers too, though it holds no
        // work for them. They still count as idle from when they ran out.
        // The jobs are JPEGs, which the light worker keeps, so the heavy
        // workers only ever wake.
        let (pool, rx) = Pool::start(1);
        let until = std::time::Instant::now() + IDLE_COLLECT + std::time::Duration::from_millis(1500);
        let mut i = 0;
        while std::time::Instant::now() < until {
            let mut jpeg = job(nr(i));
            jpeg.entry.path = format!("/p/{i}.jpg").into();
            pool.set_wanted(vec![jpeg]);
            let _ = rx.recv_blocking();
            std::thread::sleep(std::time::Duration::from_millis(200));
            i += 1;
        }
        assert!(pool.shared.collects.load(Ordering::SeqCst) > 0, "workers woken every 200 ms never collected");
    }

    /// After a Page Down the workers that wait to read a hard disk leave the
    /// rows left behind unread, and those rows can be asked for again.
    #[test]
    fn a_tile_no_longer_wanted_is_not_read_from_a_hard_disk() {
        let (pool, _rx) = Pool::start(1);
        let line = crate::disk::Line::new();
        let start = |j: &Job| {
            let mut st = pool.shared.state.lock().unwrap();
            st.wanted = [(j.key(), 0)].into();
            st.running.insert(j.key());
        };
        let (left, stays) = (job(nr(1)), job(nr(2)));
        start(&left);
        start(&stays);
        assert!(!read_in_turn(&pool.shared, &left, &line, |_| panic!("read")));
        let mut read = 0;
        assert!(read_in_turn(&pool.shared, &stays, &line, |e| {
            read += e.id;
            1
        }));
        assert_eq!(read, 2);
        let running = &pool.shared.state.lock().unwrap().running;
        assert!(!running.contains(&left.key()) && running.contains(&stays.key()));
    }

    /// A PDF book is read whole when it opens, so its tile waits for room in
    /// the budget as a picture's does. 28 workers each holding a PDF of a few
    /// hundred MB took gigabytes.
    #[test]
    fn a_pdf_books_tile_waits_for_room_in_the_budget() {
        let mut e = job(nr(0)).entry;
        e.path = "/p/scan.pdf".into();
        e.kind = rosier_media::media::Kind::Book;
        assert!(reads_whole(&e), "a PDF book");
        e.path = "/p/comic.cbz".into();
        assert!(!reads_whole(&e), "a ZIP reads a page at a time");
        e.path = "/p/a.png".into();
        e.kind = rosier_media::media::Kind::Image;
        assert!(reads_whole(&e));
    }

    #[test]
    fn heavy_workers_hold_no_more_file_bytes_than_the_budget() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static HELD: AtomicU64 = AtomicU64::new(0);
        static MOST: AtomicU64 = AtomicU64::new(0);
        let size = 100 << 20;
        std::thread::scope(|s| {
            for _ in 0..12 {
                s.spawn(move || {
                    make_heavy(size, || {
                        let now = HELD.fetch_add(size, Ordering::SeqCst) + size;
                        MOST.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        HELD.fetch_sub(size, Ordering::SeqCst);
                    });
                });
            }
        });
        let most = MOST.load(Ordering::SeqCst);
        assert!(most <= READ_BUDGET && most >= 2 * size, "{} MB at once", most >> 20);
    }

    #[test]
    fn heavy_work_follows_the_order_the_screen_wants() {
        let wanted = |is: &[usize]| is.iter().enumerate().map(|(rank, &i)| (job(nr(i)).key(), rank)).collect();
        // The rows ahead of the old page wait. A Page Down wants 7 and 8 on
        // screen first, then 2 of the old ones, and no longer 1.
        let mut heavy: VecDeque<Job> = [nr(1), nr(2)].map(job).into();
        let now = wanted(&[7, 8, 2]);
        rerank(&mut heavy, &now);
        assert_eq!(order(&heavy), [2]);
        place(&mut heavy, job(nr(8)), &now);
        place(&mut heavy, job(nr(7)), &now);
        assert_eq!(order(&heavy), [7, 8, 2], "tiles on screen handed over late still go first");
    }

    #[test]
    fn a_page_of_pngs_gets_as_many_workers_as_jpegs() {
        assert_eq!(super::heavy_workers(12), 12);
        assert_eq!(super::heavy_workers(28), 28);
        assert_eq!(super::heavy_workers(2), 4, "never fewer than four");
    }
}

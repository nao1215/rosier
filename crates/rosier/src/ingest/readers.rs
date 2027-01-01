//! What is read from the library's files in the background: how long videos
//! are, when pictures were taken and their shapes, and how many pages books
//! have.

use crate::both::Queues;
use crate::entries::EntryIx;
use crate::jobs;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::time::{Duration, Instant};

use gpui::Context;

use super::sources::name_in_log;
use crate::app::Rosier;
use crate::filters::Kinds;
use crate::home::Home;
use crate::library::{Library, ListOf, SortBy};
use crate::pictures::Pictures;
use crate::prefs::Settings;
use crate::private_mode::PrivateMode;
use crate::record::Record;
use crate::{db, thumb};
use rosier_media::media::{Entry, Kind, Version};

/// Videos whose length is read at once (each in a helper process).
const PROBE_WORKERS: usize = 3;
/// How long lengths that arrive are gathered before one save and redraw.
#[cfg(not(test))]
const PROBE_BATCH: Duration = Duration::from_millis(200);
/// The pause before a video whose length could not be read is tried again.
const PROBE_RETRY: Duration = Duration::from_secs(1);
/// Books whose pages are counted before one save and redraw.
const PAGES_BATCH: usize = 8;

/// Reads a video's length with `probe`, and when that fails, once more after
/// `pause`.
///
/// A failure can be temporary, when the file is still being written or a busy
/// machine ran past the read's deadline. A video that fails twice is left
/// without a length until its file changes.
fn probe_with_retry(probe: impl Fn() -> Option<f64>, pause: impl FnOnce()) -> Option<f64> {
    probe().or_else(|| {
        pause();
        probe()
    })
}

/// Lets the thumbnails being made read their files first, when `path` is on a
/// hard disk.
///
/// It gives its thread back while it waits. On a computer with two cores the
/// stars and favorites are written on one of the same threads.
async fn after_the_thumbnails(path: &std::path::Path) {
    if let Some(line) = crate::disk::line_of(path) {
        line.when_free().await;
    }
}

/// Reads a value from each file of `batch` (off the UI thread) and keeps it in
/// the library database in one transaction. Returns the files with what was
/// read.
///
/// A value is kept only while the item is still the file read. The background
/// readers of dates taken and picture sizes use this.
async fn read_and_keep<T>(
    db_path: &std::path::Path,
    batch: Vec<Entry>,
    read: impl Fn(&Entry) -> T,
    keep: impl Fn(&rusqlite::Connection, &Entry, &T) -> anyhow::Result<bool>,
) -> Vec<(Entry, T)> {
    let mut values: Vec<(Entry, T)> = Vec::with_capacity(batch.len());
    for e in batch {
        after_the_thumbnails(&e.path).await;
        let v = read(&e);
        values.push((e, v));
    }
    keep_values(db_path, &values, keep);
    values
}

/// `read_and_keep`, off the UI thread.
async fn read_and_keep_off<T: Send + 'static>(
    cx: &gpui::AsyncApp,
    db_path: &std::path::Path,
    batch: Vec<Entry>,
    read: impl Fn(&Entry) -> T + Send + Sync + 'static,
    keep: impl Fn(&rusqlite::Connection, &Entry, &T) -> anyhow::Result<bool> + Send + Sync + 'static,
) -> Vec<(Entry, T)> {
    let db_path = db_path.to_path_buf();
    cx.background_executor().spawn(async move { read_and_keep(&db_path, batch, read, keep).await }).await
}

/// Keeps `values` with `keep`, one transaction for all.
fn keep_values<T>(
    db_path: &std::path::Path,
    values: &[(Entry, T)],
    keep: impl Fn(&rusqlite::Connection, &Entry, &T) -> anyhow::Result<bool>,
) {
    // The lock to write comes first, so that nothing is deleted between what
    // `keep` looks at and what it writes. Without it (another program keeps the
    // database busy) nothing is kept, and it is read again another time.
    if let Ok(conn) = db::open(db_path)
        && conn.execute_batch("BEGIN IMMEDIATE").is_ok()
    {
        // A file only looked at has no row to keep it in.
        for (e, v) in values.iter().filter(|(e, _)| crate::library::kept(e.id)) {
            let _ = keep(&conn, e, v);
        }
        let _ = conn.execute_batch("COMMIT");
    }
}

/// Reads the prompts of `batch` for the search, and keeps those of `keep`.
///
/// One of a file that could not be opened is None. None is kept once `wanted` is false: they were deleted
/// or are being, and a quit does not wait for this.
async fn prompts_of(
    db_path: &std::path::Path,
    batch: Vec<Entry>,
    keep: &std::collections::HashSet<i64>,
    wanted: impl Fn() -> bool,
) -> Vec<(Entry, Option<String>)> {
    read_and_keep(
        db_path,
        batch,
        |e| (!not_here(e)).then(|| crate::prompts::searched(&e.path)).flatten(),
        |conn, e, text| match text {
            Some(text) if keep.contains(&e.id) && wanted() => db::set_prompt_if_unchanged(conn, e, text),
            _ => Ok(false),
        },
    )
    .await
}

/// What `read` tells of the picture `e`, or `none` where it says nothing. None when
/// the file cannot be opened, which tells nothing about it, or is `not_here`.
fn told<T>(e: &Entry, read: impl FnOnce() -> Option<T>, none: T) -> Option<T> {
    if not_here(e) {
        return None;
    }
    read().or_else(|| std::fs::File::open(&e.path).is_ok().then_some(none))
}

/// Whether `e` would have to be fetched from the internet first. The readers here go through
/// the whole library, and would have all of a OneDrive folder downloaded.
fn not_here(e: &Entry) -> bool {
    #[cfg(test)]
    if ONLINE.with_borrow(|online| online.contains(&e.path)) {
        return true;
    }
    rosier_media::files::only_online(&e.path)
}

// What `not_here` says is only online, for the tests.
#[cfg(test)]
std::thread_local! { static ONLINE: std::cell::RefCell<Vec<std::path::PathBuf>> = const { std::cell::RefCell::new(Vec::new()) }; }

/// What is under way of the reading here, and what of it failed.
pub(super) struct Readers {
    /// Lengths of videos are being read, dates taken, shapes, and counts of
    /// pages.
    pub(super) lengths: bool,
    pub(super) taken: bool,
    pub(super) shapes: bool,
    pub(super) pages: bool,
    /// How many pictures are still to be looked in for a prompt, while prompts
    /// are read or deleted, one of these at a time.
    pub(super) prompts: Option<usize>,
    /// The prompts kept in the database were read, or are being.
    prompts_loaded: bool,
    /// The prompts kept in the database are to be deleted.
    prompts_to_forget: bool,
    /// Goes up each time the search in prompts is turned off, so that a read
    /// under way then gives nothing and writes nothing.
    prompts_turn: Arc<AtomicU32>,
    /// How many files' shapes are still to be read for the orientation filter.
    pub(super) sizes: Option<usize>,
    /// The kind of file they are read of, and what stops the reading.
    size_reader: Option<(Kinds, Arc<AtomicBool>)>,
    /// When the files were last listed as shapes came in, and how long to wait
    /// with the next time.
    sizes_listed: Option<(Instant, Duration)>,
    pub(super) failed: Failed,
}

impl Default for Readers {
    fn default() -> Self {
        Readers {
            lengths: false,
            taken: false,
            shapes: false,
            pages: false,
            prompts: None,
            prompts_loaded: false,
            // Unless the setting is on (see `read_prompts`). A start with it off
            // finishes a deletion that the last one did not get to.
            prompts_to_forget: true,
            prompts_turn: Default::default(),
            sizes: None,
            size_reader: None,
            sizes_listed: None,
            failed: Failed::default(),
        }
    }
}

/// What is read of a file that can fail for good.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Part {
    Length,
    Pages,
    Size,
}

/// The files something could not be read of, so that they are not tried over
/// and over.
#[derive(Default)]
pub(super) struct Failed {
    /// Those that could not be opened, as with their drive out.
    away: HashSet<i64>,
    /// Those that opened and did not say it, as they were then.
    broken: HashMap<(Part, i64), Version>,
}

impl Failed {
    /// `part` of `e` could not be read. It is tried again once the file
    /// changes, or if it was `away`, once the library is read again.
    fn note(&mut self, part: Part, e: &Entry, away: bool) {
        if away {
            self.away.insert(e.id);
        } else {
            self.broken.insert((part, e.id), e.version());
        }
    }

    /// Whether `part` of `e` is still to be read.
    fn to_read(&self, part: Part, e: &Entry) -> bool {
        !self.is_away(e) && self.broken.get(&(part, e.id)).is_none_or(|v| !v.same_as(e.version()))
    }

    fn is_away(&self, e: &Entry) -> bool {
        self.away.contains(&e.id)
    }

    /// Has those that were away tried again. Returns whether there were any.
    pub(super) fn try_away_again(&mut self) -> bool {
        !std::mem::take(&mut self.away).is_empty()
    }
}

impl crate::app::Ingest {
    /// How many pictures are still to be looked in for a prompt, while that is done.
    pub(crate) fn prompts_left(&self) -> Option<usize> {
        self.reading.prompts
    }

    /// How many shapes are still to be read for the orientation filter, while that is done.
    pub(crate) fn sizes_left(&self) -> Option<usize> {
        self.reading.sizes
    }

    /// Has the files that were away read again. Returns whether there were any.
    pub(crate) fn try_away_again(&mut self) -> bool {
        self.reading.failed.try_away_again()
    }

    /// What is being read, for the E2E tests.
    #[cfg(feature = "devtools")]
    pub(crate) fn busy_with(&self, reads_library: bool) -> impl Iterator<Item = (bool, &'static str)> {
        [(self.is_reading(reads_library), "indexing")].into_iter().chain(self.reads_files())
    }

    /// What is being read from the files.
    #[cfg(any(test, feature = "devtools"))]
    fn reads_files(&self) -> [(bool, &'static str); 6] {
        let r = &self.reading;
        [
            (self.looks_at_drops(), "what was dropped"),
            (r.lengths, "video lengths"),
            (r.taken, "dates taken"),
            (r.prompts.is_some(), "prompts"),
            (r.shapes, "picture sizes"),
            (r.pages, "book pages"),
        ]
    }

    #[cfg(test)]
    pub(crate) fn reads(&self, what: &str) -> bool {
        self.reads_files().iter().any(|(on, name)| *on && *name == what)
    }

    /// Whether the length of the video `e` is still to be read.
    #[cfg(test)]
    pub(crate) fn wants_length(&self, e: &Entry) -> bool {
        self.reading.failed.to_read(Part::Length, e)
    }
}

fn away(e: &Entry) -> bool {
    std::fs::File::open(&e.path).is_err()
}

/// When the grid, sorted by date taken or with bursts, is listed again as the dates come.
///
/// It is at once, then at most twice a second, and the rest at the end. Every 256 dates, a
/// large folder being read sorted the whole library hundreds of times.
#[derive(Default)]
struct Relist {
    /// Dates came since it was listed.
    due: bool,
    last: Option<Instant>,
}

impl Relist {
    const EVERY: Duration = Duration::from_millis(500);

    /// Whether it is to be listed at `now`, which then counts as done.
    fn now(&mut self, now: Instant) -> bool {
        let list = self.due && self.last.is_none_or(|t| now.duration_since(t) >= Self::EVERY);
        if list {
            *self = Relist { due: false, last: Some(now) };
        }
        list
    }
}

impl crate::ingest::Ingest {
    /// The pictures to look in for a prompt. One that could not be opened waits
    /// until the library is read again.
    fn prompts_to_read(&self, lib: &Library) -> Vec<Entry> {
        let mut todo = lib.unread(crate::library::Unread::Prompt);
        todo.retain(|e| !self.reading.failed.is_away(e));
        todo
    }
}

impl crate::ingest::Ingest {
    /// Reads, in the background, the length of every video that does not
    /// have one yet, for the tiles.
    pub(crate) fn probe_durations(&mut self, lib: &Library, home: &Home, cx: &mut Context<Rosier>) {
        if self.reading.lengths {
            log::info!("lengths: a read is under way, the rest wait for it");
            return;
        }
        let todo: Vec<Entry> = lib
            .unread(crate::library::Unread::Length)
            .into_iter()
            .filter(|e| self.reading.failed.to_read(Part::Length, e))
            .collect();
        if todo.is_empty() {
            return;
        }
        log::info!("lengths: reading {} video(s)", todo.len());
        self.reading.lengths = true;
        let path = home.db().to_path_buf();
        let queue = Arc::new(std::sync::Mutex::new(todo.into_iter().collect::<std::collections::VecDeque<_>>()));
        let (one_tx, one_rx) = async_channel::unbounded::<(Entry, Result<f64, bool>)>();
        // A few at a time: each waits mostly on its helper process. Fewer
        // than the thumbnail workers, which the screen waits for.
        for _ in 0..PROBE_WORKERS {
            let queue = queue.clone();
            let one_tx = one_tx.clone();
            cx.background_executor()
                .spawn(async move {
                    // libmpv is loaded only once there are videos to measure,
                    // and here: loading it takes the main thread tens of ms.
                    if !rosier_media::mpv::can_load() {
                        return;
                    }
                    loop {
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                        let Some(e) = next else { return };
                        if not_here(&e) {
                            if one_tx.send((e, Err(true))).await.is_err() {
                                return;
                            }
                            continue;
                        }
                        after_the_thumbnails(&e.path).await;
                        let d = probe_with_retry(
                            || {
                                rosier_media::mpv::probe_duration(&e.path)
                                    .inspect_err(|err| {
                                        log::warn!("could not read the length of {}: {err:#}", e.path.display());
                                    })
                                    .ok()
                            },
                            || std::thread::sleep(PROBE_RETRY),
                        )
                        .ok_or_else(|| away(&e));
                        if one_tx.send((e, d)).await.is_err() {
                            return;
                        }
                    }
                })
                .detach();
        }
        drop(one_tx);
        // Saved and shown in batches: one transaction and one redraw for
        // what arrived in the last moment, not one per video.
        let (tx, rx) = async_channel::unbounded::<Vec<(Entry, Result<f64, bool>)>>();
        #[cfg(not(test))]
        let timer = cx.background_executor().clone();
        cx.background_executor()
            .spawn(async move {
                let conn = db::open(&path).ok();
                while let Ok(first) = one_rx.recv().await {
                    // Tests run on a clock that only moves when told to.
                    #[cfg(not(test))]
                    timer.timer(PROBE_BATCH).await;
                    let mut batch = vec![first];
                    while let Ok(more) = one_rx.try_recv() {
                        batch.push(more);
                    }
                    if let Some(c) = &conn {
                        let _ = c.execute_batch("BEGIN");
                        for (e, d) in batch.iter().filter(|(e, _)| crate::library::kept(e.id)) {
                            if let Ok(d) = d {
                                let _ = db::set_duration_if_unchanged(c, e, *d);
                            }
                        }
                        let _ = c.execute_batch("COMMIT");
                    }
                    if tx.send(batch).await.is_err() {
                        return;
                    }
                }
            })
            .detach();
        jobs::steps(cx, async move |this, cx| {
            while let Ok(batch) = rx.recv().await {
                let alive = this
                    .update(cx, |this, cx| {
                        this.base.ingest.apply_probes(&mut this.base.lib, this.base.record.private(), batch, cx);
                    })
                    .is_ok();
                if !alive {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.base.ingest.reading.lengths = false;
                // Files that arrived while reading get their turn (libmpv
                // is loaded by now, or known to be missing).
                if rosier_media::mpv::can_load() {
                    this.base.ingest.probe_durations(&this.base.lib, &this.base.home, cx);
                }
            });
        });
    }

    /// Takes in the lengths read for `batch` (each video as it was when its
    /// read began), or where reading failed, whether it is away.
    pub(crate) fn apply_probes(
        &mut self,
        lib: &mut Library,
        private: &PrivateMode,
        batch: Vec<(Entry, Result<f64, bool>)>,
        cx: &mut Context<Rosier>,
    ) {
        for (e, d) in batch {
            // Replaced while it was read (a copy heard of half written):
            // the answer is for the old file. The new one is read in turn.
            if lib.unchanged_with_id(&e).is_none() {
                log::info!("lengths: {} changed while read, answer {d:?} left out", name_in_log(private, lib, &e.path));
                continue;
            }
            log::info!("lengths: {} is {d:?}", name_in_log(private, lib, &e.path));
            match d {
                Ok(d) => lib.set_duration(e.id, d),
                Err(away) => self.reading.failed.note(Part::Length, &e, away),
            }
        }
        cx.notify();
    }

    /// Reads, in the background, when each picture not seen before was
    /// taken, a batch at a time, and keeps it in the database. Sorting by
    /// date taken picks the dates up as they come.
    pub(crate) fn read_taken(&mut self, lib: &Library, home: &Home, cx: &mut Context<Rosier>) {
        if self.reading.taken {
            return;
        }
        let mut todo = lib.unread(crate::library::Unread::Taken);
        todo.retain(|e| !self.reading.failed.is_away(e));
        if todo.is_empty() {
            return;
        }
        self.reading.taken = true;
        let path = home.db().to_path_buf();
        jobs::steps(cx, async move |this, cx| {
            let mut relist = Relist::default();
            for batch in todo.chunks(256).map(<[Entry]>::to_vec) {
                let read = read_and_keep_off(
                    cx,
                    &path,
                    batch,
                    |e| told(e, || rosier_media::camera::taken(&e.path), 0),
                    |conn, e, at| at.map_or(Ok(false), |at| db::set_taken_if_unchanged(conn, e, at)),
                )
                .await;
                let alive = this
                    .update(cx, |this, cx| {
                        // Read from the file as it was: a scan that found it
                        // edited since has the date read again.
                        for (e, at) in read {
                            // Written over since, it is read again as it is now.
                            if this.base.lib.unchanged_with_id(&e).is_none() {
                                continue;
                            }
                            let Some(at) = at else {
                                this.base.ingest.reading.failed.away.insert(e.id);
                                continue;
                            };
                            this.base.lib.learned.learn_taken(e.id, at);
                            // One without a date changes nothing.
                            relist.due |= at != 0;
                        }
                        if relist.now(Instant::now()) {
                            this.queues().list_by_dates(cx);
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.base.ingest.reading.taken = false;
                if relist.due {
                    this.queues().list_by_dates(cx);
                    cx.notify();
                }
                // Files that arrived while reading get their turn.
                this.base.ingest.read_taken(&this.base.lib, &this.base.home, cx);
            });
        });
    }

    /// Deletes the prompts kept, then goes on with what `read_prompts` has to
    /// do.
    fn forget_prompts(&mut self, home: &Home, cx: &mut Context<Rosier>) {
        self.reading.prompts = Some(0);
        self.reading.prompts_to_forget = false;
        let path = home.db().to_path_buf();
        jobs::run(cx, async move { db::forget_prompts(&db::open(&path)?) }, move |this, gone, cx| {
            this.base.ingest.reading.prompts = None;
            match gone {
                Ok(()) => this.queues().read_prompts(cx),
                // Tried again the next time this is called, or at quit.
                Err(e) => {
                    log::warn!("deleting the prompts kept: {e:#}");
                    this.base.ingest.reading.prompts_to_forget = true;
                }
            }
            cx.notify();
        });
    }

    /// Has the writer that quitting waits for delete the prompts, in case the
    /// background did not get to it.
    pub(crate) fn forget_prompts_at_quit(&self, settings: &Settings, record: &Record) {
        let turned_off = self.reading.prompts_turn.load(Relaxed) > 0;
        if (turned_off || self.reading.prompts_to_forget) && self.loaded && !settings.search_prompts {
            record.forget_prompts();
        }
    }

    /// Counts in the background the pages of books on screen whose tiles do not
    /// know them yet, and keeps the counts in the library database outside
    /// private mode.
    ///
    /// The archive's directory says it, except for a book inside a book, which
    /// may have to be read whole.
    pub(crate) fn count_pages(
        &mut self,
        lib: &Library,
        private: &PrivateMode,
        pictures: &Pictures,
        home: &Home,
        cx: &mut Context<Rosier>,
    ) {
        if self.reading.pages {
            return;
        }
        let mut on_screen: Vec<EntryIx> = pictures.grid().visible.iter().copied().collect();
        on_screen.sort_unstable();
        let todo: Vec<Entry> = on_screen
            .into_iter()
            .filter(|&i| lib.watch_of(i).duration.is_none())
            .filter_map(|i| lib.entries().get(i))
            .filter(|e| e.kind == Kind::Book && self.reading.failed.to_read(Part::Pages, e))
            .take(PAGES_BATCH)
            .cloned()
            .collect();
        if todo.is_empty() {
            return;
        }
        self.reading.pages = true;
        let path = home.db().to_path_buf();
        let keep = !private.on();
        jobs::steps(cx, async move |this, cx| {
            let counted = read_and_keep_off(
                cx,
                &path,
                todo,
                |e| rosier_media::book::pages(&e.path).map(|pages| pages.len()).map_err(|_| away(e)),
                move |conn, e, n| match n {
                    Ok(n) if keep => db::set_duration_if_unchanged(conn, e, *n as f64),
                    _ => Ok(false),
                },
            )
            .await;
            let _ = this.update(cx, |this, cx| {
                this.base.ingest.reading.pages = false;
                for (e, n) in counted {
                    // Counted in the file as it was: a scan that found it
                    // edited since has it counted again.
                    if this.base.lib.unchanged_with_id(&e).is_none() {
                        continue;
                    }
                    match n {
                        Ok(n) => this.base.lib.set_duration(e.id, n as f64),
                        Err(away) => this.base.ingest.reading.failed.note(Part::Pages, &e, away),
                    }
                }
                // The next books on screen are counted after the redraw.
                cx.notify();
            });
        });
    }
}

impl crate::ingest::Ingest {
    /// Reads the prompts for the search, once something is searched for with
    /// the setting on. A start of rosier waits for none of it.
    ///
    /// Those kept in the database come first, then those of pictures not looked
    /// in yet, a batch at a time. The matches show as they come. With the
    /// setting off it deletes those kept, if that is still to be done. Only one
    /// of these runs at a time, and it calls this again at its end.
    pub(crate) fn read_prompts(
        &mut self,
        lib: &Library,
        settings: &Settings,
        private: &PrivateMode,
        home: &Home,
        wanted: Wanted,
        cx: &mut Context<Rosier>,
    ) {
        if self.reading.prompts.is_some() || !self.loaded {
            return;
        }
        let on = settings.search_prompts;
        // Turned off and on again, those kept from before go first.
        if self.reading.prompts_to_forget && (!on || self.reading.prompts_turn.load(Relaxed) > 0) {
            return self.forget_prompts(home, cx);
        }
        if !on || !wanted.prompts {
            return;
        }
        let load = !std::mem::replace(&mut self.reading.prompts_loaded, true);
        // Those kept are taken first, and leave fewer to look in.
        let mut todo = if load { Vec::new() } else { self.prompts_to_read(lib) };
        if !load && todo.is_empty() {
            return;
        }
        self.reading.prompts = Some(0);
        // What was searched for in private mode is kept nowhere, nor after it.
        let origin = private.origin();
        let turn = self.reading.prompts_turn.load(Relaxed);
        let turns = self.reading.prompts_turn.clone();
        let path = home.db().to_path_buf();
        jobs::steps(cx, async move |this, cx| {
            if load {
                let path = path.clone();
                let kept = cx.background_executor().spawn(async move { db::prompts(&db::open(&path)?) }).await;
                todo = this
                    .update(cx, |this, cx| {
                        if this.base.ingest.reading.prompts_turn.load(Relaxed) != turn {
                            return Vec::new();
                        }
                        this.base.lib.take_prompts(kept.unwrap_or_default());
                        this.queues().show_prompts_found(cx);
                        this.base.ingest.prompts_to_read(&this.base.lib)
                    })
                    .unwrap_or_default();
            }
            // As often as the dates taken are put in order.
            const EVERY: Duration = Duration::from_millis(500);
            let mut left = todo.len();
            let mut shown = Instant::now();
            for batch in todo.chunks(256) {
                let asked = this.update(cx, |this, cx| {
                    this.base.ingest.reading.prompts = Some(left);
                    cx.notify();
                    // In private mode nothing is kept, nor of a folder added
                    // in it.
                    let mode = this.base.record.private();
                    let keep = |e: &Entry| mode.leaves(origin, false, &this.base.lib, &e.path).is_some();
                    (this.base.ingest.reading.prompts_turn.load(Relaxed) == turn)
                        .then(|| batch.iter().filter(|e| keep(e)).map(|e| e.id).collect())
                });
                let Ok(Some(keep)) = asked else { break };
                let keep: std::collections::HashSet<i64> = keep;
                let (path, batch, turns) = (path.clone(), batch.to_vec(), turns.clone());
                left -= batch.len();
                let read = cx
                    .background_executor()
                    .spawn(async move { prompts_of(&path, batch, &keep, || turns.load(Relaxed) == turn).await })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.base.ingest.reading.prompts_turn.load(Relaxed) != turn {
                        return;
                    }
                    for (e, text) in read {
                        if this.base.lib.unchanged_with_id(&e).is_none() {
                            continue;
                        }
                        match text {
                            Some(text) => this.base.lib.learned.learn_prompt(e.id, text),
                            None => _ = this.base.ingest.reading.failed.away.insert(e.id),
                        }
                    }
                    if shown.elapsed() >= EVERY {
                        this.queues().show_prompts_found(cx);
                        shown = Instant::now();
                    }
                });
            }
            let _ = this.update(cx, |this, cx| {
                this.base.ingest.reading.prompts = None;
                this.queues().show_prompts_found(cx);
                // Files that arrived while reading get their turn, or the
                // deletion that waited for this.
                this.queues().read_prompts(cx);
            });
        });
    }

    /// Reads in the background the width and height of the pictures not
    /// measured yet, a batch at a time.
    ///
    /// It does so only while the grid is justified, so the square grid's index
    /// never waits on it. Each batch packs the rows again.
    pub(crate) fn read_shapes(&mut self, lib: &Library, home: &Home, wanted: Wanted, cx: &mut Context<Rosier>) {
        if self.reading.shapes || !wanted.shapes() {
            return;
        }
        let mut todo = lib.unread(crate::library::Unread::Shape);
        todo.retain(|e| !self.reading.failed.is_away(e));
        if todo.is_empty() {
            self.read_sizes(lib, home, wanted, cx);
            return;
        }
        self.reading.shapes = true;
        let path = home.db().to_path_buf();
        jobs::steps(cx, async move |this, cx| {
            // Packing 200,000 tiles again after every batch kept the UI
            // thread busy enough to double the time to the first screen:
            // at most twice a second, and once at the end.
            let batches = todo.len().div_ceil(512);
            let mut packed = Instant::now();
            let mut owed = false;
            for (n, batch) in todo.chunks(512).map(<[Entry]>::to_vec).enumerate() {
                let last = n + 1 == batches;
                let read = read_and_keep_off(
                    cx,
                    &path,
                    batch,
                    |e| told(e, || rosier_media::picture::header_shape(e), (0, 0)),
                    |conn, e, wh| wh.map_or(Ok(false), |wh| db::set_shape_if_unchanged(conn, e, wh)),
                )
                .await;
                let go_on = this
                    .update(cx, |this, cx| {
                        let mut moved = false;
                        for (e, wh) in read {
                            if this.base.lib.unchanged_with_id(&e).is_none() {
                                continue;
                            }
                            let Some(wh) = wh else {
                                this.base.ingest.reading.failed.away.insert(e.id);
                                continue;
                            };
                            // A thumbnail may have told it meanwhile.
                            moved |= this.base.lib.learned.learn_size(&e, wh);
                        }
                        this.queues().list_sizes(false, cx);
                        // Packed again only when a tile changes shape: a
                        // batch of squares, or of headers that said
                        // nothing, leaves the rows as they are.
                        owed |= moved;
                        if owed
                            && this.browser.grid.is_justified()
                            && (last || packed.elapsed() >= Duration::from_millis(500))
                        {
                            this.browser.grid.pack_for_shapes();
                            owed = false;
                            packed = Instant::now();
                            cx.notify();
                        }
                        this.queues().wanted().shapes()
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.base.ingest.reading.shapes = false;
                this.queues().list_sizes(true, cx);
                // Files that arrived while reading get their turn.
                this.queues().read_shapes(cx);
            });
        });
    }

    /// Reads, for the orientation filter, the shape of the files it could let
    /// through that no header told it of, videos and books among them. It is
    /// kept, so each is read once.
    ///
    /// Threads of its own do it. Opening a file can take seconds, and what is
    /// saved as rosier quits waits for the shared ones.
    pub(crate) fn read_sizes(&mut self, lib: &Library, home: &Home, wanted: Wanted, cx: &mut Context<Rosier>) {
        // Another filter asks for other files.
        if let Some((kinds, stop)) = &self.reading.size_reader {
            if wanted.sizes_of == Some(*kinds) {
                return;
            }
            stop.store(true, Relaxed);
            self.reading.size_reader = None;
            self.reading.sizes = None;
        }
        let Some(kinds) = wanted.sizes_of else { return };
        let mut todo = lib.unread(crate::library::Unread::Size(kinds));
        todo.retain(|e| self.reading.failed.to_read(Part::Size, e));
        if todo.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.reading.size_reader = Some((kinds, stop.clone()));
        let mut left = todo.len();
        self.reading.sizes = Some(left);
        let queue = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(todo)));
        // What could not be read says whether the file is away.
        let (tx, rx) = async_channel::unbounded::<(Entry, Result<(u32, u32), bool>)>();
        for _ in 0..PROBE_WORKERS {
            let (queue, tx, stop) = (queue.clone(), tx.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Relaxed) {
                    let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    let Some(e) = next else { return };
                    let wh = if not_here(&e) { Err(true) } else { thumb::decoded_shape(&e).map_err(|_| away(&e)) };
                    if tx.send_blocking((e, wh)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tx);
        let path = home.db().to_path_buf();
        jobs::steps(cx, async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let mut values = vec![first];
                while values.len() < 256
                    && let Ok(more) = rx.try_recv()
                {
                    values.push(more);
                }
                left -= values.len();
                let path = path.clone();
                let values = cx
                    .background_executor()
                    .spawn(async move {
                        keep_values(&path, &values, |conn, e, wh: &Result<(u32, u32), bool>| {
                            wh.map_or(Ok(false), |wh| db::set_shape_if_unchanged(conn, e, wh))
                        });
                        values
                    })
                    .await;
                let go_on = this.update(cx, |this, cx| {
                    let mut moved = false;
                    for (e, wh) in values {
                        // Written over since, it is read again as it is now.
                        if this.base.lib.unchanged_with_id(&e).is_none() {
                            continue;
                        }
                        match wh {
                            Ok(wh) => moved |= this.base.lib.learned.learn_size(&e, wh),
                            Err(away) => this.base.ingest.reading.failed.note(Part::Size, &e, away),
                        }
                    }
                    if stop.load(Relaxed) {
                        // The grid was laid out before these came.
                        if moved && this.browser.grid.is_justified() {
                            this.browser.grid.pack_for_shapes();
                            cx.notify();
                        }
                        this.queues().list_sizes_left(cx);
                        return false;
                    }
                    this.base.ingest.reading.sizes = Some(left);
                    this.queues().list_sizes(false, cx);
                    cx.notify();
                    true
                });
                if !go_on.unwrap_or(false) {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if stop.load(Relaxed) {
                    return;
                }
                this.base.ingest.reading.size_reader = None;
                this.base.ingest.reading.sizes = None;
                this.queues().list_sizes(true, cx);
                // Files that arrived while reading get their turn.
                this.queues().read_shapes(cx);
            });
        });
    }
}

/// What the lists need to know of the files, that of the grid and those the panes were opened from.
#[derive(Clone, Copy)]
pub(crate) struct Wanted {
    /// One of them is of a search, which may look in prompts.
    prompts: bool,
    justified: bool,
    /// Which files those are of that let through only some shapes.
    sizes_of: Option<Kinds>,
}

impl Wanted {
    fn by<'a>(lists: impl Iterator<Item = &'a ListOf>, justified: bool) -> Self {
        let mut wanted = Self { prompts: false, justified, sizes_of: None };
        for list in lists {
            wanted.prompts |= !list.query.is_empty();
            if list.sifts_shapes() {
                wanted.sizes_of = Some(wanted.sizes_of.unwrap_or_default().and(list.kind));
            }
        }
        wanted
    }

    fn shapes(self) -> bool {
        self.justified || self.sizes_of.is_some()
    }
}

impl Queues<'_> {
    /// What the lists need. Those opened in private mode count only while that lasts, as what is
    /// read after it is saved.
    pub(crate) fn wanted(&self) -> Wanted {
        let private = self.base.record.private().on();
        let opened = self.viewer.panes.all().filter(|p| private || !p.private_list).filter_map(|p| p.list());
        Wanted::by(std::iter::once(self.browser.listing()).chain(opened), self.browser.grid.is_justified())
    }

    /// Reads the prompts that the searches need (see `Ingest::read_prompts`).
    pub(crate) fn read_prompts(&mut self, cx: &mut Context<Rosier>) {
        let wanted = self.wanted();
        self.base.ingest.read_prompts(
            &self.base.lib,
            &self.base.settings,
            self.base.record.private(),
            &self.base.home,
            wanted,
            cx,
        );
    }

    /// Reads the shapes that the grid and the filters need (see `Ingest::read_shapes`).
    pub(crate) fn read_shapes(&mut self, cx: &mut Context<Rosier>) {
        let wanted = self.wanted();
        self.base.ingest.read_shapes(&self.base.lib, &self.base.home, wanted, cx);
        self.list_sizes_left(cx);
    }

    /// The same once the filters changed (see `Ingest::read_sizes`).
    pub(crate) fn read_sizes(&mut self, cx: &mut Context<Rosier>) {
        let wanted = self.wanted();
        self.base.ingest.read_sizes(&self.base.lib, &self.base.home, wanted, cx);
        self.list_sizes_left(cx);
    }

    /// Lists again for the shapes that came last, unless a read under way does so at its end. The
    /// one that brought them may have been stopped for other files.
    fn list_sizes_left(&mut self, cx: &mut Context<Rosier>) {
        let reading = &self.base.ingest.reading;
        if !reading.shapes && reading.size_reader.is_none() && self.base.lib.learned.has_new_shapes() {
            self.list_sizes(true, cx);
        }
    }

    /// Whether the grid or a pane goes through a list that is `such`.
    fn any_list(&self, such: impl Fn(&ListOf) -> bool) -> bool {
        such(self.browser.listing()) || self.viewer.panes.lists().any(such)
    }

    /// Puts the grid and the panes in order again where that goes by the dates taken, as more of
    /// them came in.
    fn list_by_dates(&mut self, cx: &mut Context<Rosier>) {
        let mut just = None;
        if self.browser.listing().sort == SortBy::Taken || self.base.settings.stack_bursts {
            just = Some(self.browser.reshow(
                &self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &mut self.base.tagging,
            ));
        }
        let bursts = self.base.settings.stack_bursts;
        self.order(|list| bursts || list.sort == SortBy::Taken, just, cx);
    }

    fn show_prompts_found(&mut self, cx: &mut Context<Rosier>) {
        let listed = !self.browser.listing().query.is_empty();
        if self.any_list(|list| !list.query.is_empty()) {
            // As in `list_sizes`, a picture made meanwhile is found now.
            let following = self.following_of(|list| !list.query.is_empty());
            let just = listed.then(|| {
                self.browser.reshow(&self.base.lib, &self.base.settings, &mut self.base.record, &mut self.base.tagging)
            });
            // The search may leave out one that it let through before its prompt was known.
            self.leave_out_unfit(&following, cx);
            self.take_in_new(&following, just, cx);
        }
        self.base.lib.learned.listed_prompts();
        cx.notify();
    }

    /// The search looks in prompts too now, or no longer. The prompts kept go then.
    pub(crate) fn prompts_switched(&mut self, cx: &mut Context<Rosier>) {
        // `model:` and the like name a setting only now, or no longer.
        let query =
            crate::query::Query::new(&self.browser.search.input().read(cx).text(), self.base.settings.search_prompts);
        if query != self.browser.listing().query {
            self.browser.look_for(query);
            self.browser.recompute_shown(
                &self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &mut self.base.tagging,
            );
        }
        for list in self.viewer.panes.all_mut().filter_map(|p| p.list_mut().opened_from_mut()) {
            list.query = crate::query::Query::new(list.query.typed(), self.base.settings.search_prompts);
        }
        if !self.base.settings.search_prompts {
            self.base.ingest.reading.prompts_turn.fetch_add(1, Relaxed);
            self.base.ingest.reading.prompts_to_forget = true;
            self.base.ingest.reading.prompts_loaded = false;
            // At once, while a read under way or the database takes longer.
            self.base.lib.learned.forget_prompts();
            self.show_prompts_found(cx);
        }
        self.read_prompts(cx);
        cx.notify();
    }

    /// Lists again what the orientation filter lets through, as shapes come in,
    /// at most twice a second but for the last. In a library where that takes long
    /// it is a tenth of the time at most.
    pub(crate) fn list_sizes(&mut self, last: bool, cx: &mut Context<Rosier>) {
        const EVERY: Duration = Duration::from_millis(500);
        let listed = self.browser.listing().sifts_shapes();
        if !self.any_list(ListOf::sifts_shapes) {
            return self.base.lib.learned.listed_shapes();
        }
        if last || self.base.ingest.reading.sizes_listed.is_none_or(|(at, wait)| at.elapsed() >= wait) {
            let began = Instant::now();
            // A file that came is let through now that its shape is known.
            let following = self.following_of(ListOf::sifts_shapes);
            // Still on the first file, it stays on the first as others come in
            // before it. That is where a new list starts.
            let mut just = None;
            if listed && self.browser.tiles.is_on_first() {
                let first = self.browser.tiles.selected();
                just = Some(self.browser.recompute_shown(
                    &self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &mut self.base.tagging,
                ));
                self.browser.tiles.stay_on_first(first);
            } else if listed {
                just = Some(self.browser.reshow(
                    &self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &mut self.base.tagging,
                ));
            }
            self.take_in_new(&following, just, cx);
            self.base.lib.learned.listed_shapes();
            self.base.ingest.reading.sizes_listed = Some((Instant::now(), EVERY.max(began.elapsed() * 9)));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, Relist};

    /// OneDrive has a file by its name alone until it is opened, and the readers open every
    /// file of the library.
    #[test]
    fn what_is_only_online_is_not_read() {
        let e = crate::library::tests::entry(1, "/cloud/a.jpg", Kind::Image, 5, 1);
        super::ONLINE.with_borrow_mut(|online| online.push(e.path.clone()));
        assert_eq!(super::told(&e, || -> Option<i32> { panic!("opened") }, 0), None);
        super::ONLINE.take();
        assert_eq!(super::told(&e, || Some(3), 0), Some(3));
    }

    #[test]
    fn the_grid_is_not_listed_again_for_every_few_dates() {
        let start = Instant::now();
        let mut relist = Relist::default();
        assert!(!relist.now(start), "no dates yet");
        // Dates every 100 ms, but for the ninth.
        let listed = |k: u64| {
            relist.due |= k != 9;
            relist.now(start + Duration::from_millis(100 * k)).then_some(k)
        };
        assert_eq!((1..=13).filter_map(listed).collect::<Vec<_>>(), [1, 6, 11]);
        assert!(relist.due, "the rest at the end");
    }

    use std::cell::Cell;

    use super::{Failed, Kind, Part, db, probe_with_retry, prompts_of};

    /// A file that opened and said nothing is read again once it changes, also
    /// when another rosier found that. One away is, once the library is.
    #[test]
    fn what_could_not_be_read_is_tried_again_in_its_time() {
        let file = |mtime| crate::library::tests::entry(1, "/a/1.mp4", Kind::Video, 5, mtime);
        let (old, new) = (file(1), file(2));
        let mut failed = Failed::default();
        failed.note(Part::Length, &old, false);
        assert!(!failed.to_read(Part::Length, &old));
        assert!(failed.to_read(Part::Size, &old) && failed.to_read(Part::Length, &new));
        assert!(!failed.try_away_again() && !failed.to_read(Part::Length, &old));
        failed.note(Part::Length, &new, true);
        assert!(!failed.to_read(Part::Length, &new) && !failed.to_read(Part::Size, &new));
        assert!(failed.try_away_again() && failed.to_read(Part::Length, &new));
    }

    #[test]
    fn a_batch_read_before_the_search_in_prompts_went_off_is_not_kept() {
        let dir = rosier_media::test_dir::TempDir::new("prompts-late");
        let picture = dir.join("fox.png");
        std::fs::write(&picture, include_bytes!("../../../../tests/screens/ai/generated.png")).unwrap();
        let path = dir.join("rosier.db");
        let mut conn = db::open(&path).unwrap();
        db::add_source(&conn, &dir).unwrap();
        let src = db::sources(&conn).unwrap().remove(0);
        db::sync_source(&mut conn, &src).unwrap();
        let entries = db::present_items(&conn).unwrap();
        let keep = entries.iter().map(|e| e.id).collect();
        for (wanted, kept) in [(false, 0), (true, 1)] {
            let read = gpui::block_on(prompts_of(&path, entries.clone(), &keep, || wanted));
            assert!(read[0].1.as_deref().is_some_and(|t| t.contains("lighthouse")), "read all the same");
            assert_eq!(db::prompts(&conn).unwrap().len(), kept);
        }
        // Between that look and the write, nobody else deletes.
        db::forget_prompts(&conn).unwrap();
        conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        gpui::block_on(prompts_of(&path, entries, &keep, || {
            assert!(db::forget_prompts(&conn).is_err(), "it has to wait");
            true
        }));
        db::forget_prompts(&conn).unwrap();
        assert!(db::prompts(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_failed_length_read_is_tried_once_more_after_a_pause() {
        let calls = Cell::new(0);
        let paused = Cell::new(false);
        let d = probe_with_retry(
            || {
                calls.set(calls.get() + 1);
                (calls.get() > 1).then_some(1.5)
            },
            || paused.set(true),
        );
        assert_eq!(d, Some(1.5));
        assert_eq!(calls.get(), 2);
        assert!(paused.get());
    }

    #[test]
    fn a_read_that_works_is_not_repeated_and_two_failures_give_up() {
        let calls = Cell::new(0);
        let d = probe_with_retry(
            || {
                calls.set(calls.get() + 1);
                Some(2.0)
            },
            || panic!("no pause after a read that worked"),
        );
        assert_eq!((d, calls.get()), (Some(2.0), 1));

        calls.set(0);
        let d = probe_with_retry(
            || {
                calls.set(calls.get() + 1);
                None
            },
            || {},
        );
        assert_eq!((d, calls.get()), (None, 2));
    }
}

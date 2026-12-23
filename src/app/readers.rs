//! What is read from the library's files in the background: how long videos
//! are, when pictures were taken and their shapes, and how many pages books
//! have.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::Context;

use super::Rosier;
use crate::library::SortBy;
use crate::media::{Entry, Kind};
use crate::{db, thumb};

/// Videos whose length is read at once (each in a helper process).
const PROBE_WORKERS: usize = 3;
/// How long lengths that arrive are gathered before one save and redraw.
#[cfg(not(test))]
const PROBE_BATCH: Duration = Duration::from_millis(200);
/// The pause before a video whose length could not be read is tried again.
const PROBE_RETRY: Duration = Duration::from_secs(1);
/// Books whose pages are counted before one save and redraw.
const PAGES_BATCH: usize = 8;

/// Reads a video's length with `probe`, and when that fails, once more
/// after `pause`. A failure can be temporary: the file is still being
/// written, or a busy machine ran past the read's deadline. A video that fails twice is left
/// without a length until its file changes.
pub(super) fn probe_with_retry(probe: impl Fn() -> Option<f64>, pause: impl FnOnce()) -> Option<f64> {
    probe().or_else(|| {
        pause();
        probe()
    })
}

/// Reads a value from each file of `batch` (off the UI thread) and keeps
/// it in the library database in one transaction, while each item is
/// still the file read; for the background readers of dates taken and
/// picture sizes. Returns the files with what was read.
pub(super) fn read_and_keep<T>(
    db_path: &std::path::Path,
    batch: Vec<Entry>,
    read: impl Fn(&Entry) -> T,
    keep: impl Fn(&rusqlite::Connection, &Entry, &T) -> anyhow::Result<bool>,
) -> Vec<(Entry, T)> {
    let values: Vec<(Entry, T)> = batch
        .into_iter()
        .map(|e| {
            let v = read(&e);
            (e, v)
        })
        .collect();
    if let Ok(conn) = db::open(db_path) {
        let _ = conn.execute_batch("BEGIN");
        // A file only looked at has no row to keep it in.
        for (e, v) in values.iter().filter(|(e, _)| crate::library::kept(e.id)) {
            let _ = keep(&conn, e, v);
        }
        let _ = conn.execute_batch("COMMIT");
    }
    values
}

impl Rosier {
    /// Reads, in the background, the length of every video that does not
    /// have one yet, for the tiles.
    pub(super) fn probe_durations(&mut self, cx: &mut Context<Self>) {
        if self.probing {
            log::info!("lengths: a read is under way, the rest wait for it");
            return;
        }
        let todo: Vec<Entry> =
            self.lib.without_duration().into_iter().filter(|e| !self.probe_failed.contains(&e.id)).collect();
        if todo.is_empty() {
            return;
        }
        log::info!("lengths: reading {} video(s)", todo.len());
        self.probing = true;
        let path = self.db_path.clone();
        let queue = Arc::new(std::sync::Mutex::new(todo.into_iter().collect::<std::collections::VecDeque<_>>()));
        let (one_tx, one_rx) = async_channel::unbounded::<(Entry, Option<f64>)>();
        // A few at a time: each waits mostly on its helper process. Fewer
        // than the thumbnail workers, which the screen waits for.
        for _ in 0..PROBE_WORKERS {
            let queue = queue.clone();
            let one_tx = one_tx.clone();
            cx.background_executor()
                .spawn(async move {
                    // libmpv is loaded only once there are videos to measure,
                    // and here: loading it takes the main thread tens of ms.
                    if !crate::mpv::can_load() {
                        return;
                    }
                    loop {
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                        let Some(e) = next else { return };
                        let d = probe_with_retry(
                            || {
                                crate::mpv::probe_duration(&e.path)
                                    .inspect_err(|err| {
                                        log::warn!("could not read the length of {}: {err:#}", e.path.display())
                                    })
                                    .ok()
                            },
                            || std::thread::sleep(PROBE_RETRY),
                        );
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
        let (tx, rx) = async_channel::unbounded::<Vec<(Entry, Option<f64>)>>();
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
                            if let Some(d) = d {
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
        cx.spawn(async move |this, cx| {
            while let Ok(batch) = rx.recv().await {
                let alive = this.update(cx, |this, cx| this.apply_probes(batch, cx)).is_ok();
                if !alive {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.probing = false;
                // Files that arrived while reading get their turn (libmpv
                // is loaded by now, or known to be missing).
                if crate::mpv::can_load() {
                    this.probe_durations(cx);
                }
            });
        })
        .detach();
    }

    /// The lengths read for `batch` (each video as it was when its read
    /// began), or None where reading failed.
    pub(crate) fn apply_probes(&mut self, batch: Vec<(Entry, Option<f64>)>, cx: &mut Context<Self>) {
        for (e, d) in batch {
            // Replaced while it was read (a copy heard of half written):
            // the answer is for the old file. The new one is read in turn.
            let now = self.lib.find_id(e.id).map(|i| &self.lib.entries[i]);
            if !now.is_some_and(|now| now.path == e.path && now.same_version(&e)) {
                log::info!("lengths: {} changed while read, answer {d:?} left out", e.path.display());
                continue;
            }
            log::info!("lengths: {} is {d:?}", e.path.display());
            match d {
                Some(d) => self.lib.set_duration(e.id, d),
                None => _ = self.probe_failed.insert(e.id),
            }
        }
        cx.notify();
    }

    /// Reads, in the background, when each picture not seen before was
    /// taken, a batch at a time, and keeps it in the database. Sorting by
    /// date taken picks the dates up as they come.
    pub(super) fn read_taken(&mut self, cx: &mut Context<Self>) {
        if self.reading_taken {
            return;
        }
        let todo = self.lib.without_taken();
        if todo.is_empty() {
            return;
        }
        self.reading_taken = true;
        let path = self.db_path.clone();
        cx.spawn(async move |this, cx| {
            // Sorted by date taken, the grid is put in order again at most
            // twice a second and once at the end. Every 256 dates, a large
            // folder being read sorted the whole library hundreds of times.
            const EVERY: Duration = Duration::from_millis(500);
            let mut sorted: Option<Instant> = None;
            let mut unsorted = false;
            for batch in todo.chunks(256).map(<[Entry]>::to_vec) {
                let path = path.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        read_and_keep(
                            &path,
                            batch,
                            |e| crate::camera::taken(&e.path).unwrap_or(0),
                            |conn, e, at| db::set_taken_if_unchanged(conn, e, *at),
                        )
                    })
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        // Read from the file as it was: a scan that found it
                        // edited since has the date read again.
                        for (e, at) in read {
                            if this
                                .lib
                                .find(&e.path)
                                .and_then(|i| this.lib.entries.get(i))
                                .is_some_and(|now| now.same_version(&e))
                            {
                                this.lib.taken.insert(e.id, at);
                            }
                        }
                        unsorted = true;
                        if this.sort == SortBy::Taken && sorted.is_none_or(|t| t.elapsed() >= EVERY) {
                            this.reshow();
                            sorted = Some(Instant::now());
                            unsorted = false;
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.reading_taken = false;
                if unsorted && this.sort == SortBy::Taken {
                    this.reshow();
                    cx.notify();
                }
                // Files that arrived while reading get their turn.
                this.read_taken(cx);
            });
        })
        .detach();
    }

    /// Packs the justified rows again for shapes that came in, at most
    /// twice a second: thumbnails arriving one per frame each packed 200,000
    /// tiles on the UI thread. One late enough waits for the next turn.
    pub(super) fn reflow_soon(&mut self, cx: &mut Context<Self>) {
        const EVERY: Duration = Duration::from_millis(500);
        let since = self.last_reflow.map_or(EVERY, |t| t.elapsed());
        if since >= EVERY {
            self.rows_dirty = true;
            self.reflow = true;
            return;
        }
        if std::mem::replace(&mut self.reflow_waiting, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EVERY - since).await;
            let _ = this.update(cx, |this, cx| {
                this.reflow_waiting = false;
                this.rows_dirty = true;
                this.reflow = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads, in the background, the width and height of the pictures not
    /// measured yet, a batch at a time, while the grid is justified. Done
    /// only then, so the square grid's index never waits on it. Each batch
    /// packs the rows again.
    pub(crate) fn read_shapes(&mut self, cx: &mut Context<Self>) {
        if self.reading_shapes || !self.justified {
            return;
        }
        let todo = self.lib.without_shape();
        if todo.is_empty() {
            return;
        }
        self.reading_shapes = true;
        let path = self.db_path.clone();
        cx.spawn(async move |this, cx| {
            // Packing 200,000 tiles again after every batch kept the UI
            // thread busy enough to double the time to the first screen:
            // at most twice a second, and once at the end.
            let batches = todo.len().div_ceil(512);
            let mut packed = Instant::now();
            let mut owed = false;
            for (n, batch) in todo.chunks(512).map(<[Entry]>::to_vec).enumerate() {
                let last = n + 1 == batches;
                let path = path.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        read_and_keep(
                            &path,
                            batch,
                            |e| thumb::header_shape(e).unwrap_or((0, 0)),
                            |conn, e, wh| db::set_shape_if_unchanged(conn, e, *wh),
                        )
                    })
                    .await;
                let go_on = this
                    .update(cx, |this, cx| {
                        let mut moved = false;
                        for (e, wh) in read {
                            // By id, and still at the same path. SQLite can
                            // give a removed file's id to a file added since.
                            let Some(i) = this.lib.find_id(e.id).filter(|&i| this.lib.entries[i].path == e.path) else {
                                continue;
                            };
                            if !this.lib.entries.get(i).is_some_and(|now| now.same_version(&e)) {
                                continue;
                            }
                            let before = this.lib.shape(i);
                            // A thumbnail may have told it meanwhile.
                            this.lib
                                .shapes
                                .entry(e.id)
                                .and_modify(|v| {
                                    if wh.0 > 0 {
                                        *v = wh;
                                    }
                                })
                                .or_insert(wh);
                            moved |= (this.lib.shape(i) - before).abs() > 0.01;
                        }
                        // Packed again only when a tile changes shape: a
                        // batch of squares, or of headers that said
                        // nothing, leaves the rows as they are.
                        owed |= moved;
                        if owed && this.justified && (last || packed.elapsed() >= Duration::from_millis(500)) {
                            this.rows_dirty = true;
                            this.reflow = true;
                            owed = false;
                            packed = Instant::now();
                            cx.notify();
                        }
                        this.justified
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.reading_shapes = false;
                // Files that arrived while reading get their turn.
                this.read_shapes(cx);
            });
        })
        .detach();
    }

    /// Counts, in the background, the pages of books on screen whose tiles
    /// do not know them yet (only each archive's directory is read), and
    /// keeps the counts in the library database outside private mode.
    pub(crate) fn count_pages(&mut self, cx: &mut Context<Self>) {
        if self.counting_pages {
            return;
        }
        let mut on_screen: Vec<usize> = self.thumbs.visible.iter().copied().collect();
        on_screen.sort_unstable();
        let todo: Vec<Entry> = on_screen
            .into_iter()
            .filter(|&i| self.lib.duration(i).is_none())
            .filter_map(|i| self.lib.entries.get(i))
            .filter(|e| e.kind == Kind::Book && !self.pages_failed.contains(&e.id))
            .take(PAGES_BATCH)
            .cloned()
            .collect();
        if todo.is_empty() {
            return;
        }
        self.counting_pages = true;
        let path = self.db_path.clone();
        let keep = !self.private;
        cx.spawn(async move |this, cx| {
            let counted = cx
                .background_executor()
                .spawn(async move {
                    read_and_keep(
                        &path,
                        todo,
                        |e| crate::book::pages(&e.path).map(|pages| pages.len()).ok(),
                        |conn, e, n| match n {
                            Some(n) if keep => db::set_duration_if_unchanged(conn, e, *n as f64),
                            _ => Ok(false),
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.counting_pages = false;
                for (e, n) in counted {
                    // Counted in the file as it was: a scan that found it
                    // edited since has it counted again.
                    let same = this
                        .lib
                        .find(&e.path)
                        .and_then(|i| this.lib.entries.get(i))
                        .is_some_and(|now| now.same_version(&e));
                    if !same {
                        continue;
                    }
                    match n {
                        Some(n) => this.lib.watch.entry(e.id).or_default().duration = Some(n as f64),
                        None => _ = this.pages_failed.insert(e.id),
                    }
                }
                // The next books on screen are counted after the redraw.
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::probe_with_retry;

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

//! The supervisor runs off the HTTP runtime. Only the fixed pool touches media.
//! The same loop runs one pass for local rescans when the service is down.

use std::collections::BTreeMap;
use std::fs::File;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use rosier_core::SourceId;
use rosier_store as store;
use serde::{Deserialize, Serialize};

use crate::library::{Library, check_root, public_sources};
use crate::local::{Config, beside, claim, publish, read_json};

#[derive(Default, Deserialize, Serialize)]
pub struct Status {
    pid: u32,
    listen: Option<SocketAddr>,
    workers: usize,
    active: usize,
    peak: usize,
    saturated: usize,
    completed: usize,
    busy_writes: usize,
    #[serde(default)]
    changes: usize,
    failed: usize,
    last_failed_source: Option<SourceId>,
}

impl Status {
    pub fn start(library: &Library, workers: usize) -> Result<Self> {
        Self::read(&library.path).context("check the existing .server-status.json before replacing it")?;
        let status = Self { pid: std::process::id(), workers, ..Self::default() };
        status.save(library)?;
        Ok(status)
    }

    pub fn listening(&mut self, library: &Library, address: SocketAddr) -> Result<()> {
        self.listen = Some(address);
        self.save(library)
    }

    fn save(&self, library: &Library) -> Result<()> {
        publish(&beside(&library.path, ".server-status.json"), self, false)
            .context("cannot write server diagnostics, check directory permissions and free space")
    }

    fn read(database: &Path) -> Result<Self> {
        Ok(read_json(&beside(database, ".server-status.json"))?.unwrap_or_default())
    }

    /// A status query can briefly hold the lock too. Only an actual service
    /// will pick up a queued ticket. A concurrent one-shot scan may have
    /// already read its tickets, so let it finish or report contention.
    pub fn claim(path: &Path, mode: &Mode) -> Result<Option<File>> {
        if let Some(lock) = claim(path)? {
            return Ok(Some(lock));
        }
        std::thread::sleep(Duration::from_millis(20));
        if let Some(lock) = claim(path)? {
            return Ok(Some(lock));
        }
        let holder = Self::read(path)?;
        if matches!(mode, Mode::Once(_)) && holder.listen.is_some() {
            return Ok(None);
        }
        anyhow::bail!("rosier-server PID {} holds this library, stop it or retry when it finishes", holder.pid)
    }

    pub fn show(library: &Library) -> Result<()> {
        let idle = claim(&library.path)?;
        let mut status = Self::read(&library.path)?;
        if idle.is_some() {
            status.pid = 0;
            status.listen = None;
            status.active = 0;
        }
        let mut report = serde_json::to_value(status)?;
        report["running"] = idle.is_none().into();
        report["available_bytes"] =
            fs2::available_space(library.path.parent().context("missing library directory")?)?.into();
        println!("{report}");
        Ok(())
    }
}

#[derive(Default)]
pub struct Control {
    pub stopping: AtomicBool,
    pub ready: AtomicBool,
}

impl Control {
    pub fn stop(&self) {
        self.ready.store(false, Ordering::Relaxed);
        self.stopping.store(true, Ordering::Relaxed);
    }
}

pub enum Mode {
    Service,
    Once(Option<SourceId>),
}

pub fn run(library: Arc<Library>, config: Config, mut status: Status, control: &Control, mode: Mode) -> Result<()> {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(config.workers).build()?;
    let mut done: BTreeMap<SourceId, (u64, Instant)> = BTreeMap::new();
    let interval = Duration::from_secs(config.scan_interval_secs);
    let mut probe = Instant::now();
    // A dedicated connection sees commits made by desktop and by workers.
    // Keep no transaction open between samples.
    let observer = store::open_read_only(&library.path)?;
    let mut version = observer.data_version()?;
    let mut excluded = store::excluded_here(&observer, &[])?;
    while !control.stopping.load(Ordering::Relaxed) {
        // Sample locally. A flood of probes must never turn into SQLite opens.
        if probe.elapsed() >= Duration::from_secs(1) {
            probe = Instant::now();
            let ready = library.accessible();
            if control.ready.swap(ready, Ordering::Relaxed) != ready {
                tracing::info!(ready, "library availability changed");
            }
        }
        if !control.ready.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        }
        let now = observer.data_version()?;
        if now != version {
            let hidden = store::excluded_here(&observer, &[])?;
            if hidden != excluded {
                done.clear();
                excluded = hidden;
            }
            version = now;
            status.changes += 1;
            status.save(&library)?;
        }
        let tickets = library.tickets()?;
        library.forget_unshared(&tickets)?;
        done.retain(|id, _| tickets.contains_key(id));
        let mut pending = Vec::new();
        for (id, ticket) in tickets {
            if matches!(mode, Mode::Once(Some(only)) if only != id) {
                continue;
            }
            if done.get(&id).is_none_or(|(last, at)| *last != ticket || at.elapsed() >= interval) {
                pending.push((id, ticket));
            }
        }
        // Admit at most N sources even when Rayon steals work during parallel
        // metadata reads. Never submit a task per source to Tokio's blocking pool.
        for batch in pending.chunks(config.workers) {
            if control.stopping.load(Ordering::Relaxed) {
                break;
            }
            status.active = batch.len();
            status.peak = status.peak.max(status.active);
            status.saturated += usize::from(status.active == config.workers);
            status.save(&library)?;
            tracing::info!(active = status.active, limit = config.workers, "scanning");
            let results: Vec<_> =
                pool.install(|| batch.par_iter().map(|&(id, _)| scan(&library, id, &control.stopping)).collect());
            for (&(id, ticket), result) in batch.iter().zip(results) {
                match result {
                    Ok(false) => continue,
                    Ok(true) => status.completed += 1,
                    Err(error) => {
                        let busy = store::busy(&error);
                        status.busy_writes += usize::from(busy);
                        status.failed += 1;
                        status.last_failed_source = Some(id);
                        tracing::warn!(source_id = id, busy, "scan failed");
                    }
                }
                done.insert(id, (ticket, Instant::now()));
            }
            status.active = 0;
            status.save(&library)?;
        }
        if let Mode::Once(_) = mode {
            ensure!(status.busy_writes == 0, "library writer is busy, retry the rescan");
            ensure!(status.failed == 0, "rescan failed, check status, drive access and available space");
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}

/// False means the work was withdrawn. Once reconciliation starts, finish
/// its SQLite transaction even when shutdown arrives.
fn scan(library: &Library, id: SourceId, stop: &AtomicBool) -> Result<bool> {
    let Some(_permission) = library.permission(id)? else { return Ok(false) };
    let mut db = library.writer()?;
    for _ in 0..5 {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let source = public_sources(&db)?.into_iter().find(|s| s.id == id).context("source unavailable")?;
        check_root(&source.path)?;
        let root = library.grants()?.1.remove(&id).context("approve source again")?;
        ensure!(root.matches(&source.path), "source root changed");
        let mut skip = store::excluded_here(&db, &[])?;
        ensure!(!skip.iter().any(|p| source.path.starts_with(p)), "source root is hidden");
        skip.retain(|p| p.starts_with(&source.path));
        let Some(look) = store::look_until(&db, &source, &skip, stop)? else { return Ok(false) };
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        check_root(&source.path)?;
        ensure!(root.matches(&source.path), "source root changed");
        let directory = root.open(&source.path);
        let index = look.paths().filter_map(|p| Some((p.to_owned(), directory.as_ref()?.inspect(p)?))).collect();
        let _write = library.write_lock()?;
        tracing::info!(source_id = id, "writing scan");
        if let Some(stats) = store::write_look(&mut db, &source, look)? {
            library.indexed(id, index)?;
            // A file that could not be read keeps its row and is read again at the next scan. It
            // does not make the scan of the rest a failure, which would be told again and again.
            let unreadable = stats.unreadable.saturating_sub(skip.len());
            if unreadable > 0 {
                tracing::warn!(source_id = id, unreadable, "files could not be read");
            }
            return Ok(true);
        }
    }
    anyhow::bail!("scan repeatedly overtaken")
}

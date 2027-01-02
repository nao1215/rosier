//! Local use cases. Sharing grants an existing source number in exactly one library.
//! No paths, private sessions or media metadata are copied to server state.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rosier_core::{LibraryId, Source, SourceId};
use rosier_store::{self as store, Store};
use serde::{Deserialize, Serialize};

use crate::local::{beside, check_file, lock_file, publish, read_json};

pub fn initialize(path: &Path) -> Result<Store> {
    if !path.try_exists()? {
        match store::initialize(path) {
            // Another init may have won publication.
            Err(_) if path.try_exists()? => (),
            result => return result,
        }
    }
    store::open_read_only(path)
}

pub fn info(db: &Store) -> Result<()> {
    println!("resolved_database={}", db.database_path().display());
    match db.library_id() {
        Some(id) => println!("library_id={id}"),
        None => println!("library_id=unassigned"),
    }
    let snapshot = db.transaction()?;
    let counts = store::counts(&snapshot)?;
    drop(snapshot);
    for (name, rows) in counts {
        println!("{name}={rows}");
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shares {
    library_id: String,
    // Each rescan changes a durable ticket. Repeated requests can coalesce.
    revision: u64,
    sources: BTreeMap<SourceId, u64>,
}

pub struct Library {
    pub path: PathBuf,
    id: LibraryId,
    writes: std::sync::Mutex<()>,
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        let path = path.canonicalize().context("check the database path, run init for a new library")?;
        check_file(&path, true).context("check database ownership and permissions")?;
        let db = store::open_read_only(&path)?;
        let id = db.library_id().context("legacy library, run rosier-server migrate DATABASE first")?;
        Ok(Self { path, id, writes: std::sync::Mutex::new(()) })
    }

    pub fn write_lock(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.writes.lock().map_err(|_| anyhow::anyhow!("writer stopped"))
    }

    pub fn writer(&self) -> Result<Store> {
        check_file(&self.path, true)?;
        let db = store::open(&self.path).context("check write permission on the database and its directory")?;
        ensure!(db.library_id() == Some(self.id), "library changed, restart the service");
        db.busy_timeout(Duration::from_secs(2))?;
        Ok(db)
    }

    pub fn accessible(&self) -> bool {
        check_file(&self.path, true).is_ok()
            && store::open_read_only(&self.path).is_ok_and(|db| db.library_id() == Some(self.id))
    }

    fn shares(&self) -> Result<Shares> {
        let id = self.id.to_string();
        let shares = read_json::<Shares>(&beside(&self.path, ".shares.json"))?.unwrap_or_else(|| Shares {
            library_id: id.clone(),
            sources: BTreeMap::new(),
            revision: 0,
        });
        ensure!(shares.library_id == id, "wrong library for .shares.json, check the database and sharing file");
        Ok(shares)
    }

    pub fn tickets(&self) -> Result<BTreeMap<SourceId, u64>> {
        Ok(self.shares()?.sources)
    }

    fn update<T>(&self, edit: impl FnOnce(&mut Shares) -> Result<T>) -> Result<T> {
        let lock = lock_file(&beside(&self.path, ".shares.lock"))?;
        lock.lock()?;
        let mut shares = self.shares()?;
        shares.revision = shares.revision.checked_add(1).context("share revision exhausted")?;
        let result = edit(&mut shares)?;
        publish(&beside(&self.path, ".shares.json"), &shares, true)?;
        Ok(result)
    }

    /// Unshare waits for any current scan. Queued scans recheck permission
    /// under this lock before touching the root.
    pub fn permission(&self, id: SourceId) -> Result<Option<File>> {
        let lock = lock_file(&beside(&self.path, ".shares.lock"))?;
        lock.lock_shared()?;
        Ok(self.tickets()?.contains_key(&id).then_some(lock))
    }

    pub fn list(&self) -> Result<()> {
        let db = store::open_read_only(&self.path)?;
        let mut tickets = self.tickets()?;
        for source in public_sources(&db)? {
            let shared = tickets.remove(&source.id).is_some();
            println!("id={} shared={shared} path={:?}", source.id, source.path);
        }
        for id in tickets.keys() {
            println!("id={id} unavailable, run source unshare {id}");
        }
        Ok(())
    }

    pub fn share(&self, path: &Path) -> Result<SourceId> {
        let path = path.canonicalize().context("missing source root, mount the drive or check the folder")?;
        check_root(&path)?;
        self.update(|shares| {
            let db = self.writer()?;
            let id = store::independent_source(&db, &path)?;
            shares.sources.insert(id, shares.revision);
            Ok(id)
        })
    }

    pub fn unshare(&self, id: SourceId) -> Result<()> {
        self.update(|shares| {
            shares.sources.remove(&id);
            Ok(())
        })
    }

    pub fn request(&self, id: Option<SourceId>) -> Result<()> {
        self.update(|shares| {
            if let Some(id) = id {
                *shares.sources.get_mut(&id).context("source is not shared")? = shares.revision;
            } else {
                shares.sources.values_mut().for_each(|t| *t = shares.revision);
            }
            Ok(())
        })
    }

    pub fn check(&self) -> Result<()> {
        let db = self.writer()?;
        let public = public_sources(&db)?;
        for id in self.tickets()?.keys() {
            let source = public
                .iter()
                .find(|s| s.id == *id)
                .with_context(|| format!("source {id} unavailable, run source unshare {id}"))?;
            check_root(&source.path)
                .with_context(|| format!("source {id}, mount the drive or run source unshare {id}"))?;
        }
        Ok(())
    }
}

pub fn public_sources(db: &Store) -> Result<Vec<Source>> {
    let tx = db.transaction()?;
    let private = store::private_elsewhere(&tx, &[])?;
    let mut public = store::sources(&tx)?;
    public.retain(|s| !private.contains(&s.path));
    Ok(public)
}

pub fn check_root(path: &Path) -> Result<()> {
    let actual = path.canonicalize().context("missing source root or insufficient permissions")?;
    ensure!(actual == path, "source root changed, check symbolic links");
    std::fs::read_dir(path).context("grant read and search permission on the source directory")?;
    Ok(())
}

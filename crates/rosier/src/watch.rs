//! Watching the source folders, so files that appear, change or go away
//! show up in the library without a restart.
//!
//! Events come in bursts (an image generator writes a file in several
//! steps, a copy brings hundreds), so they are gathered until the folders
//! have been quiet for a moment, and then one rescan is asked for.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use notify::event::{MetadataKind, ModifyKind};
use notify::{EventKind, RecursiveMode, Watcher as _};

use rosier_media::files::device;

/// How long the folders must be quiet before a rescan.
const QUIET: Duration = Duration::from_millis(400);
/// The longest a burst of changes puts a rescan off.
const MAX_WAIT: Duration = Duration::from_secs(2);

/// What one watched change asks for.
#[derive(Debug)]
enum Change {
    /// Files came, changed or went, which asks for a rescan.
    Files,
    /// Extended attributes or Finder info changed. Finder keeps a folder's
    /// tags in the first and its label in the second.
    Attributes(Changed),
}

/// Where extended attributes changed.
#[derive(Debug, PartialEq)]
pub enum Changed {
    Paths(Vec<PathBuf>),
    /// The system lost track of the changes, which may be anywhere in the
    /// folders.
    Unknown,
}

/// Tells of changes in the folders it was started with.
pub struct Watch {
    dirs: Vec<PathBuf>,
    /// The watcher, once its thread has registered every folder.
    ///
    /// Dropping the `Watch` drops it (or the thread does, if it finishes
    /// later), which stops watching and ends the gathering thread.
    _watcher: Arc<Mutex<Option<notify::RecommendedWatcher>>>,
    /// Closed when every folder is registered (or could not be).
    ready: async_channel::Receiver<()>,
    /// Folders that are not watched, because they were not there when it
    /// started (a drive not plugged in, say), or are gone since (a drive taken
    /// out, whose watch ended with it).
    unwatched: Arc<Mutex<Vec<Unwatched>>>,
    /// The device each folder was on when it was watched.
    homes: Arc<Mutex<Vec<(PathBuf, u64)>>>,
    /// Set while `missed_one_is_back` looks, so a drive that does not
    /// answer is not asked again and again.
    looking: Arc<std::sync::atomic::AtomicBool>,
}

/// Whether it is time to start again.
///
/// It is when a folder that is not watched is there now (a drive plugged in
/// since), or one is on another device than when it was watched and than the
/// folder above it (a drive put in its fixed mount point).
///
/// A folder found gone, or left on the device above it (a drive taken out of
/// its mount point, which leaves the empty folder), is noted as not watched, as
/// its watch ended with it. The empty folder is not read, so its files are not
/// taken for gone.
///
/// The folders are looked at with no lock held, so the window, noting a folder
/// a scan found gone, does not wait on a drive that does not answer.
fn missed_one_is_back(dirs: &[PathBuf], unwatched: &Mutex<Vec<Unwatched>>, homes: &Mutex<Vec<(PathBuf, u64)>>) -> bool {
    let missed = unwatched.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let homes = homes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if missed.iter().any(|u| match device(&u.dir) {
        None => false,
        Some(now) => !u.away || Some(now) != parent_device(&u.dir),
    }) {
        return true;
    }
    let mut lost = Vec::new();
    for d in dirs.iter().filter(|d| !missed.iter().any(|u| u.dir == **d)) {
        let home = homes.iter().find(|(h, _)| h == d).map(|(_, dev)| *dev);
        match (device(d), home) {
            (None, _) => lost.push(Unwatched { dir: d.clone(), away: false }),
            (Some(now), Some(home)) if now != home => {
                if Some(now) == parent_device(d) {
                    lost.push(Unwatched { dir: d.clone(), away: true });
                } else {
                    return true;
                }
            }
            _ => {}
        }
    }
    let mut unwatched = unwatched.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for l in lost {
        if !unwatched.iter().any(|u| u.dir == l.dir) {
            unwatched.push(l);
        }
    }
    false
}

/// The device of the folder above `dir`.
fn parent_device(dir: &std::path::Path) -> Option<u64> {
    device(dir.parent()?)
}

/// The folders `Watch::away` tells of, to be read later.
pub struct Away(Arc<Mutex<Vec<Unwatched>>>);

impl Away {
    pub fn dirs(&self) -> Vec<PathBuf> {
        let unwatched = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        unwatched.iter().filter(|u| u.away).map(|u| u.dir.clone()).collect()
    }
}

/// A folder that is not watched.
#[derive(Clone)]
struct Unwatched {
    dir: PathBuf,
    /// Whether it was left as an empty folder on the device above it, by a
    /// drive taken out of its mount point. It is back once it is on another
    /// device.
    away: bool,
}

impl Watch {
    /// Starts watching `dirs` and their subfolders. The first receiver gets one
    /// message per burst of changes to the files, the second where extended
    /// attributes changed in a burst.
    ///
    /// Registering walks every subfolder (a tenth of a second for a large
    /// library), so it runs on its own thread and the window does not wait for
    /// it. `ready` says when it ends. `away` are folders the last watch found
    /// left as empty mount points, which stay away (not read) while they still
    /// are.
    pub fn start(
        dirs: Vec<PathBuf>,
        away: Vec<PathBuf>,
    ) -> (Watch, async_channel::Receiver<()>, async_channel::Receiver<Changed>) {
        let (tx, rx) = async_channel::bounded(1);
        let (attributes_tx, attributes_rx) = async_channel::unbounded();
        let (ev_tx, ev_rx) = mpsc::channel::<Change>();
        let (ready_tx, ready) = async_channel::bounded::<()>(1);
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        let to_watch = dirs.clone();
        let unwatched = Arc::new(Mutex::new(Vec::new()));
        let failed = unwatched.clone();
        let homes = Arc::new(Mutex::new(Vec::new()));
        let found = homes.clone();
        std::thread::Builder::new()
            .name("rosier-watch-setup".into())
            .spawn(move || {
                let still_away: Vec<&PathBuf> = to_watch
                    .iter()
                    .filter(|d| away.contains(d) && device(d).is_some_and(|now| Some(now) == parent_device(d)))
                    .collect();
                failed
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .extend(still_away.iter().map(|d| Unwatched { dir: (*d).clone(), away: true }));
                *found.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = to_watch
                    .iter()
                    .filter(|d| !still_away.contains(d))
                    .filter_map(|d| Some((d.clone(), device(d)?)))
                    .collect();
                let watcher = register(ev_tx, &to_watch, &failed);
                if let (Some(w), Some(slot)) = (watcher, weak.upgrade()) {
                    *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(w);
                }
                drop(ready_tx);
            })
            .ok();
        std::thread::Builder::new()
            .name("rosier-watch".into())
            .spawn(move || gather(&ev_rx, &tx, &attributes_tx, QUIET, MAX_WAIT))
            .ok();
        let looking = Arc::default();
        (Watch { dirs, _watcher: slot, ready, unwatched, homes, looking }, rx, attributes_rx)
    }

    /// The folders left as empty mount points by drives taken out, as a handle
    /// to read off the window's thread.
    ///
    /// A scan does not read them (their files would be taken for gone), and the
    /// next watch keeps them away.
    pub fn away(&self) -> Away {
        Away(self.unwatched.clone())
    }

    /// Notes `dir` as left as an empty mount point, for the tests, which cannot
    /// take a drive out.
    #[cfg(test)]
    pub fn set_away(&self, dir: &std::path::Path) {
        self.unwatched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Unwatched { dir: dir.to_path_buf(), away: true });
    }

    /// Gives what tells whether a folder that is not watched is there now (a
    /// drive plugged in since), and so whether it is time to start again. None
    /// while the last look has not ended.
    ///
    /// It looks at each folder, which on a network drive that does not answer
    /// takes a while, so it is run off the window's thread, and only every so
    /// often.
    pub fn missed_one_is_back(&self) -> Option<impl FnOnce() -> bool + Send + 'static> {
        use std::sync::atomic::Ordering;
        if self.looking.swap(true, Ordering::AcqRel) {
            return None;
        }
        let (dirs, unwatched, homes, looking) =
            (self.dirs.clone(), self.unwatched.clone(), self.homes.clone(), self.looking.clone());
        Some(move || {
            let back = missed_one_is_back(&dirs, &unwatched, &homes);
            looking.store(false, Ordering::Release);
            back
        })
    }

    /// Notes that a scan found `dir` gone. A drive taken out and plugged in
    /// again before `missed_one_is_back` looked is then still read again.
    pub fn lost(&self, dir: &std::path::Path) {
        let mut unwatched = self.unwatched.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.dirs.iter().any(|d| d == dir) && !unwatched.iter().any(|u| u.dir == dir) {
            unwatched.push(Unwatched { dir: dir.to_path_buf(), away: false });
        }
    }

    /// Ends (with an error) once every folder is registered. A scan that starts
    /// after it misses no change.
    pub fn ready(&self) -> async_channel::Receiver<()> {
        self.ready.clone()
    }

    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }
}

/// Those of `dirs` whose watch ended with `e`, `after` it began. Windows ends it when a network
/// drive goes, for a moment in which nobody looks too, and the folder is there again.
///
/// One that ends right away is on a drive that tells of no changes. Starting it again and
/// again would read the folder each time.
fn ended_by(e: &notify::Error, dirs: &[PathBuf], after: Duration) -> Vec<PathBuf> {
    let lost = matches!(e.kind, notify::ErrorKind::Io(_)) && after > Duration::from_secs(60);
    dirs.iter().filter(|d| lost && e.paths.contains(d)).cloned().collect()
}

/// A watcher on `dirs` and their subfolders whose events go to `events`. None
/// when the system has none to give.
fn register(
    events: mpsc::Sender<Change>,
    dirs: &[PathBuf],
    unwatched: &Arc<Mutex<Vec<Unwatched>>>,
) -> Option<notify::RecommendedWatcher> {
    let own = crate::dirs::own_dirs();
    let (started, all, ended) = (Instant::now(), dirs.to_vec(), unwatched.clone());
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let e = match res {
            Ok(e) => e,
            Err(e) => {
                log::warn!("folder watching: {e}");
                let mut ended = ended.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                for dir in ended_by(&e, &all, started.elapsed()) {
                    if !ended.iter().any(|u| u.dir == dir) {
                        ended.push(Unwatched { dir, away: false });
                    }
                }
                return;
            }
        };
        if relevant(&e, &own) {
            let _ = events.send(Change::Files);
        }
        if let Some(changed) = attributes_changed(&e) {
            let _ = events.send(Change::Attributes(changed));
        }
    });
    let mut w = match watcher {
        Ok(w) => w,
        Err(e) => {
            eprintln!("folder watching is unavailable: {e}");
            return None;
        }
    };
    for d in dirs {
        // A folder that cannot be watched (gone, or too many watches) is
        // still rescanned at start.
        if let Err(e) = w.watch(d, RecursiveMode::Recursive) {
            eprintln!("not watching {}: {e}", d.display());
            // Not there (a drive not plugged in): tried again once it is.
            // One there that cannot be watched (too many watches) is not,
            // which would rescan every half minute.
            if !d.is_dir() {
                unwatched
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(Unwatched { dir: d.clone(), away: false });
            }
        }
    }
    Some(w)
}

/// Whether an event can change what the library holds, as when a file rosier
/// shows came, changed or went, or a folder was renamed or removed.
///
/// It cannot when it happened only in rosier's own folders (`own`). Writing a
/// thumbnail would ask for a rescan, which leaves those folders out anyway.
///
/// It always can when the system lost track of the changes (Windows' change
/// buffer ran over during a large copy, Linux's inotify queue filled up, macOS
/// asked for the subfolders to be scanned). The event then names no file, and
/// only a rescan finds what changed.
fn relevant(e: &notify::Event, own: &[PathBuf]) -> bool {
    if e.need_rescan() {
        return true;
    }
    if !e.paths.is_empty() && e.paths.iter().all(|p| crate::dirs::in_own_dirs(p, own)) {
        return false;
    }
    match e.kind {
        EventKind::Access(_) | EventKind::Other => false,
        EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_)) => true,
        // A new folder: files written into it before its own watch was set
        // up (an importer making an album and its pictures at once) report
        // nothing, so the scan finds them.
        EventKind::Create(notify::event::CreateKind::Folder) => true,
        _ => e.paths.iter().any(|p| rosier_media::media::kind_of(p).is_some()),
    }
}

/// Where an event says a folder's tags or label changed, if it says so.
fn attributes_changed(e: &notify::Event) -> Option<Changed> {
    if e.need_rescan() {
        return Some(Changed::Unknown);
    }
    match e.kind {
        // `Other` is a change to the Finder info.
        EventKind::Modify(ModifyKind::Metadata(MetadataKind::Extended | MetadataKind::Other)) => {
            Some(Changed::Paths(e.paths.clone()))
        }
        _ => None,
    }
}

/// Turns bursts of events into single messages until either side closes. They
/// are one rescan request, and one of where attributes changed, each path once.
fn gather(
    events: &mpsc::Receiver<Change>,
    files: &async_channel::Sender<()>,
    attributes: &async_channel::Sender<Changed>,
    quiet: Duration,
    max_wait: Duration,
) {
    while let Ok(first) = events.recv() {
        let mut rescan = false;
        let mut changed = std::collections::BTreeSet::new();
        let mut changed_unknown = false;
        let mut take = |change| match change {
            Change::Files => rescan = true,
            Change::Attributes(Changed::Paths(paths)) => changed.extend(paths),
            Change::Attributes(Changed::Unknown) => changed_unknown = true,
        };
        take(first);
        let start = Instant::now();
        loop {
            let left = max_wait.saturating_sub(start.elapsed());
            match events.recv_timeout(quiet.min(left)) {
                Ok(change) => {
                    take(change);
                    if left.is_zero() {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
            }
        }
        // A full channel already holds a rescan request.
        if rescan && files.try_send(()).is_err() && files.is_closed() {
            return;
        }
        let changed = match (changed_unknown, changed.is_empty()) {
            (true, _) => Some(Changed::Unknown),
            (false, false) => Some(Changed::Paths(changed.into_iter().collect())),
            (false, true) => None,
        };
        if let Some(changed) = changed
            && attributes.try_send(changed).is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The network goes for a moment, and the watch of a folder on it for good.
    #[test]
    fn a_watch_that_ended_is_started_again() {
        let dirs = [PathBuf::from("//nas/photos"), PathBuf::from("C:/Pictures")];
        let lost = notify::Error::io(std::io::Error::other("gone")).add_path(dirs[0].clone());
        assert_eq!(ended_by(&lost, &dirs, Duration::from_secs(600)), dirs[..1]);
        assert!(ended_by(&lost, &dirs, Duration::from_secs(1)).is_empty(), "it tells of no changes");
        let many = notify::Error::new(notify::ErrorKind::MaxFilesWatch).add_path(dirs[0].clone());
        assert!(ended_by(&many, &dirs, Duration::from_secs(600)).is_empty());
    }

    #[test]
    fn a_burst_of_events_asks_for_one_rescan() {
        let (ev_tx, ev_rx) = mpsc::channel();
        let (tx, rx) = async_channel::bounded(1);
        let (tags_tx, tags_rx) = async_channel::unbounded();
        let t = std::thread::spawn(move || {
            gather(&ev_rx, &tx, &tags_tx, Duration::from_millis(50), Duration::from_secs(5));
        });
        for _ in 0..20 {
            ev_tx.send(Change::Files).unwrap();
        }
        std::thread::sleep(Duration::from_millis(200));
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err(), "one message for the whole burst");
        assert!(tags_rx.try_recv().is_err());
        drop(ev_tx);
        t.join().unwrap();
    }

    /// Finder writes a folder's tags and its Finder info as two events, and
    /// tags several folders at once. They make one list, each folder once, and
    /// no rescan.
    #[test]
    fn a_burst_of_attribute_changes_names_each_folder_once() {
        let (ev_tx, ev_rx) = mpsc::channel();
        let (tx, rx) = async_channel::bounded(1);
        let (tags_tx, tags_rx) = async_channel::unbounded();
        let t = std::thread::spawn(move || {
            gather(&ev_rx, &tx, &tags_tx, Duration::from_millis(50), Duration::from_secs(5));
        });
        let (a, b) = (PathBuf::from("/m/Series A"), PathBuf::from("/m/Series B"));
        for paths in [vec![a.clone()], vec![a.clone()], vec![b.clone(), a.clone()]] {
            ev_tx.send(Change::Attributes(Changed::Paths(paths))).unwrap();
        }
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(tags_rx.try_recv().unwrap(), Changed::Paths(vec![a.clone(), b]));
        assert!(tags_rx.try_recv().is_err(), "one list for the whole burst");
        assert!(rx.try_recv().is_err(), "tags alone ask for no rescan");
        // Changes the system lost track of may be anywhere.
        ev_tx.send(Change::Attributes(Changed::Paths(vec![a]))).unwrap();
        ev_tx.send(Change::Attributes(Changed::Unknown)).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(tags_rx.try_recv().unwrap(), Changed::Unknown);
        drop(ev_tx);
        t.join().unwrap();
    }

    #[test]
    fn a_change_to_extended_attributes_names_its_paths() {
        use notify::event::{CreateKind, MetadataKind, ModifyKind};
        let ev = |kind, p: &str| notify::Event::new(kind).add_path(PathBuf::from(p));
        let tags = ev(EventKind::Modify(ModifyKind::Metadata(MetadataKind::Extended)), "/m/Series A");
        assert_eq!(attributes_changed(&tags), Some(Changed::Paths(vec![PathBuf::from("/m/Series A")])));
        assert!(!relevant(&tags, &[]), "a folder's tags do not change the library");
        let label = ev(EventKind::Modify(ModifyKind::Metadata(MetadataKind::Other)), "/m/Series A");
        assert_eq!(attributes_changed(&label), Some(Changed::Paths(vec![PathBuf::from("/m/Series A")])));
        let owner = ev(EventKind::Modify(ModifyKind::Metadata(MetadataKind::Ownership)), "/m/Series A");
        assert_eq!(attributes_changed(&owner), None);
        assert_eq!(attributes_changed(&ev(EventKind::Create(CreateKind::File), "/m/a.jpg")), None);
        let lost = notify::Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
        assert_eq!(attributes_changed(&lost), Some(Changed::Unknown));
    }

    #[test]
    fn only_media_and_folder_changes_count() {
        use notify::event::{AccessKind, CreateKind, RemoveKind};
        let ev = |kind, p: &str| notify::Event::new(kind).add_path(PathBuf::from(p));
        assert!(relevant(&ev(EventKind::Create(CreateKind::File), "/a/b.png"), &[]));
        assert!(!relevant(&ev(EventKind::Create(CreateKind::File), "/a/b.txt"), &[]));
        // A new folder, whose first files may come before its own watch.
        assert!(relevant(&ev(EventKind::Create(CreateKind::Folder), "/a/Album"), &[]));
        assert!(!relevant(&ev(EventKind::Access(AccessKind::Any), "/a/b.png"), &[]));
        assert!(relevant(&ev(EventKind::Remove(RemoveKind::Folder), "/a/old"), &[]));
    }

    #[test]
    fn changes_the_system_lost_track_of_ask_for_a_rescan() {
        use notify::event::Flag;
        // What notify sends when Windows' change buffer ran over: no path.
        let lost = notify::Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert!(relevant(&lost, &[PathBuf::from("/home/u/AppData/Local/rosier")]));
        assert!(!relevant(&notify::Event::new(EventKind::Other), &[]));
    }

    #[test]
    fn changes_in_rosiers_own_folders_do_not_count() {
        use notify::event::{CreateKind, RemoveKind};
        let own = [PathBuf::from("/home/u/AppData/Local/rosier")];
        let ev = |kind, p: &str| notify::Event::new(kind).add_path(PathBuf::from(p));
        assert!(!relevant(&ev(EventKind::Create(CreateKind::File), "/home/u/AppData/Local/rosier/cache/ab.jpg"), &own));
        assert!(!relevant(&ev(EventKind::Remove(RemoveKind::Folder), "/home/u/AppData/Local/rosier/cache"), &own));
        assert!(relevant(&ev(EventKind::Create(CreateKind::File), "/home/u/Pictures/a.jpg"), &own));
        // A sibling whose name only starts the same is not rosier's.
        assert!(relevant(&ev(EventKind::Create(CreateKind::File), "/home/u/AppData/Local/rosier-old/a.jpg"), &own));
    }

    #[test]
    fn a_folder_missing_at_start_is_noticed_when_it_comes() {
        let temp = rosier_media::test_dir::TempDir::new("watch-later");
        let dir = temp.join("drive");
        let (w, _rx, _tagged) = Watch::start(vec![dir.clone()], Vec::new());
        assert!(w.ready().recv_blocking().is_err());
        assert!(!w.missed_one_is_back().unwrap()(), "still not there");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(w.missed_one_is_back().unwrap()(), "plugged in: time to watch it");
    }

    #[test]
    fn a_folder_gone_while_watched_is_noticed_when_it_is_back() {
        let temp = rosier_media::test_dir::TempDir::new("watch-again");
        let dir = temp.0.clone();
        let (w, _rx, _tagged) = Watch::start(vec![dir.clone()], Vec::new());
        assert!(w.ready().recv_blocking().is_err());
        assert!(!w.missed_one_is_back().unwrap()(), "watched");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!w.missed_one_is_back().unwrap()(), "taken out");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(w.missed_one_is_back().unwrap()(), "plugged in again: time to watch it");
    }

    #[test]
    fn a_folder_a_scan_found_gone_is_noticed_when_it_is_back() {
        let temp = rosier_media::test_dir::TempDir::new("watch-lost");
        let dir = temp.0.clone();
        let (w, _rx, _tagged) = Watch::start(vec![dir.clone()], Vec::new());
        assert!(w.ready().recv_blocking().is_err());
        // Taken out and plugged in again between two looks.
        w.lost(&dir);
        assert!(w.missed_one_is_back().unwrap()(), "plugged in again: time to watch it");
    }

    /// A folder left on the device above it, by a drive taken out of its fixed
    /// mount point, is not read again, as its files would be taken for gone. It
    /// waits to be on another device, as when the drive is back.
    #[test]
    fn a_drive_taken_out_of_its_mount_point_waits_to_be_back() {
        let temp = rosier_media::test_dir::TempDir::new("watch-device");
        let dir = temp.0.clone();
        let dirs = std::slice::from_ref(&dir);
        let unwatched = Mutex::new(Vec::new());
        let now = device(&dir).unwrap();
        assert!(!missed_one_is_back(dirs, &unwatched, &Mutex::new(vec![(dir.clone(), now)])), "where it was");
        // Watched on the drive, the folder is now on the disk above it.
        let homes = Mutex::new(vec![(dir.clone(), now.wrapping_add(1))]);
        assert!(!missed_one_is_back(dirs, &unwatched, &homes), "taken out: not read");
        assert!(unwatched.lock().unwrap().iter().any(|u| u.dir == dir && u.away), "noted as away");
        assert!(!missed_one_is_back(dirs, &unwatched, &homes), "still on the disk above it");
    }

    /// A folder still left as an empty mount point when the watch starts
    /// again (another source came back) stays away.
    #[test]
    fn a_folder_away_stays_away_when_the_watch_starts_again() {
        let temp = rosier_media::test_dir::TempDir::new("watch-away");
        let dir = temp.0.clone();
        let (w, _rx, _tagged) = Watch::start(vec![dir.clone()], vec![dir.clone()]);
        assert!(w.ready().recv_blocking().is_err());
        assert_eq!(w.away().dirs(), std::slice::from_ref(&dir), "on the device above it, as an empty mount point is");
        assert!(!w.missed_one_is_back().unwrap()(), "not back while it is");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_new_finder_tag_on_a_folder_is_reported() {
        let temp = rosier_media::test_dir::TempDir::new("watch-tags");
        let dir = temp.0.clone();
        std::fs::create_dir_all(dir.join("Series")).unwrap();
        let (w, _rx, tagged) = Watch::start(vec![dir.clone()], Vec::new());
        assert!(w.ready().recv_blocking().is_err());
        use crate::folder_colors::{Change, Color, change};
        change(&dir.join("t.db"), &dir.join("Series"), Change::Put(Color::Red))().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let paths = loop {
            if let Ok(Changed::Paths(paths)) = tagged.try_recv() {
                break paths;
            }
            assert!(Instant::now() < deadline, "no tag change reported");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(paths.contains(&dir.join("Series")), "{paths:?}");
    }

    #[test]
    fn new_files_are_reported() {
        let temp = rosier_media::test_dir::TempDir::new("watch");
        let dir = temp.0.clone();
        let (w, rx, _tagged) = Watch::start(vec![dir.clone()], Vec::new());
        assert!(w.ready().recv_blocking().is_err(), "ready closes once registered");
        std::fs::write(dir.join("new.jpg"), b"x").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while rx.try_recv().is_err() {
            assert!(Instant::now() < deadline, "no change reported");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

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

/// How long the folders must be quiet before a rescan.
const QUIET: Duration = Duration::from_millis(400);
/// A rescan happens at least this often during a long burst.
const MAX_WAIT: Duration = Duration::from_secs(2);

/// What one watched change asks for.
#[derive(Debug)]
enum Change {
    /// Files came, changed or went: a rescan.
    Files,
    /// Extended attributes or Finder info changed. Finder keeps a folder's
    /// tags in the first and its label in the second.
    Attributes(Changed),
}

/// Where extended attributes changed.
#[derive(Debug, PartialEq)]
pub enum Changed {
    Paths(Vec<PathBuf>),
    /// The system lost track of the changes: anywhere in the folders.
    Unknown,
}

pub struct Watch {
    dirs: Vec<PathBuf>,
    /// The watcher, once its thread has registered every folder. Dropping
    /// the Watch drops it (or the thread does, if it finishes later), which
    /// stops watching and ends the gathering thread.
    _watcher: Arc<Mutex<Option<notify::RecommendedWatcher>>>,
    /// Closed when every folder is registered (or could not be).
    ready: async_channel::Receiver<()>,
    /// Folders that could not be watched when it started (a drive not
    /// plugged in, say).
    unwatched: Arc<Mutex<Vec<PathBuf>>>,
}

impl Watch {
    /// Starts watching `dirs` and their subfolders. The first receiver gets
    /// one message per burst of changes to the files, the second where
    /// extended attributes changed in a burst. Registering walks
    /// every subfolder (a tenth of a second for a large library), so it
    /// runs on its own thread: the window does not wait for it. `ready`
    /// says when it ends.
    pub fn start(dirs: Vec<PathBuf>) -> (Watch, async_channel::Receiver<()>, async_channel::Receiver<Changed>) {
        let (tx, rx) = async_channel::bounded(1);
        let (attributes_tx, attributes_rx) = async_channel::unbounded();
        let (ev_tx, ev_rx) = mpsc::channel::<Change>();
        let (ready_tx, ready) = async_channel::bounded::<()>(1);
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        let to_watch = dirs.clone();
        let unwatched = Arc::new(Mutex::new(Vec::new()));
        let failed = unwatched.clone();
        std::thread::Builder::new()
            .name("rosier-watch-setup".into())
            .spawn(move || {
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
        (Watch { dirs, _watcher: slot, ready, unwatched }, rx, attributes_rx)
    }

    /// Whether a folder that could not be watched when this started is
    /// there now (a drive plugged in since): then it is time to start
    /// again.
    pub fn missed_one_is_back(&self) -> bool {
        self.unwatched.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|d| d.is_dir())
    }

    /// Ends (with an error) once every folder is registered: a scan that
    /// starts after it misses no change.
    pub fn ready(&self) -> async_channel::Receiver<()> {
        self.ready.clone()
    }

    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }
}

/// A watcher on `dirs` and their subfolders whose events go to `events`;
/// None when the system has none to give.
fn register(
    events: mpsc::Sender<Change>,
    dirs: &[PathBuf],
    unwatched: &Mutex<Vec<PathBuf>>,
) -> Option<notify::RecommendedWatcher> {
    let own = crate::media::own_dirs();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(e) = res else { return };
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
                unwatched.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(d.clone());
            }
        }
    }
    Some(w)
}

/// Whether an event can change what the library holds: a picture or video
/// came, changed or went, or a folder was renamed or removed. Not when it
/// happened only in rosier's own folders (`own`): writing a thumbnail
/// would ask for a rescan, which the scan leaves out anyway. Always when
/// the system lost track of the changes (Windows' change buffer ran over
/// during a large copy, Linux's inotify queue filled up, macOS asked for
/// the subfolders to be scanned): the event names no file, and only a
/// rescan finds what changed.
fn relevant(e: &notify::Event, own: &[PathBuf]) -> bool {
    if e.need_rescan() {
        return true;
    }
    if !e.paths.is_empty() && e.paths.iter().all(|p| crate::media::in_own_dirs(p, own)) {
        return false;
    }
    match e.kind {
        EventKind::Access(_) | EventKind::Other => false,
        EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_)) => true,
        // A new folder: files written into it before its own watch was set
        // up (an importer making an album and its pictures at once) report
        // nothing, so the scan finds them.
        EventKind::Create(notify::event::CreateKind::Folder) => true,
        _ => e.paths.iter().any(|p| crate::media::kind_of(p).is_some()),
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

/// Turns bursts of events into single messages until either side closes:
/// one rescan request, and one of where attributes changed, each path once.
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

    #[test]
    fn a_burst_of_events_asks_for_one_rescan() {
        let (ev_tx, ev_rx) = mpsc::channel();
        let (tx, rx) = async_channel::bounded(1);
        let (tags_tx, tags_rx) = async_channel::unbounded();
        let t = std::thread::spawn(move || {
            gather(&ev_rx, &tx, &tags_tx, Duration::from_millis(50), Duration::from_secs(5))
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
    /// tags several folders at once: one list, each folder once, and no
    /// rescan for it.
    #[test]
    fn a_burst_of_attribute_changes_names_each_folder_once() {
        let (ev_tx, ev_rx) = mpsc::channel();
        let (tx, rx) = async_channel::bounded(1);
        let (tags_tx, tags_rx) = async_channel::unbounded();
        let t = std::thread::spawn(move || {
            gather(&ev_rx, &tx, &tags_tx, Duration::from_millis(50), Duration::from_secs(5))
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
        let dir = std::env::temp_dir().join(format!("rosier-watch-later-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (w, _rx, _tagged) = Watch::start(vec![dir.clone()]);
        assert!(w.ready().recv_blocking().is_err());
        assert!(!w.missed_one_is_back(), "still not there");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(w.missed_one_is_back(), "plugged in: time to watch it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_new_finder_tag_on_a_folder_is_reported() {
        let dir = std::env::temp_dir().join(format!("rosier-watch-tags-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Series")).unwrap();
        let (w, _rx, tagged) = Watch::start(vec![dir.clone()]);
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
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_files_are_reported() {
        let dir = std::env::temp_dir().join(format!("rosier-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (w, rx, _tagged) = Watch::start(vec![dir.clone()]);
        assert!(w.ready().recv_blocking().is_err(), "ready closes once registered");
        std::fs::write(dir.join("new.jpg"), b"x").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while rx.try_recv().is_err() {
            assert!(Instant::now() < deadline, "no change reported");
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

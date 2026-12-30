//! Hard disks, which read one file after another faster than many at once.
//!
//! The thumbnail workers each read a picture whole. Side by side on a hard disk
//! they send its head back and forth. 60 photos of 3.7 MB took 3.6 s read 28 at
//! once and 2.6 s one at a time, and the first of them came after 0.5 s and
//! 0.07 s. So on such a disk they take turns to read, and still decode side by
//! side. Any other disk is read as before.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Instant;

/// The bytes a second from which a read did not come off a hard disk. It was
/// in the system's cache, or the drive is an SSD behind a USB bridge that says
/// it spins, which many do.
const NOT_SPINNING: f64 = 300e6;
/// How many read at once while reads come that fast.
const SIDE_BY_SIDE: usize = 16;
/// A read shorter than this says little about how fast the disk is.
const TELLING: u64 = 256 << 10;

/// The line in which the readers of one hard disk wait.
pub struct Line {
    state: Mutex<State>,
    moved: Condvar,
}

struct State {
    /// The next number given out, and the lowest not let in yet. Readers go in
    /// the order they came, which is the order of the tiles.
    next: u64,
    serving: u64,
    reading: usize,
    /// How many may read at once, by how fast the last read came.
    wide: usize,
    /// Closed once nobody reads or waits to, for `when_free`.
    free: Option<async_channel::Sender<()>>,
    until: Option<async_channel::Receiver<()>>,
}

impl State {
    fn busy(&self) -> bool {
        self.reading > 0 || self.serving != self.next
    }
}

impl Line {
    pub const fn new() -> Line {
        Line {
            state: Mutex::new(State { next: 0, serving: 0, reading: 0, wide: 1, free: None, until: None }),
            moved: Condvar::new(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `read` in turn. It returns how many bytes it read.
    pub fn take_turn(&self, read: impl FnOnce() -> u64) {
        let mut st = self.state();
        let number = st.next;
        st.next += 1;
        while st.serving != number || st.reading >= st.wide {
            st = self.moved.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.serving += 1;
        st.reading += 1;
        drop(st);
        self.moved.notify_all();
        let leave = Leave(self);
        let since = Instant::now();
        let bytes = read();
        if bytes >= TELLING {
            let fast = bytes as f64 / since.elapsed().as_secs_f64().max(1e-9) >= NOT_SPINNING;
            self.state().wide = if fast { SIDE_BY_SIDE } else { 1 };
        }
        drop(leave);
    }

    /// Waits, off any thread, until nobody reads or waits to. At once when that
    /// is so already.
    pub async fn when_free(&self) {
        let until = {
            let mut st = self.state();
            if !st.busy() {
                return;
            }
            if st.until.is_none() {
                let (free, until) = async_channel::bounded(1);
                (st.free, st.until) = (Some(free), Some(until));
            }
            st.until.clone()
        };
        if let Some(until) = until {
            // Nothing is sent. It ends when the other end is dropped.
            let _ = until.recv().await;
        }
    }
}

/// A reader leaves the line when its read panics, too.
struct Leave<'a>(&'a Line);

impl Drop for Leave<'_> {
    fn drop(&mut self) {
        let mut st = self.0.state();
        st.reading -= 1;
        let free = if st.busy() { None } else { (st.free.take(), st.until.take()).0 };
        drop(st);
        // Outside the lock, as it wakes who waits.
        drop(free);
        self.0.moved.notify_all();
    }
}

/// The line of the hard disk `path` is on. None when it is on anything else, or
/// when the system does not tell.
///
/// Asked once for each folder, and each disk is asked about once.
pub fn line_of(path: &Path) -> Option<&'static Line> {
    static FOLDERS: OnceLock<Mutex<HashMap<PathBuf, Option<&'static Line>>>> = OnceLock::new();
    static DISKS: Mutex<Vec<(String, Option<&'static Line>)>> = Mutex::new(Vec::new());
    let folder = path.parent()?;
    let folders = FOLDERS.get_or_init(Default::default);
    if let Some(line) = folders.lock().unwrap_or_else(|e| e.into_inner()).get(folder) {
        return *line;
    }
    let disk = disk_of(folder)?;
    let line = {
        let mut disks = DISKS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, line)) = disks.iter().find(|(d, _)| *d == disk) {
            *line
        } else {
            // Every disk does in the tests, so that they go the longer way on any
            // computer.
            let line = (cfg!(test) || spins(&disk)).then(|| &*Box::leak(Box::new(Line::new())));
            log::info!("the disk {disk} {}", if line.is_some() { "spins" } else { "does not" });
            disks.push((disk, line));
            line
        }
    };
    folders.lock().unwrap_or_else(|e| e.into_inner()).insert(folder.to_path_buf(), line);
    line
}

/// Reads `path` to the end, so that the system has it in memory when it is
/// read again to be decoded. Returns how many bytes it is.
///
/// The bytes are not kept here. That spares every decoder a way of its own to
/// take them, and costs one copy, a millisecond for a photo.
pub fn into_cache(path: &Path) -> u64 {
    let Ok(mut file) = std::fs::File::open(path) else { return 0 };
    let mut buffer = vec![0; 1 << 20];
    let mut bytes = 0;
    while let Ok(n @ 1..) = file.read(&mut buffer) {
        bytes += n as u64;
    }
    bytes
}

/// What tells the disk `folder` is on from the others: the numbers of its
/// device.
#[cfg(target_os = "linux")]
fn disk_of(folder: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    let device = std::fs::metadata(folder).ok()?.dev();
    Some(format!("{}:{}", libc::major(device), libc::minor(device)))
}

#[cfg(target_os = "linux")]
fn spins(disk: &str) -> bool {
    let block = Path::new("/sys/dev/block");
    let of_device = block.join(disk);
    if of_device.exists() {
        return spins_in(&of_device);
    }
    // Btrfs gives its files a device of their own, in no list of disks. The
    // list of mounts has it with the partition it is on.
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    mounted_from(&mounts, disk)
        .and_then(|partition| std::fs::metadata(partition).ok())
        .map(|md| std::os::unix::fs::MetadataExt::rdev(&md))
        .is_some_and(|d| spins_in(&block.join(format!("{}:{}", libc::major(d), libc::minor(d)))))
}

/// The partition a device number is mounted from, by the lines of
/// /proc/self/mountinfo. None for a network drive, which has no partition.
#[cfg(target_os = "linux")]
fn mounted_from<'a>(mounts: &'a str, device: &str) -> Option<&'a str> {
    mounts
        .lines()
        .filter(|l| l.split(' ').nth(2) == Some(device))
        .find_map(|l| l.split_once(" - ")?.1.split(' ').nth(1).filter(|from| from.starts_with("/dev/")))
}

/// Whether the disk of `device`, a folder of /sys/dev/block, spins. That is
/// noted at the disk, one folder above its partitions.
#[cfg(target_os = "linux")]
fn spins_in(device: &Path) -> bool {
    let Ok(device) = device.canonicalize() else { return false };
    [Some(device.as_path()), device.parent()]
        .into_iter()
        .flatten()
        .find_map(|d| std::fs::read_to_string(d.join("queue/rotational")).ok())
        .is_some_and(|said| said.trim() == "1")
}

/// What tells the disk `folder` is on from the others: the path Windows opens
/// its volume by, `\\.\D:`. None for a network drive.
#[cfg(windows)]
fn disk_of(folder: &Path) -> Option<String> {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(p)) = folder.components().next() else { return None };
    match p.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(format!(r"\\.\{}:", char::from(letter))),
        _ => None,
    }
}

/// Whether Windows says that seeking costs time on `disk`. A drive that does
/// not answer counts as one where it does if it is on USB, where most hard
/// disks do not. An SSD there is let read side by side by how fast it is.
#[cfg(windows)]
#[expect(unsafe_code, reason = "calls of kernel32")]
fn spins(disk: &str) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt as _;
    use std::os::windows::io::{FromRawHandle as _, OwnedHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
        fn DeviceIoControl(
            device: *mut c_void,
            code: u32,
            input: *const c_void,
            input_size: u32,
            output: *mut c_void,
            output_size: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
    }
    const SHARE_READ_WRITE: u32 = 3;
    const OPEN_EXISTING: u32 = 3;
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const STORAGE_ADAPTER_PROPERTY: u32 = 1;
    const SEEK_PENALTY_PROPERTY: u32 = 7;
    const BUS_TYPE_USB: u8 = 7;
    let name: Vec<u16> = std::ffi::OsStr::new(disk).encode_wide().chain([0]).collect();
    // SAFETY: `name` ends in a zero. No access is asked for, which is enough
    // for these questions and needs no administrator.
    let handle = unsafe {
        CreateFileW(name.as_ptr(), 0, SHARE_READ_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut())
    };
    if handle.is_null() || handle as isize == -1 {
        return false;
    }
    // SAFETY: the handle is open, and nothing else closes it.
    let _closes = unsafe { OwnedHandle::from_raw_handle(handle) };
    let ask = |property: u32| {
        // STORAGE_PROPERTY_QUERY: the property, a standard query, no more.
        let query = [property, 0, 0];
        let mut answer = [0u8; 64];
        let mut size = 0;
        // SAFETY: both buffers are as long as said, and outlive the call.
        let said = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                query.as_ptr().cast(),
                size_of_val(&query) as u32,
                answer.as_mut_ptr().cast(),
                answer.len() as u32,
                &raw mut size,
                std::ptr::null_mut(),
            )
        };
        (said != 0).then_some((answer, size as usize))
    };
    // DEVICE_SEEK_PENALTY_DESCRIPTOR has its answer after two numbers, and
    // STORAGE_ADAPTER_DESCRIPTOR its bus after five and four flags.
    match ask(SEEK_PENALTY_PROPERTY) {
        Some((answer, 9..)) => answer[8] != 0,
        _ => matches!(ask(STORAGE_ADAPTER_PROPERTY), Some((answer, 25..)) if answer[24] == BUS_TYPE_USB),
    }
}

/// Elsewhere the system is not asked, and every disk is read as before.
#[cfg(not(any(target_os = "linux", windows)))]
fn disk_of(_folder: &Path) -> Option<String> {
    None
}

#[cfg(not(any(target_os = "linux", windows)))]
fn spins(_disk: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;

    /// Runs `readers` reads of `bytes`, each taking `takes`, and returns the
    /// most there were at once and the order they went in.
    fn read_all(line: &Line, readers: usize, bytes: u64, takes: Duration) -> (usize, Vec<usize>) {
        let (inside, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let order = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for i in 0..readers {
                let (inside, most, order) = (&inside, &most, &order);
                s.spawn(move || {
                    line.take_turn(|| {
                        order.lock().unwrap().push(i);
                        most.fetch_max(inside.fetch_add(1, SeqCst) + 1, SeqCst);
                        std::thread::sleep(takes);
                        inside.fetch_sub(1, SeqCst);
                        bytes
                    });
                });
                // In line before the next one comes.
                while line.state().next < i as u64 + 1 {
                    std::thread::yield_now();
                }
            }
        });
        (most.into_inner(), order.into_inner().unwrap())
    }

    #[test]
    fn a_slow_disk_is_read_one_file_at_a_time_in_order() {
        let line = Line::new();
        let (most, order) = read_all(&line, 8, 1 << 20, Duration::from_millis(20));
        assert_eq!((most, order), (1, (0..8).collect()));
    }

    #[test]
    fn a_disk_that_reads_fast_is_read_side_by_side_until_it_does_not() {
        let line = Line::new();
        line.take_turn(|| 1 << 40);
        let (most, _) = read_all(&line, 8, 1 << 40, Duration::from_millis(100));
        assert!(most > 1, "{most} at once");
        line.take_turn(|| {
            std::thread::sleep(Duration::from_millis(20));
            1 << 20
        });
        assert_eq!(read_all(&line, 4, 1 << 20, Duration::from_millis(20)).0, 1);
        // A file too short to tell, or one that could not be read.
        line.take_turn(|| 0);
        assert_eq!(line.state().wide, 1);
    }

    #[test]
    fn a_read_that_panics_lets_the_next_one_in() {
        let line = Line::new();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| line.take_turn(|| panic!("a broken file"))));
        let mut read = false;
        line.take_turn(|| {
            read = true;
            0
        });
        assert!(read);
    }

    /// Whoever waits for a free line is woken by the last reader, and by no
    /// clock.
    #[test]
    fn a_line_is_free_once_its_last_reader_leaves() {
        let line = Line::new();
        gpui::block_on(line.when_free());
        std::thread::scope(|s| {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let line = &line;
            s.spawn(move || {
                line.take_turn(|| {
                    let _ = rx.recv();
                    0
                });
            });
            while line.state().reading == 0 {
                std::thread::yield_now();
            }
            let mut waits = [Box::pin(line.when_free()), Box::pin(line.when_free())];
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            for wait in &mut waits {
                assert!(wait.as_mut().poll(&mut cx).is_pending(), "waits while a picture is read");
            }
            drop(tx);
            for wait in waits {
                gpui::block_on(wait);
            }
        });
        gpui::block_on(line.when_free());
    }

    #[test]
    fn a_file_is_read_to_its_end_and_a_missing_one_is_none() {
        let dir = rosier_media::test_dir::TempDir::new("disk");
        let file = dir.join("a.jpg");
        std::fs::write(&file, vec![1; (3 << 20) + 5]).unwrap();
        assert_eq!(into_cache(&file), (3 << 20) + 5);
        assert_eq!(into_cache(&dir.join("gone.jpg")), 0);
        // Windows tells a disk by its letter, and a network drive has none.
        let nowhere = if cfg!(windows) { r"\\server\share\a.jpg".into() } else { dir.join("no such folder/a.jpg") };
        assert!(line_of(&nowhere).is_none());
        // Whatever this disk is, the answer stays.
        assert_eq!(line_of(&file).is_some(), line_of(&file).is_some());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_partition_spins_as_its_disk_does() {
        let dir = rosier_media::test_dir::TempDir::new("sys-block");
        for (disk, said) in [("sda", "1\n"), ("nvme0n1", "0\n")] {
            std::fs::create_dir_all(dir.join(disk).join("queue")).unwrap();
            std::fs::create_dir_all(dir.join(disk).join("part")).unwrap();
            std::fs::write(dir.join(disk).join("queue/rotational"), said).unwrap();
        }
        assert!(spins_in(&dir.join("sda")) && spins_in(&dir.join("sda/part")));
        assert!(!spins_in(&dir.join("nvme0n1")) && !spins_in(&dir.join("nvme0n1/part")));
        assert!(!spins_in(&dir.join("gone")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_btrfs_mount_names_its_partition_and_a_network_drive_none() {
        let mounts = "36 1 0:32 /@home /home rw,noatime shared:1 - btrfs /dev/sdb2 rw,space_cache\n\
                      41 1 0:50 / /mnt/nas rw - cifs //nas/photos rw\n\
                      42 1 8:1 / /mnt/disk rw - ext4 /dev/sda1 rw\n";
        assert_eq!(mounted_from(mounts, "0:32"), Some("/dev/sdb2"));
        assert_eq!(mounted_from(mounts, "0:50"), None);
        assert_eq!(mounted_from(mounts, "9:9"), None);
    }
}

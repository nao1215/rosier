//! Reusable, killable libmpv workers. The window's playback `Player` never uses
//! this pool.
//!
//! A helper owns its libmpv and a pipe thread. No pool lock is held while
//! spawning, doing I/O, decoding, or killing/reaping a child.

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::pixels::Bgra;

mod protocol;
use protocol::{Reply, Request};

pub const ARG: &str = "--internal-mpv-helper";
// The thumbnails' helpers plus four foreground slots (split panes, duration
// probes and hover previews), so a page of HEIC tiles never holds up the
// viewer. Bursts beyond this wait for a slot; idle helpers cost no CPU and
// are created only when actually needed.
const FOREGROUND: usize = 4;
static POOL: std::sync::LazyLock<Pool> = std::sync::LazyLock::new(|| Pool::new(thumbnail_helpers() + FOREGROUND));

/// How many helpers thumbnails may use at once on this machine.
pub(crate) fn thumbnail_helpers() -> usize {
    thumbnail_helpers_for(std::thread::available_parallelism().map_or(8, std::num::NonZero::get))
}

/// Half the cores, each decoding one picture on one thread, from four (as
/// before) to twelve, which keeps the helpers under about 1 GB.
fn thumbnail_helpers_for(cores: usize) -> usize {
    (cores / 2).clamp(4, 12)
}
/// How long a spare helper may sit unused.
///
/// Each holds 30-80 MB. A folder of HEIC thumbnails starts several, and they
/// outlived the burst for good. A library of 300 videos stayed 345 MB over its
/// usual size for the 5 s they had before. One that is needed again starts in
/// the time a thumbnail takes, beside the others.
const IDLE: Duration = Duration::from_secs(1);
/// How long the last one may, so that the next video or HEIC opens without a
/// start-up while such files are looked at.
///
/// It used to stay for good. One HEIC beside a photo, decoded ahead and never
/// looked at, then kept rosier 90 MB larger.
const LAST_IDLE: Duration = Duration::from_secs(60);
/// Whether the last one goes as soon as the others, as memory comes before
/// speed.
static KEEPS_NONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn keep_none(on: bool) {
    KEEPS_NONE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Lets spare helpers go once they have sat for `IDLE`, and the last one used
/// after `LAST_IDLE`.
fn start_reaper() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("mpv-reaper".into()).spawn(|| {
            loop {
                std::thread::sleep(IDLE / 4);
                let last = if KEEPS_NONE.load(std::sync::atomic::Ordering::Relaxed) { IDLE } else { LAST_IDLE };
                POOL.reap(Instant::now(), last);
            }
        });
    });
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// A shorter deadline for the calling thread only. The corrupt-file test
    /// tries three paths per file within its 10 s limit, while other tests on a
    /// loaded CI runner keep the real deadlines.
    pub static TEST_DEADLINE: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

fn deadline(probe: bool) -> Duration {
    #[cfg(any(test, feature = "testing"))]
    if let Some(short) = TEST_DEADLINE.get() {
        return short;
    }
    // A grab outwaits the helper's own limit by 5 s, so its error comes
    // back instead of the helper being killed and started again.
    (if probe { crate::mpv::PROBE_WAIT } else { crate::mpv::GRAB_WAIT }) + Duration::from_secs(5)
}

/// `grab_frame`, with the full size of the picture as mpv shows it (turned
/// upright by its rotation tag).
///
/// For the viewer (`viewer`), the decoder uses every core. Thumbnails, made
/// many at a time, use one each.
pub fn grab(path: &Path, start: &str, max_long: u32, viewer: bool) -> Result<(Bgra, (u32, u32))> {
    let request = Request::Grab { path: path.into(), start: start.into(), max_long, viewer };
    start_reaper();
    match POOL.call(request, deadline(false))? {
        Some(reply) => match reply.result()? {
            Reply::Image(image, full) => Ok((image, full)),
            _ => bail!("invalid decoder image reply"),
        },
        None => crate::decoder::guard(path, || super::grab_alone(path, start, max_long, viewer)),
    }
}

/// The length of the video at `path` in seconds, read without decoding.
pub fn probe_duration(path: &Path) -> Result<f64> {
    start_reaper();
    match POOL.call(Request::Probe(path.into()), deadline(true))? {
        Some(reply) => match reply.result()? {
            Reply::Duration(seconds) => Ok(seconds),
            _ => bail!("invalid decoder duration reply"),
        },
        None => crate::decoder::guard(path, || super::probe_duration_inner(&mut super::Kept::default(), path)),
    }
}

/// The size of the video at `path` the right way up, read without decoding.
pub fn probe_size(path: &Path) -> Result<(u32, u32)> {
    start_reaper();
    match POOL.call(Request::Size(path.into()), deadline(true))? {
        Some(reply) => match reply.result()? {
            Reply::Size(w, h) => Ok((w, h)),
            _ => bail!("invalid decoder size reply"),
        },
        None => crate::decoder::guard(path, || super::probe_size_inner(&mut super::Kept::default(), path)),
    }
}

fn exit(code: i32) -> ! {
    // SAFETY: this is only called inside a helper. Do not run C atexit
    // handlers or flush process-wide streams: a stuck native thread could
    // hold locks they need. The OS closes the pipes and frees the process.
    unsafe { libc::_exit(code) }
}

/// Keeps the helper out of the Dock. libmpv makes its process a regular app on
/// macOS, so each helper would get a Dock icon of its own.
#[cfg(target_os = "macos")]
fn keep_out_of_dock() {
    use std::ffi::{c_char, c_void};

    /// NSApplicationActivationPolicyProhibited, which gives no Dock icon and no
    /// menu bar.
    const PROHIBITED: isize = 2;

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn objc_msgSend();
    }

    // SAFETY: this runs on the helper's main thread before it starts any
    // other; AppKit is linked through gpui; objc_msgSend is called through the
    // exact type of each message ([NSApplication sharedApplication] returns
    // an id, [app setActivationPolicy:] takes an NSInteger and returns a
    // BOOL), as Apple requires.
    unsafe {
        let shared: extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let set_policy: extern "C" fn(*mut c_void, *const c_void, isize) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        let app = shared(objc_getClass(c"NSApplication".as_ptr()), sel_registerName(c"sharedApplication".as_ptr()));
        set_policy(app, sel_registerName(c"setActivationPolicy:".as_ptr()), PROHIBITED);
    }
}

/// Runs this process as a helper. Called before logger, optrace, CLI parsing or
/// GUI startup.
///
/// A separate reader watches EOF even while a decoder is stuck in native code,
/// so closing the app's pipes terminates the entire helper, including native
/// threads.
pub fn run() -> Result<()> {
    crate::memory::trim();
    #[cfg(target_os = "macos")]
    keep_out_of_dock();
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new().name("mpv-stdin".into()).spawn(move || {
        let mut input = std::io::stdin().lock();
        loop {
            match protocol::read_request(&mut input) {
                Ok(Some(request)) => {
                    if tx.send(request).is_err() {
                        return;
                    }
                }
                Ok(None) => exit(0),
                Err(_) => exit(1),
            }
        }
    })?;
    let mut output = std::io::stdout().lock();
    let mut kept = super::Kept::default();
    for request in rx {
        // A decoder that panics takes its player with it: `kept` is empty then.
        let result = match request {
            Request::Grab { path, start, max_long, viewer } => crate::decoder::guard(
                &path,
                AssertUnwindSafe(|| {
                    super::grab_inner(&mut kept, &path, &start, max_long, viewer)
                        .map(|(image, full)| Reply::Image(image, full))
                }),
            ),
            Request::Probe(path) => crate::decoder::guard(
                &path,
                AssertUnwindSafe(|| super::probe_duration_inner(&mut kept, &path).map(Reply::Duration)),
            ),
            Request::Size(path) => crate::decoder::guard(
                &path,
                AssertUnwindSafe(|| super::probe_size_inner(&mut kept, &path).map(|(w, h)| Reply::Size(w, h))),
            ),
            Request::Sleep(ms) => {
                std::thread::sleep(Duration::from_millis(u64::from(ms.min(120_000))));
                Ok(Reply::Duration(0.0))
            }
            Request::Exit => exit(1),
        };
        protocol::write_reply(&mut output, &result.unwrap_or_else(Reply::error))?;
    }
    Ok(())
}

fn executable() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("locating the decoder executable")?;
    #[cfg(any(test, feature = "testing"))]
    {
        // Cargo normally puts test binaries in <profile>/deps; newer Cargo
        // also uses <profile>/build/rosier/<hash>/out. Both share the normal
        // application executable in <profile>.
        let profile = exe
            .ancestors()
            .find(|dir| matches!(dir.file_name().and_then(|s| s.to_str()), Some("deps" | "build")))
            .and_then(Path::parent)
            .context("locating the Cargo profile directory")?;
        let exe = profile.join(format!("rosier{}", std::env::consts::EXE_SUFFIX));
        anyhow::ensure!(
            exe.is_file(),
            "decoder helper executable is missing: {}; run cargo test (including tests/cli.rs) or cargo build first",
            exe.display()
        );
        Ok(exe)
    }
    #[cfg(not(any(test, feature = "testing")))]
    Ok(exe)
}

struct Job {
    request: Request,
    reply: mpsc::SyncSender<Result<Reply>>,
}

struct Helper {
    child: Child,
    jobs: Option<mpsc::SyncSender<Job>>,
    io: Option<JoinHandle<()>>,
}

impl Helper {
    fn spawn(exe: &Path) -> Result<Self> {
        let mut command = Command::new(exe);
        command.arg(ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let child = command.spawn()?;
        let mut helper = Self { child, jobs: None, io: None };
        let mut input = helper.child.stdin.take().context("decoder stdin missing")?;
        let mut output = helper.child.stdout.take().context("decoder stdout missing")?;
        let (tx, rx) = mpsc::sync_channel::<Job>(1);
        helper.io = Some(std::thread::Builder::new().name("mpv-pipe".into()).spawn(move || {
            for job in rx {
                let result =
                    protocol::write_request(&mut input, &job.request).and_then(|()| protocol::read_reply(&mut output));
                let failed = result.is_err();
                let _ = job.reply.send(result);
                if failed {
                    break;
                }
            }
        })?);
        helper.jobs = Some(tx);
        Ok(helper)
    }

    fn call(&self, request: Request, timeout: Duration) -> Result<Reply> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.jobs
            .as_ref()
            .context("the decoder exited")?
            .send(Job { request, reply: tx })
            .map_err(|_| anyhow::anyhow!("the decoder exited"))?;
        // Both pipe writes and reads run on the persistent I/O thread, so
        // even a child that stops reading or sends a partial reply is bounded.
        match rx.recv_timeout(timeout) {
            Ok(result) => result.context("the decoder exited or sent an invalid reply"),
            Err(mpsc::RecvTimeoutError::Timeout) => bail!("the decoder stopped responding"),
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("the decoder exited"),
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // Killing closes the child's pipe ends and releases the I/O thread.
        // Always wait too: a timed-out helper must not leave a zombie or a
        // decoder holding a core after its pool slot becomes available.
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.jobs.take();
        if let Some(io) = self.io.take() {
            let _ = io.join();
        }
    }
}

struct State {
    count: usize,
    /// Spare helpers with when each was last used, oldest first.
    idle: Vec<(Helper, Instant)>,
}

struct Pool {
    state: Mutex<State>,
    available: Condvar,
    limit: usize,
}

impl Pool {
    const fn new(limit: usize) -> Self {
        Self { state: Mutex::new(State { count: 0, idle: Vec::new() }), available: Condvar::new(), limit }
    }

    fn acquire(&self) -> Lease<'_> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some((helper, _)) = state.idle.pop() {
                return Lease { pool: self, helper: Some(helper) };
            }
            if state.count < self.limit {
                state.count += 1;
                return Lease { pool: self, helper: None };
            }
            state = self.available.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Sends `request` to a helper and waits up to `timeout` for the reply.
    ///
    /// None means spawning failed. Only then may the caller use the original
    /// in-process path. Decode failures and timeouts must never fall back.
    fn call(&self, request: Request, timeout: Duration) -> Result<Option<Reply>> {
        self.call_with_executable(request, timeout, executable)
    }

    fn call_with_executable(
        &self,
        request: Request,
        timeout: Duration,
        executable: impl FnOnce() -> Result<PathBuf>,
    ) -> Result<Option<Reply>> {
        let mut lease = self.acquire();
        if lease.helper.is_none() {
            let exe = executable()?;
            match Helper::spawn(&exe) {
                Ok(helper) => lease.helper = Some(helper),
                Err(error) => {
                    log::warn!("could not start decoder helper, using in-process decoder: {error}");
                    return Ok(None);
                }
            }
        }
        let Some(helper) = &lease.helper else { return Ok(None) };
        let result = helper.call(request, timeout);
        if result.is_err() {
            // Reap outside the pool lock, then let Lease release the slot.
            drop(lease.helper.take());
        }
        result.map(Some)
    }
}

impl Pool {
    /// Ends the spare helpers unused for `IDLE` at `now`, and the newest once it
    /// is unused for `last`.
    fn reap(&self, now: Instant, last: Duration) {
        let gone: Vec<Helper> = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let newest = state.idle.len().saturating_sub(1);
            let old = state
                .idle
                .iter()
                .enumerate()
                .take_while(|(i, (_, at))| now.duration_since(*at) >= if *i == newest { last } else { IDLE })
                .count();
            state.count -= old;
            state.idle.drain(..old).map(|(h, _)| h).collect()
        };
        if !gone.is_empty() {
            self.available.notify_all();
        }
        // Killed and waited for outside the lock.
        drop(gone);
    }
}

struct Lease<'a> {
    pool: &'a Pool,
    helper: Option<Helper>,
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut state = self.pool.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(helper) = self.helper.take() {
            state.idle.push((helper, Instant::now()));
        } else {
            state.count -= 1;
        }
        self.pool.available.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// Long enough for a helper to start on a CI machine that is busy with everything else.
    const START: Duration = Duration::from_secs(60);

    fn ping(pool: &Pool) -> u32 {
        assert!(matches!(pool.call(Request::Sleep(0), START).unwrap(), Some(Reply::Duration(0.0))));
        pool.state.lock().unwrap().idle[0].0.child.id()
    }

    #[test]
    fn thumbnails_get_half_the_cores_and_leave_the_viewer_its_helpers() {
        assert_eq!(thumbnail_helpers_for(16), 8);
        assert_eq!(thumbnail_helpers_for(32), 12, "at most twelve");
        assert_eq!(thumbnail_helpers_for(4), 4, "never fewer than four");
        assert_eq!(POOL.limit, thumbnail_helpers() + FOREGROUND);
    }

    #[test]
    fn stalled_and_exited_helpers_are_reaped_and_replaced() {
        let pool = Pool::new(1);
        let mut previous = ping(&pool);
        assert_eq!(ping(&pool), previous, "successful requests reuse the process");
        for (request, message) in [(Request::Sleep(120_000), "stopped responding"), (Request::Exit, "exited")] {
            let start = Instant::now();
            let error = pool.call(request, Duration::from_millis(100)).err().expect("failed request");
            assert!(error.to_string().contains(message), "{error:#}");
            assert!(start.elapsed() < Duration::from_secs(60), "kill/reap must also finish");
            assert_eq!(pool.state.lock().unwrap().count, 0);
            #[cfg(unix)]
            {
                // SAFETY: signal 0 only checks whether the PID still exists.
                assert_eq!(unsafe { libc::kill(previous as i32, 0) }, -1, "child must have been reaped");
                assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
            }
            let next = ping(&pool);
            assert_ne!(next, previous);
            previous = next;
        }
    }

    #[test]
    fn spare_helpers_go_after_sitting_idle_and_the_last_one_later() {
        let pool = Pool::new(3);
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| pool.call(Request::Sleep(200), START).unwrap());
            }
        });
        let idle: Vec<(u32, Instant)> =
            pool.state.lock().unwrap().idle.iter().map(|(h, since)| (h.child.id(), *since)).collect();
        let pids: Vec<u32> = idle.iter().map(|(pid, _)| *pid).collect();
        assert_eq!(pids.len(), 3);
        // One may start more than a second after the others on a busy machine.
        let (first, last) = (idle[0].1, idle[2].1);
        pool.reap(first, LAST_IDLE);
        assert_eq!(pool.state.lock().unwrap().idle.len(), 3, "nothing has sat long enough yet");
        pool.reap(last + IDLE, LAST_IDLE);
        {
            let state = pool.state.lock().unwrap();
            assert_eq!((state.idle.len(), state.count), (1, 1));
            assert_eq!(state.idle[0].0.child.id(), pids[2], "the last one used stays longer");
        }
        pool.reap(last + LAST_IDLE, LAST_IDLE);
        {
            let state = pool.state.lock().unwrap();
            assert_eq!((state.idle.len(), state.count), (0, 0));
        }
        #[cfg(unix)]
        for &pid in &pids {
            // SAFETY: signal 0 only checks whether the PID still exists.
            assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1, "the spare helper was reaped");
        }
    }

    #[test]
    fn pool_bounds_concurrency_and_returns_waiting_slots() {
        let pool = Pool::new(2);
        std::thread::scope(|scope| {
            let mut calls = Vec::new();
            for _ in 0..6 {
                let pool = &pool;
                calls.push(scope.spawn(move || {
                    assert!(matches!(pool.call(Request::Sleep(30), START).unwrap(), Some(Reply::Duration(0.0))));
                }));
            }
            for call in calls {
                call.join().unwrap();
            }
        });
        let state = pool.state.lock().unwrap();
        assert_eq!(state.count, 2);
        assert_eq!(state.idle.len(), 2);
    }

    #[test]
    fn spawn_failure_allows_fallback_and_releases_the_reservation() {
        let pool = Pool::new(1);
        let missing = crate::test_dir::from_root("no-such-helper/rosier");
        let reply = pool.call_with_executable(Request::Sleep(0), START, || Ok(missing)).unwrap();
        assert!(reply.is_none(), "only spawn failure requests in-process fallback");
        assert_eq!(pool.state.lock().unwrap().count, 0);
        ping(&pool);
    }

    #[test]
    fn eof_stops_a_helper_even_during_a_request() {
        let mut command = Command::new(executable().unwrap());
        command.arg(ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let child = command.spawn().unwrap();
        // Helper's Drop also cleans up if an assertion fails.
        let mut helper = Helper { child, jobs: None, io: None };
        let mut input = helper.child.stdin.take().unwrap();
        let mut output = helper.child.stdout.take().unwrap();
        protocol::write_request(&mut input, &Request::Sleep(0)).unwrap();
        assert!(matches!(protocol::read_reply(&mut output).unwrap(), Reply::Duration(0.0)));
        protocol::write_request(&mut input, &Request::Sleep(120_000)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        drop(input);
        let start = Instant::now();
        loop {
            if let Some(status) = helper.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "EOF must interrupt the sleeping request");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn helpers_match_in_process_decodes_and_reuse_after_decode_errors() {
        if !super::super::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let pool = Pool::new(1);
        let pid = ping(&pool);
        let reply = pool.call(Request::Probe("/no/such/video.webm".into()), START).unwrap().unwrap();
        assert!(reply.result().is_err());
        assert_eq!(ping(&pool), pid, "an ordinary decoder error leaves a usable helper");
        let fixtures = crate::test_dir::from_root("tests/fixtures");
        for (name, start) in [
            ("still.avif", "0"),
            ("still.heic", "0"),
            ("still.jxl", "0"),
            ("clip.webm", "10%"),
            ("heif/color_grid_alpha_grid_tile_shared_in_dimg.avif", "0"),
        ] {
            for viewer in [false, true] {
                let path = fixtures.join(name);
                let (expected, full) = super::super::grab_alone(&path, start, 128, viewer).unwrap();
                let request = Request::Grab { path, start: start.into(), max_long: 128, viewer };
                let reply = pool.call(request, Duration::from_secs(15)).unwrap().unwrap().result().ok().unwrap();
                let Reply::Image(actual, actual_full) = reply else { panic!("image reply") };
                assert_eq!(actual_full, full, "{name}, viewer={viewer}");
                assert_eq!((actual.width, actual.height), (expected.width, expected.height));
                assert_eq!(actual.pixels, expected.pixels, "{name}, viewer={viewer}");
            }
        }
        assert_eq!(ping(&pool), pid);
    }

    #[test]
    #[ignore = "manual latency comparison, prints warmed in-process and helper timings"]
    fn compare_warm_decode_latency() {
        // Run with MALLOC_ARENA_MAX=2 MIMALLOC_PURGE_DELAY=0: the test
        // harness skips main's trim_memory(), unlike the app and helper.
        if !super::super::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let pool = Pool::new(1);
        let fixtures = std::env::var_os("ROSIER_MPV_BENCH_DIR")
            .map_or_else(|| crate::test_dir::from_root("tests/fixtures"), PathBuf::from);
        let stem = std::env::var("ROSIER_MPV_BENCH_STEM").unwrap_or_else(|_| "still".into());
        for extension in ["heic", "avif", "jxl"] {
            let path = fixtures.join(format!("{stem}.{extension}"));
            if !path.exists() {
                continue;
            }
            for (max_long, viewer) in [(640, false), (1920, true)] {
                let decode = |helper| {
                    let start = Instant::now();
                    if helper {
                        let request = Request::Grab { path: path.clone(), start: "0".into(), max_long, viewer };
                        let reply = pool.call(request, Duration::from_secs(15)).unwrap().unwrap();
                        assert!(reply.result().is_ok());
                    } else {
                        super::super::grab_alone(&path, "0", max_long, viewer).unwrap();
                    }
                    start.elapsed().as_secs_f64() * 1000.0
                };
                let cold = decode(true);
                decode(false);
                let (mut local, mut remote) = (Vec::new(), Vec::new());
                for i in 0..40 {
                    // Alternate ordering to avoid favoring the second decode.
                    if i % 2 == 0 {
                        local.push(decode(false));
                        remote.push(decode(true));
                    } else {
                        remote.push(decode(true));
                        local.push(decode(false));
                    }
                }
                local.sort_by(f64::total_cmp);
                remote.sort_by(f64::total_cmp);
                eprintln!(
                    "{extension} {max_long}px viewer={viewer}: first helper {cold:.2} ms; warm median local {:.2} / helper {:.2} ms; p95 local {:.2} / helper {:.2} ms",
                    local[20], remote[20], local[38], remote[38]
                );
            }
        }
    }

    /// The caller waits longer than the helper's own limit, so the helper's
    /// "timed out" comes back. The caller would otherwise kill it first and
    /// start another for the next file.
    #[test]
    fn the_caller_outwaits_the_helpers_own_limit() {
        assert!(super::deadline(false) > crate::mpv::GRAB_WAIT);
        assert!(super::deadline(true) > crate::mpv::PROBE_WAIT);
    }
}

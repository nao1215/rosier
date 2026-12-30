//! Minimal binding to libmpv's client and software render API.
//!
//! rosier draws video itself inside split-view panes, so it asks mpv for BGRA
//! frames at the size it needs ("sw" render API) instead of letting mpv open
//! a window. The same path makes video thumbnails, so users do not need the
//! ffmpeg command.

#![expect(unsafe_code, reason = "the binding to libmpv")]

use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::path::Path;
use std::ptr;
use std::time::Duration;

use anyhow::{Result, bail};

use crate::pixels::Bgra;

mod grab;
pub mod helper;

pub use grab::grab_frame;
pub(crate) use grab::{Kept, head_of};
use grab::{grab_alone, grab_inner, probe_duration_inner, probe_size_inner};
pub use helper::keep_none;
pub(crate) use helper::thumbnail_helpers;
pub use helper::{grab, probe_duration, probe_size};

#[repr(C)]
struct MpvHandle {
    _p: [u8; 0],
}
#[repr(C)]
struct MpvRenderContext {
    _p: [u8; 0],
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvRenderParam {
    kind: c_int,
    data: *mut c_void,
}

/// How long a grab waits for a file to open in the helper. The caller waits
/// longer (see `helper::deadline`), so this one's error comes back.
pub(crate) const GRAB_WAIT: Duration = Duration::from_secs(15);

/// How long reading a video's length waits for it in the helper (see
/// `GRAB_WAIT`).
pub(crate) const PROBE_WAIT: Duration = Duration::from_secs(10);

const PARAM_INVALID: c_int = 0;
const PARAM_API_TYPE: c_int = 1;
const PARAM_SW_SIZE: c_int = 17;
const PARAM_SW_FORMAT: c_int = 18;
const PARAM_SW_STRIDE: c_int = 19;
const PARAM_SW_POINTER: c_int = 20;
const UPDATE_FRAME: u64 = 1;
const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;

const EVENT_SHUTDOWN: c_int = 1;
const EVENT_END_FILE: c_int = 7;
const EVENT_PLAYBACK_RESTART: c_int = 21;
/// libmpv's `mpv_end_file_reason` for playback stopped because of an error.
const END_FILE_REASON_ERROR: c_int = 4;
const ERROR_AO_INIT_FAILED: c_int = -14;
const ERROR_NOTHING_TO_PLAY: c_int = -16;

/// The start of libmpv's `mpv_event_end_file`.
#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
}

/// What `Player::wait_event` saw.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    #[cfg(feature = "devtools")]
    Seeking,
    /// A timeout, or an event rosier does not act on.
    Other,
    Shutdown,
    /// The file played to its end (or playback was stopped).
    Ended,
    /// The file could not be played.
    Failed,
    /// No picture or sound came since the file was opened or last sought.
    NothingLeft,
    /// Playback (re)started after loading or seeking.
    Restarted,
}

/// libmpv's functions, loaded when first needed instead of linked at build
/// time.
///
/// rosier then builds anywhere without libmpv, and the release archives ship
/// the library next to the program.
struct Api {
    _lib: libloading::Library,
    create: unsafe extern "C" fn() -> *mut MpvHandle,
    initialize: unsafe extern "C" fn(*mut MpvHandle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut MpvHandle),
    set_option_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    free: unsafe extern "C" fn(*mut c_void),
    command: unsafe extern "C" fn(*mut MpvHandle, *mut *const c_char) -> c_int,
    wait_event: unsafe extern "C" fn(*mut MpvHandle, c_double) -> *mut MpvEvent,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    render_context_create:
        unsafe extern "C" fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut MpvRenderParam) -> c_int,
    render_context_update: unsafe extern "C" fn(*mut MpvRenderContext) -> u64,
    render_context_render: unsafe extern "C" fn(*mut MpvRenderContext, *mut MpvRenderParam) -> c_int,
    render_context_free: unsafe extern "C" fn(*mut MpvRenderContext),
}

/// The libmpv files to try, most specific first. A copy next to the executable
/// (or in the app bundle's Frameworks folder on macOS) wins over the system's.
fn candidates() -> Vec<std::path::PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll", "mpv-1.dll"]
    } else if cfg!(target_os = "macos") {
        &["libmpv.2.dylib", "libmpv.dylib"]
    } else {
        &["libmpv.so.2", "libmpv.so.1", "libmpv.so"]
    };
    let mut out = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        for n in names {
            out.push(dir.join(n));
            if cfg!(target_os = "macos") {
                out.push(dir.join("../Frameworks").join(n));
            }
            // The AppImage keeps its libraries in usr/lib beside usr/bin.
            if cfg!(target_os = "linux") {
                out.push(dir.join("../lib").join(n));
            }
        }
    }
    if cfg!(target_os = "macos") {
        for prefix in ["/opt/homebrew/lib", "/usr/local/lib"] {
            out.extend(names.iter().map(|n| std::path::Path::new(prefix).join(n)));
        }
    }
    // Bare names: the system's normal library search.
    out.extend(names.iter().map(std::path::PathBuf::from));
    out
}

fn load() -> Result<Api, String> {
    let mut last = String::from("not found");
    for path in candidates() {
        // SAFETY: loading libmpv runs only its library initializers.
        let lib = match unsafe { libloading::Library::new(&path) } {
            Ok(lib) => lib,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        macro_rules! sym {
            ($name:literal) => {
                // SAFETY: the signature matches libmpv's client.h / render.h.
                *unsafe { lib.get(concat!($name, "\0").as_bytes()) }.map_err(|e| e.to_string())?
            };
        }
        let api = Api {
            create: sym!("mpv_create"),
            initialize: sym!("mpv_initialize"),
            terminate_destroy: sym!("mpv_terminate_destroy"),
            set_option_string: sym!("mpv_set_option_string"),
            set_property_string: sym!("mpv_set_property_string"),
            get_property: sym!("mpv_get_property"),
            free: sym!("mpv_free"),
            command: sym!("mpv_command"),
            wait_event: sym!("mpv_wait_event"),
            error_string: sym!("mpv_error_string"),
            render_context_create: sym!("mpv_render_context_create"),
            render_context_update: sym!("mpv_render_context_update"),
            render_context_render: sym!("mpv_render_context_render"),
            render_context_free: sym!("mpv_render_context_free"),
            _lib: lib,
        };
        return Ok(api);
    }
    Err(format!("libmpv could not be loaded ({last})"))
}

/// libmpv, loaded the first time anything needs it, with its silent first
/// player made at once. A picture-only start never pays for loading it.
fn api() -> Result<&'static Api> {
    use std::sync::OnceLock;
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    let api = API.get_or_init(load).as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
    quiet_logging(api);
    Ok(api)
}

fn err(code: c_int) -> String {
    match api() {
        // SAFETY: mpv_error_string returns a static C string.
        Ok(a) => unsafe { CStr::from_ptr((a.error_string)(code)) }.to_string_lossy().into_owned(),
        Err(e) => e.to_string(),
    }
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

/// `path` as mpv's `loadfile` takes it, with its own bytes on Unix, where a
/// name need not be UTF-8 (a lossy copy could name another file).
fn path_arg(path: &std::path::Path) -> CString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        CString::new(path.as_os_str().as_bytes()).unwrap_or_default()
    }
    #[cfg(not(unix))]
    cstr(&path.to_string_lossy())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackKind {
    Audio,
    Sub,
}

/// An audio or subtitle track of the playing file.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub kind: TrackKind,
    pub id: i64,
    pub lang: Option<String>,
    pub title: Option<String>,
    pub selected: bool,
}

/// What FFmpeg may read through. %16% is the length of the list, which has
/// mpv's own separator in it.
const LOCAL_ONLY: &str = "protocol_whitelist=%16%file,crypto,data";

/// How many tracks there are, and the ids of the audio and subtitles that play
/// (see `Player::track_state`).
pub(crate) type TrackState = (i64, [Option<i64>; 4]);

/// One mpv player that renders into memory.
pub(crate) struct Player {
    api: &'static Api,
    h: *mut MpvHandle,
    rctx: *mut MpvRenderContext,
}

// SAFETY: mpv's client API may be called from any thread, so a player can
// move to another one.
unsafe impl Send for Player {}
// SAFETY: the render context and mpv_wait_event are only ever used by one
// thread (the thumbnail caller or a video thread). Other threads only send
// commands and read or set properties, which mpv locks itself.
unsafe impl Sync for Player {}

/// A type mpv_get_property writes a property's value as.
///
/// # Safety
///
/// `FORMAT` must be the mpv format whose value has this type's layout.
unsafe trait Property: Default {
    const FORMAT: c_int;
}

// SAFETY: MPV_FORMAT_INT64 is an int64_t.
unsafe impl Property for i64 {
    const FORMAT: c_int = FORMAT_INT64;
}

// SAFETY: MPV_FORMAT_DOUBLE is a double.
unsafe impl Property for f64 {
    const FORMAT: c_int = FORMAT_DOUBLE;
}

// SAFETY: MPV_FORMAT_FLAG is an int, 0 or 1.
unsafe impl Property for c_int {
    const FORMAT: c_int = FORMAT_FLAG;
}

impl Player {
    /// Creates a player. `opts` are mpv options set before initialization.
    pub fn new(opts: &[(&str, &str)]) -> Result<Self> {
        let api = api()?;
        // SAFETY: mpv_create takes nothing and returns null when it fails.
        let h = unsafe { (api.create)() };
        if h.is_null() {
            bail!("mpv_create failed");
        }
        let mut p = Player { api, h, rctx: ptr::null_mut() };
        let base = [
            ("vo", "libmpv"),
            // What the volume mixer of the system calls the sound. It named
            // the video, also in private mode and with the window locked.
            ("title", "Rosier"),
            // mpv goes by what a file holds, not by its name: a playlist
            // named clip.mp4 made it fetch the address in it, for a
            // thumbnail too. The first is for what mpv opens itself, the
            // second for what a format such as HLS leads to.
            ("stream-lavf-o", LOCAL_ONLY),
            ("demuxer-lavf-o", LOCAL_ONLY),
        ];
        for (k, v) in BARE.iter().chain(&base).chain(opts) {
            p.option(k, v)?;
        }
        for (k, v) in NO_BUILT_IN_SCRIPTS {
            // Refused by an mpv built without the script.
            let _ = p.option(k, v);
        }
        let own_output = opts.iter().any(|(k, _)| *k == "ao");
        if let Some(lists) = audio_outputs().filter(|_| !own_output) {
            // The first list this mpv takes.
            let _ = lists.iter().any(|list| p.option("ao", list).is_ok());
        }
        // Tests decode real audio tracks without connecting to the user's
        // sound server, whose sockets may be visible but sandboxed.
        #[cfg(any(test, feature = "testing"))]
        if !own_output {
            p.option("ao", "null")?;
        }
        // SAFETY: the handle is live and not initialized yet.
        let rc = unsafe { (p.api.initialize)(p.h) };
        if rc < 0 {
            bail!("mpv_initialize: {}", err(rc));
        }
        // The render context must exist before a file is loaded.
        let api = cstr("sw");
        let mut params = [
            MpvRenderParam { kind: PARAM_API_TYPE, data: api.as_ptr() as *mut c_void },
            MpvRenderParam { kind: PARAM_INVALID, data: ptr::null_mut() },
        ];
        // SAFETY: the list ends with PARAM_INVALID, and it and the name in it
        // outlive the call.
        let rc = unsafe { (p.api.render_context_create)(&mut p.rctx, p.h, params.as_mut_ptr()) };
        if rc < 0 {
            bail!("mpv_render_context_create: {}", err(rc));
        }
        Ok(p)
    }

    /// Sets an option, before the player is initialized.
    fn option(&self, name: &str, value: &str) -> Result<()> {
        let (k, v) = (cstr(name), cstr(value));
        // SAFETY: the handle is live, and mpv copies both strings.
        let rc = unsafe { (self.api.set_option_string)(self.h, k.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            bail!("mpv option {name}: {}", err(rc));
        }
        Ok(())
    }

    /// Runs an mpv command, its name first.
    pub fn command(&self, args: &[&str]) -> Result<()> {
        self.command_c(args.iter().map(|a| cstr(a)).collect(), args.first().copied())
    }

    /// `loadfile` for the file at `path`.
    pub(crate) fn load_file(&self, path: &std::path::Path) -> Result<()> {
        self.command_c(vec![cstr("loadfile"), path_arg(path)], Some("loadfile"))
    }

    fn command_c(&self, owned: Vec<CString>, name: Option<&str>) -> Result<()> {
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        // SAFETY: the list ends with a null, and the strings it points to are
        // in `owned`, which outlives the call.
        let rc = unsafe { (self.api.command)(self.h, ptrs.as_mut_ptr()) };
        if rc < 0 {
            bail!("mpv {name:?}: {}", err(rc));
        }
        Ok(())
    }

    /// Sets the property `name` of a player that is running.
    pub fn set(&self, name: &str, value: &str) -> Result<()> {
        let (k, v) = (cstr(name), cstr(value));
        // SAFETY: the handle is live, and mpv copies both strings.
        let rc = unsafe { (self.api.set_property_string)(self.h, k.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            bail!("mpv set {name}: {}", err(rc));
        }
        Ok(())
    }

    /// The property `name`, or None when mpv has no value for it now.
    fn get<T: Property>(&self, name: &str) -> Option<T> {
        let k = cstr(name);
        let mut v = T::default();
        // SAFETY: mpv writes a value of `T::FORMAT`, which is what a `T` is.
        let rc = unsafe { (self.api.get_property)(self.h, k.as_ptr(), T::FORMAT, (&raw mut v).cast()) };
        (rc >= 0).then_some(v)
    }

    fn get_i64(&self, name: &str) -> Option<i64> {
        self.get(name)
    }

    pub(crate) fn get_flag(&self, name: &str) -> Option<bool> {
        self.get::<c_int>(name).map(|v| v != 0)
    }

    pub(crate) fn get_f64(&self, name: &str) -> Option<f64> {
        self.get(name)
    }

    pub(crate) fn get_string(&self, name: &str) -> Option<String> {
        let k = cstr(name);
        let mut v: *mut c_char = ptr::null_mut();
        // SAFETY: for MPV_FORMAT_STRING mpv writes a pointer to a string.
        let rc = unsafe { (self.api.get_property)(self.h, k.as_ptr(), FORMAT_STRING, (&raw mut v).cast()) };
        if rc < 0 || v.is_null() {
            return None;
        }
        // SAFETY: mpv returned a NUL-terminated string it allocated, copied
        // here.
        let out = unsafe { CStr::from_ptr(v) }.to_string_lossy().into_owned();
        // SAFETY: the string is mpv's, and nothing points to it any more.
        unsafe { (self.api.free)(v as *mut c_void) };
        Some(out)
    }

    /// The chapter playing, as mpv counts it, with -1 before the first.
    pub fn chapter(&self) -> Option<i64> {
        self.get_i64("chapter")
    }

    /// Start times of the file's chapters, in seconds.
    pub fn chapters(&self) -> Vec<f64> {
        let n = self.get_i64("chapter-list/count").unwrap_or(0);
        (0..n).filter_map(|i| self.get_f64(&format!("chapter-list/{i}/time"))).collect()
    }

    /// What `tracks` depends on, cheap to ask for: how many tracks there are,
    /// and the audio and subtitles picked and playing.
    ///
    /// A track picked plays a moment later. Until then `tracks` still marks the
    /// one before as selected.
    pub(crate) fn track_state(&self) -> TrackState {
        let ids = ["aid", "sid", "current-tracks/audio/id", "current-tracks/sub/id"];
        (self.get_i64("track-list/count").unwrap_or(0), ids.map(|name| self.get_i64(name)))
    }

    /// The file's audio and subtitle tracks, in mpv's order.
    pub fn tracks(&self) -> Vec<Track> {
        let n = self.get_i64("track-list/count").unwrap_or(0);
        (0..n)
            .filter_map(|i| {
                let kind = match self.get_string(&format!("track-list/{i}/type"))?.as_str() {
                    "audio" => TrackKind::Audio,
                    "sub" => TrackKind::Sub,
                    _ => return None,
                };
                Some(Track {
                    kind,
                    id: self.get_i64(&format!("track-list/{i}/id"))?,
                    lang: self.get_string(&format!("track-list/{i}/lang")),
                    title: self.get_string(&format!("track-list/{i}/title")),
                    selected: self.get_flag(&format!("track-list/{i}/selected")).unwrap_or(false),
                })
            })
            .collect()
    }

    /// Waits up to `timeout` for the next event.
    pub(crate) fn wait_event(&self, timeout: Duration) -> Event {
        // SAFETY: mpv returns a pointer valid until the next wait_event call
        // on this handle, and END_FILE events carry an mpv_event_end_file.
        unsafe {
            let ev = (self.api.wait_event)(self.h, timeout.as_secs_f64());
            if ev.is_null() {
                return Event::Other;
            }
            match (*ev).event_id {
                EVENT_SHUTDOWN => Event::Shutdown,
                EVENT_PLAYBACK_RESTART => Event::Restarted,
                #[cfg(feature = "devtools")]
                20 => Event::Seeking,
                EVENT_END_FILE => {
                    let end = (*ev).data as *const MpvEventEndFile;
                    if end.is_null() || (*end).reason != END_FILE_REASON_ERROR {
                        Event::Ended
                    } else if matches!((*end).error, ERROR_AO_INIT_FAILED | ERROR_NOTHING_TO_PLAY) {
                        Event::NothingLeft
                    } else {
                        Event::Failed
                    }
                }
                _ => Event::Other,
            }
        }
    }

    /// True when mpv has a new video frame to render.
    pub(crate) fn frame_ready(&self) -> bool {
        // SAFETY: a player has its render context from `new` on.
        unsafe { (self.api.render_context_update)(self.rctx) & UPDATE_FRAME != 0 }
    }

    /// How far, in clockwise degrees, the stored frame turns to stand upright,
    /// such as 90 for a phone video shot upright.
    ///
    /// Players start with `video-rotate=no`, because libmpv's software renderer
    /// fails an assertion (mp_image_crop) and aborts the whole process when it
    /// turns a frame a quarter itself. `upright` turns the rendered frame
    /// instead.
    pub(crate) fn rotation(&self) -> u32 {
        self.get_i64("video-dec-params/rotate").map_or(0, |r| r.rem_euclid(360) as u32)
    }

    /// The stored frame size, before `rotation`.
    pub(crate) fn video_size(&self) -> Option<(u32, u32)> {
        let w = self.get_i64("dwidth")?;
        let h = self.get_i64("dheight")?;
        (w > 0 && h > 0).then_some((w as u32, h as u32))
    }

    /// The decoded frame's size with its aspect corrected, before filters.
    pub fn decoded_size(&self) -> Option<(u32, u32)> {
        let w = self.get_i64("video-dec-params/dw")?;
        let h = self.get_i64("video-dec-params/dh")?;
        (w > 0 && h > 0).then_some((w as u32, h as u32))
    }

    /// The pixels of a decoded frame, which is what decoding costs.
    pub fn decoded_pixels(&self) -> Option<u64> {
        let (w, h) = (self.get_i64("video-dec-params/w")?, self.get_i64("video-dec-params/h")?);
        u64::try_from(w.checked_mul(h)?).ok().filter(|&n| n > 0)
    }

    /// Renders the current frame scaled to `w`x`h` as opaque BGRA.
    pub fn render(&self, w: u32, h: u32) -> Result<Bgra> {
        let mut size: [c_int; 2] = [w as c_int, h as c_int];
        let fmt = cstr("bgr0");
        let mut stride: usize = w as usize * 4;
        let mut pixels = vec![0u8; stride * h as usize];
        let mut params = [
            MpvRenderParam { kind: PARAM_SW_SIZE, data: size.as_mut_ptr() as *mut c_void },
            MpvRenderParam { kind: PARAM_SW_FORMAT, data: fmt.as_ptr() as *mut c_void },
            MpvRenderParam { kind: PARAM_SW_STRIDE, data: &mut stride as *mut usize as *mut c_void },
            MpvRenderParam { kind: PARAM_SW_POINTER, data: pixels.as_mut_ptr() as *mut c_void },
            MpvRenderParam { kind: PARAM_INVALID, data: ptr::null_mut() },
        ];
        // SAFETY: the list ends with PARAM_INVALID, all it points to outlives
        // the call, and `pixels` holds `h` lines of `stride` bytes.
        let rc = unsafe { (self.api.render_context_render)(self.rctx, params.as_mut_ptr()) };
        if rc < 0 {
            bail!("mpv render: {}", err(rc));
        }
        // "bgr0" leaves the 4th byte undefined; gpui expects opaque alpha.
        opaque(&mut pixels);
        Ok(Bgra { width: w, height: h, pixels })
    }
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// How many players this thread let go of, for the tests.
    pub(crate) static DROPPED_HERE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Drop for Player {
    fn drop(&mut self) {
        #[cfg(any(test, feature = "testing"))]
        DROPPED_HERE.set(DROPPED_HERE.get() + 1);
        // SAFETY: both are freed once, here, the render context first as mpv
        // asks.
        unsafe {
            if !self.rctx.is_null() {
                (self.api.render_context_free)(self.rctx);
            }
            (self.api.terminate_destroy)(self.h);
        }
    }
}

/// `frame`, rendered in its stored orientation, turned `rotation` degrees
/// clockwise (see `Player::rotation`). Other angles are left as they are.
pub fn upright(frame: Bgra, rotation: u32) -> Bgra {
    crate::orient::apply(
        frame,
        match rotation {
            90 => 6,
            180 => 3,
            270 => 8,
            _ => 1,
        },
    )
}

/// The stored size of a frame that is `upright` after turning `rotation`
/// degrees clockwise. The same function turns a stored size upright.
pub(crate) fn stored_shape(upright: (u32, u32), rotation: u32) -> (u32, u32) {
    if rotation == 90 || rotation == 270 { (upright.1, upright.0) } else { upright }
}

/// Sets the alpha byte of every BGRA pixel to 255, four bytes at a time so
/// the compiler vectorizes it (a quarter of the time at 4K).
fn opaque(pixels: &mut [u8]) {
    // SAFETY: any bytes are a valid u32; align_to_mut splits off the
    // unaligned ends, and then the byte loop below does the whole buffer.
    let (head, words, tail) = unsafe { pixels.align_to_mut::<u32>() };
    if head.is_empty() && tail.is_empty() {
        let alpha = u32::from_le_bytes([0, 0, 0, 255]);
        for w in words {
            *w |= alpha;
        }
        return;
    }
    for px in pixels.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
}

/// Hardware decoders that hand frames back to memory, for each platform.
///
/// They are VA-API (Linux), NVDEC, VideoToolbox (macOS) and D3D11VA (Windows).
/// mpv takes the first that works and decodes in software otherwise.
pub(crate) const HWDEC_COPY: &str = "vaapi-copy,nvdec-copy,videotoolbox-copy,d3d11va-copy";

/// The filter that turns HDR video (PQ or HLG) into SDR for an ordinary screen.
///
/// The software renderer converts colors but cannot tone-map, so highlights
/// above 100 nits all came out white. libplacebo (in FFmpeg) tone-maps with
/// Hable on the GPU through Vulkan. 4K60 plays every frame on 2 cores, where
/// `HDR_TO_SDR_CPU` took 9 and fell to 49 fps. The output is nv12, as BGRA made
/// it slower (four bytes a pixel back from the GPU against 1.5).
pub(crate) const HDR_TO_SDR: &str =
    "lavfi=[libplacebo=tonemapping=hable:colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv:format=nv12]";

/// `HDR_TO_SDR` on the CPU with FFmpeg's zscale and tonemap, for an FFmpeg
/// without libplacebo or a machine without Vulkan. Where FFmpeg lacks these
/// too, mpv drops the filter and the video plays without tone mapping.
pub(crate) const HDR_TO_SDR_CPU: &str = "lavfi=[zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p]";

/// The CPU chain of `HDR_TO_SDR_CPU` for a still picture.
///
/// A still is one frame, so it gains nothing from the GPU, and it comes out the
/// same on every machine. The chain keeps full color (no 4:2:0) so edges do not
/// bleed.
///
/// For a thumbnail (`shrink`) it first makes the longer side at most that. Tone
/// mapping a 12 MP picture in floats on the thumbnail's one thread took 0.7 s
/// more. The viewer's picture keeps its size, which mpv reports as the
/// picture's.
fn hdr_still_to_sdr(shrink: Option<u32>) -> String {
    let scale = shrink.map_or(String::new(), |l| {
        // Even sides: a 4:2:0 picture scaled to an odd height (5760 x 3840
        // to 640 x 427) made zscale fail on its chroma.
        format!("scale=w='min(iw,{l})':h='min(ih,{l})':force_original_aspect_ratio=decrease:force_divisible_by=2,")
    });
    format!(
        "lavfi=[{scale}zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=pc,format=gbrp]"
    )
}

/// Whether mpv's `video-params/gamma` names an HDR transfer.
pub(crate) fn is_hdr(gamma: &str) -> bool {
    matches!(gamma, "pq" | "hlg")
}

/// The audio outputs mpv may try when its own order could hang, as lists to try
/// in turn in case this libmpv lacks some of the outputs. None leaves the order
/// to mpv.
///
/// With no PipeWire server, libpipewire sometimes never returns from the failed
/// connection (it waits on a loop that does not wake). mpv then stops, and the
/// video stays black. PipeWire is left out then, and so is ALSA when its
/// default device is PipeWire's, which would play nothing anyway.
fn audio_outputs() -> Option<&'static [&'static str]> {
    if !cfg!(target_os = "linux") || pipewire_running() {
        return None;
    }
    let alsa_to_pipewire = ["/etc/alsa/conf.d", "/usr/share/alsa/alsa.conf.d"]
        .iter()
        .any(|d| Path::new(d).join("99-pipewire-default.conf").exists());
    Some(if alsa_to_pipewire {
        &["pulse,jack,sndio", "pulse"]
    } else {
        &["pulse,alsa,jack,sndio", "pulse,alsa", "alsa"]
    })
}

/// Whether a PipeWire server can be reached, with its socket where libpipewire
/// looks for it.
fn pipewire_running() -> bool {
    let env = |k| std::env::var_os(k).filter(|v| !v.is_empty());
    let name = env("PIPEWIRE_REMOTE").unwrap_or_else(|| "pipewire-0".into());
    let name = Path::new(&name);
    if name.is_absolute() {
        return name.exists();
    }
    ["PIPEWIRE_RUNTIME_DIR", "XDG_RUNTIME_DIR"]
        .into_iter()
        .filter_map(env)
        .any(|dir| Path::new(&dir).join(name).exists())
}

/// Options that make mpv a library alone, with nothing of the user's own setup,
/// no output on the terminal and no keys.
const BARE: [(&str, &str); 7] = [
    ("config", "no"),
    ("terminal", "no"),
    ("msg-level", "all=no"),
    ("load-scripts", "no"),
    ("ytdl", "no"),
    ("osc", "no"),
    ("input-default-bindings", "no"),
];

/// Options that turn off the scripts built into mpv, which `load-scripts` does
/// not cover.
///
/// Each started a Lua thread in every player, a video thumbnail's included, and
/// rosier uses none of them. An mpv too old to have one of these options
/// refuses it, and that refusal is ignored.
const NO_BUILT_IN_SCRIPTS: [(&str, &str); 8] = [
    ("load-stats-overlay", "no"),
    ("load-console", "no"),
    // The name older mpv releases give it, such as the 0.37 in Ubuntu 24.04.
    ("load-osd-console", "no"),
    ("load-auto-profiles", "no"),
    ("load-select", "no"),
    ("load-positioning", "no"),
    ("load-commands", "no"),
    ("load-context-menu", "no"),
];

/// Keeps one silent mpv instance alive for the whole process.
///
/// libmpv routes FFmpeg's log output through the first mpv instance. Once
/// that instance is destroyed while others still run (as happens when many
/// thumbnail players come and go), FFmpeg's debug lines leak to stderr. A
/// long-lived instance with all messages off keeps them quiet.
fn quiet_logging(api: &'static Api) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: the handle is this closure's alone, null is checked, and mpv
    // copies the strings. It is never destroyed, which is the point.
    ONCE.call_once(|| unsafe {
        let h = (api.create)();
        if h.is_null() {
            return;
        }
        for (k, v) in BARE.into_iter().chain(NO_BUILT_IN_SCRIPTS) {
            let (k, v) = (cstr(k), cstr(v));
            (api.set_option_string)(h, k.as_ptr(), v.as_ptr());
        }
        (api.initialize)(h);
    });
}

/// Whether libmpv can be loaded here.
pub fn can_load() -> bool {
    api().is_ok()
}

#[cfg(test)]
mod tests;

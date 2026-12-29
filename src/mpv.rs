//! Minimal binding to libmpv's client and software render API.
//!
//! rosier draws video itself inside split-view panes, so it asks mpv for BGRA
//! frames at the size it needs ("sw" render API) instead of letting mpv open
//! a window. The same path makes video thumbnails, so users do not need the
//! ffmpeg command.

use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::path::Path;
use std::ptr;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use crate::pixels::Bgra;

pub(crate) mod helper;
pub(crate) use helper::{keep_none, thumbnail_helpers};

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
pub type TrackState = (i64, [Option<i64>; 4]);

/// One mpv player that renders into memory.
pub struct Player {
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
        #[cfg(test)]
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
    pub fn load_file(&self, path: &std::path::Path) -> Result<()> {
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

    pub fn get_flag(&self, name: &str) -> Option<bool> {
        self.get::<c_int>(name).map(|v| v != 0)
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        self.get(name)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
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
    pub fn track_state(&self) -> TrackState {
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
    pub fn wait_event(&self, timeout: Duration) -> Event {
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
    pub fn frame_ready(&self) -> bool {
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
    pub fn rotation(&self) -> u32 {
        self.get_i64("video-dec-params/rotate").map_or(0, |r| r.rem_euclid(360) as u32)
    }

    /// The stored frame size, before `rotation`.
    pub fn video_size(&self) -> Option<(u32, u32)> {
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

#[cfg(test)]
thread_local! {
    /// How many players this thread let go of, for the tests.
    pub(crate) static DROPPED_HERE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Drop for Player {
    fn drop(&mut self) {
        #[cfg(test)]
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
pub fn stored_shape(upright: (u32, u32), rotation: u32) -> (u32, u32) {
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
pub const HWDEC_COPY: &str = "vaapi-copy,nvdec-copy,videotoolbox-copy,d3d11va-copy";

/// The filter that turns HDR video (PQ or HLG) into SDR for an ordinary screen.
///
/// The software renderer converts colors but cannot tone-map, so highlights
/// above 100 nits all came out white. libplacebo (in FFmpeg) tone-maps with
/// Hable on the GPU through Vulkan. 4K60 plays every frame on 2 cores, where
/// `HDR_TO_SDR_CPU` took 9 and fell to 49 fps. The output is nv12, as BGRA made
/// it slower (four bytes a pixel back from the GPU against 1.5).
pub const HDR_TO_SDR: &str =
    "lavfi=[libplacebo=tonemapping=hable:colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv:format=nv12]";

/// `HDR_TO_SDR` on the CPU with FFmpeg's zscale and tonemap, for an FFmpeg
/// without libplacebo or a machine without Vulkan. Where FFmpeg lacks these
/// too, mpv drops the filter and the video plays without tone mapping.
pub const HDR_TO_SDR_CPU: &str = "lavfi=[zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p]";

/// How long a still picture's tone mapping may take to show up before the
/// picture is shown without it.
const STILL_TONE_MAP_WAIT: Duration = Duration::from_secs(3);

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
pub fn hdr_still_to_sdr(shrink: Option<u32>) -> String {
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
pub fn is_hdr(gamma: &str) -> bool {
    matches!(gamma, "pq" | "hlg")
}

/// What every picture and thumbnail is opened with, set once per player.
const STILL: [(&str, &str); 6] = [
    ("pause", "yes"),
    ("audio", "no"),
    // Drawn into the picture otherwise, those in a file beside it too.
    ("sid", "no"),
    ("hr-seek", "no"),
    // zimg splits the scaling of one frame over every core, which for a
    // single still cost more than it saved: a 12 MP HEIC to 1920 took
    // 0.37 s, on one thread 0.14 s (same scaler, same picture).
    ("zimg-threads", "1"),
    // mpv's own rotation aborts inside the software renderer (see
    // `Player::rotation`). HEIF plans apply their transforms in `vf`; any
    // other file is turned after rendering.
    ("video-rotate", "no"),
];

/// Without it mpv holds the first frame of a paused file for 200 ms before
/// handing it over: every still and thumbnail paid that.
const LATENCY_HACKS: &str = "yes";

/// The options a file may change, with the values the others need. All of them
/// are set before every file, so none is left from the file before.
const PER_FILE: [(&str, &str); 9] = [
    ("video-latency-hacks", LATENCY_HACKS),
    ("start", "none"),
    ("hwdec", "no"),
    ("vd-lavc-threads", "1"),
    ("vf", ""),
    ("vid", "auto"),
    ("lavfi-complex", ""),
    ("demuxer-lavf-format", ""),
    ("demuxer-lavf-probe-info", "auto"),
];

/// How long a player may take to let go of its file before it is given up.
const STOP_WAIT: Duration = Duration::from_millis(500);

/// The player that opens stills and thumbnails one after the other.
///
/// Making one took 15 ms, a quarter of a small HEIC's thumbnail. One that
/// failed is never used again.
#[derive(Default)]
pub(crate) struct Kept(Option<Player>);

impl Kept {
    /// The player, ready for a file that needs `opts` (names of `PER_FILE`).
    fn take(&mut self, opts: &[(&str, &str)]) -> Result<Player> {
        let p = match self.0.take() {
            Some(p) => p,
            None => Player::new(&STILL)?,
        };
        debug_assert!(opts.iter().all(|(k, _)| PER_FILE.iter().any(|(name, _)| name == k)));
        for (name, usual) in PER_FILE {
            p.set(name, opts.iter().rfind(|(k, _)| *k == name).map_or(usual, |(_, v)| v))?;
        }
        Ok(p)
    }

    /// Closes the file of `p` and keeps the player for the next one.
    fn put_back(&mut self, p: Player) {
        if p.command(&["stop"]).is_err() {
            return;
        }
        let deadline = Instant::now() + STOP_WAIT;
        while Instant::now() < deadline {
            // mpv often draws the paused frame once more and waits 0.2 s
            // for it to be rendered.
            if p.frame_ready() {
                let _ = p.render(16, 16);
            }
            if matches!(p.wait_event(Duration::from_millis(2)), Event::Ended | Event::Failed | Event::NothingLeft) {
                self.0 = Some(p);
                return;
            }
        }
    }
}

/// `grab_inner` with a player of its own, let go of off this thread because
/// that can take 0.2 s.
fn grab_alone(path: &Path, start: &str, max_long: u32, viewer: bool) -> Result<(Bgra, (u32, u32))> {
    let mut kept = Kept::default();
    let grabbed = grab_inner(&mut kept, path, start, max_long, viewer);
    std::thread::spawn(move || drop(kept));
    grabbed
}

/// Grabs one frame from `path` (at `start`, an mpv time spec such as "10%")
/// scaled so its longer side is at most `max_long`, for a thumbnail.
pub fn grab_frame(path: &std::path::Path, start: &str, max_long: u32) -> Result<Bgra> {
    grab(path, start, max_long, false).map(|(b, _)| b)
}

/// `grab_frame`, with the full size of the picture as mpv shows it (turned
/// upright by its rotation tag).
///
/// For the viewer (`viewer`), the decoder uses every core. Thumbnails, made
/// many at a time, use one each.
pub fn grab(path: &std::path::Path, start: &str, max_long: u32, viewer: bool) -> Result<(Bgra, (u32, u32))> {
    helper::grab(path, start, max_long, viewer)
}

fn grab_inner(
    kept: &mut Kept,
    path: &std::path::Path,
    start: &str,
    max_long: u32,
    viewer: bool,
) -> Result<(Bgra, (u32, u32))> {
    // An FFmpeg that cannot build the tone mapping graph (one without
    // zscale) fails the whole file when the graph is set before it opens:
    // the picture is opened again with the graph tried once it is open,
    // where a graph that does not build is dropped.
    // A file that fails for another reason is not opened twice.
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let is_heif = ["avif", "heic", "heif"].iter().any(|x| ext.eq_ignore_ascii_case(x));
    let heif = is_heif.then(|| crate::heif::read(path)).flatten();
    let heif = heif.as_ref();
    let began = Instant::now();
    let mut grab = |take| grab_once(kept, path, start, max_long, viewer, (is_heif, heif), take);
    let tone_first = viewer && heif.is_some_and(crate::heif::Heif::is_hdr);
    let mut done = match grab(Take::Color { tone_first }) {
        Err(_) if tone_first => grab(Take::Color { tone_first: false }),
        done => done,
    };
    // mpv shows the colors alone. Where they took long they are shown without the rest, as
    // the helper is given up on 5 s after `GRAB_WAIT`.
    if let Ok((image, _)) = &mut done
        && began.elapsed() < Duration::from_secs(4)
        && heif.is_some_and(|h| h.alpha_plan().is_some())
        && let Ok((alpha, _)) = grab(Take::Alpha)
        && (alpha.width, alpha.height) == (image.width, image.height)
    {
        for (p, a) in image.pixels.as_chunks_mut::<4>().0.iter_mut().zip(alpha.pixels.as_chunks::<4>().0) {
            p[3] = a[0];
        }
    }
    done
}

/// Which picture of a file to grab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Take {
    /// The picture. An HDR one is tone-mapped from the start with `tone_first`.
    Color { tone_first: bool },
    /// That of its transparency (see `Heif::alpha_plan`).
    Alpha,
}

fn grab_once(
    kept: &mut Kept,
    path: &std::path::Path,
    start: &str,
    max_long: u32,
    viewer: bool,
    (is_heif, heif_meta): (bool, Option<&crate::heif::Heif>),
    take: Take,
) -> Result<(Bgra, (u32, u32))> {
    // HEIC is HEVC, which GPUs decode several times faster than software
    // (4K: 0.13 s against 0.66 s). AV1 stills (AVIF) were slower on the GPU.
    let heif = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("heic") || e.eq_ignore_ascii_case("heif"));
    let avif = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("avif"));
    let plan = heif_meta.and_then(|h| match take {
        Take::Color { .. } => h.plan(viewer, max_long),
        Take::Alpha => h.alpha_plan(),
    });
    let mut plan = plan.unwrap_or_default();
    // A grid is put together by rosier's graph, or by FFmpeg itself from
    // FFmpeg 9 on; which one is known once the player tells its FFmpeg.
    let grid_graph = std::mem::take(&mut plan.graph);
    // A HEIF that says it is HDR is tone-mapped from the start
    // (`tone_first`, see `grab_inner`); set after the picture opened, the
    // filter cost 0.2 to 0.4 s more (mpv rebuilds the frame). Other
    // pictures are checked once open, below, and so are thumbnails: their
    // plan may take the file's own SDR preview.
    let tone = (take == Take::Color { tone_first: true }).then(|| hdr_still_to_sdr(None));
    let with_tone = |vf: &str| match &tone {
        Some(t) if vf.is_empty() => t.clone(),
        Some(t) => format!("{vf},{t}"),
        None => vf.to_string(),
    };
    // Any other HEIF is taken from mpv as it is stored. mpv's software
    // renderer writes the values of a screen with BT.1886's curve: a picture
    // said to be sRGB had its shadows lifted (30 came out as 41), and one
    // said to have that curve comes out unchanged. With a color profile, its
    // primaries are said to be the screen's too, and the frame is converted
    // by the profile below. mpv reads no profile. It goes by the tags in the
    // video stream, which may say the same (converting twice) or nothing
    // (Display P3 shown dull).
    let mut icc = heif_meta
        .filter(|_| tone.is_none() && take != Take::Alpha)
        .and_then(|h| h.profile(&plan))
        .filter(|icc| crate::icc::usable(icc))
        .map(<[u8]>::to_vec);
    let as_stored = match icc {
        Some(_) => ",format=primaries=bt.709:gamma=bt.1886",
        // Another curve (linear, gamma 2.8) is mpv's to convert.
        None if is_heif && tone.is_none() && heif_meta.is_none_or(|h| h.usual_curve(&plan)) => ",format=gamma=bt.1886",
        None => "",
    };
    let with_tone = |vf: &str| format!("{}{as_stored}", with_tone(vf)).trim_start_matches(',').to_string();
    plan.vf = with_tone(&plan.vf);
    let mut opts = vec![
        ("start", start),
        ("hwdec", if heif { HWDEC_COPY } else { "no" }),
        ("vd-lavc-threads", if viewer { "0" } else { "1" }),
    ];
    // FFmpeg decodes an AVIF once to learn what its header says already,
    // and the picture was decoded twice.
    if avif {
        opts.push(("demuxer-lavf-probe-info", "nostreams"));
    }
    // An animated JPEG XL never opens with the demuxer FFmpeg picks for it
    // (see crate::jxl); read whole, it gives its first frame.
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("jxl"))
        && crate::jxl::is_animated(&head_of(path, 64 << 10))
    {
        opts.push(("demuxer-lavf-format", "jpegxl_pipe"));
    }
    if !plan.vf.is_empty() {
        opts.push(("vf", &plan.vf));
    }
    let vid = plan.vid.map(|v| v.to_string());
    if let Some(vid) = &vid {
        opts.push(("vid", vid));
    }
    let p = kept.take(&opts)?;
    // The filters the player now has, which tone mapping found late adds to.
    let mut vf_now = plan.vf.clone();
    if !grid_graph.is_empty() {
        let composed = p.get_string("ffmpeg-version").is_some_and(|v| composes_grids(&v));
        match heif_meta.filter(|_| composed).and_then(|h| h.composed_grid_plan()) {
            Some(own) if !own.vf.is_empty() || !as_stored.is_empty() => {
                vf_now = with_tone(&own.vf);
                p.command(&["set", "vf", &vf_now])?;
            }
            Some(_) => {}
            None => {
                p.command(&["set", "lavfi-complex", &grid_graph])?;
                // One decoder per tile: auto threads on each would oversubscribe CPUs.
                p.command(&["set", "vd-lavc-threads", "1"])?;
            }
        }
    }
    p.load_file(path)?;
    let deadline = Instant::now() + GRAB_WAIT;
    // Wait until the paused player has sought to `start`: a frame ready
    // before that is from the beginning of the file.
    loop {
        match p.wait_event(Duration::from_millis(200)) {
            Event::Restarted => break,
            Event::Ended | Event::Failed | Event::NothingLeft | Event::Shutdown => bail!("mpv could not open the file"),
            _ if Instant::now() > deadline => bail!("timed out opening the file"),
            _ => {}
        }
    }
    let (vw, vh) = p.video_size().ok_or_else(|| anyhow::anyhow!("no video track"))?;
    let rotation = if is_heif { 0 } else { p.rotation() };
    let (vw, vh) = stored_shape((vw, vh), rotation);
    let (w, h) = stored_shape(crate::pixels::fit_size(vw, vh, max_long), rotation);
    // An HDR picture (PQ or HLG, as AVIF, HEIC and JPEG XL can be) came
    // out with everything above 100 nits white, as HDR video did. The
    // filter goes after the picture's own transforms, and the frame is
    // asked for again through it.
    let mut drawn = None;
    if tone.is_none() && p.get_string("video-params/gamma").is_some_and(|g| is_hdr(&g)) {
        // HDR by its video stream alone: not as stored after all.
        icc = None;
        vf_now = vf_now.trim_end_matches(as_stored).trim_end_matches(as_stored.trim_start_matches(',')).to_string();
        let tone = hdr_still_to_sdr((!viewer).then_some(max_long));
        let vf = if vf_now.is_empty() { tone } else { format!("{vf_now},{tone}") };
        let sdr = || p.get_string("video-out-params/gamma").is_some_and(|g| !is_hdr(&g));
        drawn = refiltered(&p, &vf, (w, h), sdr)?;
        // mpv drops a graph its FFmpeg cannot build (one without zscale)
        // and keeps the HDR frame; that one is shown as before.
        if drawn.is_none() {
            drawn = refiltered(&p, &vf_now, (w, h), || true)?;
        }
    }
    while Instant::now() < deadline {
        if drawn.is_none() && p.frame_ready() {
            drawn = Some(p.render(w, h)?);
        }
        if let Some(frame) = drawn.take() {
            let mut frame = upright(frame, rotation);
            if let Some(icc) = &icc {
                crate::icc::to_srgb(&mut frame, icc);
            }
            kept.put_back(p);
            return Ok((frame, (vw, vh)));
        }
        p.wait_event(Duration::from_millis(5));
    }
    bail!("timed out waiting for a frame")
}

/// Gives the paused player the filters `vf` and draws the picture that comes
/// out of them, or nothing if `done` stays false or no picture came.
///
/// A new filter makes mpv set its output up again and seek to where it is. The
/// output is empty in between, and says it has a frame: taken at once, that was
/// a black thumbnail. Without its latency hacks mpv tells the seek is over only
/// after the picture was drawn, so the last frame drawn by then is the picture.
fn refiltered(p: &Player, vf: &str, (w, h): (u32, u32), done: impl Fn() -> bool) -> Result<Option<Bgra>> {
    p.set("video-latency-hacks", "no")?;
    p.set("vf", vf)?;
    let give_up = Instant::now() + STILL_TONE_MAP_WAIT;
    let (mut drawn, mut sought) = (None, false);
    while Instant::now() < give_up {
        sought |= p.wait_event(Duration::from_millis(5)) == Event::Restarted;
        if p.frame_ready() {
            drawn = Some(p.render(w, h)?);
        }
        if sought && drawn.is_some() && done() {
            return Ok(drawn);
        }
    }
    Ok(None)
}

/// The first `n` bytes of the file at `path` (fewer if it is shorter, none
/// if it cannot be read).
pub(crate) fn head_of(path: &Path, n: u64) -> Vec<u8> {
    use std::io::Read as _;
    let mut out = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(n).read_to_end(&mut out);
    }
    out
}

/// Whether the FFmpeg that reports `version` puts a grid together itself, as
/// releases from 9 on do, and builds from git ("N-129782-ga08586ab6").
///
/// Those are nightly builds of FFmpeg's master, which has had the grid track
/// since before 9.0. The Windows zip carries one (shinchiro's libmpv), on which
/// rosier's own tile graph never started and every grid showed "Can't read".
fn composes_grids(version: &str) -> bool {
    version.starts_with("N-") || ffmpeg_major(version).is_some_and(|major| major >= 9)
}

/// The major version in FFmpeg's version string ("9.1", "n8.0.1",
/// "8.0.1-3ubuntu1"). A build from git ("N-121000-g…") gives none.
fn ffmpeg_major(version: &str) -> Option<u32> {
    let v = version.strip_prefix('n').unwrap_or(version);
    let digits: String = v.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || !v[digits.len()..].starts_with('.') {
        return None;
    }
    digits.parse().ok()
}

/// The length of the video at `path` in seconds, read without decoding.
pub fn probe_duration(path: &std::path::Path) -> Result<f64> {
    helper::probe_duration(path)
}

fn probe_duration_inner(kept: &mut Kept, path: &std::path::Path) -> Result<f64> {
    probe(kept, path, |p| p.get_f64("duration").filter(|d| *d > 0.0))
}

/// Opens `path` without playing it and waits until `read` has an answer.
fn probe<T>(kept: &mut Kept, path: &std::path::Path, read: impl Fn(&Player) -> Option<T>) -> Result<T> {
    let p = kept.take(&[])?;
    p.load_file(path)?;
    let deadline = Instant::now() + PROBE_WAIT;
    while Instant::now() < deadline {
        if let Some(found) = read(&p) {
            kept.put_back(p);
            return Ok(found);
        }
        if matches!(
            p.wait_event(Duration::from_millis(50)),
            Event::Ended | Event::Failed | Event::NothingLeft | Event::Shutdown
        ) {
            bail!("mpv could not open the file");
        }
    }
    bail!("timed out reading the file")
}

/// The size of the video at `path` the right way up, read without decoding.
pub fn probe_size(path: &std::path::Path) -> Result<(u32, u32)> {
    helper::probe_size(path)
}

fn probe_size_inner(kept: &mut Kept, path: &std::path::Path) -> Result<(u32, u32)> {
    let size = probe(kept, path, |p| {
        let tracks = p.get_i64("track-list/count").filter(|n| *n > 0)?;
        let of = |i: i64, name: &str| p.get_i64(&format!("track-list/{i}/{name}"));
        let is_video = |&i: &i64| {
            p.get_string(&format!("track-list/{i}/type")).as_deref() == Some("video")
                && !p.get_flag(&format!("track-list/{i}/albumart")).unwrap_or(false)
        };
        let videos: Vec<i64> = (0..tracks).filter(is_video).collect();
        // With more than one, which plays is not known before it does. The
        // pixels of an old video may not be square.
        Some(videos.first().filter(|_| videos.len() == 1).and_then(|&i| {
            let (w, h) = (of(i, "demux-w")?, of(i, "demux-h")?);
            let wide = p.get_f64(&format!("track-list/{i}/demux-par")).filter(|par| *par > 0.0).unwrap_or(1.0);
            let w = (w as f64 * wide).round() as i64;
            let turned = of(i, "demux-rotation").is_some_and(|r| r % 180 == 90);
            (w > 0 && h > 0).then_some(if turned { (h, w) } else { (w, h) })
        }))
    })?;
    let (w, h) = size.ok_or_else(|| anyhow::anyhow!("the container does not say the size"))?;
    Ok((u32::try_from(w)?, u32::try_from(h)?))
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
mod tests {
    #[cfg(unix)]
    #[test]
    fn a_file_name_that_is_not_utf8_reaches_mpv_as_it_is() {
        use std::os::unix::ffi::OsStrExt as _;
        let name = std::ffi::OsStr::from_bytes(b"/v/clip\xff.mp4");
        assert_eq!(super::path_arg(std::path::Path::new(name)).as_bytes(), b"/v/clip\xff.mp4");
    }

    use super::*;

    #[test]
    fn ffmpeg_major_reads_release_versions_only() {
        assert_eq!(ffmpeg_major("9.1"), Some(9));
        assert_eq!(ffmpeg_major("n8.0.1"), Some(8));
        assert_eq!(ffmpeg_major("8.0.1-3ubuntu1"), Some(8));
        assert_eq!(ffmpeg_major("6.1.1-3ubuntu5"), Some(6));
        assert_eq!(ffmpeg_major("N-121000-gabcdef"), None);
        assert_eq!(ffmpeg_major("10"), None);
        assert_eq!(ffmpeg_major(""), None);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_instance_that_keeps_ffmpeg_quiet_runs_no_scripts() {
        // It lives as long as rosier. With mpv's own scripts it held eight
        // Lua threads (stats, console, ytdl_hook and others) that nothing
        // used.
        let Ok(api) = api() else { return };
        quiet_logging(api);
        let lua: Vec<String> = std::fs::read_dir("/proc/self/task")
            .unwrap()
            .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
            .filter(|name| name.starts_with("lua/"))
            .collect();
        assert!(lua.is_empty(), "script threads {lua:?}");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_player_runs_none_of_mpvs_scripts() {
        // Every thumbnail of a video starts a player. Each one started six
        // of the scripts built into mpv, a Lua thread apiece.
        if api().is_err() {
            return;
        }
        let p = Player::new(&[("pause", "yes")]).unwrap();
        let lua: Vec<String> = std::fs::read_dir("/proc/self/task")
            .unwrap()
            .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
            .filter(|name| name.starts_with("lua/"))
            .collect();
        drop(p);
        assert!(lua.is_empty(), "script threads {lua:?}");
    }

    #[test]
    fn grids_are_composed_by_ffmpeg_9_and_git_builds() {
        assert!(composes_grids("9.1"));
        assert!(composes_grids("n10.0"));
        assert!(composes_grids("N-129782-ga08586ab6"));
        assert!(!composes_grids("8.0.1-3ubuntu1"));
        assert!(!composes_grids("6.1.1-3ubuntu5"));
        assert!(!composes_grids(""));
    }

    pub fn clip() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm")
    }

    #[test]
    fn hdr_video_is_tone_mapped_to_sdr() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        // A PQ ramp from black to 10000 nits: without tone mapping everything
        // above 100 nits (half of it) is white; with it, only the very top.
        let clip = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hdr_ramp.mkv");
        let (video, rx) = crate::video::Video::start(&clip, true, true, 0.0, 1.0, 0.0).unwrap();
        video.set_target(256, 16);
        // The filter goes in once mpv has read the transfer, a few frames
        // in, and where libplacebo cannot start (no GPU) the CPU filter
        // follows GPU_TONE_MAP_WAIT later: about 2 s in here, but on a
        // 4-core runner under coverage no frame was tone-mapped within 5 s.
        // The first tone-mapped frame ends the wait.
        let tone_mapped = |white: usize, len: usize| len > 0 && white * 100 < len * 35;
        let mut fewest = (0, Vec::new());
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline && !tone_mapped(fewest.0, fewest.1.len()) {
            if let Ok(crate::video::Msg::Frame { image: b, .. }) = rx.recv_blocking() {
                let row: Vec<u8> = (0..b.width).map(|x| b.pixels[(8 * b.width + x) as usize * 4 + 1]).collect();
                let white = row.iter().filter(|&&v| v >= 250).count();
                if fewest.1.is_empty() || white < fewest.0 {
                    fewest = (white, row);
                }
            }
        }
        drop(video);
        let (white, row) = fewest;
        assert!(tone_mapped(white, row.len()), "{white} of {} white: {row:?}", row.len());
    }

    /// The middle row's green values of `b` and how many are white.
    fn white_in_middle(b: &Bgra) -> (usize, Vec<u8>) {
        let y = b.height / 2;
        let row: Vec<u8> = (0..b.width).map(|x| b.pixels[(y * b.width + x) as usize * 4 + 1]).collect();
        (row.iter().filter(|&&v| v >= 250).count(), row)
    }

    #[test]
    fn hdr_stills_are_tone_mapped_to_sdr() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        // The PQ ramp of hdr_ramp.mkv as stills (ffmpeg, 1024x256): the AVIF
        // says it is HDR in its color box and is tone-mapped from the start,
        // the JPEG XL only once open. Untouched, 9 of 16 steps were white.
        for name in ["hdr_ramp.avif", "hdr_ramp.jxl"] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
            // 100 makes the 4:1 ramp 25 tall: an odd side, which zscale
            // could not tone-map in 4:2:0 until the scale kept sides even.
            for (viewer, long) in [(true, 1024), (false, 1024), (false, 128), (false, 100)] {
                let (b, full) = grab(&path, "0", long, viewer).unwrap();
                assert_eq!(full, (1024, 256), "{name} at {long}: the size is the picture's");
                let (white, row) = white_in_middle(&b);
                assert!(
                    white * 100 < row.len() * 35,
                    "{name} viewer={viewer}: {white} of {} white: {row:?}",
                    row.len()
                );
            }
        }
    }

    /// Checks a frame of tests/fixtures/rotated.mp4, which is a 64x36 blue
    /// frame with a red block in its top-left corner, tagged to turn 90°
    /// clockwise, as a phone stores a video shot upright.
    ///
    /// It shows 36x64 with the block top right.
    fn assert_rotated_fixture(b: &Bgra) {
        assert!(b.height > b.width, "upright, not stored: {}x{}", b.width, b.height);
        let px = |x: u32, y: u32| {
            let i = (y * b.width + x) as usize * 4;
            (b.pixels[i + 2], b.pixels[i])
        };
        let red = |(r, bl): (u8, u8)| r > 150 && bl < 100;
        let (w, h) = (b.width, b.height);
        assert!(red(px(w - 2, 1)), "top right is red: {:?}", px(w - 2, 1));
        for (x, y) in [(1, 1), (1, h - 2), (w - 2, h - 2)] {
            assert!(!red(px(x, y)), "({x}, {y}) is blue: {:?}", px(x, y));
        }
    }

    #[test]
    fn quarter_turned_videos_play_and_grab_upright_without_aborting() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rotated.mp4");
        // Before, libmpv's own rotation aborted the process right here.
        let (video, rx) = crate::video::Video::start(&clip, true, true, 0.0, 1.0, 0.0).unwrap();
        video.set_target(400, 400);
        let deadline = Instant::now() + Duration::from_secs(5);
        let frame = loop {
            assert!(Instant::now() < deadline, "no frame");
            if let Ok(crate::video::Msg::Frame { image, .. }) = rx.recv_blocking() {
                break image;
            }
        };
        drop(video);
        assert_eq!((frame.width, frame.height), (225, 400));
        assert_rotated_fixture(&frame);
        let (still, full) = grab(&clip, "0", 128, false).unwrap();
        assert_eq!(full, (36, 64));
        // Never enlarged past the stored size.
        assert_eq!((still.width, still.height), (36, 64));
        assert_rotated_fixture(&still);
    }

    fn grab_as_is(path: &std::path::Path, max_long: u32) -> Result<(Bgra, (u32, u32))> {
        let take = Take::Color { tone_first: false };
        grab_once(&mut Kept::default(), path, "0", max_long, false, (false, None), take)
    }

    fn heif_fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/heif").join(name)
    }

    fn assert_pixels_close(actual: &Bgra, expected: &Bgra) {
        assert_eq!((actual.width, actual.height), (expected.width, expected.height));
        let worst = actual.pixels.iter().zip(&expected.pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 2, "pixel difference {worst}");
    }

    #[test]
    fn heif_rotation_mirror_and_clean_aperture_pixels() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let original = std::fs::read(heif_fixture("clop_irot_imor.avif")).unwrap();
        let rot = original.windows(4).position(|w| w == b"irot").unwrap();
        let mir = original.windows(4).position(|w| w == b"imor").unwrap();
        let temp = crate::test_dir::TempDir::new("heif-transform");
        let path = temp.join("file.avif");
        let mut data = original;
        data[rot + 4] = 0;
        std::fs::write(&path, &data).unwrap();
        let (base, full) = grab(&path, "0", 1920, true).unwrap();
        assert_eq!(full, (12, 34));
        // All twelve rotation/reflection combinations, with a real AV1 payload.
        for angle in 0..4 {
            for axis in [None, Some(0), Some(1)] {
                data[rot + 4] = angle;
                data[mir..mir + 4].copy_from_slice(if axis.is_some() { b"imir" } else { b"imor" });
                data[mir + 4] = axis.unwrap_or(0);
                std::fs::write(&path, &data).unwrap();
                let copy = Bgra { width: base.width, height: base.height, pixels: base.pixels.clone() };
                let mut expected = crate::orient::apply(copy, [1, 8, 3, 6][angle as usize]);
                if let Some(axis) = axis {
                    expected = crate::orient::apply(expected, if axis == 0 { 4 } else { 2 });
                }
                for viewer in [true, false] {
                    let (image, full) = grab(&path, "0", 1920, viewer).unwrap();
                    assert_eq!(full, (expected.width, expected.height));
                    assert_pixels_close(&image, &expected);
                }
            }
        }
        let mut pixels = Vec::new();
        for y in 6..16usize {
            pixels.extend_from_slice(&base.pixels[(y * 12 + 4) * 4..(y * 12 + 12) * 4]);
        }
        let cropped = Bgra { width: 8, height: 10, pixels };
        let expected = crate::orient::apply(crate::orient::apply(cropped, 8), 2);
        let (image, full) = grab(&heif_fixture("clap_irot_imir_non_essential.avif"), "0", 1920, true).unwrap();
        assert_eq!(full, (10, 8));
        assert_pixels_close(&image, &expected);
        for (viewer, long) in [(true, 1920), (false, 256)] {
            let (image, full) = grab(&heif_fixture("abc_color_irot_alpha_irot.avif"), "0", long, viewer).unwrap();
            assert_eq!(full, (256, 512));
            // White half seen through in this corner, and clear around the letters.
            let first = image.pixels[..4].to_vec();
            assert!(first[0] > 240 && first[3].abs_diff(128) < 4, "{first:?}");
        }
    }

    /// HEIC photos in Display P3, as iPhones take them. The colors are
    /// converted once, whether the video stream says P3 too or not, and in a
    /// picture made of tiles.
    #[test]
    fn a_heic_photos_color_profile_is_applied_once() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/heif");
        for name in ["p3-tagged.heic", "p3-untagged.heic", "p3-grid.heic"] {
            let path = fixtures.join(name);
            // The same without its profile: the red as stored.
            let temp = crate::test_dir::TempDir::new("no-profile");
            let plain = temp.join(name);
            let mut data = std::fs::read(&path).unwrap();
            let at = data.windows(8).position(|w| w == b"colrprof").unwrap();
            data[at..at + 4].copy_from_slice(b"free");
            std::fs::write(&plain, data).unwrap();
            let stored = |what: &str| {
                let (b, _) = grab(&plain, "0", 128, true).unwrap();
                // Its stream says P3, which mpv goes by with no profile.
                let red = if name == "p3-tagged.heic" { 219 } else { 200 };
                assert!(b.pixels[2].abs_diff(red) <= 3, "{name}, {what}: {:?}", &b.pixels[..4]);
            };
            stored("without its profile");
            // A profile that cannot be read is as good as none.
            let mut data = std::fs::read(&path).unwrap();
            data[at + 8..at + 60].fill(0);
            std::fs::write(&plain, data).unwrap();
            stored("with a broken profile");
            let icc = crate::heif::read(&path).unwrap().profile(&Default::default()).unwrap().to_vec();
            // The red it was made with, by the profile alone.
            let mut want = Bgra { width: 1, height: 1, pixels: vec![30, 30, 200, 255] };
            assert!(crate::icc::to_srgb(&mut want, &icc));
            for viewer in [true, false] {
                let (b, full) = grab(&path, "0", 128, viewer).unwrap();
                assert_eq!(full, (if name == "p3-grid.heic" { 128 } else { 64 }, 64));
                let at = ((b.height / 2 * b.width + b.width / 4) * 4) as usize;
                let near = b.pixels[at..at + 4].iter().zip(&want.pixels).all(|(a, w)| a.abs_diff(*w) <= 5);
                assert!(near, "{name}, viewer {viewer}: {:?}, not {:?}", &b.pixels[at..at + 4], want.pixels);
            }
        }
    }

    #[test]
    fn heif_grid_uses_dimg_order_and_splits_repeated_cells() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let path = heif_fixture("sofa_grid1x5_420.avif");
        let (base, full) = grab(&path, "0", 1920, true).unwrap();
        assert_eq!(full, (1024, 770));
        let original = std::fs::read(path).unwrap();
        let dimg = original.windows(4).position(|w| w == b"dimg").unwrap();
        let temp = crate::test_dir::TempDir::new("heif-grid");
        let path = temp.join("file.avif");
        for order in [[4usize, 3, 2, 1, 0], [0, 1, 2, 3, 3]] {
            let mut data = original.clone();
            let mut pixels = Vec::new();
            let strip = 1024 * 154 * 4;
            for (cell, &source) in order.iter().enumerate() {
                data[dimg + 8 + cell * 2..dimg + 10 + cell * 2].copy_from_slice(&((source + 2) as u16).to_be_bytes());
                pixels.extend_from_slice(&base.pixels[source * strip..(source + 1) * strip]);
            }
            std::fs::write(&path, &data).unwrap();
            let (image, full) = grab(&path, "0", 1920, true).unwrap();
            assert_eq!(full, (1024, 770));
            // YUV420 chroma interpolation changes the two rows at each new
            // seam. Compare every interior pixel against its original strip.
            let interior = |pixels: &[u8]| -> Vec<u8> {
                (0..770usize)
                    .filter(|y| (2..152).contains(&(y % 154)))
                    .flat_map(|y| pixels[y * 4096..(y + 1) * 4096].iter().copied())
                    .collect()
            };
            assert_pixels_close(
                &Bgra { width: 1024, height: 750, pixels: interior(&image.pixels) },
                &Bgra { width: 1024, height: 750, pixels: interior(&pixels) },
            );
        }
        let (_, full) = grab(&heif_fixture("color_grid_alpha_grid_tile_shared_in_dimg.avif"), "0", 1920, true).unwrap();
        assert_eq!(full, (80, 80));
    }

    #[test]
    fn opaque_sets_only_alpha() {
        let mut px = vec![1, 2, 3, 0, 4, 5, 6, 7];
        opaque(&mut px);
        assert_eq!(px, vec![1, 2, 3, 255, 4, 5, 6, 255]);
        // Unaligned: the byte path does the same.
        let mut buf = [0u8; 9];
        opaque(&mut buf[1..]);
        assert_eq!(&buf[1..], &[0, 0, 0, 255, 0, 0, 0, 255]);
    }

    /// One player opens every kind of file in turn, and each comes out as it
    /// does from a new player.
    ///
    /// No filter, track or graph stays behind, and a file that does not open
    /// costs only the player it broke.
    #[test]
    fn a_kept_player_takes_nothing_from_the_file_before() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let heif = |name: &str| heif_fixture(name);
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut files = vec![clip()];
        for dir in [fixtures, heif("")] {
            files.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()));
        }
        files.retain(|f| {
            f.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| ["avif", "heic", "heif", "jxl", "mp4", "webm", "mkv"].contains(&e))
        });
        files.sort();
        assert!(files.len() > 5, "{files:?}");
        let temp = crate::test_dir::TempDir::new("kept");
        let bad = temp.join("file.avif");
        std::fs::write(&bad, b"no picture").unwrap();
        let mut kept = Kept::default();
        let mut reused = 0;
        // Forth and back, so each file follows two others.
        for (i, file) in files.iter().chain(files.iter().rev()).enumerate() {
            let viewer = i % 3 == 0;
            let start = if file.extension().is_some_and(|e| e == "mp4") { "10%" } else { "0" };
            let new = grab_inner(&mut Kept::default(), file, start, 128, viewer);
            reused += usize::from(kept.0.is_some());
            let again = grab_inner(&mut kept, file, start, 128, viewer);
            match (new, again) {
                (Ok((new, full)), Ok((again, full_again))) => {
                    assert_eq!(full, full_again, "{}", file.display());
                    assert_eq!((new.width, new.height), (again.width, again.height), "{}", file.display());
                    let worst = again.pixels.iter().zip(&new.pixels).map(|(a, b)| a.abs_diff(*b)).max();
                    assert!(worst <= Some(2), "{} ({i}, viewer {viewer}): pixel difference {worst:?}", file.display());
                }
                (Err(_), Err(_)) => {}
                (new, again) => panic!("{}: {:?} {:?}", file.display(), new.err(), again.err()),
            }
            if i == 2 {
                assert!(grab_inner(&mut kept, &bad, "0", 128, false).is_err());
                assert!(kept.0.is_none(), "the player that failed is gone");
            }
        }
        assert!(reused > files.len(), "{reused} of {} from the kept player", files.len() * 2);
        assert!(probe_duration_inner(&mut kept, &clip()).unwrap() > 0.0);
        assert!(kept.0.is_some(), "reading a length keeps it too");
    }

    #[test]
    fn hdr_thumbnails_are_never_black_on_a_busy_computer() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        // Between the filter going in and the picture coming out of it, mpv
        // hands over an empty frame. With more players than cores, about one
        // grab in a hundred took it for the picture.
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) * 4;
        std::thread::scope(|s| {
            for t in 0..threads.min(64) {
                let file = fixtures.join(["hdr_ramp.mkv", "hdr_ramp.jxl", "hdr_ramp.avif"][t % 3]);
                s.spawn(move || {
                    let mut kept = Kept::default();
                    for i in 0..12 {
                        let (b, _) = grab_inner(&mut kept, &file, "0", 128, false).unwrap();
                        assert!(white_in_middle(&b).0 > 0, "{} ({i}) is black", file.display());
                    }
                });
            }
        });
    }

    #[test]
    fn grabs_a_scaled_frame() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let b = grab_frame(&clip(), "10%", 48).unwrap();
        assert_eq!((b.width, b.height), (48, 32));
        assert_eq!(b.pixels.len(), 48 * 32 * 4);
        assert!(grab_frame(std::path::Path::new("/no/such/clip.mp4"), "0", 48).is_err());
    }

    #[test]
    fn subtitle_files_beside_a_video_are_tracks() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let dir = crate::test_dir::TempDir::new("subs");
        let video = dir.join("film.webm");
        std::fs::copy(clip(), &video).unwrap();
        std::fs::write(dir.join("film.srt"), "1\n00:00:00,000 --> 00:00:01,000\nhi\n").unwrap();
        let p = Player::new(&[("pause", "yes"), ("audio", "no")]).unwrap();
        p.command(&["loadfile", &video.to_string_lossy()]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut subs = 0;
        while Instant::now() < deadline && subs == 0 {
            p.wait_event(Duration::from_millis(50));
            subs = p.tracks().iter().filter(|t| t.kind == TrackKind::Sub).count();
        }
        assert_eq!(subs, 1);
    }

    /// A tile shows the picture, not the line that was being said. A subtitle
    /// file beside the video was drawn into its thumbnail.
    #[test]
    fn thumbnails_have_no_subtitles() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let dir = crate::test_dir::TempDir::new("thumb-subs");
        let video = dir.join("film.webm");
        std::fs::copy(clip(), &video).unwrap();
        let (plain, _) = grab_as_is(&video, 256).unwrap();
        std::fs::write(dir.join("film.srt"), "1\n00:00:00,000 --> 00:00:09,000\nHELLO HELLO\nHELLO HELLO\n").unwrap();
        let (beside, _) = grab_as_is(&video, 256).unwrap();
        assert!(plain.pixels == beside.pixels);
    }

    #[test]
    fn probes_the_duration() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let d = probe_duration(&clip()).unwrap();
        assert!((d - 1.0).abs() < 0.1, "{d}");
        assert!(probe_duration(std::path::Path::new("/no/such/clip.mp4")).is_err());
    }

    #[test]
    fn probes_the_size() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let (w, h) = probe_size(&clip()).unwrap();
        let (_, full) = grab_as_is(&clip(), 64).unwrap();
        assert_eq!((w, h), full);
        assert!(probe_size(std::path::Path::new("/no/such/clip.mp4")).is_err());
    }

    /// A playlist named like a video or a picture made mpv fetch the address
    /// in it, for a thumbnail nobody asked for. What rosier opens is on this
    /// computer, and so is all it may lead to.
    #[test]
    fn a_file_that_names_an_address_is_not_followed() {
        if !can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let url = format!("http://{}/a.ts", server.local_addr().unwrap());
        let dir = crate::test_dir::TempDir::new("playlist");
        let segments =
            format!("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:9\n#EXTINF:9,\n{url}\n#EXT-X-ENDLIST\n");
        for (name, text) in [
            ("list.mp4", format!("#EXTM3U\n{url}\n")),
            ("list.avif", format!("#EXTM3U\n{url}\n")),
            ("segments.mp4", segments),
            ("pls.mkv", format!("[playlist]\nNumberOfEntries=1\nFile1={url}\n")),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            assert!(probe_duration_inner(&mut Kept::default(), &path).is_err(), "{name}");
            assert!(grab_as_is(&path, 64).is_err(), "{name}");
            assert!(server.accept().is_err(), "{name} was followed");
        }
    }
}

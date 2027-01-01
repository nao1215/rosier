//! Video playback inside a pane.
//!
//! Each playing video owns a thread that drives one mpv player. It waits for
//! decoded frames, has mpv scale them to the pane's pixel size, and hands BGRA
//! buffers to the UI through a channel that keeps only the newest frame.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::mpv::{Event, Player, Track, TrackKind};
use crate::pixels::Bgra;

/// The loudest a video plays. 100 is as recorded, and above it quiet videos are
/// boosted.
///
/// mpv's volume is cubic, so 150 is about +10.6 dB. Measured on the sample
/// films, quiet scenes then clip on 0.002% of samples or fewer (at 200, about
/// 0.1%). Loud scenes clip even at 120, but need no boost.
pub const MAX_VOLUME: f64 = 150.0;

/// What a running video tells the pane.
pub enum Msg {
    /// A frame, and the blurred strip for the glass controls over it while
    /// they are shown.
    Frame {
        image: Bgra,
        strip: Option<Bgra>,
        #[cfg(feature = "devtools")]
        epoch: u64,
    },
    Ended,
    Failed,
}

/// A running video. Dropping it stops playback and frees the player.
pub struct Video {
    #[cfg(feature = "devtools")]
    pub trace: Arc<crate::vtrace::VideoTrace>,
    /// The player, let go of on a thread of its own (see `Drop`).
    player: std::mem::ManuallyDrop<Arc<Player>>,
    shared: Arc<Shared>,
    /// The tracks as `new_tracks` last found them. It is -1 of them before the
    /// first time, so a file without any says so too.
    track_state: std::cell::Cell<crate::mpv::TrackState>,
    /// For how many ticks it has played while its pane was paused.
    stray_ticks: std::cell::Cell<u32>,
}

/// How far into a video its still is taken.
pub const STILL_AT: &str = "10%";

/// How a video plays in a tile, among up to a hundred others.
///
/// Sixty 1080p videos showed their first pictures within 0.8 s this way and took
/// 2.6 GB, against 1.3 s and 3.7 GB with the hardware decoder, which they wait
/// for. The deblocking left out does not show in a picture that small.
const LIGHT: [(&str, &str); 8] = [
    // Without a sound track. A muted one still opens the sound card and shows
    // in the system's mixer.
    ("audio", "no"),
    ("hwdec", "no"),
    ("vd-lavc-threads", "1"),
    ("vd-lavc-skiploopfilter", "all"),
    // Scaling to a tile on four threads took no less time, and each held a part of
    // the frame at its full width. Of the 38 MB of a 1080p video 10 were theirs.
    ("zimg-threads", "1"),
    // From the frame its still shows, a key frame. To the exact place, up to ten
    // seconds were decoded first, and the picture jumped as it began to move.
    ("hr-seek", "no"),
    ("demuxer-max-bytes", "4MiB"),
    ("demuxer-max-back-bytes", "0"),
];
/// How far into a chapter, in seconds, mpv goes back to its start and not to the
/// one before (its `chapter-seek-threshold`).
pub const INTO_CHAPTER: f64 = 5.0;
/// The pixels of a frame past which a video in a tile gets the hardware decoder
/// after all, or every thread.
const LIGHT_PIXELS: u64 = 2048 * 1152;

/// What a video and the thread that draws it both look at.
struct Shared {
    stop: AtomicBool,
    /// Target size packed as (w << 32 | h), in physical pixels.
    target: AtomicU64,
    /// The frames are given out blurred.
    soft: bool,
    /// It was started to cost little (see `LIGHT`).
    light: bool,
    /// The turn its frames are given out with (see `turn`).
    turn: AtomicU8,
    /// Whether the controls are up, so each frame needs its blurred strip.
    glass: AtomicBool,
    filters: Mutex<Filters>,
    moves: Moves,
    /// Where a part of it begins, in seconds.
    from: Option<f64>,
}

/// The video filters in use, which mpv takes as one chain. Tone mapping an HDR
/// video comes first, then the projection of a sphere looked around in.
#[derive(Default)]
struct Filters {
    hdr: Option<&'static str>,
    sphere: Option<String>,
}

impl Filters {
    fn apply(&self, player: &Player) {
        let chain: Vec<&str> = self.hdr.into_iter().chain(self.sphere.as_deref()).collect();
        // Logged either way. On a macOS runner a VR180 video once stayed
        // flat after its filter was set.
        match player.set("vf", &chain.join(",")) {
            Ok(()) => log::info!("video filters: {chain:?}"),
            Err(e) => log::warn!("video filters {chain:?} not set: {e:#}"),
        }
    }
}

impl Video {
    pub fn start(
        path: &Path,
        muted: bool,
        looping: bool,
        volume: f64,
        speed: f64,
        start: f64,
    ) -> Result<(Self, async_channel::Receiver<Msg>)> {
        Self::start_between(path, looping, (muted, volume, speed), (start, None), false)
    }

    /// Opens a video as `start` does, but paused until `set_paused(false)`. A video
    /// pressed in the library opens so, and only plays once the button is let go.
    pub fn start_held(
        path: &Path,
        muted: bool,
        looping: bool,
        volume: f64,
        speed: f64,
        start: f64,
    ) -> Result<(Self, async_channel::Receiver<Msg>)> {
        Self::start_between(path, looping, (muted, volume, speed), (start, None), true)
    }

    /// Opens the part from `from` to `to` (seconds) of a video, paused. It ends there.
    /// `sound` is whether it is muted, its volume and its speed.
    pub fn start_part(
        path: &Path,
        sound: (bool, f64, f64),
        (from, to): (f64, f64),
    ) -> Result<(Self, async_channel::Receiver<Msg>)> {
        Self::start_between(path, false, sound, (from, Some(to)), true)
    }

    fn start_between(
        path: &Path,
        looping: bool,
        (muted, volume, speed): (bool, f64, f64),
        (start, end): (f64, Option<f64>),
        held: bool,
    ) -> Result<(Self, async_channel::Receiver<Msg>)> {
        let (volume, speed) = (format!("{volume:.0}"), format!("{speed}"));
        let volume_max = format!("{MAX_VOLUME:.0}");
        let sound = [
            ("mute", if muted { "yes" } else { "no" }),
            // Above 100 boosts; mpv stops at 130 unless told otherwise.
            ("volume-max", volume_max.as_str()),
            ("volume", volume.as_str()),
            ("speed", speed.as_str()),
        ];
        let start = (start > 0.0).then(|| format!("{start:.3}"));
        let end = end.map(|end| format!("{end:.3}"));
        let end = end.as_deref().map(|end| ("end", end));
        let pause = held.then_some(("pause", "yes"));
        let sound: Vec<_> = sound.into_iter().chain(end).chain(pause).collect();
        Self::open(path, looping, start.as_deref(), &sound, (640, 360), (false, false))
    }

    /// Plays a video over and over without its sound track, for a tile.
    ///
    /// It starts from where the tile's still was taken, so the picture moves on.
    /// Its frames fill `target`, from the first on. With `soft` they fit it, and
    /// are blurred.
    pub fn start_silent(path: &Path, target: (u32, u32), soft: bool) -> Result<(Self, async_channel::Receiver<Msg>)> {
        Self::open(path, true, Some(STILL_AT), &LIGHT, target, (true, soft))
    }

    fn open(
        path: &Path,
        looping: bool,
        start: Option<&str>,
        sound: &[(&str, &str)],
        target: (u32, u32),
        (light, soft): (bool, bool),
    ) -> Result<(Self, async_channel::Receiver<Msg>)> {
        let mut opts = vec![
            ("hwdec", crate::mpv::HWDEC_COPY),
            ("loop-file", if looping { "inf" } else { "no" }),
            ("keep-open", "no"),
            // mpv guesses the display's timing, wrongly with nothing on
            // screen of its own, and then drops 10-20% of 4K60 frames as
            // late. Every frame is drawn instead.
            ("framedrop", "no"),
            // The first frame comes as soon as it is decoded, not 200 ms
            // later (mpv waits that long for a display it does not have).
            ("video-latency-hacks", "yes"),
            // A quarter-turned video aborted the app inside libmpv; frames
            // are turned after rendering instead (see Player::rotation).
            ("video-rotate", "no"),
        ];
        opts.extend(sound);
        // Only a resume point is passed: with "start=0" mpv seeks before the
        // first frame, needlessly, and an MPEG-TS file with a single keyframe
        // (it has no index to seek by) found nothing to show after it.
        opts.extend(start.map(|at| ("start", at)));
        let player = Arc::new(Player::new(&opts)?);
        player.load_file(path)?;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            target: AtomicU64::new((u64::from(target.0) << 32) | u64::from(target.1)),
            soft,
            light,
            turn: AtomicU8::new(0),
            glass: AtomicBool::new(true),
            filters: Mutex::default(),
            moves: Moves::default(),
            from: start.filter(|_| sound.iter().any(|(k, _)| *k == "end")).and_then(|at| at.parse().ok()),
        });
        let (tx, rx) = async_channel::bounded(2);
        #[cfg(feature = "devtools")]
        let trace = Arc::new(crate::vtrace::VideoTrace::default());
        {
            let (player, shared) = (player.clone(), shared.clone());
            #[cfg(feature = "devtools")]
            let trace = trace.clone();
            std::thread::Builder::new().name("rosier-video".into()).spawn(move || {
                run(
                    &player,
                    &shared,
                    &tx,
                    #[cfg(feature = "devtools")]
                    &trace,
                );
            })?;
        }
        Ok((
            Video {
                player: std::mem::ManuallyDrop::new(player),
                shared,
                track_state: std::cell::Cell::new((-1, [None; 4])),
                stray_ticks: std::cell::Cell::new(0),
                #[cfg(feature = "devtools")]
                trace,
            },
            rx,
        ))
    }

    /// Sets whether frames come with the blurred strip for the controls. It is
    /// made only while they are shown (it costs 1.5 ms a frame at 4K).
    pub fn want_glass(&self, on: bool) {
        self.shared.glass.store(on, Relaxed);
    }

    pub fn set_target(&self, w: u32, h: u32) {
        self.shared.target.store((u64::from(w.max(1)) << 32) | u64::from(h.max(1)), Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.player.set("mute", if muted { "yes" } else { "no" });
    }

    /// Whether it is paused, and mpv is still on its way to where it was sent before the frame
    /// there shows. One that plays seeks each time it loops.
    pub fn is_seeking_paused(&self) -> bool {
        self.player.get_flag("pause") == Some(true) && self.player.get_flag("seeking") == Some(true)
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn is_paused(&self) -> bool {
        self.player.get_flag("pause") == Some(true)
    }

    pub fn set_paused(&self, paused: bool) {
        let _ = self.player.set("pause", if paused { "yes" } else { "no" });
    }

    /// Resumes playback that a late frame step paused.
    ///
    /// A frame step pauses mpv when its frame is shown, which can be after the
    /// user has already resumed. This is called each tick with what the pane
    /// wants.
    pub fn keep_playing(&self) {
        if self.player.get_flag("pause") == Some(true) {
            self.set_paused(false);
        }
    }

    /// Pauses a video that plays on though its pane is paused.
    ///
    /// A frame step plays until its frame is shown. At the end of the video
    /// there is none, and mpv goes on from the start when it loops. This is
    /// called each tick, and gives a step a second to be done.
    pub fn keep_paused(&self) {
        let ticks = if self.player.get_flag("pause") == Some(true) { 0 } else { self.stray_ticks.get() + 1 };
        self.stray_ticks.set(ticks);
        if ticks > 5 {
            self.set_paused(true);
        }
    }

    pub fn chapters(&self) -> Vec<f64> {
        self.player.chapters()
    }

    /// The chapter playing (see `mpv::Player::chapter`).
    pub fn chapter(&self) -> Option<i64> {
        self.player.chapter()
    }

    /// Jumps to the next chapter (`dir` 1) or back one (-1). mpv goes to the
    /// start of the current chapter first when it is a few seconds in.
    pub fn step_chapter(&self, dir: i32) {
        #[cfg(feature = "devtools")]
        self.trace.request();
        self.shared.moves.run(&self.player, &["add", "chapter", &dir.to_string()]);
    }

    /// The file's audio and subtitle tracks.
    pub fn tracks(&self) -> Vec<Track> {
        self.player.tracks()
    }

    /// `tracks`, when there are others than the last time or another plays.
    /// Their names and languages are only read then, as this is asked five
    /// times a second of every video.
    pub fn new_tracks(&self) -> Option<Vec<Track>> {
        let state = self.player.track_state();
        (self.track_state.replace(state) != state).then(|| self.tracks())
    }

    /// Picks audio or subtitle track `id`, or none (subtitles off).
    pub fn set_track(&self, kind: TrackKind, id: Option<i64>) {
        let name = match kind {
            TrackKind::Audio => "aid",
            TrackKind::Sub => "sid",
        };
        let _ = self.player.set(name, &id.map_or_else(|| "no".to_string(), |i| i.to_string()));
    }

    /// Plays the file over and over, or once.
    pub fn set_looping(&self, looping: bool) {
        let _ = self.player.set("loop-file", if looping { "inf" } else { "no" });
    }

    /// Plays from A to B (seconds) over and over. None ends the loop.
    pub fn set_ab(&self, ab: Option<(f64, f64)>) {
        let (a, b) = ab.map_or(("no".to_string(), "no".to_string()), |(a, b)| (format!("{a:.3}"), format!("{b:.3}")));
        let _ = self.player.set("ab-loop-a", &a);
        let _ = self.player.set("ab-loop-b", &b);
    }

    /// Has its frames turned as a picture is (see `crate::turn`), as that of a motion photo is.
    pub fn set_turn(&self, turn: u8) {
        self.shared.turn.store(turn, Relaxed);
    }

    /// Shows the video as a sphere looked around in (see `crate::sphere`),
    /// or flat again with None, after any HDR tone mapping.
    pub fn set_sphere(&self, filter: Option<&str>) {
        let mut f = self.shared.filters.lock().unwrap_or_else(|e| e.into_inner());
        f.sphere = filter.map(str::to_string);
        f.apply(&self.player);
        drop(f);
        // Paused, mpv keeps the frame it has until asked for it again; a
        // seek to where it is brings it through the new filters.
        // The first frame comes through them by itself, and a seek waiting
        // for it goes on to another place.
        if self.player.get_flag("pause") == Some(true) && !self.shared.moves.waiting() {
            let at = self.player.get_string("time-pos").unwrap_or_else(|| "0".into());
            self.shared.moves.run(&self.player, &["seek", &at, "absolute+exact"]);
        }
    }

    pub fn set_volume(&self, volume: f64) {
        let _ = self.player.set("volume", &format!("{:.0}", volume.clamp(0.0, MAX_VOLUME)));
    }

    /// Sets the playback speed, 1 being normal. The pitch stays as it is.
    pub fn set_speed(&self, speed: f64) {
        let _ = self.player.set("speed", &format!("{speed}"));
    }

    /// Shows the next (or previous) frame and pauses there.
    pub fn frame_step(&self, forward: bool) {
        self.stray_ticks.set(0);
        self.shared.moves.run(&self.player, &[if forward { "frame-step" } else { "frame-back-step" }]);
    }

    /// Playback position, duration, and volume, for the controls.
    pub fn status(&self) -> (f64, f64, f64) {
        (
            self.player.get_f64("time-pos").unwrap_or(0.0),
            self.player.get_f64("duration").unwrap_or(0.0),
            self.player.get_f64("volume").unwrap_or(100.0),
        )
    }

    /// The video's size as shown (turned upright by its rotation tag), for
    /// Actual Size and the fit of a video. None until mpv knows it.
    pub fn source_size(&self) -> Option<(u32, u32)> {
        let (w, h) = self.player.video_size()?;
        Some(if self.player.rotation() % 180 == 90 { (h, w) } else { (w, h) })
    }

    /// The size of the video itself, before any filter. None until mpv has
    /// decoded a frame.
    pub fn decoded_size(&self) -> Option<(u32, u32)> {
        self.player.decoded_size()
    }

    pub fn decoded_pixels(&self) -> Option<u64> {
        self.player.decoded_pixels()
    }

    pub fn seek_to(&self, secs: f64) {
        #[cfg(feature = "devtools")]
        self.trace.request();
        self.shared.moves.run(&self.player, &["seek", &format!("{secs:.2}"), "absolute"]);
    }

    /// Seeks by `secs` relative to the current position.
    pub fn seek(&self, secs: f64) {
        #[cfg(feature = "devtools")]
        self.trace.request();
        self.shared.moves.run(&self.player, &["seek", &format!("{secs}"), "relative"]);
    }
}

impl Drop for Video {
    #[expect(unsafe_code, reason = "the player is moved out of what is dropped")]
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        // The last share of the player shuts mpv down, which takes 0.2 s: a
        // video that played to its end has only this one left, and closing
        // it held the window that long. It goes on a thread of its own.
        // SAFETY: `player` is not used after this.
        let player = unsafe { std::mem::ManuallyDrop::take(&mut self.player) };
        let gone = std::thread::Builder::new().name("rosier-video-close".into()).spawn(move || drop(player));
        if let Err(e) = gone {
            eprintln!("rosier: closing a video here: {e}");
        }
    }
}

/// Where tone mapping an HDR video stands.
#[derive(Clone, Copy)]
enum Hdr {
    /// mpv has not read the video's transfer yet.
    Unchecked,
    /// libplacebo was asked for at this time and has not shown up yet.
    TryingGpu(Instant),
    /// The video is SDR or tone-mapped, or nothing is left to try.
    Settled,
}

/// How long libplacebo gets to start (its Vulkan setup takes about 0.2 s)
/// before the CPU filter replaces it.
///
/// mpv takes any filter graph without complaint and drops one it cannot build,
/// so the sign it works is the filtered video coming out as SDR.
const GPU_TONE_MAP_WAIT: Duration = Duration::from_millis(1500);

impl Hdr {
    /// Moves on from what mpv now says. `gpu` is the filter tried first.
    fn step(self, player: &Player, gpu: &'static str, filters: &Mutex<Filters>) -> Self {
        let set = |vf: &'static str| {
            let mut f = filters.lock().unwrap_or_else(|e| e.into_inner());
            f.hdr = Some(vf);
            f.apply(player);
        };
        match self {
            Hdr::Unchecked => match player.get_string("video-params/gamma") {
                None => self,
                Some(gamma) if crate::mpv::is_hdr(&gamma) => {
                    set(gpu);
                    Hdr::TryingGpu(Instant::now())
                }
                Some(_) => Hdr::Settled,
            },
            Hdr::TryingGpu(since) => {
                let out = player.get_string("video-out-params/gamma");
                if out.is_some_and(|g| !crate::mpv::is_hdr(&g)) {
                    Hdr::Settled
                } else if since.elapsed() > GPU_TONE_MAP_WAIT {
                    set(crate::mpv::HDR_TO_SDR_CPU);
                    Hdr::Settled
                } else {
                    self
                }
            }
            Hdr::Settled => self,
        }
    }
}

/// How long a paused video may take to hand over its first frame before
/// it is asked again (see `run`).
const FIRST_FRAME_NUDGE: Duration = Duration::from_millis(500);

/// How long steps and seeks wait for a first frame once the file is open.
const NO_FRAME: Duration = Duration::from_secs(1);

/// The steps and seeks asked for before the first frame, which wait for it.
/// None once it is there.
///
/// mpv ends a file sought past its end before then as one with nothing to play,
/// and crashes now and then.
struct Moves(Mutex<Option<Vec<Vec<String>>>>);

impl Default for Moves {
    fn default() -> Self {
        Moves(Mutex::new(Some(Vec::new())))
    }
}

impl Moves {
    fn run(&self, player: &Player, command: &[&str]) {
        let mut waiting = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match waiting.as_mut() {
            Some(w) => w.push(command.iter().map(|s| s.to_string()).collect()),
            None => _ = player.command(command),
        }
    }

    /// Whether the first frame is still to come.
    fn waiting(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Does what was asked for, in order, once the first frame is there.
    fn start(&self, player: &Player) {
        let mut waiting = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for command in waiting.take().into_iter().flatten() {
            let _ = player.command(&command.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }
}

fn run(
    player: &Player,
    shared: &Shared,
    tx: &async_channel::Sender<Msg>,
    #[cfg(feature = "devtools")] trace: &crate::vtrace::VideoTrace,
) {
    let Shared { stop, target, soft, light, turn, glass, filters, moves, from } = shared;
    let mut hdr = Hdr::Unchecked;
    // The first frame always brings its strip: a video that starts paused
    // draws no other, and its controls would show without the glass.
    let mut first = true;
    // What the last frame was drawn for. Paused, a video in a window made larger draws its
    // frame again.
    let mut drawn_for = 0;
    // When the file is open, to ask again for a first frame that does not come.
    let mut restarted_at: Option<Instant> = None;
    let mut nudged = false;
    #[cfg(feature = "devtools")]
    let mut epochs = crate::vtrace::VideoEpochs::default();
    while !stop.load(Relaxed) {
        // With loop-file the file restarts without ending, so these only
        // come when playback really finished or failed.
        let event = player.wait_event(Duration::from_millis(4));
        #[cfg(feature = "devtools")]
        let redraw = epochs.event(&event, trace);
        match event {
            Event::Ended => {
                let _ = tx.force_send(Msg::Ended);
                return;
            }
            // It has played, so it was sought past its end.
            Event::NothingLeft if !first => {
                let _ = tx.force_send(Msg::Ended);
                return;
            }
            Event::Failed | Event::NothingLeft => {
                let _ = tx.force_send(Msg::Failed);
                return;
            }
            Event::Shutdown => return,
            Event::Restarted => restarted_at = restarted_at.or(Some(Instant::now())),
            Event::Other => {}
            #[cfg(feature = "devtools")]
            Event::Seeking => {}
        }
        hdr = hdr.step(player, crate::mpv::HDR_TO_SDR, filters);
        // Opened paused, mpv sometimes decodes the first frame but never
        // hands it over (one run in four or five on a CI runner, when the
        // file took 0.4 s to open), and the picture before stays on screen
        // for good. A seek to where it is, which mpv shows even paused,
        // brings it.
        if first
            && !nudged
            && restarted_at.is_some_and(|t| t.elapsed() > FIRST_FRAME_NUDGE)
            && player.get_flag("pause") == Some(true)
        {
            nudged = true;
            let at = player.get_string("time-pos").unwrap_or_else(|| "0".into());
            let _ = player.command(&["seek", &at, "absolute+exact"]);
        }
        let ready = player.frame_ready() || !first && target.load(Relaxed) != drawn_for;
        // A file that shows no picture is not waited for longer.
        if first && !ready && restarted_at.is_some_and(|t| t.elapsed() > NO_FRAME) {
            moves.start(player);
        }
        #[cfg(feature = "devtools")]
        let ready = ready || redraw;
        // A scene of a file that is shorter now. mpv would show its last frame.
        if first && ready && from.is_some_and(|from| player.get_f64("duration").is_some_and(|long| from >= long)) {
            let _ = tx.force_send(Msg::Failed);
            return;
        }
        if ready {
            let Some(stored) = player.video_size() else { continue };
            if first && *light && player.decoded_pixels().is_some_and(|n| n > LIGHT_PIXELS) {
                // Too much for one thread.
                let _ = player.set("vd-lavc-threads", "0");
                let _ = player.set("hwdec", crate::mpv::HWDEC_COPY);
            }
            let rotation = player.rotation();
            let turn = turn.load(Relaxed);
            let (vw, vh) = crate::turn::size(crate::mpv::stored_shape(stored, rotation), turn);
            let t = target.load(Relaxed);
            drawn_for = t;
            let (tw, th) = ((t >> 32) as u32, (t & 0xffff_ffff) as u32);
            let (across, down) = (f64::from(tw) / f64::from(vw), f64::from(th) / f64::from(vh));
            // A tile is filled, and cuts off what is over. It is not worth more
            // pixels than the video has.
            let scale = if *light && !*soft { across.max(down).min(1.0) } else { across.min(down) };
            let (w, h) =
                (((f64::from(vw) * scale).round() as u32).max(2), ((f64::from(vh) * scale).round() as u32).max(2));
            let (w, h) = crate::mpv::stored_shape(crate::turn::size((w, h), turn), rotation);
            let upright = |frame| crate::turn::apply(crate::mpv::upright(frame, rotation), turn);
            match player.render(w, h).map(upright) {
                // force_send drops the oldest frame if the UI is behind.
                Ok(frame) => {
                    let frame = if *soft { crate::glass::softened(frame) } else { frame };
                    // A paused video draws few frames, and one with the
                    // strip can be dropped behind newer ones (a resize
                    // while the UI is busy): every paused frame brings it,
                    // or the controls would show without the glass.
                    let paused = player.get_flag("pause") == Some(true);
                    let strip = (glass.load(Relaxed) || first || paused).then(|| crate::glass::strip(&frame));
                    if first {
                        first = false;
                        moves.start(player);
                    }
                    _ = tx.force_send(Msg::Frame {
                        image: frame,
                        strip,
                        #[cfg(feature = "devtools")]
                        epoch: epochs.ready,
                    });
                }
                Err(_) => {
                    let _ = tx.force_send(Msg::Failed);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where libplacebo cannot run (no Vulkan, or an FFmpeg without it),
    /// mpv drops the filter and the CPU one takes over.
    #[test]
    fn hdr_falls_back_to_the_cpu_filter() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let clip = crate::test_dir::from_root("tests/fixtures/hdr_ramp.mkv");
        let player = Player::new(&[("loop-file", "inf"), ("mute", "yes")]).unwrap();
        player.command(&["loadfile", &clip.to_string_lossy()]).unwrap();
        let mut hdr = Hdr::Unchecked;
        let deadline = Instant::now() + GPU_TONE_MAP_WAIT + Duration::from_secs(5);
        let mut out = None;
        while Instant::now() < deadline {
            let _ = player.wait_event(Duration::from_millis(20));
            hdr = hdr.step(&player, "lavfi=[nosuchfilter]", &Mutex::default());
            if matches!(hdr, Hdr::Settled) {
                out = player.get_string("video-out-params/gamma");
                if out.as_deref().is_some_and(|g| !crate::mpv::is_hdr(g)) {
                    break;
                }
            }
        }
        assert_eq!(out.as_deref(), Some("bt.1886"));
    }

    /// One thread scales a tile's frame to the same picture as several.
    #[test]
    fn a_tile_looks_the_same_scaled_on_one_thread() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let clip = crate::test_dir::from_root("tests/fixtures/clip.webm");
        let frame = |threads: &str| {
            let opts: Vec<_> =
                LIGHT.iter().map(|&(k, v)| if k == "zimg-threads" { (k, threads) } else { (k, v) }).collect();
            let (video, rx) = Video::open(&clip, true, Some("1.0"), &opts, (48, 30), (true, false)).unwrap();
            video.set_paused(true);
            loop {
                if let Msg::Frame { image, .. } = rx.recv_blocking().unwrap() {
                    return image;
                }
            }
        };
        let (one, four) = (frame("1"), frame("4"));
        // Half the video's size, with its shape.
        assert_eq!((one.width, one.height, four.width, four.height), (48, 32, 48, 32));
        assert!(one.pixels.iter().max() > one.pixels.iter().min(), "it has something to compare");
        assert!(one.pixels == four.pixels);
    }

    /// Paused in a small window that is then made larger, a video draws the frame it has
    /// again.
    #[test]
    fn a_paused_video_is_drawn_for_a_larger_window() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let clip = crate::test_dir::from_root("tests/screens/replaced/long.webm");
        let (video, rx) = Video::start(&clip, true, true, 0.0, 1.0, 0.0).unwrap();
        video.set_target(64, 48);
        video.set_paused(true);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut quiet = Instant::now();
        let mut first = None;
        // Until no frame comes any more.
        while first.is_none() || quiet.elapsed() < Duration::from_millis(600) {
            assert!(Instant::now() < deadline);
            match rx.try_recv() {
                Ok(Msg::Frame { image, .. }) => (first, quiet) = (Some(image.width), Instant::now()),
                Ok(_) => panic!("it ended"),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        let at = video.status().0;
        video.set_target(256, 192);
        loop {
            assert!(Instant::now() < deadline, "still {first:?} wide");
            if let Ok(Msg::Frame { image, .. }) = rx.try_recv() {
                assert!(image.width > first.unwrap() * 2, "{} wide after {first:?}", image.width);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(video.status().0, at, "it stays where it was");
    }

    /// What was asked for before the first frame is done after it.
    #[test]
    fn a_seek_before_the_first_frame_is_done_after_it() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let clip = crate::test_dir::from_root("tests/screens/replaced/long.webm");
        let (video, _rx) = Video::start(&clip, true, false, 0.0, 1.0, 0.0).unwrap();
        video.set_paused(true);
        video.seek(30.0);
        video.seek(-10.0);
        let deadline = Instant::now() + Duration::from_secs(20);
        while (video.status().0 - 20.0).abs() > 1.5 {
            assert!(Instant::now() < deadline, "at {} s", video.status().0);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// With no sound to be had, a video sought past its end has ended. mpv said
    /// the sound failed, which showed as a file that cannot be opened.
    #[test]
    fn a_seek_past_the_end_without_sound_ends_the_video() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        // Its pictures last a second, its sound 30.
        let clip = crate::test_dir::from_root("tests/fixtures/tracks.mkv");
        let no_sound = [("ao", "pcm"), ("ao-pcm-file", "/no/such/folder/sound.wav")];
        let (video, rx) = Video::open(&clip, false, None, &no_sound, (64, 36), (false, false)).unwrap();
        video.set_paused(true);
        video.seek(10.0);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match rx.try_recv() {
                Ok(Msg::Ended) => break,
                Ok(Msg::Failed) => panic!("failed"),
                _ => std::thread::sleep(Duration::from_millis(5)),
            }
            assert!(Instant::now() < deadline, "never ended");
        }
    }

    /// A video that played to its end and is then closed lets go of its player
    /// off the calling thread. Shutting mpv down took 0.2 s, and the window
    /// stood still that long when a video was closed.
    #[test]
    fn a_finished_video_lets_go_of_its_player_off_the_ui_thread() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let clip = crate::test_dir::from_root("tests/fixtures/motion.mp4");
        let (video, rx) = Video::start(&clip, true, false, 0.0, 1.0, 0.0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match rx.recv_blocking() {
                Ok(Msg::Ended | Msg::Failed) | Err(_) => break,
                _ if Instant::now() > deadline => panic!("did not end"),
                _ => {}
            }
        }
        // The thread that played it has let go of its share.
        std::thread::sleep(Duration::from_millis(200));
        let before = crate::mpv::DROPPED_HERE.get();
        drop(video);
        assert_eq!(crate::mpv::DROPPED_HERE.get(), before, "the player was shut down here");
    }

    /// Sought to its end or stepped before its first frame, a video ends or
    /// goes on. mpv said there was nothing to play, which showed as a file that
    /// cannot be opened, and now and then crashed.
    #[test]
    fn a_video_told_to_move_before_its_first_frame_does_not_fail() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let clip = crate::test_dir::from_root("tests/fixtures/clip.webm");
        let moves: [fn(&Video); 5] = [
            |v| v.seek(5.0),
            |v| {
                v.seek(5.0);
                v.seek(-5.0);
                v.set_paused(true);
                v.set_paused(false);
                v.seek_to(0.5);
            },
            |v| {
                v.seek_to(0.5);
                v.frame_step(true);
                v.frame_step(true);
                v.frame_step(false);
            },
            |v| v.frame_step(false),
            |v| v.seek_to(100.0),
        ];
        // The first failed each time, some milliseconds after the file was read.
        for (n, wait) in (0..20u64).map(|i| (0, i)).chain((1..5).map(|n| (n, 6))) {
            let (video, rx) = Video::start(&clip, true, false, 0.0, 1.0, 0.0).unwrap();
            // From the moment mpv has read the file, a little later each time.
            while video.player.get_f64("duration").is_none() {
                std::hint::spin_loop();
            }
            std::thread::sleep(Duration::from_micros(wait * 500));
            moves[n](&video);
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                match rx.try_recv() {
                    Ok(Msg::Ended) | Err(async_channel::TryRecvError::Closed) => break,
                    Ok(Msg::Failed) => panic!("move {n} failed {wait} half ms after it was read"),
                    // A late step may pause it (see `keep_playing`).
                    _ => video.keep_playing(),
                }
                assert!(Instant::now() < deadline, "move {n} after {wait} half ms: never ended");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Plays ROSIER_MANY videos of ROSIER_MANY_DIR at once as tiles do, and says
    /// how long each took to its first picture. ROSIER_MANY_OPTS has options of
    /// mpv ("a=b c=d") to try.
    #[test]
    #[ignore = "a measurement"]
    fn measure_many_tiles() {
        // As rosier starts.
        crate::memory::trim();
        let env = |k: &str, or: &str| std::env::var(k).unwrap_or_else(|_| or.into());
        let n: usize = env("ROSIER_MANY", "60").parse().unwrap();
        let starters: usize = env("ROSIER_MANY_STARTERS", "32").parse().unwrap();
        let mut files: Vec<_> =
            std::fs::read_dir(env("ROSIER_MANY_DIR", ".")).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        let light = env("ROSIER_MANY_OPTS", "light") == "light";
        // With "light", what is added to it.
        let opts = env(if light { "ROSIER_MANY_MORE" } else { "ROSIER_MANY_OPTS" }, "");
        let opts: Vec<(&str, &str)> = opts.split_whitespace().filter_map(|o| o.split_once('=')).collect();
        let cpu = || {
            let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
            let f: Vec<&str> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
            (f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap()) / 100.0
        };
        let next = std::sync::atomic::AtomicUsize::new(0);
        let begin = Instant::now();
        let playing = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..starters {
                s.spawn(|| {
                    loop {
                        let k = next.fetch_add(1, Relaxed);
                        if k >= n {
                            return;
                        }
                        let mut all = if light { LIGHT.to_vec() } else { vec![("audio", "no")] };
                        all.extend(&opts);
                        let side: u32 = env("ROSIER_MANY_SIDE", "320").parse().unwrap();
                        let v =
                            Video::open(&files[k % files.len()], true, Some("2.0"), &all, (side, side), (light, false))
                                .unwrap();
                        v.0.want_glass(false);
                        playing.lock().unwrap().push((v, None::<f64>, 0u32));
                    }
                });
            }
        });
        let opened = begin.elapsed().as_secs_f64();
        let mut playing = playing.into_inner().unwrap();
        let (mut busy, mut at) = (cpu(), Instant::now());
        let mut settled = false;
        while begin.elapsed() < Duration::from_secs(12) {
            if !settled && begin.elapsed() > Duration::from_secs(6) {
                settled = true;
                playing.iter_mut().for_each(|p| p.2 = 0);
                (busy, at) = (cpu(), Instant::now());
            }
            for (v, first, frames) in &mut playing {
                while let Ok(m) = v.1.try_recv() {
                    if matches!(m, Msg::Frame { .. }) {
                        first.get_or_insert(begin.elapsed().as_secs_f64());
                        *frames += 1;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        let secs = at.elapsed().as_secs_f64();
        let cores = (cpu() - busy) / secs;
        let mut firsts: Vec<f64> = playing.iter().map(|p| p.1.unwrap_or(99.0)).collect();
        firsts.sort_by(f64::total_cmp);
        let mut fps: Vec<f64> = playing.iter().map(|p| f64::from(p.2) / secs).collect();
        fps.sort_by(f64::total_cmp);
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let rss = status.lines().find(|l| l.starts_with("VmRSS")).unwrap().split_whitespace().nth(1).unwrap();
        let at = |v: &[f64], q: f64| v[((v.len() - 1) as f64 * q) as usize];
        println!(
            "MANY n={n} opened {opened:.2}s first {:.2}/{:.2}/{:.2}s fps {:.0}/{:.0}/{:.0} cores {cores:.1} rss {} MB  {opts:?}",
            at(&firsts, 0.0),
            at(&firsts, 0.5),
            at(&firsts, 1.0),
            at(&fps, 0.0),
            at(&fps, 0.5),
            at(&fps, 1.0),
            rss.parse::<u64>().unwrap() / 1024,
        );
    }

    /// A part opened for later waits at its first frame, and once played ends where the
    /// part does.
    #[test]
    fn a_part_waits_at_its_start_and_ends_at_its_end() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let clip = crate::test_dir::from_root("tests/fixtures/tracks.mkv");
        for (from, to) in [(0.0, 0.3), (0.2, 0.6), (12.34, 12.7)] {
            let (video, rx) = Video::start_part(&clip, (true, 0.0, 1.0), (from, to)).unwrap();
            let first = within(&rx, 5.0);
            assert!(matches!(first, Some(Msg::Frame { .. })), "nothing shows at {from}");
            let at = video.status().0;
            assert!((at - from).abs() < 0.26, "waits at {at}, not {from}");
            assert!(video.is_paused());
            video.set_paused(false);
            let mut last = at;
            loop {
                match within(&rx, 5.0) {
                    Some(Msg::Frame { .. }) => last = last.max(video.status().0),
                    Some(Msg::Ended) => break,
                    _ => panic!("it neither shows nor ends after {last}"),
                }
            }
            assert!(last <= to + 0.05, "it went on to {last}, past {to}");
        }
    }

    /// The next message, if one comes in `secs`.
    fn within(rx: &async_channel::Receiver<Msg>, secs: f64) -> Option<Msg> {
        let until = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < until {
            if let Ok(msg) = rx.try_recv() {
                return Some(msg);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

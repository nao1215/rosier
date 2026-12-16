//! Video playback inside a pane.
//!
//! Each playing video owns a thread that drives one mpv player: it waits for
//! decoded frames, has mpv scale them to the pane's pixel size, and hands
//! BGRA buffers to the UI through a channel that keeps only the newest frame.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::mpv::{Event, Player, Track, TrackKind};
use crate::turbo::Bgra;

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
    pub trace: Arc<crate::optrace::VideoTrace>,
    player: Arc<Player>,
    stop: Arc<AtomicBool>,
    /// Target size packed as (w << 32 | h), in physical pixels.
    target: Arc<AtomicU64>,
    /// Whether the controls are up, so each frame needs its blurred strip.
    glass: Arc<AtomicBool>,
    filters: Arc<Mutex<Filters>>,
}

/// The video filters in use, which mpv takes as one chain: tone mapping
/// an HDR video, then the projection of a sphere looked around in.
#[derive(Default)]
struct Filters {
    hdr: Option<&'static str>,
    sphere: Option<String>,
}

impl Filters {
    fn apply(&self, player: &Player) {
        let chain: Vec<&str> = self.hdr.into_iter().chain(self.sphere.as_deref()).collect();
        let _ = player.set("vf", &chain.join(","));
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
        let (volume, speed, start_at) = (format!("{volume:.0}"), format!("{speed}"), format!("{start:.1}"));
        let volume_max = format!("{:.0}", crate::pane::MAX_VOLUME);
        let mut opts = vec![
            ("hwdec", crate::mpv::HWDEC_COPY),
            ("mute", if muted { "yes" } else { "no" }),
            ("loop-file", if looping { "inf" } else { "no" }),
            ("keep-open", "no"),
            // Above 100 boosts; mpv stops at 130 unless told otherwise.
            ("volume-max", volume_max.as_str()),
            ("volume", volume.as_str()),
            ("speed", speed.as_str()),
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
        // Only a resume point is passed: with "start=0" mpv seeks before the
        // first frame, needlessly, and an MPEG-TS file with a single keyframe
        // (it has no index to seek by) found nothing to show after it.
        if start > 0.0 {
            opts.push(("start", start_at.as_str()));
        }
        let player = Arc::new(Player::new(&opts)?);
        player.command(&["loadfile", &path.to_string_lossy()])?;
        let stop = Arc::new(AtomicBool::new(false));
        let target = Arc::new(AtomicU64::new((640u64 << 32) | 360));
        let glass = Arc::new(AtomicBool::new(true));
        let filters = Arc::new(Mutex::new(Filters::default()));
        let (tx, rx) = async_channel::bounded(2);
        #[cfg(feature = "devtools")]
        let trace = Arc::new(crate::optrace::VideoTrace::default());
        {
            let (player, stop, target, glass, filters) =
                (player.clone(), stop.clone(), target.clone(), glass.clone(), filters.clone());
            #[cfg(feature = "devtools")]
            let trace = trace.clone();
            std::thread::Builder::new().name("rosier-video".into()).spawn(move || {
                run(
                    &player,
                    &stop,
                    &target,
                    &glass,
                    &filters,
                    &tx,
                    #[cfg(feature = "devtools")]
                    &trace,
                )
            })?;
        }
        Ok((
            Video {
                player,
                stop,
                target,
                glass,
                filters,
                #[cfg(feature = "devtools")]
                trace,
            },
            rx,
        ))
    }

    /// Whether frames come with the blurred strip for the controls: only
    /// while they are shown (it costs 1.5 ms a frame at 4K).
    pub fn want_glass(&self, on: bool) {
        self.glass.store(on, Relaxed);
    }

    pub fn set_target(&self, w: u32, h: u32) {
        self.target.store(((w.max(1) as u64) << 32) | h.max(1) as u64, Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.player.set("mute", if muted { "yes" } else { "no" });
    }

    #[cfg(test)]
    pub(crate) fn is_paused(&self) -> bool {
        self.player.get_flag("pause") == Some(true)
    }

    pub fn set_paused(&self, paused: bool) {
        let _ = self.player.set("pause", if paused { "yes" } else { "no" });
    }

    /// A frame step pauses mpv when its frame is shown, which can be after
    /// the user has already resumed. Called each tick with what the pane
    /// wants, it resumes playback such a late step paused.
    pub fn keep_playing(&self) {
        if self.player.get_flag("pause") == Some(true) {
            self.set_paused(false);
        }
    }

    pub fn chapters(&self) -> Vec<f64> {
        self.player.chapters()
    }

    /// Jumps to the next chapter (`dir` 1) or back one (-1); mpv goes to the
    /// start of the current chapter first when it is a few seconds in.
    pub fn step_chapter(&self, dir: i32) {
        #[cfg(feature = "devtools")]
        self.trace.request();
        let _ = self.player.command(&["add", "chapter", &dir.to_string()]);
    }

    /// The file's audio and subtitle tracks.
    pub fn tracks(&self) -> Vec<Track> {
        self.player.tracks()
    }

    /// Picks audio or subtitle track `id`, or none (subtitles off).
    pub fn set_track(&self, kind: TrackKind, id: Option<i64>) {
        let name = match kind {
            TrackKind::Audio => "aid",
            TrackKind::Sub => "sid",
        };
        let _ = self.player.set(name, &id.map_or("no".to_string(), |i| i.to_string()));
    }

    /// The next audio track, or the next subtitles (then off again).
    pub fn set_looping(&self, looping: bool) {
        let _ = self.player.set("loop-file", if looping { "inf" } else { "no" });
    }

    /// Plays from `a` to `b` (seconds) over and over; None leaves that end
    /// open, both None ends the loop.
    pub fn set_ab(&self, a: Option<f64>, b: Option<f64>) {
        let end = |t: Option<f64>| t.map_or("no".to_string(), |t| format!("{t:.3}"));
        let _ = self.player.set("ab-loop-a", &end(a));
        let _ = self.player.set("ab-loop-b", &end(b));
    }

    /// Shows the video as a sphere looked around in (see `crate::sphere`),
    /// or flat again with None, after any HDR tone mapping.
    pub fn set_sphere(&self, filter: Option<&str>) {
        let mut f = self.filters.lock().unwrap_or_else(|e| e.into_inner());
        f.sphere = filter.map(str::to_string);
        f.apply(&self.player);
        drop(f);
        // Paused, mpv keeps the frame it has until asked for it again; a
        // seek to where it is brings it through the new filters.
        if self.player.get_flag("pause") == Some(true) {
            let at = self.player.get_string("time-pos").unwrap_or_else(|| "0".into());
            let _ = self.player.command(&["seek", &at, "absolute+exact"]);
        }
    }

    /// Turns the camera of a video shown as a sphere. While it plays the
    /// angles go to the filter as it runs; paused, the filter is set anew
    /// (a command alone would wait for the next frame).
    pub fn turn_sphere(&self, filter: &str, angles: &[(&str, String)], paused: bool) {
        if !paused {
            let sent = angles.iter().all(|(name, value)| {
                self.player.command(&["vf-command", crate::sphere::LABEL, *name, value.as_str()]).is_ok()
            });
            if sent {
                self.filters.lock().unwrap_or_else(|e| e.into_inner()).sphere = Some(filter.to_string());
                return;
            }
        }
        // Paused, or an FFmpeg whose v360 takes no commands: set it whole.
        self.set_sphere(Some(filter));
    }

    pub fn set_volume(&self, volume: f64) {
        let _ = self.player.set("volume", &format!("{:.0}", volume.clamp(0.0, crate::pane::MAX_VOLUME)));
    }

    /// Playback speed, 1 being normal. The pitch stays as it is.
    pub fn set_speed(&self, speed: f64) {
        let _ = self.player.set("speed", &format!("{speed}"));
    }

    /// Shows the next (or previous) frame and pauses there.
    pub fn frame_step(&self, forward: bool) {
        let _ = self.player.command(&[if forward { "frame-step" } else { "frame-back-step" }]);
    }

    /// Playback position, duration, and volume, for the controls.
    pub fn status(&self) -> (f64, f64, f64) {
        (
            self.player.get_f64("time-pos").unwrap_or(0.0),
            self.player.get_f64("duration").unwrap_or(0.0),
            self.player.get_f64("volume").unwrap_or(100.0),
        )
    }

    pub fn seek_to(&self, secs: f64) {
        #[cfg(feature = "devtools")]
        self.trace.request();
        let _ = self.player.command(&["seek", &format!("{secs:.2}"), "absolute"]);
    }

    /// Seeks by `secs` relative to the current position.
    pub fn seek(&self, secs: f64) {
        #[cfg(feature = "devtools")]
        self.trace.request();
        let _ = self.player.command(&["seek", &format!("{secs}"), "relative"]);
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Where tone mapping an HDR video stands.
#[derive(Clone, Copy)]
enum Hdr {
    /// mpv has not read the video's transfer yet.
    Unchecked,
    /// libplacebo was asked for at this time and has not shown up yet.
    TryingGpu(Instant),
    /// SDR, tone-mapped, or nothing left to try.
    Settled,
}

/// How long libplacebo gets to start (its Vulkan setup takes about 0.2 s)
/// before the CPU filter replaces it. mpv takes any filter graph without
/// complaint and drops one it cannot build, so the sign it works is the
/// filtered video coming out as SDR.
const GPU_TONE_MAP_WAIT: Duration = Duration::from_millis(1500);

impl Hdr {
    /// Moves on from what mpv now says, `gpu` being the filter tried first.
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

fn run(
    player: &Player,
    stop: &AtomicBool,
    target: &AtomicU64,
    glass: &AtomicBool,
    filters: &Mutex<Filters>,
    tx: &async_channel::Sender<Msg>,
    #[cfg(feature = "devtools")] trace: &crate::optrace::VideoTrace,
) {
    let mut hdr = Hdr::Unchecked;
    // The first frame always brings its strip: a video that starts paused
    // draws no other, and its controls would show without the glass.
    let mut first = true;
    // When the file is open, to ask again for a first frame that does not come.
    let mut restarted_at: Option<Instant> = None;
    let mut nudged = false;
    #[cfg(feature = "devtools")]
    let mut epochs = crate::optrace::VideoEpochs::default();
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
            Event::Failed => {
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
        let ready = player.frame_ready();
        #[cfg(feature = "devtools")]
        let ready = ready || redraw;
        if ready {
            let Some(stored) = player.video_size() else { continue };
            let rotation = player.rotation();
            let (vw, vh) = crate::mpv::stored_shape(stored, rotation);
            let t = target.load(Relaxed);
            let (tw, th) = ((t >> 32) as u32, (t & 0xffff_ffff) as u32);
            let scale = (tw as f64 / vw as f64).min(th as f64 / vh as f64);
            let (w, h) = (((vw as f64 * scale).round() as u32).max(2), ((vh as f64 * scale).round() as u32).max(2));
            let (w, h) = crate::mpv::stored_shape((w, h), rotation);
            match player.render(w, h).map(|frame| crate::mpv::upright(frame, rotation)) {
                // force_send drops the oldest frame if the UI is behind.
                Ok(frame) => {
                    // A paused video draws few frames, and one with the
                    // strip can be dropped behind newer ones (a resize
                    // while the UI is busy): every paused frame brings it,
                    // or the controls would show without the glass.
                    let paused = player.get_flag("pause") == Some(true);
                    let strip = (glass.load(Relaxed) || first || paused).then(|| crate::glass::strip(&frame));
                    first = false;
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
        let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hdr_ramp.mkv");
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
}

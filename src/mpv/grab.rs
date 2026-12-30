//! Single frames of videos and the pictures libmpv decodes, and how long and large files are.

use super::{
    Event, GRAB_WAIT, HWDEC_COPY, PROBE_WAIT, Player, hdr_still_to_sdr, helper, is_hdr, stored_shape, upright,
};
use crate::pixels::Bgra;
use anyhow::Result;
use anyhow::bail;
use std::path::Path;
use std::time::Duration;
use std::time::Instant;

/// The player that opens stills and thumbnails one after the other.
///
/// Making one took 15 ms, a quarter of a small HEIC's thumbnail. One that
/// failed is never used again.
#[derive(Default)]
pub(crate) struct Kept(pub(super) Option<Player>);

/// Which picture of a file to grab.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Take {
    /// The picture. An HDR one is tone-mapped from the start with `tone_first`.
    Color { tone_first: bool },
    /// That of its transparency (see `Heif::alpha_plan`).
    Alpha,
}

/// How long a player may take to let go of its file before it is given up.
const STOP_WAIT: Duration = Duration::from_millis(500);

/// What every picture and thumbnail is opened with, set once per player.
pub(super) const STILL: [(&str, &str); 6] = [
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

/// Without it mpv holds the first frame of a paused file for 200 ms before
/// handing it over: every still and thumbnail paid that.
const LATENCY_HACKS: &str = "yes";

/// How long a still picture's tone mapping may take to show up before the
/// picture is shown without it.
const STILL_TONE_MAP_WAIT: Duration = Duration::from_secs(3);

/// `grab_inner` with a player of its own, let go of off this thread because
/// that can take 0.2 s.
pub(super) fn grab_alone(path: &Path, start: &str, max_long: u32, viewer: bool) -> Result<(Bgra, (u32, u32))> {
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

pub(super) fn grab_inner(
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

pub(super) fn grab_once(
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
pub(super) fn composes_grids(version: &str) -> bool {
    version.starts_with("N-") || ffmpeg_major(version).is_some_and(|major| major >= 9)
}

/// The major version in FFmpeg's version string ("9.1", "n8.0.1",
/// "8.0.1-3ubuntu1"). A build from git ("N-121000-g…") gives none.
pub(super) fn ffmpeg_major(version: &str) -> Option<u32> {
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

pub(super) fn probe_duration_inner(kept: &mut Kept, path: &std::path::Path) -> Result<f64> {
    probe(kept, path, |p| p.get_f64("duration").filter(|d| *d > 0.0))
}

/// Opens `path` without playing it and waits until `read` has an answer.
pub(super) fn probe<T>(kept: &mut Kept, path: &std::path::Path, read: impl Fn(&Player) -> Option<T>) -> Result<T> {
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

pub(super) fn probe_size_inner(kept: &mut Kept, path: &std::path::Path) -> Result<(u32, u32)> {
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

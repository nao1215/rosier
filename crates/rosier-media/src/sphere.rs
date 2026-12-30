//! 360° and 180° pictures and videos, looked around in on a flat screen.
//!
//! Such files are stored equirectangular, longitude across and latitude down. A
//! 360° file covers the whole sphere, a 180° one (VR180) the half in front. VR
//! videos hold two of them, one per eye, side by side or one over the other,
//! and one eye is enough without a headset. The pane shows what a camera at the
//! centre sees. Drag turns it, Ctrl + wheel widens or narrows its view.
//!
//! Pictures are projected here, from the full-size picture. Videos are
//! projected by FFmpeg's v360 filter inside mpv, with the same angles.

use std::path::Path;

use rayon::prelude::*;

use crate::pixels::Bgra;

/// How much of the sphere the file covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    /// The whole sphere, 360° across and 180° up and down.
    Full,
    /// The half in front, 180° across and 180° up and down.
    Half,
}

/// Where the eyes are in a stereo (3D) file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eyes {
    One,
    /// Left eye in the left half.
    SideBySide,
    /// Left eye in the top half.
    TopBottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub cover: Cover,
    pub eyes: Eyes,
}

/// What V steps through, after flat.
///
/// They are the kinds files come in, most common first (VR180 videos are nearly
/// always side by side, 360° ones are one picture, or top and bottom). All six
/// are there, so a file opened in a rarer mode its name gave (`_360_LR`) can
/// come back to it.
pub const MODES: [Mode; 6] = [
    Mode { cover: Cover::Full, eyes: Eyes::One },
    Mode { cover: Cover::Half, eyes: Eyes::SideBySide },
    Mode { cover: Cover::Full, eyes: Eyes::TopBottom },
    Mode { cover: Cover::Half, eyes: Eyes::One },
    Mode { cover: Cover::Full, eyes: Eyes::SideBySide },
    Mode { cover: Cover::Half, eyes: Eyes::TopBottom },
];

impl Mode {
    /// The mode after `mode` in V's round, None being flat.
    pub fn next(mode: Option<Mode>) -> Option<Mode> {
        match mode {
            None => Some(MODES[0]),
            Some(m) => MODES.iter().position(|x| *x == m).and_then(|i| MODES.get(i + 1)).copied(),
        }
    }

    /// The locale key that names this mode.
    pub fn label_key(self) -> &'static str {
        match (self.cover, self.eyes) {
            (Cover::Full, Eyes::One) => "sphere.full",
            (Cover::Full, Eyes::SideBySide) => "sphere.full-sbs",
            (Cover::Full, Eyes::TopBottom) => "sphere.full-tb",
            (Cover::Half, Eyes::One) => "sphere.half",
            (Cover::Half, Eyes::SideBySide) => "sphere.half-sbs",
            (Cover::Half, Eyes::TopBottom) => "sphere.half-tb",
        }
    }

    /// The part of a frame that holds the left eye, as fractions
    /// [x0, y0, x1, y1].
    fn eye(self) -> [f32; 4] {
        match self.eyes {
            Eyes::One => [0.0, 0.0, 1.0, 1.0],
            Eyes::SideBySide => [0.0, 0.0, 0.5, 1.0],
            Eyes::TopBottom => [0.0, 0.0, 1.0, 0.5],
        }
    }
}

/// Where the camera looks, in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Turned right from the file's centre.
    pub yaw: f32,
    /// Up from the horizon.
    pub pitch: f32,
    /// How wide the pane sees, across.
    pub fov: f32,
}

pub(crate) const FOV_MIN: f32 = 30.0;
pub(crate) const FOV_MAX: f32 = 120.0;

impl Default for View {
    fn default() -> Self {
        Self { yaw: 0.0, pitch: 0.0, fov: 90.0 }
    }
}

impl View {
    /// Turns the camera as a drag of (dx, dy) pixels over a pane `width` pixels
    /// wide moves the picture. What was under the pointer follows it, near
    /// enough.
    pub fn drag(&mut self, dx: f32, dy: f32, width: f32) {
        let per_px = self.fov / width.max(1.0);
        self.yaw = wrap(self.yaw - dx * per_px);
        self.pitch = (self.pitch + dy * per_px).clamp(-90.0, 90.0);
    }

    /// Narrows (factor < 1) or widens the view.
    pub fn zoom(&mut self, factor: f32) {
        self.fov = (self.fov * factor).clamp(FOV_MIN, FOV_MAX);
    }

    /// Keeps a 180° file's camera on what was filmed, in a pane `w` × `h`, so
    /// no corner of the view reaches past the edge of the front half.
    ///
    /// A video showed the filmed edge smeared across the back, and a view
    /// tilted up to the pole showed the back past it, black.
    ///
    /// A ray through the view at (x, y), the image plane 1 away, points into
    /// the front half while its depth after the tilt and the turn, (cos pitch -
    /// y sin pitch) cos yaw - x sin yaw, is not negative. That is least at a
    /// corner, so the tilt is held where the top (or bottom) edge reaches the
    /// pole, and the turn where the corners reach the side.
    pub fn keep_in(&mut self, cover: Cover, w: f32, h: f32) {
        if cover != Cover::Half {
            return;
        }
        let half_w = (self.fov.to_radians() / 2.0).tan();
        let half_h = half_w * h.max(1.0) / w.max(1.0);
        let most_pitch = 90.0 - half_h.atan().to_degrees();
        self.pitch = self.pitch.clamp(-most_pitch, most_pitch);
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let depth = (cp - sp.abs() * half_h).max(0.0);
        let most_yaw = depth.atan2(half_w).to_degrees();
        self.yaw = self.yaw.clamp(-most_yaw, most_yaw);
    }

    /// The view's height in degrees, for a pane `w` × `h`.
    fn v_fov(&self, w: u32, h: u32) -> f32 {
        let t = (self.fov.to_radians() / 2.0).tan() * h.max(1) as f32 / w.max(1) as f32;
        (2.0 * t.atan()).to_degrees()
    }
}

/// An angle in degrees brought into -180 (exclusive) to 180.
fn wrap(a: f32) -> f32 {
    let w = (a + 180.0).rem_euclid(360.0) - 180.0;
    if w <= -180.0 { w + 360.0 } else { w }
}

/// What the camera sees of `src`, `out` pixels in size.
pub fn project(src: &Bgra, mode: Mode, view: View, out: (u32, u32)) -> Bgra {
    let (ow, oh) = (out.0.max(1), out.1.max(1));
    let e = mode.eye();
    let (ex, ey) = (e[0] * src.width as f32, e[1] * src.height as f32);
    let (ew, eh) = ((e[2] - e[0]) * src.width as f32, (e[3] - e[1]) * src.height as f32);
    let span = match mode.cover {
        Cover::Full => std::f32::consts::TAU,
        Cover::Half => std::f32::consts::PI,
    };
    // Distance to the image plane, in output pixels.
    let f = ow as f32 / 2.0 / (view.fov.to_radians() / 2.0).tan();
    let (sy, cy) = view.yaw.to_radians().sin_cos();
    let (sp, cp) = view.pitch.to_radians().sin_cos();
    // Opaque black where nothing was filmed.
    let mut pixels = [0u8, 0, 0, 255].repeat((ow * oh) as usize);
    pixels.par_chunks_mut(ow as usize * 4).enumerate().for_each(|(j, row)| {
        let y = oh as f32 / 2.0 - (j as f32 + 0.5);
        for i in 0..ow as usize {
            let x = i as f32 + 0.5 - ow as f32 / 2.0;
            // The ray through this pixel, tilted up by pitch, then turned by yaw.
            let (rx, ry, rz) = (x, y * cp + f * sp, f * cp - y * sp);
            let (rx, rz) = (rx * cy + rz * sy, rz * cy - rx * sy);
            let lon = rx.atan2(rz);
            let lat = (ry / (rx * rx + ry * ry + rz * rz).sqrt()).asin();
            let u = lon / span + 0.5;
            if !(0.0..=1.0).contains(&u) {
                // Behind a 180° file: nothing was filmed there.
                continue;
            }
            let v = 0.5 - lat / std::f32::consts::PI;
            let px = sample(src, ex, ey, ew, eh, u * ew - 0.5, v * eh - 0.5, mode.cover == Cover::Full);
            row[i * 4..i * 4 + 4].copy_from_slice(&px);
        }
    });
    Bgra { width: ow, height: oh, pixels }
}

/// The colour at (x, y) of the eye at (ex, ey) sized ew × eh, blended from its
/// four nearest pixels. Across the left and right edges a 360° picture wraps
/// round.
#[expect(clippy::too_many_arguments, reason = "called for every pixel, always with the same picture")]
fn sample(src: &Bgra, ex: f32, ey: f32, ew: f32, eh: f32, x: f32, y: f32, wraps: bool) -> [u8; 4] {
    let (w, h) = (ew.max(1.0) as i64, eh.max(1.0) as i64);
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let col = |c: i64| if wraps { c.rem_euclid(w) } else { c.clamp(0, w - 1) };
    let (x0, x1) = (col(fx as i64), col(fx as i64 + 1));
    let (y0, y1) = ((fy as i64).clamp(0, h - 1), (fy as i64 + 1).clamp(0, h - 1));
    let at = |cx: i64, cy: i64| {
        let i = ((ey as i64 + cy) * i64::from(src.width) + ex as i64 + cx) as usize * 4;
        &src.pixels[i..i + 4]
    };
    let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    let mut out = [0u8; 4];
    for k in 0..4 {
        let top = f32::from(a[k]) * (1.0 - tx) + f32::from(b[k]) * tx;
        let bottom = f32::from(c[k]) * (1.0 - tx) + f32::from(d[k]) * tx;
        out[k] = (top * (1.0 - ty) + bottom * ty).round() as u8;
    }
    out
}

/// mpv's video filter that shows a video's sphere as `view` sees it, `w` ×
/// `h` pixels.
pub fn video_filter(mode: Mode, view: View, w: u32, h: u32) -> String {
    let input = match mode.cover {
        Cover::Full => "e",
        Cover::Half => "hequirect",
    };
    let stereo = match mode.eyes {
        Eyes::One => "2d",
        Eyes::SideBySide => "sbs",
        Eyes::TopBottom => "tb",
    };
    format!(
        "lavfi=[v360=input={input}:output=flat:in_stereo={stereo}:out_stereo=2d:w={w}:h={h}:yaw={:.2}:pitch={:.2}:h_fov={:.2}:v_fov={:.2}:interp=linear]",
        view.yaw,
        view.pitch,
        view.fov,
        view.v_fov(w, h)
    )
}

/// The mode a file says it is in, when it says so plainly.
///
/// That is a picture's Photo Sphere XMP, or a video's name in the conventions
/// VR players read (`_180_LR`, `_360_TB`, `_3dh`, ...). Anything less certain
/// stays flat, and V switches by hand.
pub fn detect(path: &Path, is_video: bool) -> Option<Mode> {
    if is_video {
        return from_name(path.file_stem()?.to_str()?);
    }
    let ext = crate::media::ext_lower(path)?;
    if !crate::media::JPEG.contains(&ext.as_str()) {
        return None;
    }
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(256 << 10).read_to_end(&mut head).ok()?;
    from_xmp(&head)
}

/// The number a video's name ends in when that alone names its mode, as
/// `city_360` does.
///
/// It says it weakly. `DASH_360` and `clip_180` are as often the height of an
/// ordinary video, so the shape has to bear it out (see `shape_fits`).
pub fn bare_number(path: &Path) -> Option<u32> {
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    [("_360", 360), ("_180", 180)]
        .into_iter()
        .find(|(end, _)| stem.strip_suffix(end).is_some_and(|rest| from_name(rest).is_none()))
        // `clip_LR_360` says it is a 3D one, whose shape is another.
        .filter(|_| from_name(&stem).is_some_and(|m| m.eyes == Eyes::One))
        .map(|(_, n)| n)
}

/// Whether a video of `size` can be a 360° or 180° one (`degrees`), which takes
/// 2:1 for 360° and 1:1 or 2:1 for 180°.
pub fn shape_fits(degrees: u32, size: (u32, u32)) -> bool {
    let is = |ratio: f32| (size.0 as f32 / size.1.max(1) as f32 / ratio - 1.0).abs() < 0.03;
    is(2.0) || (degrees == 180 && is(1.0))
}

/// Google's Photo Sphere XMP: `GPano:ProjectionType="equirectangular"`,
/// as an attribute or an element.
fn from_xmp(head: &[u8]) -> Option<Mode> {
    let start = head.windows(10).position(|w| w == b"<x:xmpmeta")?;
    let text = String::from_utf8_lossy(&head[start..]);
    let at = text.find("GPano:ProjectionType")? + "GPano:ProjectionType".len();
    let rest = text[at..].trim_start_matches(['=', '>', '"', '\'', ' ']);
    rest.to_ascii_lowercase().starts_with("equirectangular").then_some(MODES[0])
}

/// The mode a video's name gives, read as DeoVR and HereSphere do from tokens
/// split on `_`, `-`, `.` and spaces.
fn from_name(stem: &str) -> Option<Mode> {
    let lower = stem.to_ascii_lowercase();
    let tokens: Vec<&str> = lower.split(['_', '-', '.', ' ']).filter(|t| !t.is_empty()).collect();
    let has = |t: &str| tokens.contains(&t);
    const EYES: [&str; 6] = ["lr", "sbs", "tb", "ou", "3dh", "3dv"];
    // A bare 180 or 360 is a mode only where VR players read it: right
    // before the eyes ("dive 360 TB", "_180_LR"), or as the name's last
    // part after an underscore ("city_360"). "Episode 180" and "Lesson-360"
    // are numbers.
    let marks =
        |n: &str| tokens.windows(2).any(|w| w[0] == n && EYES.contains(&w[1])) || lower.ends_with(&format!("_{n}"));
    let (mut cover, mut eyes) = (None, None);
    if marks("180") || has("180x180") || has("vr180") {
        cover = Some(Cover::Half);
    }
    if marks("360") || has("vr360") {
        cover = Some(Cover::Full);
    }
    if has("lr") || has("sbs") || has("3dh") {
        eyes = Some(Eyes::SideBySide);
    }
    if has("tb") || has("ou") || has("3dv") {
        eyes = Some(Eyes::TopBottom);
    }
    if has("180x180") && eyes.is_none() {
        // "180x180_3dh" style always comes with its eyes; alone, it is SBS.
        eyes = Some(Eyes::SideBySide);
    }
    match (cover, eyes) {
        (Some(cover), eyes) => Some(Mode { cover, eyes: eyes.unwrap_or(Eyes::One) }),
        // A 3D video without a cover named is VR180 in practice.
        (None, Some(eyes)) if has("3dh") || has("3dv") => Some(Mode { cover: Cover::Half, eyes }),
        _ => None,
    }
}

/// The size a sphere's view is made at for a pane of `px` physical pixels. That
/// is the pane's own, up to 2560 across (more is drawn enlarged), and some size
/// before the pane is laid out.
pub fn view_size(px: (u32, u32)) -> (u32, u32) {
    const MAX: u32 = 2560;
    let (w, h) = if px.0 < 2 || px.1 < 2 { (1280, 720) } else { px };
    if w <= MAX {
        return (w, h);
    }
    (MAX, (u64::from(h) * u64::from(MAX) / u64::from(w)).max(1) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An equirectangular test picture. Each pixel's blue is its column and its
    /// green its row, in 0..=255 across the eye. Red says which eye.
    fn grid(w: u32, h: u32, eyes: Eyes) -> Bgra {
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let (ew, eh) = match eyes {
            Eyes::One => (w, h),
            Eyes::SideBySide => (w / 2, h),
            Eyes::TopBottom => (w, h / 2),
        };
        for y in 0..h {
            for x in 0..w {
                let (lx, ly) = (x % ew, y % eh);
                let right = x >= ew || y >= eh;
                let i = ((y * w + x) * 4) as usize;
                pixels[i] = (lx * 255 / (ew - 1)) as u8;
                pixels[i + 1] = (ly * 255 / (eh - 1)) as u8;
                pixels[i + 2] = if right { 255 } else { 0 };
                pixels[i + 3] = 255;
            }
        }
        Bgra { width: w, height: h, pixels }
    }

    fn centre(b: &Bgra) -> [u8; 4] {
        let i = (((b.height / 2) * b.width + b.width / 2) * 4) as usize;
        b.pixels[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn the_centre_of_the_view_is_where_the_camera_looks() {
        let src = grid(720, 360, Eyes::One);
        let full = MODES[0];
        // Straight ahead is the middle of the file.
        let c = centre(&project(&src, full, View::default(), (64, 48)));
        assert!((i32::from(c[0]) - 128).abs() <= 2 && (i32::from(c[1]) - 128).abs() <= 2, "{c:?}");
        // Turned right a quarter: three quarters across; up 45°: a quarter down.
        let c = centre(&project(&src, full, View { yaw: 90.0, pitch: 45.0, fov: 90.0 }, (64, 48)));
        assert!((i32::from(c[0]) - 191).abs() <= 2 && (i32::from(c[1]) - 64).abs() <= 2, "{c:?}");
        // Turned nearly round: close to the file's right edge.
        let c = centre(&project(&src, full, View { yaw: 170.0, pitch: 0.0, fov: 90.0 }, (64, 48)));
        assert!((i32::from(c[0]) - 248).abs() <= 2, "{c:?}");
        // Right behind, the left and right edges meet: the colour is
        // blended across the seam, not cut off at it.
        let behind = project(&src, full, View { yaw: 180.0, pitch: 0.0, fov: 90.0 }, (64, 48));
        let row = &behind.pixels[(24 * 64 * 4) as usize..(25 * 64 * 4) as usize];
        assert!(row[..28 * 4].chunks(4).all(|p| p[0] >= 200), "left of the seam is the file's right edge");
        assert!(row[36 * 4..].chunks(4).all(|p| p[0] <= 55), "right of the seam is its left edge");
    }

    #[test]
    fn one_eye_is_shown_and_nothing_behind_a_half_sphere() {
        for eyes in [Eyes::SideBySide, Eyes::TopBottom] {
            let src = grid(720, 720, eyes);
            let out = project(&src, Mode { cover: Cover::Half, eyes }, View::default(), (64, 48));
            // Every pixel comes from the left eye.
            assert!(out.pixels.chunks(4).all(|p| p[2] == 0), "{eyes:?}");
            assert!((i32::from(centre(&out)[0]) - 128).abs() <= 3, "{eyes:?}");
        }
        let src = grid(360, 360, Eyes::One);
        let half = Mode { cover: Cover::Half, eyes: Eyes::One };
        let back = project(&src, half, View { yaw: 180.0, pitch: 0.0, fov: 60.0 }, (32, 24));
        assert!(back.pixels.chunks(4).all(|p| p == [0, 0, 0, 255]));
        // Turned to the side, the edge of what was filmed crosses the view.
        let side = project(&src, half, View { yaw: 90.0, pitch: 0.0, fov: 90.0 }, (64, 48));
        let row = &side.pixels[(24 * 64 * 4) as usize..(25 * 64 * 4) as usize];
        assert!(row[..4 * 4].chunks(4).any(|p| p[..3] != [0, 0, 0]));
        assert!(row[60 * 4..].chunks(4).all(|p| p == [0, 0, 0, 255]));
    }

    #[test]
    fn dragging_follows_the_pointer_and_stops_at_the_poles() {
        let mut v = View::default();
        // Dragging right brings what was on the left into view: turned left.
        v.drag(100.0, 0.0, 1000.0);
        assert!((v.yaw + 9.0).abs() < 1e-4);
        v.drag(0.0, 5000.0, 1000.0);
        assert_eq!(v.pitch, 90.0);
        v.drag(-2100.0, 0.0, 1000.0);
        assert!(v.yaw > -180.0 && v.yaw <= 180.0);
        v.zoom(0.1);
        assert_eq!(v.fov, FOV_MIN);
        v.zoom(100.0);
        assert_eq!(v.fov, FOV_MAX);
        assert!((View::default().v_fov(1600, 900) - 58.72).abs() < 0.1);
    }

    #[test]
    fn a_half_sphere_camera_stays_on_what_was_filmed() {
        let mut v = View { yaw: 170.0, ..View::default() };
        v.keep_in(Cover::Full, 1600.0, 900.0);
        assert_eq!(v.yaw, 170.0, "a full sphere turns all the way");
        // Level, the view's edge stops at the edge of the front half.
        v.keep_in(Cover::Half, 1600.0, 900.0);
        assert!((v.yaw - (90.0 - v.fov / 2.0)).abs() < 1e-3, "{}", v.yaw);
        v.yaw = -170.0;
        v.keep_in(Cover::Half, 1600.0, 900.0);
        assert!((v.yaw + (90.0 - v.fov / 2.0)).abs() < 1e-3, "{}", v.yaw);
    }

    #[test]
    fn regression_a_half_sphere_view_never_shows_what_was_not_filmed() {
        // Dragged up to the pole (or turned to the side and then up), the
        // top of a 180° view looked past the zenith at the back, which was
        // never filmed: a black band. Every view a drag or zoom reaches
        // stays on the filmed half, in a wide, square and tall pane.
        let half = Mode { cover: Cover::Half, eyes: Eyes::One };
        let src = Bgra { width: 64, height: 64, pixels: [255u8, 255, 255, 255].repeat(64 * 64) };
        let drags =
            [(0.0, 5000.0), (0.0, -5000.0), (5000.0, 0.0), (-5000.0, 5000.0), (5000.0, -300.0), (-200.0, 400.0)];
        for (w, h) in [(1600.0, 900.0), (1000.0, 1000.0), (600.0, 1200.0)] {
            for fov in [FOV_MIN, 90.0, FOV_MAX] {
                let mut v = View { fov, ..View::default() };
                for (dx, dy) in drags {
                    v.drag(dx, dy, w);
                    v.keep_in(Cover::Half, w, h);
                    let out = project(&src, half, v, (48, (48.0 * h / w) as u32));
                    let black = out.pixels.chunks(4).filter(|p| p[..3] == [0, 0, 0]).count();
                    assert_eq!(black, 0, "{w}x{h} fov {fov} at {v:?}");
                }
            }
        }
    }

    #[test]
    fn modes_go_round_back_to_flat() {
        let mut m = None;
        let mut seen = Vec::new();
        loop {
            m = Mode::next(m);
            let Some(x) = m else { break };
            seen.push(x);
        }
        assert_eq!(seen, MODES);
        // Every mode a name can give is in the round, so V comes back to it.
        for name in ["dive_360_LR", "show_180_TB", "city_360", "stage_180_LR"] {
            assert!(MODES.contains(&from_name(name).unwrap()), "{name}");
        }
    }

    #[test]
    fn a_bare_number_is_a_mode_only_in_the_shape_of_one() {
        let fits = |name: &str, w, h| bare_number(Path::new(name)).is_none_or(|n| shape_fits(n, (w, h)));
        assert!(!fits("DASH_360.mp4", 640, 360) && !fits("clip_180.mp4", 320, 180));
        assert!(!fits("reel_360.mp4", 360, 640) && !fits("square_360.mp4", 360, 360));
        assert!(fits("city_360.mp4", 3840, 1920) && fits("city_360.mp4", 4096, 2048));
        assert!(fits("concert_180.mp4", 2880, 2880) && fits("concert_180.mp4", 5760, 2880));
        // Said plainly, whatever the shape.
        assert!(fits("trip_180_LR.mp4", 640, 360) && fits("dive 360 TB.mp4", 640, 360));
        assert!(fits("clip_LR_360.mp4", 3840, 960) && fits("clip_TB_180.mp4", 1920, 3840));
        assert!(fits("vr180_LR_360.mp4", 640, 360) && fits("holiday.mp4", 640, 360));
    }

    #[test]
    fn names_and_photo_sphere_xmp_say_the_mode() {
        let half_sbs = Some(Mode { cover: Cover::Half, eyes: Eyes::SideBySide });
        assert_eq!(from_name("Beach_VR180_LR"), half_sbs);
        assert_eq!(from_name("scene-180x180_3dh"), half_sbs);
        assert_eq!(from_name("clip_3dh_8K"), half_sbs);
        assert_eq!(from_name("dive 360 TB"), Some(Mode { cover: Cover::Full, eyes: Eyes::TopBottom }));
        assert_eq!(from_name("city_360"), Some(MODES[0]));
        assert_eq!(from_name("concert_180"), Some(Mode { cover: Cover::Half, eyes: Eyes::One }));
        // Numbers inside other words are not a mode.
        assert_eq!(from_name("IMG_1800"), None);
        assert_eq!(from_name("x360review"), None);
        assert_eq!(from_name("holiday"), None);
        // Nor is a number in a title: episode or lesson numbers.
        assert_eq!(from_name("Episode 180"), None);
        assert_eq!(from_name("Lesson-360"), None);
        assert_eq!(from_name("Top 360 tricks"), None);
        assert_eq!(from_name("part_180_final"), None);
        assert_eq!(from_name("trip_180_LR"), half_sbs);

        let attr = br#"junk<x:xmpmeta><rdf:Description GPano:ProjectionType="equirectangular" GPano:UsePanoramaViewer="True"/></x:xmpmeta>"#;
        assert_eq!(from_xmp(attr), Some(MODES[0]));
        let elem = b"<x:xmpmeta><GPano:ProjectionType>equirectangular</GPano:ProjectionType></x:xmpmeta>";
        assert_eq!(from_xmp(elem), Some(MODES[0]));
        assert_eq!(from_xmp(b"<x:xmpmeta><GPano:ProjectionType>cylindrical</GPano:ProjectionType>"), None);
        assert_eq!(from_xmp(b"GPano:ProjectionType=\"equirectangular\" without a packet"), None);
    }

    #[test]
    fn the_video_filter_names_the_input_and_the_angles() {
        let vf = video_filter(MODES[1], View::default(), 1600, 900);
        assert!(vf.starts_with("lavfi=[v360=input=hequirect:output=flat:in_stereo=sbs:"), "{vf}");
        assert!(vf.contains(":w=1600:h=900:") && vf.contains("h_fov=90.00") && vf.contains("v_fov=58.7"), "{vf}");
    }
}

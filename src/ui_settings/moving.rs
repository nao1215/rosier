//! The drawings that move, and those on the Library page. There six small tiles show which of them move
//! for each choice, and they do move: a landscape goes by in a video, and a
//! book turns its pages.

use std::f32::consts::PI;
use std::time::Duration;

use gpui::{Bounds, Canvas, Context, PathBuilder, Pixels, Rgba, Styled, Window, canvas, fill, point, px, size};

use crate::app::Rosier;
use crate::media::Kind;
use crate::prefs::{ScenesOf, TileMotion};
use crate::theme::{self, Sketch};

/// The size of a drawing.
pub(super) const DRAWING: (f32, f32) = (100.0, 56.0);
/// One tile of it, and from one to the next.
const TILE: (f32, f32) = (30.0, 22.0);
const PITCH: (f32, f32) = (34.0, 26.0);
const ROUND: f32 = 2.5;

/// The drawings start over after so many frames, 3 seconds.
const FRAMES: u32 = 36;
const FRAME: Duration = Duration::from_millis(1000 / 12);
/// The frame the screenshot tests see, with the pointer on its tile and a
/// page half turned.
#[cfg(feature = "devtools")]
const HELD: u32 = 12;

/// The part of a round in which the pointer is on its tile.
const POINTED: (f32, f32) = (0.22, 0.86);

/// The drawings of the open page. They stop when this is dropped.
pub(crate) struct Moving {
    pub(crate) frame: u32,
    _clock: Option<gpui::Task<()>>,
}

/// The frame to hold in a devtools build under the screenshot tests, or the one
/// in ROSIER_DRAWING_FRAME.
fn held() -> Option<u32> {
    #[cfg(feature = "devtools")]
    {
        let asked = std::env::var("ROSIER_DRAWING_FRAME").ok().and_then(|v| v.parse().ok());
        asked.or(std::env::var_os("ROSIER_BUSY_FILE").map(|_| HELD))
    }
    #[cfg(not(feature = "devtools"))]
    None
}

impl Moving {
    pub(super) fn start(cx: &mut Context<Rosier>) -> Self {
        let held = held();
        let clock = held.is_none().then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(FRAME).await;
                    let drawn = this.update(cx, |this, cx| {
                        let Some(moving) = this.shell.settings_window.as_mut().and_then(|w| w.moving.as_mut()) else {
                            return false;
                        };
                        if this.window.window_visible {
                            moving.frame = (moving.frame + 1) % FRAMES;
                            cx.notify();
                        }
                        true
                    });
                    if !drawn.unwrap_or(false) {
                        break;
                    }
                }
            })
        });
        Self { frame: held.unwrap_or(0) % FRAMES, _clock: clock }
    }
}

impl Moving {
    /// How far a drawing is that goes there and back, 0 to 1, with a rest at
    /// either end.
    pub(super) fn there(&self) -> f32 {
        let at = self.frame as f32 / FRAMES as f32;
        if at < 0.5 {
            ease(((at - 0.2) / 0.26).clamp(0.0, 1.0))
        } else {
            1.0 - ease(((at - 0.7) / 0.26).clamp(0.0, 1.0))
        }
    }
}

/// Slow at both ends of `u`, 0 to 1.
fn ease(u: f32) -> f32 {
    u * u * (3.0 - 2.0 * u)
}

/// Draws in the coordinates of `DRAWING`.
struct Pen<'a> {
    window: &'a mut Window,
    at: (f32, f32),
}

impl Pen<'_> {
    fn to(&self, (x, y): (f32, f32)) -> gpui::Point<Pixels> {
        point(px(self.at.0 + x), px(self.at.1 + y))
    }

    fn rect(&mut self, (x, y): (f32, f32), (w, h): (f32, f32), round: f32, color: Rgba) {
        let bounds = Bounds::new(self.to((x, y)), size(px(w), px(h)));
        self.window.paint_quad(fill(bounds, color).corner_radii(px(round)));
    }

    fn shape(&mut self, mut path: PathBuilder, points: &[(f32, f32)], color: Rgba) {
        let points: Vec<_> = points.iter().map(|&p| self.to(p)).collect();
        path.add_polygon(&points, true);
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    /// Hills going by under a sun, `at` of the way round.
    fn landscape(&mut self, (x, y): (f32, f32), at: f32, ink: Sketch) {
        let (w, h) = TILE;
        self.rect((x, y), TILE, ROUND, ink.sky);
        let sun = (x + w * (0.5 + 0.3 * (2.0 * PI * at).cos()), y + h * (0.30 + 0.06 * (2.0 * PI * at).sin()));
        self.rect((sun.0 - 2.8, sun.1 - 2.8), (5.6, 5.6), 2.8, ink.sun);
        let mut hills: Vec<_> = (0..=20)
            .map(|i| {
                let u = i as f32 / 20.0;
                let up = (2.0 * PI * (u * 1.5 + at)).sin() * 3.2 + (2.0 * PI * (u * 3.0 + 2.0 * at)).sin() * 1.2;
                (x + u * w, y + h * 0.66 - up)
            })
            .collect();
        // Round the tile's lower corners.
        for k in 0..=4 {
            let a = PI / 2.0 * k as f32 / 4.0;
            hills.push((x + w - ROUND + ROUND * a.cos(), y + h - ROUND + ROUND * a.sin()));
        }
        for k in 0..=4 {
            let a = PI / 2.0 * (1.0 + k as f32 / 4.0);
            hills.push((x + ROUND + ROUND * a.cos(), y + h - ROUND + ROUND * a.sin()));
        }
        self.shape(PathBuilder::fill(), &hills, ink.hills);
    }

    /// An open book whose page turns twice, `at` of the way round.
    fn book(&mut self, (x, y): (f32, f32), at: f32, ink: Sketch) {
        let (cx, top, bottom) = (x + TILE.0 / 2.0, y + 3.5, y + TILE.1 - 3.5);
        self.rect((x, y), TILE, ROUND, ink.shelf);
        for (left, lines) in [(cx - 10.5, cx - 8.5), (cx + 0.5, cx + 2.5)] {
            self.rect((left, top), (10.0, bottom - top), 0.0, ink.page);
            for k in 0..3 {
                self.rect((lines, top + 3.0 + k as f32 * 3.6), (6.0, 1.0), 0.0, ink.lines);
            }
        }
        let turned = ease(((at * 2.0).fract() / 0.62).min(1.0));
        if turned > 0.0 && turned < 1.0 {
            let (edge, lift) = (cx + 10.5 * (PI * turned).cos(), 2.6 * (PI * turned).sin());
            let leaf = [(cx, top), (edge, top - lift), (edge, bottom - lift), (cx, bottom)];
            self.shape(PathBuilder::fill(), &leaf, ink.leaf);
            self.shape(PathBuilder::stroke(px(0.7)), &leaf, ink.leaf_edge);
        }
    }

    fn pointer(&mut self, (x, y): (f32, f32)) {
        let shape = [(0.0, 0.0), (0.0, 17.0), (4.2, 13.3), (7.0, 19.3), (10.0, 18.0), (7.2, 12.2), (12.6, 11.8)];
        let shape = shape.map(|(dx, dy)| (x + dx, y + dy));
        self.shape(PathBuilder::fill(), &shape, theme::pointer_sketch().0);
        self.shape(PathBuilder::stroke(px(1.4)), &shape, theme::pointer_sketch().1);
    }
}

/// A long video with the parts of it that `of` picks, which come down one after another to
/// play as one. A loop is between its two marks, and what is watched often has a hill over it.
pub(super) fn scenes_drawing(of: ScenesOf, frame: u32) -> Canvas<()> {
    const HIGH: f32 = 9.0;
    const TOP: f32 = 15.0;
    // Each part's place in the video, how wide it is, and whether it is a loop.
    const PARTS: [(f32, f32, bool); 3] = [(8.0, 20.0, true), (40.0, 14.0, false), (68.0, 18.0, false)];
    let (video, accent, hill) = (theme::sketch(false).sky, theme::accent(), theme::text_faint());
    let round = frame as f32 / FRAMES as f32;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let mut pen = Pen { window, at: (f32::from(bounds.origin.x), f32::from(bounds.origin.y)) };
            let (left, wide) = (2.0, DRAWING.0 - 4.0);
            let picked: Vec<_> =
                PARTS.into_iter().filter(|&(.., ab)| if ab { of.loops() } else { of.watched() }).collect();
            let top = if picked.is_empty() { (DRAWING.1 - HIGH) / 2.0 } else { TOP };
            pen.rect((left, top), (wide, HIGH), ROUND, video);
            let joined: f32 = picked.iter().map(|(_, w, _)| w + 1.0).sum::<f32>() - 1.0;
            let mut to = left + (wide - joined) / 2.0;
            for (k, (from, w, ab)) in picked.into_iter().enumerate() {
                let from = left + from;
                pen.rect((from, top), (w, HIGH), 0.0, accent);
                if ab {
                    for x in [from - 1.0, from + w - 1.0] {
                        pen.rect((x, top - 5.0), (2.0, HIGH + 7.0), 1.0, accent);
                    }
                } else {
                    let mut path = PathBuilder::fill();
                    let at = |x: f32, y: f32| pen.to((x, y));
                    path.move_to(at(from - 4.0, top - 1.5));
                    path.curve_to(at(from + w / 2.0, top - 11.0), at(from + w * 0.2, top - 2.0));
                    path.curve_to(at(from + w + 4.0, top - 1.5), at(from + w * 0.8, top - 2.0));
                    path.close();
                    if let Ok(path) = path.build() {
                        pen.window.paint_path(path, hill);
                    }
                }
                let down = ease(((round - 0.1 * k as f32) / 0.2).clamp(0.0, 1.0));
                if down > 0.0 {
                    pen.rect((from + (to - from) * down, top + 21.0 * down), (w, HIGH), 0.0, accent);
                }
                to += w + 1.0;
            }
        },
    )
    .w(px(DRAWING.0))
    .h(px(DRAWING.1))
    .flex_none()
}

/// Tiles of `kind`, those moving that `motion` moves, in `frame`.
pub(super) fn drawing(kind: Kind, motion: TileMotion, frame: u32) -> Canvas<()> {
    // The colors of the scheme this is drawn in, not of the next window's.
    let (moves, rests) = (theme::sketch(true), theme::sketch(false));
    let round = frame as f32 / FRAMES as f32;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let mut pen = Pen { window, at: (f32::from(bounds.origin.x), f32::from(bounds.origin.y)) };
            let on_it = (POINTED.0..POINTED.1).contains(&round);
            for k in 0..6u8 {
                let (row, col) = (f32::from(k / 3), f32::from(k % 3));
                let at = (1.0 + col * PITCH.0, 2.0 + row * PITCH.1);
                let pointed = motion == TileMotion::Pointed && k == 1 && on_it;
                let since = match motion {
                    TileMotion::All => round,
                    TileMotion::Pointed if pointed => (round - POINTED.0) / (POINTED.1 - POINTED.0),
                    _ => 0.0,
                };
                let ink = if motion == TileMotion::All || pointed { moves } else { rests };
                if kind == Kind::Book {
                    // Not all of them turn at the same time.
                    let ahead = if motion == TileMotion::All { f32::from(k) * 0.083 } else { 0.0 };
                    pen.book(at, (since + ahead).fract(), ink);
                } else {
                    pen.landscape(at, since + f32::from(k) * 0.17, ink);
                }
            }
            if motion == TileMotion::Pointed {
                let there = if round < POINTED.0 {
                    ease(round / POINTED.0)
                } else if on_it {
                    1.0
                } else {
                    1.0 - ease((round - POINTED.1) / (1.0 - POINTED.1))
                };
                pen.pointer((54.0 + 34.0 * (1.0 - there), 15.0 + 24.0 * (1.0 - there)));
            }
        },
    )
    .w(px(DRAWING.0))
    .h(px(DRAWING.1))
    .flex_none()
}

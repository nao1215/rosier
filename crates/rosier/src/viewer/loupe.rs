//! The magnifier. While the right button or X is held over a picture or a page,
//! a box around the pointer shows it larger.
//!
//! What it shows is decoded again for its size, so small lettering comes out
//! sharp and a PDF page is drawn anew instead of its pixels blown up.

use crate::library::Library;

use gpui::Context;

use super::books::Books;
use super::decode::decode_pages_zoomed;
use crate::app::Rosier;
use crate::jobs;
use crate::pane::{Making, Pane};
use crate::render_images::{Drawable, to_render_image};
use rosier_media::media::Entry;
use rosier_media::pixels::Bgra;

/// Its share of the pane's width, unless the settings make it larger or smaller. `WIDTHS` is the least and most that makes in
/// layout pixels.
///
/// It is about a speech bubble on a page fitted to the window, whether that is
/// a quarter of a small one or a 4K screen.
pub(crate) const SHARE: f32 = 0.32;
const WIDTHS: (f32, f32) = (360.0, 900.0);
/// Its height, as a share of its width.
pub(crate) const TALL: f32 = 2.0 / 3.0;
/// The least it stays from the pane's edges.
const INSET: f32 = 12.0;
/// How much larger it shows what is under it at first. `NOTCH` is what one
/// notch of the wheel changes, and `ZOOMS` the ends.
const FIRST_ZOOM: f32 = 2.0;
const NOTCH: f32 = 1.25;
const ZOOMS: (f32, f32) = (1.25, 8.0);

/// A place in a pane, x, y, width and height in layout pixels.
type Rect = (f32, f32, f32, f32);
/// A place in a picture, x, y, width and height in pixels.
type Pixels = (u32, u32, u32, u32);

/// What holds the magnifier up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeldBy {
    Button,
    Key,
}

/// The magnifier while it is up.
pub(crate) struct Loupe {
    pub(crate) pane: usize,
    held_by: HeldBy,
    /// Where the pointer is, from the pane's corner.
    at: (f32, f32),
    /// What it last cut and where that goes in the pane. The box moves with
    /// it, so a slow cut never shows the wrong place.
    pub(crate) shown: Option<(Drawable, Rect)>,
    /// The pictures and pages under it, decoded for its size.
    sources: Vec<Source>,
    /// The one being decoded.
    loading: Option<String>,
    /// What the cut on screen, or the one under way, was made for.
    cut_for: Option<Wanted>,
    making: Making,
}

/// The magnifier, up or not, and how much larger it shows things.
pub(crate) struct Magnifier {
    /// While the right button or X holds it up.
    pub(super) loupe: Option<Loupe>,
    pub(super) zoom: f32,
}

impl Default for Magnifier {
    fn default() -> Self {
        Self { loupe: None, zoom: FIRST_ZOOM }
    }
}

#[cfg(test)]
impl Loupe {
    /// The long side of each picture read for it.
    pub(crate) fn source_sizes(&self) -> Vec<i32> {
        let long = |i: &Drawable| i32::from(i.size(0).width).max(i32::from(i.size(0).height));
        self.sources.iter().filter_map(|s| s.image.as_ref().map(long)).collect()
    }
}

/// A picture, or the pages of a view joined, decoded for the magnifier.
struct Source {
    name: String,
    /// The long side it was asked at.
    long: u32,
    /// None when it could not be read again, and what the pane drew is used.
    image: Option<Drawable>,
    /// Whether it came no larger when asked at a larger size, so it is all the
    /// file has.
    whole: bool,
}

/// One picture the pane draws, with where it is, what it draws, and how to read
/// it again.
struct Part {
    rect: Rect,
    drawn: Option<Drawable>,
    from: From,
}

enum From {
    File(Box<Entry>),
    View { pages: Vec<Entry>, rtl: bool, crop: bool },
}

impl From {
    /// Names what is read, as it is now and as it is shown, turned by the user and cut.
    fn name(&self) -> String {
        let file = |e: &Entry| {
            let version = (e.size, e.mtime, e.mtime_ns);
            format!("{:?} {version:?} {}", e.path, rosier_media::turn::of(&e.path))
        };
        match self {
            From::File(e) => file(e),
            From::View { pages, rtl, crop } => {
                format!("{rtl} {crop} {}", pages.iter().map(file).collect::<Vec<_>>().join(" "))
            }
        }
    }

    /// How many pages share the width.
    fn across(&self) -> f32 {
        match self {
            From::File(_) => 1.0,
            From::View { pages, .. } => pages.len().max(1) as f32,
        }
    }

    fn read(&self, long: u32) -> anyhow::Result<Drawable> {
        match self {
            From::File(e) => to_render_image(rosier_media::picture::decode_zoomed(e, long)?.image)
                .ok_or_else(|| anyhow::anyhow!("cannot draw the picture")),
            From::View { pages, rtl, crop } => {
                let view = decode_pages_zoomed(pages, *rtl, long, *crop)?;
                // One page alone would be drawn over the place of both.
                anyhow::ensure!(view.complete, "a page could not be read");
                Ok(view.image)
            }
        }
    }
}

/// A cut to make, with the pictures (by address) and their places, the part of
/// the pane it shows and its size in screen pixels.
#[derive(Clone, PartialEq, Debug)]
struct Wanted {
    pieces: Vec<(gpui::ImageId, Rect)>,
    area: Rect,
    size: (u32, u32),
}

/// Where the magnifier goes in a `w`x`h` pane with the pointer `at`, `scale`
/// times as large as usual. That is around the pointer, but inside the pane.
fn place(at: (f32, f32), w: f32, h: f32, scale: f32) -> Rect {
    let wide = ((w * SHARE).clamp(WIDTHS.0, WIDTHS.1) * scale).round();
    let bw = wide.min(w - 2.0 * INSET).max(1.0);
    let bh = (wide * TALL).round().min(h - 2.0 * INSET).max(1.0);
    let along = |at: f32, b: f32, len: f32| (at - b / 2.0).min(len - INSET - b).max(INSET.min((len - b) / 2.0));
    (along(at.0, bw, w), along(at.1, bh, h), bw, bh)
}

/// The part of the pane the magnifier at `b` shows `zoom` times as large.
/// The point under the pointer stays under it, also where the box is held
/// back by the pane's edge, so the corners of a page can be reached.
fn area(b: Rect, at: (f32, f32), zoom: f32) -> Rect {
    (at.0 - (at.0 - b.0) / zoom, at.1 - (at.1 - b.1) / zoom, b.2 / zoom, b.3 / zoom)
}

/// What of a picture at `rect` lies in `area`. None when none of it does.
///
/// It comes as fractions of the picture [x0, y0, x1, y1], and where that goes
/// in a box of `size` pixels (x, y, width, height).
fn piece(rect: Rect, area: Rect, size: (u32, u32)) -> Option<([f32; 4], Pixels)> {
    let (x0, x1) = (rect.0.max(area.0), (rect.0 + rect.2).min(area.0 + area.2));
    let (y0, y1) = (rect.1.max(area.1), (rect.1 + rect.3).min(area.1 + area.3));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let frac = |v: f32, from: f32, len: f32| ((v - from) / len).clamp(0.0, 1.0);
    let n = [frac(x0, rect.0, rect.2), frac(y0, rect.1, rect.3), frac(x1, rect.0, rect.2), frac(y1, rect.1, rect.3)];
    // Both ends are rounded, so two pages side by side leave no gap.
    let px = |v: f32, from: f32, len: f32, of: u32| ((v - from) / len * of as f32).round().clamp(0.0, of as f32) as u32;
    let (l, r) = (px(x0, area.0, area.2, size.0), px(x1, area.0, area.2, size.0));
    let (t, b) = (px(y0, area.1, area.3, size.1), px(y1, area.1, area.3, size.1));
    (r > l && b > t && n[2] > n[0] && n[3] > n[1]).then_some((n, (l, t, r - l, b - t)))
}

/// Draws what `area` holds of `pieces` into a picture of `size`. Outside
/// them it is black, as the pane is.
fn draw(pieces: &[(Drawable, Rect)], area: Rect, size: (u32, u32)) -> Bgra {
    let mut out =
        Bgra { width: size.0, height: size.1, pixels: [0, 0, 0, 255].repeat(size.0 as usize * size.1 as usize) };
    for (image, rect) in pieces {
        let Some((n, (x, y, w, h))) = piece(*rect, area, size) else { continue };
        let of = image.size(0);
        let of = (i32::from(of.width) as u32, i32::from(of.height) as u32);
        let Some(Ok(cut)) = image.as_bytes(0).map(|b| rosier_media::resize::cut_from(of, b, n, (w, h), false)) else {
            continue;
        };
        let row = w as usize * 4;
        for line in 0..h as usize {
            let to = ((y as usize + line) * size.0 as usize + x as usize) * 4;
            out.pixels[to..to + row].copy_from_slice(&cut.pixels[line * row..(line + 1) * row]);
        }
    }
    out
}

/// The still pictures `p` draws, empty while the next one is being
/// read. None for a video, an animation, a view looked around in and a pane
/// with nothing to show.
fn parts(p: &Pane, books: &Books, lib: &Library) -> Option<Vec<Part>> {
    if p.play.video.is_some() || p.around.mode.is_some() || p.notes.error.is_some() || p.source.is_none() {
        return None;
    }
    let column = p.pages(lib).column();
    if let Some((_, pages)) = column.pages() {
        let images = pages.into_iter().filter_map(|(rect, k)| {
            let e = column.entry(k)?;
            let page = p.reading.column.pages.iter().find(|s| s.path == e.path);
            // Not an animation, nor a page not known yet to be none.
            let page = page.filter(|s| !s.animated)?;
            Some(Part { rect, drawn: Some(page.image.clone()), from: From::File(Box::new(e)) })
        });
        return Some(images.collect());
    }
    let Some(frame) = p.screen.frame.as_ref().filter(|_| p.on_screen()) else { return Some(Vec::new()) };
    if frame.frame_count() > 1 {
        return None;
    }
    let from = match p.pages(lib).view() {
        Some((pages, rtl)) => From::View { pages, rtl, crop: books.crops(lib, p) },
        None => {
            let e = p.current().and_then(|i| lib.entries().get(i))?;
            From::File(Box::new(e.clone()))
        }
    };
    let of = frame.size(0);
    let fit = p.view.base(i32::from(of.width) as f32, i32::from(of.height) as f32);
    let rect = crate::pane::zoomed(fit, p.view.rect.2, p.view.rect.3, p.view.zoom, p.view.pan);
    Some(vec![Part { rect, drawn: Some(frame.clone()), from }])
}

impl Magnifier {
    /// Shows things larger by `n` notches of the wheel, or smaller. Returns how large now, in words.
    fn turned(&mut self, n: i32) -> String {
        self.zoom = (self.zoom * NOTCH.powi(n)).clamp(ZOOMS.0, ZOOMS.1);
        crate::i18n::times(f64::from((self.zoom * 10.0).round()) / 10.0)
    }

    /// Takes the magnifier away, if `held_by` holds it up.
    pub(crate) fn let_go(&mut self, held_by: HeldBy, cx: &mut Context<Rosier>) {
        if self.loupe.as_ref().is_some_and(|l| l.held_by == held_by) {
            self.close(cx);
        }
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Rosier>) {
        if self.loupe.take().is_some() {
            // The controls stay away until the pointer moves on its own.
            cx.notify();
        }
    }

    pub(crate) fn is_up(&self) -> bool {
        self.loupe.is_some()
    }

    pub(crate) fn pane(&self) -> Option<usize> {
        self.loupe.as_ref().map(|l| l.pane)
    }
}

impl crate::viewer::Viewer {
    /// Makes the magnifier show things larger (the wheel turned away from the
    /// user) or smaller (towards them). Returns whether it is up.
    pub(crate) fn loupe_wheel(
        &mut self,
        lib: &Library,
        settings: &crate::prefs::Settings,
        nav: &crate::navigation::Navigation,
        input: &mut crate::input::Input,
        delta: &gpui::ScrollDelta,
        cx: &mut Context<Rosier>,
    ) -> bool {
        let Some(ix) = self.magnifier.loupe.as_ref().map(|l| l.pane).filter(|&ix| ix < self.panes.len()) else {
            return false;
        };
        let n = input.notches(crate::app::WheelOver::Magnifier(ix), delta);
        if n != 0 {
            let text = self.magnifier.turned(n);
            self.note_key(ix, text, cx);
            self.magnifier.update(&self.panes, &self.books, lib, settings, nav, cx);
            cx.notify();
        }
        true
    }
}

impl Magnifier {
    /// Moves the magnifier with the pointer to `at`, in window coordinates. It
    /// goes away when it was held by the button and `button` says that is up.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn moved(
        &mut self,
        panes: &[Pane],
        books: &Books,
        lib: &Library,
        settings: &crate::prefs::Settings,
        nav: &crate::navigation::Navigation,
        window: &crate::window::MainWindow,
        at: gpui::Point<gpui::Pixels>,
        button: bool,
        cx: &mut Context<Rosier>,
    ) {
        let top = window.titlebar_h();
        let Some(loupe) = self.loupe.as_mut() else { return };
        // The button was let go where the window did not hear of it.
        if loupe.held_by == HeldBy::Button && !button {
            self.close(cx);
            return;
        }
        let Some((x, y, w, h)) = panes.get(loupe.pane).map(|p| p.view.rect) else { return };
        let at = (f32::from(at.x) - x, f32::from(at.y) - top - y);
        loupe.at = (at.0.clamp(0.0, w), at.1.clamp(0.0, h));
        self.update(panes, books, lib, settings, nav, cx);
    }

    /// Cuts what the magnifier shows now, if that changed, and decodes what
    /// lies under it for its size. Until that is done, it shows what the
    /// pane drew, enlarged.
    pub(crate) fn update(
        &mut self,
        panes: &[Pane],
        books: &Books,
        lib: &Library,
        settings: &crate::prefs::Settings,
        nav: &crate::navigation::Navigation,
        cx: &mut Context<Rosier>,
    ) {
        let Some(loupe) = &self.loupe else { return };
        let Some(parts) = panes.get(loupe.pane).and_then(|p| parts(p, books, lib)).filter(|_| nav.in_player()) else {
            self.close(cx);
            return;
        };
        if parts.is_empty() {
            // Still held: it comes back with the next picture. A cut under
            // way is of the one before.
            if let Some(loupe) = self.loupe.as_mut() {
                (loupe.cut_for, loupe.making) = (None, Making::default());
                loupe.shown = None;
                cx.notify();
            }
            return;
        }
        let p = &panes[loupe.pane];
        let (_, _, w, h) = p.view.rect;
        let scale = p.view.px_size.0 as f32 / w.max(1.0);
        let zoom = self.zoom;
        let b = place(loupe.at, w, h, settings.magnifier_scale());
        let area = area(b, loupe.at, zoom);
        let size = (((b.2 * scale).round() as u32).max(1), ((b.3 * scale).round() as u32).max(1));
        let Some(loupe) = self.loupe.as_mut() else { return };
        let mut pieces = Vec::new();
        let mut read = None;
        let mut names = Vec::new();
        for part in parts {
            let name = part.from.name();
            names.push(name.clone());
            if piece(part.rect, area, size).is_none() {
                continue;
            }
            let (_, _, pw, ph) = part.rect;
            let need = (ph.max(pw / part.from.across()) * scale * zoom).min(crate::pane::WHOLE_MAX as f32) as u32;
            let have = loupe.sources.iter().find(|s| s.name == name);
            if have.is_none_or(|s| !s.whole && s.long < need) && read.is_none() {
                // A little more, so turning the wheel up does not read it
                // again at every notch.
                read = Some((name, (need + need / 4).min(crate::pane::WHOLE_MAX), part.from));
            }
            if let Some(image) = have.and_then(|s| s.image.clone()).or(part.drawn) {
                pieces.push((image, part.rect));
            }
        }
        loupe.sources.retain(|s| names.contains(&s.name));
        if let Some((name, long, from)) = read.filter(|_| loupe.loading.is_none()) {
            loupe.loading = Some(name.clone());
            jobs::run(cx, async move { from.read(long) }, move |this, res, cx| {
                // Let go meanwhile, or up again for another picture.
                let Some(loupe) = this.viewer.magnifier.loupe.as_mut().filter(|l| l.loading.as_ref() == Some(&name))
                else {
                    return;
                };
                loupe.loading = None;
                let image = res.ok();
                // By its size alone it cannot be told: cut margins and
                // half pages come out smaller than asked too.
                let before = loupe.sources.iter().find(|s| s.name == name).and_then(|s| s.image.as_ref());
                let whole = image.as_ref().is_none_or(|i| before.is_some_and(|b| b.size(0) == i.size(0)));
                loupe.sources.retain(|s| s.name != name);
                loupe.sources.push(Source { name, long, image, whole });
                this.viewer.magnifier.update(
                    &this.viewer.panes,
                    &this.viewer.books,
                    &this.base.lib,
                    &this.base.settings,
                    &this.base.nav,
                    cx,
                );
            });
        }
        let wanted = Wanted { pieces: pieces.iter().map(|(i, r)| (i.id, *r)).collect(), area, size };
        if loupe.cut_for.as_ref() == Some(&wanted) {
            return;
        }
        if loupe.making.waits() {
            return;
        }
        loupe.making.begin();
        loupe.cut_for = Some(wanted.clone());
        jobs::run(cx, async move { to_render_image(draw(&pieces, area, size)) }, move |this, image, cx| {
            let Some(loupe) = this.viewer.magnifier.loupe.as_mut().filter(|l| l.cut_for.as_ref() == Some(&wanted))
            else {
                return;
            };
            loupe.making.end();
            if let Some(image) = image {
                loupe.shown = Some((image, b));
            }
            if std::mem::take(&mut loupe.making.again) {
                this.viewer.magnifier.update(
                    &this.viewer.panes,
                    &this.viewer.books,
                    &this.base.lib,
                    &this.base.settings,
                    &this.base.nav,
                    cx,
                );
            }
            cx.notify();
        });
    }
}

impl Rosier {
    /// Puts the magnifier up in pane `ix` with the pointer `at` (from the
    /// pane's corner), if it shows a still picture or pages.
    fn loupe_up(&mut self, ix: usize, at: (f32, f32), held_by: HeldBy, cx: &mut Context<Self>) {
        if self.viewer.magnifier.loupe.is_some()
            || !self.base.nav.in_player()
            || self.shell.dialog_open()
            || self.menu_open()
        {
            return;
        }
        if self
            .viewer
            .panes
            .get(ix)
            .and_then(|p| parts(p, &self.viewer.books, &self.base.lib))
            .is_none_or(|p| p.is_empty())
        {
            return;
        }
        self.viewer.magnifier.loupe = Some(Loupe {
            pane: ix,
            held_by,
            at,
            shown: None,
            sources: Vec::new(),
            loading: None,
            cut_for: None,
            making: Making::default(),
        });
        self.viewer.magnifier.update(
            &self.viewer.panes,
            &self.viewer.books,
            &self.base.lib,
            &self.base.settings,
            &self.base.nav,
            cx,
        );
        cx.notify();
    }

    /// As `loupe_up`, in the pane under `at` (window coordinates).
    pub(crate) fn loupe_at(&mut self, at: gpui::Point<gpui::Pixels>, held_by: HeldBy, cx: &mut Context<Self>) {
        let (x, y) = (f32::from(at.x), f32::from(at.y) - self.base.window.titlebar_h());
        let inside = |r: Rect| (r.0..r.0 + r.2).contains(&x) && (r.1..r.1 + r.3).contains(&y);
        if let Some(ix) = self.viewer.panes.iter().position(|p| inside(p.view.rect)) {
            let (px, py, ..) = self.viewer.panes[ix].view.rect;
            self.loupe_up(ix, (x - px, y - py), held_by, cx);
        }
    }
}

impl Magnifier {
    /// Whether the magnifier still has something to read or draw.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn is_busy(&self) -> bool {
        self.loupe.as_ref().is_some_and(|l| l.making.busy || l.making.again || l.loading.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_around_the_pointer_and_inside_the_pane() {
        assert_eq!(place((750.0, 500.0), 1500.0, 1000.0, 1.0), (510.0, 340.0, 480.0, 320.0));
        assert_eq!(place((0.0, 0.0), 1500.0, 1000.0, 1.0), (12.0, 12.0, 480.0, 320.0));
        assert_eq!(place((1500.0, 1000.0), 1500.0, 1000.0, 1.0), (1008.0, 668.0, 480.0, 320.0));
        // It grows with the pane, within limits.
        let size = |w, h| (place((0.0, 0.0), w, h, 1.0).2, place((0.0, 0.0), w, h, 1.0).3);
        assert_eq!((size(640.0, 400.0), size(3840.0, 2160.0)), ((360.0, 240.0), (900.0, 600.0)));
        // A small pane: as large as it has room for.
        // As the settings have it, and never past the pane.
        assert_eq!(place((750.0, 500.0), 1500.0, 1000.0, 2.0), (270.0, 180.0, 960.0, 640.0));
        assert_eq!(place((750.0, 500.0), 1500.0, 1000.0, 0.5), (630.0, 420.0, 240.0, 160.0));
        assert_eq!(place((0.0, 0.0), 700.0, 1000.0, 2.0).2, 676.0);
        assert_eq!(place((10.0, 190.0), 300.0, 200.0, 1.0), (12.0, 12.0, 276.0, 176.0));
        let tiny = place((5.0, 5.0), 10.0, 10.0, 1.0);
        assert!(tiny.2 >= 1.0 && tiny.0 >= 0.0 && tiny.0 + tiny.2 <= 10.0, "{tiny:?}");
    }

    #[test]
    fn the_point_under_the_pointer_stays_under_it() {
        for at in [(800.0, 500.0), (0.0, 0.0), (1590.0, 3.0), (1600.0, 1000.0)] {
            for zoom in [1.25, 2.0, 8.0] {
                let b = place(at, 1600.0, 1000.0, 1.0);
                let a = area(b, at, zoom);
                assert_eq!((a.2 * zoom, a.3 * zoom), (b.2, b.3));
                let shown = ((at.0 - a.0) * zoom + b.0, (at.1 - a.1) * zoom + b.1);
                assert!((shown.0 - at.0).abs() < 1e-2 && (shown.1 - at.1).abs() < 1e-2, "{at:?} at {zoom}: {shown:?}");
            }
        }
        // So the page's very corner shows with the pointer on it.
        let a = area(place((0.0, 0.0), 1600.0, 1000.0, 1.0), (0.0, 0.0), 2.0);
        assert!(a.0 > 0.0 && a.0 <= INSET);
    }

    #[test]
    fn a_picture_is_cut_where_the_box_covers_it() {
        let size = (100, 100);
        // The left half of the box is over the right end of the picture.
        let got = piece((0.0, 0.0, 200.0, 100.0), (150.0, 0.0, 100.0, 100.0), size);
        assert_eq!(got, Some(([0.75, 0.0, 1.0, 1.0], (0, 0, 50, 100))));
        assert_eq!(piece((0.0, 0.0, 200.0, 100.0), (200.0, 0.0, 100.0, 100.0), size), None);
        assert_eq!(piece((0.0, 0.0, 200.0, 100.0), (0.0, 100.0, 100.0, 100.0), size), None);
        // Two pages meeting between pixels leave none out and none twice.
        let area = (0.0, 0.0, 33.0, 10.0);
        let (_, a) = piece((0.0, 0.0, 10.1, 10.0), area, size).unwrap();
        let (_, b) = piece((10.1, 0.0, 30.0, 10.0), area, size).unwrap();
        assert_eq!((a.0, a.0 + a.2, b.0 + b.2), (0, b.0, 100));
    }

    #[test]
    fn pages_side_by_side_are_drawn_on_black() {
        let page = |v: u8| {
            let pixels = [v, v, v, 255].repeat(4);
            to_render_image(Bgra { width: 2, height: 2, pixels }).unwrap()
        };
        let pieces = [(page(10), (0.0, 0.0, 10.0, 10.0)), (page(200), (10.0, 0.0, 10.0, 10.0))];
        let b = draw(&pieces, (5.0, -5.0, 10.0, 10.0), (10, 10));
        let at = |x: usize, y: usize| b.pixels[(y * 10 + x) * 4..(y * 10 + x) * 4 + 4].to_vec();
        assert_eq!(at(2, 2), [0, 0, 0, 255], "above the pages");
        assert_eq!(at(2, 7), [10, 10, 10, 255]);
        assert_eq!(at(7, 7), [200, 200, 200, 255]);
    }

    #[test]
    fn a_spread_is_read_whole_and_a_half_page_at_its_own_size() {
        let dir = rosier_media::test_dir::TempDir::new("loupe-read");
        let pdf = dir.join("wide.pdf");
        rosier_media::book::tests::pdf_sized(&pdf, 2, (1000, 500));
        let page = |name: &str| rosier_media::media::Entry {
            id: 1,
            path: pdf.join(name),
            kind: rosier_media::media::Kind::Image,
            size: 1,
            mtime: 1,
            mtime_ns: 0,
        };
        let size = |i: Drawable| (i32::from(i.size(0).width), i32::from(i.size(0).height));
        let half = From::File(Box::new(page(&format!("{}/0001.bmp", rosier_media::book::HALVES[0]))));
        assert_eq!(size(half.read(3000).unwrap()), (3000, 3000), "half of a page drawn 6000 long");
        let view = |second: &str| {
            From::View { pages: vec![page("0001.bmp"), page(second)], rtl: false, crop: false }.read(1000)
        };
        assert!(view("0002.bmp").is_ok());
        assert!(view("0009.bmp").is_err(), "not one page over the place of two");
    }

    /// Prints how long the reading and one cut take, on the file in
    /// LOUPE_BENCH.
    #[test]
    #[ignore = "a measurement"]
    fn bench_reading_and_cutting() {
        let path = std::path::PathBuf::from(std::env::var_os("LOUPE_BENCH").unwrap());
        let e = rosier_media::media::entry(path.clone(), || path.metadata().ok()).unwrap();
        for long in [2700, 5400] {
            let from = From::File(Box::new(e.clone()));
            let t = std::time::Instant::now();
            let image = from.read(long).unwrap();
            let read = t.elapsed();
            let size = image.size(0);
            let rect = (0.0, 0.0, 1000.0, 1000.0 * i32::from(size.height) as f32 / i32::from(size.width) as f32);
            let t = std::time::Instant::now();
            for k in 0..20 {
                draw(&[(image.clone(), rect)], (100.0 + k as f32, 100.0, 307.0, 205.0), (614, 410));
            }
            println!("{long}: {size:?} read {read:?}, one cut {:?}", t.elapsed() / 20);
        }
    }
}

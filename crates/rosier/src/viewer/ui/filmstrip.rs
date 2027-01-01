//! The filmstrip over a picture: geometry, rendering and pointer-driven scrolling.

use super::menus::page_menu_el;
use crate::library::Library;
use crate::viewer::Viewer;
use crate::viewer::jobs_on_a_pane::Stepper;
use rosier_media::book::Together;
use std::sync::Arc;
use std::time::Instant;

use gpui::{AnyElement, Context, HoverListenerMode, MouseMoveEvent, div, img, prelude::*, px};

use crate::app::{PaneMenu, Rosier};
use crate::assets::Icon;
use crate::entries::EntryIx;
use crate::theme;
use crate::ui::{DrawnAs as _, icon};
use crate::viewer::ui::menus::PAGE_MENU_W;

const STRIP_GAP: f32 = 6.0;
/// Sizes by distance from the pointer. The first is of the one under it, the
/// next of its neighbours, and so on, and the last is the size at rest.
const STRIP_STEPS: [f32; 6] = [140.0, 118.0, 98.0, 80.0, 66.0, 56.0];
/// The side of the one under the pointer.
pub(crate) const LARGEST: f32 = STRIP_STEPS[0];
/// Gaps by distance from the pointer. The pictures overlap next to it and draw
/// apart farther away. The last is the gap at rest.
const STRIP_GAPS: [f32; 6] = [-24.0, -16.0, -8.0, -2.0, 3.0, 6.0];
/// Pictures each side of the centre, at most (fewer in a narrow window).
pub(crate) const STRIP_EACH_SIDE: usize = 7;
/// How far in from either end of the strip resting the pointer slides it.
const STRIP_EDGE: f32 = 24.0;
/// The narrowest pane that gets a filmstrip.
const STRIP_MIN_W: f32 = 560.0;
const STRIP_MIN_H: f32 = 360.0;

/// Slots in a filmstrip `w` wide over `n` pictures. That is as many as fit,
/// odd, at most 2 x `STRIP_EACH_SIDE` + 1.
pub(crate) fn strip_slots(w: f32, n: usize) -> usize {
    let fit = (((w - 80.0) / (theme::STRIP_SIDE + STRIP_GAP)) as usize).max(3) | 1;
    fit.min(2 * STRIP_EACH_SIDE + 1).min(n)
}

/// The filmstrip's centre (in pictures) and the first and last picture to draw
/// (one more each side, for those sliding in).
///
/// The strip is for picture `pos` of `n`, `slots` wide, slid `shift` pictures.
/// The centre keeps off the ends, so every slot has a picture.
pub(crate) fn strip_window(pos: usize, n: usize, slots: usize, shift: f32) -> (f32, usize, usize) {
    let half = (slots / 2) as f32;
    let centre =
        if n <= slots { (n as f32 - 1.0) / 2.0 } else { (pos as f32 + shift).clamp(half, n as f32 - 1.0 - half) };
    let first = ((centre - half).floor() as isize - 1).max(0) as usize;
    let last = (((centre + half).ceil() as usize) + 1).min(n.saturating_sub(1));
    (centre, first, last)
}

/// The magnification of a filmstrip under the pointer, in the strip's own x
/// (its glass starts at 0).
///
/// Sizes and gaps follow the distance from the pointer continuously (in
/// pictures, at rest), so a picture sliding past it grows and shrinks smoothly
/// instead of jumping a step. The picture under the pointer is the biggest, the
/// first and last ones included.
#[derive(Clone, Copy, Debug)]
struct Lens {
    /// What the sizes are measured from. It is the pointer, kept off an end of
    /// the list no farther than the middle of its picture there.
    pointer: f32,
    /// Where the biggest picture is drawn.
    ///
    /// It is the pointer, except where the list ends (its first or last picture
    /// is in the strip). There it is kept far enough in that the biggest
    /// thumbnail stays inside the glass.
    anchor: f32,
    /// The ends of the glass the pictures stay within.
    a: f32,
    b: f32,
    /// How much each end of the list is in the strip, 0 to 1 (more so over
    /// the last picture of the way there, so it all moves smoothly).
    lo_end: f32,
    hi_end: f32,
}

/// The lens for a pointer at `x` over a glass `glass_w` wide, or None with
/// no pointer over it.
fn strip_lens(x: Option<f32>, glass_w: f32, (lo_end, hi_end): (f32, f32)) -> Option<Lens> {
    let (a, b) = (10.0, glass_w - 10.0);
    // Kept `margin` in from a glass end the list ends at.
    let keep = |x: f32, margin: f32| x + lo_end * (a + margin - x).max(0.0) - hi_end * (x - (b - margin)).max(0.0);
    x.map(|x| Lens {
        pointer: keep(x, theme::STRIP_SIDE / 2.0),
        anchor: keep(x, STRIP_STEPS[0] / 2.0),
        a,
        b,
        lo_end,
        hi_end,
    })
}

impl Lens {
    /// Distance in pictures from the pointer to a picture resting at `x`.
    fn dist(&self, x: f32) -> f32 {
        (x - self.pointer).abs() / (theme::STRIP_SIDE + STRIP_GAP)
    }

    /// The side of a picture resting at `x`.
    fn size(&self, x: f32) -> f32 {
        step_at(&STRIP_STEPS, self.dist(x))
    }

    /// Where the middle of a picture resting at `x` is drawn, spread out from
    /// the anchor.
    ///
    /// Where the list goes on past the glass, the outer ones slide out of it.
    /// Where it ends, that side is drawn in so the end stays inside.
    fn centre(&self, x: f32) -> f32 {
        let pitch = theme::STRIP_SIDE + STRIP_GAP;
        let spread = |x: f32| (x - self.pointer).signum() * strip_reach((x - self.pointer).abs() / pitch);
        let (side, room, end) = if x >= self.pointer {
            (spread(self.b), self.b - self.anchor, self.hi_end)
        } else {
            (-spread(self.a), self.anchor - self.a, self.lo_end)
        };
        let fit = (room / side.max(1.0)).min(1.0);
        self.anchor + spread(x) * (1.0 - end * (1.0 - fit))
    }
}

/// `table` read at distance `d` from the pointer (in pictures). It goes in a
/// straight line between its steps, and keeps its last value beyond them.
fn step_at(table: &[f32; 6], d: f32) -> f32 {
    let last = (table.len() - 1) as f32;
    let d = d.clamp(0.0, last);
    let i = d.floor() as usize;
    let f = d - i as f32;
    let next = table[(i + 1).min(table.len() - 1)];
    table[i] + (next - table[i]) * f
}

/// How far from the pointer a thumbnail `d` pictures away at rest sits. Each
/// bit of the way is as wide as the size plus gap there.
fn strip_reach(d: f32) -> f32 {
    let density = |t: f32| step_at(&STRIP_STEPS, t) + step_at(&STRIP_GAPS, t);
    let last = (STRIP_STEPS.len() - 1) as f32;
    let whole = d.min(last);
    let mut x = 0.0;
    let mut t = 0.0;
    while t < whole {
        let dt = (whole - t).min(0.25);
        x += f32::midpoint(density(t), density(t + dt)) * dt;
        t += dt;
    }
    x + (d - whole).max(0.0) * (theme::STRIP_SIDE + STRIP_GAP)
}

/// What a pane's filmstrip shows, the pictures of its folder or the pages of
/// its book. Places in it are counted from its left end, where a book read
/// right to left has its last page.
pub(crate) struct Reel {
    /// How many there are.
    pub(crate) n: usize,
    /// Where the picture on screen is, the first read of two.
    pub(crate) at: usize,
    /// The places on screen, one, or the two of a spread.
    on_screen: Vec<usize>,
    rtl: bool,
    /// The book and its pages, for a book.
    book: Option<(EntryIx, Arc<Vec<String>>)>,
}

impl Reel {
    /// The picture or page at place `k`, and also the place of picture or page
    /// `k`.
    fn flip(&self, k: usize) -> usize {
        if self.rtl { self.n - 1 - k } else { k }
    }
}

/// How large a page `iw` x `ih` is in a place `side` wide. It is shown whole,
/// as pages of a book are told apart by their panels.
fn whole_in(side: f32, (iw, ih): (f32, f32)) -> (f32, f32) {
    let scale = side / iw.max(ih).max(1.0);
    (iw * scale, ih * scale)
}

/// The shape of a page whose picture is not there yet.
const PAGE_GUESS: (f32, f32) = (1.0, crate::strip::GUESS);

/// One place of the strip.
struct Slot {
    /// Which of the pane's files or pages it shows.
    k: usize,
    side: f32,
    zoom: f32,
    /// Whether the pane shows it now.
    on_screen: bool,
    /// Whether the pointer is over it.
    pointed: bool,
}

/// `strip`, pane `ix`'s filmstrip, with the pointer's moves, wheel and clicks its own,
/// not those of the pane under it (in a split view that pane would become the chosen
/// one). The strip is `w` wide at `left` in an area that starts at window x `origin_x`,
/// and drawn `zoom` times as large.
fn hears_pointer(
    strip: gpui::Stateful<gpui::Div>,
    ix: usize,
    origin_x: f32,
    (left, w): (f32, f32),
    zoom: f32,
    cx: &mut Context<Rosier>,
) -> gpui::Stateful<gpui::Div> {
    strip
        .occlude()
        // The wheel steps here as on the picture.
        .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
            this.viewer
                .hand_of(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    &mut this.base.input,
                    ix,
                )
                .wheel(true, ev, cx);
        }))
        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
            // In the area's own x (it starts at origin_x).
            let x = f32::from(ev.position.x) - origin_x;
            this.viewer.strip.x = Some(x);
            this.viewer.pointer_moved(&this.base.tagging, Some(ix), cx);
            // At the very ends of the strip: slide that way.
            // Only the outer edge, so moving over the end
            // thumbnails to compare them does not slide.
            let at = x / zoom;
            let edge = if at < left + STRIP_EDGE {
                -1
            } else if at > left + w - STRIP_EDGE {
                1
            } else {
                0
            };
            this.viewer.strip.rest_on_edge(edge);
            cx.notify();
        }))
        .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
        .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
            // The strip can come up under a resting pointer,
            // which then leaves the pane with no move over the
            // strip to say where it is (gpui 0.3).
            if *hovered {
                this.viewer.strip.x = Some(f32::from(window.mouse_position().x) - origin_x);
                this.viewer.controls.pane = Some(ix);
                cx.notify();
            } else {
                this.viewer.strip.x = None;
                this.viewer.strip.rest_on_edge(0);
                // Left alone, the strip centres on the picture again.
                this.viewer.strip.shift = (0, 0, 0.0);
                cx.notify();
            }
        }))
}

/// Where the pointer is over the filmstrip, and how far the strip has scrolled.
pub(crate) struct Filmstrip {
    /// The pointer's window x while it is over the strip, for the magnification.
    pub(crate) x: Option<f32>,
    /// How far resting on an end has scrolled the strip past the current picture, as (pane,
    /// position, shift).
    pub(crate) shift: (usize, usize, f32),
    /// The end the pointer rests on (-1 left, 1 right, 0 none), since when, and the last frame that
    /// moved the strip.
    pub(crate) edge: (i8, Instant, Instant),
    /// How many thumbnails the strip last had room for.
    pub(crate) slots: usize,
}

impl Filmstrip {
    /// Forgets the pointer over the filmstrip, for when the strip is no longer
    /// drawn, so it stops sliding and the controls can hide.
    pub(crate) fn let_go(&mut self) {
        self.x = None;
        self.edge.0 = 0;
    }

    /// Takes note that the pointer rests on an end of the filmstrip (`edge` -1
    /// or 1), or on neither (0).
    fn rest_on_edge(&mut self, edge: i8) {
        if self.edge.0 != edge {
            let now = Instant::now();
            self.edge = (edge, now, now);
        }
    }
}

impl Default for Filmstrip {
    fn default() -> Self {
        let now = Instant::now();
        Self { x: None, shift: (0, 0, 0.0), edge: (0, now, now), slots: 1 }
    }
}

impl Viewer {
    /// What pane `ix`'s filmstrip shows. None when it has none, as for a video,
    /// a book still opening or a single picture.
    pub(crate) fn reel(&self, lib: &Library, ix: usize) -> Option<Reel> {
        let p = self.panes.get(ix)?;
        if p.play.video.is_some() {
            return None;
        }
        let (at, shown) = p.place();
        // Skipped pages are in the strip, to have them back.
        let (n, place): (usize, &dyn Fn(usize) -> usize) = match &p.reading.book {
            Some(b) => (b.all_pages().len(), &|k| b.place_of(k)),
            None => (shown, &|k| k),
        };
        if n < 2 || at >= shown {
            return None;
        }
        let paired = p.reading.layout.filter(|_| p.reading.book.is_some() || !p.steps_at_random());
        let mut reel = Reel {
            n,
            at: place(at),
            on_screen: Vec::new(),
            rtl: self.panes.pages(lib, ix).is_some_and(|p| p.reads_rtl()),
            book: p.reading.book.as_ref().map(|b| (b.entry, b.all_pages().clone())),
        };
        let on_screen =
            paired.map_or_else(|| Together::one(at), |l| l.shown_pages(at, shown, &self.panes[ix].pages(lib).alone()));
        reel.on_screen = on_screen.into_iter().map(|k| reel.flip(place(k))).collect();
        reel.at = reel.flip(reel.at);
        Some(reel)
    }
}

impl Viewer {
    /// The filmstrip's scroll for pane `ix`, in pictures. It is kept while its
    /// picture stays, and 0 otherwise.
    fn strip_shift(&self, lib: &Library, ix: usize) -> f32 {
        let (pane, pos, shift) = self.strip.shift;
        if pane == ix && self.reel(lib, ix).is_some_and(|r| r.at == pos) { shift } else { 0.0 }
    }

    /// Moves pane `ix`'s filmstrip on while the pointer rests on one of its
    /// ends. True while it is moving.
    ///
    /// It goes smoothly, a frame at a time, slow at first and faster the longer
    /// it rests, up to the ends of the folder.
    pub(crate) fn tick_strip(&mut self, lib: &Library, ix: usize) -> bool {
        let (edge, since, last) = self.strip.edge;
        if edge == 0 || self.strip.x.is_none() {
            return false;
        }
        let Some(reel) = self.reel(lib, ix) else { return false };
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        let held = now.duration_since(since).as_secs_f32();
        let speed = crate::viewer::ui::recent::slide_speed(held);
        // Kept where the strip can show it, so going back moves at once.
        let shift = self.strip_shift(lib, ix) + f32::from(edge) * speed * dt;
        let (centre, _, _) = strip_window(reel.at, reel.n, self.strip.slots, shift);
        self.strip.shift = (ix, reel.at, centre - reel.at as f32);
        self.strip.edge.2 = now;
        true
    }
}

impl Viewer {
    /// `place` with a page of the book `book` in it, which goes there at a click.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    fn strip_page(
        &self,
        lib: &Library,
        pictures: &crate::pictures::Pictures,
        place: gpui::Stateful<gpui::Div>,
        ix: usize,
        (slot, origin_x): (&Slot, f32),
        (book, pages): (EntryIx, &Arc<Vec<String>>),
        cx: &mut Context<Rosier>,
    ) -> gpui::Stateful<gpui::Div> {
        let (k, zoom) = (slot.k, slot.zoom);
        let z = move |v: f32| px(v * zoom);
        let image = pictures.page_thumbs().get(&lib.entries()[book], &pages[k]);
        let shape = image.map_or(PAGE_GUESS, |image| crate::render_images::size_of(image));
        let (pw, ph) = whole_in(slot.side, shape);
        let own = self.panes[ix].reading.book.as_ref().map_or(k, |b| b.own_of_all(k));
        // As the counter says it, where the halves of a wide page are two.
        let number = k + 1;
        let skipped = self.panes[ix].pages(lib).skips(own);
        let pages = pages.clone();
        place
            .items_end()
            .child(
                div()
                    .drawn_as(|| format!("strip-page-{k}"))
                    .relative()
                    .w(z(pw))
                    .h(z(ph))
                    .overflow_hidden()
                    .rounded(px(theme::RADIUS / 2.0))
                    .bg(gpui::rgb(0x3a3a40))
                    .children(image.map(|image| img(image.clone()).size_full().rounded(px(theme::RADIUS / 2.0))))
                    .when(skipped, |d| {
                        d.child(
                            div()
                                .drawn_as(|| format!("strip-skipped-{k}"))
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(theme::RADIUS / 2.0))
                                .bg(gpui::rgba(0x17171bcc))
                                .child(icon(Icon::EyeOff, 18.0, gpui::rgba(0xffffffe0))),
                        )
                    })
                    // An edge, as pages are mostly white and overlap.
                    .child({
                        let over = div().absolute().inset_0().rounded(px(theme::RADIUS / 2.0));
                        if slot.on_screen {
                            over.border_2().border_color(theme::accent())
                        } else {
                            over.border_1().border_color(gpui::rgba(0x00000060))
                        }
                    }),
            )
            .when(slot.pointed, |d| {
                d.child(
                    div()
                        .drawn_as(|| "strip-number".into())
                        .absolute()
                        .bottom(px(6.0))
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(theme::RADIUS / 2.0))
                        .bg(gpui::rgba(0x000000b8))
                        .text_size(px(12.0))
                        .text_color(gpui::white())
                        .child(number.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                // Another book may have opened between the drawing
                // and the click.
                let Some(reel) = this.viewer.reel(&this.base.lib, ix) else { return };
                let same = reel.book.as_ref().is_some_and(|(_, now)| Arc::ptr_eq(now, &pages));
                if same && !reel.on_screen.contains(&reel.flip(k)) {
                    this.viewer
                        .reader_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .go_to_place(k, cx);
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.viewer.controls.open_menu(ix, PaneMenu::Page);
                    this.viewer.books.menu_page = (own, f32::from(ev.position.x) - origin_x);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    /// `place` with a file of the pane's list in it, which opens at a click.
    fn strip_picture(
        &self,
        lib: &Library,
        pictures: &crate::pictures::Pictures,
        place: gpui::Stateful<gpui::Div>,
        ix: usize,
        slot: &Slot,
        cx: &mut Context<Rosier>,
    ) -> gpui::Stateful<gpui::Div> {
        let (k, zoom) = (slot.k, slot.zoom);
        let z = move |v: f32| px(v * zoom);
        let i = self.panes[ix].items[k];
        // By file, as on the grid's tiles: a rescan can land between
        // the drawing and the click.
        let file: std::rc::Rc<std::path::Path> = lib.entries()[i].path.as_path().into();
        let thumb = pictures.viewer_thumbs().get(i).map(|image| {
            let (iw, ih) = crate::render_images::size_of(image);
            let fill = slot.side + 4.0 / slot.zoom;
            let scale = (fill / iw).max(fill / ih);
            img(image.clone()).w(z(iw * scale)).h(z(ih * scale)).flex_none()
        });
        place
            .overflow_hidden()
            .rounded(px(theme::RADIUS))
            .bg(gpui::rgba(0xffffff18))
            .when(slot.on_screen, |d| d.border_2().border_color(theme::accent()))
            .children(thumb)
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                let Some(i) = this.base.lib.find(&file) else { return };
                // `k` first: a list may hold a file twice.
                let Some(items) = this.viewer.panes.get(ix).map(|p| &p.items) else { return };
                let at = if items.get(k) == Some(&i) { Some(k) } else { items.iter().position(|&n| n == i) };
                let Some(k) = at else { return };
                this.viewer
                    .stepper_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        ix,
                    )
                    .pick_in_filmstrip(k, cx);
            }))
    }
}

impl Viewer {}

impl Stepper<'_> {
    /// Shows the `k`th file of the pane's list, which was clicked in its filmstrip.
    pub(crate) fn pick_in_filmstrip(&mut self, k: usize, cx: &mut Context<Rosier>) {
        if self.viewer.panes[self.ix].pos != k {
            // A jump by the user, like a key: shown at once, no fade.
            self.pane().jump_by_hand(k);
            self.viewer
                .opener_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .load(cx);
            self.viewer.note_opened(self.lib, self.record, self.ingest, self.ix);
        }
    }
}

impl Viewer {
    /// The filmstrip of pane `ix`, just above the player bar in an area `w`
    /// wide starting at window x `origin_x`.
    ///
    /// It shows the pictures around the current one, or the pages of a book,
    /// the largest under the pointer (see `STRIP_STEPS`). Resting on either end
    /// slides it that way (see `tick_strip`).
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn filmstrip(
        &mut self,
        lib: &Library,
        settings: &crate::prefs::Settings,
        record: &crate::record::Record,
        tagging: &crate::tagging::Tagging,
        undo: &crate::undo::Undo,
        pictures: &mut crate::pictures::Pictures,
        ix: usize,
        w: f32,
        origin_x: f32,
        cx: &mut Context<Rosier>,
    ) -> Option<AnyElement> {
        if !settings.filmstrip {
            return None;
        }
        let pane = self.panes.get(ix)?;
        let reel = self.reel(lib, ix)?;
        // Not in a small pane: it would cover most of the picture.
        let zoom = settings.filmstrip_scale();
        if pane.view.rect.2 < STRIP_MIN_W * zoom.max(1.0) || pane.view.rect.3 < STRIP_MIN_H * zoom.max(1.0) {
            return None;
        }
        // It is laid out at its usual size, and drawn `zoom` times as large.
        let w = w / zoom;
        let z = move |v: f32| px(v * zoom);
        let pitch = theme::STRIP_SIDE + STRIP_GAP;
        let n = reel.n;
        let slots = strip_slots(w, n);
        let (centre, first, last) = strip_window(reel.at, n, slots, self.strip_shift(lib, ix));
        let density = pane.view.px_size.0 as f32 / pane.view.rect.2.max(1.0);
        let blur = pane.blur_under_bars();
        self.strip.slots = slots;
        // The note about a hidden file has its place meanwhile.
        let visible = self.bar_visible(tagging, ix) && undo.hidden().is_none();

        let glass_w = slots as f32 * pitch - STRIP_GAP + 20.0;
        let glass_left = (w - glass_w) / 2.0;
        let mid = w / 2.0;
        let top_room = STRIP_STEPS[0] - theme::STRIP_SIDE;
        let height = STRIP_STEPS[0] + 12.0;
        let bottom = px(16.0 + theme::PILL_H + 10.0);
        // Where each shown picture would sit at rest, in the strip's own x.
        let rest = |k: usize| mid - glass_left + (k as f32 - centre) * pitch;
        let half = (slots / 2) as f32;
        let lens = strip_lens(self.strip.x.map(|x| x / zoom - glass_left), glass_w, {
            if n <= slots {
                (1.0, 1.0)
            } else {
                ((1.0 - (centre - half)).clamp(0.0, 1.0), (1.0 - (n as f32 - 1.0 - half - centre)).clamp(0.0, 1.0))
            }
        });
        let dist = |k: usize| lens.map_or(f32::MAX, |l| l.dist(rest(k)));
        let size = |k: usize| lens.map_or(theme::STRIP_SIDE, |l| l.size(rest(k)));
        let centre_x = |k: usize| lens.map_or(rest(k), |l| l.centre(rest(k)));
        // Farthest first, so the ones nearer the pointer overlap them.
        let mut order: Vec<usize> = (first..=last).collect();
        order.sort_by(|&a, &b| dist(b).total_cmp(&dist(a)));
        // The page under the pointer says its number.
        let pointed = lens.and(order.last().copied());
        if let Some((b, pages)) = &reel.book {
            // Only once the strip is seen: reading on needs none of them.
            if visible {
                let book = lib.entries()[*b].clone();
                let near = |k: usize| if lens.is_some() { dist(k) } else { reel.at.abs_diff(k) as f32 };
                let mut nearest = order.clone();
                nearest.sort_by(|&a, &b| near(a).total_cmp(&near(b)));
                let names: Vec<&str> = nearest.iter().map(|&k| pages[reel.flip(k)].as_str()).collect();
                pictures.want_page_thumbs(&book, &names, (STRIP_STEPS[0] * zoom * density).ceil() as u32, cx);
            }
        } else {
            // The strip is what shows thumbnails now: only its own are kept
            // from eviction and asked for (the grid starts its frames the same
            // way). Without it, every thumbnail slid past stayed "on screen"
            // for good.
            pictures.begin_viewer_frame();
            for k in first..=last {
                let i = self.panes[ix].items[reel.flip(k)];
                pictures.viewer_saw(i);
            }
            pictures.flush_wanted(lib, record.private());
        }
        // Faded out it is not there at all: the thumbnails took clicks meant
        // for the pane, the second one of a double click on a tile too.
        if !visible {
            return None;
        }
        let items: Vec<_> = order
            .iter()
            .map(|&k| {
                let side = size(k);
                let slot = Slot {
                    k: reel.flip(k),
                    side,
                    zoom,
                    on_screen: reel.on_screen.contains(&k),
                    pointed: pointed == Some(k),
                };
                let place = div()
                    .id(("strip", k))
                    .absolute()
                    .left(z(centre_x(k) - side / 2.0))
                    .bottom(z(6.0))
                    .size(z(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer();
                match &reel.book {
                    Some((b, pages)) => self.strip_page(lib, pictures, place, ix, (&slot, origin_x), (*b, pages), cx),
                    None => self.strip_picture(lib, pictures, place, ix, &slot, cx),
                }
            })
            .collect();
        let strip = div()
            .id(("filmstrip", ix))
            .floats_as(|| "filmstrip".into())
            .absolute()
            .left(z(glass_left))
            .bottom(bottom)
            .w(z(glass_w))
            .h(z(height))
            // A file dropped on it is for the pane, which does not hear
            // of it under the strip.
            .on_drop(cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                this.viewer.dropped(
                    this.base.record.private(),
                    &mut this.base.input,
                    &mut this.base.ingest,
                    paths.paths(),
                    Some(ix),
                    cx,
                );
            }))
            .map(|d| hears_pointer(d, ix, origin_x, (glass_left, glass_w), zoom, cx))
            // Glass at the resting height, made like the player bar's.
            .child(
                crate::ui::media_glass(blur, crate::ui::GlassShape::Panel)
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .w_full()
                    .h(z(theme::STRIP_GLASS_H)),
            )
            // The pictures, cut off at the glass's ends as they slide.
            .child(
                div()
                    .absolute()
                    .left(z(4.0))
                    .top(z(-top_room))
                    .w(z(glass_w - 8.0))
                    .h(z(height + top_room))
                    .overflow_hidden()
                    .child(div().relative().left(z(-4.0)).size_full().children(items)),
            )
            .children(self.controls.menu_of(ix, PaneMenu::Page).then(|| {
                // Above the page as large as it gets.
                let left = self.books.menu_page.1 - glass_left * zoom - PAGE_MENU_W / 2.0;
                let left = left.clamp(0.0, (glass_w * zoom - PAGE_MENU_W).max(0.0));
                let menu = page_menu_el(self, lib, ix, cx).left(px(left)).bottom(z(height) + px(6.0));
                gpui::deferred(menu)
            }));
        Some(strip.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strip shows as many as fit, odd, at most fifteen, never more
    /// than there are pictures.
    #[test]
    fn the_strip_has_as_many_slots_as_fit() {
        assert_eq!(strip_slots(1280.0, 100), 15);
        assert_eq!(strip_slots(640.0, 100), 9);
        assert_eq!(strip_slots(1280.0, 6), 6);
        assert_eq!(strip_slots(100.0, 100), 3);
        assert!((3..=15).all(|n| strip_slots(4000.0, 100) == 15 && strip_slots(n as f32 * 62.0 + 80.0, 100) % 2 == 1));
    }

    /// The window is centred on the current picture, but never past either end.
    /// Every slot has a picture, and sliding stops at the folder's ends.
    #[test]
    fn the_strip_window_keeps_every_slot_filled() {
        assert_eq!(strip_window(20, 96, 15, 0.0), (20.0, 12, 28));
        assert_eq!(strip_window(3, 96, 15, 0.0).0, 7.0);
        assert_eq!(strip_window(95, 96, 15, 0.0).0, 88.0);
        assert_eq!(strip_window(20, 96, 15, 100.0).0, 88.0, "slid as far as it goes");
        assert_eq!(strip_window(20, 96, 15, -100.0).0, 7.0);
        assert_eq!(strip_window(20, 96, 15, 2.5).0, 22.5, "between pictures while sliding");
        // Fewer pictures than slots: all of them, centred.
        assert_eq!(strip_window(1, 6, 6, 0.0), (2.5, 0, 5));
        for pos in 0..96 {
            let (centre, first, last) = strip_window(pos, 96, 15, 0.0);
            assert!(centre - 7.0 >= first as f32 && centre + 7.0 <= last as f32, "pos {pos}");
        }
    }

    /// The picture under the pointer is the biggest, the first and last ones
    /// too, and it stays inside the glass. The one next to them was the biggest
    /// when the middle of the magnification was kept off the ends.
    #[test]
    fn the_picture_under_the_pointer_is_the_biggest() {
        let pitch = theme::STRIP_SIDE + STRIP_GAP;
        let n = 7;
        let glass_w = n as f32 * pitch - STRIP_GAP + 20.0;
        let rest = |k: usize| 10.0 + theme::STRIP_SIDE / 2.0 + k as f32 * pitch;
        // Over each picture, and past either end of the list.
        let mut points: Vec<(f32, usize)> = (0..n).map(|k| (rest(k), k)).collect();
        points.push((12.0, 0));
        points.push((glass_w - 12.0, n - 1));
        for (x, want) in points {
            let lens = strip_lens(Some(x), glass_w, (1.0, 1.0)).unwrap();
            let biggest = (0..n).max_by(|&i, &j| lens.size(rest(i)).total_cmp(&lens.size(rest(j)))).unwrap();
            assert_eq!(biggest, want, "pointer at {x}");
            assert_eq!(lens.size(rest(want)), STRIP_STEPS[0], "pointer at {x}");
            let (c, half) = (lens.centre(rest(want)), STRIP_STEPS[0] / 2.0);
            assert!(c - half >= 10.0 - 0.01 && c + half <= glass_w - 10.0 + 0.01, "out of the glass, pointer at {x}");
        }
    }

    /// Sizes step down smoothly with the distance from the pointer, and the
    /// layout spreads out evenly, without jumps as a thumbnail slides past.
    #[test]
    fn the_strip_magnifies_smoothly() {
        assert_eq!(step_at(&STRIP_STEPS, 0.0), STRIP_STEPS[0]);
        assert_eq!(step_at(&STRIP_STEPS, 1.0), STRIP_STEPS[1]);
        assert_eq!(step_at(&STRIP_STEPS, 0.5), f32::midpoint(STRIP_STEPS[0], STRIP_STEPS[1]));
        assert_eq!(step_at(&STRIP_STEPS, 9.0), theme::STRIP_SIDE, "far away: the size at rest");
        let mut last = 0.0;
        for i in 1..=400 {
            let d = i as f32 * 0.02;
            let (size, x) = (step_at(&STRIP_STEPS, d), strip_reach(d));
            assert!(x > last, "farther out at {d}");
            assert!((x - last) < 4.0, "no jump at {d}");
            assert!(size <= step_at(&STRIP_STEPS, d - 0.02), "smaller farther away at {d}");
            last = x;
        }
        // Beyond the steps, one slot per picture.
        assert!((strip_reach(9.0) - strip_reach(8.0) - (theme::STRIP_SIDE + STRIP_GAP)).abs() < 0.01);
    }
}

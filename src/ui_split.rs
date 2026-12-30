//! The split view of 1, 2 or 4 panes.
//!
//! The chosen pane, when it shows something, has the player bar and the
//! filmstrip along its bottom. The top bar holds the layout and how the chosen
//! pane shows pictures.

use crate::app::WheelOver;
use gpui::{
    AnyElement, Context, HoverListenerMode, MouseButton, MouseDownEvent, MouseMoveEvent, SharedString, Window, div,
    img, prelude::*, px,
};

use crate::app::{PaneMenu, Rosier};
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::pane;
use crate::ui::{DrawnAs as _, FloatsOver as _, button, icon, primary_button};
use crate::{grid, theme};

/// How many times larger one step of a pinch makes things.
pub(crate) fn pinch_factor(delta: f32) -> f32 {
    (1.0 + delta).clamp(0.5, 2.0)
}

/// A line of the info panel, `value` under its `label`.
fn info_line(label: SharedString, value: String) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(div().text_xs().text_color(gpui::rgba(0xffffff90)).child(label))
        .child(div().text_sm().text_color(gpui::white()).child(value))
}

/// A line of the info panel with a short `value` beside its label.
fn info_row(label: &'static str, value: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .gap_2()
        .text_xs()
        .child(div().w(px(INFO_LABEL_W)).flex_none().text_color(gpui::rgba(0xffffff90)).child(label))
        .child(div().flex_1().min_w_0().text_color(gpui::white()).child(value))
}

/// How wide the labels of the info panel are where the values are beside them.
const INFO_LABEL_W: f32 = 76.0;

/// The most lines of a comic's summary the info panel shows.
const SUMMARY_LINES: usize = 3;

/// What a comic says about itself, as the lines of the info panel it has.
fn comic_rows(comic: crate::comic_info::ComicInfo) -> Vec<gpui::Div> {
    let series = comic.series.map(|series| match (comic.number, comic.volume) {
        (Some(number), _) => tf("info.series.number", &[("series", series), ("number", number)]),
        (None, Some(volume)) => tf("info.series.volume", &[("series", series), ("volume", volume)]),
        (None, None) => series,
    });
    [
        ("info.series", series, None),
        ("info.title", comic.title, None),
        ("info.by", comic.by, None),
        ("info.summary", comic.summary, Some(SUMMARY_LINES)),
    ]
    .into_iter()
    .filter_map(|(label, value, lines)| {
        let line = info_line(t(label).into(), value?);
        Some(line.when_some(lines, |d, lines| d.line_clamp(lines).text_ellipsis()))
    })
    .collect()
}

/// "3 from the board".
fn i18n_count(n: usize) -> String {
    tf("board.shown", &[("n", n.to_string())])
}

/// Lines of the info panel under a rule, if there are any.
fn own_rows(rows: Vec<gpui::Div>) -> Option<gpui::Div> {
    let rule = div().flex().flex_col().gap_1().pt_2().border_t_1().border_color(gpui::rgba(0xffffff1f));
    (!rows.is_empty()).then(|| rule.children(rows))
}

/// A note over a pane `w` wide, below the top bar.
fn note_label(note: impl IntoElement, w: f32) -> gpui::Div {
    div().absolute().left_0().top(px(72.0)).w(px(w)).flex().justify_center().child(
        div()
            .max_w(px((w - 32.0).max(80.0)))
            .px_3()
            .py_1()
            .rounded(px(theme::RADIUS))
            .bg(gpui::rgba(0x000000b0))
            .text_sm()
            .text_color(gpui::white())
            .truncate()
            .child(note),
    )
}

impl Rosier {
    /// Makes pane `ix`'s picture `factor` times as large around `at` in the
    /// window, for Ctrl + wheel or a pinch. A video stays as it is.
    fn zoom_under(&mut self, ix: usize, factor: f32, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if self.panes[ix].around.mode.is_some() {
            // A sphere's camera sees narrower (closer) or wider.
            self.zoom_sphere(ix, Some(1.0 / factor), cx);
        } else if self.panes[ix].video.is_some() {
        } else if self.strip_at(ix).is_some() {
            // A column of pages grows or shrinks instead.
            self.zoom_strip(ix, factor, cx);
        } else {
            let at = from_pane_center(at, self.panes[ix].rect, self.titlebar_h);
            self.zoom_pane(ix, factor, at, cx);
        }
    }

    /// Listens to the whole window for a pan drag in pane `ix`. Element
    /// listeners hear the pointer only while it is over the element, not over
    /// the filmstrip or the controls on top of it.
    fn pan_drag_follower(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        crate::ui::on_window(move |window| {
            let moved = view.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, app| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                let size = window.viewport_size();
                let size = (f32::from(size.width), f32::from(size.height));
                let _ = moved.update(app, |this, cx| this.pan_drag_moved(ix, ev, size, cx));
            });
            let released = view.clone();
            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, window, app| {
                if phase != gpui::DispatchPhase::Bubble || ev.button != MouseButton::Left {
                    return;
                }
                let size = window.viewport_size();
                let size = (f32::from(size.width), f32::from(size.height));
                let at = (f32::from(ev.position.x), f32::from(ev.position.y));
                let _ = released.update(app, |this, cx| {
                    // The last moves may not have come before the
                    // release (two of five on the Windows runner): the
                    // drag goes on to where the button was let go.
                    this.drag_to(ix, at, size, cx);
                    if let Some(p) = this.panes.get_mut(ix) {
                        p.drag = None;
                    }
                });
            });
        })
    }

    /// Takes pane `ix`'s drag on to `(x, y)` in a window `window` in size. The
    /// picture, or a 360° or 180° view, follows the pointer from where the drag
    /// last was. Nothing without a drag.
    fn drag_to(&mut self, ix: usize, (x, y): (f32, f32), window: (f32, f32), cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let Some((lx, ly)) = p.drag else { return };
        if (x, y) == (lx, ly) {
            return;
        }
        // Outside the window: left out, and the drag goes on from the last
        // point inside, so nothing of a real drag out and back is lost. On
        // the Windows runner one move of a drag came at the screen's (0, 0)
        // while the pointer stayed on its path; a turn stopped at its limit
        // on the way there did not come back, and the view ended turned
        // sideways.
        if x < 0.0 || y < 0.0 || x > window.0 || y > window.1 {
            log::info!("pane {ix}: drag move at ({x:.0}, {y:.0}) outside the window left out");
            return;
        }
        p.drag = Some((x, y));
        if p.around.mode.is_some() {
            self.turn_sphere(ix, x - lx, y - ly, cx);
            cx.notify();
            return;
        }
        p.pan.0 += x - lx;
        p.pan.1 += y - ly;
        p.keep_in_view();
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// Makes the picture follow the pointer that moved during a pan drag in
    /// pane `ix`. A move with the button up (let go outside the window) ends
    /// the drag.
    fn pan_drag_moved(&mut self, ix: usize, ev: &MouseMoveEvent, window: (f32, f32), cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        match (p.drag, ev.pressed_button) {
            (Some(_), Some(MouseButton::Left)) => {
                self.drag_to(ix, (f32::from(ev.position.x), f32::from(ev.position.y)), window, cx);
            }
            (Some((lx, ly)), button) => {
                // A move without the button ends the drag. Logged so a drag
                // that turned or panned less than it should shows whether a
                // move came before the press was seen (Windows CI, sphere).
                log::warn!(
                    "pane {ix}: drag ended by a move at ({:.0}, {:.0}) with {button:?}, last at ({lx:.0}, {ly:.0})",
                    f32::from(ev.position.x),
                    f32::from(ev.position.y)
                );
                p.drag = None;
            }
            (None, Some(MouseButton::Left)) => {
                log::info!(
                    "pane {ix}: move at ({:.0}, {:.0}) with the button down and no drag",
                    f32::from(ev.position.x),
                    f32::from(ev.position.y)
                );
            }
            _ => {}
        }
    }

    /// The info panel (I), on glass at the top right of a pane, with the file,
    /// its size and, of a picture, what the camera recorded. In full screen it
    /// is where the name is.
    fn info_panel(&self, ix: usize, w: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = &self.panes[ix];
        let i = pane.current().filter(|_| self.show_info)?;
        let e = self.lib.entries.get(i)?;
        let exif = pane.info.as_ref().filter(|(at, _)| *at == i).map_or_default(|(_, info)| info.clone());
        let name = e.path.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
        let folder = e.path.parent().map(crate::media::shown);
        let (fw, fh) = pane.full;
        let size = if fw > 0 {
            format!("{fw} × {fh}  ·  {}", crate::i18n::human_size(e.size))
        } else {
            crate::i18n::human_size(e.size)
        };
        // Where the pane plays from and how far along (shown only here, so
        // nothing sits over the picture unasked).
        let source = match &pane.source {
            Some(crate::pane::PaneSource::Favorites) => t("side.favorites").to_string(),
            Some(crate::pane::PaneSource::Folder(p)) => grid::folder_title(p, &self.lib.sources),
            None => String::new(),
        };
        let place = if source.is_empty() { self.counter(ix) } else { format!("{source}  ·  {}", self.counter(ix)) };
        let rows = [
            (t("info.camera"), exif.camera),
            (t("info.lens"), exif.lens),
            (t("info.exposure"), exif.exposure),
            (t("info.taken"), exif.taken),
            (t("info.canvas"), exif.canvas.map(|(w, h)| tf("info.reduced", &[("size", format!("{w} × {h}"))]))),
        ];
        // Panes along the top keep clear of the top bar.
        let top = if pane.rect.1 == 0.0 { 52.0 + theme::GUTTER } else { theme::GUTTER };
        Some(
            crate::ui::glass(theme::R_PANEL)
                .id(("info-panel", ix))
                .floats_as(|| "info-panel".into())
                .absolute()
                .top(px(top))
                .right(px(theme::GUTTER))
                .w(px(theme::INFO_W.min(w - 2.0 * theme::GUTTER).max(120.0)))
                // In a short pane (four on a laptop) the prompts and the
                // histogram run past the bottom: the panel scrolls, and the
                // wheel over it scrolls the panel, not to the next picture.
                .max_h(px((pane.rect.3 - top - theme::GUTTER).max(80.0)))
                .overflow_y_scroll()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_pinch(|_, _, cx| cx.stop_propagation())
                .keeps_presses()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(crate::ui::glass_sheen(theme::R_PANEL))
                // The whole name, wrapped, and the folder it is in; × closes
                // the panel (as I and the button at the top right do).
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_2()
                        .child(div().flex_grow_1().min_w_0().child(self.copied_by_click(
                            format!("info-name-{ix}"),
                            name.clone(),
                            div().text_sm().text_color(gpui::white()).child(name),
                            cx,
                        )))
                        .child(
                            crate::ui::round_button(("info-close", ix), 22.0)
                                .hover(|s| s.bg(gpui::rgba(0xffffff24)))
                                .child(icon(Icon::Close, 12.0, gpui::rgba(0xffffffc0)))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_info(cx))),
                        ),
                )
                .child(div().text_xs().text_color(gpui::rgba(0xffffffc0)).child(place))
                .children(folder.map(|f| {
                    let line = div().text_xs().text_color(gpui::rgba(0xffffff90)).child(f);
                    self.copied_by_click(format!("info-path-{ix}"), crate::media::shown(&e.path), line, cx)
                }))
                .child(div().text_xs().text_color(gpui::rgba(0xffffffc0)).child(size))
                // The same for every picture down to here, so that nothing moves
                // from one to the next. What only some have comes under it.
                .children(self.histogram_rows(ix, cx))
                .children(own_rows(rows.into_iter().filter_map(|(label, v)| Some(info_row(label, v?))).collect()))
                .children(own_rows(exif.comic.into_iter().flat_map(comic_rows).collect()))
                .children(exif.generation.map(|g| self.generation_rows(ix, g, cx)))
                .into_any_element(),
        )
    }

    /// `line` of the info panel, which a click copies as `text`. It lights up
    /// under the pointer, and says that it was copied for a moment. A prompt has
    /// the mark for it all the time, beside its heading.
    fn copied_by_click(&self, id: String, text: String, line: gpui::Div, cx: &Context<Self>) -> AnyElement {
        let marked = id.starts_with("info.");
        let copied = self.copied.as_ref().is_some_and(|(at, what, _)| *at == id && *what == text);
        let mark = |d: gpui::Div| d.absolute().top(px(2.0)).right(px(4.0)).rounded_full();
        let tag = copied.then(|| {
            let ink = gpui::rgba(0x1a1a1cff);
            mark(div())
                .drawn_as(|| "info-copied".into())
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .bg(gpui::rgba(0xececeeff))
                .text_xs()
                .text_color(ink)
                .child(icon(Icon::Check, 12.0, ink))
                .child(t("note.copied"))
        });
        let group = SharedString::from(id.clone());
        let hint = (!copied).then(|| {
            mark(div())
                .p(px(3.0))
                .when(!marked, |d| d.bg(gpui::rgba(0x3a3a3eff)))
                .when(!marked, |d| d.opacity(0.0).group_hover(group.clone(), |s| s.opacity(1.0)))
                .child(icon(Icon::Copy, 13.0, gpui::rgba(0xffffffe0)))
        });
        crate::ui::identified(group.clone())
            .group(group)
            .relative()
            .mx(px(-6.0))
            .px(px(6.0))
            .rounded(px(theme::R_BADGE))
            .cursor_pointer()
            .when(copied, |d| d.bg(gpui::rgba(0xffffff1c)))
            .hover(|s| s.bg(gpui::rgba(0xffffff1c)))
            .child(line)
            .children(hint)
            .children(tag)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                this.say_copied(id.clone(), text.clone(), cx);
            }))
            .into_any_element()
    }

    /// Has the line `id` of the info panel say that it was copied, for a moment
    /// and while it still reads `text`.
    fn say_copied(&mut self, id: String, text: String, cx: &mut Context<Self>) {
        let at = std::time::Instant::now();
        self.copied = Some((id, text, at));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::viewer::NOTE_TIME).await;
            let _ = this.update(cx, |this, cx| {
                if this.copied.take_if(|(_, _, last)| *last == at).is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The histogram of the picture on screen, red, green and blue over each
    /// other, with how much of it is clipped and the switch for the clipping
    /// overlay (O). A click on its heading closes it. It has its place before it is
    /// worked out, so what is under it stays where it is.
    fn histogram_rows(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A column of vertical scroll is not one picture (see refresh_tones),
        // and a file that could not be opened has none: the picture still
        // kept is the one before.
        let pane = &self.panes[ix];
        if self.strip_at(ix).is_some() || pane.error.is_some() {
            return None;
        }
        let frame = pane.frame.as_ref()?;
        if pane.video.is_some() {
            return None;
        }
        let open = self.settings.histogram;
        let worked_out = pane
            .tones
            .as_ref()
            .filter(|t| std::ptr::eq(t.of.as_ptr(), std::sync::Arc::as_ptr(frame)))
            .and_then(|t| t.histogram.clone());
        let clipped = worked_out.as_ref().map_or_else(
            || "\u{a0}".to_string(),
            |h| {
                tf(
                    "info.clipped",
                    &[("high", crate::i18n::percent(h.highlights)), ("low", crate::i18n::percent(h.shadows))],
                )
            },
        );
        let on = self.show_clipping;
        let chart = gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let Some(h) = worked_out else { return };
                // The end bins (clipped pixels pile up there) would flatten
                // the rest: the scale is set by the bins between them.
                let top = h.channels.iter().flat_map(|c| c[1..crate::tones::BINS - 1].iter()).copied().max();
                let top = top.unwrap_or(0).max(1) as f32;
                let bw = f32::from(bounds.size.width) / crate::tones::BINS as f32;
                let bh = f32::from(bounds.size.height);
                // Drawn as light adds up, as photo editors draw it: where
                // all three channels reach, white; where two do, yellow,
                // magenta or cyan; above that, the one channel's color.
                let [r, g, b] = &h.channels;
                for (k, counts) in r.iter().zip(g).zip(b).map(|((r, g), b)| [*r, *g, *b]).enumerate() {
                    let mut v = [0, 1, 2].map(|c| ((counts[c] as f32 / top).min(1.0) * bh, c));
                    v.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let [(low, _), (mid, c1), (high, c2)] = v;
                    let two = match c1 + c2 {
                        1 => 0xffe45aff, // red and green
                        2 => 0xe45affff, // red and blue
                        _ => 0x5ae4ffff, // green and blue
                    };
                    let one = [0xff5a5aff, 0x5ae45aff, 0x5a8affff][c2];
                    let x = bounds.origin.x + px(k as f32 * bw);
                    for (from, to, color) in [(0.0, low, 0xe8e8e8ffu32), (low, mid, two), (mid, high, one)] {
                        if to - from < 0.25 {
                            continue;
                        }
                        let bar = gpui::Bounds::new(
                            gpui::point(x, bounds.origin.y + px(bh - to)),
                            gpui::size(px(bw.max(1.0)), px(to - from)),
                        );
                        window.paint_quad(gpui::fill(bar, gpui::rgba(color)));
                    }
                }
            },
        );
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(self.histogram_heading(ix, cx))
                        .child(
                            div()
                                .id(("clipping", ix))
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .text_xs()
                                .cursor_pointer()
                                .text_color(if on { gpui::white().into() } else { gpui::rgba(0xffffffc0) })
                                .bg(if on { theme::accent() } else { gpui::rgba(0xffffff1a) })
                                .when(!on, |d| d.hover(|s| s.bg(gpui::rgba(0xffffff30))))
                                .tooltip(crate::ui::tip(format!("{} (O)", t("help.clipping"))))
                                .child(t("info.clipping"))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_clipping(cx))),
                        ),
                )
                .when(open, |d| {
                    d.child(div().h(px(56.0)).w_full().rounded_sm().bg(gpui::rgba(0x0000003a)).child(chart.size_full()))
                        .child(div().text_xs().text_color(gpui::rgba(0xffffffc0)).child(clipped))
                })
                .into_any_element(),
        )
    }

    /// The heading of the histogram, which opens and closes it.
    fn histogram_heading(&self, ix: usize, cx: &Context<Self>) -> impl IntoElement {
        let dim = gpui::rgba(0xffffff90);
        let turn = gpui::Transformation::rotate(gpui::percentage(if self.settings.histogram { 0.25 } else { 0.0 }));
        crate::ui::identified(SharedString::from(format!("info-histogram-{ix}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .pr_2()
            .rounded(px(theme::R_BADGE))
            .cursor_pointer()
            .hover(|s| s.bg(gpui::rgba(0xffffff1c)))
            .child(icon(Icon::Chevron, 10.0, dim).with_transformation(turn))
            .child(div().text_xs().text_color(dim).child(t("info.histogram")))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_histogram(cx);
            }))
    }

    /// The prompt an AI image generator wrote into the picture.
    ///
    /// It says the prompt and the negative prompt (a few lines of each, while a
    /// click copies all of it), the settings a line each, and which generator.
    fn generation_rows(&self, ix: usize, g: crate::ai_meta::Generation, cx: &mut Context<Self>) -> AnyElement {
        let dim = gpui::rgba(0xffffff90);
        let text_block = |key: &'static str, text: String, lines: usize| {
            let shown = crate::ai_meta::shown(&text);
            let block = div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_xs().text_color(dim).child(t(key)))
                .child(div().text_xs().text_color(gpui::white()).line_clamp(lines).child(shown));
            self.copied_by_click(format!("{key}-{ix}"), text, block, cx)
        };
        let (lines, rest) = g.lines();
        let line = |(label, value): (&'static str, String)| {
            // A LoRA has a line of its own.
            let shown = div().flex().flex_col().children(value.lines().map(str::to_string));
            self.copied_by_click(format!("{}-{ix}", label.replace('.', "-")), value, info_row(t(label), shown), cx)
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_2()
            .border_t_1()
            .border_color(gpui::rgba(0xffffff1f))
            .children((!g.prompt.is_empty()).then(|| text_block("info.prompt", g.prompt, 6)))
            .children(g.negative.map(|n| text_block("info.negative", n, 3)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(lines.into_iter().map(line))
                    .child(info_row(t("info.tool"), g.tool)),
            )
            // The others, a few lines of them. A click copies all the settings as
            // they are written.
            .children(rest.zip(g.settings).map(|(rest, all)| {
                let line = div().text_xs().text_color(dim).line_clamp(2).child(crate::ai_meta::shown(&rest));
                self.copied_by_click(format!("info-settings-{ix}"), all, line, cx)
            }))
            .into_any_element()
    }

    pub(crate) fn render_split(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // Keep drawing while a picture fades in.
        if self.panes.iter().any(|p| p.fade_from.as_ref().is_some_and(|(_, at)| at.elapsed() < crate::app::FADE)) {
            window.request_animation_frame();
        }
        self.play_frames(window);
        if self.settings_differ() {
            cx.defer_in(window, |this, _, cx| this.share_settings(cx));
        }
        let (cols, rows) = self.lay_panes_out(window, cx);
        // A slideshow in vertical scroll glides a little every frame.
        self.glide_with(window, cx);
        self.controls.shown = (0..self.panes.len()).any(|i| self.controls_visible(i));
        let mut grid_rows = Vec::new();
        for r in 0..rows {
            let mut row = Vec::new();
            for c in 0..cols {
                let ix = r * cols + c;
                if ix < self.panes.len() {
                    let (_, _, w, h) = self.panes[ix].rect;
                    row.push(self.render_pane(ix, w, h, cx));
                }
            }
            grid_rows.push(div().flex().flex_row().children(row));
        }

        let tix = self.focused.min(self.panes.len().saturating_sub(1));
        let over = self.over_chosen(tix, window, cx);
        let top = self.top_zone(tix, f32::from(window.viewport_size().width) < NARROW_W, cx);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::black())
            .children(grid_rows)
            .children(over)
            .child(top)
            .into_any_element()
    }

    /// The width and height of each of `cols` x `rows` panes, and that in pixels.
    fn pane_size(&self, (cols, rows): (usize, usize), window: &Window) -> (f32, f32, (u32, u32)) {
        let (vp, scale) = (window.viewport_size(), window.scale_factor());
        // Panes fill the window below rosier's own title bar (if any); the
        // toolbar floats over them.
        let w = f32::from(vp.width) / cols as f32;
        let h = (f32::from(vp.height) - self.titlebar_h) / rows as f32;
        (w, h, ((w * scale) as u32, (h * scale) as u32))
    }

    /// Tells the panes not laid out yet how large they will be. What they show first is
    /// decoded before the viewer is drawn, and picture in picture can show them without it.
    pub(crate) fn foresee_panes(&mut self, window: &Window) {
        if self.panes.iter().any(|p| !p.laid_out) {
            let (w, h, phys) = self.pane_size(pane::layout(self.split(), self.split_side), window);
            for p in self.panes.iter_mut().filter(|p| !p.laid_out) {
                (p.rect, p.px_size) = ((0.0, 0.0, w, h), phys);
            }
        }
    }

    /// Gives each pane its place in the window, and has those of another size now
    /// draw for it. Returns the columns and rows.
    fn lay_panes_out(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (usize, usize) {
        let (cols, rows) = pane::layout(self.split(), self.split_side);
        let (pane_w, pane_h, phys) = self.pane_size((cols, rows), window);
        for ix in 0..self.panes.len() {
            // A column's width goes with the pane, and where it is scrolled to with that.
            let column = self.strip_rows(ix).map(|(.., page_w)| (page_w, self.panes[ix].at_end_since()));
            let p = &mut self.panes[ix];
            let (col, row) = (ix % cols, ix / cols);
            let rect = (col as f32 * pane_w, row as f32 * pane_h, pane_w, pane_h);
            // A new pane size (layout or window change) needs a new cut-out
            // for pictures drawn from one.
            let resized = !p.laid_out || (p.rect.2, p.rect.3, p.px_size) != (rect.2, rect.3, phys);
            (p.rect, p.px_size, p.laid_out) = (rect, phys, true);
            if resized {
                // One that fits now is all in view again.
                p.keep_in_view();
                let end = column.and_then(|(was, end)| {
                    let now = self.strip_rows(ix)?.3;
                    self.panes[ix].column.scroll *= now / was.max(1.0);
                    end
                });
                cx.defer_in(window, move |this, _, cx| {
                    this.refresh_glass(ix, cx);
                    match end {
                        Some(private) => this.strip_to_end(ix, private, cx),
                        None if this.strip_at(ix).is_some() => this.keep_strip_within(ix, cx),
                        None => {}
                    }
                    this.sharpen_for_size(ix, cx);
                });
            }
            let p = &mut self.panes[ix];
            if resized && p.wants_detail() {
                cx.defer_in(window, move |this, _, cx| this.update_detail(ix, cx));
            }
            if resized && p.around.mode.is_some() {
                cx.defer_in(window, move |this, _, cx| this.apply_sphere(ix, cx));
            }
            if let Some(v) = &p.video {
                v.set_target(phys.0, phys.1);
            }
        }
        (cols, rows)
    }

    /// What floats over the chosen pane `tix`, in the order it is drawn.
    ///
    /// That is the player bar and the filmstrip along its bottom while it shows
    /// something, and in an empty pane the row of the ones opened last. Over
    /// another pane they would cover what it shows, or its "Choose from library".
    fn over_chosen(&mut self, tix: usize, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (rx, ry, rw, rh) = self.panes[tix].rect;
        let has = self.panes[tix].current().is_some();
        let strip = if has { self.filmstrip(tix, rw, rx, cx) } else { None };
        // Resting on an end of the strip slides it, a frame at a time. A strip
        // gone from under the pointer (a video shown, the pane too small)
        // never hears the pointer leave: it is let go here.
        if self.panes[tix].book.is_none() {
            self.forget_page_thumbs(cx);
        }
        // The menu of one of its pages goes with it, as with the chosen pane.
        let gone = strip.is_none();
        self.pane_menu.take_if(|(ix, menu)| *menu == PaneMenu::Page && (gone || *ix != tix));
        if strip.is_none() {
            self.page_thumbs.rest();
            self.let_go_of_strip();
        } else if self.tick_strip(tix) {
            window.request_animation_frame();
        }
        let recent = if self.panes[tix].source.is_none() {
            self.recent_row(tix, (rx, ry, rw, rh), window, cx)
        } else {
            self.close_recent(cx);
            None
        };
        let (strip_in_bar, strip_alone) = if self.panes.len() > 1 { (strip, None) } else { (None, strip) };
        let shared_bar = (self.panes.len() > 1 && has).then(|| {
            div()
                .id("shared-bar")
                .absolute()
                .left(px(rx))
                .top(px(ry))
                .w(px(rw))
                .h(px(rh))
                .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| this.pointer_moved(Some(tix), cx)))
                // Faded out, the bar is not drawn at all: an invisible seek
                // bar or button still took clicks and the wheel.
                .children(self.bar_visible(tix).then(|| self.glass_controls(tix, rw, rh, cx)))
                .children(strip_in_bar)
        });
        let shared_bar = shared_bar.map(IntoElement::into_any_element);
        [shared_bar, recent, strip_alone].into_iter().flatten().collect()
    }

    /// The bars along the top of the window, with the layout and the view in the
    /// middle, the way back to the library at the left and the details at the
    /// right. They show with the controls, or while the pointer is near.
    ///
    /// In a `narrow` window the top bar keeps the layout and full screen, and
    /// Browse shows its icon only, so nothing piles up.
    fn top_zone(&self, tix: usize, narrow: bool, cx: &mut Context<Self>) -> gpui::Div {
        let sync_btn = |cx: &mut Context<Self>| {
            button("split-sync")
                .tooltip(crate::ui::tip(t("help.syncview")))
                .child(icon(Icon::Link, 16.0, if self.sync_view { theme::accent() } else { theme::text_dim() }))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sync_view(cx)))
                .into_any_element()
        };
        let pip_btn = |cx: &mut Context<Self>| {
            button("split-pip")
                .tooltip(crate::ui::tip(t("help.pip")))
                .child(icon(Icon::Pip, 16.0, if self.pip.is_some() { theme::accent() } else { theme::text_dim() }))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_pip(cx)))
                .into_any_element()
        };
        // Narrow, they go into a "…" menu instead of away.
        let (view_settings, more) = if narrow {
            let mut more = self.view_settings(tix, cx);
            if self.split() > 1 {
                more.push(sync_btn(cx));
            }
            more.push(pip_btn(cx));
            (Vec::new(), more)
        } else {
            (self.view_settings(tix, cx), Vec::new())
        };
        let more_btn = narrow.then(|| {
            button("split-more")
                .tooltip(crate::ui::tip(t("tip.more")))
                .when(self.top_more, |d| d.bg(theme::raised_hover()))
                .child(icon(Icon::More, 16.0, if self.top_more { theme::accent() } else { theme::text_dim() }))
                .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                    let closed = this.click_closed(ev, "top-more");
                    this.pane_menu.take_if(|(_, menu)| menu.below_top_bar());
                    this.top_more = !this.top_more && !closed;
                    cx.notify();
                }))
        });
        let more_menu = (narrow && self.top_more).then(|| {
            crate::ui::menu_surface()
                .id("top-more")
                .floats_as(|| "top-more".into())
                .occlude()
                .absolute()
                .top(px(52.0))
                .right(px(0.0))
                .p_1()
                .flex()
                .flex_row()
                .gap_1()
                .children(more)
                .on_mouse_down_out(cx.listener(|this, ev, _, cx| {
                    this.menu_closed_by(ev, "top-more");
                    this.top_more = false;
                    cx.notify();
                }))
        });

        let toolbar = crate::ui::floating_bar(theme::R_PANEL)
            .floats_as(|| "top-bar".into())
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(theme::TOOLBAR_H - 8.0))
            .px_2()
            .child(self.layout_button(cx))
            .child(self.board_buttons(cx))
            .when(!narrow, |d| d.child(div().w(px(1.0)).h(px(20.0)).bg(theme::line())))
            .children(view_settings)
            .when(self.split() > 1 && !narrow, |d| d.child(sync_btn(cx)))
            .child(div().w(px(1.0)).h(px(20.0)).bg(theme::line()))
            .when(!narrow, |d| d.child(pip_btn(cx)))
            .children(more_btn)
            .child(
                button("split-full")
                    .tooltip(crate::ui::tip(t("help.full")))
                    .child(icon(Icon::Fullscreen, 16.0, theme::text_dim()))
                    .on_click(cx.listener(|_, _, window, cx| {
                        window.toggle_fullscreen();
                        cx.notify();
                    })),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(72.0))
            .group("topbar")
            .flex()
            .justify_center()
            .pt(px(theme::GUTTER))
            .child(
                div()
                    .relative()
                    .when(
                        !self.controls.shown
                            && !self.pane_menu.is_some_and(|(_, menu)| menu.below_top_bar())
                            && !self.top_more
                            && !self.layout_open,
                        |d| d.opacity(0.0).group_hover("topbar", |s| s.opacity(1.0)),
                    )
                    .child(toolbar)
                    .children(match self.pane_menu {
                        Some((ix, PaneMenu::Fit)) => Some(self.fit_menu_el(ix, cx)),
                        Some((ix, PaneMenu::Book)) => Some(self.book_menu_el(ix, cx)),
                        _ => None,
                    })
                    .children(more_menu),
            )
            .children(self.board_bar(cx))
            .children(self.details_bar(tix, cx))
            .child(self.library_bar(narrow, cx))
    }

    /// A place at the top for a bar of its own, seen while the controls or the
    /// layouts show, or `stays`, and under the pointer.
    fn corner(&self, stays: bool) -> gpui::Div {
        div().absolute().top(px(theme::GUTTER)).when(!self.controls.shown && !self.layout_open && !stays, |d| {
            d.opacity(0.0).group_hover("topbar", |s| s.opacity(1.0))
        })
    }

    /// The button of the file's details, apart at the right. The panel opens below
    /// it. Private mode shows its eye there too, for videos as well.
    fn details_bar(&self, tix: usize, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let picture = self.panes[tix].video.is_none() && self.panes[tix].current().is_some();
        (picture || self.private).then(|| {
            self.corner(self.show_info).right(px(theme::GUTTER)).child(
                corner_bar("private-bar")
                    // Private mode: nothing watched here is kept.
                    .when(self.private, |d| {
                        d.child(
                            div().id("private-mark").px_1().tooltip(crate::ui::tip(t("status.private"))).child(icon(
                                Icon::EyeOff,
                                16.0,
                                theme::accent(),
                            )),
                        )
                    })
                    .when(picture, |d| {
                        d.child(
                            button("split-info")
                                .tooltip(crate::ui::tip(t("help.info")))
                                .child(icon(
                                    Icon::Info,
                                    16.0,
                                    if self.show_info { theme::accent() } else { theme::text_dim() },
                                ))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_info(cx))),
                        )
                    }),
            )
        })
    }

    /// While pictures of the board have the panes, the way back to what was there.
    fn board_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let shown = self.boards.before.as_ref()?.shown;
        Some(
            div().absolute().top(px(60.0)).left_0().w_full().flex().justify_center().child(
                crate::ui::floating_bar(theme::R_PANEL)
                    .occlude()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h(px(36.0))
                    .text_sm()
                    .text_color(theme::text())
                    .child(i18n_count(shown))
                    .child(
                        button("board-return")
                            .h(px(26.0))
                            .bg(theme::raised_active())
                            .child(t("board.return"))
                            .on_click(cx.listener(|this, _, _, cx| this.back_from_board(cx))),
                    ),
            ),
        )
    }

    /// The way back to the library, apart from the settings at the left.
    fn library_bar(&self, narrow: bool, cx: &mut Context<Self>) -> gpui::Div {
        self.corner(false).left(px(theme::GUTTER)).child(
            corner_bar("details-bar").child(
                button("split-back")
                    .tooltip(crate::ui::tip(t("tool.view.grid")))
                    .child(icon(Icon::Grid, 16.0, theme::text_dim()))
                    .when(!narrow, |d| d.child(t("tool.view.grid")))
                    .on_click(cx.listener(|this, _, _, cx| this.go_browse(None, cx))),
            ),
        )
    }

    /// The board, one press away from what is on screen. The plus puts that on it, of
    /// every pane.
    fn board_buttons(&self, cx: &mut Context<Self>) -> gpui::Div {
        let color = if self.board_open() { theme::accent() } else { theme::text() };
        div()
            .flex()
            .flex_row()
            .items_center()
            .child(
                button("top-board")
                    .tooltip(crate::ui::tip(format!("{} (G)", t("board.open"))))
                    .child(icon(Icon::Board, 16.0, color))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_board(cx))),
            )
            .child(
                button("top-board-add")
                    .tooltip(crate::ui::tip(if self.split() > 1 {
                        t("board.add-panes").to_string()
                    } else {
                        format!("{} (Shift+G)", t("board.add"))
                    }))
                    .child(icon(Icon::Plus, 14.0, theme::text()))
                    .on_click(cx.listener(|this, _, _, cx| this.panes_to_board(cx))),
            )
    }

    /// The layout button of the top bar. It shows the current layout's icon,
    /// and under the pointer the four layouts open below it.
    fn layout_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let layouts = [
            (1usize, false, Icon::Split1, "tip.split1"),
            (2, false, Icon::Split2v, "tip.split2stacked"),
            (2, true, Icon::Split2, "tip.split2side"),
            (4, false, Icon::Split4, "tip.split4"),
        ];
        let now = layouts
            .iter()
            .find(|(n, side, _, _)| self.split() == *n && (*n != 2 || self.split_side == *side))
            .map_or(Icon::Split1, |l| l.2);
        // Panes that take each other's settings, under the layouts with more
        // than one.
        let on = self.sync_settings;
        let sync = (self.split() > 1).then(|| {
            div()
                .id("sync-settings")
                .mt_1()
                .pt_1()
                .border_t_1()
                .border_color(theme::line())
                .child(
                    crate::ui_menus::drawn_menu_row("sync-settings-row".into(), Icon::Link, "layout.syncsettings", on)
                        .child(crate::ui::keycap("E"))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_sync_settings(cx))),
                )
                .into_any_element()
        });
        let menu = self.layout_open.then(|| {
            div()
                .id("layout-menu")
                .floats_as(|| "layout-menu".into())
                // The panes under it must not see the pointer, which would
                // close it (see pointer_moved).
                .occlude()
                .absolute()
                // Right below the button, its top padding bridging the gap:
                // the pointer never crosses a pane on its way down.
                .top_full()
                .left(px(-8.0))
                .pt(px(12.0))
                .child(
                    crate::ui::menu_surface().w(px(220.0)).p_1().flex().flex_col().children(
                        layouts
                            .into_iter()
                            .enumerate()
                            .map(|(k, (n, side, ic, tip))| {
                                let active = self.split() == n && (n != 2 || self.split_side == side);
                                crate::ui::identified(("layout", k))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .h(px(theme::ROW_H))
                                    .rounded(px(theme::RADIUS))
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(if active { theme::text() } else { theme::text_dim() })
                                    .when(active, |d| d.bg(gpui::rgba(0xffffff14)))
                                    .hover(|s| s.bg(gpui::rgba(0xffffff1f)))
                                    .child(icon(ic, 16.0, if active { theme::accent() } else { theme::text_dim() }))
                                    .child(t(tip))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.split_side = side;
                                        this.layout_open = false;
                                        this.set_split(n, cx);
                                    }))
                                    .into_any_element()
                            })
                            .chain(sync),
                    ),
                )
        });
        div()
            .id("layout-wrap")
            .relative()
            .occlude()
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            // Opens under the pointer; moving on over a pane closes it.
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered && !this.layout_open {
                    this.layout_open = true;
                    cx.notify();
                }
            }))
            .child(
                button("layout")
                    // A pen that is not felt before it touches has no pointer over it.
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.layout_open = true;
                        cx.notify();
                    }))
                    .child(icon(now, 16.0, if on && self.split() > 1 { theme::accent() } else { theme::text() }))
                    .child(icon(Icon::Chevron, 12.0, theme::text_dim())),
            )
            .children(menu)
            .into_any_element()
    }

    /// Whether the wheel alone zooms the picture in pane `ix` and steps with
    /// Ctrl, as the settings can have it.
    ///
    /// A video does not zoom, and a column of pages has to scroll.
    pub(crate) fn wheel_zooms(&self, ix: usize) -> bool {
        self.settings.wheel_zooms && self.panes[ix].video.is_none() && self.strip_at(ix).is_none()
    }

    /// Handles the wheel turned over pane `ix`, or over its filmstrip, where it
    /// steps whatever the settings say.
    pub(crate) fn wheel_over_pane(
        &mut self,
        ix: usize,
        over_strip: bool,
        ev: &gpui::ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        // Drawn before the panes were made fewer.
        if ix >= self.panes.len() {
            return;
        }
        if self.loupe_wheel(&ev.delta, cx) {
            return;
        }
        if self.focused != ix {
            self.set_focus(ix);
            cx.notify();
        }
        let swapped = !over_strip && self.wheel_zooms(ix);
        let held = crate::keys::shortcut(&ev.modifiers);
        if swapped && !held {
            // By whole notches, as it steps: a light swipe on a touchpad
            // reports many small moves.
            let n = self.notches(WheelOver::Picture(ix), &ev.delta);
            if n != 0 {
                self.zoom_under(ix, 1.15_f32.powi(n), ev.position, cx);
            }
            return;
        }
        if held && !swapped {
            if let Some(factor) = wheel_factor(1.15, &ev.delta) {
                self.zoom_under(ix, factor, ev.position, cx);
            }
            return;
        }
        // A column of pages scrolls with the wheel.
        if self.strip_at(ix).is_some() {
            let dy = match ev.delta {
                gpui::ScrollDelta::Lines(l) => -l.y * STRIP_LINE_PX,
                gpui::ScrollDelta::Pixels(d) => -f32::from(d.y),
            };
            // Scrolled back from the end, a slideshow glides on.
            self.panes[ix].column.stopped = false;
            self.scroll_strip(ix, dy, cx);
            return;
        }
        let n = self.notches(WheelOver::Picture(ix), &ev.delta);
        if n != 0 {
            // Wheel up (away from the user) goes back.
            self.step_by_hand(ix, -n as isize, cx);
        }
    }

    fn render_pane(&self, ix: usize, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        // Idle over playing media: hide the pointer with the controls.
        if self.controls.pane == Some(ix) && !self.controls_visible(ix) && self.loupe.is_none() {
            crate::pointer::hide(cx);
        }
        let pane = &self.panes[ix];
        let focused = ix == self.focused && self.panes.len() > 1;
        let mut root = self.pane_frame(ix, w, h, cx);

        if pane.source.is_none() {
            return root
                .flex()
                .items_center()
                .justify_center()
                .child(
                    primary_button(("pane-pick", ix), t("pane.empty.pick"))
                        .on_click(cx.listener(move |this, _, _, cx| this.go_browse(Some(ix), cx))),
                )
                .children(self.hidden_note(ix, w, cx))
                .children(focused.then(focus_ring))
                .into_any_element();
        }

        // Media, fitted and centered; a column of pages for vertical scroll.
        let (layers, column) = self.pane_layers(ix, w, h);
        // A video frame that waited for this one to be drawn goes up next.
        if let Some(generation) = pane.frame_to_put_up() {
            Self::show_waiting_frame_later(cx.entity().downgrade(), generation, cx);
        }
        if column || !layers.is_empty() {
            root = root.children(layers.iter().map(|l| l.element(1.0, (0.0, 0.0))));
            if !column && pane.motion.has {
                root = root.children(self.live_chip(ix, cx));
            }
            root = root.children(self.ribbon(ix, w, &layers, column, cx));
            root = root.children(self.gray_chip(ix, cx));
        } else {
            // Can't open it: why, and which file (or, still loading, that).
            root = root.child(
                div().absolute().size_full().flex().items_center().justify_center().child(self.why_empty(ix, w)),
            );
        }

        if let Some((image, b)) = self.loupe.as_ref().filter(|l| l.pane == ix).and_then(|l| l.shown.as_ref()) {
            root = root.child(magnifier(image, *b, pane.draws_gray()));
        }

        // Where a step by hand landed, for a moment: below the top bar, so
        // it shows whether or not the bars are out.
        if let Some(note) = self.hidden_note(ix, w, cx) {
            root = root.child(note);
        } else if let Some(note) = self.note_over(ix) {
            root = root.child(note_label(note, w));
        }
        if let Some(panel) = self.info_panel(ix, w, cx) {
            root = root.child(panel);
        }
        if self.panes.len() == 1 && self.bar_visible(ix) {
            root = root.child(self.glass_controls(ix, w, h, cx));
        }
        root.children(focused.then(focus_ring)).into_any_element()
    }

    /// The frame of pane `ix`, which hears the pointer over it.
    fn pane_frame(&self, ix: usize, w: f32, h: f32, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let pane = &self.panes[ix];
        let group: SharedString = format!("pane-{ix}").into();

        div()
            .id(("pane", ix))
            .group(group)
            // A file dropped on a pane plays there.
            .on_drop(
                cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| this.dropped(paths.paths(), Some(ix), cx)),
            )
            .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.border_2().border_color(theme::accent()))
            .relative()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .overflow_hidden()
            .bg(gpui::black())
            .when(pane.can_pan(), |d| d.cursor_grab())
            .when(self.loupe.is_some(), |d| d.cursor(gpui::CursorStyle::Crosshair))
            .when(self.split() > 1, |d| d.border_1().border_color(theme::stage()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if this.focused != ix {
                        this.set_focus(ix);
                        cx.notify();
                    }
                }),
            )
            // Held, the right button magnifies what is under the pointer.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    if ix < this.panes.len() && this.focused != ix {
                        this.set_focus(ix);
                        cx.notify();
                    }
                    this.loupe_at(ev.position, crate::viewer::loupe::HeldBy::Button, cx);
                }),
            )
            .on_click(cx.listener(|_, ev: &gpui::ClickEvent, window, cx| {
                // Double-click a pane for real full screen (and back).
                if ev.click_count() == 2 {
                    window.toggle_fullscreen();
                    cx.notify();
                }
            }))
            // Wheel goes to the previous or next item; Ctrl + wheel zooms a
            // picture around the pointer. Drag pans while zoomed in. The
            // pane under the wheel becomes the focused one, as with a click,
            // so the keys pressed next act on the pane just moved.
            .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| this.wheel_over_pane(ix, false, ev, cx)))
            // Two fingers on a touchpad zoom as Ctrl + wheel does.
            .on_pinch(cx.listener(move |this, ev: &gpui::PinchEvent, _, cx| {
                if ix >= this.panes.len() {
                    return;
                }
                if this.focused != ix {
                    this.set_focus(ix);
                    cx.notify();
                }
                // What the fingers scrolled on the way into the pinch is not
                // the start of a step to the next picture.
                this.wheel_rest.1 = 0.0;
                this.zoom_under(ix, pinch_factor(ev.delta), ev.position, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                    // A pane just removed (see `set_focus`).
                    let Some(p) = this.panes.get_mut(ix) else { return };
                    if p.can_pan() {
                        p.drag = Some((f32::from(ev.position.x), f32::from(ev.position.y)));
                        log::info!(
                            "pane {ix}: drag from ({:.0}, {:.0})",
                            f32::from(ev.position.x),
                            f32::from(ev.position.y)
                        );
                    }
                }),
            )
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                // Onto the filmstrip over it is not off the pane.
                if !*hovered && this.controls.pane == Some(ix) && this.strip.x.is_none() {
                    this.controls.pane = None;
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| this.pointer_moved(Some(ix), cx)))
            // The drag follows the pointer anywhere in the window, and the
            // button let go anywhere ends it: over the filmstrip or the
            // controls, which keep the pointer from the pane, the picture
            // stopped and the drag stayed held.
            .child(self.pan_drag_follower(ix, cx))
    }

    /// Says that pane `ix` is in black and white, so that nobody takes the pictures for
    /// gray, and ends that with a press. It is clear of the button to the library.
    fn gray_chip(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.panes.get(ix).filter(|p| p.gray.is_some())?;
        let top = if pane.rect.0 == 0.0 && pane.rect.1 == 0.0 { 58.0 } else { 12.0 };
        Some(
            crate::ui::menu_surface()
                .id(SharedString::from(format!("gray-{ix}")))
                .floats_as(|| "gray-chip".into())
                .absolute()
                .left(px(12.0))
                .top(px(top))
                .h(px(28.0))
                .px_2()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .cursor_pointer()
                .keeps_presses()
                .text_xs()
                .text_color(theme::text())
                .child(icon(Icon::Gray, 13.0, theme::text()))
                .child(t("fit.gray-on"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_gray(ix, cx);
                }))
                .into_any_element(),
        )
    }

    /// A book's bookmark, as in Kindle: a ribbon hanging from the
    /// top edge of the pages, at the corner the book opens from (the
    /// left reading right to left). It shows with the bars only, so
    /// reading and a slideshow have the page to themselves: white
    /// with an outline, a click sets it; blue once set. Both let a
    /// little of the page through.
    fn ribbon(&self, ix: usize, w: f32, layers: &[Layer], column: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = &self.panes[ix];
        if pane.book.is_none() || !(self.bar_visible(ix) || self.controls_visible(ix)) {
            return None;
        }
        let marked = self.view_bookmarked(ix);
        let rtl = pane.layout.is_some_and(|l| l.rtl);
        // In vertical scroll, the column's top corner.
        let (left, right, top) = match self.strip_visible(ix).filter(|_| column) {
            Some((cw, _)) => (((w - cw) / 2.0).max(0.0), f32::midpoint(w, cw).min(w), 0.0),
            None => (
                layers.iter().map(|l| l.rect.0).fold(f32::MAX, f32::min).max(0.0),
                layers.iter().map(|l| l.rect.0 + l.rect.2).fold(f32::MIN, f32::max).min(w),
                layers.iter().map(|l| l.rect.1).fold(f32::MAX, f32::min).max(0.0),
            ),
        };
        let x = if rtl { left + RIBBON_INSET } else { right - RIBBON_INSET - RIBBON_W };
        let tip = if marked { "bookmarks.remove" } else { "tip.bookmark" };
        let shape = |ic: Icon, color: gpui::Rgba| {
            icon(ic, RIBBON_H, color).w(px(RIBBON_W)).h(px(RIBBON_H)).absolute().top_0().left_0()
        };
        Some(
            div()
                .id(SharedString::from(format!("ribbon-{ix}")))
                .floats_as(|| "ribbon".into())
                .absolute()
                .left(px(x))
                .top(px(top))
                .w(px(RIBBON_W))
                .h(px(RIBBON_H))
                .cursor_pointer()
                // Not occluded: that takes the hover from the
                // pane, whose bars (and this ribbon) then went
                // away before the click. The press and the click
                // stay here instead, so they turn no page.
                .keeps_presses()
                .tooltip(crate::ui::tip(t(tip)))
                .opacity(RIBBON_OPACITY)
                .when(marked, |d| d.child(shape(Icon::Ribbon, theme::accent())))
                .when(!marked, |d| {
                    d.child(shape(Icon::Ribbon, gpui::rgba(0xffffffff)))
                        .child(shape(Icon::RibbonOutline, gpui::rgba(0x8a8a94ff)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_bookmark(ix, cx);
                }))
                .into_any_element(),
        )
    }

    /// Why pane `ix` shows nothing, and which file that is, or that it is loading.
    fn why_empty(&self, ix: usize, w: f32) -> gpui::Div {
        let pane = &self.panes[ix];
        match &pane.error {
            Some(error) => div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .max_w(px((w - 32.0).max(120.0)))
                .child(div().text_color(theme::danger()).child(t("pane.error")))
                .child(div().text_sm().text_color(theme::text_dim()).child(t(error.reason)))
                .children(
                    error
                        .name
                        .clone()
                        .filter(|_| !self.settings.hide_file_names)
                        .map(|n| div().text_xs().text_color(theme::text_faint()).truncate().child(n)),
                ),
            None => div().text_color(theme::text_faint()).child(t("pane.loading")),
        }
    }
}

impl Rosier {
    /// The note about the file Delete hid from pane `ix`, over its foot.
    ///
    /// It keeps one place, above where the player bar comes up, so the button
    /// does not move away from a pointer on its way to it. The filmstrip stays
    /// away meanwhile (see `filmstrip`).
    fn hidden_note(&self, ix: usize, w: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.hidden_from() == Some(ix)).then(|| self.hidden_note_at(16.0 + crate::ui_controls::PILL_H + 10.0, w, cx))
    }

    /// The note that Delete hid a file, with the button and the key that bring
    /// it back, in the middle of a space `w` wide.
    pub(crate) fn hidden_note_at(&self, bottom: f32, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let keys = ["Ctrl", "Z"];
        div()
            .absolute()
            .left_0()
            .bottom(px(bottom))
            .w(px(w))
            .flex()
            .justify_center()
            .child(
                div()
                    .id("just-hidden")
                    .max_w(px((w - 32.0).max(80.0)))
                    .pl_3()
                    .pr(px(6.0))
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(theme::RADIUS))
                    .bg(gpui::rgba(0x1c1c21f2))
                    .border_1()
                    .border_color(theme::glass_edge())
                    .text_sm()
                    .text_color(gpui::white())
                    .keeps_presses()
                    .child(icon(Icon::EyeOff, 16.0, gpui::rgba(0xffffffd0)))
                    .child(div().truncate().child(t("note.hidden")))
                    .child(
                        div()
                            .id("undo-hide")
                            .floats_as(|| "undo-hide".into())
                            .ml_2()
                            .flex_none()
                            .h(px(30.0))
                            .pl_3()
                            .pr(px(4.0))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(theme::R_SMALL))
                            .bg(gpui::rgba(0xffffff24))
                            .cursor_pointer()
                            .hover(|s| s.bg(gpui::rgba(0xffffff3c)))
                            .on_click(cx.listener(|this, _, _, cx| this.unhide_last(cx)))
                            .child(div().mr_1().font_weight(gpui::FontWeight::MEDIUM).child(t("note.undo")))
                            .children(keys.map(crate::ui::keycap)),
                    ),
            )
            .into_any_element()
    }
}

/// A bookmark ribbon's size, and how far in from the page's side it hangs.
const RIBBON_W: f32 = 26.0;
const RIBBON_H: f32 = 41.6;
const RIBBON_INSET: f32 = 16.0;
const RIBBON_OPACITY: f32 = 0.75;

/// Whole wheel notches in `delta`, up (away from the user) positive.
///
/// A mouse wheel reports lines, one notch each. A touchpad reports pixels,
/// which add up in `rest` until they make a notch, so a light swipe does not
/// skip several items.
fn notches(rest: &mut f32, delta: &gpui::ScrollDelta) -> i32 {
    match delta {
        gpui::ScrollDelta::Lines(p) => {
            *rest = 0.0;
            if p.y > 0.0 {
                1
            } else if p.y < 0.0 {
                -1
            } else {
                0
            }
        }
        gpui::ScrollDelta::Pixels(p) => {
            *rest += f32::from(p.y);
            let n = (*rest / WHEEL_NOTCH_PX).trunc();
            *rest -= n * WHEEL_NOTCH_PX;
            n as i32
        }
    }
}

/// How much larger `delta` makes what a notch of the wheel makes `by` times larger. A
/// touchpad's many small moves make it as much as one long one.
pub(crate) fn wheel_factor(by: f32, delta: &gpui::ScrollDelta) -> Option<f32> {
    let notches = match delta {
        gpui::ScrollDelta::Lines(p) if p.y != 0.0 => p.y.signum(),
        gpui::ScrollDelta::Lines(_) => 0.0,
        gpui::ScrollDelta::Pixels(p) => f32::from(p.y) / WHEEL_NOTCH_PX,
    };
    (notches != 0.0).then(|| by.powf(notches))
}

impl Rosier {
    /// Whole wheel notches in `delta` over `over` (see `notches`). What a touchpad scrolled
    /// over something else does not count.
    pub(crate) fn notches(&mut self, over: WheelOver, delta: &gpui::ScrollDelta) -> i32 {
        if self.wheel_rest.0 != over {
            self.wheel_rest = (over, 0.0);
        }
        notches(&mut self.wheel_rest.1, delta)
    }
}

/// How far one line of the wheel scrolls a column of pages, in layout pixels. A
/// notch is three lines on Linux and Windows, so 120 px, about what a browser
/// scrolls.
const STRIP_LINE_PX: f32 = 40.0;
/// Narrower windows get a top bar with the layout and full screen only.
pub(crate) const NARROW_W: f32 = 720.0;

/// Touchpad travel that counts as one wheel notch.
const WHEEL_NOTCH_PX: f32 = 60.0;

/// One thing a pane draws, placed in the pane.
///
/// It is a picture (fitted, or over its whole box for Stretch), a page of a
/// column not decoded yet (None), or the full-detail part of a zoomed picture
/// (`detail`, drawn as it is).
pub(crate) struct Layer {
    image: Option<std::sync::Arc<gpui::RenderImage>>,
    rect: (f32, f32, f32, f32),
    stretch: bool,
    detail: bool,
    opacity: f32,
    /// Which frame of an animation. None plays it.
    at: Option<usize>,
    /// In black and white.
    pub(crate) gray: bool,
}

impl Layer {
    /// Whether the layer draws `image`.
    #[cfg(test)]
    pub(crate) fn shows(&self, image: &std::sync::Arc<gpui::RenderImage>) -> bool {
        self.image.as_ref().is_some_and(|i| std::sync::Arc::ptr_eq(i, image))
    }

    /// The layer scaled by `s` and moved by `at`. They are 1 and the origin in
    /// the pane itself, and smaller in the picture in picture window.
    pub(crate) fn element(&self, s: f32, at: (f32, f32)) -> AnyElement {
        let (x, y, w, h) = (at.0 + self.rect.0 * s, at.1 + self.rect.1 * s, self.rect.2 * s, self.rect.3 * s);
        match &self.image {
            Some(image) if self.detail => img(image.clone())
                .grayscale(self.gray)
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .into_any_element(),
            Some(image) => crate::ui::media(image, w, h, self.stretch, self.at, self.gray)
                .left(px(x))
                .top(px(y))
                .when(self.opacity < 1.0, |d| d.opacity(self.opacity))
                .into_any_element(),
            // Not decoded yet: its place, so the column does not jump.
            None => div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).bg(theme::stage()).into_any_element(),
        }
    }
}

impl Rosier {
    /// Moves the animations of the panes on, and has `window`, which shows them,
    /// drawn again while one plays. They rest while no window with them is in
    /// use. One that is not leaves their time to the one that is.
    pub(crate) fn play_frames(&mut self, window: &Window) {
        if !window.is_window_active() {
            return;
        }
        let mut playing = false;
        let shown = self.split();
        for pane in self.panes.iter_mut().take(shown) {
            playing |= pane.play_frames();
        }
        if playing {
            window.request_animation_frame();
        }
    }

    /// What pane `ix`, `w` by `h`, shows, bottom first, and whether it is a
    /// column of pages. Empty when it shows no picture (nothing open, still
    /// loading, or it could not be opened).
    ///
    /// It is the column of pages of vertical scroll, or the picture as it is
    /// fitted, zoomed and panned. The one before lies under it while it fades
    /// in, and the full-detail part and a motion photo's motion over it. The
    /// picture in picture window draws the same, scaled down, so it shows each
    /// pane as the main window does.
    pub(crate) fn pane_layers(&self, ix: usize, w: f32, h: f32) -> (Vec<Layer>, bool) {
        let pane = &self.panes[ix];
        // Stretch draws the picture over the whole rectangle, out of shape.
        let stretch = pane.fit == crate::pane::Fit::Stretch;
        let gray = pane.draws_gray();
        let layer = |image: Option<&std::sync::Arc<gpui::RenderImage>>, rect, opacity| Layer {
            image: image.cloned(),
            rect,
            stretch,
            detail: false,
            opacity,
            at: None,
            gray,
        };
        let mut layers = Vec::new();
        if let Some((_, pages)) = self.strip_visible(ix).filter(|_| pane.error.is_none()) {
            for (x, y, pw, ph, image) in pages {
                let image = image.map(|i| self.crisp(ix, &i).clone());
                layers.push(Layer {
                    image,
                    rect: (x, y, pw, ph),
                    stretch: false,
                    detail: false,
                    opacity: 1.0,
                    at: None,
                    gray: pane.gray.is_some(),
                });
            }
            return (layers, true);
        }
        if pane.source.is_none() || pane.error.is_some() {
            return (layers, false);
        }
        let Some(frame) = pane.frame.as_ref() else { return (layers, false) };
        // A picture looked around in (V): the camera's view fills the pane.
        // Until the first is made, the picture shows flat.
        if let Some(view) = pane.around.image.as_ref().filter(|_| pane.around.mode.is_some() && pane.video.is_none()) {
            layers.push(Layer {
                image: Some(view.clone()),
                rect: (0.0, 0.0, w, h),
                stretch: true,
                detail: false,
                opacity: 1.0,
                at: None,
                gray,
            });
            return (layers, false);
        }
        // While a picture fades in, the one before stays under it.
        // (The one before is not kept on screen when this one failed.)
        let fade = pane
            .fade_from
            .as_ref()
            .map(|(old, at)| (old, at.elapsed().as_secs_f32() / crate::app::FADE.as_secs_f32()))
            .filter(|(_, t)| *t < 1.0);
        let (iw, ih) = crate::render_images::size_of(frame);
        let fit = pane.base(iw, ih);
        let (ox, oy, dw, dh) = pane::zoomed(fit, w, h, pane.zoom, pane.pan);
        let opacity = fade.map_or(1.0, |(_, t)| t * t * (3.0 - 2.0 * t));
        if let Some((old, _)) = fade {
            let (iw, ih) = crate::render_images::size_of(old);
            let at = pane.base(iw, ih);
            // Under a picture that covers it, the one before stays whole
            // while the new one comes in over it. Where the new one does not
            // reach (a wide picture before a tall one), the one before fades
            // out too: left whole, its sides vanished in one frame at the end.
            let covered =
                ox <= at.0 + 1.0 && oy <= at.1 + 1.0 && ox + dw >= at.0 + at.2 - 1.0 && oy + dh >= at.1 + at.3 - 1.0;
            let under = layer(Some(self.crisp(ix, old)), at, if covered { 1.0 } else { 1.0 - opacity });
            layers.push(Layer { at: Some(pane.frames.left(old.frame_count())), gray: pane.fades_gray, ..under });
        }
        let shown = layer(Some(self.crisp(ix, frame)), (ox, oy, dw, dh), opacity);
        layers.push(Layer { at: Some(pane.frames.at(frame.frame_count())), ..shown });
        pane.next_frame.drawn.set(true);
        // Zoomed past the whole view's resolution: the visible part at
        // full detail on top, placed where it sits in the picture now.
        if let Some((detail, n)) = pane.sharp.cut.as_ref().filter(|_| pane.wants_detail()) {
            layers.push(Layer {
                image: Some(detail.clone()),
                rect: (ox + n[0] * dw, oy + n[1] * dh, (n[2] - n[0]) * dw, (n[3] - n[1]) * dh),
                stretch: false,
                detail: true,
                opacity: 1.0,
                at: None,
                gray,
            });
        }
        // The clipping overlay (O), over the picture it was made from.
        if let Some(mask) = pane
            .tones
            .as_ref()
            .filter(|t| self.show_clipping && std::ptr::eq(t.of.as_ptr(), std::sync::Arc::as_ptr(frame)))
            .and_then(|t| t.mask.as_ref())
        {
            // Its marks are told apart by color.
            layers.push(Layer { gray: false, ..layer(Some(mask), (ox, oy, dw, dh), opacity) });
        }
        // A motion photo's motion plays over the still, fitted the same way.
        if let Some(m) = pane.motion.frame.as_ref().filter(|_| pane.zoom <= 1.0) {
            let (iw, ih) = crate::render_images::size_of(m);
            layers.push(layer(Some(m), pane.base(iw, ih), 1.0));
        }
        (layers, false)
    }
}

/// The magnifier, `image` in a frame with a shadow on the page under it.
fn magnifier(image: &std::sync::Arc<gpui::RenderImage>, (x, y, w, h): (f32, f32, f32, f32), gray: bool) -> gpui::Div {
    let round = px(theme::R_PANEL);
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .rounded(round)
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, 0.6),
            offset: gpui::point(px(0.0), px(10.0)),
            blur_radius: px(36.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .child(img(image.clone()).grayscale(gray).absolute().top_0().left_0().size_full().rounded(round))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(round)
                .border_1()
                .border_color(gpui::rgba(0xffffffb0)),
        )
}

fn focus_ring() -> gpui::Div {
    div().absolute().top_0().left_0().size_full().border_2().border_color(theme::accent())
}

/// Where `position`, in window coordinates, lies from the center of a pane
/// at `rect`. Pane rectangles start below rosier's own title bar
/// (`titlebar_h` high, none in full screen), window coordinates above it.
fn from_pane_center(position: gpui::Point<gpui::Pixels>, rect: (f32, f32, f32, f32), titlebar_h: f32) -> (f32, f32) {
    let (x, y, w, h) = rect;
    (f32::from(position.x) - (x + w / 2.0), f32::from(position.y) - titlebar_h - (y + h / 2.0))
}

/// The bar of a `corner`, known to the tests as `name`.
fn corner_bar(name: &'static str) -> gpui::Div {
    crate::ui::floating_bar(theme::R_PANEL)
        .floats_as(|| name.into())
        .flex()
        .items_center()
        .h(px(theme::TOOLBAR_H - 8.0))
        .px_2()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_notch_is_one_step_and_touchpad_travel_adds_up() {
        let mut rest = 0.0;
        let lines = |y: f32| gpui::ScrollDelta::Lines(gpui::point(0.0, y));
        let pixels = |y: f32| gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(y)));
        assert_eq!(notches(&mut rest, &lines(3.0)), 1, "a notch is one step however many lines");
        assert_eq!(notches(&mut rest, &lines(-1.0)), -1);
        assert_eq!(notches(&mut rest, &lines(0.0)), 0);
        assert_eq!(notches(&mut rest, &pixels(-25.0)), 0);
        assert_eq!(notches(&mut rest, &pixels(-25.0)), 0);
        assert_eq!(notches(&mut rest, &pixels(-25.0)), -1, "75 px make one notch");
        assert_eq!(notches(&mut rest, &pixels(130.0)), 1, "-15 + 130 = 115: one notch, 55 left");
        assert_eq!(notches(&mut rest, &pixels(70.0)), 2, "55 + 70 = 125: two");
    }

    /// Ctrl + wheel zooms around the point under the pointer. The pointer is in
    /// window coordinates, the pane below a 36 px title bar, so the center of
    /// the second row's pane is 36 px lower in the window.
    #[test]
    fn the_zoom_point_is_measured_below_the_title_bar() {
        let rect = (0.0, 300.0, 800.0, 300.0);
        let center = gpui::point(px(400.0), px(36.0 + 450.0));
        assert_eq!(from_pane_center(center, rect, 36.0), (0.0, 0.0));
        assert_eq!(from_pane_center(gpui::point(px(500.0), px(450.0)), rect, 0.0), (100.0, 0.0), "full screen");
    }
}

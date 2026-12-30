//! The info panel beside a picture.

use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, div, px};

use crate::app::{Base, Rosier};
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::jobs;
use crate::pane::Pane;
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon};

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

/// What a comic says about itself, as the lines of the info panel it has.
fn comic_rows(comic: rosier_media::comic_info::ComicInfo) -> Vec<gpui::Div> {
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
pub(super) fn i18n_count(n: usize) -> String {
    tf("board.shown", &[("n", n.to_string())])
}

/// Lines of the info panel under a rule, if there are any.
fn own_rows(rows: Vec<gpui::Div>) -> Option<gpui::Div> {
    let rule = div().flex().flex_col().gap_1().pt_2().border_t_1().border_color(gpui::rgba(0xffffff1f));
    (!rows.is_empty()).then(|| rule.children(rows))
}

/// How wide the labels of the info panel are where the values are beside them.
const INFO_LABEL_W: f32 = 76.0;

/// The most lines of a comic's summary the info panel shows.
const SUMMARY_LINES: usize = 3;

impl crate::viewer::details::Details {
    /// `line` of the info panel, which a click copies as `text`. It lights up
    /// under the pointer, and says that it was copied for a moment. A prompt has
    /// the mark for it all the time, beside its heading.
    fn copied_by_click(&self, id: String, text: String, line: gpui::Div, cx: &Context<Rosier>) -> AnyElement {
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
                this.viewer.details.say_copied(id.clone(), text.clone(), cx);
            }))
            .into_any_element()
    }

    /// Has the line `id` of the info panel say that it was copied, for a moment
    /// and while it still reads `text`.
    fn say_copied(&mut self, id: String, text: String, cx: &mut Context<Rosier>) {
        let at = std::time::Instant::now();
        self.copied = Some((id, text, at));
        cx.notify();
        jobs::later(cx, crate::viewer::NOTE_TIME, move |this, cx| {
            if this.viewer.details.copied.take_if(|(_, _, last)| *last == at).is_some() {
                cx.notify();
            }
        });
    }

    /// The prompt an AI image generator wrote into the picture.
    ///
    /// It says the prompt and the negative prompt (a few lines of each, while a
    /// click copies all of it), the settings a line each, and which generator.
    fn generation_rows(&self, ix: usize, g: rosier_media::ai_meta::Generation, cx: &mut Context<Rosier>) -> AnyElement {
        let dim = gpui::rgba(0xffffff90);
        let text_block = |key: &'static str, text: String, lines: usize| {
            let shown = rosier_media::ai_meta::shown(&text);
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
                let line = div().text_xs().text_color(dim).line_clamp(2).child(rosier_media::ai_meta::shown(&rest));
                self.copied_by_click(format!("info-settings-{ix}"), all, line, cx)
            }))
            .into_any_element()
    }
}

impl crate::app::Base {
    /// The heading of the histogram, which opens and closes it.
    fn histogram_heading(&self, ix: usize, cx: &Context<Rosier>) -> impl IntoElement {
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
                this.base.settings.histogram ^= true;
                cx.notify();
            }))
    }
}

impl crate::viewer::details::Details {
    /// The info panel (I), on glass at the top right of a pane, with the file,
    /// its size and, of a picture, what the camera recorded. In full screen it
    /// is where the name is.
    pub(super) fn info_panel(
        &self,
        pane: &Pane,
        base: &Base,
        ix: usize,
        w: f32,
        cx: &mut Context<Rosier>,
    ) -> Option<AnyElement> {
        let i = pane.current().filter(|_| self.show_info)?;
        let e = base.lib.entries().get(i)?;
        let exif = pane.info.as_ref().filter(|(at, _)| *at == i).map_or_default(|(_, info)| info.clone());
        let name = e.path.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
        let folder = e.path.parent().map(rosier_media::media::shown);
        let (fw, fh) = pane.view.full;
        let size = if fw > 0 {
            format!("{fw} × {fh}  ·  {}", crate::i18n::human_size(e.size))
        } else {
            crate::i18n::human_size(e.size)
        };
        // Where the pane plays from and how far along (shown only here, so
        // nothing sits over the picture unasked).
        let source = match &pane.source {
            Some(crate::pane::PaneSource::Favorites) => t("side.favorites").to_string(),
            Some(crate::pane::PaneSource::Folder(p)) => crate::library::folder_title(p, base.lib.sources()),
            None => String::new(),
        };
        let place = if source.is_empty() {
            pane.pages(&base.lib).counter()
        } else {
            format!("{source}  ·  {}", pane.pages(&base.lib).counter())
        };
        let rows = [
            (t("info.camera"), exif.camera),
            (t("info.lens"), exif.lens),
            (t("info.exposure"), exif.exposure),
            (t("info.taken"), exif.taken),
            (t("info.canvas"), exif.canvas.map(|(w, h)| tf("info.reduced", &[("size", format!("{w} × {h}"))]))),
        ];
        // Panes along the top keep clear of the top bar.
        let top = if pane.view.rect.1 == 0.0 { 52.0 + theme::GUTTER } else { theme::GUTTER };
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
                .max_h(px((pane.view.rect.3 - top - theme::GUTTER).max(80.0)))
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.viewer.details.toggle_info(&this.viewer.panes, &this.base.lib, cx);
                                })),
                        ),
                )
                .child(div().text_xs().text_color(gpui::rgba(0xffffffc0)).child(place))
                .children(folder.map(|f| {
                    let line = div().text_xs().text_color(gpui::rgba(0xffffff90)).child(f);
                    self.copied_by_click(format!("info-path-{ix}"), rosier_media::media::shown(&e.path), line, cx)
                }))
                .child(div().text_xs().text_color(gpui::rgba(0xffffffc0)).child(size))
                // The same for every picture down to here, so that nothing moves
                // from one to the next. What only some have comes under it.
                .children(self.histogram_rows(pane, base, ix, cx))
                .children(own_rows(rows.into_iter().filter_map(|(label, v)| Some(info_row(label, v?))).collect()))
                .children(own_rows(exif.comic.into_iter().flat_map(comic_rows).collect()))
                .children(exif.generation.map(|g| self.generation_rows(ix, g, cx)))
                .into_any_element(),
        )
    }

    /// The histogram of the picture on screen, red, green and blue over each
    /// other, with how much of it is clipped and the switch for the clipping
    /// overlay (O). A click on its heading closes it. It has its place before it is
    /// worked out, so what is under it stays where it is.
    fn histogram_rows(&self, pane: &Pane, base: &Base, ix: usize, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        // A column of vertical scroll is not one picture (see refresh_tones),
        // and a file that could not be opened has none: the picture still
        // kept is the one before.
        if pane.pages(&base.lib).column().at().is_some() || pane.notes.error.is_some() {
            return None;
        }
        let frame = pane.screen.frame.as_ref()?;
        if pane.play.video.is_some() {
            return None;
        }
        let open = base.settings.histogram;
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
                let top = h.channels.iter().flat_map(|c| c[1..rosier_media::tones::BINS - 1].iter()).copied().max();
                let top = top.unwrap_or(0).max(1) as f32;
                let bw = f32::from(bounds.size.width) / rosier_media::tones::BINS as f32;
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
                        .child(base.histogram_heading(ix, cx))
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.viewer.details.toggle_clipping(&mut this.viewer.panes, cx);
                                })),
                        ),
                )
                .when(open, |d| {
                    d.child(div().h(px(56.0)).w_full().rounded_sm().bg(gpui::rgba(0x0000003a)).child(chart.size_full()))
                        .child(div().text_xs().text_color(gpui::rgba(0xffffffc0)).child(clipped))
                })
                .into_any_element(),
        )
    }
}

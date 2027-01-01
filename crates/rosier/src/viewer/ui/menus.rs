//! The menus above the player bar and below the top bar, for how the picture
//! fills the pane, the book layout, a video's speed, and the audio and subtitle
//! tracks.

use crate::library::Library;
use crate::prefs::Settings;
use crate::viewer::Viewer;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use crate::app::{PaneMenu, Rosier};
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::pane::{self, Pane};
use crate::theme;
use crate::ui::{DrawnAs as _, icon};
use rosier_media::mpv::{Track, TrackKind};

/// How wide the menu of a page of the filmstrip is.
pub(crate) const PAGE_MENU_W: f32 = 220.0;

impl crate::pane::View {
    /// The tallest a list over the pane's player bar gets before it scrolls.
    /// That is what the pane leaves room for, clear of the top bar in a pane
    /// along the top.
    fn list_max_h(&self) -> gpui::Pixels {
        let (_, y, _, h) = self.rect;
        let top = if y == 0.0 { 52.0 + theme::GUTTER } else { theme::GUTTER };
        px((h - 16.0 - theme::PILL_H - 8.0 - top).clamp(96.0, 320.0))
    }
}

impl Viewer {
    /// Turning, mirroring and black and white, at the foot of the fit menu. That stays
    /// open, as one may turn on.
    fn turn_rows(&self, lib: &Library, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
        let gray = self.panes.get(ix).is_some_and(|p| p.screen.gray.is_some());
        div()
            .mt_1()
            .pt_1()
            .border_t_1()
            .border_color(theme::line())
            .when(self.panes.pages(lib, ix).is_some_and(|p| p.turns_here()), |d| {
                d.child(
                    drawn_menu_row(format!("turn-{ix}").into(), Icon::Turn, "fit.turn", false)
                        .child(crate::ui::keycap("Ctrl"))
                        .child(crate::ui::keycap("R"))
                        .on_click(cx.listener(move |this, _, _, cx| this.marker().turn(ix, 1, cx))),
                )
                .child(
                    drawn_menu_row(format!("mirror-{ix}").into(), Icon::Mirror, "fit.mirror", false)
                        .child(crate::ui::keycap("Shift"))
                        .child(crate::ui::keycap("H"))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.marker().turn(ix, rosier_media::turn::MIRROR, cx)),
                        ),
                )
            })
            .child(
                drawn_menu_row(format!("gray-row-{ix}").into(), Icon::Gray, "fit.gray", gray)
                    .on_click(cx.listener(move |this, _, _, cx| this.viewer.toggle_gray(&this.base.lib, ix, cx))),
            )
            .into_any_element()
    }

    /// Whether small pictures are enlarged sharply, under the fit. The menu stays
    /// open, so one can go back and forth and look.
    fn sharp_row(&self, settings: &Settings, ix: usize, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        self.panes.get(ix).filter(|p| p.play.video.is_none())?;
        let pages = self.panes.get(ix).is_some_and(|p| p.reading.reads_pages());
        let on = if pages { settings.sharp_books } else { settings.sharp_photos };
        let row = drawn_menu_row(format!("sharp-{ix}").into(), Icon::FitSharp, "fit.sharp", on)
            .on_click(cx.listener(move |this, _, _, cx| this.base.toggle_sharp(pages, cx)));
        Some(div().mt_1().pt_1().border_t_1().border_color(theme::line()).child(row).into_any_element())
    }
}

impl crate::viewer::books::Books {
    /// The bookmarks of pane `ix`'s book, at the foot of the book menu.
    ///
    /// Each has its page's picture and number, a click to go there and × to
    /// take the bookmark away. Nothing while the book has none.
    fn bookmark_rows(
        &self,
        lib: &Library,
        pictures: &crate::pictures::Pictures,
        pane: &Pane,
        ix: usize,
        cx: &mut Context<Rosier>,
    ) -> Vec<AnyElement> {
        // Pages past the book's end (a shorter file under the same name)
        // are left out.
        let n = pane.reading.orig_count();
        let marks: Vec<usize> =
            pane.pages(lib).bookmarks().map_or_default(|m| m.iter().copied().filter(|&k| k < n).collect());
        if marks.is_empty() {
            return Vec::new();
        }
        let heading = div()
            .mt_1()
            .pt_1()
            .px_2()
            .pb_0p5()
            .border_t_1()
            .border_color(theme::line())
            .text_xs()
            .text_color(theme::text_faint())
            .child(t("tip.bookmarks"))
            .into_any_element();
        let number = |page: usize| pane.reading.number_of(page);
        let rows = marks.into_iter().map(|page| {
            let thumb = Self::thumb(pictures, lib, pane, page);
            crate::ui::menu_item(SharedString::from(format!("bookmark-{ix}-{page}")))
                .h(px(40.0))
                .text_color(theme::text_dim())
                .child(
                    div()
                        .size(px(32.0))
                        .flex_none()
                        .rounded(px(theme::R_SMALL))
                        .overflow_hidden()
                        .bg(theme::raised_hover())
                        .children(thumb.map(|img| gpui::img(img).size_full())),
                )
                .child(div().flex_grow_1().child(tf("bookmarks.page", &[("n", number(page).to_string())])))
                .child(
                    crate::ui::button(SharedString::from(format!("bookmark-remove-{ix}-{page}")))
                        .tooltip(crate::ui::tip(t("bookmarks.remove")))
                        .child(icon(Icon::Close, 14.0, theme::text_dim()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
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
                                .remove_bookmark(page, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.viewer.controls.close_menu();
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
                        .go_to_orig_page(page, cx);
                }))
                .into_any_element()
        });
        // Many bookmarks scroll within the menu instead of running off the
        // window.
        let list = div()
            .id(SharedString::from(format!("bookmark-list-{ix}")))
            .max_h(px(5.0 * 40.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element();
        vec![heading, list]
    }
}

/// One choice in a menu, with a check mark when it is the current one.
pub(crate) fn menu_row(id: SharedString, label: String, on: bool) -> gpui::Stateful<gpui::Div> {
    crate::ui::menu_item(id)
        .child(div().w(px(16.0)).flex_none().when(on, |d| d.child(icon(Icon::Check, 14.0, theme::accent()))))
        .child(
            div()
                .flex_grow_1()
                .min_w_0()
                .truncate()
                .text_color(if on { theme::text() } else { theme::text_dim() })
                .child(label),
        )
}

/// One choice in a menu of the top bar, with a drawing of what it does. That is colored
/// when it is chosen.
pub(crate) fn drawn_menu_row(id: SharedString, ic: Icon, label: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    let color = if on { theme::text() } else { theme::text_dim() };
    crate::ui::menu_item(id)
        .child(icon(ic, 16.0, if on { theme::accent() } else { theme::text_dim() }))
        .child(div().flex_grow_1().min_w_0().truncate().text_color(color).child(t(label)))
}

/// A track's name as the file gives it, by its title, its language, or both.
pub(crate) fn track_label(tr: &Track) -> String {
    let lang = tr.lang.as_deref().map(language_name);
    match (&tr.title, lang) {
        (Some(title), Some(lang)) => format!("{title} ({lang})"),
        (Some(title), None) => title.clone(),
        (None, Some(lang)) => lang,
        (None, None) => tf("tracks.n", &[("n", tr.id.to_string())]),
    }
}

/// A language tag (ISO 639-1 or -2, as files carry them) as the language calls
/// itself. Unknown tags stay as they are.
fn language_name(code: &str) -> String {
    let name = match code.to_ascii_lowercase().as_str() {
        "en" | "eng" => "English",
        "ja" | "jpn" => "日本語",
        "de" | "ger" | "deu" => "Deutsch",
        "es" | "spa" => "Español",
        "fr" | "fre" | "fra" => "Français",
        "it" | "ita" => "Italiano",
        "ko" | "kor" => "한국어",
        "pt" | "por" => "Português",
        "ru" | "rus" => "Русский",
        "zh" | "chi" | "zho" => "中文",
        "nl" | "dut" | "nld" => "Nederlands",
        "sv" | "swe" => "Svenska",
        "pl" | "pol" => "Polski",
        "tr" | "tur" => "Türkçe",
        "ar" | "ara" => "العربية",
        "hi" | "hin" => "हिन्दी",
        "th" | "tha" => "ไทย",
        "und" => return t("tracks.unknown").to_string(),
        _ => code,
    };
    name.to_string()
}

/// A menu by the bar it opens from, `w` wide. It closes when a press lands
/// outside it.
fn menu_panel(menu: PaneMenu, ix: usize, w: f32, cx: &mut Context<Rosier>) -> gpui::Stateful<gpui::Div> {
    let d = crate::ui::menu_surface().id((menu.id(), ix)).floats_as(|| menu.id().into()).occlude().absolute();
    // Opened from the top bar: hangs below it; from the player bar: above.
    let d = if menu.below_top_bar() {
        d.top(px(52.0)).right(px(0.0))
    } else {
        d.right(px(48.0)).bottom(px(theme::PILL_H + 8.0))
    };
    d.w(px(w)).p_1().flex().flex_col().on_mouse_down_out(cx.listener(move |this, ev, _, cx| {
        this.base.input.menu_closed_by(ev, menu.id());
        this.viewer.controls.close_menu_if(|at, open| (at, open) == (ix, menu));
        cx.notify();
    }))
}

/// The "…" menu of a narrow player bar. It has the controls the bar has no
/// room for, as they are in a wide bar, wrapped onto lines.
pub(crate) fn more_menu_el(ix: usize, w: f32, parts: Vec<AnyElement>, cx: &mut Context<Rosier>) -> AnyElement {
    menu_panel(PaneMenu::More, ix, w, cx)
        .right(px(0.0))
        .p_2()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(gpui::white())
        .children(parts)
        .into_any_element()
}

/// The fit menu, for how the picture fills the pane, one choice a line.
pub(crate) fn fit_menu_el(
    viewer: &Viewer,
    lib: &Library,
    settings: &Settings,
    ix: usize,
    cx: &mut Context<Rosier>,
) -> AnyElement {
    let Some(pane) = viewer.panes.get(ix) else { return div().into_any_element() };
    let current = pane.view.fit;
    menu_panel(PaneMenu::Fit, ix, 264.0, cx)
        .children(pane::Fit::ALL.into_iter().map(|f| {
            let (ic, label) = match f {
                pane::Fit::Contain => (Icon::FitWhole, "fit.contain"),
                pane::Fit::Cover => (Icon::FitFill, "fit.cover"),
                pane::Fit::Stretch => (Icon::FitStretch, "fit.stretch"),
                pane::Fit::Actual => (Icon::FitActual, "fit.actual"),
            };
            drawn_menu_row(format!("fit-{ix}-{}", f.key()).into(), ic, label, f == current)
                // 0 goes to actual size and back.
                .when(f == pane::Fit::Actual, |d| d.child(crate::ui::keycap("0")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.viewer
                        .sight_of(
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
                        .set_fit(f, cx);
                }))
        }))
        .children(viewer.sharp_row(settings, ix, cx))
        .child(viewer.turn_rows(lib, ix, cx))
        .into_any_element()
}

/// The book menu. It turns book view off (folders only), sets one page or
/// two, vertical scroll and which way the pages read, and moves the pairs,
/// crops margins and splits wide pages.
pub(crate) fn book_menu_el(
    viewer: &Viewer,
    lib: &Library,
    settings: &Settings,
    pictures: &crate::pictures::Pictures,
    ix: usize,
    cx: &mut Context<Rosier>,
) -> AnyElement {
    use rosier_media::book::Layout;
    let Some(pane) = viewer.panes.get(ix) else { return div().into_any_element() };
    let cur = pane.reading.layout;
    let first = Layout { rtl: settings.first_book.rtl, ..Layout::default() };
    let from = cur.unwrap_or(first);
    let mut rows: Vec<(Icon, &'static str, bool, Option<Layout>)> = Vec::new();
    if pane.reading.book.is_none() {
        rows.push((Icon::Image, "book.off", cur.is_none(), None));
    }
    rows.extend([
        // One page or two, and apart from that whether the pages scroll
        // one under another: two side by side in a column too.
        (Icon::PageOne, "book.single", cur.is_some_and(|l| !l.spread), Some(Layout { spread: false, ..from })),
        // Two pages from the first on, or a comic: its cover alone first.
        (
            Icon::PagePair,
            "book.spread",
            cur.is_some_and(|l| l.spread && !l.cover),
            Some(Layout { spread: true, cover: false, ..from }),
        ),
        (
            Icon::PageCover,
            "book.comic",
            cur.is_some_and(|l| l.spread && l.cover),
            Some(Layout { spread: true, cover: true, ..from }),
        ),
        (
            Icon::PageScroll,
            "book.vertical",
            cur.is_some_and(|l| l.vertical),
            Some(Layout { vertical: !from.vertical, ..from }),
        ),
        (Icon::PageRtl, "book.rtl", cur.is_some_and(|l| l.rtl), Some(Layout { rtl: true, ..from })),
        (Icon::PageLtr, "book.ltr", cur.is_some_and(|l| !l.rtl), Some(Layout { rtl: false, ..from })),
    ]);
    // A book's spread: its pairs moved by a page from the view on screen
    // (shown on while any page of it is set alone).
    let shift = (pane.reading.book.is_some() && cur.is_some_and(|l| l.spread)).then(|| {
        let on = viewer.panes[ix].pages(lib).shifted();
        drawn_menu_row(format!("book.shift-{ix}").into(), Icon::PageShift, "book.shift", on).on_click(cx.listener(
            move |this, _, _, cx| {
                this.viewer.controls.close_menu();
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
                    .shift_pages(cx);
            },
        ))
    });
    // Pages without their margins, in this book: not in vertical scroll,
    // where the pages keep their own shape.
    let crop = cur.is_some_and(|l| !l.vertical).then(|| {
        drawn_menu_row(
            format!("book.crop-{ix}").into(),
            Icon::PageCrop,
            "book.crop",
            viewer.books.crops(lib, &viewer.panes[ix]),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.viewer.controls.close_menu();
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
                .crop(cx);
        }))
    });
    // A book's wide pages as their two halves, in every book: not in
    // vertical scroll, where a wide page takes the column's width.
    let split = (pane.reading.book.is_some() && cur.is_some_and(|l| !l.vertical)).then(|| {
        drawn_menu_row(format!("book.split-{ix}").into(), Icon::PageHalves, "book.split", viewer.books.split_wide)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.viewer.controls.close_menu();
                this.viewer.toggle_split_wide(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    cx,
                );
            }))
    });
    menu_panel(PaneMenu::Book, ix, 220.0, cx)
        .children(rows.into_iter().map(|(ic, key, on, layout)| {
            drawn_menu_row(format!("{key}-{ix}").into(), ic, key, on).on_click(cx.listener(move |this, _, _, cx| {
                this.viewer.controls.close_menu();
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
                    .set_layout(layout, cx);
            }))
        }))
        .children(crop)
        .children(split)
        .children(shift)
        .children(viewer.books.bookmark_rows(lib, pictures, &viewer.panes[ix], ix, cx))
        .into_any_element()
}

/// The table of contents of pane `ix`'s book, above the page number that opens
/// it, in a pane `w` wide.
///
/// Each line has its first page's picture, its title and the page number, and
/// goes there. The chapter being read has a check.
pub(crate) fn contents_menu_el(
    viewer: &Viewer,
    lib: &Library,
    pictures: &crate::pictures::Pictures,
    ix: usize,
    w: f32,
    cx: &mut Context<Rosier>,
) -> AnyElement {
    let Some(book) = viewer.panes.get(ix).and_then(|p| p.reading.book.as_ref()) else {
        return div().into_any_element();
    };
    let at = viewer.panes.pages(lib, ix).and_then(|p| p.chapter_shown());
    let number = |page: usize| viewer.panes[ix].reading.number_of(page);
    let rows = book.contents().iter().enumerate().map(|(k, chapter)| {
        let on = at == Some(k);
        let page = chapter.page;
        div()
            .id(("chapter", k))
            .drawn_as(|| format!("chapter-{k}"))
            .h(px(44.0))
            .flex_none()
            .pl(px(6.0))
            .pr_2()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .rounded(px(theme::R_SMALL))
            .text_sm()
            .text_color(if on { theme::text() } else { theme::text_dim() })
            .cursor_pointer()
            .hover(|s| s.bg(theme::raised_hover()).text_color(theme::text()))
            .child(div().w(px(14.0)).flex_none().children(on.then(|| icon(Icon::Check, 14.0, theme::accent()))))
            .child(
                div()
                    .w(px(28.0))
                    .h(px(38.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::R_SMALL / 2.0))
                    .overflow_hidden()
                    .bg(theme::raised_hover())
                    .children(
                        crate::viewer::books::Books::thumb(pictures, lib, &viewer.panes[ix], page)
                            .map(|img| gpui::img(img).size_full().object_fit(gpui::ObjectFit::Cover)),
                    ),
            )
            // Only the title of a part of a chapter is set in, so the
            // pictures stay in one line.
            .child(
                div()
                    .flex_grow_1()
                    .min_w(px(0.0))
                    .pl(px(14.0 * chapter.depth as f32))
                    .truncate()
                    .child(SharedString::from(chapter.title.clone())),
            )
            .child(div().flex_none().text_color(theme::text_faint()).child(number(page).to_string()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.viewer.controls.close_menu();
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
                    .go_to_orig_page(page, cx);
            }))
    });
    let list = div()
        .id(("chapters", ix))
        .track_scroll(&viewer.books.contents_scroll)
        .max_h(viewer.panes[ix].view.list_max_h() - px(28.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .children(rows);
    menu_panel(PaneMenu::Contents, ix, (w - 32.0).min(330.0), cx)
        .right_auto()
        .left(px(96.0_f32.min((w - 32.0 - 330.0).max(0.0))))
        .child(div().px_2().pt_1().pb_1().text_xs().text_color(theme::text_faint()).child(t("tip.contents")))
        .child(list)
        .into_any_element()
}

/// The menu of a page of the filmstrip, for the caller to place. It has the
/// page skipped, or shown again.
pub(crate) fn page_menu_el(
    viewer: &Viewer,
    lib: &Library,
    ix: usize,
    cx: &mut Context<Rosier>,
) -> gpui::Stateful<gpui::Div> {
    let page = viewer.books.menu_page.0;
    let (label, mark) =
        if viewer.panes[ix].pages(lib).skips(page) { ("page.unskip", Icon::Eye) } else { ("page.skip", Icon::EyeOff) };
    let row = crate::ui::menu_item("page-skip")
        .drawn_as(|| "page-skip".into())
        .text_color(theme::text())
        .child(icon(mark, 15.0, theme::text_dim()))
        .child(div().flex_grow_1().min_w_0().truncate().child(t(label)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.viewer.controls.close_menu();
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
                .toggle_skip(page, cx);
        }));
    menu_panel(PaneMenu::Page, ix, PAGE_MENU_W, cx).right_auto().child(row)
}

/// The speeds a video plays at, above the controls.
pub(crate) fn speed_menu_el(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    let Some(pane) = viewer.panes.get(ix) else { return div().into_any_element() };
    let current = pane.play.speed;
    menu_panel(PaneMenu::Speed, ix, 120.0, cx)
        .max_h(viewer.panes[ix].view.list_max_h())
        .overflow_y_scroll()
        .children(pane::SPEEDS.into_iter().enumerate().map(|(k, s)| {
            menu_row(format!("speed-{ix}-{k}").into(), crate::i18n::times(s), s == current).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.viewer.controls.close_menu();
                    if let Some(p) = this.viewer.panes.get_mut(ix) {
                        p.play_mut().set_speed(s);
                    }
                    cx.notify();
                },
            ))
        }))
        .into_any_element()
}

/// The audio and subtitle list, above the controls.
pub(crate) fn track_menu_el(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    let Some(pane) = viewer.panes.get(ix) else { return div().into_any_element() };
    let tracks = &pane.play.tracks;
    let row = menu_row;
    let heading = |k: &'static str| div().px_2().pt_1().pb_0p5().text_xs().text_color(theme::text_faint()).child(t(k));
    let mut menu =
        menu_panel(PaneMenu::Tracks, ix, 240.0, cx).max_h(viewer.panes[ix].view.list_max_h()).overflow_y_scroll();
    let audio: Vec<&Track> = tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
    if audio.len() > 1 {
        menu = menu.child(heading("tracks.audio"));
        for t in audio {
            let id = t.id;
            menu = menu.child(row(format!("aid-{ix}-{id}").into(), track_label(t), t.selected).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.viewer
                        .film_of(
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
                        .set_track(TrackKind::Audio, Some(id), cx);
                },
            )));
        }
    }
    let subs: Vec<&Track> = tracks.iter().filter(|t| t.kind == TrackKind::Sub).collect();
    if !subs.is_empty() {
        let none_on = !subs.iter().any(|t| t.selected);
        menu = menu.child(heading("tracks.subs")).child(
            row(format!("sid-{ix}-off").into(), t("tracks.off").to_string(), none_on).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.viewer
                        .film_of(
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
                        .set_track(TrackKind::Sub, None, cx);
                },
            )),
        );
        for t in subs {
            let id = t.id;
            menu = menu.child(row(format!("sid-{ix}-{id}").into(), track_label(t), t.selected).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.viewer
                        .film_of(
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
                        .set_track(TrackKind::Sub, Some(id), cx);
                },
            )));
        }
    }
    menu.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64, lang: Option<&str>, title: Option<&str>) -> Track {
        Track {
            kind: TrackKind::Audio,
            id,
            lang: lang.map(String::from),
            title: title.map(String::from),
            selected: false,
        }
    }

    #[test]
    fn tracks_are_named_by_title_and_language() {
        assert_eq!(track_label(&track(1, Some("jpn"), None)), "日本語");
        assert_eq!(track_label(&track(2, Some("en"), Some("Commentary"))), "Commentary (English)");
        assert_eq!(track_label(&track(3, Some("xyz"), None)), "xyz");
        assert_eq!(track_label(&track(4, None, Some("Director"))), "Director");
    }

    /// Both the two-letter and the three-letter tags of a language give its
    /// own name, whatever the case.
    #[test]
    fn every_known_tag_names_its_language() {
        let tags: [(&[&str], &str); 18] = [
            (&["en", "eng"], "English"),
            (&["ja", "jpn"], "日本語"),
            (&["de", "ger", "deu"], "Deutsch"),
            (&["es", "spa"], "Español"),
            (&["fr", "fre", "fra"], "Français"),
            (&["it", "ita"], "Italiano"),
            (&["ko", "kor"], "한국어"),
            (&["pt", "por"], "Português"),
            (&["ru", "rus"], "Русский"),
            (&["zh", "chi", "zho"], "中文"),
            (&["nl", "dut", "nld"], "Nederlands"),
            (&["sv", "swe"], "Svenska"),
            (&["pl", "pol"], "Polski"),
            (&["tr", "tur"], "Türkçe"),
            (&["ar", "ara"], "العربية"),
            (&["hi", "hin"], "हिन्दी"),
            (&["th", "tha"], "ไทย"),
            (&["EN", "Eng"], "English"),
        ];
        for (codes, name) in tags {
            for c in codes {
                assert_eq!(language_name(c), name, "{c}");
            }
        }
        assert_eq!(language_name("und"), t("tracks.unknown"));
        assert_eq!(track_label(&track(5, None, None)), tf("tracks.n", &[("n", "5".to_string())]));
    }
}

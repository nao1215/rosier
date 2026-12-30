//! The About page, with the version, the copyright and the licenses of what
//! rosier is built from, which open in the settings themselves.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Div, Entity, ListAlignment, ListOffset, ListState, SharedString, div, img, list, prelude::*,
    px,
};

use super::{PAD, group, link_row, name_and_about};
use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{self, LANGS, t, tf, thousands};
use crate::jobs;
use crate::licenses::{Group, Licenses};
use crate::privacy::{Piece, policy};
use crate::search::{SearchEvent, SearchInput};
use crate::theme;
use crate::ui::{icon, identified};

pub(super) const REPO_URL: &str = "https://github.com/nao1215/rosier";
/// The copyright line, as in LICENSE.
const COPYRIGHT: &str = "© 2026 Naohiro CHIKAMATSU";
const LIBRARY_H: f32 = 42.0;
/// Rows this far past the edge are laid out, so they are there as they scroll
/// in.
const OVERDRAW: f32 = 400.0;

/// A line of the list of libraries.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    /// The heading of a group and how many are in it.
    Heading(Group, usize),
    /// A library by its place in `Licenses::libraries`, and whether it is the
    /// first and the last of its group.
    Library(usize, bool, bool),
    Nothing,
}

/// The licenses, read when they are opened.
pub(crate) struct LicenseList {
    pub(crate) all: Option<Arc<Licenses>>,
    pub(crate) search: Entity<SearchInput>,
    lines: Rc<Vec<Line>>,
    list: ListState,
    /// The library whose license is open.
    pub(crate) text: Option<LicenseText>,
}

pub(crate) struct LicenseText {
    pub(crate) name: SharedString,
    /// Its version and license.
    about: SharedString,
    pub(crate) lines: Rc<Vec<SharedString>>,
    list: ListState,
}

impl LicenseList {
    /// The list on screen, of the libraries or of a license's lines.
    pub(crate) fn list(&self) -> &ListState {
        self.text.as_ref().map_or(&self.list, |text| &text.list)
    }

    /// Scrolls what is on screen by `by` pixels, to an end when that is
    /// infinite.
    pub(super) fn scroll(&self, by: Option<f32>) {
        let list = self.list();
        match by {
            Some(by) if by.is_finite() => list.scroll_by(px(by)),
            Some(by) if by > 0.0 => list.scroll_to_end(),
            Some(_) => list.scroll_to(ListOffset::default()),
            None => {}
        }
    }

    /// Lists the libraries whose name has `words` in it, group by group.
    fn show(&mut self, words: &str) {
        let Some(all) = &self.all else { return };
        let found = all.named(words);
        let mut lines = Vec::new();
        for group in found.chunk_by(|&a, &b| all.libraries[a].group == all.libraries[b].group) {
            lines.push(Line::Heading(all.libraries[group[0]].group, group.len()));
            let last = group.len() - 1;
            lines.extend(group.iter().enumerate().map(|(k, &i)| Line::Library(i, k == 0, k == last)));
        }
        if lines.is_empty() {
            lines.push(Line::Nothing);
        }
        self.list = ListState::new(lines.len(), ListAlignment::Top, px(OVERDRAW)).measure_all();
        self.lines = Rc::new(lines);
    }

    /// The names listed now.
    #[cfg(test)]
    pub(crate) fn names(&self) -> Vec<String> {
        let all = self.all.as_ref().unwrap();
        let name = |line: &Line| match line {
            Line::Library(i, ..) => Some(all.libraries[*i].name.clone()),
            _ => None,
        };
        self.lines.iter().filter_map(name).collect()
    }
}

impl crate::shell::Shell {
    /// Opens the privacy policy over the About page.
    fn open_policy(&mut self, cx: &mut Context<Rosier>) {
        let Some(window) = &mut self.settings_window else { return };
        window.policy = true;
        window.scroll.set_offset(gpui::Point::default());
        cx.notify();
    }

    /// Opens the license of the `i`th library.
    fn open_license(&mut self, i: usize, cx: &mut Context<Rosier>) {
        let Some(licenses) = self.settings_window.as_mut().and_then(|w| w.licenses.as_mut()) else { return };
        let Some(all) = &licenses.all else { return };
        let Some(library) = all.libraries.get(i) else { return };
        let lines: Vec<SharedString> = all.lines(library).into_iter().map(Into::into).collect();
        let about = match library.version.as_str() {
            "" => library.license.clone(),
            version => format!("{version} · {}", library.license),
        };
        licenses.text = Some(LicenseText {
            name: library.name.clone().into(),
            about: about.into(),
            list: ListState::new(lines.len(), ListAlignment::Top, px(OVERDRAW)).measure_all(),
            lines: Rc::new(lines),
        });
        cx.notify();
    }
}

impl crate::shell::Shell {
    /// Opens the licenses over the About page. They are unpacked in the
    /// background.
    fn open_licenses(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        let back = base.window.focus().clone();
        let Some(window) = self.settings_window.as_mut().filter(|w| w.licenses.is_none()) else { return };
        let search = cx.new(|cx| SearchInput::new(t("licenses.search").into(), back, cx).in_dialog());
        cx.subscribe(&search, |this, search, ev, cx| match ev {
            SearchEvent::Changed => {
                let words = search.read(cx).text();
                if let Some(licenses) = this.shell.settings_window.as_mut().and_then(|w| w.licenses.as_mut()) {
                    licenses.show(&words);
                    cx.notify();
                }
            }
            SearchEvent::Leave => this.shell.settings_back(&mut this.base, cx),
            _ => {}
        })
        .detach();
        window.licenses = Some(LicenseList {
            all: None,
            search,
            lines: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(OVERDRAW)),
            text: None,
        });
        jobs::run(cx, async { Licenses::load() }, move |this, all, cx| {
            let Some(licenses) = this.shell.settings_window.as_mut().and_then(|w| w.licenses.as_mut()) else {
                return;
            };
            licenses.all = all.map(Arc::new);
            let words = licenses.search.read(cx).text();
            licenses.show(&words);
            cx.notify();
        });
        cx.notify();
    }
}

impl Rosier {
    pub(super) fn about_page(&self, cx: &mut Context<Self>) -> Div {
        // The icon says whether a row opens the browser or the next page.
        let row = |id, label, goes| {
            link_row(id).child(name_and_about(label, None)).child(icon(goes, 16.0, theme::text_faint()))
        };
        let rows = [
            row("about-source", t("about.source"), Icon::External)
                .on_click(cx.listener(|_, _, _, cx| cx.open_url(REPO_URL))),
            row("about-privacy", t("about.privacy"), Icon::Chevron)
                .on_click(cx.listener(|this, _, _, cx| this.shell.open_policy(cx))),
            row("about-licenses", t("about.licenses"), Icon::Chevron)
                .on_click(cx.listener(|this, _, _, cx| this.shell.open_licenses(&mut this.base, cx))),
        ];
        div()
            .child(
                div()
                    .pb(px(18.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(16.0))
                    .children(crate::ui::app_icon(128).map(|i| img(i).size(px(60.0)).flex_none()))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .line_height(px(25.0))
                                    .child(concat!("Rosier ", env!("CARGO_PKG_VERSION"))),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .line_height(px(18.0))
                                    .text_color(theme::text_faint())
                                    .child(format!("{COPYRIGHT} · {}", t("about.mit"))),
                            ),
                    ),
            )
            .child(group(rows.into()))
    }

    pub(super) fn render_policy(&self, cx: &mut Context<Self>) -> AnyElement {
        let pieces = policy(LANGS[i18n::current()].0).into_iter().map(|piece| match piece {
            Piece::Heading(text) => div().pt(px(10.0)).font_weight(gpui::FontWeight::MEDIUM).child(text),
            Piece::Text(text) => div().text_color(theme::text_dim()).child(text),
            Piece::Step(n, text) => div()
                .flex()
                .flex_row()
                .gap_2()
                .text_color(theme::text_dim())
                .child(div().flex_none().child(format!("{n}.")))
                .child(div().flex_1().min_w_0().child(text)),
        });
        let body = div().flex().flex_col().gap(px(8.0)).text_size(px(13.0)).line_height(px(21.0)).children(pieces);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.settings_header(t("about.privacy").into(), Some("policy-back"), cx))
            .child(self.shell.settings_scrolled(body, cx))
            .into_any_element()
    }

    pub(super) fn render_licenses(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(licenses) = self.shell.settings_window.as_ref().and_then(|w| w.licenses.as_ref()) else {
            return div().into_any_element();
        };
        let page = div().size_full().flex().flex_col();
        if let Some(text) = &licenses.text {
            let lines = text.lines.clone();
            let body = list(text.list.clone(), move |k, _, _| {
                div().px(px(14.0)).min_h(px(20.0)).child(lines.get(k).cloned().unwrap_or_default()).into_any_element()
            });
            return page
                .child(self.settings_header(text.name.clone(), Some("license-back"), cx).pb(px(6.0)))
                .child(
                    div().px(px(PAD)).pb(px(10.0)).text_xs().text_color(theme::text_faint()).child(text.about.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .mx(px(PAD))
                        .mb(px(PAD))
                        .py(px(12.0))
                        .rounded(px(theme::R_MENU))
                        .bg(theme::sunken())
                        .border_1()
                        .border_color(theme::line())
                        .text_xs()
                        .line_height(px(20.0))
                        .text_color(theme::text_dim())
                        .relative()
                        .child(body.size_full())
                        .child(self.shell.list_scrollbar(&text.list, cx).top(px(6.0)).bottom(px(6.0)).right(px(1.0))),
                )
                .into_any_element();
        }
        let (all, lines) = (licenses.all.clone(), licenses.lines.clone());
        let view = cx.entity().downgrade();
        let body = list(licenses.list.clone(), move |k, _, _| {
            let line = lines.get(k).cloned().unwrap_or(Line::Nothing);
            let library = |i: usize| all.as_ref().and_then(|all| all.libraries.get(i));
            let line = match line {
                Line::Heading(group, n) => {
                    let text = match group {
                        Group::Media => t("licenses.media").to_string(),
                        Group::Icons => t("licenses.icons").to_string(),
                        Group::Crate => tf("licenses.rust", &[("n", thousands(n))]),
                    };
                    super::heading(text).into_any_element()
                }
                Line::Library(i, first, last) => {
                    let Some(library) = library(i) else { return div().into_any_element() };
                    let view = view.clone();
                    identified(("license", i))
                        .h(px(LIBRARY_H))
                        .px(px(14.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .bg(theme::raised())
                        .border_color(theme::line())
                        .border_x_1()
                        .border_t_1()
                        .when(first, |d| d.rounded_t(px(theme::R_MENU)))
                        .when(last, |d| d.border_b_1().rounded_b(px(theme::R_MENU)))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::raised_hover()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .text_sm()
                                .child(div().min_w_0().truncate().child(library.name.clone()))
                                .child(faint(library.version.clone()).flex_none()),
                        )
                        .child(faint(library.license.clone()).max_w(gpui::relative(0.45)).truncate())
                        .child(icon(Icon::Chevron, 14.0, theme::text_faint()))
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.shell.open_license(i, cx));
                        })
                        .into_any_element()
                }
                Line::Nothing => {
                    div().pt_6().text_center().text_sm().child(faint(t("licenses.none").into())).into_any_element()
                }
            };
            div().px(px(PAD)).child(line).into_any_element()
        });
        page.child(self.settings_header(t("about.licenses").into(), Some("licenses-back"), cx))
            .child(div().px(px(PAD)).pb(px(4.0)).child(licenses.search.clone()))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .pb(px(PAD))
                    .child(body.size_full())
                    .child(self.shell.list_scrollbar(&licenses.list, cx).top_0().bottom(px(PAD)).right(px(5.0))),
            )
            .into_any_element()
    }
}

fn faint(text: String) -> Div {
    div().text_xs().text_color(theme::text_faint()).child(text)
}

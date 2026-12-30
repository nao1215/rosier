//! The Support page, with who develops rosier and where to support them. A row
//! opens the browser or the Store. rosier itself sends nothing.

use std::sync::Arc;

use gpui::{AnyElement, Context, RenderImage, div, img, linear_color_stop, linear_gradient, prelude::*, px};

use super::{PAD, R_INNER, group, link_row, name_and_about};
use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::pixels::Bgra;
use crate::render_images::{drop_images, to_render_image};
use crate::theme;
use crate::ui::icon;

const SPONSOR_URL: &str = "https://github.com/sponsors/nao1215";
/// Opens the Store on Windows, on the page to review rosier.
pub(crate) const STORE_REVIEW_URL: &str = "ms-windows-store://review/?ProductId=9mzhbm21ch39";
const MAINTAINER: &str = "nao1215";

/// The picture at the top, drawn twice as large as it shows.
const PICTURE: &[u8] = include_bytes!("../../assets/support.webp");
const PICTURE_SHAPE: (f32, f32) = (568.0, 262.0);
/// The maintainer's icon on GitHub.
const ICON: &[u8] = include_bytes!("../../assets/maintainer.webp");
/// Where on its height the picture starts to fade out, and where it is gone.
const FADE: (f32, f32) = (0.6, 0.99);
/// The width of the rows.
const ROWS_W: f32 = 420.0;

/// The color of GitHub Sponsors' heart.
const HEART: u32 = 0xdb61a2;
const STAR: u32 = 0xf5b83d;
const STORE: u32 = 0x58a6ff;

/// The pictures of the page. They are read as it opens and let go as it closes.
pub(crate) struct Support {
    pub(crate) pictures: Option<[Arc<RenderImage>; 2]>,
    pub(crate) loading: bool,
    /// Whether rosier came from the Microsoft Store.
    pub(crate) from_store: bool,
}

impl Support {
    pub(super) fn new() -> Self {
        Self { pictures: None, loading: false, from_store: crate::desktop::from_store() }
    }
}

/// A place to support rosier.
pub(crate) struct SupportRow {
    pub(crate) id: &'static str,
    icon: Icon,
    color: u32,
    label: &'static str,
    /// Whether one needs a GitHub account there.
    account: bool,
    pub(crate) url: &'static str,
}

/// The places to support rosier. A review can be written only by who got
/// rosier from the Store.
fn support_rows(from_store: bool) -> Vec<SupportRow> {
    let mut rows = vec![
        SupportRow {
            id: "support-sponsor",
            icon: Icon::HeartFill,
            color: HEART,
            label: "support.sponsor",
            account: true,
            url: SPONSOR_URL,
        },
        SupportRow {
            id: "support-star",
            icon: Icon::StarFill,
            color: STAR,
            label: "support.star",
            account: true,
            url: super::about::REPO_URL,
        },
    ];
    if from_store {
        rows.push(SupportRow {
            id: "support-review",
            icon: Icon::Store,
            color: STORE,
            label: "support.review",
            account: false,
            url: STORE_REVIEW_URL,
        });
    }
    rows
}

fn read(webp: &[u8]) -> Option<Bgra> {
    let picture = image::load_from_memory_with_format(webp, image::ImageFormat::WebP).ok()?.into_rgba8();
    Some(Bgra::from_rgba(picture.width(), picture.height(), picture.into_raw()))
}

/// Fades the lower part of `b` out, so it ends in the card under it, whatever
/// the card's color.
fn fade_out(b: &mut Bgra) {
    let (w, h) = (b.width as usize, b.height as f32);
    for (y, line) in b.pixels.chunks_exact_mut(w * 4).enumerate() {
        let gone = ((y as f32 / h - FADE.0) / (FADE.1 - FADE.0)).clamp(0.0, 1.0);
        for p in line.as_chunks_mut::<4>().0 {
            p[3] = ((1.0 - gone) * 255.0) as u8;
        }
    }
}

impl Rosier {
    /// Reads the pictures of the page in the background.
    pub(super) fn load_support(&mut self, cx: &mut Context<Self>) {
        let Some(support) = self.shell.settings_window.as_mut().map(|w| &mut w.support) else { return };
        if support.loading {
            return;
        }
        support.loading = true;
        cx.spawn(async move |this, cx| {
            let read = async {
                let mut picture = read(PICTURE)?;
                fade_out(&mut picture);
                Some([to_render_image(picture)?, to_render_image(read(ICON)?)?])
            };
            let pictures = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                let Some(window) = &mut this.shell.settings_window else { return };
                window.support.loading = false;
                if window.page == super::Page::Support {
                    window.support.pictures = pictures;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Lets the pictures of the page go.
    pub(super) fn leave_support(&mut self, cx: &mut Context<Self>) {
        if let Some(pictures) = self.shell.settings_window.as_mut().and_then(|w| w.support.pictures.take()) {
            drop_images(pictures.into(), cx);
        }
    }

    /// The page, `width` wide.
    pub(super) fn render_support(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(support) = self.shell.settings_window.as_ref().map(|w| &w.support) else {
            return div().into_any_element();
        };
        let [picture, maintainer] = support.pictures.clone().map_or([None, None], |p| p.map(Some));
        let height = width * PICTURE_SHAPE.1 / PICTURE_SHAPE.0;
        let rows = support_rows(support.from_store).into_iter().map(|row| {
            let account = row.account.then(|| t("support.account").into());
            let url = row.url;
            link_row(row.id)
                .child(icon(row.icon, 18.0, gpui::rgb(row.color)))
                .child(name_and_about(t(row.label), account))
                .child(icon(Icon::External, 16.0, theme::text_faint()))
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url)))
        });
        let people = div()
            .max_w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .child(
                div()
                    .size(px(58.0))
                    .flex_none()
                    .rounded_full()
                    .border_2()
                    .border_color(theme::photo_rim())
                    .children(maintainer.map(|i| img(i).size(px(54.0)).rounded_full())),
            )
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(17.0))
                            .line_height(px(25.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(tf("support.people", &[("name", MAINTAINER.into())])),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .line_height(px(20.0))
                            .text_color(theme::text_dim())
                            .child(t("support.thanks")),
                    ),
            );
        let top = div().relative().flex_none().h(px(height)).children(
            picture.map(|i| img(i).absolute().top_0().left_0().w(px(width)).h(px(height)).rounded_tr(px(R_INNER))),
        );
        // A little shade under the close button.
        let shade = div().absolute().top_0().left_0().w_full().h(px(height * 0.35)).rounded_tr(px(R_INNER)).bg(
            linear_gradient(
                180.0,
                linear_color_stop(gpui::rgba(0x00000033), 0.0),
                linear_color_stop(gpui::rgba(0x00000000), 1.0),
            ),
        );
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(
                self.settings_scroll().child(top.child(shade)).child(
                    div()
                        .pt(px(18.0))
                        .px(px(PAD))
                        .pb(px(PAD))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(18.0))
                        .child(people)
                        .child(group(rows.collect()).w_full().max_w(px(ROWS_W))),
                ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(18.0))
                    .right(px(20.0))
                    .child(self.settings_close(gpui::rgb(0xffffff), cx).hover(|s| s.bg(theme::scrim_light()))),
            )
            .into_any_element()
    }
}

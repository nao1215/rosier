//! The row under the tiles.

use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, div, px};

use super::tags::chosen_row;
use crate::app::Rosier;
use crate::assets::Icon;
use crate::browser::Browser;
use crate::i18n::{human_size, t, tf, thousands};
use crate::ingest::Ingest;
use crate::input::Input;
use crate::library::{Library, ListOf, Scope, SortBy, Subfolders};
use crate::names::Names;
use crate::pictures::Pictures;
use crate::prefs::Settings;
use crate::record::Record;
use crate::tagging::Tagging;
use crate::theme;
use crate::ui::{icon, segment, segmented};
use crate::viewer::Slider;
use crate::viewer::ui::controls::slider;

/// The message key naming a list's own order, the first of the sort buttons. It
/// is by path for folders, when added for favorites, stars for rated, and most
/// recent first for videos and books to continue.
fn own_order(scope: &Scope) -> &'static str {
    match scope {
        Scope::Favorites => "tool.sort.added",
        Scope::Rated => "tool.sort.stars",
        Scope::Continue => "tool.sort.recent",
        Scope::All
        | Scope::Boards
        | Scope::Scenes
        | Scope::Folder(_)
        | Scope::Unfinished
        | Scope::Hidden
        | Scope::Tag(_) => "tool.sort.path",
    }
}

/// The library from this wide on has the size of the tiles beside the actions on those chosen.
const CHOSEN_WITH_SIZE: f32 = 880.0;

/// What the sidebar and the notes say about a source's issue. It is here,
/// beside the sidebar, so that `library` keeps no UI strings.
impl crate::library::SourceIssue {
    /// The line under the folder in the sidebar.
    pub fn text(self) -> String {
        match self {
            Self::Missing => t("source.missing").to_string(),
            Self::Unreadable(n) => tf("source.unreadable", &[("n", n.to_string())]),
        }
    }

    /// The note shown when it first happens, naming the folder.
    pub fn note(self, name: String) -> String {
        match self {
            Self::Missing => tf("status.source_missing", &[("name", name)]),
            Self::Unreadable(n) => tf("status.source_unreadable", &[("name", name), ("n", n.to_string())]),
        }
    }
}

/// The sort orders. The one in use shows which way, ↓ descending, ↑ ascending.
fn sort_control(listing: &ListOf, cx: &mut Context<Rosier>) -> gpui::Div {
    let sorts = [
        (SortBy::Name, t(own_order(&listing.scope))),
        (SortBy::Taken, t("tool.sort.taken")),
        (SortBy::Date, t("tool.sort.date")),
        (SortBy::Size, t("tool.sort.size")),
    ];
    segmented().children(sorts.into_iter().map(|(s, label)| {
        let arrow = match listing.dir.filter(|_| listing.sort == s) {
            Some(crate::library::Dir::Desc) => " ↓",
            Some(crate::library::Dir::Asc) => " ↑",
            None => "",
        };
        segment(SharedString::from(format!("sort-{s:?}")), listing.sort == s)
            .h(px(20.0))
            .child(format!("{label}{arrow}"))
            .on_click(cx.listener(move |this, _, _, cx| {
                (this.browser.listing.sort, this.browser.listing.dir) =
                    crate::library::next_sort((this.browser.listing.sort, this.browser.listing.dir), s);
                this.browser.recompute_shown(
                    &this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &mut this.base.tagging,
                );
                cx.notify();
            }))
    }))
}

/// In a folder, whether its own files show alone or with its subfolders'.
fn subfolders_control(listing: &ListOf, cx: &mut Context<Rosier>) -> Option<gpui::Div> {
    matches!(listing.scope, Scope::Folder(_)).then(|| {
        segmented().children(
            [
                (Subfolders::Excluded, Icon::Folder, "tool.subfolders.off"),
                (Subfolders::Included, Icon::FolderTree, "tool.subfolders.on"),
            ]
            .into_iter()
            .map(|(choice, ic, tip)| {
                let on = listing.subfolders == choice;
                segment(SharedString::from(format!("subfolders-{choice:?}")), on)
                    .h(px(20.0))
                    .px_2()
                    .tooltip(crate::ui::tip(t(tip)))
                    .child(icon(ic, 14.0, if on { theme::text() } else { theme::text_faint() }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.browser.listing.subfolders != choice {
                            this.browser.list_subfolders(choice);
                            this.browser.recompute_shown(
                                &this.base.lib,
                                &this.base.settings,
                                &mut this.base.record,
                                &mut this.base.tagging,
                            );
                            cx.notify();
                        }
                    }))
            }),
        )
    })
}

/// Where we are, as a quiet breadcrumb: source / folder / subfolder.
/// A folder above the one shown opens on a click.
fn status_crumbs(scope: &Scope, lib: &Library, settings: &Settings, cx: &mut Context<Rosier>) -> gpui::Div {
    let names = Names { lib, settings };
    let crumbs: Vec<(String, Option<std::path::PathBuf>)> = match scope {
        Scope::All => vec![(t("side.all").into(), None)],
        Scope::Favorites => vec![(t("side.favorites").into(), None)],
        Scope::Unfinished => vec![(t("side.unfinished").into(), None)],
        Scope::Boards => vec![(t("side.boards").into(), None)],
        Scope::Scenes => vec![(t("side.scenes").into(), None)],
        Scope::Rated => vec![(t("side.rated").into(), None)],
        Scope::Continue => vec![(t("side.continue").into(), None)],
        Scope::Hidden => vec![(t("side.hidden_files").into(), None)],
        Scope::Tag(None) => vec![(t("side.tags").into(), None)],
        Scope::Tag(Some(name)) => vec![(name.clone(), None)],
        Scope::Folder(p) => {
            // By number, only those the sidebar numbers: one it leaves out,
            // as it holds nothing but the next, has none.
            let crumbs = crate::library::folder_crumbs(p, lib.sources()).into_iter();
            let crumbs = crumbs.filter(|(_, path)| path == p || !settings.hide_folder_names || names.numbered(path));
            crumbs.map(|(name, path)| (names.folder_alias(&path).unwrap_or(name), Some(path))).collect()
        }
    };
    let last = crumbs.len().saturating_sub(1);
    // The list's name keeps its room (up to 40% of the bar); the words
    // after it give way first.
    let mut title =
        div().flex().flex_row().items_center().gap_1().flex_none().max_w(gpui::relative(0.4)).overflow_hidden();
    for (k, (c, path)) in crumbs.into_iter().enumerate() {
        if k > 0 {
            title = title.child(icon(Icon::Chevron, 12.0, theme::text_faint()));
        }
        title = title.child(
            crate::ui::identified(("crumb", k))
                .truncate()
                .when(k == last, |d| d.text_color(theme::text()))
                .when(k != last, |d| d.text_color(theme::text_faint()))
                .when_some(path.filter(|_| k != last), |d, path| {
                    d.cursor_pointer()
                        .hover(|s| s.text_color(theme::text()))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_scope(Scope::Folder(path.clone()), cx)))
                })
                .child(c),
        );
    }
    title
}

impl crate::browser::tiles::Grid {
    /// Square tiles, or pictures in shape packed into rows.
    fn layout_control(&self, cx: &mut Context<Rosier>) -> gpui::Div {
        segmented().children(
            [(false, Icon::Grid, "tool.layout.square"), (true, Icon::Justified, "tool.layout.justified")]
                .into_iter()
                .map(|(justified, ic, tip)| {
                    let on = self.justified == justified;
                    segment(SharedString::from(if justified { "layout-justified" } else { "layout-square" }), on)
                        .h(px(20.0))
                        .px_2()
                        .tooltip(crate::ui::tip(t(tip)))
                        .child(icon(ic, 14.0, if on { theme::text() } else { theme::text_faint() }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.browser.grid.justified != justified {
                                this.browser.toggle_justified(cx);
                                this.queues().read_shapes(cx);
                            }
                        }))
                }),
        )
    }
}

impl Browser {
    /// The status bar's words after the list's name, with how many files there
    /// are, the selected one, and what is still going on.
    pub(crate) fn status_meta(
        &self,
        lib: &Library,
        settings: &Settings,
        record: &Record,
        ingest: &Ingest,
        pictures: &Pictures,
    ) -> Vec<String> {
        let mut meta =
            vec![crate::i18n::tn("grid.items", self.tiles.shown.len(), &[("n", thousands(self.tiles.shown.len()))])];
        if record.private().on() {
            meta.insert(0, t("status.private").into());
        }
        // The selected file, so the keys need no pointer to say what is
        // selected (the tile shows its name only on hover).
        if let Some(e) = self.tiles.selected.filter(|i| self.tiles.shown.contains(i)).and_then(|i| lib.entries().get(i))
        {
            let size = human_size(e.size);
            meta.push(
                Names { lib, settings }.file_name(e).map_or_else(|| size.clone(), |name| format!("{name} ({size})")),
            );
        }
        // Folders being read: added ones show up as they are found.
        if ingest.is_reading(record.reads_library()) && ingest.is_loaded() {
            meta.push(t("status.scanning").into());
        }
        if let Some(n) = ingest.prompts_left().filter(|&n| n > 0) {
            meta.push(tf("status.prompts", &[("n", crate::i18n::thousands(n))]));
        }
        if let Some(n) = ingest.sizes_left().filter(|_| self.listing.orientation != crate::library::Orientation::All) {
            meta.push(tf("status.shapes", &[("n", crate::i18n::thousands(n))]));
        }
        if pictures.grid().pending > 0 {
            meta.push(tf("status.thumbs", &[("n", pictures.grid().pending.to_string())]));
        }
        if !ingest.is_loaded() {
            meta.push(t("grid.loading").into());
        }
        // What the last rescan found (files added or gone while running),
        // or why reading the library failed.
        if let Some(note) = ingest.note() {
            meta.push(note.clone());
        }
        meta
    }
}

impl Browser {
    /// The slider of the tiles' size.
    fn tile_size_control(&mut self, cx: &mut Context<Rosier>) -> gpui::Div {
        let range = theme::TILE_MAX - theme::TILE_MIN;
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap_2()
            .child(icon(Icon::TilesSmall, 14.0, theme::text_faint()))
            .child(div().w(px(96.0)).child(slider(
                Slider::TileSize,
                f64::from((self.grid.tile_size - theme::TILE_MIN) / range),
                cx,
                move |this, f| {
                    this.browser.grid.size_tiles(theme::TILE_MIN + f as f32 * range);
                },
            )))
            .child(icon(Icon::TilesLarge, 16.0, theme::text_faint()))
    }

    /// The bottom bar. The sidebar toggle and where we are sit on the left,
    /// and the sort order and tile size on the right. While tiles are chosen it has what is
    /// done to them instead, so nothing above it moves.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(super) fn render_status(
        &mut self,
        lib: &Library,
        settings: &Settings,
        record: &Record,
        tagging: &Tagging,
        ingest: &Ingest,
        input: &Input,
        pictures: &Pictures,
        cx: &mut Context<Rosier>,
    ) -> AnyElement {
        let bar = div()
            .h(px(theme::STATUS_H + 4.0))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .pl_3()
            .pr(px(theme::GRID_PAD))
            .bg(theme::glass_fill())
            .border_t_1()
            .border_color(theme::line())
            .text_xs()
            .text_color(theme::text_dim());
        if let Some(chosen) = chosen_row(self, lib, settings, tagging, input, self.grid.width, cx) {
            // As much on each side of it keeps it in the middle.
            let side = || div().flex_1().min_w_0().flex().flex_row();
            let note = div().min_w_0().truncate().text_color(theme::text_faint()).children(ingest.note().cloned());
            let size = (self.grid.width >= CHOSEN_WITH_SIZE).then(|| self.tile_size_control(cx));
            return bar
                .child(side().child(note))
                .child(chosen)
                .child(side().justify_end().children(size))
                .into_any_element();
        }
        let files = !matches!(self.listing.scope, Scope::Boards | Scope::Scenes);
        let meta = if !files { Vec::new() } else { self.status_meta(lib, settings, record, ingest, pictures) };
        bar.child(status_crumbs(&self.listing.scope, lib, settings, cx))
            // A long file name gives way (cut with "…"), not the controls.
            .child(div().flex_shrink_1().min_w_0().truncate().text_color(theme::text_faint()).child(meta.join(" · ")))
            .child(div().flex_grow_1())
            // They are for files.
            .when(files, |d| {
                d.children(subfolders_control(&self.listing, cx))
                    .child(self.grid.layout_control(cx))
                    .child(sort_control(&self.listing, cx))
                    .child(self.tile_size_control(cx))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod own_order_tests {
    use super::*;

    #[test]
    fn each_list_names_its_own_order() {
        assert_eq!(own_order(&Scope::All), "tool.sort.path");
        assert_eq!(own_order(&Scope::Hidden), "tool.sort.path");
        assert_eq!(own_order(&Scope::Unfinished), "tool.sort.path");
        assert_eq!(own_order(&Scope::Favorites), "tool.sort.added");
        assert_eq!(own_order(&Scope::Rated), "tool.sort.stars");
        assert_eq!(own_order(&Scope::Continue), "tool.sort.recent");
    }
}

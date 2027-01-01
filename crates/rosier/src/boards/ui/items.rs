//! What lies on the board as it is drawn, with the buttons over it.

use super::*;

/// What notes of `color` are written with.
fn note_ink(color: u8) -> gpui::Rgba {
    if color == CLEAR { theme::text() } else { gpui::rgb(NOTE_INK) }
}

/// The text of a note that lies on the board. Without paper it has an edge the color of
/// the board, to be read on any picture.
pub(crate) fn note_says(text: &str, color: u8, zoom: f32) -> Div {
    let text = SharedString::from(text.to_owned());
    let d = div().relative().w_full();
    if color != CLEAR {
        return d.child(text);
    }
    let by = (1.4 * note_zoom(zoom)).max(0.8);
    let around = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)];
    d.children(around.map(|(x, y)| {
        div().absolute().left(px(x * by)).top(px(y * by)).w_full().text_color(theme::board()).child(text.clone())
    }))
    .child(div().relative().w_full().child(text))
}

/// The drawing on an empty board.
fn empty_picture(light: bool) -> Option<Arc<gpui::RenderImage>> {
    use std::sync::LazyLock;
    type Drawn = LazyLock<Option<Arc<gpui::RenderImage>>>;
    fn read(bytes: &[u8]) -> Option<Arc<gpui::RenderImage>> {
        let mut image = image::load_from_memory(bytes).ok()?.into_rgba8();
        // gpui takes the blue first.
        image.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(image)])))
    }
    static DARK: Drawn = LazyLock::new(|| read(include_bytes!("../../../assets/board/empty-dark.webp")));
    static LIGHT: Drawn = LazyLock::new(|| read(include_bytes!("../../../assets/board/empty-light.webp")));
    if light { LIGHT.clone() } else { DARK.clone() }
}

/// A sticky note of `color` at `r` of the window with `inside`.
pub(crate) fn sticky(r: Rect, color: u8, zoom: f32, inside: impl IntoElement) -> Div {
    let (clear, zoom) = (color == CLEAR, note_zoom(zoom));
    div()
        .absolute()
        .left(px(r.0))
        .top(px(r.1))
        .w(px(r.2))
        .h(px(r.3))
        .p(px(NOTE_PAD * zoom))
        .overflow_hidden()
        .when(!clear, |d| d.bg(gpui::rgb(NOTES[usize::from(color) % NOTES.len()])).shadow_md())
        .text_size(px(NOTE_TEXT * zoom))
        .line_height(px(NOTE_TEXT * 1.4 * zoom))
        .text_color(note_ink(color))
        .child(inside)
}

impl BoardView {
    /// The note that is written, over all others, and as tall as it takes.
    pub(super) fn written_note(&self, cx: &Context<Self>) -> Option<(Rect, Div)> {
        let b = &self.rosier.read(cx).boards;
        let Writing::Note(of, input) = self.writing.as_ref()? else { return None };
        let (r, color) = match *of {
            Note::There(id) => b.desk.board.item(id).map(|i| ((i.x, i.y, i.w, i.h), i.color))?,
            Note::New { at, color, .. } => (at, color),
        };
        let (view, (x, y, w, h)) = (b.desk.board.view, b.desk.board.view.on_screen(r));
        let h = h.max(input.read(cx).height() + 2.0 * NOTE_PAD * note_zoom(view.zoom));
        let text = crate::ui_note::note_text(input, note_ink(color), cx);
        let note = sticky((x, y, w, h), color, view.zoom, text);
        // Without paper it shows where it is as long as it is written. The edge takes no
        // room, or the text would wrap in another way than it does after.
        let paper = gpui::Rgba { a: 0.72, ..theme::board() };
        let note = note.when(color == CLEAR, |d| {
            d.bg(paper).child(div().absolute().inset_0().border_1().border_color(theme::line()))
        });
        let note = note
            .floats_as(|| "board-written".into())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        Some(((x, y, w, h), note))
    }

    /// The colors to choose from, under the note that is written or those picked, when
    /// nothing else is.
    pub(super) fn note_bar(&self, plane: (f32, f32), written: Option<Rect>, cx: &Context<Self>) -> Option<Div> {
        let b = &self.rosier.read(cx).boards;
        let notes: Vec<&Arc<Item>> = b.desk.board.items().iter().filter(|i| b.desk.picked.contains(&i.id)).collect();
        let only = !notes.is_empty() && notes.iter().all(|i| i.source.is_none());
        let picked = if only && !b.desk.notes_hidden { b.desk.board.bounds(Some(&b.desk.picked)) } else { None };
        let (x, y, _, h) = written.or_else(|| picked.map(|r| b.desk.board.view.on_screen(r)))?;
        if b.desk.board.locked || self.drag.is_some() || b.desk.looking.is_some() {
            return None;
        }
        let now = match self.writing {
            Some(Writing::Note(Note::New { color, .. }, _)) => Some(color),
            _ => notes.first().map(|i| i.color).filter(|c| notes.iter().all(|i| i.color == *c)),
        };
        let dot = |k: usize| {
            crate::ui::round_button(SharedString::from(format!("board-color-{k}")), 26.0)
                .border_2()
                .border_color(if now == Some(k as u8) {
                    theme::media_accent().into()
                } else {
                    gpui::transparent_black()
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| this.color_notes(k as u8, window, cx)))
                .map(|d| match NOTES.get(k) {
                    Some(&color) => d.child(div().size(px(18.0)).rounded_full().bg(gpui::rgb(color))),
                    None => d.tooltip(tip(t("board.clear"))).child(
                        div()
                            .size(px(18.0))
                            .rounded_full()
                            .border_1()
                            .border_color(theme::text_dim())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.0))
                            .line_height(px(11.0))
                            .text_color(theme::text())
                            .child("A"),
                    ),
                })
        };
        const WIDE: f32 = 238.0;
        let at = (x.clamp(4.0, (plane.0 - WIDE).max(4.0)), (y + h + 8.0).clamp(4.0, (plane.1 - 48.0).max(4.0)));
        Some(
            crate::ui::menu_surface()
                .absolute()
                .left(px(at.0))
                .top(px(at.1))
                .occlude()
                .capture_any_mouse_down(self.takes_keys(cx))
                .flex()
                .flex_row()
                .items_center()
                .gap_0p5()
                .p_1()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children((0..=NOTES.len()).map(dot))
                .when(written.is_none(), |d| {
                    d.child(div().w(px(1.0)).h(px(18.0)).mx_1().flex_none().bg(theme::line())).child(self.off_button(
                        "board-note-off",
                        26.0,
                        cx,
                    ))
                }),
        )
    }

    /// Item `i` where it lies.
    pub(super) fn item(&self, i: &Item, cx: &Context<Self>) -> Vec<AnyElement> {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let (x, y, w, h) = b.desk.board.view.on_screen((i.x, i.y, i.w, i.h));
        let id = i.id;
        let Some(source) = &i.source else {
            let written = matches!(&self.writing, Some(Writing::Note(Note::There(k), _)) if *k == i.id);
            if b.desk.notes_hidden || written {
                return Vec::new();
            }
            let note = sticky(
                (x, y, w, h),
                i.color,
                b.desk.board.view.zoom,
                note_says(&i.note, i.color, b.desk.board.view.zoom),
            );
            return vec![note.floats_as(move || format!("board-item-{id}")).into_any_element()];
        };
        let known = b.desk.pictures.get(&i.id);
        let shows = known.map_or(Shows::Nothing, |p| p.shows);
        // A file hidden from the library, or in a folder that is, leaves its place
        // blank.
        let hidden = b.desk.blank.contains(&id);
        let play = r.boards.plays.of(id).filter(|_| !hidden);
        let image = play
            .and_then(|p| p.frame.as_ref().map(|f| (f, p.turn)))
            .or(known.and_then(|p| p.image.as_ref().map(|f| (f, p.turn))));
        let inside = match image.filter(|_| !hidden) {
            // Turned just now, the image comes after.
            Some((image, turn)) => crate::ui::media(image, w, h, turn == i.turn, Some(0), i.gray).into_any_element(),
            None => self.blank(i, source, shows, hidden, (w, h), cx),
        };
        let mut out = vec![
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .bg(theme::raised())
                .shadow_md()
                .floats_as(move || format!("board-item-{id}"))
                .child(inside)
                .into_any_element(),
        ];
        if w > 60.0 && h > 40.0 && !hidden && r.boards.is_video_on_board(i) {
            out.extend(self.play_buttons(id, (x, y, w, h), cx));
        }
        if !hidden && w > 90.0 && h > 60.0 {
            out.extend(self.page_buttons(id, (x, y, w, h), cx));
        }
        out
    }

    /// Whether something in front of item `id` lies over a part of `r` of the window.
    fn covered(&self, id: u64, (x, y, w, h): Rect, cx: &App) -> bool {
        let b = &self.rosier.read(cx).boards;
        let ((l, t), (r, d)) = (b.desk.board.view.on_board((x, y)), b.desk.board.view.on_board((x + w, y + h)));
        b.desk.board.covered(id, (l, t, r - l, d - t), !b.desk.notes_hidden)
    }

    /// The buttons that turn the pages of book `id`, which lies at `r` of the window,
    /// under the pointer. The one at the side the book is read to goes on.
    fn page_buttons(&self, id: u64, (x, y, w, h): Rect, cx: &Context<Self>) -> Option<AnyElement> {
        let r = self.rosier.read(cx);
        let (px_, py) = self.pointer;
        let over = (x..x + w).contains(&px_) && (y..y + h).contains(&py) && self.awake.elapsed() < awake_for();
        if !over || r.boards.desk.board.locked || self.drag.is_some() {
            return None;
        }
        let (page, pages, rtl) = r.boards.board_book(&r.base.lib, &r.base.settings, id)?;
        if self.covered(id, (x + w / 2.0 - 60.0, y + h - 36.0, 120.0, 28.0), cx) {
            return None;
        }
        let turn = |name: &str, ic: Icon, on: bool| {
            crate::ui::round_button(SharedString::from(format!("{name}-{id}")), 26.0)
                .hover(|s| s.bg(theme::scrim()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.rosier.update(cx, |r, cx| {
                        r.boards.turn_page(
                            &r.base.lib,
                            &r.base.settings,
                            &mut r.base.ingest,
                            &r.base.record,
                            id,
                            on,
                            cx,
                        );
                    });
                }))
                .child(icon(ic, 13.0, gpui::white()))
        };
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y + h - 36.0))
                .w(px(w))
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .rounded_full()
                        .bg(theme::scrim_light())
                        .text_xs()
                        .text_color(gpui::white())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(turn("board-page-left", Icon::Prev, rtl))
                        .child(format!("{} / {pages}", page + 1))
                        .child(turn("board-page-right", Icon::Next, !rtl)),
                )
                .into_any_element(),
        )
    }

    /// The button that plays video `id`, which lies at `r` of the window. While it plays,
    /// those to pause it and for its sound show under the pointer.
    fn play_buttons(&self, id: u64, (x, y, w, h): Rect, cx: &Context<Self>) -> Vec<AnyElement> {
        let play = self.rosier.read(cx).boards.plays.of(id);
        // One that another picture lies over would take the press from that.
        let covered = |r: Rect| self.covered(id, r, cx);
        let round = |name: &str, side: f32, ic: Icon| {
            crate::ui::round_button(SharedString::from(format!("{name}-{id}")), side)
                .absolute()
                .bg(theme::scrim_light())
                .hover(|s| s.bg(theme::scrim()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(ic, side * 0.5, gpui::white()))
        };
        let toggle = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
            this.rosier.update(cx, |r, cx| r.boards.play_on_board(&r.base.lib, &r.base.ingest, id, cx));
        });
        let Some(play) = play.filter(|p| !p.paused) else {
            let side = (w.min(h) * 0.4).clamp(24.0, 52.0);
            if covered((x + (w - side) / 2.0, y + (h - side) / 2.0, side, side)) {
                return Vec::new();
            }
            return vec![
                round("board-play", side, Icon::Play)
                    .left(px(x + (w - side) / 2.0))
                    .top(px(y + (h - side) / 2.0))
                    .floats_as(move || format!("board-play-{id}"))
                    .on_click(toggle)
                    .into_any_element(),
            ];
        };
        let (px_, py) = self.pointer;
        let over = (x..x + w).contains(&px_) && (y..y + h).contains(&py) && self.awake.elapsed() < awake_for();
        if !over || covered((x + 8.0, y + h - 36.0, 64.0, 28.0)) {
            return Vec::new();
        }
        let sound = if play.muted { Icon::Mute } else { Icon::Volume };
        vec![
            round("board-play", 28.0, Icon::Pause)
                .left(px(x + 8.0))
                .top(px(y + h - 36.0))
                .floats_as(move || format!("board-play-{id}"))
                .on_click(toggle)
                .into_any_element(),
            round("board-sound", 28.0, sound)
                .left(px(x + 42.0))
                .top(px(y + h - 36.0))
                .floats_as(move || format!("board-sound-{id}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.rosier.update(cx, |r, cx| r.boards.plays.toggle_sound(id, cx));
                }))
                .into_any_element(),
        ]
    }

    /// The edge that says a tile dragged now can be let go of here, from where the drag
    /// begins on.
    pub(super) fn drop_hint(&self, cx: &App) -> Option<Div> {
        self.rosier.read(cx).boards.carried.dragged.as_ref()?;
        let edge = div().absolute().top_0().left_0().size_full();
        Some(edge.border_2().border_color(theme::media_accent()))
    }

    /// The frame of item `i` when it is picked. What lies over the item lies over that too.
    pub(super) fn frame(&self, i: &Item, cx: &App) -> Option<AnyElement> {
        let b = &self.rosier.read(cx).boards;
        if !b.desk.picked.contains(&i.id) || b.desk.looking.is_some() || i.source.is_none() && b.desk.notes_hidden {
            return None;
        }
        let (x, y, w, h) = b.desk.board.view.on_screen((i.x, i.y, i.w, i.h));
        let frame = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        Some(frame.border_2().border_color(theme::media_accent()).into_any_element())
    }

    /// The corners of the only item picked, which it is sized by. They are over all others.
    pub(super) fn corners(&self, cx: &App) -> Vec<Div> {
        let b = &self.rosier.read(cx).boards;
        let mut out = Vec::new();
        if b.desk.picked.len() > 1 || b.desk.board.locked || b.desk.looking.is_some() {
            return out;
        }
        for i in b.desk.board.items().iter().filter(|i| b.desk.picked.contains(&i.id)) {
            if i.source.is_none() && b.desk.notes_hidden {
                continue;
            }
            let (x, y, w, h) = b.desk.board.view.on_screen((i.x, i.y, i.w, i.h));
            out.extend(CORNERS.map(|c| {
                let at = (if c.right { x + w } else { x }, if c.bottom { y + h } else { y });
                div()
                    .absolute()
                    .left(px(at.0 - 6.0))
                    .top(px(at.1 - 6.0))
                    .size(px(12.0))
                    .rounded(px(3.0))
                    .bg(gpui::white())
                    .border_2()
                    .border_color(theme::media_accent())
            }));
        }
        out
    }

    /// The place of a picture that cannot be drawn, and what can be done about it.
    fn blank(
        &self,
        i: &Item,
        source: &Source,
        shows: Shows,
        hidden: bool,
        (w, h): (f32, f32),
        cx: &Context<Self>,
    ) -> AnyElement {
        let says = match shows {
            _ if hidden => {
                let r = self.rosier.read(cx);
                r.boards.kept_off_board(&r.base.lib, &r.base.ingest, source)
            }
            Shows::Missing => Some("board.missing"),
            Shows::Another => Some("board.another"),
            Shows::Broken => Some("board.unreadable"),
            Shows::Nothing | Shows::Picture => None,
        };
        let name = self.rosier.read(cx).base.names().file_name_of(&source.path);
        let base = div().absolute().top_0().left_0().w(px(w)).h(px(h)).overflow_hidden();
        let Some(says) = says.filter(|_| w > 90.0 && h > 50.0) else { return base.into_any_element() };
        let (id, path) = (i.id, source.path.clone());
        // They lie around the middle and below it. What is in front would not keep a press
        // from them.
        let (x, y, ..) = self.view(cx).on_screen((i.x, i.y, i.w, i.h));
        let buttons = (x + (w - 140.0).max(0.0) / 2.0, y + h / 2.0 - 13.0, w.min(140.0), (h / 2.0 + 13.0).min(75.0));
        let open = !self.rosier.read(cx).boards.desk.board.locked && !hidden && !self.covered(id, buttons, cx);
        let act = |name: &'static str, label: &'static str| {
            crate::ui::button(SharedString::from(format!("{name}-{id}")))
                .h(px(26.0))
                .bg(theme::raised_active())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(t(label))
        };
        base.flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .p_2()
            .text_xs()
            .text_color(theme::text_dim())
            .child(div().text_center().child(t(says)))
            .children(
                name.filter(|_| !hidden)
                    .map(|n| div().max_w_full().truncate().text_color(theme::text_faint()).child(n)),
            )
            .when(open && shows == Shows::Another, |d| {
                d.child(act("board-take", "board.take").on_click(cx.listener(move |this, _, _, cx| {
                    let of = (id, this.turn);
                    this.rosier.update(cx, |r, cx| {
                        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, of, &path, cx);
                    });
                })))
            })
            .when(open && matches!(shows, Shows::Missing | Shows::Another | Shows::Broken), |d| {
                d.child(
                    act("board-find", "board.find").on_click(cx.listener(move |this, _, _, cx| this.find_file(id, cx))),
                )
            })
            .into_any_element()
    }

    /// The board with nothing on it, which shows what can be done with one.
    pub(super) fn empty(&self, plane: (f32, f32)) -> Div {
        let light = theme::is_light();
        let w = (plane.0 - 60.0).min(860.0).min((plane.1 - 130.0) * 928.0 / 470.0).max(120.0);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            .children(empty_picture(light).map(|p| gpui::img(p).w(px(w)).h(px(w * 470.0 / 928.0))))
            .child(
                div().flex().flex_col().items_center().gap_1().child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::text())
                        .child(t("board.from-library")),
                ),
            )
    }

    /// One picture as large as the window.
    pub(super) fn closer(&self, id: u64, plane: (f32, f32), cx: &Context<Self>) -> Div {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let shown = b.desk.board.item(id).filter(|_| r.boards.can_look_at(&r.base.lib, &r.base.ingest, id)).map(|i| {
            let s = (plane.0 / i.w).min(plane.1 / i.h);
            let (w, h) = (i.w * s, i.h * s);
            let still = b.desk.pictures.get(&id).and_then(|p| p.image.as_ref());
            let image = r.boards.plays.of(id).and_then(|p| p.frame.as_ref()).or(still);
            div()
                .absolute()
                .left(px((plane.0 - w) / 2.0))
                .top(px((plane.1 - h) / 2.0))
                .w(px(w))
                .h(px(h))
                .children(image.map(|image| crate::ui::media(image, w, h, true, Some(0), i.gray)))
        });
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(theme::board())
            .floats_as(|| "board-closer".into())
            .children(shown)
            .child(
                crate::ui::menu_surface()
                    .absolute()
                    .bottom(px(12.0))
                    .left(px(12.0))
                    .occlude()
                    .capture_any_mouse_down(self.takes_keys(cx))
                    .flex()
                    .flex_row()
                    .items_center()
                    .p_1()
                    .child(self.tool(
                        "board-to-all",
                        Icon::Board,
                        ("board.back-to-all", "Esc"),
                        Some(false),
                        |this, _, cx| {
                            this.look_at(None, cx);
                        },
                        cx,
                    ))
                    .child(self.tool(
                        "board-prev",
                        Icon::Prev,
                        ("tip.prev", "←"),
                        Some(false),
                        |this, _, cx| this.look_on(false, cx),
                        cx,
                    ))
                    .child(self.tool(
                        "board-next",
                        Icon::Next,
                        ("tip.next", "→"),
                        Some(false),
                        |this, _, cx| this.look_on(true, cx),
                        cx,
                    ))
                    .when(r.boards.plays_on_board(&r.base.lib, &r.base.ingest, id), |d| {
                        let play = r.boards.plays.of(id);
                        let on = play.is_some_and(|p| !p.paused);
                        d.child(self.tool(
                            "board-closer-play",
                            if on { Icon::Pause } else { Icon::Play },
                            ("board.play", "Space"),
                            Some(false),
                            |this, _, cx| this.play_picked(cx),
                            cx,
                        ))
                        .when(on, |d| {
                            d.child(self.tool(
                                "board-closer-sound",
                                if play.is_some_and(|p| p.muted) { Icon::Mute } else { Icon::Volume },
                                ("board.sound", ""),
                                Some(false),
                                |this, _, cx| {
                                    if let Some(id) = this.rosier.read(cx).boards.desk.looking {
                                        this.rosier.update(cx, |r, cx| r.boards.plays.toggle_sound(id, cx));
                                    }
                                },
                                cx,
                            ))
                        })
                    }),
            )
    }
}

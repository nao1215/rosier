//! The bars of the board: its name and buttons at the top, what can be done with the
//! pictures picked, and the zoom.

use super::BAR;
use super::BoardView;
use super::Drag;
use super::SMALL_BOARD;
use super::Writing;
use crate::assets::Icon;
use crate::i18n::t;
use crate::pip;
use crate::search::SearchInput;
use crate::theme;
use crate::ui::DrawnAs as _;
use crate::ui::icon;
use crate::ui::tip;
use gpui::Context;
use gpui::Div;
use gpui::Entity;
use gpui::MouseButton;
use gpui::MouseDownEvent;
use gpui::SharedString;
use gpui::Stateful;
use gpui::Window;
use gpui::div;
use gpui::prelude::*;
use gpui::px;

/// The keys of the board.
const KEYS: &[crate::shell::help::Group] = &[
    (
        "help.view",
        &[
            (&["Enter"], "board.look"),
            (&["0"], "board.all"),
            (&["−", "+"], "help.zoom"),
            (&["Tab"], "tip.next"),
            (&["P"], "board.panes"),
            (&["Space"], "board.play"),
        ],
    ),
    (
        "help.choosing",
        &[(&["Ctrl", "Click"], "board.several"), (&["Ctrl", "A"], "board.pick-all"), (&["Esc"], "chosen.none")],
    ),
    (
        "help.arranging",
        &[
            (&["Ctrl", "V"], "board.paste"),
            (&["Delete"], "board.off"),
            (&["A"], "board.tidy"),
            (&["R"], "fit.turn"),
            (&["Shift", "H"], "fit.mirror"),
            (&["B"], "fit.gray"),
            (&["N"], "board.note"),
            (&["Shift", "N"], "board.notes-hide"),
            (&["Z"], "board.keep"),
            (&["Ctrl", "Z"], "board.undo"),
            (&["Ctrl", "Shift", "Z"], "board.redo"),
        ],
    ),
    WINDOW,
];

const WINDOW: crate::shell::help::Group = ("help.app", &[(&["T"], "board.above"), (&["Q"], "help.lock")]);

/// Those while one picture of it is looked at.
const LOOKING: &[crate::shell::help::Group] = &[
    ("help.view", &[(&["←", "→"], "help.prevnext"), (&["Space"], "board.play"), (&["Esc"], "board.back-to-all")]),
    WINDOW,
];

type Act = fn(&mut BoardView, &mut Window, &mut Context<BoardView>);

impl BoardView {
    /// A button of the bars. `on` is lit, and None cannot be pressed now.
    pub(super) fn tool(
        &self,
        id: &'static str,
        ic: Icon,
        (label, key): (&'static str, &str),
        on: Option<bool>,
        act: Act,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let color = if on == Some(true) { theme::accent() } else { theme::text_dim() };
        let key = if cfg!(target_os = "macos") { key.replace("Ctrl+", "⌘") } else { key.to_string() };
        let hint = if key.is_empty() { t(label).to_string() } else { format!("{} ({key})", t(label)) };
        crate::ui::identified(id)
            .size(px(30.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(theme::R_SMALL))
            .when(on == Some(true), |d| d.bg(theme::accent_soft()))
            .when(on.is_none(), |d| d.opacity(0.35))
            .when(on.is_some(), |d| {
                d.cursor_pointer().hover(|s| s.bg(theme::raised_hover())).on_click(cx.listener(
                    move |this, _, window, cx| {
                        // A press elsewhere keeps what was being written.
                        if !matches!(id, "board-done" | "board-cancel") {
                            this.finish_writing(true, cx);
                            window.focus(&this.focus, cx);
                        }
                        act(this, window, cx);
                    },
                ))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .tooltip(tip(hint))
            .child(icon(ic, 17.0, color))
    }

    /// The bar at the top, which moves the window.
    pub(super) fn bar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let b = &self.rosier.read(cx).boards;
        let open = !b.desk.board.locked;
        let can = |yes: bool| yes.then_some(false);
        let named = match &self.writing {
            Some(Writing::Name(input)) => self.writing_box(input, 200.0, cx).into_any_element(),
            _ => crate::ui::identified("board-name")
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(30.0))
                .px_2()
                .max_w(px(260.0))
                .rounded(px(theme::R_SMALL))
                .cursor_pointer()
                .hover(|s| s.bg(theme::raised_hover()))
                // The board is moved by it too, once the pointer goes on.
                .when(!self.docked, |d| {
                    d.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                            this.name_held = Some(ev.position);
                            cx.stop_propagation();
                        }),
                    )
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    // What is done to the board from there comes after what was written.
                    this.finish_writing(true, cx);
                    this.menu = !this.menu;
                    if this.menu {
                        this.rosier.update(cx, |r, cx| {
                            r.boards.read_tiny_boards(&r.base.lib, &r.base.settings, &r.base.home, cx);
                        });
                    }
                    cx.notify();
                }))
                .child(div().text_sm().text_color(theme::text()).truncate().child(b.desk.name.clone()))
                .child(
                    icon(Icon::Chevron, 11.0, theme::text_faint())
                        .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.25))),
                )
                .into_any_element(),
        };
        let mac = cfg!(target_os = "macos") && !self.docked;
        let lit = !b.stand.unpinned && pip::can_be_above(cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(BAR))
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
            .pl(px(if mac { 78.0 } else { 6.0 }))
            .pr(px(6.0))
            .bg(theme::menu_fill())
            .border_b_1()
            .border_color(theme::line())
            .when(self.docked, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.name_is_written(cx);
                        if this.may_hold(MouseButton::Left, cx) {
                            this.drag = Some(Drag::Out);
                        }
                    }),
                )
            })
            .when(!self.docked, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        this.name_is_written(cx);
                        this.held_at = Some(ev.position);
                        crate::ui::move_window(window);
                    }),
                )
                // On Windows the system moves it by this.
                .window_control_area(gpui::WindowControlArea::Drag)
            })
            .child(named)
            .child(div().flex_1().min_w_0())
            .child(self.tool(
                "board-undo",
                Icon::Undo,
                ("board.undo", "Ctrl+Z"),
                can(b.desk.board.can_undo()),
                |this, _, cx| {
                    this.on_board(|b| b.desk.board.undo(), cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-redo",
                Icon::Redo,
                ("board.redo", "Ctrl+Shift+Z"),
                can(b.desk.board.can_redo()),
                |this, _, cx| {
                    this.on_board(|b| b.desk.board.redo(), cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-note",
                Icon::Note,
                ("board.note", "N"),
                can(open && b.desk.picked.len() < 2),
                |this, w, cx| {
                    this.note(w, cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-notes",
                if b.desk.notes_hidden { Icon::EyeOff } else { Icon::Eye },
                (if b.desk.notes_hidden { "board.notes-show" } else { "board.notes-hide" }, "Shift+N"),
                Some(b.desk.notes_hidden),
                |this, _, cx| {
                    this.rosier.update(cx, |r, cx| r.boards.desk.toggle_notes(cx));
                },
                cx,
            ))
            .child(self.tool(
                "board-lock",
                if open { Icon::LockOpen } else { Icon::Lock },
                ("board.keep", "Z"),
                Some(!open),
                |this, _, cx| this.padlock(cx),
                cx,
            ))
            .when(!self.docked, |d| {
                d.child(self.tool(
                    "board-pin",
                    Icon::Pin,
                    ("board.above", "T"),
                    Some(lit),
                    |this, w, cx| this.pin(w, cx),
                    cx,
                ))
            })
            .child(self.tool(
                "board-help",
                Icon::Help,
                ("help.title", "?"),
                Some(self.help),
                |this, _, cx| {
                    this.help = !this.help;
                    cx.notify();
                },
                cx,
            ))
            .child(self.tool(
                "board-apart",
                if self.docked { Icon::External } else { Icon::Attach },
                (if self.docked { "board.apart" } else { "board.attach" }, ""),
                Some(false),
                |this, _, cx| {
                    let apart = this.docked;
                    this.rosier.update(cx, |r, cx| r.set_board_apart(apart, cx));
                },
                cx,
            ))
            .when(self.docked || !mac && crate::ui::own_titlebar(window), |d| {
                d.child(self.tool(
                    "board-close",
                    Icon::Close,
                    ("board.close", ""),
                    Some(false),
                    |this, window, cx| {
                        if this.docked {
                            this.rosier.update(cx, |r, cx| {
                                r.boards.close_dock(&mut r.base.window, &mut r.base.ingest, &r.base.record, cx);
                            });
                        } else {
                            window.remove_window();
                        }
                    },
                    cx,
                ))
            })
    }

    /// Keeps the name that is written in the bar, as that is pressed beside it.
    fn name_is_written(&mut self, cx: &mut Context<Self>) {
        if matches!(self.writing, Some(Writing::Name(_))) {
            self.finish_writing(true, cx);
        }
    }

    /// The boards to choose from, under the name.
    pub(super) fn name_menu(&self, room: f32, cx: &Context<Self>) -> Stateful<Div> {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let small = |of: i64| {
            let tiny = b.gallery.tiny.get(&of).into_iter().flatten().map(|t| {
                let ((x, y, w, h), side) = (t.at, SMALL_BOARD - 4.0);
                let (w, h) = ((w * side).max(2.0), (h * side).max(2.0));
                div()
                    .absolute()
                    .left(px(2.0 + x * side))
                    .top(px(2.0 + y * side))
                    .w(px(w))
                    .h(px(h))
                    .bg(theme::raised_active())
                    .children(
                        t.image
                            .as_ref()
                            .filter(|_| !r.boards.hidden_on_board(&r.base.lib, &r.base.ingest, &t.source))
                            .map(|image| crate::ui::media(image, w, h, true, Some(0), t.gray)),
                    )
            });
            div()
                .relative()
                .flex_none()
                .size(px(SMALL_BOARD))
                .rounded(px(theme::R_BADGE))
                .overflow_hidden()
                .bg(theme::board())
                .children(tiny)
        };
        let row = |id: SharedString, label: SharedString, ic: Option<Icon>, on: bool| {
            crate::ui::identified(id)
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .min_h(px(32.0))
                .px_2()
                .rounded(px(theme::R_SMALL))
                .cursor_pointer()
                .text_sm()
                .text_color(theme::text())
                .when(on, |d| d.bg(theme::raised_active()))
                .hover(|s| s.bg(theme::raised_hover()))
                .children(ic.map(|ic| icon(ic, 15.0, theme::text_dim())))
                .when(!label.is_empty(), |d| d.child(div().truncate().child(label)))
        };
        let boards = b.shelf.list.iter().map(|of| {
            let id = of.id;
            let name = of.name.clone();
            let row = row(format!("board-of-{id}").into(), "".into(), None, b.desk.id() == Some(id)).py_1();
            row.child(small(id)).child(div().truncate().child(name)).on_click(cx.listener(move |this, _, _, cx| {
                this.menu = false;
                this.rosier.update(cx, |r, cx| {
                    if let Some(on) = r.base.settings.features().boards() {
                        r.boards.open_board(on, &mut r.base.ingest, &r.base.record, &r.base.home, id, cx);
                    }
                });
            }))
        });
        let act = |id: &'static str, label: &'static str, ic: Icon, act: Act| {
            row(id.into(), t(label).into(), Some(ic), false).on_click(cx.listener(move |this, _, window, cx| {
                this.menu = false;
                act(this, window, cx);
                cx.notify();
            }))
        };
        crate::ui::menu_surface()
            .id("board-menu")
            .occlude()
            .capture_any_mouse_down(self.takes_keys(cx))
            .absolute()
            .top(px(BAR + 4.0))
            .left(px(8.0))
            .w(px(240.0))
            .max_h(px(room.min(420.0)))
            .overflow_y_scroll()
            .p_1()
            .flex()
            .flex_col()
            .when(!b.private(), |d| {
                d.children(boards)
                    .child(div().my_1().h(px(1.0)).flex_none().bg(theme::line()))
                    .child(act("board-new", "board.new", Icon::Plus, |this, _, cx| {
                        this.rosier.update(cx, |r, cx| {
                            r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx);
                        });
                    }))
                    .child(act("board-rename", "board.rename", Icon::Note, |this, w, cx| {
                        this.write_name(w, cx);
                    }))
            })
            .when(b.folder().is_some_and(|dir| dir.is_dir()), |d| {
                d.child(act("board-folder", "board.folder", Icon::Folder, |this, _, cx| {
                    if let Some(dir) = this.rosier.read(cx).boards.folder() {
                        cx.open_with_system(&dir);
                    }
                }))
            })
            .when(!b.desk.board.locked && !b.desk.board.items().is_empty(), |d| {
                d.child(act("board-empty", "board.empty", Icon::Close, |this, _, cx| {
                    this.on_board(|b| b.desk.board.empty(), cx);
                }))
            })
            .when(!b.private() && !b.desk.board.locked, |d| {
                d.child(act("board-delete", "board.delete", Icon::Close, |this, _, cx| {
                    this.rosier.update(cx, |r, cx| {
                        r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx);
                    });
                }))
            })
    }

    /// What can be done with the picked pictures.
    pub(super) fn picked_bar(&self, cx: &Context<Self>) -> Option<Div> {
        let r = self.rosier.read(cx);
        let b = &r.boards;
        let pictures = b.desk.picked_count();
        // Notes have their own (`note_bar`).
        if pictures == 0 || b.desk.looking.is_some() {
            return None;
        }
        let open = !b.desk.board.locked;
        let can = |yes: bool| yes.then_some(false);
        let line = || div().w(px(1.0)).h(px(18.0)).mx_1().flex_none().bg(theme::line());
        let named = |id: &'static str, label: &'static str| {
            crate::ui::primary_button(id, t(label))
                .h(px(30.0))
                .px_3()
                .text_sm()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        Some(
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
                // One is looked at larger, and more are looked at beside each other.
                .when(pictures == 1, |d| {
                    d.child(named("board-look", "board.look").on_click(cx.listener(|this, _, _, cx| {
                        let picked = this.rosier.read(cx).boards.desk.picked_pictures();
                        this.look_at(picked.first().copied(), cx);
                    })))
                })
                .when(pictures > 1, |d| {
                    d.child(
                        named("board-panes", "board.panes")
                            .on_click(cx.listener(|this, _, _, cx| this.open_in_panes(cx))),
                    )
                })
                .child(line())
                .when(pictures == 1, |d| {
                    d.child(self.tool(
                        "board-in-library",
                        Icon::Library,
                        ("board.in-library", ""),
                        can(r.board_tile().is_some()),
                        |this, _, cx| {
                            this.rosier.update(cx, |r, cx| r.board_in_library(cx));
                        },
                        cx,
                    ))
                })
                .when(pictures > 1, |d| {
                    d.child(self.tool(
                        "board-tidy-picked",
                        Icon::Tidy,
                        ("board.tidy", "A"),
                        can(open),
                        |this, w, cx| this.tidy(w, cx),
                        cx,
                    ))
                })
                .map(|d| {
                    let gray = b.desk.board.is_gray(&b.desk.picked);
                    d.child(self.tool(
                        "board-turn",
                        Icon::Turn,
                        ("fit.turn", "R"),
                        can(open),
                        |this, _, cx| this.turn(1, cx),
                        cx,
                    ))
                    .child(self.tool(
                        "board-mirror",
                        Icon::Mirror,
                        ("fit.mirror", "Shift+H"),
                        can(open),
                        |this, _, cx| this.turn(rosier_media::turn::MIRROR, cx),
                        cx,
                    ))
                    .child(self.tool(
                        "board-gray",
                        Icon::Gray,
                        ("fit.gray", "B"),
                        open.then_some(gray),
                        |this, _, cx| this.toggle_gray(cx),
                        cx,
                    ))
                })
                .when(open, |d| {
                    d.child(
                        div()
                            .relative()
                            .child(self.tool(
                                "board-more",
                                Icon::More,
                                ("tip.more", ""),
                                Some(self.more),
                                |this, _, cx| {
                                    this.more = !this.more;
                                    cx.notify();
                                },
                                cx,
                            ))
                            .children(self.more.then(|| self.more_menu(cx))),
                    )
                })
                .when(open, |d| d.child(line()).child(self.off_button("board-off", 30.0, cx))),
        )
    }

    /// Tidies up the whole board, where the bar of the picked ones would be.
    pub(super) fn tidy_bar(&self, cx: &Context<Self>) -> Option<Div> {
        let b = &self.rosier.read(cx).boards;
        let several = b.desk.board.items().iter().filter(|i| i.source.is_some()).nth(1).is_some();
        if !several || !b.desk.picked.is_empty() || b.desk.board.locked || b.desk.looking.is_some() {
            return None;
        }
        let all = crate::ui::button("board-tidy-all")
            .h(px(30.0))
            .px_2()
            .text_sm()
            .tooltip(tip(format!("{} (A)", t("board.tidy"))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| {
                this.finish_writing(true, cx);
                window.focus(&this.focus, cx);
                this.tidy(window, cx);
            }))
            .child(icon(Icon::Tidy, 17.0, theme::text_dim()))
            .child(t("board.tidy"));
        Some(
            crate::ui::menu_surface()
                .absolute()
                .bottom(px(12.0))
                .left(px(12.0))
                .occlude()
                .capture_any_mouse_down(self.takes_keys(cx))
                .p_1()
                .child(all),
        )
    }

    /// Takes what is picked off the board, in a bar that is `h` high inside.
    pub(super) fn off_button(&self, id: &'static str, h: f32, cx: &Context<Self>) -> Stateful<Div> {
        crate::ui::button(id)
            .h(px(h))
            .px_2()
            .text_sm()
            .tooltip(tip(format!("{} (Delete)", t("board.off"))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| this.take_off(cx)))
            .child(t("board.off-short"))
    }

    /// What is seldom needed of the bar at the bottom, over its "…" button.
    fn more_menu(&self, cx: &Context<Self>) -> Stateful<Div> {
        let row = |id: &'static str, ic: Icon, label: &'static str, front: bool| {
            crate::viewer::ui::menus::drawn_menu_row(id.into(), ic, label, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.more = false;
                    this.on_board(|b| b.desk.board.restack(&b.desk.picked, front), cx);
                    cx.notify();
                },
            ))
        };
        crate::ui::menu_surface()
            .id("board-more-menu")
            .floats_as(|| "board-more-menu".into())
            .absolute()
            .bottom(px(40.0))
            .left(px(-60.0))
            .w(px(190.0))
            .p_1()
            .occlude()
            .capture_any_mouse_down(self.takes_keys(cx))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(row("board-front", Icon::ToFront, "board.front", true))
            .child(row("board-back", Icon::ToBack, "board.back", false))
    }

    pub(super) fn zoom_bar(&self, cx: &Context<Self>) -> Div {
        let zoom = self.view(cx).zoom;
        crate::ui::menu_surface()
            .absolute()
            .bottom(px(12.0))
            .right(px(12.0))
            .occlude()
            .capture_any_mouse_down(self.takes_keys(cx))
            .flex()
            .flex_row()
            .items_center()
            .p_1()
            .child(self.tool(
                "board-minus",
                Icon::Minus,
                ("board.smaller", "−"),
                Some(false),
                |this, w, cx| {
                    let p = this.plane(w);
                    this.zoom(0.8, (p.0 / 2.0, p.1 / 2.0), cx);
                },
                cx,
            ))
            .child(
                div()
                    .w(px(44.0))
                    .text_xs()
                    .text_center()
                    .text_color(theme::text_dim())
                    .child(format!("{:.0}%", zoom * 100.0)),
            )
            .child(self.tool(
                "board-plus",
                Icon::Plus,
                ("board.larger", "+"),
                Some(false),
                |this, w, cx| {
                    let p = this.plane(w);
                    this.zoom(1.25, (p.0 / 2.0, p.1 / 2.0), cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-all",
                Icon::Fit,
                ("board.all", "0"),
                Some(false),
                |this, w, cx| this.show_all(w, cx),
                cx,
            ))
    }

    /// The box for `input`, with the buttons that a pen has in place of Enter and Esc.
    fn writing_box(&self, input: &Entity<SearchInput>, w: f32, cx: &Context<Self>) -> Div {
        crate::ui::menu_surface()
            .occlude()
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
            .p_1()
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.leaves_name = false))
            // Its edge is still the box.
            .on_mouse_down(MouseButton::Left, {
                let input = input.clone();
                move |_, window, cx| {
                    input.update(cx, |input, cx| input.focus(window, cx));
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .floats_as(|| "board-name-box".into())
            .child(div().w(px(w)).child(input.clone()))
            .child(self.tool(
                "board-done",
                Icon::Check,
                ("board.done", "Enter"),
                Some(false),
                |this, w, cx| {
                    this.finish_writing(true, cx);
                    w.focus(&this.focus, cx);
                },
                cx,
            ))
            .child(self.tool(
                "board-cancel",
                Icon::Close,
                ("board.cancel", "Esc"),
                Some(false),
                |this, w, cx| {
                    this.finish_writing(false, cx);
                    w.focus(&this.focus, cx);
                },
                cx,
            ))
    }

    pub(super) fn help_card(&self, wide: f32, cx: &Context<Self>) -> Stateful<Div> {
        let looking = self.rosier.read(cx).boards.desk.looking.is_some();
        let mut keys = crate::shell::help::named(if looking { LOOKING } else { KEYS });
        if self.docked {
            // It stays above others only in a window of its own.
            keys.iter_mut().for_each(|(_, rows)| rows.retain(|row| row.1 != "board.above"));
        }
        crate::ui::modal_backdrop("board-help-back")
            .p_2()
            .overflow_hidden()
            .capture_any_mouse_down(self.takes_keys(cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.help = false;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                crate::ui::menu_surface()
                    .id("board-keys")
                    .p_5()
                    .max_w_full()
                    .max_h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.help_scroll)
                    .child(crate::shell::help::key_columns(keys, wide + 20.0)),
            )
    }
}

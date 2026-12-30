//! The board beside the library.

use gpui::{App, Context, Div, Window, div, prelude::*, px};

use crate::app::{Rosier, Screen};
use crate::command::{self, Press};
use crate::theme;

/// The least width of the board beside the library, and of the library then.
const DOCK_MIN: f32 = 400.0;
const LIBRARY_MIN: f32 = 420.0;

impl crate::boards::window::Stand {
    /// Whether the board is beside the library.
    pub(crate) fn is_beside_library(&self) -> bool {
        self.dock.is_some()
    }

    /// Whether its edge is dragged.
    pub(crate) fn is_being_sized(&self) -> bool {
        self.dock_drag.is_some()
    }

    /// Fits the board to a window `all_w` wide. Returns how much of it the library does not get.
    pub(crate) fn lay_out_dock(&mut self, all_w: f32) -> f32 {
        let asked = if self.dock_w > 0.0 { self.dock_w } else { all_w * 0.45 };
        self.dock_shown = asked.clamp(DOCK_MIN, (all_w - LIBRARY_MIN).max(DOCK_MIN));
        if self.dock.is_some() { self.dock_shown } else { 0.0 }
    }

    /// Whether the board beside the library has the keys.
    pub(crate) fn dock_has_keys(&self, window: &Window, cx: &App) -> bool {
        self.dock.as_ref().is_some_and(|board| board.read(cx).has_keys(window, cx))
    }

    /// Where the board's window goes when it is let go of now.
    pub(crate) fn place_to_go_back(&self) -> Option<Div> {
        self.homing.then(|| {
            let w = self.dock_shown.max(200.0);
            let place = div().absolute().top_0().right_0().bottom_0().w(px(w)).occlude();
            place.bg(theme::accent_soft()).border_2().border_color(theme::accent())
        })
    }
}

impl Rosier {
    /// Whether `press` is for the board beside the library, which has keys of its own. Those of
    /// the window go on.
    pub(crate) fn dock_takes_key(&self, press: Press, window: &Window, cx: &App) -> bool {
        let Some(board) = &self.boards.stand.dock else { return false };
        self.base.screen == Screen::Browse
            && !self.shell.dialog_open()
            && board.read(cx).has_keys(window, cx)
            && !command::passes_board(press, board.read(cx).writes())
    }

    /// The board, while it is there.
    pub(crate) fn dock(&self, cx: &mut Context<Self>) -> Option<Div> {
        let board = self.boards.stand.dock.clone()?;
        Some(
            div()
                .relative()
                .flex_none()
                .w(px(self.boards.stand.dock_shown))
                .h_full()
                .border_l_1()
                .border_color(theme::line())
                .child(board)
                .child(self.dock_edge(cx)),
        )
    }

    /// The left edge of the board beside the library, which is dragged to size it.
    fn dock_edge(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.entity().downgrade();
        let follow = gpui::canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                crate::viewer::ui::controls::follow_drag(
                    window,
                    view,
                    |this| this.boards.stand.dock_drag.is_some(),
                    |this, at, _| {
                        if let Some((from_x, from_w)) = this.boards.stand.dock_drag {
                            this.boards.stand.dock_w = (from_w - f32::from(at.x) + from_x).max(DOCK_MIN);
                        }
                    },
                    |this, _| {
                        this.boards.stand.dock_drag = None;
                        // As wide as it could be drawn.
                        this.boards.stand.dock_w = this.boards.stand.dock_shown;
                    },
                );
            },
        );
        div()
            .absolute()
            .top_0()
            .left(px(-3.0))
            .w(px(6.0))
            .h_full()
            .cursor(gpui::CursorStyle::ResizeColumn)
            .occlude()
            .child(follow.absolute().size_full())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.boards.stand.dock_drag = Some((f32::from(ev.position.x), this.boards.stand.dock_shown));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }
}

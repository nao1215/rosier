//! The window a board is in when it is not beside the library.
use gpui::AppContext as _;
use gpui::{App, Bounds, Entity, Pixels, Task, WindowBounds, WindowHandle, WindowOptions, px, size};

use super::{BAR, BoardView, TITLE};
use crate::app::Rosier;
use crate::pip;

/// How much of the window has to be on a screen, for its bar to be taken hold of.
pub(super) const REACH: f32 = 120.0;

/// Where the window opens. It is where it was, when its bar can be reached there, or
/// beside the main window, or in the middle where there is no room.
fn place(
    at: Option<Bounds<Pixels>>,
    beside: Option<Bounds<Pixels>>,
    screens: &[Bounds<Pixels>],
) -> Option<Bounds<Pixels>> {
    let reached = |b: &Bounds<Pixels>| {
        screens.iter().any(|s| {
            let bar = Bounds { origin: b.origin, size: size(b.size.width, px(BAR)) }.intersect(s);
            bar.size.width >= px(REACH) && bar.size.height >= px(BAR / 2.0)
        })
    };
    if let Some(at) = at.filter(reached) {
        return Some(at);
    }
    let main = beside?;
    let screen = screens.iter().find(|s| s.contains(&main.center()))?;
    let (left, right) = (main.left() - screen.left(), screen.right() - main.right());
    let room = left.max(right);
    let (w, h) = (room.min(px(900.0)), main.size.height.min(px(900.0)).max(px(260.0)));
    (w >= px(420.0)).then(|| {
        let x = if right >= left { main.right() } else { main.left() - w };
        Bounds { origin: gpui::point(x, main.top()), size: size(w, h) }
    })
}

/// Opens the window, at `at` when it was open there before, and `pinned` above others
/// or not. The first time it goes beside the main window (`beside`). Never over the lock.
pub fn open(
    rosier: Entity<Rosier>,
    at: Option<Bounds<Pixels>>,
    beside: Option<Bounds<Pixels>>,
    pinned: bool,
    _: crate::shell::Unlocked,
    cx: &mut App,
) -> Task<Option<WindowHandle<BoardView>>> {
    let displays = cx.displays();
    let screens: Vec<Bounds<Pixels>> = displays.iter().map(|d| d.bounds()).collect();
    let bounds = place(at, beside, &screens).unwrap_or_else(|| Bounds::centered(None, size(px(900.0), px(680.0)), cx));
    let display_id = displays.iter().find(|d| d.bounds().contains(&bounds.center())).map(|d| d.id());
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(gpui::TitlebarOptions { title: Some(TITLE.into()), ..crate::ui::titlebar_options() }),
            window_decorations: Some(gpui::WindowDecorations::Client),
            app_id: Some("rosier".into()),
            window_min_size: Some(size(px(420.0), px(260.0))),
            // It leaves the keys to the window that is worked in.
            focus: false,
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title(TITLE);
            let number = rosier.read(cx).boards.stand.opened;
            let view = cx.new(|cx| BoardView::new(rosier, number, false, cx));
            view.update(cx, |_, cx| cx.observe_window_bounds(window, BoardView::window_moved).detach());
            // The keys work as soon as the window has them, without a click first.
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        },
    );
    cx.spawn(async move |cx| {
        let handle = opening.await.ok()?;
        if pinned {
            let _ = handle.update(cx, |_, window, cx| pip::set_above(window, TITLE, true, cx));
        }
        Some(handle)
    })
}

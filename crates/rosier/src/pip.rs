//! Picture in picture, with the whole split view (1, 2 or 4 panes) in a small
//! window with no title bar, kept above other windows. A small bar of controls
//! shows while the pointer moves over it.
//!
//! On Windows the window is made topmost, and on macOS it floats (both through
//! the native window, which gpui does not offer for a normal one). On X11 the
//! window manager is asked through EWMH (`x11::keep_above`). Wayland lets no
//! app put its own window above others. On KDE Plasma the window is pinned with
//! a tiny KWin script (keep above, all desktops) loaded over D-Bus with
//! `gdbus`. Elsewhere the user can pin it from the window menu (Alt+F3 on many
//! desktops).

use gpui::{
    AnyElement, App, Bounds, Context, Entity, HoverListenerMode, MouseButton, ResizeEdge, Task, Window, WindowBounds,
    WindowDecorations, WindowHandle, WindowOptions, div, prelude::*, px, size,
};

use crate::app::{Rosier, controls_idle};
use crate::assets::Icon;
use crate::jobs;
use crate::pane;
use crate::ui::icon;

const TITLE: &str = "Rosier PiP";

pub struct PipView {
    rosier: Entity<Rosier>,
    /// Whether the pointer is over the window. The bar shows while it is and
    /// has moved recently, and hides after `controls_idle`, like the main
    /// player's.
    pub(crate) hovered: bool,
    pub(crate) moved_at: std::time::Instant,
    /// Takes the keys while the window has the focus.
    focus: gpui::FocusHandle,
}

impl PipView {
    fn new(rosier: Entity<Rosier>, cx: &mut Context<Self>) -> Self {
        // Redraw whenever the main view changes (each new video frame).
        cx.observe(&rosier, |_, _, cx| cx.notify()).detach();
        let r = rosier.clone();
        cx.on_release(move |_, app| {
            // Deferred: the window may close while Rosier is mid-update.
            let r = r;
            app.defer(move |app| {
                r.update(app, |this, cx| {
                    this.viewer.pip.closed();
                    // Back to a library alone: as if the player were left.
                    if this.base.nav.screen() != crate::navigation::Screen::Split {
                        this.screens().leave_player();
                    }
                    cx.notify();
                });
            });
        })
        .detach();
        // Wake up a few times a second so the bar can hide while nothing
        // else redraws (a still image).
        const EVERY: std::time::Duration = std::time::Duration::from_millis(300);
        jobs::repeat(cx, EVERY, |this: &mut Self, cx| {
            if this.hovered && this.moved_at.elapsed() >= controls_idle() {
                cx.notify();
            }
            Some(EVERY)
        });
        PipView { rosier, hovered: false, moved_at: std::time::Instant::now(), focus: cx.focus_handle() }
    }
}

/// A round button of the window, whose press does not move the window.
fn round(id: &'static str, ic: Icon) -> gpui::Stateful<gpui::Div> {
    crate::ui::round_button(id, 28.0)
        .hover(|s| s.bg(gpui::rgba(0xffffff24)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(ic, 15.0, gpui::white()))
}

/// Pane `ix` as the main window lays it out (a column of pages, the fit, the
/// zoom), scaled down into a cell of `pw`x`ph`. One the main window has not laid
/// out yet shows its picture fitted.
fn pane_media(r: &Rosier, ix: usize, (pw, ph): (f32, f32)) -> Vec<AnyElement> {
    match r.viewer.panes.get(ix) {
        Some(p) if p.view.rect.2 > 1.0 && p.view.rect.3 > 1.0 => {
            let (rw, rh) = (p.view.rect.2, p.view.rect.3);
            let s = (pw / rw).min(ph / rh);
            let at = ((pw - rw * s) / 2.0, (ph - rh * s) / 2.0);
            r.viewer.pane_layers(&r.base.lib, &r.base.settings, ix, rw, rh).0.iter().map(|l| l.element(s, at)).collect()
        }
        Some(p) => p
            .screen
            .frame
            .iter()
            .map(|f| {
                // Drawn here, as the main window's pane would
                // say, so the next video frame may go up.
                p.screen.next_frame.was_drawn();
                let (iw, ih) = crate::render_images::size_of(f);
                let (x, y, dw, dh) = pane::fit_rect(iw, ih, pw, ph);
                let at = Some(p.screen.frames.at(f.frame_count()));
                crate::ui::media(f, dw, dh, false, at, p.screen.draws_gray()).left(px(x)).top(px(y)).into_any_element()
            })
            .collect(),
        None => Vec::new(),
    }
}

/// The panes of `r`, row by row, in a window of `size`.
fn pane_rows(r: &Rosier, size: (f32, f32)) -> Vec<gpui::Div> {
    let (w, h) = size;
    let (cols, rows) = pane::layout(r.viewer.panes.len(), r.viewer.look().side_by_side);
    let (pw, ph) = (w / cols as f32, h / rows as f32);
    let mut grid_rows = Vec::new();
    for row in 0..rows {
        let mut cells: Vec<AnyElement> = Vec::new();
        for col in 0..cols {
            let ix = row * cols + col;
            let media = pane_media(r, ix, (pw, ph));
            cells.push(
                div()
                    .relative()
                    .flex_none()
                    .w(px(pw))
                    .h(px(ph))
                    .overflow_hidden()
                    .bg(gpui::black())
                    .when(cols * rows > 1, |d| d.border_1().border_color(gpui::rgba(0x0e0e10ff)))
                    .children(media)
                    .into_any_element(),
            );
        }
        grid_rows.push(div().flex().flex_row().children(cells));
    }
    grid_rows
}

impl PipView {
    /// The bar along the bottom, with the steps, the panes to choose from and the
    /// way to the library.
    fn bar(&self, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        let r = self.rosier.read(cx);
        let (n_panes, focused) = (r.viewer.panes.len(), r.viewer.panes.focused());
        let playing = r.viewer.panes.get(focused).is_some_and(pane::Pane::playing);
        let rosier = self.rosier.clone();
        let act = move |f: fn(&mut Rosier, usize, &mut Context<Rosier>)| {
            let rosier = rosier.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, app: &mut App| {
                rosier.update(app, |this, cx| {
                    let ix = this.viewer.panes.focused();
                    f(this, ix, cx);
                    cx.notify();
                });
            }
        };
        let pane_buttons = (n_panes > 1).then(|| {
            div().flex().flex_row().gap_0p5().children((0..n_panes).map(|k| {
                let rosier = self.rosier.clone();
                div()
                    .id(("pip-pane", k))
                    .size(px(22.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .text_xs()
                    .cursor_pointer()
                    .when(k == focused, |d| d.bg(gpui::rgba(0xffffff30)).text_color(gpui::white()))
                    .when(k != focused, |d| {
                        d.text_color(gpui::rgba(0xffffffa0)).hover(|s| s.bg(gpui::rgba(0xffffff18)))
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, app| {
                        rosier.update(app, |this, cx| {
                            this.viewer.aim_pip(&mut this.base.tagging, &mut this.base.window, k, cx);
                        });
                    })
                    .child((k + 1).to_string())
            }))
        });
        crate::ui::glass(20.0)
            .id("pip-bar")
            // Two quick clicks beside a button closed the window.
            .on_click(|_, _, cx| cx.stop_propagation())
            .absolute()
            .bottom(px(8.0))
            .left(px(8.0))
            .right(px(8.0))
            .h(px(40.0))
            .bg(gpui::rgba(0x16161ab8))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_1()
            .px_2()
            .child(crate::ui::glass_sheen(20.0))
            .child(round("pip-prev", Icon::Prev).on_click(act(|this, ix, cx| {
                this.viewer
                    .stepper_of(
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
                    .sideways(false, cx);
            })))
            .child(round("pip-play", if playing { Icon::Pause } else { Icon::Play }).on_click(act(|this, ix, _| {
                if let Some(p) = this.viewer.panes.get_mut(ix).filter(|p| p.current().is_some()) {
                    p.play_pause();
                }
            })))
            .child(round("pip-next", Icon::Next).on_click(act(|this, ix, cx| {
                this.viewer
                    .stepper_of(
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
                    .sideways(true, cx);
            })))
            .children(pane_buttons.map(|b| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(div().w(px(1.0)).h(px(16.0)).bg(gpui::rgba(0xffffff20)))
                    .child(b)
            }))
            .child(div().w(px(1.0)).h(px(16.0)).bg(gpui::rgba(0xffffff20)))
            .child(round("pip-library", Icon::Library).on_click({
                let rosier = self.rosier.clone();
                move |_, _, app| rosier.update(app, |this, cx| this.screens().show_library_for_pip(cx))
            }))
    }

    /// With the window focused, Space plays or pauses, and Left and Right step, as
    /// in the main player. P, which opened it, and Esc close it.
    fn on_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.rosier.read(cx).base.input.repeats_now();
        if crate::shell::lock_screen::is_lock_key(&ev.keystroke) && !held {
            self.rosier.update(cx, |r, cx| r.lock(cx));
            return;
        }
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let key = ev.keystroke.key.clone();
        // Held down, only the steps go on.
        if held && !matches!(key.as_str(), "left" | "right") {
            return;
        }
        if matches!(key.as_str(), "p" | "escape") {
            window.remove_window();
            return;
        }
        self.rosier.update(cx, |r, cx| {
            r.viewer
                .hand_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    &mut r.base.input,
                    r.viewer.panes.focused(),
                )
                .key(&key, cx)
        });
    }
}

impl Render for PipView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::theme::set_light(false);
        let vp = window.viewport_size();
        let (w, h) = (f32::from(vp.width), f32::from(vp.height));
        self.rosier.update(cx, |r, cx| {
            r.viewer.panes.play_frames(window);
            // The main window does it while it shows the panes too.
            if r.base.nav.screen() != crate::navigation::Screen::Split {
                r.viewer.glide_with(&r.base.lib, &r.base.tagging, window, cx);
            }
        });
        let r = self.rosier.read(cx);
        if r.shell.lock.covers() {
            // It opened as the window was locked, and closes in a moment.
            return div().id("pip").size_full().bg(gpui::black());
        }
        let grid_rows = pane_rows(r, (w, h));
        // With the library in the main window, only PiP draws the panes: a
        // video frame that waited for one to be drawn goes up from here.
        let waiting: Vec<u64> = r.viewer.panes.iter().filter_map(pane::Pane::frame_to_put_up).collect();
        for generation in waiting {
            crate::viewer::show_waiting_frame_later(self.rosier.downgrade(), generation, cx);
        }

        let show_bar = self.hovered && self.moved_at.elapsed() < controls_idle();
        if self.hovered && !show_bar {
            crate::pointer::hide(cx);
        }
        // Close sits alone in the top-right corner, shown with the bar.
        let close = div()
            .absolute()
            .top(px(8.0))
            .right(px(8.0))
            .rounded_full()
            .bg(gpui::rgba(0x16161ab8))
            .border_1()
            .border_color(gpui::rgba(0xffffff1f))
            .child(round("pip-exit", Icon::Close).on_click(|_, window, _| window.remove_window()));

        div()
            .id("pip")
            .group("pip")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                this.rosier.update(cx, |r, _| r.base.input.key_goes_down(ev));
            }))
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, cx| {
                this.rosier.update(cx, |r, _| r.base.input.key_went_up());
            }))
            .cursor(gpui::CursorStyle::Arrow)
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hovered = *hovered;
                this.moved_at = std::time::Instant::now();
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _, cx| {
                let was = this.hovered && this.moved_at.elapsed() < controls_idle();
                this.hovered = true;
                this.moved_at = std::time::Instant::now();
                if !was {
                    cx.notify();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::black())
            .child(crate::shell::lock_screen::watch_mouse(self.rosier.downgrade()))
            .children(grid_rows)
            // No title bar: drag anywhere to move, double-click to close.
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                // gpui's test windows cannot be moved.
                if !cfg!(test) {
                    crate::ui::move_window(window);
                }
            })
            .on_click(|ev, window, _| {
                if ev.click_count() == 2 {
                    window.remove_window();
                }
            })
            // Bottom-right grip to resize.
            .child(
                div()
                    .id("pip-resize")
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .size(px(18.0))
                    .cursor(gpui::CursorStyle::ResizeUpLeftDownRight)
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        cx.stop_propagation();
                        window.start_window_resize(ResizeEdge::BottomRight);
                    }),
            )
            // Faded out they are not there, as the window is moved from where
            // they were too.
            .when(show_bar, |d| d.child(self.bar(cx)).child(close))
    }
}

/// Opens the PiP window showing `rosier`'s split view, at `at` if it comes back
/// after the lock. It leaves the keys to the main window then.
pub fn open(
    rosier: Entity<Rosier>,
    at: Option<Bounds<gpui::Pixels>>,
    cx: &mut App,
) -> Task<Option<WindowHandle<PipView>>> {
    let bounds = at.unwrap_or_else(|| Bounds::centered(None, size(px(512.0), px(288.0)), cx));
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // No title bar: on Linux client-side decorations that we never
            // draw; on macOS and Windows, which ignore those, a transparent
            // title bar (macOS keeps its traffic lights over the picture).
            // The title stays: KWin finds the window by it (pin_on_kde).
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(TITLE.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("rosier".into()),
            window_min_size: Some(size(px(192.0), px(108.0))),
            focus: at.is_none(),
            ..Default::default()
        },
        |window, cx| {
            // gpui's Wayland windows leave out the title given above, and
            // KWin finds this window by it (pin_on_kde): without it, PiP
            // was not kept above the main window on KDE.
            window.set_window_title(TITLE);
            above(window, true);
            let view = cx.new(|cx| PipView::new(rosier, cx));
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        },
    );
    cx.spawn(async move |cx| {
        let handle = opening.await.ok()?;
        cx.update(|cx| ask_above(TITLE, true, cx));
        Some(handle)
    })
}

/// Keeps the window titled `title` above others, or no longer, once it is up.
pub(crate) fn set_above(window: &Window, title: &'static str, on: bool, cx: &App) {
    above(window, on);
    ask_above(title, on, cx);
}

/// Whether a window can be kept above others here. Wayland lets no app do it but on
/// KDE Plasma.
pub(crate) fn can_be_above(cx: &App) -> bool {
    !cfg!(target_os = "linux") || cfg!(test) || cx.compositor_name() == "X11" || on_kde()
}

/// Asks the window manager on Linux.
fn ask_above(title: &'static str, on: bool, cx: &App) {
    pin_on_kde(title, on);
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "X11" {
        x11::keep_above(title, on);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cx;
}

/// Keeps the PiP window above the others on Windows and macOS. Opened as a
/// normal window, it went behind the main window as soon as that was clicked,
/// such as from its own Library button.
fn above(window: &Window, on: bool) {
    // gpui's test windows panic on window_handle; the E2E pip scenario
    // checks this on real windows.
    #[cfg(all(any(windows, target_os = "macos"), not(test)))]
    {
        use raw_window_handle::RawWindowHandle;
        let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else { return };
        match handle.as_raw() {
            #[cfg(windows)]
            RawWindowHandle::Win32(h) => native::topmost(h.hwnd.get(), on),
            #[cfg(target_os = "macos")]
            RawWindowHandle::AppKit(h) => native::floating(h.ns_view.as_ptr(), on),
            _ => {}
        }
    }
    // Elsewhere: X11 is handled by x11::keep_above, KDE by pin_on_kde,
    // and other Wayland desktops let the user pin it.
    #[cfg(any(not(any(windows, target_os = "macos")), test))]
    let _ = (window, on);
}

#[cfg(all(windows, not(test)))]
#[expect(unsafe_code, reason = "a call of user32")]
mod native {
    const HWND_TOPMOST: isize = -1;
    const HWND_NOTOPMOST: isize = -2;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }

    /// Puts the window in the topmost band, where it stays above windows
    /// that are not, the main one included.
    pub fn topmost(hwnd: isize, on: bool) {
        // SAFETY: hwnd is a live window gpui just made; the call changes
        // only its place in the z order (no size, no move, no activation).
        unsafe {
            SetWindowPos(
                hwnd,
                if on { HWND_TOPMOST } else { HWND_NOTOPMOST },
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
#[expect(unsafe_code, reason = "a call of AppKit")]
mod native {
    use std::ffi::{c_char, c_void};

    /// NSFloatingWindowLevel, which is above normal windows, as palettes and
    /// picture in picture players are.
    const FLOATING: isize = 3;

    #[link(name = "objc")]
    unsafe extern "C" {
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn objc_msgSend();
    }

    /// Raises the window holding `view` to the floating level.
    pub fn floating(view: *mut c_void, on: bool) {
        // SAFETY: view is the NSView gpui just made for this window;
        // objc_msgSend is called through the exact type of each message
        // ([view window] returns an id, [window setLevel:] takes an
        // NSInteger), as Apple requires.
        unsafe {
            let window_of: extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            let set_level: extern "C" fn(*mut c_void, *const c_void, isize) =
                std::mem::transmute(objc_msgSend as *const ());
            let window = window_of(view, sel_registerName(c"window".as_ptr()));
            if !window.is_null() {
                set_level(window, sel_registerName(c"setLevel:".as_ptr()), if on { FLOATING } else { 0 });
            }
        }
    }
}

/// Keeps the PiP window above the others on X11.
///
/// gpui gives no handle for its windows there (it panics), so the PiP window is
/// found by its title and this process's id, as KWin finds it.
#[cfg(target_os = "linux")]
mod x11 {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, Window};

    /// Asks the window manager (EWMH _NET_WM_STATE_ABOVE) to keep the PiP
    /// window above the others, once it is mapped.
    pub fn keep_above(title: &'static str, on: bool) {
        // A test's window is on no screen.
        if cfg!(test) {
            return;
        }
        std::thread::spawn(move || {
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if raise(title, on).unwrap_or(false) {
                    return;
                }
            }
        });
    }

    /// Sends the request when the window is listed. False while it is not.
    fn raise(title: &str, on: bool) -> Result<bool, Box<dyn std::error::Error>> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atom = |name: &str| -> Result<u32, Box<dyn std::error::Error>> {
            Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
        };
        let (list, pid, name, utf8) =
            (atom("_NET_CLIENT_LIST")?, atom("_NET_WM_PID")?, atom("_NET_WM_NAME")?, atom("UTF8_STRING")?);
        let clients = conn.get_property(false, root, list, AtomEnum::WINDOW, 0, u32::MAX)?.reply()?;
        let me = std::process::id();
        let ours = |w: Window| -> Result<bool, Box<dyn std::error::Error>> {
            let p = conn.get_property(false, w, pid, AtomEnum::CARDINAL, 0, 1)?.reply()?;
            if p.value32().and_then(|mut v| v.next()) != Some(me) {
                return Ok(false);
            }
            let t = conn.get_property(false, w, name, utf8, 0, 256)?.reply()?;
            Ok(t.value == title.as_bytes())
        };
        let Some(window) = clients.value32().into_iter().flatten().find(|&w| ours(w).unwrap_or(false)) else {
            return Ok(false);
        };
        // _NET_WM_STATE_ADD = 1, from a normal application (source 1).
        let event = ClientMessageEvent::new(
            32,
            window,
            atom("_NET_WM_STATE")?,
            [u32::from(on), atom("_NET_WM_STATE_ABOVE")?, 0, 1, 0],
        );
        conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event)?;
        conn.flush()?;
        Ok(true)
    }
}

/// Closes picture in picture when the main `window` is closed, however that is
/// done. It would be left with no library to go back to.
pub fn closes_with(rosier: &gpui::Entity<Rosier>, window: &gpui::Window, cx: &gpui::App) {
    let rosier = rosier.downgrade();
    window.on_window_should_close(cx, move |_, cx| {
        let (pip, board) = rosier
            .update(cx, |r, cx| {
                (r.viewer.pip.take(), r.boards.ends(&mut r.base.ingest, &r.base.record, &mut r.base.undo, cx))
            })
            .unwrap_or_default();
        if let Some(board) = board {
            let _ = board.update(cx, |_, window, _| window.remove_window());
        }
        if let Some(pip) = pip {
            let _ = pip.update(cx, |_, window, _| window.remove_window());
        }
        true
    });
}

/// The KWin script that keeps the window titled `title` above the others,
/// on every desktop and out of the task bar.
fn kwin_script(title: &str, on: bool) -> String {
    format!(
        "for (const w of workspace.windowList()) {{ if (w.caption === {title:?}) {{ w.keepAbove = {on}; w.onAllDesktops = {on}; w.skipTaskbar = {on}; }} }}"
    )
}

/// The script id in KWin's reply to loadScript, which looks like "(3,)".
fn script_id(reply: &str) -> Option<String> {
    let id: String = reply.chars().filter(|c| c.is_ascii_digit()).collect();
    (!id.is_empty()).then_some(id)
}

/// Asks KWin to keep the PiP window above others and on every desktop.
fn on_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"))
}

fn pin_on_kde(title: &'static str, on: bool) {
    // A test's window is on no screen, and this would reach the desktop the
    // tests are run from.
    if cfg!(test) {
        return;
    }
    if !on_kde() {
        return;
    }
    std::thread::spawn(move || {
        // Give the compositor a moment to map the window.
        std::thread::sleep(std::time::Duration::from_millis(400));
        // KWin runs what the file holds, so nobody else may write it.
        let Ok(script) = rosier_media::loose_page::LoosePage::new(kwin_script(title, on).as_bytes(), "js") else {
            return;
        };
        let call = |object: &str, method: &str, args: &[&str]| {
            std::process::Command::new("gdbus")
                .args(["call", "--session", "--dest", "org.kde.KWin", "--object-path", object, "--method", method])
                .args(args)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        };
        let name = "rosier-pip";
        let _ = call("/Scripting", "org.kde.kwin.Scripting.unloadScript", &[name]);
        let path_s = script.path().to_string_lossy().into_owned();
        if let Some(out) = call("/Scripting", "org.kde.kwin.Scripting.loadScript", &[&path_s, name])
            && let Some(id) = script_id(&out)
        {
            let _ = call(&format!("/Scripting/Script{id}"), "org.kde.kwin.Script.run", &[]);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kwin_script_pins_only_the_window_with_this_title() {
        let s = kwin_script(TITLE, true);
        assert!(s.contains("w.caption === \"Rosier PiP\""), "{s}");
        assert!(s.contains("w.keepAbove = true") && s.contains("w.onAllDesktops = true"), "{s}");
        // A quote in the title stays inside the string literal.
        assert!(kwin_script("a\"b", false).contains("=== \"a\\\"b\""));
    }

    #[test]
    fn the_script_id_is_read_from_kwins_reply() {
        assert_eq!(script_id("(3,)\n").as_deref(), Some("3"));
        assert_eq!(script_id("(42,)").as_deref(), Some("42"));
        assert_eq!(script_id("()"), None);
    }
}

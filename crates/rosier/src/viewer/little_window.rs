//! Picture in picture, which plays a pane in a small window of its own.

use gpui::Context;

use crate::app::Rosier;
use crate::pip;

impl crate::viewer::Viewer {
    /// Opens picture in picture, at `at` when it was open there before.
    pub(crate) fn open_pip(&mut self, at: Option<gpui::Bounds<gpui::Pixels>>, cx: &mut Context<Rosier>) {
        if self.pip_opening || self.panes.iter().all(|p| p.source.is_none()) {
            return;
        }
        self.pip_opening = true;
        let me = cx.entity();
        cx.defer(move |app| {
            let opening = pip::open(me.clone(), at, app);
            app.spawn(async move |cx| {
                let opened = opening.await;
                me.update(cx, |this, cx| {
                    this.viewer.pip_opening = false;
                    if let Some(handle) = opened
                        && this.shell.lock.pip_comes_back(at)
                    {
                        // Locked while it opened. It opens again with the
                        // window.
                        cx.defer(move |app| {
                            let _ = handle.update(app, |_, window, _| window.remove_window());
                        });
                    } else if let Some(handle) = opened {
                        this.viewer.count_slides_anew(&mut this.base);
                        this.viewer.pip = Some(handle);
                        // Panes restored from the session and not shown yet
                        // load now, for picture in picture to show.
                        this.load_waiting_panes(cx);
                        this.resume_videos();
                        cx.notify();
                    }
                });
            })
            .detach();
        });
    }
}

impl Rosier {
    /// Opens picture in picture (the split view in a small, chrome-less window
    /// kept above others), or closes it.
    pub(crate) fn toggle_pip(&mut self, cx: &mut Context<Self>) {
        if self.viewer.pip_opening || self.shell.lock.is_locked() {
            return;
        }
        // Opening or closing a window from inside this update would make the
        // PiP view read Rosier while it is still borrowed (gpui panics), so
        // both happen after the current update finishes.
        if let Some(handle) = self.viewer.pip.take() {
            cx.defer(move |app| {
                let _ = handle.update(app, |_, window, _| window.remove_window());
            });
            cx.notify();
            return;
        }
        self.viewer.open_pip(None, cx);
        // Nothing opens with nothing to show, and the pane that waits goes on waiting.
        if self.viewer.pip_opening {
            self.aim_pip_at_waiting(cx);
        }
    }

    /// The empty pane that waits for a picture is the one picture in picture points at.
    pub(crate) fn aim_pip_at_waiting(&mut self, cx: &mut Context<Self>) {
        if let Some(ix) = self.viewer.picking_for() {
            self.aim_pip(ix, cx);
        }
    }

    /// Has the next picture chosen open in pane `ix`, shown by picture in
    /// picture.
    pub(crate) fn aim_pip(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.set_focus(ix);
        // The empty pane that was waiting for one waits no more.
        self.viewer.stop_picking();
        cx.notify();
    }

    /// Brings the main window forward on the library, ready to send a file to
    /// the focused PiP pane.
    pub(crate) fn show_library_for_pip(&mut self, cx: &mut Context<Self>) {
        self.base.screen = self.library_screen();
        self.viewer.controls.leave_bar();
        self.viewer.stop_picking();
        self.base.window.to_front(cx);
        cx.notify();
    }
}

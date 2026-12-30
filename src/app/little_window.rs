//! Picture in picture, which plays a pane in a small window of its own.

use gpui::Context;

use super::Rosier;
use crate::pip;

impl Rosier {
    /// Opens picture in picture (the split view in a small, chrome-less window
    /// kept above others), or closes it.
    pub(crate) fn toggle_pip(&mut self, cx: &mut Context<Self>) {
        if self.pip_opening || self.locked.is_some() {
            return;
        }
        // Opening or closing a window from inside this update would make the
        // PiP view read Rosier while it is still borrowed (gpui panics), so
        // both happen after the current update finishes.
        if let Some(handle) = self.pip.take() {
            cx.defer(move |app| {
                let _ = handle.update(app, |_, window, _| window.remove_window());
            });
            cx.notify();
            return;
        }
        self.open_pip(None, cx);
    }

    /// Opens picture in picture, at `at` when it was open there before.
    pub(crate) fn open_pip(&mut self, at: Option<gpui::Bounds<gpui::Pixels>>, cx: &mut Context<Self>) {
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
                    this.pip_opening = false;
                    if let (Some(handle), Some(locked)) = (opened, this.locked.as_mut()) {
                        // Locked while it opened. It opens again with the
                        // window.
                        locked.pip = Some(at);
                        cx.defer(move |app| {
                            let _ = handle.update(app, |_, window, _| window.remove_window());
                        });
                    } else if let Some(handle) = opened {
                        this.count_slides_anew();
                        this.pip = Some(handle);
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

    /// Has the next picture chosen open in pane `ix`, shown by picture in
    /// picture.
    pub(crate) fn aim_pip(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.set_focus(ix);
        // The empty pane that was waiting for one waits no more.
        self.picking_for = None;
        cx.notify();
    }

    /// Brings the main window forward on the library, ready to send a file to
    /// the focused PiP pane.
    pub(crate) fn show_library_for_pip(&mut self, cx: &mut Context<Self>) {
        self.screen = self.library_screen();
        self.controls.on_bar = None;
        self.picking_for = None;
        if let Some(main) = self.main_window {
            cx.defer(move |app| {
                let _ = main.update(app, |_, window, _| window.activate_window());
            });
        }
        cx.notify();
    }
}

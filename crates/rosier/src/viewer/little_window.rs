//! Picture in picture, which plays a pane in a small window of its own.

use std::time::Instant;

use gpui::Context;

use crate::app::Rosier;
use crate::pane::Pane;
use crate::pip;
use crate::viewer::Viewer;

/// The window of picture in picture.
#[derive(Default)]
pub(crate) struct Pip {
    /// It, if it is open.
    pub(super) window: Option<gpui::WindowHandle<pip::PipView>>,
    /// It is being opened.
    pub(super) opening: bool,
    /// Since when the viewer is not on screen, nor picture in picture.
    pub(super) away_since: Option<Instant>,
}

impl Pip {
    /// Opens picture in picture, at `at` when it was open there before.
    pub(crate) fn open(
        &mut self,
        panes: &[Pane],
        at: Option<gpui::Bounds<gpui::Pixels>>,
        _: crate::shell::Unlocked,
        cx: &mut Context<Rosier>,
    ) {
        if self.opening || panes.iter().all(|p| p.source.is_none()) {
            return;
        }
        self.opening = true;
        let me = cx.entity();
        cx.defer(move |app| {
            let opening = pip::open(me.clone(), at, app);
            app.spawn(async move |cx| {
                let opened = opening.await;
                me.update(cx, |this, cx| {
                    this.viewer.pip.opening = false;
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
                        this.viewer.pip.window = Some(handle);
                        // Panes restored from the session and not shown yet
                        // load now, for picture in picture to show.
                        this.viewer.load_waiting_panes(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            cx,
                        );
                        this.viewer.resume_videos(this.shell.lock.unlocked());
                        cx.notify();
                    }
                });
            })
            .detach();
        });
    }

    pub(crate) fn closed(&mut self) {
        self.window = None;
    }

    pub(crate) fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// Takes the picture in picture's window, for the caller to close.
    pub(crate) fn take(&mut self) -> Option<gpui::WindowHandle<crate::pip::PipView>> {
        self.window.take()
    }
}

impl Rosier {
    /// Opens picture in picture (the split view in a small, chrome-less window
    /// kept above others), or closes it.
    pub(crate) fn toggle_pip(&mut self, cx: &mut Context<Self>) {
        let Some(unlocked) = self.shell.lock.unlocked().filter(|_| !self.viewer.pip.opening) else { return };
        // Opening or closing a window from inside this update would make the
        // PiP view read Rosier while it is still borrowed (gpui panics), so
        // both happen after the current update finishes.
        if let Some(handle) = self.viewer.pip.window.take() {
            cx.defer(move |app| {
                let _ = handle.update(app, |_, window, _| window.remove_window());
            });
            cx.notify();
            return;
        }
        self.viewer.pip.open(&self.viewer.panes, None, unlocked, cx);
        // Nothing opens with nothing to show, and the pane that waits goes on waiting.
        if self.viewer.pip.opening {
            self.viewer.aim_pip_at_waiting(&mut self.base.tagging, &mut self.base.window, cx);
        }
    }
}

impl crate::both::Screens<'_> {
    /// Brings the main window forward on the library, ready to send a file to
    /// the focused PiP pane.
    pub(crate) fn show_library_for_pip(&mut self, cx: &mut Context<Rosier>) {
        self.go(crate::navigation::To::BesidePip, cx);
        self.viewer.stop_picking();
        self.base.window.to_front(cx);
        cx.notify();
    }
}

impl Viewer {
    /// The empty pane that waits for a picture is the one picture in picture points at.
    pub(crate) fn aim_pip_at_waiting(
        &mut self,
        tagging: &mut crate::tagging::Tagging,
        window: &mut crate::window::MainWindow,
        cx: &mut Context<Rosier>,
    ) {
        if let Some(ix) = self.picking_for() {
            self.aim_pip(tagging, window, ix, cx);
        }
    }

    /// Has the next picture chosen open in pane `ix`, shown by picture in
    /// picture.
    pub(crate) fn aim_pip(
        &mut self,
        tagging: &mut crate::tagging::Tagging,
        window: &mut crate::window::MainWindow,
        ix: usize,
        cx: &mut Context<Rosier>,
    ) {
        self.set_focus(tagging, window, ix);
        // The empty pane that was waiting for one waits no more.
        self.stop_picking();
        cx.notify();
    }
}

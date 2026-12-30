//! Fits what a pane shows to a new size.

use crate::library::Library;
use gpui::{Context, Window};

use crate::app::Rosier;

impl crate::viewer::Viewer {
    /// Puts pane `ix` at `rect` in the window. When its size changed, what it shows is made again
    /// for `phys` physical pixels.
    pub(crate) fn place_pane(
        &mut self,
        lib: &Library,
        ix: usize,
        rect: (f32, f32, f32, f32),
        phys: (u32, u32),
        window: &mut Window,
        cx: &mut Context<Rosier>,
    ) {
        // A column's width goes with the pane, and where it is scrolled to with that.
        let column = self
            .panes
            .pages(lib, ix)
            .and_then(|p| p.column().rows())
            .map(|(.., page_w)| (page_w, self.panes[ix].at_end_since()));
        let p = &mut self.panes[ix];
        // A new pane size (layout or window change) needs a new cut-out
        // for pictures drawn from one.
        let resized = p.view_mut().lay_out(rect, phys);
        if resized {
            // One that fits now is all in view again.
            p.view_mut().keep_in_view();
            let end = column.and_then(|(was, end)| {
                let now = self.panes.pages(lib, ix).and_then(|p| p.column().rows())?.3;
                self.panes[ix].reading_mut().column_mut().scroll *= now / was.max(1.0);
                end
            });
            cx.defer_in(window, move |this, _, cx| {
                this.viewer.refresh_glass(&this.base.settings, ix, cx);
                match end {
                    Some(private) => this.strip_to_end(ix, private, cx),
                    None if this.viewer.panes.in_column(&this.base.lib, ix) => {
                        this.keep_strip_within(ix, cx);
                    }
                    None => {}
                }
                this.viewer.sharpen_for_size(&mut this.base, ix, cx);
            });
        }
        let p = &mut self.panes[ix];
        if resized && p.wants_detail() {
            cx.defer_in(window, move |this, _, cx| this.viewer.update_detail(&mut this.base, ix, cx));
        }
        if resized && p.around.mode.is_some() {
            cx.defer_in(window, move |this, _, cx| this.viewer.apply_sphere(&mut this.base, ix, cx));
        }
        if let Some(v) = &p.play.video {
            v.set_target(phys.0, phys.1);
        }
    }
}

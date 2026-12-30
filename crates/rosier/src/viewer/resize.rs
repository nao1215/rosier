//! Fits what a pane shows to a new size.

use gpui::{Context, Window};

use crate::app::Rosier;

impl Rosier {
    /// Puts pane `ix` at `rect` in the window. When its size changed, what it shows is made again
    /// for `phys` physical pixels.
    pub(crate) fn place_pane(
        &mut self,
        ix: usize,
        rect: (f32, f32, f32, f32),
        phys: (u32, u32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A column's width goes with the pane, and where it is scrolled to with that.
        let column = self.strip_rows(ix).map(|(.., page_w)| (page_w, self.viewer.panes[ix].at_end_since()));
        let p = &mut self.viewer.panes[ix];
        // A new pane size (layout or window change) needs a new cut-out
        // for pictures drawn from one.
        let resized = p.lay_out(rect, phys);
        if resized {
            // One that fits now is all in view again.
            p.keep_in_view();
            let end = column.and_then(|(was, end)| {
                let now = self.strip_rows(ix)?.3;
                self.viewer.panes[ix].column_mut().scroll *= now / was.max(1.0);
                end
            });
            cx.defer_in(window, move |this, _, cx| {
                this.viewer.refresh_glass(&this.settings, ix, cx);
                match end {
                    Some(private) => this.strip_to_end(ix, private, cx),
                    None if this.viewer.strip_at(&this.lib, ix).is_some() => this.keep_strip_within(ix, cx),
                    None => {}
                }
                this.sharpen_for_size(ix, cx);
            });
        }
        let p = &mut self.viewer.panes[ix];
        if resized && p.wants_detail() {
            cx.defer_in(window, move |this, _, cx| this.update_detail(ix, cx));
        }
        if resized && p.around.mode.is_some() {
            cx.defer_in(window, move |this, _, cx| this.apply_sphere(ix, cx));
        }
        if let Some(v) = &p.video {
            v.set_target(phys.0, phys.1);
        }
    }
}

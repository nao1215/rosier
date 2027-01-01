//! What the readers of the library found out in the background, and what the lists do with it.
//! The readers say what they learned; the lists and the grid are the app's to change.

use gpui::Context;

use crate::app::Rosier;

/// What a reader of the library learned, or finished.
pub(crate) enum Learned {
    /// Dates some files were taken.
    Dates,
    /// Prompts of some pictures. `done` once all are read.
    Prompts { done: bool },
    /// The shapes of some files. `done` once all are read.
    Shapes { done: bool },
    /// The reading of shapes stopped. What the grid shows was laid out before the last came.
    ShapesStopped,
    /// Folders were given other colors or tags outside rosier.
    Attributes(crate::watch::Changed),
}

impl Learned {
    /// Has the lists and the grid show what was learned.
    pub(crate) fn show(self, app: &mut Rosier, cx: &mut Context<Rosier>) {
        match self {
            Learned::Dates => app.queues().list_by_dates(cx),
            Learned::Prompts { done } => {
                app.queues().show_prompts_found(cx);
                // Files that arrived while reading get their turn, or the deletion that waited.
                if done {
                    app.queues().read_prompts(cx);
                }
            }
            Learned::Shapes { done } => {
                app.queues().list_sizes(done, cx);
                // Files that arrived while reading get their turn.
                if done {
                    app.queues().read_shapes(cx);
                }
            }
            Learned::ShapesStopped => app.queues().list_sizes_left(cx),
            Learned::Attributes(changed) => {
                app.browser.colors.attributes_changed(&app.settings, &app.lib, &app.home, changed, cx);
            }
        }
    }
}

/// Packs the rows of a justified grid again for the shapes learned. Returns whether it did.
pub(crate) fn pack_for_shapes(app: &mut Rosier, cx: &mut Context<Rosier>) -> bool {
    if !app.browser.grid.is_justified() {
        return false;
    }
    app.browser.grid.pack_for_shapes();
    cx.notify();
    true
}

/// Whether the lists want the shapes of files still.
pub(crate) fn shapes_wanted(app: &mut Rosier) -> bool {
    app.queues().wanted().shapes()
}

/// Has the prompts that wait be read, or deleted.
pub(crate) fn read_prompts(app: &mut Rosier, cx: &mut Context<Rosier>) {
    app.queues().read_prompts(cx);
}

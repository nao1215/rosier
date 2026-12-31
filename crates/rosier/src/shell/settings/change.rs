//! What a change of the settings asks of the rest of rosier, done in one place for the settings
//! window, its reset button and the keys alike.

use gpui::Context;

use crate::app::Rosier;
use crate::prefs::Settings;

impl Rosier {
    /// Changes the settings with `f`, and does what that asks for.
    pub(crate) fn set_settings(&mut self, f: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let changes = self.base.settings.change(f);
        if changes.memory {
            self.base.pictures.tell_memory(&self.base.settings);
            self.take_thumbs(None, cx);
            for ix in 0..self.viewer.panes.len() {
                self.viewer.strip_of(&mut self.base, ix).fill(cx);
            }
            self.save_session();
        }
        if changes.tiles_of {
            self.browser.reshow(&mut self.base);
        }
        if changes.tile_playing {
            self.browser.tile_player(&mut self.base).hover(None, (0, 0), cx);
        }
        if changes.scenes {
            // The sidebar goes by the setting.
            let none = self.base.settings.scenes == crate::prefs::ScenesOf::None;
            if none && self.browser.listing().scope == crate::library::Scope::Scenes {
                self.set_scope(crate::library::Scope::All, cx);
            }
            self.browser.count_narrowed(&mut self.base);
        }
        if changes.first_book {
            self.viewer.first_book_changed(&mut self.base, cx);
        }
        if changes.file_names {
            // The status bar may still say what was done to a file by name.
            self.base.ingest.close_note();
        }
        if changes.prompts {
            self.queues().prompts_switched(cx);
        }
        cx.notify();
    }
}

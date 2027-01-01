//! What a change of the settings asks of the rest of rosier, done in one place for the settings
//! window, its reset button and the keys alike.

use gpui::Context;

use crate::app::Rosier;
use crate::features::Feature;
use crate::prefs::Settings;

impl Rosier {
    /// Changes the settings with `f`, and does what that asks for.
    pub(crate) fn set_settings(&mut self, f: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let changes = self.base.settings.change(f);
        if changes.memory {
            self.base.pictures.tell_memory(&self.base.settings);
            self.take_thumbs(None, cx);
            for ix in 0..self.viewer.panes.len() {
                self.viewer
                    .strip_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        ix,
                    )
                    .fill(cx);
            }
            self.save_session();
        }
        if changes.tiles_of {
            self.browser.reshow(&self.base.lib, &self.base.settings, &mut self.base.record, &mut self.base.tagging);
        }
        if changes.tile_playing {
            self.browser
                .tile_player(
                    &self.base.lib,
                    &self.base.settings,
                    &self.base.nav,
                    &self.base.window,
                    &self.base.pictures,
                )
                .hover(None, (0, 0), cx);
        }
        if changes.scenes {
            // The sidebar goes by the setting.
            let none = self.base.settings.scenes == crate::prefs::ScenesOf::None;
            if none && self.browser.listing().scope == crate::library::Scope::Scenes {
                self.set_scope(crate::library::Scope::All, cx);
            }
            self.browser.count_narrowed(
                &self.base.lib,
                &self.base.settings,
                self.base.record.private(),
                self.base.record.revisions(),
                &mut self.base.tagging,
            );
        }
        if changes.first_book {
            self.viewer.first_book_changed(
                &mut self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &self.base.nav,
                &mut self.base.ingest,
                &self.base.home,
                &mut self.base.window,
                &mut self.base.tagging,
                cx,
            );
        }
        if changes.file_names {
            // The status bar may still say what was done to a file by name.
            self.base.ingest.close_note();
        }
        for feature in changes.turned_off.iter() {
            turned_off(self, feature, cx);
        }
        for feature in changes.turned_on.iter() {
            turned_on(self, feature, cx);
        }
        if changes.prompts {
            self.queues().prompts_switched(cx);
        }
        cx.notify();
    }
}

/// What is left of `feature` as it is turned off. Each says it here, so that one added does not
/// build until it does. What it left on files stays.
fn turned_off(r: &mut Rosier, feature: Feature, cx: &mut Context<Rosier>) {
    match feature {
        Feature::Favorites => leave_lists(r, cx),
        Feature::Stars => {
            leave_lists(r, cx);
            r.viewer.controls.close_stars();
        }
        Feature::Tags => {
            leave_lists(r, cx);
            r.base.drop_tags();
        }
        Feature::FolderColors => r.shell.menus.close_folder_menu(),
        Feature::Boards => {
            leave_lists(r, cx);
            // What the panes showed before pictures of the board were compared comes back.
            r.back_from_board(cx);
            r.boards.put_away(&mut r.base.window, &mut r.base.ingest, &r.base.record, cx);
        }
        // A frame being grabbed is let go of as it comes.
        Feature::SeekFrames => r.viewer.panes.all_mut().for_each(|p| p.play_mut().seek_preview_mut().image = None),
    }
}

/// What `feature` asks for as it is turned on.
fn turned_on(r: &mut Rosier, feature: Feature, cx: &mut Context<Rosier>) {
    let features = r.base.settings.features();
    match feature {
        Feature::Favorites | Feature::Stars | Feature::Tags | Feature::SeekFrames => {}
        // They are read anew: a folder's may have changed meanwhile.
        Feature::FolderColors => r.browser.colors.attributes_changed(
            &r.base.settings,
            &r.base.lib,
            &r.base.home,
            crate::watch::Changed::Unknown,
            cx,
        ),
        Feature::Boards => {
            if let Some(on) = features.boards() {
                r.boards.list_boards(on, &r.base.record, &r.base.home, cx);
            }
        }
    }
}

/// Leaves the list of the library and of the panes that are of a feature turned off.
fn leave_lists(r: &mut Rosier, cx: &mut Context<Rosier>) {
    let features = r.base.settings.features();
    if features.list(r.browser.listing().scope.clone()) != r.browser.listing().scope {
        r.set_scope(crate::library::Scope::All, cx);
    }
    if r.viewer.leave_features_off(&r.base.lib, features) {
        for ix in 0..r.viewer.panes.len() {
            r.viewer
                .strip_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    ix,
                )
                .fill(cx);
        }
    }
}

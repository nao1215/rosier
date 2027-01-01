//! What rosier remembers between runs. The session is saved as it changes, and
//! the panes and the library's view come back at the next start. What is opened
//! in private mode stays out of it.

use std::path::PathBuf;

use gpui::Context;

use super::Rosier;
use crate::i18n;
use crate::jobs;
use crate::library::{Library, Scope};
use crate::navigation::Screen;
use crate::pane::{Pane, PaneSource};
use crate::prefs::ScenesOf;
use crate::session::Session;

impl crate::ingest::Ingest {
    /// Whether pane `p` shows a folder only looked at (see `looked`), or files given
    /// together, which the next start does not know of either.
    pub(crate) fn looking_at(&self, lib: &Library, p: &Pane) -> bool {
        let file = p.current().and_then(|i| lib.entries().get(i));
        p.given
            || file.is_some_and(|e| !crate::library::kept(e.id))
            // One of the library's own files is not, though another there is.
            || matches!(&p.source, Some(PaneSource::Folder(d)) if self.looks_at(d) && !lib.holds(d))
    }
}

impl Rosier {
    /// What to remember of this run (see `session`).
    pub(crate) fn session(&self) -> Session {
        let scope = self.record.private().public_scope().unwrap_or(&self.browser.listing().scope);
        let private = !self.record.private().keeps_scope(&self.lib, scope);
        let (sidebar, sidebar_w) = self.browser.sidebar.look();
        let (board, board_side) = self.boards.stand.places(&self.shell.lock);
        let look = self.viewer.look();
        Session {
            scope: if private { Scope::All } else { scope.clone() },
            kind: self.browser.listing().kind,
            orientation: self.browser.listing().orientation,
            sort: self.browser.listing().sort,
            sort_dir: self.browser.listing().dir,
            tile_size: self.browser.grid.tile_size(),
            justified: self.browser.grid.is_justified(),
            sidebar,
            light: self.window.scheme(),
            sidebar_w,
            fade: look.fade,
            sync_view: look.sync_view,
            sync_settings: look.sync_settings,
            crop_margins: look.crop_margins,
            split_wide: look.split_wide,
            settings: *self.settings,
            split: self.viewer.panes.len(),
            split_side: look.side_by_side,
            in_player: self.nav.in_player(),
            window: self.window.place(),
            board,
            board_side,
            focused: self.viewer.panes.focused(),
            panes: self.viewer.panes.to_keep(&self.lib, &self.record, &self.ingest),
        }
    }

    /// Turns private mode on or off (Ctrl+Shift+N).
    ///
    /// Going in, what was noted so far is saved first. Coming out, a pane still
    /// showing what it opened in private mode stays out of the record (see
    /// `Pane::opened_private`).
    pub(crate) fn toggle_private(&mut self, cx: &mut Context<Self>) {
        if !self.record.private().on() {
            self.viewer.panes.note_video_places(&mut self.lib, &mut self.record);
            self.browser.save_watch(&mut self.lib, &self.settings, &mut self.record, &mut self.tagging);
            self.save_session();
        }
        let turned = self.record.turn(&self.browser.listing().scope);
        // Every owner follows the turn. Each is named, so a new one does not
        // compile until it is said what becomes of it.
        let left = !turned.into_private();
        // Their lists are not for private mode.
        self.browser.count_narrowed(
            &self.lib,
            &self.settings,
            self.record.private(),
            self.record.revisions(),
            &mut self.tagging,
        );
        let Self {
            nav: _,
            lib: _,
            settings: _,
            pictures,
            input: _,
            window: _,
            ingest,
            record: _,
            home: _,
            tagging: _,
            undo,
            boards: _,
            browser,
            viewer,
            shell: _,
        } = self;
        // A video sought in private mode stands where nobody is to know. It is
        // noted again once it has played on from there.
        viewer.panes.quiet_places(left);
        if left {
            // Opened in private mode, it is not for what comes after that.
            ingest.forget_given();
            // The search box has what was typed there too.
            let search = browser.search.input().clone();
            cx.defer(move |app| search.update(app, |s, _| s.forget_steps()));
        }
        // What is looked at in private mode leaves no thumbnail on disk.
        pictures.keep_on_disk(left);
        undo.went_private(turned);
        // The boards' own, and the lock and the menus keep nothing of the mode.
        self.board_goes_private(cx);
        let text = i18n::t(if turned.into_private() { "note.private_on" } else { "note.private_off" }).to_string();
        match self.nav.screen() {
            Screen::Split => self.viewer.note_key(self.viewer.panes.focused(), text, cx),
            _ => crate::app::flash_note(&mut self.ingest, text, cx),
        }
        cx.notify();
    }

    /// Writes the session when it changed since the last write.
    ///
    /// A pane that shows a folder only looked at is written with what it showed
    /// before. Started with a file from outside and fewer panes than before, all
    /// of them stay as they were until the user chooses how many there are. In
    /// private mode only what the settings window sets is written.
    pub(crate) fn save_session(&mut self) {
        // Its panes are not back yet. What was set meanwhile is kept.
        if !self.ingest.is_loaded() || self.ingest.holds_last_session() {
            if self.record.saver().has_session() {
                let now = self.session();
                self.record.write_settings(&now);
            }
            return;
        }
        // The first screen has nothing to come back to but the board over it.
        if self.nav.onboarding() {
            let now = self.session();
            let was = self.record.saver().last_session(self.session());
            if !self.record.private().on() && self.record.saver().has_session() {
                self.record.write_session(
                    Session { board: now.board, board_side: now.board_side, window: now.window, ..was }.to_text(),
                );
            }
            return;
        }
        if self.record.private().on() {
            let now = self.session();
            return self.record.write_settings(&now);
        }
        let mut now = self.session();
        // Another rosier has the boards, and its window for them stays noted.
        if self.boards.shelf.elsewhere() {
            let was = self.record.saver().last_session(self.session());
            (now.board, now.board_side) = (was.board, was.board_side);
        }
        if let Some(at) = self.boards.stand.waits_for_next_start() {
            (now.board, now.board_side.apart) = (Some(at), true);
        }
        // While pictures of the board have the panes, what was there before is what
        // comes back.
        if self.boards.lent_panes().is_some() {
            let was = self.record.saver().last_session(self.session());
            (now.panes, now.split, now.split_side) = (was.panes, was.split, was.split_side);
            (now.focused, now.in_player) = (was.focused, was.in_player);
            return self.record.write_session(now.to_text());
        }
        self.keep_panes_before(&mut now);
        self.record.write_session(now.to_text());
    }

    /// Applies the library settings of a session. The panes wait for the
    /// library.
    pub(crate) fn apply_view(&mut self, s: &Session) {
        // As rosier starts, all that the settings go by is made after them, or here.
        let _ = self.settings.change(|now| *now = s.settings);
        // Nor is the list of a feature the settings turned off.
        let features = self.settings.features();
        self.browser.restore(s, features);
        self.viewer.restore(s);
        self.window.choose_scheme(s.light);
        // Turned off in private mode, where the list noted before stays noted.
        if self.browser.listing().scope == Scope::Scenes && self.settings.scenes == ScenesOf::None {
            self.browser.list(Scope::All, features);
        }
        self.pictures.tell_memory(&self.settings);
        self.boards.stand.restore(&s.board_side);
    }

    /// Checks, off the main thread, whether any file the last session showed is
    /// still there.
    ///
    /// If none is, the viewer is not restored, or if it already was (the
    /// library was read first), the library opens. This starts before the
    /// library is read, so the answer usually comes first.
    pub(crate) fn check_session_files(&mut self, s: &Session, cx: &mut Context<Self>) {
        let files: Vec<PathBuf> = s.panes.iter().flatten().filter_map(|p| p.file.clone()).collect();
        let check = files.clone();
        // With no file listed, none of them is gone.
        jobs::run(cx, async move { !check.is_empty() && !check.iter().any(|f| f.exists()) }, move |this, gone, cx| {
            if !gone {
                return;
            }
            this.ingest.miss_session_files();
            // Only while the viewer still shows what was restored: not
            // once the user has opened something else.
            let restored = this
                .viewer
                .panes
                .iter()
                .all(|p| crate::viewer::current_path(&this.lib, p).is_none_or(|f| files.contains(&f)));
            if !this.ingest.holds_last_session() && this.nav.in_player() && restored {
                this.screens().browse(None, cx);
            }
        });
    }
}

//! What rosier remembers between runs. The session is saved as it changes, and
//! the panes and the library's view come back at the next start. What is opened
//! in private mode stays out of it.

use std::path::PathBuf;

use gpui::Context;

use super::{Rosier, Screen};
use crate::entries::EntryIx;
use crate::library::Scope;
use crate::pane::{Pane, PaneSource};
use crate::prefs::ScenesOf;
use crate::session::{BoardSide, PaneState, Session};
use crate::{i18n, session, theme};

impl Rosier {
    /// What to remember of this run (see `session`).
    pub(crate) fn session(&self) -> Session {
        let panes = self
            .panes
            .iter()
            .map(|p| {
                // Nor a file only looked at, so the next start has no trace of it.
                if p.opened_private || self.looking_at(p) {
                    return None;
                }
                // Nor a folder a private drop added, which is forgotten on quit.
                let file = self.current_path(p);
                if matches!(&p.source, Some(PaneSource::Folder(d)) if self.in_private_source(d))
                    || file.as_ref().is_some_and(|f| self.in_private_source(f))
                {
                    return None;
                }
                Some(PaneState { source: p.source.clone()?, file, listed: p.listed, preferences: p.preferences() })
            })
            .collect();
        let scope = self.public_scope.as_ref().unwrap_or(&self.scope);
        let private = matches!(scope, Scope::Folder(d) if self.in_private_source(d));
        Session {
            scope: if private { Scope::All } else { scope.clone() },
            kind: self.kind,
            orientation: self.orientation,
            sort: self.sort,
            sort_dir: self.sort_dir,
            tile_size: self.tile_size,
            justified: self.justified,
            sidebar: self.sidebar.visible,
            light: self.scheme_choice,
            sidebar_w: self.sidebar.width,
            fade: self.fade,
            sync_view: self.sync_view,
            sync_settings: self.sync_settings,
            crop_margins: self.crop_margins,
            split_wide: self.split_wide,
            settings: self.settings,
            split: self.panes.len(),
            split_side: self.split_side,
            in_player: self.screen == Screen::Split,
            board: self.boards.place.filter(|_| self.board_shown()).map(|b| {
                let whole = |p: gpui::Pixels| f32::from(p).round() as i32;
                [whole(b.origin.x), whole(b.origin.y), whole(b.size.width), whole(b.size.height)]
            }),
            board_side: BoardSide {
                apart: self.boards.apart,
                open: self.board_docked(),
                width: self.boards.dock_w.round() as i32,
            },
            focused: self.focused,
            panes,
        }
    }

    /// Turns private mode on or off (Ctrl+Shift+N).
    ///
    /// Going in, what was noted so far is saved first. Coming out, a pane still
    /// showing what it opened in private mode stays out of the record (see
    /// `Pane::opened_private`).
    pub(crate) fn toggle_private(&mut self, cx: &mut Context<Self>) {
        if !self.private {
            self.note_video_places();
            self.save_watch();
            self.save_session();
            // Kept from an earlier private spell if the list has not been
            // changed in public since.
            self.public_scope.get_or_insert_with(|| self.scope.clone());
        }
        // A video sought in private mode stands where nobody is to know. It is
        // noted again once it has played on from there.
        for p in &mut self.panes {
            p.noted.quiet_at = p.video.as_ref().filter(|_| self.private).map(|video| video.status().0);
        }
        self.private = !self.private;
        // Their lists are not for private mode.
        self.count_narrowed();
        // Opened in private mode, it is not for what comes after that.
        if !self.private {
            self.opening.clear();
            // The search box has what was typed there too.
            let search = self.search.clone();
            cx.defer(move |app| search.update(app, |s, _| s.forget_steps()));
        }
        // What is looked at in private mode leaves no thumbnail on disk.
        self.thumbs.keep = !self.private;
        self.strip_thumbs.keep = !self.private;
        self.board_goes_private(cx);
        let text = i18n::t(if self.private { "note.private_on" } else { "note.private_off" }).to_string();
        match self.screen {
            Screen::Split => self.note_key(self.focused, text, cx),
            _ => self.flash_note(text, cx),
        }
        cx.notify();
    }

    /// Whether pane `p` shows a folder only looked at (see `looked`), or files given
    /// together, which the next start does not know of either.
    pub(crate) fn looking_at(&self, p: &Pane) -> bool {
        let file = p.current().and_then(|i| self.lib.entries.get(i));
        p.given
            || file.is_some_and(|e| !crate::library::kept(e.id))
            // One of the library's own files is not, though another there is.
            || matches!(&p.source, Some(PaneSource::Folder(d)) if self.looked.has(d) && !self.held(d))
    }

    /// Writes the session when it changed since the last write.
    ///
    /// A pane that shows a folder only looked at is written with what it showed
    /// before. Started with a file from outside and fewer panes than before, all
    /// of them stay as they were until the user chooses how many there are. In
    /// private mode only what the settings window sets is written.
    pub(crate) fn save_session(&mut self) {
        if !self.loaded || self.restore.is_some() {
            return;
        }
        // The first screen has nothing to come back to but the board over it.
        if self.screen == Screen::Onboarding {
            let now = self.session();
            let was = Session::parse(&self.saved_session, self.session());
            if !self.private && !self.saved_session.is_empty() {
                self.write_session(Session { board: now.board, board_side: now.board_side, ..was }.to_text());
            }
            return;
        }
        if self.private {
            let text = session::with_settings(&self.saved_session, &self.session());
            return self.write_session(text);
        }
        let mut now = self.session();
        // Another rosier has the boards, and its window for them stays noted.
        if self.boards.elsewhere() {
            let was = Session::parse(&self.saved_session, self.session());
            (now.board, now.board_side) = (was.board, was.board_side);
        }
        if let Some(at) = self.boards.waits {
            (now.board, now.board_side.apart) = (Some(at), true);
        }
        // While pictures of the board have the panes, what was there before is what
        // comes back.
        if self.boards.before.is_some() {
            let was = Session::parse(&self.saved_session, self.session());
            (now.panes, now.split, now.split_side) = (was.panes, was.split, was.split_side);
            (now.focused, now.in_player) = (was.focused, was.in_player);
            return self.write_session(now.to_text());
        }
        let looked: Vec<bool> = self.panes.iter().map(|p| self.looking_at(p)).collect();
        let before = looked.contains(&true).then(|| Session::parse(&self.saved_session, self.session()));
        match before {
            // Started with a file from outside, with fewer panes than before.
            Some(before) if !self.split_chosen && before.split != self.panes.len() => {
                now.in_player = before.in_player;
                now.split = before.split;
                now.split_side = before.split_side;
                now.focused = before.focused;
                now.panes = before.panes;
            }
            before => {
                self.not_back.retain(|place| !self.panes.iter().any(|p| p.place == *place && p.source.is_some()));
                let kept: Vec<bool> =
                    self.panes.iter().zip(&looked).map(|(p, l)| *l || self.not_back.contains(&p.place)).collect();
                for (ix, p) in self.panes.iter().enumerate() {
                    if kept[ix] {
                        now.panes[ix] = self.panes_before.get(&p.place).cloned();
                    } else if let Some(state) = now.panes[ix].clone() {
                        self.panes_before.insert(p.place, state);
                    } else {
                        self.panes_before.remove(&p.place);
                    }
                }
                if let Some(before) = before {
                    let others = now.panes.iter().zip(&kept).any(|(state, kept)| state.is_some() && !kept);
                    now.in_player = if others { now.in_player } else { before.in_player };
                }
            }
        }
        self.write_session(now.to_text());
    }

    fn write_session(&mut self, text: String) {
        if text == self.saved_session {
            return;
        }
        let file = session::file(&self.db_path);
        let there = std::fs::read_to_string(&file).unwrap_or_default();
        let whole = session::with_changes_of_others(&text, &self.saved_session, &there);
        if session::write(&file, &whole).is_ok() {
            self.saved_session = text;
        }
    }

    /// Applies the library settings of a session. The panes wait for the
    /// library.
    pub(crate) fn apply_view(&mut self, s: &Session) {
        self.scope = s.scope.clone();
        self.kind = s.kind;
        self.orientation = s.orientation;
        self.sort = s.sort;
        self.sort_dir = s.sort_dir;
        self.tile_size = s.tile_size.clamp(theme::TILE_MIN, theme::TILE_MAX);
        self.justified = s.justified;
        self.sidebar.visible = s.sidebar;
        self.scheme_choice = s.light;
        self.sidebar.width = s.sidebar_w.clamp(theme::SIDEBAR_MIN, theme::SIDEBAR_MAX);
        self.fade = s.fade;
        self.sync_view = s.sync_view;
        self.sync_settings = s.sync_settings;
        self.crop_margins = s.crop_margins;
        self.split_wide = s.split_wide;
        self.settings = s.settings;
        // Turned off in private mode, where the list noted before stays noted.
        if self.scope == Scope::Scenes && self.settings.scenes == ScenesOf::None {
            self.scope = Scope::All;
        }
        self.tell_memory();
        self.split_side = s.split_side;
        (self.boards.apart, self.boards.dock_w) = (s.board_side.apart, s.board_side.width as f32);
        self.panes_before = s.panes.iter().cloned().enumerate().filter_map(|(k, state)| Some((k, state?))).collect();
        self.panes = (0..s.split).map(Pane::at_place).collect();
        self.focused = s.focused.min(s.split - 1);
    }

    /// Puts the last session's panes back once the library is read, each on the
    /// file it showed if that file is still there.
    pub(super) fn restore_panes(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.restore.take() else { return };
        if let Scope::Folder(p) = &self.scope
            && !self.lib.sources.iter().any(|src| p.starts_with(&src.path))
        {
            self.scope = Scope::All;
            self.recompute_shown();
        }
        if let Scope::Folder(dir) = self.scope.clone() {
            self.reveal_folder(&dir);
        }
        // Back in the viewer only if a file it showed is still there: one
        // moved or deleted meanwhile (often a picture opened from a file
        // manager) opens the library instead. The index can still list it
        // until the rescan, which left the viewer on "Loading" for good.
        let still_there = !self.session_files_gone;
        for (ix, state) in s.panes.into_iter().enumerate() {
            let Some(state) = state else { continue };
            if ix >= self.panes.len() {
                continue;
            }
            // A pane opened from the library goes on through what the
            // library lists (restored above with its filter and order), as
            // long as its file is still in it; else through its source.
            // A RAW file that went under its JPEG since is the JPEG there.
            let file = state.file.as_ref().and_then(|f| self.lib.find(f));
            let place = |items: &[EntryIx], i: EntryIx| items.iter().position(|&k| k == i);
            let pairs = self.settings.raw_with_jpeg;
            let at = |items: &[EntryIx]| {
                file.and_then(|i| {
                    let jpeg = || self.lib.jpeg_beside(i).filter(|_| pairs).and_then(|jpeg| place(items, jpeg));
                    place(items, i).or_else(jpeg).or_else(|| place(items, self.stacks.tile_of(i)))
                })
            };
            let opened = self.stacks.opened(&self.shown);
            // The favorites, with the library on something else since, are their own
            // list again.
            let of_it = (state.source == PaneSource::Favorites) == (self.scope == Scope::Favorites);
            let listed = state.listed && of_it && at(&opened).is_some();
            let mut source = state.source;
            let mut items = if listed { opened } else { self.lib.items_for(&source) };
            // Without that list, a file it reached in another folder than the
            // one it began in is in its own folder.
            if !listed
                && at(&items).is_none()
                && let Some(folder) = file.and_then(|i| self.lib.path(i)?.parent())
            {
                let own = PaneSource::Folder(folder.to_path_buf());
                let there = self.lib.items_for(&own);
                if at(&there).is_some() {
                    (source, items) = (own, there);
                }
            }
            if items.is_empty() {
                continue;
            }
            let pos = at(&items).unwrap_or(0);
            let pane = &mut self.panes[ix];
            pane.queue.open(items, pos);
            pane.listed = listed;
            if listed {
                (pane.only.kind, pane.only.orientation) = (self.kind, self.orientation);
            }
            pane.source = Some(source);
            pane.restore_preferences(state.preferences);
            // What was playing comes back paused: a video starting by itself
            // on launch is a surprise.
            pane.paused = true;
        }
        if s.in_player && still_there && self.panes.iter().any(|p| p.source.is_some()) {
            self.screen = Screen::Split;
            self.load_waiting_panes(cx);
        }
    }

    /// Checks, off the main thread, whether any file the last session showed is
    /// still there.
    ///
    /// If none is, the viewer is not restored, or if it already was (the
    /// library was read first), the library opens. This starts before the
    /// library is read, so the answer usually comes first.
    pub(super) fn check_session_files(&mut self, s: &Session, cx: &mut Context<Self>) {
        let files: Vec<PathBuf> = s.panes.iter().flatten().filter_map(|p| p.file.clone()).collect();
        let check = files.clone();
        cx.spawn(async move |this, cx| {
            // With no file listed, none of them is gone.
            let gone = cx
                .background_executor()
                .spawn(async move { !check.is_empty() && !check.iter().any(|f| f.exists()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !gone {
                    return;
                }
                this.session_files_gone = true;
                // Only while the viewer still shows what was restored: not
                // once the user has opened something else.
                let restored = this.panes.iter().all(|p| this.current_path(p).is_none_or(|f| files.contains(&f)));
                if this.restore.is_none() && this.screen == Screen::Split && restored {
                    this.go_browse(None, cx);
                }
            });
        })
        .detach();
    }

    /// Loads what panes restored from the last session show, the first time
    /// the player is on screen.
    pub(super) fn load_waiting_panes(&mut self, cx: &mut Context<Self>) {
        self.load_waiting_beside(None, cx);
    }

    /// `load_waiting_panes`, but for pane `loading`, whose file is being read.
    pub(super) fn load_waiting_beside(&mut self, loading: Option<usize>, cx: &mut Context<Self>) {
        for ix in (0..self.panes.len()).filter(|&ix| Some(ix) != loading) {
            let p = &self.panes[ix];
            if p.frame.is_none() && p.video.is_none() && p.error.is_none() && p.current().is_some() {
                // Opened in private mode or not as it was: one still loading,
                // back from the last session or from being set aside.
                self.reload_current(ix, cx);
            }
        }
    }
}

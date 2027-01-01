//! What the panes show, as the next start of rosier puts it back.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui::Context;

use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::library::{ListOf, Scope};
use crate::lists::{JustListed, opened_from};
use crate::pane::{Pane, PaneSource};
use crate::queue::Queue;
use crate::session::{KeptList, PaneState, Session};

impl crate::viewer::panes::Panes {
    /// Has the videos note no place until they moved on from where they are, if `on`.
    pub(crate) fn quiet_places(&mut self, on: bool) {
        for p in &mut self.list {
            if on {
                p.quiet_here();
            } else {
                p.reading_mut().noted_mut().quiet_at = None;
            }
        }
    }
}

/// What is known of the panes of the last session until they are back.
#[derive(Default)]
pub(crate) struct CameBack {
    /// What each pane showed, by its place, before a file only looked at.
    pub(super) before: HashMap<usize, PaneState>,
    /// The places of the panes that stayed empty as rosier started with a file
    /// to open, which are saved with what they showed the last time.
    pub(super) not_back: HashSet<usize>,
    /// The files the last session's panes came back on, by their places. One that is gone may
    /// have been renamed since, which the first read of its folder tells.
    pub(super) files: HashMap<usize, PathBuf>,
}

impl CameBack {
    /// Has `now` keep what the panes that `looked` at a file only showed before that. Returns the
    /// panes it did so for.
    fn keep(&mut self, panes: &[Pane], looked: &[bool], now: &mut Session) -> Vec<bool> {
        self.not_back.retain(|place| !panes.iter().any(|p| p.place == *place && p.source.is_some()));
        let kept: Vec<bool> = panes.iter().zip(looked).map(|(p, l)| *l || self.not_back.contains(&p.place)).collect();
        for (ix, p) in panes.iter().enumerate() {
            if kept[ix] {
                now.panes[ix] = self.before.get(&p.place).cloned();
            } else if let Some(state) = now.panes[ix].clone() {
                self.before.insert(p.place, state);
            } else {
                self.before.remove(&p.place);
            }
        }
        kept
    }

    /// Forgets which files the panes came back on, once every folder was read again.
    pub(crate) fn forget_files(&mut self) {
        self.files.clear();
    }

    /// Notes that no pane of the last session comes back, as files given open in their place.
    pub(crate) fn none_does(&mut self) {
        self.not_back = self.before.keys().copied().collect();
    }
}

impl crate::viewer::panes::Panes {
    /// What each pane shows, for the next start.
    pub(crate) fn to_keep(
        &self,
        lib: &crate::library::Library,
        record: &crate::record::Record,
        ingest: &crate::ingest::Ingest,
    ) -> Vec<Option<PaneState>> {
        self.list
            .iter()
            .map(|p| {
                // Nor a file only looked at, so the next start has no trace of it.
                if p.opened_private || ingest.looking_at(lib, p) {
                    return None;
                }
                // Nor a folder a private drop added, which is forgotten on quit.
                let file = crate::viewer::current_path(lib, p);
                if matches!(&p.source, Some(PaneSource::Folder(d)) if record.private().in_private_source(lib, d))
                    || file.as_ref().is_some_and(|f| record.private().in_private_source(lib, f))
                {
                    return None;
                }
                // Nor the list of a folder or a tag that only private mode knows of.
                let known = |list: &&ListOf| record.private().keeps_scope(lib, &list.scope);
                let list = p.list().filter(|_| !p.private_list).filter(known).map(KeptList::from_list);
                Some(PaneState {
                    source: p.source.clone()?,
                    file,
                    // Without it the pane goes on through the folder of its file.
                    listed: p.listed && !p.private_list,
                    list,
                    preferences: p.preferences(),
                })
            })
            .collect()
    }
}

impl Rosier {
    /// Has `now` keep what the panes showed before a file only looked at.
    pub(crate) fn keep_panes_before(&mut self, now: &mut Session) {
        let looked: Vec<bool> =
            self.viewer.panes.iter().map(|p| self.base.ingest.looking_at(&self.base.lib, p)).collect();
        let before = looked.contains(&true).then(|| self.base.record.saver().last_session(self.session()));
        match before {
            // Started with a file from outside, with fewer panes than before.
            Some(before) if !self.viewer.panes.split_chosen && before.split != self.viewer.panes.len() => {
                now.in_player = before.in_player;
                now.split = before.split;
                now.split_side = before.split_side;
                now.focused = before.focused;
                now.panes = before.panes;
            }
            before => {
                let kept = self.viewer.came_back.keep(&self.viewer.panes, &looked, now);
                if let Some(before) = before {
                    let others = now.panes.iter().zip(&kept).any(|(state, kept)| state.is_some() && !kept);
                    now.in_player = if others { now.in_player } else { before.in_player };
                }
            }
        }
    }

    /// Puts the last session's panes back once the library is read, each on the
    /// file it showed if that file is still there.
    pub(crate) fn restore_panes(&mut self, mut just: Option<JustListed>, cx: &mut Context<Self>) {
        let Some(s) = self.base.ingest.take_last_session() else { return };
        if let Scope::Folder(p) = &self.browser.listing().scope
            && !self.base.lib.sources().iter().any(|src| p.starts_with(&src.path))
        {
            self.browser.list(Scope::All, self.base.settings.features());
            just = Some(self.browser.recompute_shown(
                &self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &mut self.base.tagging,
            ));
        }
        if let Scope::Folder(dir) = self.browser.listing().scope.clone() {
            self.browser.sidebar.reveal_folder(&self.base.lib, &dir);
        }
        // Back in the viewer only if a file it showed is still there: one
        // moved or deleted meanwhile (often a picture opened from a file
        // manager) opens the library instead. The index can still list it
        // until the rescan, which left the viewer on "Loading" for good.
        let still_there = !self.base.ingest.session_files_gone();
        // Two panes often have the same list. That of the grid was `just` made.
        let grid = just.and_then(|just| self.browser.just_tiled(just));
        let mut made: Vec<(ListOf, Vec<EntryIx>)> =
            grid.map(|(grid, _)| (grid.list.clone(), grid.files())).into_iter().collect();
        let features = self.base.settings.features();
        for (ix, state) in s.panes.into_iter().enumerate() {
            let Some(state) = state else { continue };
            if ix >= self.viewer.panes.len() {
                continue;
            }
            // A pane opened from the library goes on through what the
            // library lists (restored above with its filter and order), as
            // long as its file is still in it; else through its source.
            // A RAW file that went under its JPEG since is the JPEG there.
            let file = state.file.as_ref().and_then(|f| self.base.lib.find(f));
            let place = |items: &[EntryIx], i: EntryIx| items.iter().position(|&k| k == i);
            let pairs = self.base.settings.raw_with_jpeg;
            let at = |items: &[EntryIx]| {
                file.and_then(|i| {
                    let jpeg = || self.base.lib.jpeg_beside(i).filter(|_| pairs).and_then(|jpeg| place(items, jpeg));
                    place(items, i).or_else(jpeg).or_else(|| place(items, self.browser.tiles.tile_of(i)))
                })
            };
            // Its own list, whatever the library shows. A session of an older version has the
            // library's, but for the favorites with something else there. One of a feature turned
            // off is gone, and the pane goes through its folder.
            let prompts = self.base.settings.search_prompts;
            let list = state.list.map(|list| list.into_list(prompts));
            let had = list.is_some();
            let folder = || state.file.as_deref().and_then(Path::parent).map(Path::to_path_buf);
            let Some((mut source, list)) = features.pane(state.source, list, folder) else { continue };
            let shown = self.browser.listing().clone();
            let of_it = (source == PaneSource::Favorites) == (shown.scope == Scope::Favorites);
            let list = list.or_else(|| (of_it && !had).then_some(shown));
            let list = list.filter(|_| state.listed).map(|list| {
                let known = made.iter().find(|(of, _)| *of == list).map(|(_, files)| files.clone());
                let mut files = known.unwrap_or_else(|| {
                    let files = opened_from(&self.base.lib, &self.base.settings, &list);
                    made.push((list.clone(), files.clone()));
                    files
                });
                // It may be found by its prompt, which is not read yet.
                if prompts && !list.query.is_empty() && at(&files).is_none() {
                    let any = ListOf { query: Default::default(), ..list.clone() };
                    let known: std::collections::HashSet<EntryIx> = files.iter().copied().chain(file).collect();
                    let mut order = self.base.lib.list(&any);
                    order.retain(|i| known.contains(i));
                    let mut queue = Queue::default();
                    queue.open(files, 0);
                    queue.take_in(&order);
                    files = queue.items;
                }
                (list, files)
            });
            let list = list.filter(|(_, files)| at(files).is_some());
            let (list, files) = list.unzip();
            let listed = files.is_some();
            let mut items = files.unwrap_or_else(|| self.base.lib.items_for(&source));
            // Without that list, a file it reached in another folder than the
            // one it began in is in its own folder.
            if !listed
                && at(&items).is_none()
                && let Some(folder) = file.and_then(|i| self.base.lib.path(i)?.parent())
            {
                let own = PaneSource::Folder(folder.to_path_buf());
                let there = self.base.lib.items_for(&own);
                if at(&there).is_some() {
                    (source, items) = (own, there);
                }
            }
            if items.is_empty() {
                continue;
            }
            let pos = at(&items).unwrap_or(0);
            let pane = &mut self.viewer.panes[ix];
            pane.list_mut().open_again(source, items, pos, list);
            pane.restore_preferences(state.preferences);
            // What was playing comes back paused: a video starting by itself
            // on launch is a surprise.
            pane.play_mut().open_paused(true);
            if let Some(file) = state.file {
                self.viewer.came_back.files.insert(self.viewer.panes[ix].place, file);
            }
        }
        if s.in_player && still_there && self.viewer.panes.iter().any(|p| p.source.is_some()) {
            self.screens().go(crate::navigation::To::Player(crate::navigation::Enter::Restored), cx);
        }
    }
}

impl crate::viewer::Viewer {
    /// Loads what panes restored from the last session show, the first time
    /// the player is on screen.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn load_waiting_panes(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        cx: &mut Context<Rosier>,
    ) {
        self.load_waiting_beside(lib, settings, record, nav, ingest, home, window, tagging, None, cx);
    }

    /// `load_waiting_panes`, but for pane `loading`, whose file is being read.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn load_waiting_beside(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        loading: Option<usize>,
        cx: &mut Context<Rosier>,
    ) {
        for ix in (0..self.panes.len()).filter(|&ix| Some(ix) != loading) {
            let p = &self.panes[ix];
            if p.screen.frame.is_none() && p.play.video.is_none() && p.notes.error.is_none() && p.current().is_some() {
                // Opened in private mode or not as it was: one still loading,
                // back from the last session or from being set aside.
                self.opener_of(lib, settings, record, nav, ingest, home, window, tagging, ix).reload(cx);
            }
        }
    }
}

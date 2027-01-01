//! The library sidebar's rows, and moving through them with the keys as in VS
//! Code's Explorer.
//!
//! Tab goes between the sidebar and the tiles, and Up and Down move. Right
//! opens a folder or goes into it, and Left closes it or goes up to the folder
//! above. Enter shows the folder and C opens its colors.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::Context;

use crate::app::Rosier;
use crate::assets::Icon;
use crate::browser::Browser;
use crate::library::{Library, Scope, SideFolder};
use crate::prefs::Settings;
use crate::tagging::Tagging;
use crate::theme;

/// A row of the sidebar the keys can move to.
#[derive(Debug, PartialEq)]
pub(crate) struct SideRow {
    pub scope: Scope,
    /// 0 for the lists and the library folders, then a level per row.
    pub depth: usize,
    /// Whether it has folders to list under it, one level down, while it is
    /// open.
    has_subfolders: bool,
    open: bool,
}

/// How wide the sidebar is, what is open in it and where its cursor is.
pub(crate) struct Sidebar {
    /// Whether the user wants it shown (Ctrl+B).
    pub(crate) visible: bool,
    /// The board beside the library leaves no room for it (see `sidebar_drawn`).
    pub(crate) gives_way: bool,
    pub(crate) width: f32,
    /// The width drawn in the window's current size (`theme::sidebar_fit`).
    pub(crate) shown_width: f32,
    /// Where the pointer went down on its edge and the width then, while the
    /// edge is dragged.
    pub(crate) drag: Option<(f32, f32)>,
    /// The width the pointer asks for while the edge is dragged, before the
    /// limits. Let go under `SIDEBAR_CLOSE`, the sidebar closes.
    pub(crate) pull: f32,
    /// Its scroll position, kept while the viewer is open. The sidebar is not
    /// drawn there and would start again at the top.
    pub(crate) scroll: gpui::ScrollHandle,
    /// The row the cursor is on while the sidebar has the keys (Tab).
    pub(crate) cursor: Option<Scope>,
    /// Set when the keys moved the cursor, so that it scrolls into view.
    pub(crate) cursor_moved: bool,
    /// Folders whose subfolders are listed under them.
    pub(crate) open: HashSet<PathBuf>,
    /// Library folders whose folders are not listed under them. They are
    /// open until closed, unlike the folders in them.
    closed: HashSet<PathBuf>,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            visible: true,
            gives_way: false,
            width: theme::SIDEBAR_W,
            shown_width: theme::SIDEBAR_W,
            drag: None,
            pull: theme::SIDEBAR_W,
            scroll: gpui::ScrollHandle::new(),
            cursor: None,
            cursor_moved: false,
            open: HashSet::new(),
            closed: HashSet::new(),
        }
    }
}

impl Sidebar {
    /// Shows it or hides it.
    pub(crate) fn toggle(&mut self) {
        self.visible = !self.visible;
    }

    /// Takes hold of its edge at `x`.
    pub(crate) fn hold_edge(&mut self, x: f32) {
        (self.drag, self.pull) = (Some((x, self.shown_width)), self.shown_width);
    }

    /// Has its width follow the pointer at `x`.
    pub(crate) fn pull_edge(&mut self, x: f32) {
        if let Some((from_x, from_w)) = self.drag {
            self.pull = from_w + x - from_x;
            self.width = self.pull.clamp(theme::SIDEBAR_MIN, theme::SIDEBAR_MAX);
        }
    }

    /// Lets go of its edge. Pulled well past the narrowest width it closes, as its button closes
    /// it, and opens again at the width it had before.
    pub(crate) fn let_go_of_edge(&mut self) {
        if let Some((_, from_w)) = self.drag.take()
            && self.pull < theme::SIDEBAR_CLOSE
        {
            (self.width, self.visible) = (from_w, false);
        }
    }

    /// Puts the cursor on the row of `scope`.
    pub(crate) fn put_cursor(&mut self, scope: Scope) {
        self.cursor = Some(scope);
    }

    /// Gives the keys back to the tiles.
    pub(crate) fn give_keys_back(&mut self) {
        self.cursor = None;
    }

    /// Whether the folders in the library folder `dir` are listed under it.
    pub(crate) fn source_open(&self, dir: &Path) -> bool {
        !self.closed.contains(dir)
    }

    /// Opens the folders from the library folder `source` down to `dir`, so that `dir` is listed.
    pub(crate) fn reveal(&mut self, dir: &Path, source: &Path) {
        if dir != source {
            self.closed.remove(source);
        }
        let above = dir.ancestors().skip(1).take_while(|d| *d != source);
        self.open.extend(above.map(Path::to_path_buf));
    }

    /// Lists the folders in `dir` under it, or stops listing them.
    fn set_open(&mut self, dir: &Path, is_source: bool, open: bool) {
        // `closed` holds library folders, `open` all others.
        let (set, holds) = if is_source { (&mut self.closed, !open) } else { (&mut self.open, open) };
        if holds {
            set.insert(dir.to_path_buf());
        } else {
            set.remove(dir);
        }
    }

    /// The folders listed under the library folder `si`, with their index
    /// among its folders. It lists none while the folder is closed.
    pub(crate) fn tree_rows<'a>(&self, lib: &'a Library, si: usize) -> Vec<(usize, &'a SideFolder)> {
        match lib.sources().get(si) {
            Some(src) if self.source_open(&src.path) => lib.listed_folders(si, &self.open),
            _ => Vec::new(),
        }
    }

    /// Whether the sidebar has a row for the folder `dir`, as `side_rows` lists
    /// them, without counting the lists above them.
    pub(crate) fn lists_folder(&self, lib: &Library, dir: &Path) -> bool {
        lib.sources()
            .iter()
            .enumerate()
            .any(|(si, src)| src.path == dir || self.tree_rows(lib, si).iter().any(|(_, f)| f.path == dir))
    }

    /// Lists the folders in the sidebar folder `dir` under it, or stops
    /// listing them. Closed, it takes the keys' cursor from a row inside
    /// it, which is no longer listed.
    fn set_folder_open(&mut self, lib: &Library, dir: &Path, open: bool) {
        let source = lib.is_source(dir);
        self.set_open(dir, source, open);
        if !open
            && let Some(Scope::Folder(at)) = &self.cursor
            && at != dir
            && at.starts_with(dir)
        {
            self.put_cursor(Scope::Folder(dir.to_path_buf()));
        }
    }

    /// Opens or closes a sidebar folder with its arrow.
    pub(crate) fn toggle_folder(&mut self, lib: &Library, dir: &Path) {
        let open = if lib.is_source(dir) { self.source_open(dir) } else { self.open.contains(dir) };
        self.set_folder_open(lib, dir, !open);
    }

    /// Where the cursor is among `rows`.
    ///
    /// A folder sharing its subfolder's row is on that row. For a folder no
    /// longer listed (one above it was closed) it is the nearest folder above
    /// it that is.
    fn cursor_at(&self, lib: &Library, rows: &[SideRow]) -> usize {
        let Some(cursor) = &self.cursor else { return 0 };
        if let Some(k) = rows.iter().position(|r| r.scope == *cursor) {
            return k;
        }
        let Scope::Folder(p) = cursor else { return 0 };
        // A folder that is neither a library folder nor in the tree shares
        // the first row inside it.
        let shared = rows.iter().position(|r| matches!(&r.scope, Scope::Folder(d) if d.starts_with(p) && d != p));
        if let Some(k) = shared
            && !lib.is_source(p)
            && !lib.side_folders().iter().flatten().any(|f| f.path == *p)
        {
            return k;
        }
        rows.iter()
            .enumerate()
            .filter(|(_, r)| matches!(&r.scope, Scope::Folder(d) if p.starts_with(d)))
            .max_by_key(|(_, r)| r.depth)
            .map_or(0, |(k, _)| k)
    }

    /// Whether the sidebar is there if it has room, and how wide.
    pub(crate) fn look(&self) -> (bool, f32) {
        (self.visible, self.width)
    }

    pub(crate) fn toggle_by_key(&mut self) {
        self.toggle();
        self.give_keys_back();
    }

    /// Whether the keys go to the sidebar.
    pub(crate) fn has_keys(&self) -> bool {
        self.cursor.is_some() && self.is_drawn()
    }

    /// Opens the sidebar folders between `dir` and its source, so `dir` is
    /// listed.
    pub(crate) fn reveal_folder(&mut self, lib: &Library, dir: &Path) {
        let Some(si) = lib.source_of(dir) else { return };
        self.reveal(dir, &lib.sources()[si].path);
    }
}

impl Browser {
    /// How many files are hidden, for the row at the foot of the sidebar. None
    /// when it has none and does not list them.
    pub(crate) fn side_hidden_files(&self, lib: &Library) -> Option<usize> {
        let n = match &self.narrowed {
            Some(n) => n.lists.hidden,
            None => lib.list_counts(self.listing.kind).hidden,
        };
        (n > 0 || self.listing.scope == Scope::Hidden).then_some(n)
    }
}

/// Whether the library folder `si` has folders in it to list.
pub(crate) fn source_has_folders(lib: &Library, si: usize) -> bool {
    lib.side_folders().get(si).is_some_and(|folders| !folders.is_empty())
}

/// What the rows of the sidebar are made of, besides the library screen's own state.
#[derive(Clone, Copy)]
pub(crate) struct SideOf<'a> {
    pub(crate) lib: &'a Library,
    pub(crate) settings: &'a Settings,
    pub(crate) tagging: &'a Tagging,
    /// How many boards the list of them has (see `Boards::listed`).
    pub(crate) boards: usize,
}

impl<'a> SideOf<'a> {
    pub(crate) fn new(
        lib: &'a Library,
        settings: &'a Settings,
        tagging: &'a Tagging,
        boards: &crate::boards::Boards,
        private: &crate::private_mode::PrivateMode,
    ) -> Self {
        Self { lib, settings, tagging, boards: boards.listed(private) }
    }
}

impl Browser {
    /// The lists at the top of the sidebar, with the id, icon, label and count
    /// of each.
    ///
    /// What people chose themselves comes first, and then what is left to watch
    /// or read. All, Favorites and Rated are always there. Not finished shows
    /// once there is a video or book to finish, and Continue once there is one
    /// to continue. Each of these also shows while it is the open list.
    pub(crate) fn side_lists(&self, of: SideOf<'_>) -> Vec<(Scope, &'static str, Icon, &'static str, usize)> {
        let lib = of.lib;
        let counted = lib.list_counts(self.listing.kind);
        let n = self.narrowed.as_ref().map_or(&counted, |n| &n.lists);
        let all = lib.count_in_sources(self.listing.kind);
        let all = self.narrowed.as_ref().map_or(all, |n| n.all);
        let boards = of.boards;
        let lists = [
            (Scope::All, "side-all", Icon::Library, "side.all", all, true),
            (Scope::Boards, "side-boards", Icon::Board, "side.boards", boards, false),
            (Scope::Favorites, "side-fav", Icon::Heart, "side.favorites", n.favorites, true),
            (Scope::Rated, "side-rated", Icon::Star, "side.rated", n.rated, true),
            (Scope::Scenes, "side-scenes", Icon::Scenes, "side.scenes", self.scenes.scene_count(), false),
            (Scope::Unfinished, "side-unfinished", Icon::CircleDashed, "side.unfinished", n.unfinished, false),
            (Scope::Continue, "side-continue", Icon::Play, "side.continue", n.continued, false),
        ];
        // Those of a feature turned off are not there.
        let features = of.settings.features();
        lists
            .into_iter()
            .filter(|(scope, ..)| features.list(scope.clone()) == *scope)
            .filter(|(scope, _, _, _, n, always)| *always || *n > 0 || self.listing.scope == *scope)
            .map(|(scope, id, ic, label, n, _)| (scope, id, ic, label, n))
            .collect()
    }

    /// The rows the sidebar shows, top to bottom.
    pub(crate) fn side_rows(&self, of: SideOf<'_>) -> Vec<SideRow> {
        let mut rows: Vec<SideRow> = self
            .side_lists(of)
            .into_iter()
            .map(|(scope, ..)| SideRow { scope, depth: 0, has_subfolders: false, open: false })
            .collect();
        for (si, src) in of.lib.sources().iter().enumerate() {
            let folders = self.sidebar.tree_rows(of.lib, si);
            rows.push(SideRow {
                scope: Scope::Folder(src.path.clone()),
                depth: 0,
                has_subfolders: source_has_folders(of.lib, si),
                open: self.sidebar.source_open(&src.path),
            });
            rows.extend(folders.into_iter().map(|(_, f)| SideRow {
                scope: Scope::Folder(f.path.clone()),
                depth: f.depth,
                has_subfolders: f.has_subfolders,
                open: self.sidebar.open.contains(&f.path),
            }));
        }
        let tags = of.tagging.counts.iter().filter(|_| of.settings.features().tags().is_some());
        let tags = tags.map(|(name, _)| Scope::Tag(name.clone()));
        let hidden = self.side_hidden_files(of.lib).map(|_| Scope::Hidden);
        let lists = tags.chain(hidden);
        rows.extend(lists.map(|scope| SideRow { scope, depth: 0, has_subfolders: false, open: false }));
        rows
    }

    /// Tab in the library gives the keys to the sidebar, starting on the
    /// list or folder shown, or back to the tiles.
    pub(crate) fn toggle_side_focus(&mut self, of: SideOf<'_>) {
        self.sidebar.cursor = match self.sidebar.cursor {
            Some(_) => None,
            None if self.sidebar.is_drawn() => Some(self.listing.scope.clone()),
            None => None,
        };
        self.settle_side_cursor(of);
        self.sidebar.cursor_moved = true;
    }

    /// Puts the cursor on the row that shows its folder. A folder sharing a
    /// row with its subfolder (opened from the status bar) or inside a
    /// closed one has no row of its own.
    pub(crate) fn settle_side_cursor(&mut self, of: SideOf<'_>) {
        if self.sidebar.cursor.is_some() {
            let rows = self.side_rows(of);
            if !rows.is_empty() {
                let at = self.sidebar.cursor_at(of.lib, &rows);
                self.sidebar.put_cursor(rows[at].scope.clone());
            }
        }
    }
}

impl Rosier {
    /// Handles a key while the sidebar has the keys. False if it is not one of
    /// its keys, so the key does what it does elsewhere.
    pub(crate) fn side_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let rows = self.browser.side_rows(SideOf::new(
            &self.lib,
            &self.settings,
            &self.tagging,
            &self.boards,
            self.record.private(),
        ));
        if rows.is_empty() {
            return false;
        }
        let at = self.browser.sidebar.cursor_at(&self.lib, &rows);
        let row = &rows[at];
        let to = match key {
            "up" => at.saturating_sub(1),
            "down" => (at + 1).min(rows.len() - 1),
            "home" => 0,
            "end" => rows.len() - 1,
            "right" if row.has_subfolders && !row.open => {
                if let Scope::Folder(p) = &row.scope {
                    self.browser.sidebar.set_folder_open(&self.lib, &p.clone(), true);
                }
                at
            }
            "right" if row.has_subfolders => at + 1,
            "right" => at,
            "left" if row.has_subfolders && row.open => {
                if let Scope::Folder(p) = &row.scope {
                    self.browser.sidebar.set_folder_open(&self.lib, &p.clone(), false);
                }
                at
            }
            // Up to the folder above: the nearest row before it a level up.
            "left" if row.depth > 0 => rows[..at].iter().rposition(|r| r.depth < row.depth).unwrap_or(at),
            "left" => at,
            "enter" => {
                let scope = row.scope.clone();
                self.set_scope(scope, cx);
                return true;
            }
            "c" => {
                let Scope::Folder(dir) = &row.scope else { return false };
                self.browser.sidebar.put_cursor(row.scope.clone());
                self.overlays().open_color_menu(dir.clone(), cx);
                self.browser.sidebar.cursor_moved = true;
                return true;
            }
            _ => return false,
        };
        let sidebar = &mut self.browser.sidebar;
        (sidebar.cursor, sidebar.cursor_moved) = (Some(rows[to].scope.clone()), true);
        true
    }
}

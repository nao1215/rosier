//! The library sidebar's rows, and moving through them with the keys as in VS
//! Code's Explorer.
//!
//! Tab goes between the sidebar and the tiles, and Up and Down move. Right
//! opens a folder or goes into it, and Left closes it or goes up to the folder
//! above. Enter shows the folder and C opens its colors.

use std::path::Path;

use gpui::Context;

use super::Rosier;
use crate::assets::Icon;
use crate::library::{Scope, SideFolder};

/// A row of the sidebar the keys can move to.
#[derive(Debug, PartialEq)]
pub(crate) struct SideRow {
    pub scope: Scope,
    /// 0 for the lists and the library folders, then a level per row.
    pub depth: usize,
    /// Whether it has folders to list under it, one level down, while it is
    /// open.
    pub has_subfolders: bool,
    pub open: bool,
}

impl Rosier {
    /// The lists at the top of the sidebar, with the id, icon, label and count
    /// of each.
    ///
    /// What people chose themselves comes first, and then what is left to watch
    /// or read. All, Favorites and Rated are always there. Not finished shows
    /// once there is a video or book to finish, and Continue once there is one
    /// to continue. Each of these also shows while it is the open list.
    pub(crate) fn side_lists(&self) -> Vec<(Scope, &'static str, Icon, &'static str, usize)> {
        let lib = &self.lib;
        let counted = lib.list_counts(self.kind);
        let n = self.narrowed.as_ref().map_or(&counted, |n| &n.lists);
        let all = lib.source_counts.iter().map(|c| c.of(self.kind)).sum();
        let all = self.narrowed.as_ref().map_or(all, |n| n.all);
        // Private mode has a board of its own, which is in no list.
        let boards = if self.private { 0 } else { self.boards.list.len() };
        let lists = [
            (Scope::All, "side-all", Icon::Library, "side.all", all, true),
            (Scope::Boards, "side-boards", Icon::Board, "side.boards", boards, false),
            (Scope::Favorites, "side-fav", Icon::Heart, "side.favorites", n.favorites, true),
            (Scope::Rated, "side-rated", Icon::Star, "side.rated", n.rated, true),
            (Scope::Scenes, "side-scenes", Icon::Scenes, "side.scenes", self.scene_count(), false),
            (Scope::Unfinished, "side-unfinished", Icon::CircleDashed, "side.unfinished", n.unfinished, false),
            (Scope::Continue, "side-continue", Icon::Play, "side.continue", n.continued, false),
        ];
        lists
            .into_iter()
            .filter(|(scope, _, _, _, n, always)| *always || *n > 0 || self.scope == *scope)
            .map(|(scope, id, ic, label, n, _)| (scope, id, ic, label, n))
            .collect()
    }

    /// How many files are hidden, for the row at the foot of the sidebar. None
    /// when it has none and does not list them.
    pub(crate) fn side_hidden_files(&self) -> Option<usize> {
        let n = match &self.narrowed {
            Some(n) => n.lists.hidden,
            None => self.lib.list_counts(self.kind).hidden,
        };
        (n > 0 || self.scope == Scope::Hidden).then_some(n)
    }

    /// The rows the sidebar shows, top to bottom.
    pub(crate) fn side_rows(&self) -> Vec<SideRow> {
        let mut rows: Vec<SideRow> = self
            .side_lists()
            .into_iter()
            .map(|(scope, ..)| SideRow { scope, depth: 0, has_subfolders: false, open: false })
            .collect();
        for (si, src) in self.lib.sources.iter().enumerate() {
            let folders = self.tree_rows(si);
            rows.push(SideRow {
                scope: Scope::Folder(src.path.clone()),
                depth: 0,
                has_subfolders: self.source_has_folders(si),
                open: !self.closed_sources.contains(&src.path),
            });
            rows.extend(folders.into_iter().map(|(_, f)| SideRow {
                scope: Scope::Folder(f.path.clone()),
                depth: f.depth,
                has_subfolders: f.has_subfolders,
                open: self.open_folders.contains(&f.path),
            }));
        }
        let tags = self.tagging.counts.iter().map(|(name, _)| Scope::Tag(name.clone()));
        let hidden = self.side_hidden_files().map(|_| Scope::Hidden);
        let lists = tags.chain(hidden);
        rows.extend(lists.map(|scope| SideRow { scope, depth: 0, has_subfolders: false, open: false }));
        rows
    }

    /// The folders listed under the library folder `si`, with their index
    /// among its folders. It lists none while the folder is closed.
    pub(crate) fn tree_rows(&self, si: usize) -> Vec<(usize, &SideFolder)> {
        match self.lib.sources.get(si) {
            Some(src) if !self.closed_sources.contains(&src.path) => self.lib.listed_folders(si, &self.open_folders),
            _ => Vec::new(),
        }
    }

    /// Whether the library folder `si` has folders in it to list.
    pub(crate) fn source_has_folders(&self, si: usize) -> bool {
        self.lib.side_folders.get(si).is_some_and(|folders| !folders.is_empty())
    }

    /// Whether the sidebar has a row for the folder `dir`, as `side_rows` lists
    /// them, without counting the lists above them.
    pub(crate) fn side_lists_folder(&self, dir: &Path) -> bool {
        self.lib
            .sources
            .iter()
            .enumerate()
            .any(|(si, src)| src.path == dir || self.tree_rows(si).iter().any(|(_, f)| f.path == dir))
    }

    /// Whether the folders in the sidebar folder `dir` are listed under it.
    fn folder_open(&self, dir: &Path) -> bool {
        if self.lib.sources.iter().any(|s| s.path == dir) {
            !self.closed_sources.contains(dir)
        } else {
            self.open_folders.contains(dir)
        }
    }

    /// Lists the folders in the sidebar folder `dir` under it, or stops
    /// listing them. Closed, it takes the keys' cursor from a row inside
    /// it, which is no longer listed.
    fn set_folder_open(&mut self, dir: &Path, open: bool) {
        let source = self.lib.sources.iter().any(|s| s.path == dir);
        match (source, open) {
            (true, true) => {
                self.closed_sources.remove(dir);
            }
            (true, false) => {
                self.closed_sources.insert(dir.to_path_buf());
            }
            (false, true) => {
                self.open_folders.insert(dir.to_path_buf());
            }
            (false, false) => {
                self.open_folders.remove(dir);
            }
        }
        if !open
            && let Some(Scope::Folder(at)) = &self.side_cursor
            && at != dir
            && at.starts_with(dir)
        {
            self.side_cursor = Some(Scope::Folder(dir.to_path_buf()));
        }
    }

    /// Opens or closes a sidebar folder with its arrow.
    pub(crate) fn toggle_open_folder(&mut self, dir: &Path) {
        self.set_folder_open(dir, !self.folder_open(dir));
    }

    /// Tab in the library gives the keys to the sidebar, starting on the
    /// list or folder shown, or back to the tiles.
    pub(crate) fn toggle_side_focus(&mut self) {
        self.side_cursor = match self.side_cursor {
            Some(_) => None,
            None if self.sidebar_drawn() => Some(self.scope.clone()),
            None => None,
        };
        self.settle_side_cursor();
        self.side_cursor_moved = true;
    }

    /// Puts the cursor on the row that shows its folder. A folder sharing a
    /// row with its subfolder (opened from the status bar) or inside a
    /// closed one has no row of its own.
    pub(crate) fn settle_side_cursor(&mut self) {
        if self.side_cursor.is_some() {
            let rows = self.side_rows();
            if !rows.is_empty() {
                let at = self.side_cursor_at(&rows);
                self.side_cursor = Some(rows[at].scope.clone());
            }
        }
    }

    /// Handles a key while the sidebar has the keys. False if it is not one of
    /// its keys, so the key does what it does elsewhere.
    pub(crate) fn side_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let rows = self.side_rows();
        if rows.is_empty() {
            return false;
        }
        let at = self.side_cursor_at(&rows);
        let row = &rows[at];
        let to = match key {
            "up" => at.saturating_sub(1),
            "down" => (at + 1).min(rows.len() - 1),
            "home" => 0,
            "end" => rows.len() - 1,
            "right" if row.has_subfolders && !row.open => {
                if let Scope::Folder(p) = &row.scope {
                    self.set_folder_open(&p.clone(), true);
                }
                at
            }
            "right" if row.has_subfolders => at + 1,
            "right" => at,
            "left" if row.has_subfolders && row.open => {
                if let Scope::Folder(p) = &row.scope {
                    self.set_folder_open(&p.clone(), false);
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
                self.side_cursor = Some(row.scope.clone());
                self.open_color_menu(dir.clone(), cx);
                self.side_cursor_moved = true;
                return true;
            }
            _ => return false,
        };
        self.side_cursor = Some(rows[to].scope.clone());
        self.side_cursor_moved = true;
        true
    }

    /// Where the cursor is among `rows`.
    ///
    /// A folder sharing its subfolder's row is on that row. For a folder no
    /// longer listed (one above it was closed) it is the nearest folder above
    /// it that is.
    fn side_cursor_at(&self, rows: &[SideRow]) -> usize {
        let Some(cursor) = &self.side_cursor else { return 0 };
        if let Some(k) = rows.iter().position(|r| r.scope == *cursor) {
            return k;
        }
        let Scope::Folder(p) = cursor else { return 0 };
        // A folder that is neither a library folder nor in the tree shares
        // the first row inside it.
        let shared = rows.iter().position(|r| matches!(&r.scope, Scope::Folder(d) if d.starts_with(p) && d != p));
        if let Some(k) = shared
            && !self.lib.sources.iter().any(|s| s.path == *p)
            && !self.lib.side_folders.iter().flatten().any(|f| f.path == *p)
        {
            return k;
        }
        rows.iter()
            .enumerate()
            .filter(|(_, r)| matches!(&r.scope, Scope::Folder(d) if p.starts_with(d)))
            .max_by_key(|(_, r)| r.depth)
            .map_or(0, |(k, _)| k)
    }
}

//! Putting tags on the tiles chosen, and making, renaming and deleting tags.

use gpui::{Context, Entity, Pixels, Point, Window, prelude::*};

use super::{Mark, Rosier, Screen};
use crate::i18n;
use crate::library::Scope;
use crate::search::{SearchEvent, SearchInput};
use crate::tags::{Change, named};

/// What the name that is written is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Writes {
    /// A new tag for the tiles chosen.
    ForChosen,
    /// A new one that no file has yet.
    New,
    Rename(String),
}

/// The menu of a tag in the sidebar.
pub(crate) struct TagMenu {
    pub name: String,
    pub at: Point<Pixels>,
    pub cursor: Option<usize>,
    /// "Delete" was chosen once, and asks again.
    pub sure: bool,
}

impl TagMenu {
    pub(crate) const RENAME: usize = 0;
    pub(crate) const DELETE: usize = 1;
}

/// What the open list of tags is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TagsOf {
    /// The tiles chosen.
    Tiles,
    /// The file that pane shows.
    Pane(usize, std::path::PathBuf),
}

/// What of the tags is open on screen.
#[derive(Default)]
pub(crate) struct Tagging {
    /// The list of tags is open, for these files.
    pub open: Option<TagsOf>,
    pub cursor: Option<usize>,
    pub writing: Option<(Writes, Entity<SearchInput>)>,
    pub menu: Option<TagMenu>,
    /// The tag whose × was clicked once, and asks again.
    pub sure: Option<String>,
    /// Every tag for the sidebar, with how many files it lists. None is any tag.
    pub counts: Vec<(Option<String>, usize)>,
    pub scroll: gpui::ScrollHandle,
    /// The video that came to its end while its tags were open, by its generation. It goes
    /// on to the next once they close, unless it plays again.
    pub ended: Option<u64>,
    /// Those made in private mode since the start.
    pub private: Vec<String>,
    /// The star under the pointer among those for the tiles chosen.
    pub star_over: Option<u8>,
}

impl Tagging {
    /// Closes the menus. A name that is written in the sidebar is none.
    pub(super) fn close(&mut self) {
        (self.open, self.cursor, self.menu, self.sure) = (None, None, None, None);
        self.writing.take_if(|(what, _)| *what == Writes::ForChosen);
    }
}

impl Rosier {
    /// Counts the files of every tag anew, under the filters.
    pub(super) fn count_tags(&mut self) {
        self.tagging.counts = self.tag_counts();
    }

    /// The counts as they are now.
    pub(crate) fn tag_counts(&self) -> Vec<(Option<String>, usize)> {
        self.lib.count_tags(self.kind, self.orientation)
    }

    /// How many of the tiles chosen have the tag `name`, as all, some or none.
    pub(crate) fn tag_on_chosen(&self, chosen: &[usize], name: &str) -> Option<bool> {
        let on = |i: &usize| self.lib.entries.get(*i).is_some_and(|e| self.lib.tags.is_on(e.id, name));
        let n = chosen.iter().filter(|i| on(i)).count();
        if n == 0 { Some(false) } else { (n == chosen.len()).then_some(true) }
    }

    /// Opens the tags for the tiles chosen, or for the selected one, which is chosen by it. With
    /// no tag yet the name of the first can be written at once.
    pub(crate) fn open_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tiles_picked.is_empty() {
            let Some(path) = self.selected.and_then(|i| self.lib.path(i)) else { return };
            self.tiles_picked.insert(path.to_path_buf());
            self.tiles_from = Some(path.to_path_buf());
        }
        self.open_tag_list(TagsOf::Tiles, window, cx);
    }

    /// Opens the tags for the file pane `ix` shows, if the library keeps it.
    pub(crate) fn open_pane_tags(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let kept = |i: &usize| self.lib.entries.get(*i).is_some_and(|e| crate::library::kept(e.id));
        let Some(path) = self.mark_target(ix).filter(kept).and_then(|i| self.lib.path(i)) else { return };
        self.open_tag_list(TagsOf::Pane(ix, path.to_path_buf()), window, cx);
    }

    fn open_tag_list(&mut self, of: TagsOf, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus();
        // Asked for by hand, it shows even right after an item of an empty pane's row was
        // opened.
        self.recent_clicked = None;
        self.tagging.open = Some(of);
        if self.lib.tags.is_empty() {
            self.write_tag(Writes::ForChosen, window, cx);
        }
        cx.notify();
    }

    /// Whether the tags for the file of pane `ix` are open.
    pub(crate) fn pane_tags_open(&self, ix: usize) -> bool {
        matches!(&self.tagging.open, Some(TagsOf::Pane(at, _)) if *at == ix)
    }

    /// The files the open list of tags is for.
    pub(crate) fn files_to_tag(&self) -> Vec<usize> {
        match &self.tagging.open {
            Some(TagsOf::Pane(_, path)) => self.lib.find(path).into_iter().collect(),
            _ => self.tiles_to_mark(),
        }
    }

    /// Has the name of a tag be written.
    pub(crate) fn write_tag(&mut self, what: Writes, window: &mut Window, cx: &mut Context<Self>) {
        self.tagging.menu = None;
        if what != Writes::ForChosen {
            self.close_menus();
        }
        let back = self.focus.clone();
        let input = cx.new(|cx| {
            let mut input = SearchInput::new(i18n::t("tag.name").into(), back, cx).in_dialog();
            input.start_with(if let Writes::Rename(name) = &what { name } else { "" });
            input
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        cx.subscribe(&input, |this, input, ev, cx| {
            // One let go of already.
            if !this.tagging.writing.as_ref().is_some_and(|(_, now)| *now == input) {
                return;
            }
            match ev {
                SearchEvent::Confirm => this.finish_tag(true, cx),
                SearchEvent::Leave => this.finish_tag(false, cx),
                _ => {}
            }
        })
        .detach();
        self.tagging.writing = Some((what, input));
        cx.notify();
    }

    /// Ends the writing of a tag's name. With `keep` the tag is made or renamed.
    pub(crate) fn finish_tag(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some((what, input)) = self.tagging.writing.take() else { return };
        self.keys_back = true;
        cx.notify();
        let Some(name) = named(&input.read(cx).written()).filter(|_| keep) else {
            // Nothing else is in a list without tags.
            self.tagging.open.take_if(|_| self.lib.tags.is_empty());
            return;
        };
        let there = self.lib.tags.like(&name);
        match what {
            Writes::ForChosen => {
                let name = there.unwrap_or(name);
                self.make_tag(&name);
                self.tag_chosen(&name, true, cx);
            }
            Writes::New => {
                if there.is_none() {
                    self.make_tag(&name);
                }
            }
            Writes::Rename(from) if from == name => {}
            Writes::Rename(from) => {
                // Onto another one the two would be one for good.
                if there.is_some_and(|there| there != from) {
                    return self.flash_note(i18n::tf("tag.taken", &[("name", name)]), cx);
                }
                if self.scope == Scope::Tag(Some(from.clone())) {
                    self.scope = Scope::Tag(Some(name.clone()));
                }
                if self.sidebar.cursor == Some(Scope::Tag(Some(from.clone()))) {
                    self.sidebar.cursor = Some(Scope::Tag(Some(name.clone())));
                }
                self.tagging.private.iter_mut().filter(|n| **n == from).for_each(|n| n.clone_from(&name));
                self.change_tag(Change::Rename { from, to: name });
            }
        }
        self.count_tags();
    }

    fn make_tag(&mut self, name: &str) {
        if self.private {
            self.tagging.private.push(name.into());
        }
        self.change_tag(Change::New { name: name.into(), private: self.private });
    }

    pub(crate) fn change_tag(&mut self, change: Change) -> bool {
        let changed = self.lib.tags.change(&change);
        if changed {
            self.save(Mark::Tag(change));
            self.narrowed_stale = true;
        }
        changed
    }

    /// Puts the tag `name` on all files the list is for, or takes it off them.
    pub(crate) fn tag_chosen(&mut self, name: &str, on: bool, cx: &mut Context<Self>) {
        let mut files = self.files_to_tag();
        let raws: Vec<usize> = files.iter().flat_map(|&i| self.raws_with(i)).collect();
        files.extend(raws);
        for i in files {
            let Some(id) = self.lib.entries.get(i).map(|e| e.id) else { continue };
            self.change_tag(Change::Put { id, name: name.into(), on });
        }
        self.tags_changed(cx);
    }

    fn tags_changed(&mut self, cx: &mut Context<Self>) {
        if matches!(self.scope, Scope::Tag(_)) {
            self.recompute_keeping_place();
        }
        cx.notify();
    }

    /// Deletes the tag `name` once its × is clicked a second time.
    pub(crate) fn delete_tag_if_sure(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.tagging.sure.as_deref() == Some(name) {
            self.tagging.sure = None;
            self.delete_tag(name, cx);
        } else {
            self.tagging.sure = Some(name.into());
        }
        cx.notify();
    }

    pub(crate) fn delete_tag(&mut self, name: &str, cx: &mut Context<Self>) {
        self.change_tag(Change::Delete(name.into()));
        self.leave_gone_tag();
        self.count_tags();
        self.tags_changed(cx);
    }

    /// Leaves the list of a tag that is no more, here or by another rosier.
    pub(crate) fn leave_gone_tag(&mut self) {
        let gone = |scope: &Scope| match scope {
            Scope::Tag(Some(name)) => !self.lib.tags.has(name),
            Scope::Tag(None) => self.lib.tags.is_empty(),
            _ => false,
        };
        let to = if self.lib.tags.is_empty() { Scope::All } else { Scope::Tag(None) };
        let (list, side) = (self.loaded && gone(&self.scope), self.sidebar.cursor.as_ref().is_some_and(gone));
        if side {
            self.sidebar.cursor = Some(to.clone());
        }
        if list {
            self.scope = to;
            self.lib.lingering.clear();
            self.selected = None;
            self.recompute_shown();
        }
    }

    /// Opens the menu of the tag `name` where a right-click asked for it.
    pub(crate) fn open_tag_menu(&mut self, name: String, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.close_menus();
        self.tagging.menu = Some(TagMenu { name, at, cursor: None, sure: false });
        cx.notify();
    }

    /// Does what row `row` of the open tag's menu says. Deleting asks once more.
    pub(crate) fn pick_tag_menu_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.tagging.menu else { return };
        if row == TagMenu::DELETE && !std::mem::replace(&mut menu.sure, true) {
            return cx.notify();
        }
        let Some(TagMenu { name, .. }) = self.tagging.menu.take() else { return };
        if row == TagMenu::RENAME {
            self.write_tag(Writes::Rename(name), window, cx);
        } else {
            self.delete_tag(&name, cx);
        }
    }

    /// Puts the tag `name` on the files the list is for, or takes it off once all have it.
    pub(crate) fn pick_tag(&mut self, name: &str, cx: &mut Context<Self>) {
        // Another rosier may have deleted it since the list was drawn.
        if self.lib.tags.has(name) {
            let on = self.tag_on_chosen(&self.files_to_tag(), name) != Some(true);
            self.tag_chosen(name, on, cx);
        }
    }

    /// Handles a key while the tags or the menu of one are open.
    pub(crate) fn tags_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let last = if self.tagging.menu.is_some() { TagMenu::DELETE } else { self.lib.tags.names().len() };
        let of_menu = self.tagging.menu.is_some();
        let cursor = match &mut self.tagging.menu {
            Some(menu) => &mut menu.cursor,
            None => &mut self.tagging.cursor,
        };
        match key {
            "down" => *cursor = Some(cursor.map_or(0, |k| (k + 1).min(last))),
            "up" => *cursor = Some(cursor.map_or(last, |k| k.saturating_sub(1))),
            "enter" | "space" => {
                let Some(k) = *cursor else { return };
                if of_menu {
                    return self.pick_tag_menu_row(k, window, cx);
                }
                // After the last comes the row for a new one.
                match self.lib.tags.names().get(k) {
                    Some(name) => self.pick_tag(name, cx),
                    None => self.write_tag(Writes::ForChosen, window, cx),
                }
            }
            "t" if !of_menu => _ = self.close_menus(),
            _ => return,
        }
        if let Some(k) = self.tagging.cursor.filter(|_| !of_menu) {
            self.tagging.scroll.scroll_to_item(k);
        }
        cx.notify();
    }

    /// Closes the open list of tags, whatever was begun in it. A name half written gives the
    /// keys back.
    pub(super) fn drop_tag_list(&mut self) {
        self.keys_back |= matches!(self.tagging.writing, Some((Writes::ForChosen, _)));
        self.tagging.close();
    }

    /// Closes what of the tags has nothing to be about any more, as a rescan or another
    /// screen can bring.
    pub(super) fn settle_tagging(&mut self) {
        let browse = self.screen == Screen::Browse && !matches!(self.scope, Scope::Boards | Scope::Scenes);
        let chosen = browse && !self.tiles_picked.is_empty();
        if !chosen {
            self.tagging.star_over = None;
        }
        let there = match &self.tagging.open {
            Some(TagsOf::Tiles) => chosen,
            // Not once the pane went on to another file.
            Some(TagsOf::Pane(ix, path)) => {
                let shows = self.panes.get(*ix).and_then(|p| p.current()).and_then(|i| self.lib.path(i));
                self.screen == Screen::Split && shows == Some(path.as_path())
            }
            None => false,
        };
        if !there && self.tagging.open.is_some() {
            self.drop_tag_list();
        }
        let side = self.screen == Screen::Browse && self.sidebar_drawn();
        if !side {
            self.tagging.writing.take_if(|(what, _)| *what != Writes::ForChosen);
        }
        let tags = &self.lib.tags;
        self.tagging.menu.take_if(|menu| !side || !tags.has(&menu.name));
    }
}

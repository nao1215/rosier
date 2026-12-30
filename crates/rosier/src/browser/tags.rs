//! Putting tags on the tiles chosen, and making, renaming and deleting tags.

use gpui::{Context, Entity, Pixels, Point, Window, prelude::*};

use crate::app::{Base, Rosier, Screen};
use crate::browser::Browser;
use crate::entries::EntryIx;
use crate::i18n;
use crate::library::{Library, Scope};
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
    pub(crate) fn close_list(&mut self) {
        (self.open, self.cursor) = (None, None);
    }

    pub(crate) fn close_menu(&mut self) {
        self.menu = None;
    }

    /// Takes note that the pointer came on star `n` or left it.
    pub(crate) fn over_star(&mut self, n: u8, on: bool) {
        if on {
            self.star_over = Some(n);
        } else {
            self.star_over.take_if(|at| *at == n);
        }
    }

    pub(crate) fn leave_stars(&mut self) {
        self.star_over = None;
    }

    /// Closes the menus. A name that is written in the sidebar is none.
    pub(crate) fn close(&mut self) {
        (self.open, self.cursor, self.menu, self.sure) = (None, None, None, None);
        self.writing.take_if(|(what, _)| *what == Writes::ForChosen);
    }

    /// Whether the tags for the file of pane `ix` are open.
    pub(crate) fn open_for_pane(&self, ix: usize) -> bool {
        matches!(&self.open, Some(TagsOf::Pane(at, _)) if *at == ix)
    }

    /// Whether the list of tags or the menu of one is open.
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some() || self.menu.is_some()
    }

    /// The pane whose tags are open.
    pub(crate) fn pane(&self) -> Option<usize> {
        match self.open {
            Some(TagsOf::Pane(ix, _)) => Some(ix),
            _ => None,
        }
    }

    /// The tags made in private mode since the start.
    pub(crate) fn made_in_private(&self) -> &[String] {
        &self.private
    }

    /// Notes that the video `generation` ended under its open tags. The next one waits for them.
    pub(crate) fn ended_under(&mut self, generation: u64) {
        self.ended = Some(generation);
    }

    /// Notes that the video `generation` plays on.
    pub(crate) fn plays_on(&mut self, generation: u64) {
        self.ended.take_if(|ended| *ended == generation);
    }

    /// The video that ended under its tags, once those are closed.
    pub(crate) fn take_ended(&mut self) -> Option<u64> {
        self.ended.take_if(|_| self.open.is_none())
    }
}

impl Browser {
    /// The counts as they are now.
    pub(crate) fn tag_counts(&self, lib: &Library) -> Vec<(Option<String>, usize)> {
        lib.count_tags(self.listing.kind, self.listing.orientation)
    }

    /// The files the open list of tags is for.
    fn files_to_tag(&self, lib: &Library) -> Vec<EntryIx> {
        match &self.tagging.open {
            Some(TagsOf::Pane(_, path)) => lib.find(path).into_iter().collect(),
            _ => self.tiles.tiles_to_mark(lib),
        }
    }
}

impl Browser {
    /// Counts the files of every tag anew, under the filters.
    pub(crate) fn count_tags(&mut self, lib: &Library) {
        self.tagging.counts = self.tag_counts(lib);
    }
}

impl Base {
    /// How many of the tiles chosen have the tag `name`, as all, some or none.
    pub(crate) fn tag_on_chosen(&self, chosen: &[EntryIx], name: &str) -> Option<bool> {
        let on = |i: &EntryIx| self.lib.entries().get(*i).is_some_and(|e| self.lib.marks.tags().is_on(e.id, name));
        let n = chosen.iter().filter(|i| on(i)).count();
        if n == 0 { Some(false) } else { (n == chosen.len()).then_some(true) }
    }
}

impl Rosier {
    /// Opens the tags for the tiles chosen, or for the selected one, which is chosen by it. With
    /// no tag yet the name of the first can be written at once.
    pub(crate) fn open_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.browser.tiles.picks.files.is_empty() {
            let Some(path) = self.browser.tiles.selected.and_then(|i| self.base.lib.path(i)) else { return };
            self.browser.tiles.picks.files.insert(path.to_path_buf());
            self.browser.tiles.picks.begin_range(path);
        }
        self.open_tag_list(TagsOf::Tiles, window, cx);
    }

    /// Opens the tags for the file pane `ix` shows, if the library keeps it.
    pub(crate) fn open_pane_tags(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let kept = |i: &EntryIx| self.base.lib.entries().get(*i).is_some_and(|e| crate::library::kept(e.id));
        let Some(path) = self
            .viewer
            .panes
            .pages(&self.base.lib, ix)
            .and_then(|p| p.mark_target())
            .filter(kept)
            .and_then(|i| self.base.lib.path(i))
        else {
            return;
        };
        self.open_tag_list(TagsOf::Pane(ix, path.to_path_buf()), window, cx);
    }

    fn open_tag_list(&mut self, of: TagsOf, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus();
        // Asked for by hand, it shows even right after an item of an empty pane's row was
        // opened.
        self.viewer.recent.forget_click();
        self.browser.tagging.open = Some(of);
        if self.base.lib.marks.tags().is_empty() {
            self.write_tag(Writes::ForChosen, window, cx);
        }
        cx.notify();
    }

    /// Has the name of a tag be written.
    pub(crate) fn write_tag(&mut self, what: Writes, window: &mut Window, cx: &mut Context<Self>) {
        self.browser.tagging.close_menu();
        if what != Writes::ForChosen {
            self.close_menus();
        }
        let back = self.base.window.focus().clone();
        let input = cx.new(|cx| {
            let mut input = SearchInput::new(i18n::t("tag.name").into(), back, cx).in_dialog();
            input.start_with(if let Writes::Rename(name) = &what { name } else { "" });
            input
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        cx.subscribe(&input, |this, input, ev, cx| {
            // One let go of already.
            if !this.browser.tagging.writing.as_ref().is_some_and(|(_, now)| *now == input) {
                return;
            }
            match ev {
                SearchEvent::Confirm => this.finish_tag(true, cx),
                SearchEvent::Leave => this.finish_tag(false, cx),
                _ => {}
            }
        })
        .detach();
        self.browser.tagging.writing = Some((what, input));
        cx.notify();
    }

    /// Ends the writing of a tag's name. With `keep` the tag is made or renamed.
    pub(crate) fn finish_tag(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some((what, input)) = self.browser.tagging.writing.take() else { return };
        self.base.window.give_keys_back();
        cx.notify();
        let Some(name) = named(&input.read(cx).written()).filter(|_| keep) else {
            // Nothing else is in a list without tags.
            self.browser.tagging.open.take_if(|_| self.base.lib.marks.tags().is_empty());
            return;
        };
        let there = self.base.lib.marks.tags().like(&name);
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
                    return self.base.flash_note(i18n::tf("tag.taken", &[("name", name)]), cx);
                }
                self.rename_tag(from, name);
            }
        }
        self.browser.count_tags(&self.base.lib);
    }

    fn make_tag(&mut self, name: &str) {
        if self.base.saver.private() {
            self.browser.tagging.private.push(name.into());
        }
        self.change_tag(Change::New { name: name.into(), private: self.base.saver.private() });
    }

    /// Gives the tag `from` the name `to`, which no other has. Its list stays open.
    pub(crate) fn rename_tag(&mut self, from: String, to: String) {
        let (was, now) = (Scope::Tag(Some(from.clone())), Scope::Tag(Some(to.clone())));
        if self.browser.listing.scope == was {
            self.browser.list(now.clone());
        }
        if self.browser.sidebar.cursor.as_ref() == Some(&was) {
            self.browser.sidebar.put_cursor(now.clone());
        }
        let public = self.base.saver.public_scope_mut();
        let of_panes = self.viewer.panes.all_mut().filter_map(|p| Some(&mut p.list_mut()?.scope));
        public.into_iter().chain(of_panes).filter(|scope| **scope == was).for_each(|scope| *scope = now.clone());
        self.browser.tagging.private.iter_mut().filter(|n| **n == from).for_each(|n| n.clone_from(&to));
        self.change_tag(Change::Rename { from, to });
    }

    pub(crate) fn change_tag(&mut self, change: Change) {
        if let Some(marked) = self.base.lib.change_tags(change) {
            self.marked(marked);
        }
    }

    /// Puts the tag `name` on all files the list is for, or takes it off them.
    pub(crate) fn tag_chosen(&mut self, name: &str, on: bool, cx: &mut Context<Self>) {
        let mut files = self.browser.files_to_tag(&self.base.lib);
        let raws: Vec<EntryIx> =
            files.iter().flat_map(|&i| self.browser.raws_with(&self.base.lib, &self.base.settings, i)).collect();
        files.extend(raws);
        for i in files {
            let Some(id) = self.base.lib.entries().get(i).map(|e| e.id) else { continue };
            self.change_tag(Change::Put { id, name: name.into(), on });
        }
        self.tags_changed(cx);
    }

    fn tags_changed(&mut self, cx: &mut Context<Self>) {
        if matches!(self.browser.listing.scope, Scope::Tag(_)) {
            self.recompute_keeping_place();
        }
        cx.notify();
    }

    /// Deletes the tag `name` once its × is clicked a second time.
    pub(crate) fn delete_tag_if_sure(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.browser.tagging.sure.as_deref() == Some(name) {
            self.browser.tagging.sure = None;
            self.delete_tag(name, cx);
        } else {
            self.browser.tagging.sure = Some(name.into());
        }
        cx.notify();
    }

    pub(crate) fn delete_tag(&mut self, name: &str, cx: &mut Context<Self>) {
        self.change_tag(Change::Delete(name.into()));
        self.leave_gone_tag(cx);
        self.browser.count_tags(&self.base.lib);
        self.tags_changed(cx);
    }

    /// Leaves the list of a tag that is no more, here or by another rosier.
    pub(crate) fn leave_gone_tag(&mut self, cx: &mut Context<Self>) {
        let gone = |scope: &Scope| match scope {
            Scope::Tag(Some(name)) => !self.base.lib.marks.tags().has(name),
            Scope::Tag(None) => self.base.lib.marks.tags().is_empty(),
            _ => false,
        };
        let to = if self.base.lib.marks.tags().is_empty() { Scope::All } else { Scope::Tag(None) };
        let (list, side) = (
            self.base.ingest.is_loaded() && gone(&self.browser.listing.scope),
            self.browser.sidebar.cursor.as_ref().is_some_and(gone),
        );
        if side {
            self.browser.sidebar.put_cursor(to.clone());
        }
        if list {
            self.browser.list(to);
            self.base.lib.marks.settle_hidden();
            self.panes_leave_out_hidden(cx);
            self.browser.tiles.deselect();
            self.recompute_shown();
        }
    }

    /// Opens the menu of the tag `name` where a right-click asked for it.
    pub(crate) fn open_tag_menu(&mut self, name: String, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.close_menus();
        self.browser.tagging.menu = Some(TagMenu { name, at, cursor: None, sure: false });
        cx.notify();
    }

    /// Does what row `row` of the open tag's menu says. Deleting asks once more.
    pub(crate) fn pick_tag_menu_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.browser.tagging.menu else { return };
        if row == TagMenu::DELETE && !std::mem::replace(&mut menu.sure, true) {
            return cx.notify();
        }
        let Some(TagMenu { name, .. }) = self.browser.tagging.menu.take() else { return };
        if row == TagMenu::RENAME {
            self.write_tag(Writes::Rename(name), window, cx);
        } else {
            self.delete_tag(&name, cx);
        }
    }

    /// Puts the tag `name` on the files the list is for, or takes it off once all have it.
    pub(crate) fn pick_tag(&mut self, name: &str, cx: &mut Context<Self>) {
        // Another rosier may have deleted it since the list was drawn.
        if self.base.lib.marks.tags().has(name) {
            let on = self.base.tag_on_chosen(&self.browser.files_to_tag(&self.base.lib), name) != Some(true);
            self.tag_chosen(name, on, cx);
        }
    }

    /// Handles a key while the tags or the menu of one are open.
    pub(crate) fn tags_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let last = if self.browser.tagging.menu.is_some() {
            TagMenu::DELETE
        } else {
            self.base.lib.marks.tags().names().len()
        };
        let of_menu = self.browser.tagging.menu.is_some();
        let cursor = match &mut self.browser.tagging.menu {
            Some(menu) => &mut menu.cursor,
            None => &mut self.browser.tagging.cursor,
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
                match self.base.lib.marks.tags().names().get(k) {
                    Some(name) => self.pick_tag(name, cx),
                    None => self.write_tag(Writes::ForChosen, window, cx),
                }
            }
            "t" if !of_menu => _ = self.close_menus(),
            _ => return,
        }
        if let Some(k) = self.browser.tagging.cursor.filter(|_| !of_menu) {
            self.browser.tagging.scroll.scroll_to_item(k);
        }
        cx.notify();
    }

    /// Closes what of the tags has nothing to be about any more, as a rescan or another
    /// screen can bring.
    pub(crate) fn settle_tagging(&mut self) {
        let browse =
            self.base.screen == Screen::Browse && !matches!(self.browser.listing.scope, Scope::Boards | Scope::Scenes);
        let chosen = browse && !self.browser.tiles.picks.files.is_empty();
        if !chosen {
            self.browser.tagging.leave_stars();
        }
        let there = match &self.browser.tagging.open {
            Some(TagsOf::Tiles) => chosen,
            // Not once the pane went on to another file.
            Some(TagsOf::Pane(ix, path)) => {
                let shows = self.viewer.panes.get(*ix).and_then(|p| p.current()).and_then(|i| self.base.lib.path(i));
                self.base.screen == Screen::Split && shows == Some(path.as_path())
            }
            None => false,
        };
        if !there && self.browser.tagging.open.is_some() {
            self.browser.drop_tag_list(&mut self.base);
        }
        let side = self.base.screen == Screen::Browse && self.browser.sidebar.is_drawn();
        if !side {
            self.browser.tagging.writing.take_if(|(what, _)| *what != Writes::ForChosen);
        }
        let tags = &self.base.lib.marks.tags();
        self.browser.tagging.menu.take_if(|menu| !side || !tags.has(&menu.name));
    }
}

impl Browser {
    /// Closes the open list of tags, whatever was begun in it. A name half written gives the
    /// keys back.
    pub(crate) fn drop_tag_list(&mut self, base: &mut Base) {
        if matches!(self.tagging.writing, Some((Writes::ForChosen, _))) {
            base.window.give_keys_back();
        }
        self.tagging.close();
    }
}

//! Putting tags on the tiles chosen, and making, renaming and deleting tags.

use gpui::{Context, Window, prelude::*};

use crate::app::Rosier;
use crate::both::Marker;
use crate::browser::Browser;
use crate::entries::EntryIx;
use crate::features::{On, Tags};
use crate::i18n;
use crate::ingest::Ingest;
use crate::library::{Library, Scope};
use crate::prefs::Settings;
use crate::record::Record;
use crate::search::{SearchEvent, SearchInput};
use crate::tagging::{TagMenu, Tagging, TagsOf, Writes};
use crate::tags::{Change, named};

impl Browser {
    /// The files the open list of tags is for.
    fn files_to_tag(&self, lib: &Library, tagging: &Tagging) -> Vec<EntryIx> {
        match &tagging.open {
            Some(TagsOf::Pane(_, path)) => lib.find(path).into_iter().collect(),
            _ => self.tiles.tiles_to_mark(lib),
        }
    }
}

impl Browser {
    /// Counts the files of every tag anew, under the filters.
    pub(crate) fn count_tags(&self, lib: &Library, tagging: &mut Tagging) {
        tagging.counts = lib.count_tags(self.listing.kind, self.listing.orientation);
    }
}

/// How many of the tiles chosen have the tag `name`, as all, some or none.
pub(crate) fn tag_on_chosen(lib: &Library, chosen: &[EntryIx], name: &str) -> Option<bool> {
    let on = |i: &EntryIx| lib.entries().get(*i).is_some_and(|e| lib.marks.tags().is_on(e.id, name));
    let n = chosen.iter().filter(|i| on(i)).count();
    if n == 0 { Some(false) } else { (n == chosen.len()).then_some(true) }
}

impl Rosier {
    /// Opens the tags for the tiles chosen, or for the selected one, which is chosen by it. With
    /// no tag yet the name of the first can be written at once.
    pub(crate) fn open_tags(&mut self, on: On<Tags>, window: &mut Window, cx: &mut Context<Self>) {
        if self.browser.tiles.picks.files.is_empty() {
            let Some(path) = self.browser.tiles.selected.and_then(|i| self.base.lib.path(i)) else { return };
            self.browser.tiles.picks.files.insert(path.to_path_buf());
            self.browser.tiles.picks.from = Some(path.to_path_buf());
        }
        self.open_tag_list(on, TagsOf::Tiles, window, cx);
    }

    /// Opens the tags for the file pane `ix` shows, if the library keeps it.
    pub(crate) fn open_pane_tags(&mut self, on: On<Tags>, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.viewer.panes.pages(&self.base.lib, ix).and_then(|p| p.tag_target());
        let Some(path) = target.and_then(|i| self.base.lib.path(i)) else { return };
        self.open_tag_list(on, TagsOf::Pane(ix, path.to_path_buf()), window, cx);
    }

    fn open_tag_list(&mut self, on: On<Tags>, of: TagsOf, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus();
        // Asked for by hand, it shows even right after an item of an empty pane's row was
        // opened.
        self.viewer.recent.forget_click();
        self.base.tagging.open = Some(of);
        if self.base.lib.marks.tags().is_empty() {
            self.write_tag(on, Writes::ForChosen, window, cx);
        }
        cx.notify();
    }

    /// Has the name of a tag be written.
    pub(crate) fn write_tag(&mut self, _: On<Tags>, what: Writes, window: &mut Window, cx: &mut Context<Self>) {
        self.base.tagging.menu = None;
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
            if !this.base.tagging.writing.as_ref().is_some_and(|(_, now)| *now == input) {
                return;
            }
            match ev {
                SearchEvent::Confirm => this.marker().finish_tag(true, cx),
                SearchEvent::Leave => this.marker().finish_tag(false, cx),
                _ => {}
            }
        })
        .detach();
        self.base.tagging.writing = Some((what, input));
        cx.notify();
    }

    /// Does what row `row` of the open tag's menu says. Deleting asks once more.
    pub(crate) fn pick_tag_menu_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(on) = self.base.settings.features().tags() else { return };
        let Some(menu) = &mut self.base.tagging.menu else { return };
        if row == TagMenu::DELETE && !std::mem::replace(&mut menu.sure, true) {
            return cx.notify();
        }
        let Some(TagMenu { name, .. }) = self.base.tagging.menu.take() else { return };
        if row == TagMenu::RENAME {
            self.write_tag(on, Writes::Rename(name), window, cx);
        } else {
            self.marker().delete_tag(&name, cx);
        }
    }

    /// Handles a key while the tags or the menu of one are open.
    pub(crate) fn tags_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(on) = self.base.settings.features().tags() else { return };
        let last =
            if self.base.tagging.menu.is_some() { TagMenu::DELETE } else { self.base.lib.marks.tags().names().len() };
        let of_menu = self.base.tagging.menu.is_some();
        let cursor = match &mut self.base.tagging.menu {
            Some(menu) => &mut menu.cursor,
            None => &mut self.base.tagging.cursor,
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
                    Some(name) => self.browser.pick_tag(
                        on,
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &mut self.base.tagging,
                        &self.base.ingest,
                        name,
                        cx,
                    ),
                    None => self.write_tag(on, Writes::ForChosen, window, cx),
                }
            }
            "t" if !of_menu => _ = self.close_menus(),
            _ => return,
        }
        if let Some(k) = self.base.tagging.cursor.filter(|_| !of_menu) {
            self.base.tagging.scroll.scroll_to_item(k);
        }
        cx.notify();
    }
}

impl Browser {
    fn make_tag(&mut self, lib: &mut Library, record: &mut Record, ingest: &Ingest, name: &str) {
        record.private_mut().tag_made(name);
        let marked = lib.change_tags(Change::New { name: name.into(), private: record.private().on() });
        record.keep(lib, marked, ingest.reads_library());
    }

    /// Puts the tag `name` on all files the list is for, or takes it off them.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn tag_chosen(
        &mut self,
        _: On<Tags>,
        lib: &mut Library,
        settings: &Settings,
        record: &mut Record,
        tagging: &mut Tagging,
        ingest: &Ingest,
        name: &str,
        on: bool,
        cx: &mut Context<Rosier>,
    ) {
        let mut files = self.files_to_tag(lib, tagging);
        let raws: Vec<EntryIx> = files.iter().flat_map(|&i| self.raws_with(lib, settings, i)).collect();
        files.extend(raws);
        for i in files {
            let Some(id) = lib.entries().get(i).map(|e| e.id) else { continue };
            let marked = lib.change_tags(Change::Put { id, name: name.into(), on });
            record.keep(lib, marked, ingest.reads_library());
        }
        self.tags_changed(lib, settings, record, tagging, cx);
    }

    fn tags_changed(
        &mut self,
        lib: &Library,
        settings: &Settings,
        record: &mut Record,
        tagging: &mut Tagging,
        cx: &mut Context<Rosier>,
    ) {
        if matches!(self.listing.scope, Scope::Tag(_)) {
            self.recompute_keeping_place(lib, settings, record, tagging);
        }
        cx.notify();
    }

    /// Puts the tag `name` on the files the list is for, or takes it off once all have it.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn pick_tag(
        &mut self,
        tags: On<Tags>,
        lib: &mut Library,
        settings: &Settings,
        record: &mut Record,
        tagging: &mut Tagging,
        ingest: &Ingest,
        name: &str,
        cx: &mut Context<Rosier>,
    ) {
        // Another rosier may have deleted it since the list was drawn.
        if lib.marks.tags().has(name) {
            let on = tag_on_chosen(lib, &self.files_to_tag(lib, tagging), name) != Some(true);
            self.tag_chosen(tags, lib, settings, record, tagging, ingest, name, on, cx);
        }
    }
}

impl Marker<'_> {
    /// Ends the writing of a tag's name. With `keep` the tag is made or renamed.
    pub(crate) fn finish_tag(&mut self, keep: bool, cx: &mut Context<Rosier>) {
        let Some((what, input)) = self.base.tagging.writing.take() else { return };
        self.base.window.give_keys_back();
        cx.notify();
        // The tags turned off while it was written make nothing of it.
        let tags = self.base.settings.features().tags();
        let Some((on, name)) = tags.zip(named(&input.read(cx).written()).filter(|_| keep)) else {
            // Nothing else is in a list without tags.
            self.base.tagging.open.take_if(|_| self.base.lib.marks.tags().is_empty());
            return;
        };
        let there = self.base.lib.marks.tags().like(&name);
        match what {
            Writes::ForChosen => {
                let name = there.unwrap_or(name);
                self.browser.make_tag(&mut self.base.lib, &mut self.base.record, &self.base.ingest, &name);
                self.browser.tag_chosen(
                    on,
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &mut self.base.tagging,
                    &self.base.ingest,
                    &name,
                    true,
                    cx,
                );
            }
            Writes::New => {
                if there.is_none() {
                    self.browser.make_tag(&mut self.base.lib, &mut self.base.record, &self.base.ingest, &name);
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
        self.browser.count_tags(&self.base.lib, &mut self.base.tagging);
    }

    /// Gives the tag `from` the name `to`, which no other has. Its list stays open.
    pub(crate) fn rename_tag(&mut self, from: String, to: String) {
        let (was, now) = (Scope::Tag(Some(from.clone())), Scope::Tag(Some(to.clone())));
        if self.browser.listing.scope == was {
            self.browser.list(now.clone(), self.base.settings.features());
        }
        if self.browser.sidebar.cursor.as_ref() == Some(&was) {
            self.browser.sidebar.put_cursor(now.clone());
        }
        let public = self.base.record.private_mut().public_scope_mut();
        let of_panes = self.viewer.panes.all_mut().filter_map(|p| Some(&mut p.list_mut().opened_from_mut()?.scope));
        public.into_iter().chain(of_panes).filter(|scope| **scope == was).for_each(|scope| *scope = now.clone());
        self.base.record.private_mut().tag_renamed(&from, &to);
        let marked = self.base.lib.change_tags(Change::Rename { from, to });
        self.base.keep(marked);
    }

    /// Deletes the tag `name` once its × is clicked a second time.
    pub(crate) fn delete_tag_if_sure(&mut self, name: &str, cx: &mut Context<Rosier>) {
        if self.base.tagging.sure.as_deref() == Some(name) {
            self.base.tagging.sure = None;
            self.delete_tag(name, cx);
        } else {
            self.base.tagging.sure = Some(name.into());
        }
        cx.notify();
    }

    pub(crate) fn delete_tag(&mut self, name: &str, cx: &mut Context<Rosier>) {
        let marked = self.base.lib.change_tags(Change::Delete(name.into()));
        self.base.keep(marked);
        self.leave_gone_tag(cx);
        self.browser.count_tags(&self.base.lib, &mut self.base.tagging);
        self.browser.tags_changed(
            &self.base.lib,
            &self.base.settings,
            &mut self.base.record,
            &mut self.base.tagging,
            cx,
        );
    }

    /// Leaves the list of a tag that is no more, here or by another rosier.
    pub(crate) fn leave_gone_tag(&mut self, cx: &mut Context<Rosier>) {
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
            self.browser.list(to, self.base.settings.features());
            self.viewer.settle_hidden(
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
            self.browser.tiles.deselect();
            self.browser.recompute_shown(
                &self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &mut self.base.tagging,
            );
        }
    }

    /// Closes what of the tags has nothing to be about any more, as a rescan or another
    /// screen can bring.
    pub(crate) fn settle_tagging(&mut self) {
        let browse = self.base.nav.in_library() && !matches!(self.browser.listing.scope, Scope::Boards | Scope::Scenes);
        let chosen = browse && !self.browser.tiles.picks.files.is_empty();
        if !chosen {
            self.base.input.stars_mut().leave_row(crate::stars::Row::Chosen);
        }
        let there = match &self.base.tagging.open {
            Some(TagsOf::Tiles) => chosen,
            // Not once the pane went on to another file.
            Some(TagsOf::Pane(ix, path)) => {
                let shows = self.viewer.panes.get(*ix).and_then(|p| p.current()).and_then(|i| self.base.lib.path(i));
                self.base.nav.in_player() && shows == Some(path.as_path())
            }
            None => false,
        };
        if !there && self.base.tagging.open.is_some() {
            crate::tagging::drop_tag_list(&mut self.base.tagging, &mut self.base.window);
        }
        let side = self.base.nav.in_library() && self.browser.sidebar.is_drawn();
        if !side {
            self.base.tagging.writing.take_if(|(what, _)| *what != Writes::ForChosen);
        }
        let tags = &self.base.lib.marks.tags();
        self.base.tagging.menu.take_if(|menu| !side || !tags.has(&menu.name));
    }
}

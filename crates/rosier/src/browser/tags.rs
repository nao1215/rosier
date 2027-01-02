//! Putting tags on the tiles chosen, and making, renaming and deleting tags.

use gpui::{Context, Window, prelude::*};

use crate::app::Rosier;
use crate::app::marks::Edit;
use crate::browser::Browser;
use crate::entries::EntryIx;
use crate::features::{On, Tags};
use crate::i18n;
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
            Some(TagsOf::Pane(_, path) | TagsOf::Tile(path)) => lib.find(path).into_iter().collect(),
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
            let Some(path) = self.browser.tiles.selected.and_then(|i| self.lib.path(i)) else { return };
            self.browser.tiles.picks.files.insert(path.to_path_buf());
            self.browser.tiles.picks.from = Some(path.to_path_buf());
        }
        self.open_tag_list(on, TagsOf::Tiles, window, cx);
    }

    /// Opens the tags for the file pane `ix` shows, if the library keeps it.
    pub(crate) fn open_pane_tags(&mut self, on: On<Tags>, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.viewer.panes.pages(&self.lib, ix).and_then(|p| p.tag_target());
        let Some(path) = target.and_then(|i| self.lib.path(i)) else { return };
        self.open_tag_list(on, TagsOf::Pane(ix, path.to_path_buf()), window, cx);
    }

    /// Opens the tags for `of`: the chosen tiles, a pane's file, or one tile's file over it.
    pub(crate) fn open_tag_list(&mut self, on: On<Tags>, of: TagsOf, window: &mut Window, cx: &mut Context<Self>) {
        self.overlays().close_menus();
        // Asked for by hand, it shows even right after an item of an empty pane's row was
        // opened.
        self.viewer.recent.forget_click();
        self.tagging.open = Some(of);
        if self.lib.marks.tags().is_empty() {
            self.write_tag(on, Writes::ForChosen, window, cx);
        }
        cx.notify();
    }

    /// Has the name of a tag be written.
    pub(crate) fn write_tag(&mut self, _: On<Tags>, what: Writes, window: &mut Window, cx: &mut Context<Self>) {
        self.tagging.menu = None;
        if what != Writes::ForChosen {
            self.overlays().close_menus();
        }
        let back = self.window.focus().clone();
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
                SearchEvent::Confirm => finish_tag(this, true, cx),
                SearchEvent::Leave => finish_tag(this, false, cx),
                _ => {}
            }
        })
        .detach();
        self.tagging.writing = Some((what, input));
        cx.notify();
    }

    /// Does what row `row` of the open tag's menu says. Deleting asks once more.
    pub(crate) fn pick_tag_menu_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(on) = self.settings.features().tags() else { return };
        let Some(menu) = &mut self.tagging.menu else { return };
        if row == TagMenu::DELETE && !std::mem::replace(&mut menu.sure, true) {
            return cx.notify();
        }
        let Some(TagMenu { name, .. }) = self.tagging.menu.take() else { return };
        if row == TagMenu::RENAME {
            self.write_tag(on, Writes::Rename(name), window, cx);
        } else {
            delete_tag(self, &name, cx);
        }
    }

    /// Handles a key while the tags or the menu of one are open.
    pub(crate) fn tags_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(on) = self.settings.features().tags() else { return };
        let last = if self.tagging.menu.is_some() { TagMenu::DELETE } else { self.lib.marks.tags().names().len() };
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
                match self.lib.marks.tags().names().get(k) {
                    Some(name) => self.browser.pick_tag(
                        on,
                        &mut self.lib,
                        &self.settings,
                        &mut self.record,
                        &mut self.tagging,
                        name,
                        cx,
                    ),
                    None => self.write_tag(on, Writes::ForChosen, window, cx),
                }
            }
            "t" if !of_menu => _ = self.overlays().close_menus(),
            _ => return,
        }
        if let Some(k) = self.tagging.cursor.filter(|_| !of_menu) {
            self.tagging.scroll.scroll_to_item(k);
        }
        cx.notify();
    }
}

impl Browser {
    fn make_tag(&mut self, lib: &mut Library, record: &mut Record, name: &str) {
        // One that is there already is only put on, and keeps whose it is.
        if !lib.marks.tags().has(name) {
            record.private_mut().tag_made(name);
        }
        let marked = lib.change_tags(Change::New { name: name.into(), private: record.private().on() });
        record.keep(lib, marked);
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
            record.keep(lib, marked);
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
        name: &str,
        cx: &mut Context<Rosier>,
    ) {
        // Another rosier may have deleted it since the list was drawn.
        if lib.marks.tags().has(name) {
            let on = tag_on_chosen(lib, &self.files_to_tag(lib, tagging), name) != Some(true);
            self.tag_chosen(tags, lib, settings, record, tagging, name, on, cx);
        }
    }
}

/// Ends the writing of a tag's name. With `keep` the tag is made or renamed.
pub(crate) fn finish_tag(app: &mut Rosier, keep: bool, cx: &mut Context<Rosier>) {
    let Some((what, input)) = app.tagging.writing.take() else { return };
    app.window.give_keys_back();
    cx.notify();
    // The tags turned off while it was written make nothing of it.
    let tags = app.settings.features().tags();
    let Some((on, name)) = tags.zip(named(&input.read(cx).written()).filter(|_| keep)) else {
        // Nothing else is in a list without tags.
        app.tagging.open.take_if(|_| app.lib.marks.tags().is_empty());
        return;
    };
    let there = app.lib.marks.tags().like(&name);
    match what {
        Writes::ForChosen => {
            let name = there.unwrap_or(name);
            app.browser.make_tag(&mut app.lib, &mut app.record, &name);
            let (lib, settings, record, tagging) = (&mut app.lib, &app.settings, &mut app.record, &mut app.tagging);
            app.browser.tag_chosen(on, lib, settings, record, tagging, &name, true, cx);
        }
        Writes::New => {
            if there.is_none() {
                app.browser.make_tag(&mut app.lib, &mut app.record, &name);
            }
        }
        Writes::Rename(from) if from == name => {}
        Writes::Rename(from) => {
            // Onto another one the two would be one for good.
            if there.is_some_and(|there| there != from) {
                return crate::app::flash_note(&mut app.ingest, i18n::tf("tag.taken", &[("name", name)]), cx);
            }
            rename_tag(app, from, name);
        }
    }
    app.browser.count_tags(&app.lib, &mut app.tagging);
}

/// Gives the tag `from` the name `to`, which no other has. Its list stays open.
pub(crate) fn rename_tag(app: &mut Rosier, from: String, to: String) {
    let (was, now) = (Scope::Tag(Some(from.clone())), Scope::Tag(Some(to.clone())));
    if app.browser.listing.scope == was {
        app.browser.list(now.clone(), app.settings.features());
    }
    if app.browser.sidebar.cursor.as_ref() == Some(&was) {
        app.browser.sidebar.put_cursor(now.clone());
    }
    let public = app.record.private_mut().public_scope_mut();
    let of_panes = app.viewer.panes.all_mut().filter_map(|p| Some(&mut p.list_mut().opened_from_mut()?.scope));
    public.into_iter().chain(of_panes).filter(|scope| **scope == was).for_each(|scope| *scope = now.clone());
    app.record.private_mut().tag_renamed(&from, &to);
    Edit { lib: &mut app.lib, record: &mut app.record }.tags(Change::Rename { from, to });
}

/// Deletes the tag `name` once its × is clicked a second time.
pub(crate) fn delete_tag_if_sure(app: &mut Rosier, name: &str, cx: &mut Context<Rosier>) {
    if app.tagging.sure.as_deref() == Some(name) {
        app.tagging.sure = None;
        delete_tag(app, name, cx);
    } else {
        app.tagging.sure = Some(name.into());
    }
    cx.notify();
}

pub(crate) fn delete_tag(app: &mut Rosier, name: &str, cx: &mut Context<Rosier>) {
    Edit { lib: &mut app.lib, record: &mut app.record }.tags(Change::Delete(name.into()));
    app.record.private_mut().tag_gone(name);
    let left = leave_gone_tag(app, cx);
    app.browser.count_tags(&app.lib, &mut app.tagging);
    if left {
        app.browser.recompute_shown(&app.lib, &app.settings, &mut app.record, &mut app.tagging);
        cx.notify();
    } else {
        app.browser.tags_changed(&app.lib, &app.settings, &mut app.record, &mut app.tagging, cx);
    }
}

/// Leaves the list of a tag that is no more, here or by another rosier. Returns whether the
/// library went on to another list, which the caller lists once.
#[must_use]
pub(crate) fn leave_gone_tag(app: &mut Rosier, cx: &mut Context<Rosier>) -> bool {
    let tags = app.lib.marks.tags();
    let gone = |scope: &Scope| match scope {
        Scope::Tag(Some(name)) => !tags.has(name),
        Scope::Tag(None) => tags.is_empty(),
        _ => false,
    };
    let to = if tags.is_empty() { Scope::All } else { Scope::Tag(None) };
    let (list, side) = (
        app.ingest.is_loaded() && gone(&app.browser.listing.scope),
        app.browser.sidebar.cursor.as_ref().is_some_and(gone),
    );
    if side {
        app.browser.sidebar.put_cursor(to.clone());
    }
    if list {
        app.browser.list(to, app.settings.features());
        app.viewer.settle_hidden(&mut app.lib, &app.settings, &app.record, &app.nav, cx);
        app.browser.tiles.deselect();
    }
    list
}

/// Closes what of the tags has nothing to be about any more, as a rescan or another screen can
/// bring.
pub(crate) fn settle_tagging(app: &mut Rosier) {
    let browse = app.nav.in_library() && !matches!(app.browser.listing.scope, Scope::Boards | Scope::Scenes);
    let chosen = browse && !app.browser.tiles.picks.files.is_empty();
    if !chosen {
        app.input.stars_mut().leave_row(crate::stars::Row::Chosen);
    }
    let there = match &app.tagging.open {
        Some(TagsOf::Tiles) => chosen,
        // Not once the pane went on to another file.
        Some(TagsOf::Pane(ix, path)) => {
            let shows = app.viewer.panes.get(*ix).and_then(|p| p.current()).and_then(|i| app.lib.path(i));
            app.nav.in_player() && shows == Some(path.as_path())
        }
        // Not once the tile left the grid.
        Some(TagsOf::Tile(path)) => browse && app.lib.find(path).is_some_and(|i| app.browser.tiles.shows(i)),
        None => false,
    };
    if !there && app.tagging.open.is_some() {
        crate::tagging::drop_tag_list(&mut app.tagging, &mut app.window);
    }
    let side = app.nav.in_library() && app.browser.sidebar.is_drawn();
    if !side {
        app.tagging.writing.take_if(|(what, _)| *what != Writes::ForChosen);
    }
    let tags = &app.lib.marks.tags();
    app.tagging.menu.take_if(|menu| !side || !tags.has(&menu.name));
}

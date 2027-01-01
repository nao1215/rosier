//! The search box, keeping a search under a name, and running it again from the search box.

use gpui::{App, Context, Entity, Window, prelude::*};

use crate::app::Rosier;
use crate::i18n;
use crate::ingest::Ingest;
use crate::library::{KindFilter, Library, ListOf, Orientation, Scope};
use crate::private_mode::PrivateMode;
use crate::record::Record;
use crate::saved::{Change, Search};
use crate::search::{SearchEvent, SearchInput};
use crate::window::MainWindow;

/// The search box over the sidebar, and what of the kept searches is open under it.
pub(crate) struct SearchBox {
    /// The box, and what it narrows the grid to.
    pub(super) input: Entity<SearchInput>,
    /// The search box has the keys, or had them until a press in the list.
    pub open: bool,
    /// There was such a press.
    pub pressed: bool,
    pub cursor: Option<usize>,
    /// The one whose × was clicked once, which asks again.
    pub sure: Option<String>,
    /// The name being written, with that it had. None is a new one.
    pub writing: Option<(Option<String>, Entity<SearchInput>)>,
    pub scroll: gpui::ScrollHandle,
    pub next: Option<Next>,
    /// What it narrows the grid to was typed in private mode.
    pub(super) private: bool,
}

impl SearchBox {
    pub(super) fn new(input: Entity<SearchInput>) -> Self {
        Self {
            input,
            open: false,
            pressed: false,
            cursor: None,
            sure: None,
            writing: None,
            scroll: gpui::ScrollHandle::new(),
            next: None,
            private: false,
        }
    }

    /// Whether what is searched for was typed in private mode.
    pub(crate) fn is_of_private_mode(&self) -> bool {
        self.private
    }

    /// Chooses no search of the list, as the text changed.
    pub(crate) fn choose_none(&mut self) {
        (self.cursor, self.sure) = (None, None);
    }

    pub(crate) fn close(&mut self) {
        (self.open, self.pressed) = (false, false);
        (self.cursor, self.sure, self.writing) = (None, None, None);
    }

    fn now(&self, listing: &ListOf, cx: &Context<Rosier>) -> (String, KindFilter, Orientation) {
        (self.input.read(cx).text().trim().to_string(), listing.kind, listing.orientation)
    }

    /// The kept search that is run now.
    fn kept_now<'a>(&self, lib: &'a Library, listing: &ListOf, cx: &Context<Rosier>) -> Option<&'a Search> {
        let (text, kind, orientation) = self.now(listing, cx);
        lib.kept.searches().iter().find(|s| s.is_as(&text, kind, orientation))
    }

    /// The kept searches under the box, which are all while it is empty, and else those with
    /// what is typed in their name.
    pub(crate) fn offered(&self, lib: &Library, listing: &ListOf, cx: &Context<Rosier>) -> Vec<Search> {
        let all = lib.kept.searches();
        let typed = crate::query::fold(&self.input.read(cx).text());
        if typed.is_empty() {
            return all.to_vec();
        }
        if self.kept_now(lib, listing, cx).is_some() {
            return Vec::new();
        }
        all.iter().filter(|s| crate::query::fold(&s.name).contains(&typed)).cloned().collect()
    }

    /// Moves through the list under the search box.
    pub(crate) fn step(&mut self, lib: &Library, down: bool, cx: &mut Context<Rosier>) {
        let last = lib.kept.searches().len().saturating_sub(1);
        let to = match self.cursor {
            None if down => 0,
            None => last,
            Some(at) if down => (at + 1).min(last),
            Some(at) => at.saturating_sub(1),
        };
        self.cursor = Some(to);
        self.scroll.scroll_to_item(to);
        cx.notify();
    }

    /// Whether what is searched for now is kept, or None when there is nothing to keep. In
    /// private mode nothing is.
    fn kept(&self, lib: &Library, private: &PrivateMode, listing: &ListOf, cx: &Context<Rosier>) -> Option<bool> {
        let (text, kind, orientation) = self.now(listing, cx);
        let any = !text.is_empty() || kind != KindFilter::All || orientation != Orientation::All;
        any.then(|| self.kept_now(lib, listing, cx).is_some()).filter(|kept| *kept || !private.on())
    }

    /// Has the name of what is searched for be written, or that of the kept one be changed.
    pub(crate) fn write_name(
        &mut self,
        main: &MainWindow,
        from: Option<String>,
        window: &mut Window,
        cx: &mut Context<Rosier>,
    ) {
        let back = main.focus().clone();
        let input = cx.new(|cx| {
            let mut input = SearchInput::new(i18n::t("keep.name").into(), back, cx).in_dialog();
            input.start_with(from.as_deref().unwrap_or_default());
            input
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        cx.subscribe(&input, |this, input, ev, cx| {
            if !this.browser.search.writing.as_ref().is_some_and(|(_, now)| *now == input) {
                return;
            }
            match ev {
                SearchEvent::Confirm => this.browser.finish_search_name(
                    &mut this.base.lib,
                    &mut this.base.record,
                    &mut this.base.ingest,
                    &mut this.base.window,
                    true,
                    cx,
                ),
                SearchEvent::Leave => this.browser.finish_search_name(
                    &mut this.base.lib,
                    &mut this.base.record,
                    &mut this.base.ingest,
                    &mut this.base.window,
                    false,
                    cx,
                ),
                _ => {}
            }
        })
        .detach();
        self.sure = None;
        self.writing = Some((from, input));
        cx.notify();
    }

    /// The bookmark in the search box was clicked.
    fn keep(
        &mut self,
        lib: &Library,
        main: &MainWindow,
        listing: &ListOf,
        window: &mut Window,
        cx: &mut Context<Rosier>,
    ) {
        let from = self.kept_now(lib, listing, cx).map(|s| s.name.clone());
        self.write_name(main, from, window, cx);
    }

    pub(crate) fn input(&self) -> &Entity<SearchInput> {
        &self.input
    }

    /// Whether the search box has the keys.
    pub(crate) fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).is_focused(window)
    }

    /// Whether the kept searches are open under the box.
    pub(crate) fn is_open(&self) -> bool {
        self.open || self.writing.is_some()
    }
}

/// What the search box asked for. It is done as the window is drawn next, which it takes.
pub(crate) enum Next {
    Run(String),
    Keep,
}

impl Rosier {
    /// Takes note of what the search box and the screen are now, before they are drawn.
    pub(crate) fn settle_keeping(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.browser.search.next.take() {
            Some(Next::Run(name)) => self.run_search(&name, window, cx),
            Some(Next::Keep) => {
                self.browser.search.keep(&self.base.lib, &self.base.window, &self.browser.listing, window, cx);
            }
            None => {}
        }
        if !self.base.nav.in_library() {
            self.browser.search.close();
        }
        let keys = self.base.nav.in_library() && self.browser.search.input.read(cx).is_focused(window);
        self.browser.search.open = keys || self.browser.search.open && self.browser.search.pressed;
        // The arrows go through the list only while nothing is typed, or Down could not go on
        // to the tiles.
        let lists = self.browser.search.open
            && self.browser.search.input.read(cx).text().is_empty()
            && !self.base.lib.kept.searches().is_empty();
        let kept = self.browser.search.kept(&self.base.lib, self.base.record.private(), &self.browser.listing, cx);
        self.browser.search.input.update(cx, |s, _| s.keeps(kept, lists));
    }

    /// Runs the kept search `name` over the whole library.
    pub(crate) fn run_search(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.base.lib.kept.searches().iter().find(|s| s.name == name).cloned() else { return };
        self.browser.search.close();
        self.browser.filter_kind(s.kind);
        self.browser.filter_orientation(s.orientation);
        self.set_scope(Scope::All, cx);
        // It has the list made anew as it hears of the text, unless that is the same.
        self.browser.search.input.update(cx, |input, cx| input.search_for(&s.text, window, cx));
        self.browser.search.private = self.base.record.private().on() && !s.text.is_empty();
        self.filters_changed(cx);
        self.base.window.give_keys_back();
        if !self.base.record.private().on() {
            let marked = self
                .base
                .lib
                .change_searches(Change::Used(s, self.base.lib.kept.search_used_at(crate::app::now_secs() * 1000)));
            self.base.keep([marked]);
        }
        cx.notify();
    }
}

impl crate::browser::Browser {
    pub(crate) fn finish_search_name(
        &mut self,
        lib: &mut Library,
        record: &mut Record,
        ingest: &mut Ingest,
        window: &mut MainWindow,
        keep: bool,
        cx: &mut Context<Rosier>,
    ) {
        let Some((from, input)) = self.search.writing.take() else { return };
        window.give_keys_back();
        self.search.close();
        cx.notify();
        let Some(name) = crate::tags::named(&input.read(cx).written()).filter(|_| keep) else { return };
        if from.as_ref() == Some(&name) {
            return;
        }
        let low = name.to_lowercase();
        let taken = |s: &&Search| s.name.to_lowercase() == low && Some(&s.name) != from.as_ref();
        if lib.kept.searches().iter().any(|s| taken(&s)) {
            return crate::app::flash_note(ingest, i18n::tf("keep.taken", &[("name", name)]), cx);
        }
        let change = match from {
            Some(from) => match lib.kept.searches().iter().find(|s| s.name == from).cloned() {
                Some(search) => Change::Rename { search, to: name },
                None => return,
            },
            None => {
                let (text, kind, orientation) = self.search.now(&self.listing, cx);
                let used = lib.kept.search_used_at(crate::app::now_secs() * 1000);
                Change::New(Search { name, text, kind, orientation, used })
            }
        };
        let marked = lib.change_searches(change);
        record.keep(lib, [marked], ingest.reads_library());
    }

    /// Deletes the kept search `name` once its × is clicked a second time.
    pub(crate) fn delete_search(
        &mut self,
        lib: &mut Library,
        record: &mut Record,
        ingest: &Ingest,
        name: &str,
        cx: &mut Context<Rosier>,
    ) {
        if self.search.sure.as_deref() == Some(name) {
            self.search.sure = None;
            if let Some(search) = lib.kept.searches().iter().find(|s| s.name == name).cloned() {
                let marked = lib.change_searches(Change::Delete(search));
                record.keep(lib, [marked], ingest.reads_library());
            }
        } else {
            self.search.sure = Some(name.into());
        }
        cx.notify();
    }
}

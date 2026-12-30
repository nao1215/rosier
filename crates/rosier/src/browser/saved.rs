//! Keeping a search under a name, and running it again from the search box.

use gpui::{Context, Entity, Window, prelude::*};

use crate::app::{Base, Rosier, Screen};
use crate::i18n;
use crate::library::{KindFilter, Library, Orientation, Scope};
use crate::saved::{Change, Search};
use crate::search::{SearchEvent, SearchInput};

/// What of the kept searches is open under the search box.
#[derive(Default)]
pub(crate) struct Keeping {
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
}

/// What the search box asked for. It is done as the window is drawn next, which it takes.
pub(crate) enum Next {
    Run(String),
    Keep,
}

impl Keeping {
    /// Chooses no search of the list, as the text changed.
    pub(crate) fn choose_none(&mut self) {
        (self.cursor, self.sure) = (None, None);
    }

    pub(crate) fn close(&mut self) {
        (self.open, self.pressed) = (false, false);
        (self.cursor, self.sure, self.writing) = (None, None, None);
    }
}

impl crate::app::Browser {
    fn searches_now(&self, cx: &Context<Rosier>) -> (String, KindFilter, Orientation) {
        (self.search.read(cx).text().trim().to_string(), self.listing.kind, self.listing.orientation)
    }
}

impl crate::browser::Browser {
    /// The kept search that is run now.
    fn kept_now<'a>(&self, lib: &'a Library, cx: &Context<Rosier>) -> Option<&'a Search> {
        let (text, kind, orientation) = self.searches_now(cx);
        lib.searches().iter().find(|s| s.is_as(&text, kind, orientation))
    }

    /// The kept searches under the box, which are all while it is empty, and else those with
    /// what is typed in their name.
    pub(crate) fn searches_offered(&self, lib: &Library, cx: &Context<Rosier>) -> Vec<Search> {
        let all = lib.searches();
        let typed = crate::query::fold(&self.search.read(cx).text());
        if typed.is_empty() {
            return all.to_vec();
        }
        if self.kept_now(lib, cx).is_some() {
            return Vec::new();
        }
        all.iter().filter(|s| crate::query::fold(&s.name).contains(&typed)).cloned().collect()
    }
}

impl crate::browser::Browser {
    /// Moves through the list under the search box.
    pub(crate) fn step_searches(&mut self, lib: &Library, down: bool, cx: &mut Context<Rosier>) {
        let last = lib.searches().len().saturating_sub(1);
        let to = match self.keeping.cursor {
            None if down => 0,
            None => last,
            Some(at) if down => (at + 1).min(last),
            Some(at) => at.saturating_sub(1),
        };
        self.keeping.cursor = Some(to);
        self.keeping.scroll.scroll_to_item(to);
        cx.notify();
    }
}

impl crate::browser::Browser {
    /// Whether what is searched for now is kept, or None when there is nothing to keep. In
    /// private mode nothing is.
    fn search_kept(&self, base: &Base, cx: &Context<Rosier>) -> Option<bool> {
        let (text, kind, orientation) = self.searches_now(cx);
        let any = !text.is_empty() || kind != KindFilter::All || orientation != Orientation::All;
        any.then(|| self.kept_now(&base.lib, cx).is_some()).filter(|kept| *kept || !base.saver.private())
    }

    /// Has the name of what is searched for be written, or that of the kept one be changed.
    pub(crate) fn name_search(
        &mut self,
        base: &mut crate::app::Base,
        from: Option<String>,
        window: &mut Window,
        cx: &mut Context<Rosier>,
    ) {
        let back = base.window.focus().clone();
        let input = cx.new(|cx| {
            let mut input = SearchInput::new(i18n::t("keep.name").into(), back, cx).in_dialog();
            input.start_with(from.as_deref().unwrap_or_default());
            input
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        cx.subscribe(&input, |this, input, ev, cx| {
            if !this.browser.keeping.writing.as_ref().is_some_and(|(_, now)| *now == input) {
                return;
            }
            match ev {
                SearchEvent::Confirm => this.finish_search_name(true, cx),
                SearchEvent::Leave => this.finish_search_name(false, cx),
                _ => {}
            }
        })
        .detach();
        self.keeping.sure = None;
        self.keeping.writing = Some((from, input));
        cx.notify();
    }

    /// The bookmark in the search box was clicked.
    fn keep_search(&mut self, base: &mut crate::app::Base, window: &mut Window, cx: &mut Context<Rosier>) {
        let from = self.kept_now(&base.lib, cx).map(|s| s.name.clone());
        self.name_search(base, from, window, cx);
    }
}

impl Rosier {
    /// Takes note of what the search box and the screen are now, before they are drawn.
    pub(crate) fn settle_keeping(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.browser.keeping.next.take() {
            Some(Next::Run(name)) => self.run_search(&name, window, cx),
            Some(Next::Keep) => self.browser.keep_search(&mut self.base, window, cx),
            None => {}
        }
        if self.base.screen != Screen::Browse {
            self.browser.keeping.close();
        }
        let keys = self.base.screen == Screen::Browse && self.browser.search.read(cx).is_focused(window);
        self.browser.keeping.open = keys || self.browser.keeping.open && self.browser.keeping.pressed;
        // The arrows go through the list only while nothing is typed, or Down could not go on
        // to the tiles.
        let lists = self.browser.keeping.open
            && self.browser.search.read(cx).text().is_empty()
            && !self.base.lib.searches().is_empty();
        let kept = self.browser.search_kept(&self.base, cx);
        self.browser.search.update(cx, |s, _| s.keeps(kept, lists));
    }

    /// Runs the kept search `name` over the whole library.
    pub(crate) fn run_search(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.base.lib.searches().iter().find(|s| s.name == name).cloned() else { return };
        self.browser.keeping.close();
        self.browser.filter_kind(s.kind);
        self.browser.filter_orientation(s.orientation);
        self.set_scope(Scope::All, cx);
        // It has the list made anew as it hears of the text, unless that is the same.
        self.browser.search.update(cx, |input, cx| input.search_for(&s.text, window, cx));
        self.filters_changed(cx);
        self.base.window.give_keys_back();
        if !self.base.saver.private() {
            self.change_searches(Change::Used(s, crate::app::now_secs() * 1000));
        }
        cx.notify();
    }

    fn change_searches(&mut self, change: Change) {
        let marked = self.base.lib.change_searches(change);
        self.marked(marked);
    }

    pub(crate) fn finish_search_name(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some((from, input)) = self.browser.keeping.writing.take() else { return };
        self.base.window.give_keys_back();
        self.browser.keeping.close();
        cx.notify();
        let Some(name) = crate::tags::named(&input.read(cx).written()).filter(|_| keep) else { return };
        if from.as_ref() == Some(&name) {
            return;
        }
        let low = name.to_lowercase();
        let taken = |s: &&Search| s.name.to_lowercase() == low && Some(&s.name) != from.as_ref();
        if self.base.lib.searches().iter().any(|s| taken(&s)) {
            return self.flash_note(i18n::tf("keep.taken", &[("name", name)]), cx);
        }
        let change = match from {
            Some(from) => match self.base.lib.searches().iter().find(|s| s.name == from).cloned() {
                Some(search) => Change::Rename { search, to: name },
                None => return,
            },
            None => {
                let (text, kind, orientation) = self.browser.searches_now(cx);
                Change::New(Search { name, text, kind, orientation, used: crate::app::now_secs() * 1000 })
            }
        };
        self.change_searches(change);
    }

    /// Deletes the kept search `name` once its × is clicked a second time.
    pub(crate) fn delete_search(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.browser.keeping.sure.as_deref() == Some(name) {
            self.browser.keeping.sure = None;
            if let Some(search) = self.base.lib.searches().iter().find(|s| s.name == name).cloned() {
                self.change_searches(Change::Delete(search));
            }
        } else {
            self.browser.keeping.sure = Some(name.into());
        }
        cx.notify();
    }
}

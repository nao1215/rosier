//! What the lists do with what is read from the files: the prompts, the dates taken and the
//! shapes.

use std::time::{Duration, Instant};

use gpui::Context;

use crate::app::{Queues, Rosier};
use crate::ingest::Wanted;
use crate::library::{ListOf, SortBy};

impl Queues<'_> {
    /// What the lists need. Those opened in private mode count only while that lasts, as what is
    /// read after it is saved.
    pub(crate) fn wanted(&self) -> Wanted {
        let private = self.record.private();
        let opened = self.viewer.panes.all().filter(|p| private.counts_list(p.private_list)).filter_map(|p| p.list());
        Wanted::by(std::iter::once(self.browser.listing()).chain(opened), self.browser.grid.is_justified())
    }

    /// Reads the prompts that the searches need (see `Ingest::read_prompts`).
    pub(crate) fn read_prompts(&mut self, cx: &mut Context<Rosier>) {
        let wanted = self.wanted();
        self.ingest.read_prompts(self.lib, self.settings, self.record.private(), self.home, wanted, cx);
    }

    /// Reads the shapes that the grid and the filters need (see `Ingest::read_shapes`).
    pub(crate) fn read_shapes(&mut self, cx: &mut Context<Rosier>) {
        let wanted = self.wanted();
        self.ingest.read_shapes(self.lib, self.home, wanted, cx);
        self.list_sizes_left(cx);
    }

    /// The same once the filters changed (see `Ingest::read_sizes`).
    pub(crate) fn read_sizes(&mut self, cx: &mut Context<Rosier>) {
        let wanted = self.wanted();
        self.ingest.read_sizes(self.lib, self.home, wanted, cx);
        self.list_sizes_left(cx);
    }

    /// Lists again for the shapes that came last, unless a read under way does so at its end. The
    /// one that brought them may have been stopped for other files.
    pub(crate) fn list_sizes_left(&mut self, cx: &mut Context<Rosier>) {
        if !self.ingest.reads_shapes() && self.lib.learned.has_new_shapes() {
            self.list_sizes(true, cx);
        }
    }

    /// Whether the grid or a pane goes through a list that is `such`.
    fn any_list(&self, such: impl Fn(&ListOf) -> bool) -> bool {
        such(self.browser.listing()) || self.viewer.panes.lists().any(such)
    }

    /// Puts the grid and the panes in order again where that goes by the dates taken, as more of
    /// them came in.
    pub(crate) fn list_by_dates(&mut self, cx: &mut Context<Rosier>) {
        let mut just = None;
        if self.browser.listing().sort == SortBy::Taken || self.settings.stack_bursts {
            just = Some(self.browser.reshow(self.lib, self.settings, self.record, self.tagging));
        }
        let bursts = self.settings.stack_bursts;
        self.order(|list| bursts || list.sort == SortBy::Taken, just, cx);
    }

    pub(crate) fn show_prompts_found(&mut self, cx: &mut Context<Rosier>) {
        let listed = !self.browser.listing().query.is_empty();
        if self.any_list(|list| !list.query.is_empty()) {
            // As in `list_sizes`, a picture made meanwhile is found now.
            let following = self.following_of(|list| !list.query.is_empty());
            let just = listed.then(|| self.browser.reshow(self.lib, self.settings, self.record, self.tagging));
            // The search may leave out one that it let through before its prompt was known.
            self.leave_out_unfit(&following, cx);
            self.take_in_new(&following, just, cx);
        }
        self.lib.learned.listed_prompts();
        cx.notify();
    }

    /// The search looks in prompts too now, or no longer. The prompts kept go then.
    pub(crate) fn prompts_switched(&mut self, cx: &mut Context<Rosier>) {
        // `model:` and the like name a setting only now, or no longer.
        let query =
            crate::query::Query::new(&self.browser.search.input().read(cx).text(), self.settings.search_prompts);
        if query != self.browser.listing().query {
            self.browser.look_for(query);
            self.browser.recompute_shown(self.lib, self.settings, self.record, self.tagging);
        }
        for list in self.viewer.panes.all_mut().filter_map(|p| p.list_mut().opened_from_mut()) {
            list.query = crate::query::Query::new(list.query.typed(), self.settings.search_prompts);
        }
        if !self.settings.search_prompts {
            self.ingest.forget_prompts_read();
            // At once, while a read under way or the database takes longer.
            self.lib.learned.forget_prompts();
            self.show_prompts_found(cx);
        }
        self.read_prompts(cx);
        cx.notify();
    }

    /// Lists again what the orientation filter lets through, as shapes come in,
    /// at most twice a second but for the last. In a library where that takes long
    /// it is a tenth of the time at most.
    pub(crate) fn list_sizes(&mut self, last: bool, cx: &mut Context<Rosier>) {
        const EVERY: Duration = Duration::from_millis(500);
        let listed = self.browser.listing().sifts_shapes();
        if !self.any_list(ListOf::sifts_shapes) {
            return self.lib.learned.listed_shapes();
        }
        if last || self.ingest.lists_sizes_now() {
            let began = Instant::now();
            // A file that came is let through now that its shape is known.
            let following = self.following_of(ListOf::sifts_shapes);
            // Still on the first file, it stays on the first as others come in
            // before it. That is where a new list starts.
            let mut just = None;
            if listed && self.browser.tiles.is_on_first() {
                let first = self.browser.tiles.selected();
                just = Some(self.browser.recompute_shown(self.lib, self.settings, self.record, self.tagging));
                self.browser.tiles.stay_on_first(first);
            } else if listed {
                just = Some(self.browser.reshow(self.lib, self.settings, self.record, self.tagging));
            }
            self.take_in_new(&following, just, cx);
            self.lib.learned.listed_shapes();
            self.ingest.listed_sizes(EVERY.max(began.elapsed() * 9));
            cx.notify();
        }
    }
}

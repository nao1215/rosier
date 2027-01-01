//! The panes, the tiles and the selection follow their files when the library
//! changes.

use std::path::{Path, PathBuf};

use gpui::Context;

use super::work::run_for;
use crate::app::{Base, Rosier};
use crate::both::Queues;
use crate::entries::Entries;
use crate::flows::lists::Favorites;
use crate::library::{Before, Fresh, ListOf};
use crate::lists::{JustListed, NewOrders, OldOrders};
use crate::pane::PaneSource;
use crate::viewer::jobs_on_a_pane::Follower;
use crate::viewer::routes::{Became, Check, Following, Went, folder_now, scope_renamed};
use rosier_media::media::{Entry, Kind};

/// What a pane had before the library changed.
struct PaneBefore {
    /// The file it was on, to tell one written over.
    wanted: Option<Entry>,
    /// The pictures of a folder it shows side by side.
    pair: Option<Vec<Entry>>,
    went: Went,
}

impl Rosier {
    /// Gives the library a new list. The selection and the panes keep
    /// pointing at the same files.
    ///
    /// The panes that follow are settled now, or were before folders were renamed, which the panes
    /// know already. The grid was listed for it.
    pub(crate) fn replace_library(
        &mut self,
        fresh: Fresh,
        following: Option<Following>,
        cx: &mut Context<Self>,
    ) -> JustListed {
        let following = following.unwrap_or_else(|| self.queues().following());
        self.browser
            .tile_player(&self.base.lib, &self.base.settings, &self.base.nav, &self.base.window, &self.base.pictures)
            .hover(None, (0, 0), cx);
        // The pages under the pointer stop, and its next move starts them again.
        self.viewer.recent.row.iter_mut().for_each(|row| row.flips = None);
        // The file each pane is on, as it was, to tell one written over.
        let old_wanted: Vec<Option<Entry>> = self
            .viewer
            .panes
            .iter()
            .map(|p| p.current().and_then(|i| self.base.lib.entries().get(i)).cloned())
            .collect();
        // The tile at the top of the grid, so a rescan landing mid-scroll
        // (Page Down through a folder still being read) leaves the view
        // where it was instead of back at the top.
        let old_top = self.browser.grid.anchor_at(1.0, 0.0).map(|(i, frac, _)| (i, frac));
        let old_scroll = self.browser.grid.scroll_top();
        let pairs: Vec<_> = (0..self.viewer.panes.len())
            .map(|ix| self.viewer.panes[ix].pages(&self.base.lib).pair_versions())
            .collect();
        let old = self.base.lib.install(fresh);
        self.base.ingest.names_on_screen(&self.base.lib);
        self.shell.follow_folders(&self.base.lib);
        let pairs_raw = self.base.settings.raw_with_jpeg;
        let to = old.replaced(&self.base.lib);
        let shown = self.viewer.panes.iter().zip(old_wanted).zip(pairs);
        let before: Vec<PaneBefore> = shown
            .map(|((p, wanted), pair)| {
                let went = Went::of(p, wanted.as_ref().map(|e| e.path.as_path()), &to, pairs_raw);
                PaneBefore { wanted, pair, went }
            })
            .collect();
        self.viewer.follow(&to, pairs_raw);
        self.base.undo.follow(&to);
        self.base.pictures.follow(&to);
        self.browser.follow(&to, old_top, old_scroll);
        let found = self.base.ingest.some_ready(&self.base.lib);
        let showed_something = before.iter().any(|was| was.went.current.is_some());
        for (ix, was) in before.into_iter().enumerate() {
            self.viewer
                .follower_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    ix,
                )
                .follow(&old, was, cx);
        }
        self.browser.leave_gone_folder(&mut self.base.lib, &self.base.settings, &self.base.ingest);
        self.marker().leave_gone_tag(cx);
        // The folder the keys are on may have gone, or been hidden.
        self.settle_side_cursor();
        let just = self.browser.recompute_shown(
            &self.base.lib,
            &self.base.settings,
            &mut self.base.record,
            &mut self.base.tagging,
        );
        self.queues().take_in_new(&following, Some(just), cx);
        self.base.lib.learned.listed_shapes();
        // Every file the viewer showed went and nothing took its place (its
        // folder is empty now): the library, not a pane loading forever.
        if self.base.nav.in_player()
            && showed_something
            && !found
            && self.viewer.panes.iter().all(|p| p.current().is_none())
        {
            self.screens().browse(None, cx);
        }
        // Once the library is read: before it, the list is the one picture
        // rosier was started on.
        if self.base.ingest.is_loaded() {
            self.base.ingest.try_away_again();
            self.base.ingest.probe_durations(&self.base.lib, &self.base.home, cx);
            self.base.ingest.read_taken(&self.base.lib, &self.base.home, cx);
            self.queues().read_prompts(cx);
            self.queues().read_shapes(cx);
            self.browser.colors.read_new(
                &self.base.ingest,
                &self.base.settings,
                &mut self.base.lib,
                &self.base.home,
                cx,
            );
        }
        self.open_ready(cx);
        cx.notify();
        just
    }
}

impl Follower<'_> {
    /// Lets go of the pages of the column that were written over since `old`, so that
    /// they are read again.
    fn drop_rewritten_pages(&mut self, old: &Entries) {
        let lib = &self.lib;
        let p = &mut self.viewer.panes[self.ix];
        let rewritten = |path: &Path| {
            let was = old.find(path);
            was.is_some_and(|i| lib.rewritten(&old[i]))
        };
        let pages: Vec<_> = p.reading.column.pages.iter().map(|s| s.path.clone()).filter(|q| rewritten(q)).collect();
        p.reading_mut().column_mut().failed.retain(|path, _| !rewritten(path));
        for page in &pages {
            // Of another shape now, its row is seen from the top.
            let beside = usize::from(p.reading.layout.is_some_and(|l| l.spread));
            let mut row = p.items.iter().skip(p.pos).take(1 + beside);
            if row.any(|&i| lib.entries()[i].path == *page) {
                p.reading_mut().column_mut().scroll = 0.0;
            }
            p.reading_mut().column_mut().aspects.remove(page);
        }
        p.reading_mut().column_mut().pages.retain(|s| !pages.contains(&s.path));
    }

    /// Closes the book, which was written over, to open it again at the same page.
    fn open_book_again(&mut self) {
        let lib = &self.lib;
        let place = self.viewer.panes[self.ix]
            .reading
            .resumed
            .then(|| self.viewer.panes[self.ix].pages(lib).place_shown())
            .flatten();
        let p = &mut self.viewer.panes[self.ix];
        p.reading_mut().open_book_again(place);
        // What a column had of its pages. Their shapes stay until the
        // new ones are read, for the place to be found again.
        let was = p.current().and_then(|i| lib.path(i)).map_or_default(PathBuf::from);
        p.reading_mut().column_mut().pages.retain(|s| !s.path.starts_with(&was));
    }

    /// Takes note of what there is of `file`, the video that now plays, when it
    /// was written to in the last minutes and may still be growing.
    pub(crate) fn know_a_growing_file(&mut self, file: Entry, cx: &mut Context<Rosier>) {
        if crate::app::now_secs() - file.mtime as i64 > 600 {
            return;
        }
        let read = async move { rosier_media::media::tail(&file.path, file.size) };
        run_for(&self.viewer.panes[self.ix], cx, read, |this, ix, tail, cx| {
            this.viewer.panes[ix].play_mut().keep_tail(tail);
            // It may have grown by now, and a rescan found it.
            this.viewer
                .follower_of(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    ix,
                )
                .follow_a_growing_file(cx);
        });
    }

    /// Has the video count as the file listed now, if that is the
    /// same one with more written to it (copied or recorded while it plays).
    fn follow_a_growing_file(&mut self, cx: &mut Context<Rosier>) {
        let lib = &self.lib;
        let p = &mut self.viewer.panes[self.ix];
        let now = p.current().and_then(|i| lib.entries().get(i));
        let (Some(was), Some(now), Some(tail)) = (&p.play.video_of, now, p.play.video_tail) else { return };
        if was.same_version(now) {
            return;
        }
        // Renamed in case only and written over at once, it counts as another.
        if was.path != now.path || now.size < tail.size {
            p.play_mut().forget_ab_marks();
            return;
        }
        let grew = now.clone();
        let gate = crate::probe::gate("growing");
        let path = grew.path.clone();
        run_for(
            &self.viewer.panes[self.ix],
            cx,
            gate.hold(async move { rosier_media::media::tail(&path, tail.size) }),
            move |this, ix, same, _| {
                // It grew more since, and a later look says how that is. Renamed since, it is the
                // same file by its new name.
                let lib = &this.base.lib;
                let now = this.viewer.panes[ix].current().and_then(|i| lib.entries().get(i));
                let Some(now) = now.filter(|now| now.id == grew.id && now.same_version(&grew)).cloned() else {
                    return;
                };
                let p = &mut this.viewer.panes[ix];
                if same != Some(tail) {
                    p.play_mut().forget_ab_marks();
                    return;
                }
                p.video_grew(now);
                // The scan let go of the loop and the place noted before. In the
                // library nothing notes them again.
                this.viewer
                    .film_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        &mut this.base.input,
                        ix,
                    )
                    .keep_loop();
                this.viewer.panes.note_video_place(
                    &mut this.base.lib,
                    &mut this.base.record,
                    ix,
                    crate::app::now_secs(),
                );
            },
        );
    }

    /// Has the pane follow its files after the library changed from `old`. A file
    /// that went gives way to the next, and one written over is read again.
    fn follow(&mut self, old: &Before, was: PaneBefore, cx: &mut Context<Rosier>) {
        let PaneBefore { wanted, pair, went } = was;
        let shown = self.viewer.panes[self.ix].screen.shown.and_then(|i| old.get(i)).cloned();
        // Given at the start, it was shown before anything was known of its folder.
        let given = wanted.as_ref().is_some_and(|e| !crate::library::kept(e.id));
        self.pane().ahead_mut().clear();
        let p = &self.viewer.panes[self.ix];
        let book_was = p.reading.book.as_ref().and_then(|b| old.get(b.entry)).cloned();
        self.viewer.panes[self.ix].follow(&old.replaced(self.lib));
        let moved = self.viewer.panes.list_again(self.lib, self.ix, went);
        let p = &mut self.viewer.panes[self.ix];
        // Its last file went (the other panes may still show theirs):
        // the pane is empty, not left on that file's picture.
        if p.source.is_some() && p.items.is_empty() {
            p.clear();
            return;
        }
        // Replaced since the last session, the video plays from where the old one was left.
        let of =
            |e: &Entry, path: &Path| e.path == path && p.play.video_of.as_ref().is_some_and(|was| !was.same_version(e));
        let now = p.current().and_then(|i| self.lib.entries().get(i));
        if let Some(file) = self.viewer.came_back.files.get(&p.place)
            && now.is_some_and(|e| of(e, file))
        {
            let p = &mut self.viewer.panes[self.ix];
            p.reading_mut().forget_place();
            p.screen_mut().forget_shown();
            self.viewer
                .opener_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .load(cx);
            return;
        }
        let p = &mut self.viewer.panes[self.ix];
        // Renamed, the file that plays has its place kept under its
        // new name.
        if let Some(now) = p.current().and_then(|i| self.lib.entries().get(i)) {
            p.play_mut().video_is_of(now);
        }
        self.follow_a_growing_file(cx);
        self.drop_rewritten_pages(old);
        let p = &mut self.viewer.panes[self.ix];
        // The picture shown was written over (another size or time): the
        // new one shows. Not a video, which a recorder may still be
        // writing to: it would start over at every rescan.
        let rewritten = shown.zip(p.screen.shown).is_some_and(|(was, i)| {
            let now = &self.lib.entries()[i];
            now.kind != Kind::Video && !now.same_version(&was)
        });
        // The file shown went: show what took its place. Otherwise the
        // pictures decoded ahead were dropped with the old list; the
        // next one is decoded again.
        // A file that could not be opened (still being copied in, say)
        // and is complete now: opened again.
        // One renamed as it was opened, too.
        let repaired = p.notes.error.is_some()
            && wanted.zip(p.current()).is_some_and(|(was, i)| {
                let now = &self.lib.entries()[i];
                if now.path == was.path { !now.same_version(&was) } else { now.id == was.id }
            });
        // The open book was written over: its pages are listed anew, and it
        // stays at the page it was on if there still is one.
        let book_again = p.reading.book.as_ref().zip(book_was).is_some_and(|(b, was)| {
            let now = &self.lib.entries()[b.entry];
            now.path == was.path && !now.same_version(&was)
        });
        if book_again {
            self.open_book_again();
        }
        // The second of two side by side went, moved or was written over.
        let pair_changed = pair.is_some() && self.viewer.panes[self.ix].pages(self.lib).pair_versions() != pair;
        let as_pages = given && self.viewer.panes[self.ix].pages(self.lib).reads_as_pages_after_all();
        let p = &mut self.viewer.panes[self.ix];
        if moved {
            // One the user is shown now, in the mode it is now.
            p.screen_mut().forget_shown();
            self.viewer
                .opener_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .load(cx);
        } else if book_again || repaired || pair_changed || as_pages || (rewritten && p.screen.shown == p.current()) {
            self.viewer
                .opener_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .reload(cx);
        } else if self.viewer.panes[self.ix].screen.shown.is_some() {
            self.viewer
                .stepper_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .prefetch(cx);
        }
        // Pages skipped, or shown again, in another rosier.
        if self.viewer.panes[self.ix].reading.book.is_some()
            && !self.viewer.panes[self.ix].pages(self.lib).is_cut_as_set()
        {
            self.viewer
                .reader_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .cut_again_in_place(cx);
        }
        // Those that could not be read are tried again too.
        if self.viewer.panes.in_column(self.lib, self.ix) {
            self.viewer
                .strip_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .fill(cx);
        }
    }
}

impl Queues<'_> {
    /// Has the library and the panes stay in the folders `renamed` under their new names.
    pub(crate) fn follow_folders(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        if renamed.is_empty() {
            return;
        }
        self.browser.rename_scope(|scope| scope_renamed(scope, renamed));
        self.base.record.private_mut().public_scope_mut().into_iter().for_each(|scope| scope_renamed(scope, renamed));
        self.viewer.panes.follow_folders(renamed);
        if let Some(hidden) = self.base.undo.hidden_mut() {
            hidden.folders_renamed(|dir| folder_now(dir, renamed));
        }
    }

    /// The panes that go through the library's lists they were opened from. The library may
    /// show another by now.
    pub(crate) fn following(&self) -> Following {
        self.following_of(|_| true)
    }

    /// Those of them whose list is `such`.
    pub(crate) fn following_of(&self, such: impl Fn(&ListOf) -> bool) -> Following {
        let Base { lib, settings, ingest, .. } = &*self.base;
        let lists = self.viewer.panes.lists().filter(|list| such(list));
        let before = OldOrders::of(lib, settings, self.browser.tiled(), lists, |list| ingest.as_on_screen(list));
        self.viewer.panes.following(lib, &before)
    }

    /// Has the panes that went through their lists take in the files new to them. What each
    /// shows stays. The grid may have been `just` listed.
    pub(crate) fn take_in_new(&mut self, following: &Following, just: Option<JustListed>, cx: &mut Context<Rosier>) {
        let Base { lib, settings, ingest, .. } = &*self.base;
        let grid = just.and_then(|just| self.browser.just_tiled(just));
        let now =
            NewOrders::of(lib, settings, grid, self.viewer.panes.lists_of(following), |list| ingest.as_on_screen(list));
        for (check, became) in self.viewer.panes.stand_in(lib, &now, following) {
            self.show_again(check, became, cx);
        }
        for Check { ix, before } in self.viewer.panes.take_in(&self.base.lib, &now, following) {
            if self
                .viewer
                .opener_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    ix,
                )
                .pair_again(before, cx)
            {
                continue;
            }
            if !self.viewer.panes[ix].pages(&self.base.lib).starts_a_view() {
                self.viewer
                    .opener_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        ix,
                    )
                    .reload(cx);
                continue;
            }
            if self.viewer.panes.in_column(&self.base.lib, ix) {
                self.viewer
                    .strip_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        ix,
                    )
                    .fill(cx);
            } else if self.viewer.panes[ix].screen.shown.is_some() {
                self.viewer
                    .stepper_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        ix,
                    )
                    .prefetch(cx);
            }
        }
    }

    /// Has the panes go through the favorites as they `changed`.
    pub(crate) fn take_favorites(&mut self, changed: &Favorites, just: Option<JustListed>, cx: &mut Context<Rosier>) {
        let Base { lib, settings, ingest, .. } = &*self.base;
        let grid = just.and_then(|just| self.browser.just_tiled(just));
        let of_them = self.viewer.panes.all().filter(|p| p.source == Some(PaneSource::Favorites));
        let now =
            NewOrders::of(lib, settings, grid, of_them.filter_map(|p| p.list()), |list| ingest.as_on_screen(list));
        for (check, became) in self.viewer.panes.take_favorites(lib, &now, changed) {
            let ix = check.ix;
            self.show_again(check, became, cx);
            // The last favorite taken out: nothing is left to show, and
            // its picture does not stay on as if still listed.
            if self.viewer.panes[ix].items.is_empty() {
                self.viewer.panes[ix].clear();
            }
        }
    }

    /// Has a pane show what its file `became` as its list changed.
    fn show_again(&mut self, Check { ix, before }: Check, became: Became, cx: &mut Context<Rosier>) {
        match became {
            Became::Stays => {
                _ = self
                    .viewer
                    .opener_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        ix,
                    )
                    .pair_again(before, cx);
            }
            Became::Another => self
                .viewer
                .opener_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    ix,
                )
                .reload(cx),
            Became::Gone => {
                self.viewer.panes[ix].screen_mut().forget_shown();
                self.viewer
                    .opener_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        ix,
                    )
                    .load(cx);
            }
        }
    }

    /// Has the panes `following` leave out what their lists let through only until more was known.
    pub(crate) fn leave_out_unfit(&mut self, following: &Following, cx: &mut Context<Rosier>) {
        for Check { ix, before } in self.viewer.panes.drop_unfit(&self.base.lib, following) {
            self.viewer
                .opener_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    ix,
                )
                .pair_again(before, cx);
        }
    }

    /// Has the panes that go through what the library lists now do so in the order it has, as
    /// stars or favorites given meanwhile changed that.
    pub(crate) fn go_on_as_listed(&mut self, cx: &mut Context<Rosier>) {
        let list = self.browser.listing();
        if let Some(grid) = self.browser.tiled().filter(|_| self.viewer.panes.lists().any(|of| of == list)) {
            self.order_as(&NewOrders::opened(list, grid), cx);
        }
    }

    /// Has the panes that go through the lists `such` take the order these have now.
    pub(crate) fn order(&mut self, such: impl Fn(&ListOf) -> bool, just: Option<JustListed>, cx: &mut Context<Rosier>) {
        let Base { lib, settings, ingest, .. } = &*self.base;
        let grid = just.and_then(|just| self.browser.just_tiled(just));
        let lists = self.viewer.panes.lists().filter(|list| such(list));
        let now = NewOrders::of(lib, settings, grid, lists, |list| ingest.as_on_screen(list));
        self.order_as(&now, cx);
    }

    fn order_as(&mut self, now: &NewOrders, cx: &mut Context<Rosier>) {
        for Check { ix, before } in self.viewer.panes.order_lists(&self.base.lib, now) {
            if !self
                .viewer
                .opener_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    ix,
                )
                .pair_again(before, cx)
            {
                self.viewer
                    .stepper_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        ix,
                    )
                    .prefetch(cx);
            }
        }
    }
}

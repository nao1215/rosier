//! What goes on the board, from the tiles and the panes.

use super::collect::Incoming;
use super::*;
use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::home::Home;
use crate::ingest::Ingest;
use crate::jobs;
use crate::library::Library;
use crate::navigation::Navigation;
use crate::record::Record;
use crate::render_images::Drawable;
use crate::undo::Undo;
use crate::window::MainWindow;

/// The tiles of the library that are dragged, to be put on the board where they are let go of.
#[derive(Default)]
pub(crate) struct Carried {
    /// The tiles that are dragged and the picture of the one held, to be put on the board
    /// where they are let go of. `over` is where it is in the board's own window.
    pub(in crate::boards) dragged: Option<(Vec<PathBuf>, Option<Drawable>)>,
    pub(in crate::boards) over: Option<(f32, f32)>,
    /// It is past the edge of the main window, where the system does not tell what it is
    /// over. It may be the board.
    pub(in crate::boards) above: bool,
}

/// How many files are copied at once.
const COPIES: usize = 4;
/// How many files of the library are looked at at once, for their shapes.
const LOOKS: usize = 8;

/// The part of a window of `plane` that the bars at its bottom leave free.
fn clear((w, h): (f32, f32)) -> (f32, f32) {
    (w, (h - 56.0).max(h / 2.0))
}

impl crate::boards::put::Carried {
    /// The tiles of `files` are dragged from now on, `image` the one held.
    pub(crate) fn drag(&mut self, files: Vec<PathBuf>, image: Option<Drawable>) {
        self.dragged = Some((files, image));
    }

    /// They are dragged no more. Returns whether they were.
    pub(crate) fn let_go(&mut self) -> bool {
        self.dragged.take().is_some()
    }
}

impl crate::boards::put::Carried {
    /// Forgets the tiles that are dragged, as rosier locks or another board comes. Nothing
    /// shows of them any more, and let go of they go nowhere.
    pub(crate) fn drop_all(&mut self) {
        (self.dragged, self.over, self.above) = (None, None, false);
    }
}

impl crate::browser::Tiles {
    /// The pictures that tile `i` stands for. A burst is all its photos.
    fn sources_of(&self, lib: &Library, i: EntryIx) -> Vec<Source> {
        let of = |i: EntryIx| lib.entries().get(i);
        let burst = self.burst(i);
        let source = |e: &Entry| Source { path: e.path.clone(), page: (e.kind == Kind::Book).then_some(0) };
        burst.into_iter().filter_map(of).map(source).collect()
    }
}

impl crate::boards::Boards {
    /// Whether the file at `path` may go on a board, which has pictures of the library
    /// alone. One that is only looked at would be forgotten by all but the board.
    pub(crate) fn may_go_on_board(&self, lib: &Library, path: &Path) -> bool {
        self.private() || self.shelf.owns(path) || lib.holds(path)
    }
}

impl crate::viewer::Viewer {
    /// What pane `ix` has on screen. While the next file loads, that is still the one
    /// before. Of pages that are still read there is none.
    pub(crate) fn sources_of_pane(&self, lib: &Library, ix: usize) -> Vec<Source> {
        let Some(p) = self.panes.get(ix) else { return Vec::new() };
        let Some(now) = p.current() else { return Vec::new() };
        let path = |i: EntryIx| lib.path(i).map(Path::to_path_buf);
        let picture = lib.entries()[now].kind == Kind::Image;
        let single = p.reading.book.is_none() && p.reading.layout.is_none();
        let of = p.screen.shown.or(p.screen.leaving);
        if single && p.screen.frame.is_some() && of != Some(now) && (picture || of.is_some()) {
            let before = of.filter(|&i| lib.entries()[i].kind != Kind::Book).and_then(path);
            return before.map(|path| Source { path, page: None }).into_iter().collect();
        }
        let Some(path) = path(now) else { return Vec::new() };
        if p.reading.book.is_some() && p.reading.layout.is_some() {
            let mut pages: Vec<usize> = p.pages(lib).drawn().into_iter().map(|k| p.reading.orig_page(k)).collect();
            pages.dedup();
            return pages.into_iter().map(|page| Source { path: path.clone(), page: Some(page) }).collect();
        }
        // Its pages are not read yet, so there is none to put there.
        if lib.entries()[now].kind == Kind::Book {
            return Vec::new();
        }
        // The row at the top of a column of a folder, or its pictures side by side.
        if picture && (p.reading.layout.is_some_and(|l| l.vertical) || p.pages(lib).side_by_side(p.place().0).is_some())
        {
            let paths = p.pages(lib).drawn().into_iter().filter_map(|k| lib.path(p.items[k]));
            return paths.map(|path| Source { path: path.to_path_buf(), page: None }).collect();
        }
        vec![Source { path, page: None }]
    }
}

impl crate::boards::Boards {
    /// A tile is dragged at `at` of the main window, which goes on hearing of it over the
    /// board's window too.
    pub(crate) fn tile_dragged(
        &mut self,
        window: &MainWindow,
        at: gpui::Point<Pixels>,
        main: Bounds<Pixels>,
        cx: &mut Context<Rosier>,
    ) {
        let blind = cx.compositor_name() == "Wayland";
        let over = self.stand.under(window, at, main, cx).filter(|_| !blind);
        let outside = !Bounds { origin: Default::default(), size: main.size }.contains(&at);
        let above = blind && outside && self.stand.window.is_some();
        if (self.carried.over, self.carried.above) != (over, above) {
            (self.carried.over, self.carried.above) = (over, above);
            cx.notify();
        }
    }
}

impl crate::boards::window::Stand {
    /// Where `at` of the main window, which lies at `main`, is in the board's own window,
    /// from its top left. None when it is not over that. Both are as on the desktop (see
    /// `ui::desk_scale`).
    ///
    /// Where the main window lies over the board's, `at` is on the main one.
    fn under(
        &self,
        window: &MainWindow,
        at: gpui::Point<Pixels>,
        main: Bounds<Pixels>,
        cx: &gpui::App,
    ) -> Option<(f32, f32)> {
        let scale = self.desk_scale.unwrap_or(1.0);
        let board = crate::ui::on_desk(self.window.and(self.place)?, scale);
        let on_main = Bounds { origin: Default::default(), size: main.size }.contains(&at);
        if on_main && !self.in_front(window, cx) {
            return None;
        }
        let there = main.origin + at;
        let on = there - board.origin;
        board.contains(&there).then(|| (f32::from(on.x) / scale, f32::from(on.y) / scale))
    }

    /// Whether the board's window is in front of the main one. It is when it is kept above
    /// the others, and else as the system says.
    fn in_front(&self, window: &MainWindow, cx: &gpui::App) -> bool {
        if !self.unpinned && crate::pip::can_be_above(cx) {
            return true;
        }
        let (Some(board), Some(main)) = (self.window, window.main()) else { return false };
        let stack = cx.window_stack().unwrap_or_default();
        let place = |id| stack.iter().position(|w| w.window_id() == id);
        place(board.window_id()).zip(place(main.window_id())).is_some_and(|(board, main)| board < main)
    }
}

impl Rosier {
    /// Whether what tile `i` stands for is on the board.
    pub(crate) fn tile_on_board(&self, i: EntryIx) -> bool {
        let sources = self.browser.tiles.sources_of(&self.base.lib, i);
        // A book is there at any of its pages.
        let there = |s: &Source| match s.page {
            Some(_) => {
                self.boards.desk.board.items().iter().any(|i| i.source.as_ref().is_some_and(|i| i.of_file(&s.path)))
            }
            None => self.boards.desk.board.find(s).is_some(),
        };
        !sources.is_empty() && sources.iter().all(there)
    }

    /// Puts the pictures of the tiles that were dragged on the board, the first at `at` of
    /// its plane and the others around it, or all where there is room.
    pub(crate) fn drop_tiles(
        &mut self,
        on: On<features::Boards>,
        paths: &[PathBuf],
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let tiles: Vec<EntryIx> = paths.iter().filter_map(|p| self.base.lib.find(p)).collect();
        if tiles.len() < paths.len() {
            // Renamed or deleted while they were dragged.
            self.boards.say(&mut self.base.ingest, "board.unreadable", cx);
        }
        let sources = tiles
            .into_iter()
            .flat_map(|i| self.browser.tiles.sources_of(&self.base.lib, i))
            .map(Incoming::There)
            .collect();
        self.browser.tiles.unpick();
        self.boards.put_there(
            on,
            &self.base.lib,
            &mut self.base.ingest,
            &self.base.record,
            &self.base.home,
            sources,
            at,
            cx,
        );
    }

    /// The tile dragged was let go of at `at` of the main window, which lies at `main`.
    /// Over the board's window it goes there. Where windows do not know their place
    /// (Wayland), outside of the main one is taken to be the board. Returns whether it
    /// went there.
    pub(crate) fn tile_let_go_of(
        &mut self,
        at: gpui::Point<Pixels>,
        main: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        (self.boards.carried.over, self.boards.carried.above) = (None, false);
        let Some((paths, _)) = self.boards.carried.dragged.clone() else { return false };
        let Some(on) = self.base.settings.features().boards() else { return false };
        let outside = !Bounds { origin: Default::default(), size: main.size }.contains(&at);
        let place = if cx.compositor_name() == "Wayland" {
            (outside && self.boards.stand.window.is_some()).then_some(None)
        } else {
            let on = self.boards.stand.under(&self.base.window, at, main, cx);
            on.map(|(x, y)| Some(self.boards.desk.board.view.on_board((x, y - ui::BAR))))
        };
        let Some(place) = place else { return false };
        self.boards.carried.dragged = None;
        self.drop_tiles(on, &paths, place, cx);
        true
    }

    /// Puts tile `i` on the board (Shift+G), and opens the window.
    pub(crate) fn tile_to_board(&mut self, on: On<features::Boards>, i: EntryIx, cx: &mut Context<Self>) {
        let sources = self.browser.tiles.sources_of(&self.base.lib, i);
        self.boards.put(
            on,
            &self.base.lib,
            &self.base.nav,
            &mut self.base.ingest,
            &self.base.record,
            &self.base.home,
            sources,
            cx,
        );
        if !self.boards.stand.is_open() {
            self.board_place().bring(on, cx);
        }
    }

    /// Puts what pane `ix` shows on the board (Shift+G), a spread as both its pages.
    pub(crate) fn pane_to_board(&mut self, on: On<features::Boards>, ix: usize, cx: &mut Context<Self>) {
        let sources = self.viewer.sources_of_pane(&self.base.lib, ix);
        if sources.is_empty() {
            return;
        }
        self.boards.put(
            on,
            &self.base.lib,
            &self.base.nav,
            &mut self.base.ingest,
            &self.base.record,
            &self.base.home,
            sources,
            cx,
        );
        if !self.boards.stand.is_open() {
            self.board_place().bring(on, cx);
        }
    }

    /// Puts what every pane shows on the board.
    pub(crate) fn panes_to_board(&mut self, on: On<features::Boards>, cx: &mut Context<Self>) {
        let all: Vec<Source> =
            (0..self.viewer.panes.len()).flat_map(|ix| self.viewer.sources_of_pane(&self.base.lib, ix)).collect();
        if !all.is_empty() {
            self.boards.put(
                on,
                &self.base.lib,
                &self.base.nav,
                &mut self.base.ingest,
                &self.base.record,
                &self.base.home,
                all,
                cx,
            );
        }
        if !self.boards.stand.is_open() {
            self.board_place().bring(on, cx);
        }
    }
}

impl crate::boards::Boards {
    /// Puts `sources` on the board, where it is seen, as one step to undo.
    ///
    /// Only pictures of the library go there. Outside private mode a file that only
    /// that mode knows is left out, as the board is kept.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn put(
        &mut self,
        on: On<features::Boards>,
        lib: &Library,
        nav: &Navigation,
        ingest: &mut Ingest,
        record: &Record,
        home: &Home,
        sources: Vec<Source>,
        cx: &mut Context<Rosier>,
    ) {
        self.put_there(on, lib, ingest, record, home, sources.into_iter().map(Incoming::There).collect(), None, cx);
        // The viewer does not show the board that is beside the library.
        if nav.in_player() && !self.stand.apart && self.shelf.unread.is_none() {
            self.say(ingest, "board.put", cx);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn put_there(
        &mut self,
        _: On<features::Boards>,
        lib: &Library,
        ingest: &mut Ingest,
        record: &Record,
        home: &Home,
        all: Vec<Incoming>,
        at: Option<(f32, f32)>,
        cx: &mut Context<Rosier>,
    ) {
        self.have_board(record, home);
        if let Some(why) = self.shelf.unread {
            return self.say(ingest, why, cx);
        }
        // Those there already are shown where they are.
        let found = |i: &Incoming| match i {
            Incoming::There(s) => self.desk.board.find(s),
            _ => None,
        };
        let there: HashSet<u64> = all.iter().filter_map(found).collect();
        let new: Vec<Incoming> = all.into_iter().filter(|i| found(i).is_none()).collect();
        if new.is_empty() {
            if !there.is_empty() {
                if !self.desk.board.dragging() {
                    self.desk.picked.clone_from(&there);
                }
                self.desk.show = Some(there);
                cx.notify();
            }
            return;
        }
        self.work.measuring += 1;
        let known = self.known(lib, record);
        let coming = Arc::new(Coming {
            on: (self.desk.id, self.desk.turn),
            at,
            there: (there, self.desk.picked.clone()),
            read: Mutex::default(),
            renamed: Mutex::default(),
            lost: Default::default(),
        });
        self.work.coming.push(coming.clone());
        let gate = crate::probe::gate("board");
        let to = coming.clone();
        jobs::run(
            cx,
            gate.hold(async move {
                let sorted = known.sorted(new);
                let all = sorted.go.len();
                let one = |(k, new): (usize, Incoming)| {
                    let new = new.measured(known.own.as_deref(), &to.lost).map(|new| (k, new));
                    to.read.lock().unwrap_or_else(|e| e.into_inner()).extend(new);
                };
                let (copied, there): (Vec<_>, Vec<_>) =
                    sorted.go.into_iter().enumerate().partition(|(_, i)| !matches!(i, Incoming::There(_)));
                rosier_media::files::side_by_side(there, LOOKS, one);
                if let Some(own) = known.own.as_ref().filter(|_| !copied.is_empty()) {
                    crate::board_files::tidy_folder(own);
                }
                // A few at a time, as a disk reads one after another fastest.
                rosier_media::files::side_by_side(copied, COPIES, one);
                (all, sorted.private, sorted.left_out, sorted.unread)
            }),
            move |this, (all, private, left_out, unread), cx| {
                this.boards.work.measuring -= 1;
                this.boards.work.coming.retain(|c| !Arc::ptr_eq(c, &coming));
                // The boards turned off meanwhile take nothing.
                if this.base.settings.features().boards().is_none() {
                    return cx.notify();
                }
                let came = this.boards.came(&mut this.base.ingest, &this.base.record, &mut this.base.undo, &coming, cx);
                let why = if coming.lost.load(std::sync::atomic::Ordering::Relaxed) {
                    Some("board.not-kept")
                } else if private {
                    Some("board.only-private")
                } else if came < all || all == 0 || unread {
                    Some("board.unreadable")
                } else {
                    left_out.then_some("board.many")
                };
                if let Some(why) = why {
                    this.boards.say(&mut this.base.ingest, why, cx);
                }
                cx.notify();
            },
        );
    }

    /// Puts on the boards what was read for them so far, as rosier ends. One slow file does
    /// not take the others with it.
    pub(crate) fn keep_what_came(
        &mut self,
        ingest: &mut Ingest,
        record: &Record,
        undo: &mut Undo,
        cx: &mut Context<Rosier>,
    ) {
        // More of them may come until all of rosier is gone, and this is asked again then.
        for coming in self.work.coming.clone() {
            self.came(ingest, record, undo, &coming, cx);
        }
    }

    /// Puts what was read on the board it was for, also when another shows now. Returns how
    /// many there were.
    fn came(
        &mut self,
        ingest: &mut Ingest,
        record: &Record,
        undo: &mut Undo,
        coming: &Coming,
        cx: &mut Context<Rosier>,
    ) -> usize {
        let Coming { on: (id, turn), at, there: (there, picked), read, renamed, .. } = coming;
        let (id, turn, at) = (*id, *turn, *at);
        let mut new = std::mem::take(&mut *read.lock().unwrap_or_else(|e| e.into_inner()));
        new.sort_by_key(|(k, _)| *k);
        let mut new: Vec<New> = new.into_iter().map(|(_, new)| new).collect();
        for renamed in renamed.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            for new in &mut new {
                let Some((to, kept)) = renamed.get(&new.source.path) else { continue };
                // Not one made under the old name since, which was read here.
                if new.stamp.zip(*kept).is_none_or(|(read, kept)| same_stamp(read, kept)) {
                    new.source.path.clone_from(to);
                }
            }
        }
        let many = new.len();
        if many > 0 {
            self.put_what_came(ingest, record, undo, (id, turn), new, at, (there.clone(), picked), cx);
        }
        many
    }

    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    fn put_what_came(
        &mut self,
        ingest: &mut Ingest,
        record: &Record,
        undo: &mut Undo,
        (id, turn): (Option<i64>, u64),
        new: Vec<New>,
        at: Option<(f32, f32)>,
        (mut added, picked): (HashSet<u64>, &HashSet<u64>),
        cx: &mut Context<Rosier>,
    ) {
        if self.desk.id == id && (id.is_some() || self.desk.turn == turn) {
            return self.change(
                ingest,
                record,
                |b| {
                    let before = b.desk.board.items().len();
                    let seen = b.stand.plane.map(|plane| b.desk.board.view.seen(clear(plane)));
                    added.extend(b.desk.board.add(new, seen, at));
                    // One is picked, to be moved or sized next. Several are not, as
                    // a drag of one would take the others along. What is looked at or
                    // dragged now, or was picked since, stays what is picked.
                    if b.desk.looking.is_none() && !b.desk.board.dragging() && b.desk.picked == *picked {
                        b.desk.picked = if added.len() == 1 { added.clone() } else { HashSet::new() };
                    }
                    // Let go of somewhere, it is where the user looks.
                    b.desk.show = at.is_none().then_some(added);
                    b.desk.board.items().len() > before
                },
                cx,
            );
        }
        let Some(id) = id else { return };
        // It may be brought back.
        if let Some(deleted) = undo.board_mut().filter(|deleted| deleted.id == id) {
            deleted.board.add(new, None, at);
            return;
        }
        let aside = self.shelf.aside.as_mut().filter(|(k, _)| *k == id).map(|(_, put)| put);
        let Some(put) = aside.or(self.shelf.kept.get_mut(&id)) else { return };
        put.board.add(new, None, at);
        let kept = Boards::to_keep(&put.board);
        self.shelf.save_kept(record, id, kept);
    }
}

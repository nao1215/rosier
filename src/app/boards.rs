//! What rosier does with the boards (#456). They are kept here, and `ui_board` is
//! the window that shows one of them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{Bounds, Context, Pixels, RenderImage, WindowHandle};

use super::{Rosier, Screen};
use crate::board::{Board, New, Source, Stamp};
use crate::db::boards::{self, Listed};
use crate::library::Scope;
use crate::media::{self, Entry, Kind};
use crate::render_images::{drop_images, render_shown};
use crate::session::PaneState;
use crate::ui_board::{self, BoardView};
use crate::{db, i18n, thumb};

/// How many pictures of a board are read at once.
const READS: usize = 4;
/// How long a deleted board can be brought back.
pub(crate) const REGRET: Duration = Duration::from_secs(8);
/// The longest side a picture out of view is kept at.
const SMALL: u32 = 256;

/// How far a picture on the board has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    /// Not read yet.
    Nothing,
    Picture,
    /// Its file is not there.
    Missing,
    /// There is a file under its name, with another content than the one put here.
    Another,
    /// It cannot be read.
    Broken,
}

/// A picture of the board as it is drawn.
pub(crate) struct Picture {
    pub(crate) image: Option<Arc<RenderImage>>,
    /// The longest side it was read at.
    long: u32,
    pub(crate) shows: Shows,
    reading: bool,
}

impl Picture {
    const NEW: Picture = Picture { image: None, long: 0, shows: Shows::Nothing, reading: false };
}

/// The panes as they were before pictures of the board took them.
pub(crate) struct Before {
    panes: Vec<Option<PaneState>>,
    side: bool,
    in_player: bool,
    focused: usize,
    pub(crate) shown: usize,
}

/// The board of the usual mode while private mode has one of its own.
struct Aside {
    id: i64,
    name: String,
    board: Board,
}

#[derive(Default)]
pub(crate) struct Boards {
    pub(crate) window: Option<WindowHandle<BoardView>>,
    opening: bool,
    /// None is private mode's, which is kept nowhere.
    id: Option<i64>,
    pub(crate) name: String,
    pub(crate) board: Board,
    /// Read from the database.
    loaded: bool,
    pub(crate) list: Vec<Listed>,
    pub(crate) picked: HashSet<u64>,
    pub(crate) pictures: HashMap<u64, Picture>,
    /// The one that fills the window.
    pub(crate) looking: Option<u64>,
    pub(crate) notes_hidden: bool,
    /// Not above other windows. Said this way round for it to be so at first.
    pub(crate) unpinned: bool,
    /// The board that was deleted last, while it can be brought back.
    pub(crate) deleted: Option<(String, Board)>,
    aside: Option<Aside>,
    pub(crate) before: Option<Before>,
    /// The pages that panes still have to go to, once their books are open.
    pages: Vec<(usize, PathBuf, usize)>,
    pub(crate) view_unsaved: bool,
    /// Goes up when another board comes, so that what is read for the last one is
    /// let go of.
    turn: u64,
    reading: usize,
    /// How many times files are being looked at, to be put on the board.
    measuring: usize,
    /// Where the window is, for the next start.
    pub(crate) place: Option<Bounds<Pixels>>,
    /// rosier ends with the window open, which then comes back at the next start.
    ends_open: bool,
    /// What was just put on the board, to bring into view.
    pub(crate) show: Option<HashSet<u64>>,
}

impl Boards {
    pub(crate) fn private(&self) -> bool {
        self.id.is_none()
    }

    /// Whether pictures or the window are still to come, for the E2E tests.
    #[cfg(feature = "devtools")]
    pub(crate) fn busy(&self) -> bool {
        self.opening || self.reading > 0 || self.measuring > 0 || !self.pages.is_empty()
    }

    pub(crate) fn current(&self) -> Option<i64> {
        self.id
    }

    /// The picked pictures in the order they were added.
    pub(crate) fn picked_pictures(&self) -> Vec<u64> {
        self.board.as_added().into_iter().filter(|id| self.picked.contains(id)).collect()
    }
}

/// Milliseconds since 1970.
fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn stamp_of(e: &Entry) -> Stamp {
    (e.size, e.mtime, e.mtime_ns)
}

/// The picture that `source` is, read from the disk now.
fn entry_of(source: &Source) -> Option<Entry> {
    let file = media::entry(source.path.clone(), || std::fs::metadata(&source.path).ok())?;
    match source.page {
        Some(page) if file.kind == Kind::Book => {
            let pages = crate::book::pages(&source.path).ok()?;
            Some(crate::book::page_entry(&file, pages.get(page)?))
        }
        _ => Some(file),
    }
}

/// `source` as something to put on a board, with its shape. None when it is no
/// picture that can be read.
fn measured(mut source: Source) -> Option<New> {
    source.path = media::canonical_or_original(&source.path);
    let file = media::entry(source.path.clone(), || std::fs::metadata(&source.path).ok())?;
    if file.kind == Kind::Book {
        source.page.get_or_insert(0);
    }
    let e = entry_of(&source)?;
    let pixels = if e.kind == Kind::Video {
        let still = thumb::make_kept(&e, SMALL | thumb::WHOLE, false).ok()?;
        (still.width, still.height)
    } else {
        thumb::header_shape(&e).or_else(|| thumb::decoded_shape(&e).ok())?
    };
    Some(New { source, pixels, stamp: Some(stamp_of(&file)) })
}

/// What a read of a picture came to.
struct Read {
    image: Option<Arc<RenderImage>>,
    shows: Shows,
}

fn read(source: &Source, stamp: Option<Stamp>, long: u32) -> Read {
    let nothing = |shows| Read { image: None, shows };
    let Ok(md) = std::fs::metadata(&source.path) else { return nothing(Shows::Missing) };
    let Some(file) = media::entry(source.path.clone(), || Some(md)) else { return nothing(Shows::Broken) };
    let same = |(size, mtime, mtime_ns): Stamp| media::Version { size, mtime, mtime_ns }.same_as(file.version());
    if !stamp.is_none_or(same) {
        return nothing(Shows::Another);
    }
    let Some(e) = entry_of(source) else { return nothing(Shows::Broken) };
    let image = if e.kind == Kind::Video {
        thumb::make_kept(&e, 512 | thumb::WHOLE, false).ok().and_then(crate::render_images::to_render_image)
    } else {
        thumb::decode_first(&e, long).ok().and_then(|d| render_shown(d, long))
    };
    let shows = if image.is_some() { Shows::Picture } else { Shows::Broken };
    Read { image, shows }
}

impl Rosier {
    /// Opens the board's window, or brings it to the front (G).
    pub(crate) fn open_board(&mut self, cx: &mut Context<Self>) {
        if self.locked.is_some() || self.boards.opening || self.screen == Screen::Onboarding {
            return;
        }
        if let Some(window) = self.boards.window {
            cx.defer(move |app| {
                let _ = window.update(app, |_, window, _| window.activate_window());
            });
            return;
        }
        self.have_board();
        self.boards.opening = true;
        let (me, at, above) = (cx.entity(), self.boards.place, !self.boards.unpinned);
        cx.defer(move |app| {
            let opening = ui_board::open(me.clone(), at, above, app);
            app.spawn(async move |cx| {
                let opened = opening.await;
                me.update(cx, |this, cx| {
                    this.boards.opening = false;
                    this.boards.window = opened;
                    if this.locked.is_some() {
                        this.hide_board(cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        });
    }

    /// Whether the window is open, or comes back with the end of the lock.
    pub(crate) fn board_shown(&self) -> bool {
        self.boards.window.is_some() || self.boards.ends_open || self.locked.as_ref().is_some_and(|l| l.board)
    }

    /// The board's window, to close as rosier ends. It is open again at the next
    /// start.
    pub(crate) fn board_ends(&mut self) -> Option<WindowHandle<BoardView>> {
        self.save_board_view();
        let window = self.boards.window.take()?;
        self.boards.ends_open = true;
        Some(window)
    }

    /// Opens the board's window where the last session had it.
    pub(crate) fn restore_board(&mut self, [x, y, w, h]: [i32; 4], cx: &mut Context<Self>) {
        let at = |n: i32| gpui::px(n as f32);
        self.boards.place =
            Some(Bounds { origin: gpui::point(at(x), at(y)), size: gpui::size(at(w.max(420)), at(h.max(260))) });
        if let Some(locked) = &mut self.locked {
            locked.board = true;
        } else {
            self.open_board(cx);
        }
    }

    /// Whether `source` is hidden from the library, itself or with its folder.
    pub(crate) fn hidden_on_board(&self, source: &Source) -> bool {
        self.lib.excluded.iter().any(|x| source.path.starts_with(x))
            || self.lib.find(&source.path).is_some_and(|i| self.lib.is_hidden(i))
    }

    /// Whether the board is on screen, for the button on the tiles.
    pub(crate) fn board_open(&self) -> bool {
        self.boards.window.is_some()
    }

    /// Reads the board shown last, or makes the first one.
    fn have_board(&mut self) {
        if std::mem::replace(&mut self.boards.loaded, true) {
            return;
        }
        if self.private {
            self.boards.name = i18n::t("board.private").to_string();
            return;
        }
        if let Err(e) = self.read_boards(None) {
            log::warn!("reading the boards: {e:#}");
            self.boards.name = i18n::tf("board.name", &[("n", "1".into())]);
        }
    }

    /// Reads the list of boards and board `id`, or the one shown last. Makes one
    /// when there is none.
    fn read_boards(&mut self, id: Option<i64>) -> anyhow::Result<()> {
        let conn = db::open(&self.db_path)?;
        let mut list = boards::list(&conn)?;
        if list.is_empty() {
            boards::create(&conn, &new_name(&list), now_ms())?;
            list = boards::list(&conn)?;
        }
        let of = id.and_then(|id| list.iter().find(|b| b.id == id)).unwrap_or(&list[0]).clone();
        let board = boards::load(&conn, of.id)?.unwrap_or_default();
        boards::used(&conn, of.id, now_ms())?;
        self.boards.list = boards::list(&conn)?;
        (self.boards.id, self.boards.name, self.boards.board) = (Some(of.id), of.name, board);
        Ok(())
    }

    /// Lets go of everything drawn for the board that was shown.
    fn board_changed(&mut self, cx: &mut Context<Self>) {
        let b = &mut self.boards;
        b.turn += 1;
        b.reading = 0;
        b.picked.clear();
        b.looking = None;
        b.view_unsaved = false;
        let images = b.pictures.drain().filter_map(|(_, p)| p.image).collect();
        drop_images(images, cx);
        cx.notify();
    }

    /// Shows board `id`.
    pub(crate) fn show_board(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.boards.id == Some(id) || self.boards.private() {
            return;
        }
        self.save_board_view();
        // What was given to be saved for it is there first.
        let saved = self.saved();
        cx.spawn(async move |this, cx| {
            let _ = saved.recv().await;
            let _ = this.update(cx, |this, cx| {
                if this.boards.private() {
                    return;
                }
                if let Err(e) = this.read_boards(Some(id)) {
                    this.flash_note(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]), cx);
                }
                this.board_changed(cx);
            });
        })
        .detach();
    }

    pub(crate) fn new_board(&mut self, cx: &mut Context<Self>) {
        self.make_board(None, Board::default(), cx);
    }

    fn make_board(&mut self, name: Option<String>, board: Board, cx: &mut Context<Self>) {
        if self.boards.private() {
            return;
        }
        self.save_board_view();
        let made = db::open(&self.db_path).and_then(|conn| {
            let name = name.unwrap_or_else(|| new_name(&self.boards.list));
            let id = boards::create(&conn, &name, now_ms())?;
            Ok((id, name, boards::list(&conn)?))
        });
        match made {
            Ok((id, name, list)) => {
                (self.boards.id, self.boards.name, self.boards.list) = (Some(id), name, list);
                self.boards.board = board;
                self.board_changed(cx);
                self.save_board();
            }
            Err(e) => self.flash_note(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]), cx),
        }
    }

    pub(crate) fn rename_board(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(id) = self.boards.id.filter(|_| !name.is_empty()) else { return };
        if let Some(b) = self.boards.list.iter_mut().find(|b| b.id == id) {
            b.name.clone_from(&name);
        }
        self.boards.name.clone_from(&name);
        self.save(super::Mark::BoardName(id, name));
        cx.notify();
    }

    /// Deletes the board on screen, and shows the one before it. It can be brought
    /// back for a while.
    pub(crate) fn delete_board(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.boards.id else { return };
        let (name, board) = (self.boards.name.clone(), std::mem::take(&mut self.boards.board));
        self.save(super::Mark::BoardGone(id));
        let saved = self.saved();
        self.boards.view_unsaved = false;
        self.show_a_while_board((name, board), cx);
        cx.spawn(async move |this, cx| {
            let _ = saved.recv().await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = this.read_boards(None) {
                    log::warn!("reading the boards: {e:#}");
                }
                this.board_changed(cx);
            });
        })
        .detach();
    }

    fn show_a_while_board(&mut self, gone: (String, Board), cx: &mut Context<Self>) {
        self.boards.deleted = Some(gone);
        let turn = self.boards.turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REGRET).await;
            let _ = this.update(cx, |this, cx| {
                // Unless another was deleted since.
                if this.boards.turn <= turn + 1 {
                    this.boards.deleted = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn bring_board_back(&mut self, cx: &mut Context<Self>) {
        if let Some((name, board)) = self.boards.deleted.take() {
            self.make_board(Some(name), board, cx);
        }
    }

    /// Does `change` to the board, and saves it when it says that something changed.
    pub(crate) fn on_board(&mut self, change: impl FnOnce(&mut Boards) -> bool, cx: &mut Context<Self>) {
        if change(&mut self.boards) {
            self.save_board();
        }
        let Boards { board, picked, pictures, looking, .. } = &mut self.boards;
        picked.retain(|id| board.item(*id).is_some());
        looking.take_if(|id| board.item(*id).is_none());
        let gone: Vec<u64> = pictures.keys().copied().filter(|id| board.item(*id).is_none()).collect();
        let images = gone.iter().filter_map(|id| pictures.remove(id)?.image).collect();
        drop_images(images, cx);
        cx.notify();
    }

    fn save_board(&mut self) {
        self.boards.view_unsaved = false;
        if let Some(id) = self.boards.id {
            let b = &self.boards.board;
            let kept = Board::with(b.items().to_vec(), b.view, b.locked);
            self.save(super::Mark::Board(id, Arc::new(kept)));
        }
    }

    /// Notes that the board is looked at from another place, which is saved after a
    /// while.
    pub(crate) fn board_view_moved(&mut self, cx: &mut Context<Self>) {
        self.boards.view_unsaved = true;
        cx.notify();
    }

    pub(crate) fn save_board_view(&mut self) {
        if self.boards.view_unsaved {
            self.save_board();
        }
    }

    /// Puts `sources` on the board, near `near` or beside the others.
    ///
    /// Outside private mode a file that only that mode knows is left out, as the
    /// board is kept.
    pub(crate) fn put_on_board(&mut self, sources: Vec<Source>, near: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.have_board();
        let all = sources.len();
        let sources: Vec<Source> =
            sources.into_iter().filter(|s| self.boards.private() || !self.in_private_source(&s.path)).collect();
        if sources.len() < all {
            self.board_note("board.only-private", cx);
        }
        // Those there already are shown where they are.
        let (there, new): (Vec<_>, Vec<_>) = sources.into_iter().partition(|s| self.boards.board.find(s).is_some());
        let there: HashSet<u64> = there.iter().filter_map(|s| self.boards.board.find(s)).collect();
        if new.is_empty() {
            if !there.is_empty() {
                self.boards.picked.clone_from(&there);
                self.boards.show = Some(there);
                cx.notify();
            }
            return;
        }
        let turn = self.boards.turn;
        self.boards.measuring += 1;
        cx.spawn(async move |this, cx| {
            let measured = cx
                .background_executor()
                .spawn(async move {
                    use rayon::prelude::*;
                    new.into_par_iter().map(measured).collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.boards.measuring -= 1;
                if this.boards.turn != turn {
                    return;
                }
                let failed = measured.iter().filter(|m| m.is_none()).count();
                if failed > 0 {
                    this.board_note("board.unreadable", cx);
                }
                let mut added = there;
                this.on_board(
                    |b| {
                        let before = b.board.items().len();
                        added.extend(b.board.add(measured.into_iter().flatten().collect(), near));
                        // One is picked, to be moved or sized next. Several are not, as
                        // a drag of one would take the others along.
                        b.picked = if added.len() == 1 { added.clone() } else { HashSet::new() };
                        b.show = Some(added);
                        b.board.items().len() > before
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// A note in both windows.
    fn board_note(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.flash_note(i18n::t(key).to_string(), cx);
    }

    /// The pictures that tile `i` stands for. A burst is all its photos.
    fn sources_of_tile(&self, i: usize) -> Vec<Source> {
        let of = |i: usize| self.lib.entries.get(i);
        let burst = self.stacks.burst(i).map_or_else(|| vec![i], <[usize]>::to_vec);
        let source = |e: &Entry| Source { path: e.path.clone(), page: (e.kind == Kind::Book).then_some(0) };
        burst.into_iter().filter_map(of).map(source).collect()
    }

    /// Whether what tile `i` stands for is on the board.
    pub(crate) fn tile_on_board(&self, i: usize) -> bool {
        let sources = self.sources_of_tile(i);
        !sources.is_empty() && sources.iter().all(|s| self.boards.board.find(s).is_some())
    }

    /// Puts tile `i` on the board, or takes it off.
    pub(crate) fn toggle_tile_on_board(&mut self, i: usize, cx: &mut Context<Self>) {
        let sources = self.sources_of_tile(i);
        if !self.tile_on_board(i) {
            return self.put_on_board(sources, None, cx);
        }
        if self.boards.board.locked {
            return self.board_note("board.closed", cx);
        }
        let ids: HashSet<u64> = sources.iter().filter_map(|s| self.boards.board.find(s)).collect();
        self.on_board(|b| b.board.take_off(&ids), cx);
    }

    /// Puts tile `i` on the board (Shift+G), and opens the window.
    pub(crate) fn tile_to_board(&mut self, i: usize, cx: &mut Context<Self>) {
        self.put_on_board(self.sources_of_tile(i), None, cx);
        if self.boards.window.is_none() {
            self.open_board(cx);
        }
    }

    /// Puts what pane `ix` shows on the board (Shift+G), a spread as both its pages.
    pub(crate) fn pane_to_board(&mut self, ix: usize, cx: &mut Context<Self>) {
        let sources = self.sources_of_pane(ix);
        if sources.is_empty() {
            return;
        }
        self.put_on_board(sources, None, cx);
        if self.boards.window.is_none() {
            self.open_board(cx);
        }
    }

    pub(crate) fn sources_of_pane(&self, ix: usize) -> Vec<Source> {
        let Some(p) = self.panes.get(ix) else { return Vec::new() };
        let Some(path) = p.current().and_then(|i| self.lib.path(i)).map(Path::to_path_buf) else { return Vec::new() };
        if let (Some(book), Some(l)) = (&p.book, p.layout) {
            let shown = l.shown_pages(p.page, book.len(), &self.alone(ix));
            let mut pages: Vec<usize> = shown.into_iter().map(|k| p.orig_page(k)).collect();
            pages.dedup();
            return pages.into_iter().map(|page| Source { path: path.clone(), page: Some(page) }).collect();
        }
        // Pictures of a folder side by side.
        if let Some((two, _)) = self.book_view(ix) {
            return two.iter().map(|e| Source { path: e.path.clone(), page: None }).collect();
        }
        vec![Source { path, page: None }]
    }

    /// Puts what every pane shows on the board.
    pub(crate) fn panes_to_board(&mut self, cx: &mut Context<Self>) {
        let all: Vec<Source> = (0..self.panes.len()).flat_map(|ix| self.sources_of_pane(ix)).collect();
        if !all.is_empty() {
            self.put_on_board(all, None, cx);
        }
        if self.boards.window.is_none() {
            self.open_board(cx);
        }
    }

    /// Opens the picked pictures in the panes of the main window. False when there
    /// are none, or more than four.
    pub(crate) fn board_to_panes(&mut self, cx: &mut Context<Self>) -> bool {
        let sources: Vec<Source> = self
            .boards
            .picked_pictures()
            .iter()
            .filter_map(|id| self.boards.board.item(*id)?.source.clone())
            .filter(|s| s.path.exists())
            .collect();
        if sources.is_empty() || sources.len() > 4 {
            return false;
        }
        if self.boards.before.is_none() {
            let panes = self.panes.iter().map(|p| {
                let file = p.current().and_then(|i| self.lib.path(i)).map(PathBuf::from);
                Some(PaneState { source: p.source.clone()?, file, listed: p.listed, preferences: p.preferences() })
            });
            self.boards.before = Some(Before {
                panes: panes.collect(),
                side: self.split_side,
                in_player: self.screen == Screen::Split,
                focused: self.focused,
                shown: 0,
            });
        }
        if let Some(before) = &mut self.boards.before {
            before.shown = sources.len();
        }
        self.boards.pages.clear();
        if sources.len() == 2 {
            self.split_side = true;
        }
        self.set_split(if sources.len() > 2 { 4 } else { sources.len() }, cx);
        for (ix, s) in sources.iter().enumerate() {
            if let Some(page) = s.page {
                self.boards.pages.push((ix, s.path.clone(), page));
            }
            self.dropped(std::slice::from_ref(&s.path), Some(ix), cx);
        }
        for ix in sources.len()..self.panes.len() {
            let images = self.panes[ix].clear();
            drop_images(images, cx);
        }
        self.show_main(cx);
        cx.notify();
        true
    }

    fn show_main(&self, cx: &mut Context<Self>) {
        if let Some(main) = self.main_window {
            cx.defer(move |app| {
                let _ = main.update(app, |_, window, _| window.activate_window());
            });
        }
    }

    /// Takes the panes to the pages picked on the board, once their books are open.
    pub(crate) fn go_to_board_pages(&mut self, cx: &mut Context<Self>) {
        for (ix, path, page) in std::mem::take(&mut self.boards.pages) {
            let Some(p) = self.panes.get(ix) else { continue };
            if p.current().and_then(|i| self.lib.path(i)).is_some_and(|now| now != path) {
                continue;
            }
            if p.book.is_none() || !p.resumed {
                self.boards.pages.push((ix, path, page));
                continue;
            }
            let to = p.shown_page(page);
            self.go_to_page(ix, to, cx);
        }
    }

    /// Puts the panes back as they were before pictures of the board took them.
    pub(crate) fn back_from_board(&mut self, cx: &mut Context<Self>) {
        let Some(before) = self.boards.before.take() else { return };
        self.boards.pages.clear();
        self.split_side = before.side;
        self.set_split(before.panes.len().max(1), cx);
        for ix in 0..self.panes.len() {
            let images = self.panes[ix].clear();
            drop_images(images, cx);
        }
        let mut then = self.session();
        (then.panes, then.in_player) = (before.panes, before.in_player);
        if !before.in_player {
            self.go_browse(None, cx);
        }
        self.session_files_gone = false;
        self.restore = Some(then);
        self.restore_panes(cx);
        self.set_focus(before.focused.min(self.panes.len() - 1));
        // To the board as well, which the main window may cover.
        if self.board_shown() {
            self.open_board(cx);
        }
        cx.notify();
    }

    /// Selects the tile of the picture on the board that was picked.
    pub(crate) fn board_in_library(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.board_tile() else { return };
        self.go_browse(None, cx);
        if !self.shown.contains(&i) {
            self.kind = crate::library::KindFilter::All;
            self.orientation = crate::library::Orientation::All;
            self.set_scope(Scope::All, cx);
            if let (Some(main), search) = (self.main_window, self.search.clone()) {
                cx.defer(move |app| {
                    let _ = main.update(app, |_, window, app| search.update(app, |s, cx| s.clear(window, cx)));
                });
            }
        }
        self.recompute_shown();
        self.select(i);
        self.show_main(cx);
        cx.notify();
    }

    /// The tile of the only picture picked, unless its file is not in the library.
    pub(crate) fn board_tile(&self) -> Option<usize> {
        let picked = self.boards.picked_pictures();
        let [id] = picked[..] else { return None };
        let path = &self.boards.board.item(id)?.source.as_ref()?.path;
        let i = self.lib.find(path).filter(|&i| crate::library::kept(self.lib.entries[i].id))?;
        Some(self.stacks.tile_of(i))
    }

    /// Has picture `id` show the file at `path` in place of its own.
    pub(crate) fn board_file_found(&mut self, id: u64, path: &Path, cx: &mut Context<Self>) {
        let path = media::canonical_or_original(path);
        let Some(file) = media::entry(path.clone(), || std::fs::metadata(&path).ok()) else {
            return self.board_note("board.unreadable", cx);
        };
        let gone = self.boards.pictures.remove(&id).and_then(|p| p.image);
        drop_images(gone.into_iter().collect(), cx);
        self.on_board(|b| b.board.relink(id, path, stamp_of(&file)), cx);
    }

    /// Reads the pictures of the board that are in `view` of a window of `size`, as
    /// large as they are drawn at `scale`, the nearest to its middle first. Those out
    /// of view are kept small.
    pub(crate) fn read_board_pictures(&mut self, size: (f32, f32), scale: f32, cx: &mut Context<Self>) {
        let b = &mut self.boards;
        let view = b.board.view;
        let mut wanted: Vec<(f32, u64, u32)> = Vec::new();
        let mut let_go = Vec::new();
        for i in b.board.items().iter().filter(|i| i.source.is_some()) {
            let (x, y, w, h) = view.on_screen((i.x, i.y, i.w, i.h));
            let looked_at = b.looking == Some(i.id);
            let near = |at: f32, long: f32, room: f32| at < room * 1.5 && at + long > -room * 0.5;
            let in_view = looked_at || near(x, w, size.0) && near(y, h, size.1);
            let p = b.pictures.entry(i.id).or_insert(Picture::NEW);
            let drawn = if looked_at { size.0.max(size.1) } else { w.max(h) } * scale;
            let long = if in_view { (drawn.max(1.0) as u32).next_power_of_two().clamp(SMALL, 8192) } else { SMALL };
            if !in_view && p.long > 2 * SMALL && !p.reading {
                let_go.extend(p.image.take());
                (p.long, p.shows) = (0, Shows::Nothing);
            }
            let settled = matches!(p.shows, Shows::Missing | Shows::Another | Shows::Broken);
            if !p.reading && !settled && p.long < long {
                let (dx, dy) = (x + w / 2.0 - size.0 / 2.0, y + h / 2.0 - size.1 / 2.0);
                let first = if looked_at { -1.0 } else { dx * dx + dy * dy };
                // One with nothing to show yet comes before one to sharpen.
                wanted.push((first + if p.image.is_some() { 1e12 } else { 0.0 }, i.id, long));
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let free = READS.saturating_sub(b.reading);
        let turn = b.turn;
        for (_, id, long) in wanted.into_iter().take(free) {
            let Some(item) = b.board.item(id) else { continue };
            let (Some(source), stamp) = (item.source.clone(), item.stamp) else { continue };
            b.reading += 1;
            if let Some(p) = b.pictures.get_mut(&id) {
                p.reading = true;
            }
            cx.spawn(async move |this, cx| {
                let done = cx.background_executor().spawn(async move { read(&source, stamp, long) }).await;
                let _ = this.update(cx, |this, cx| {
                    if this.boards.turn != turn {
                        return;
                    }
                    this.boards.reading -= 1;
                    let Some(p) = this.boards.pictures.get_mut(&id) else { return };
                    let old = p.image.take();
                    *p = Picture { image: done.image, long, shows: done.shows, reading: false };
                    drop_images(old.into_iter().collect(), cx);
                    cx.notify();
                });
            })
            .detach();
        }
        drop_images(let_go, cx);
    }

    /// Looks again for the files that were not there.
    pub(crate) fn look_for_board_files(&mut self, cx: &mut Context<Self>) {
        if self.boards.window.is_none() {
            return;
        }
        for p in self.boards.pictures.values_mut().filter(|p| p.shows == Shows::Missing && !p.reading) {
            *p = Picture::NEW;
        }
        cx.notify();
    }

    /// Closes the window as rosier locks. It opens again where it was with the
    /// unlocking.
    pub(crate) fn hide_board(&mut self, cx: &mut Context<Self>) {
        let Some(window) = self.boards.window.take() else { return };
        self.save_board_view();
        if let Some(locked) = &mut self.locked {
            locked.board = true;
        }
        let me = cx.entity();
        cx.defer(move |app| {
            let at = window.update(app, |_, window, _| {
                let at = window.bounds();
                window.remove_window();
                at
            });
            me.update(app, |this, _| this.boards.place = at.ok().or(this.boards.place));
        });
    }

    /// Private mode has an empty board of its own. The usual one is put aside, and
    /// comes back with the end of the mode.
    pub(crate) fn board_goes_private(&mut self, cx: &mut Context<Self>) {
        if self.private {
            self.save_board_view();
            if let Some(id) = self.boards.id.take() {
                let (name, board) = (std::mem::take(&mut self.boards.name), std::mem::take(&mut self.boards.board));
                self.boards.aside = Some(Aside { id, name, board });
            }
            self.boards.name = i18n::t("board.private").to_string();
            self.boards.loaded = true;
        } else {
            match self.boards.aside.take() {
                Some(Aside { id, name, board }) => {
                    (self.boards.id, self.boards.name, self.boards.board) = (Some(id), name, board);
                }
                // None was read before the mode.
                None => {
                    (self.boards.board, self.boards.loaded) = (Board::default(), false);
                    if self.boards.window.is_some() {
                        self.have_board();
                    }
                }
            }
            // The panes show its pictures no more after Back.
            self.boards.before = None;
        }
        self.boards.deleted = None;
        self.board_changed(cx);
    }
}

/// "Board 2" and so on, the first that no board in `list` has.
fn new_name(list: &[Listed]) -> String {
    let name = |n: usize| i18n::tf("board.name", &[("n", n.to_string())]);
    (list.len() + 1..).map(name).find(|n| list.iter().all(|b| b.name != *n)).unwrap_or_default()
}

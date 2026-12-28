//! What rosier does with the boards (#456). They are kept here, and `ui_board` is
//! the window that shows one of them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AppContext as _, Bounds, Context, Entity, Pixels, RenderImage, WindowHandle};

use super::{Rosier, Screen};
use crate::board::{Board, New, Source, Stamp};
use crate::db::boards::{self, Listed};
use crate::library::Scope;
use crate::media::{self, Entry, Kind};
use crate::pane::Compared;
use crate::render_images::{drop_images, render_shown};
use crate::ui_board::{self, BoardView};
use crate::{db, i18n, thumb};

/// How many pictures of a board are read at once.
const READS: usize = 4;
/// How long the board's window stays black as rosier locks, before it closes.
const CLOSED_AFTER: Duration = Duration::from_millis(80);
/// How long a deleted board can be brought back.
pub(crate) const REGRET: Duration = Duration::from_secs(8);
/// The longest side a picture out of view is kept at.
const SMALL: u32 = 256;
/// How long a change may take to be saved before the board says that it is not.
const SAVED_IN: Duration = Duration::from_secs(3);
/// How close to the right edge of the main window the board's goes back into it.
const HOME: f32 = 160.0;
/// What is said when another rosier has the boards.
const ELSEWHERE: &str = "board.elsewhere";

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
    /// The number of the read under way.
    reading: Option<u64>,
    /// What was read. The item may be another file since, as after an undo.
    pub(crate) of: (Source, Option<Stamp>),
    /// The file as it was then. None when there was none.
    seen: Option<Stamp>,
    /// The number of the last read that is over.
    read: u64,
    /// How many pages the book has.
    pages: usize,
}

impl Picture {
    fn new(of: (Source, Option<Stamp>)) -> Picture {
        Picture { image: None, long: 0, shows: Shows::Nothing, reading: None, of, seen: None, read: 0, pages: 0 }
    }
}

/// The panes as they were before pictures of the board took them.
pub(crate) struct Before {
    lent: super::split::Lent,
    in_player: bool,
    /// The pane that the next pick in the library was for.
    picking: (Option<usize>, bool),
    /// Taken in private mode. They are given back as it ends, so that nothing of it
    /// stays on screen.
    pub(super) private: bool,
    pub(crate) shown: usize,
}

/// A picture in the small one of a board, where it lies in a square of 1.
pub(crate) struct Tiny {
    /// Asked every time whether it may be shown.
    pub(crate) source: Source,
    pub(crate) at: crate::board::Rect,
    pub(crate) image: Option<Arc<RenderImage>>,
}

/// How many pictures the small one of a board has at most.
const TINY: usize = 12;

/// A note as it is written.
pub(crate) struct Draft {
    /// None is a new one.
    pub id: Option<u64>,
    pub at: crate::board::Rect,
    pub color: u8,
    pub text: String,
    /// How tall the text is, with the room around it.
    pub tall: f32,
}

/// A board that is not on screen.
struct Put {
    name: String,
    board: Board,
}

#[derive(Default)]
pub(crate) struct Boards {
    /// A window of its own has the board, when it is open and `apart`.
    pub(crate) window: Option<WindowHandle<BoardView>>,
    /// The board beside the library, when it is open and not `apart`.
    pub(crate) dock: Option<Entity<BoardView>>,
    pub(crate) apart: bool,
    /// The window is held where it goes back beside the library when it is let go of.
    pub(crate) homing: bool,
    /// How wide it is there. 0 is as wide as it is at first.
    pub(crate) dock_w: f32,
    /// How wide it is drawn now, and where a drag of its edge began, with the width.
    pub(crate) dock_shown: f32,
    pub(crate) dock_drag: Option<(f32, f32)>,
    /// The tiles that are dragged and the picture of the one held, to be put on the board
    /// where they are let go of. `over` is where it is in the board's own window.
    pub(crate) dragged: Option<(Vec<PathBuf>, Option<Arc<RenderImage>>)>,
    pub(crate) over: Option<(f32, f32)>,
    /// It is past the edge of the main window, where the system does not tell what it is
    /// over. It may be the board.
    pub(crate) above: bool,
    /// What the next sticky note is colored.
    pub(crate) color: u8,
    /// The note that is being written, to be kept however the writing ends.
    pub(crate) draft: Option<Draft>,
    /// The videos rest while the viewer is where the board beside the library was.
    resting: bool,
    /// Where the window was when rosier ended. It was not opened again, as rosier was
    /// started to show a file, and is noted for the start after.
    pub(crate) waits: Option<[i32; 4]>,
    /// The board is to be shown beside the library once that is read.
    pub(crate) dock_waits: bool,
    opening: bool,
    /// None is private mode's, which is kept nowhere, or none was read yet.
    id: Option<i64>,
    /// While this rosier has the boards, which no other works on then.
    held: Option<crate::cli::BoardsLock>,
    saving: Arc<super::writer::Saving>,
    /// The others shown since rosier started, with what can be undone on each.
    kept: HashMap<i64, Put>,
    pub(crate) name: String,
    pub(crate) board: Board,
    /// Read from the database.
    loaded: bool,
    /// Why no board could be read, which is the database or another rosier that has
    /// them. Nothing is put on this one, as it would be lost. It is tried again every
    /// now and then.
    pub(crate) unread: Option<&'static str>,
    pub(crate) list: Vec<Listed>,
    pub(crate) picked: HashSet<u64>,
    pub(crate) pictures: HashMap<u64, Picture>,
    /// The one that fills the window.
    pub(crate) looking: Option<u64>,
    pub(crate) notes_hidden: bool,
    /// Not above other windows. Said this way round for it to be so at first.
    pub(crate) unpinned: bool,
    /// The board that was deleted last, while it can be brought back.
    pub(crate) deleted: Option<(i64, String, Board)>,
    /// The number that a deleted board got as it was brought back.
    became: HashMap<i64, i64>,
    /// Those deleted since rosier started. The database may still have them.
    gone: HashSet<i64>,
    /// Counts the boards deleted, for each to be let go of at its own time.
    deletions: u64,
    /// The board of the usual mode while private mode has one of its own.
    aside: Option<(i64, Put)>,
    pub(crate) before: Option<Before>,
    pub(crate) view_unsaved: bool,
    /// Goes up when another board comes, so that what was begun on the last one is not
    /// done to this one.
    pub(crate) turn: u64,
    /// How many files are being read, for any board.
    reading: usize,
    /// Numbers the reads.
    reads: u64,
    /// How many times files are being looked at, to be put on a board.
    measuring: usize,
    /// The board whose files are being looked at, for what changed (see `turn`).
    looking_after: Option<u64>,
    /// Counts the times the small pictures of the boards were asked for.
    tinies: u64,
    /// The small pictures of the boards in the list, while that is open.
    pub(crate) tiny: HashMap<i64, Vec<Tiny>>,
    /// Since when something is not saved.
    owing: Option<Instant>,
    /// Counts the windows opened. The lock closes one a moment after it is let go of.
    pub(crate) opened: u64,
    /// The size of the plane in the window, once it was drawn.
    pub(crate) plane: Option<(f32, f32)>,
    /// The videos that play.
    pub(crate) plays: Vec<Play>,
    /// Where the window is, for the next start.
    pub(crate) place: Option<Bounds<Pixels>>,
    /// rosier ends with the window open, which then comes back at the next start.
    ends_open: bool,
    /// What was just put on the board, to bring into view.
    pub(crate) show: Option<HashSet<u64>>,
}

impl Boards {
    pub(crate) fn private(&self) -> bool {
        self.id.is_none() && self.unread.is_none()
    }

    /// Whether pictures or the window are still to come, for the E2E tests.
    #[cfg(feature = "devtools")]
    pub(crate) fn busy(&self) -> bool {
        self.opening || self.reading > 0 || self.measuring > 0
    }

    #[cfg(test)]
    pub(crate) fn board_loaded(&self) -> bool {
        self.loaded
    }

    pub(crate) fn current(&self) -> Option<i64> {
        self.id
    }

    /// Whether another rosier has the boards, as far as this one knows.
    pub(super) fn elsewhere(&self) -> bool {
        self.unread == Some(ELSEWHERE)
    }

    /// Whether something done to a board is still not saved after a while.
    pub(crate) fn unsaved(&self) -> bool {
        self.owing.is_some_and(|since| since.elapsed() >= SAVED_IN)
    }

    /// Takes the board off the screen, to be shown again with all that can be undone.
    fn put_by(&mut self) {
        self.board.drag_dropped();
        if let Some(id) = self.id.take() {
            let (name, board) = (std::mem::take(&mut self.name), std::mem::take(&mut self.board));
            self.kept.insert(id, Put { name, board });
        }
    }

    fn show(&mut self, id: i64, Put { name, board }: Put) {
        (self.id, self.name, self.board) = (Some(id), name, board);
        (self.loaded, self.unread) = (true, None);
        // The one shown last is the first in the list.
        self.list.sort_by_key(|b| b.id != id);
    }

    /// The picked pictures in the order they were added.
    pub(crate) fn picked_pictures(&self) -> Vec<u64> {
        self.board.as_added().into_iter().filter(|id| self.picked.contains(id)).collect()
    }
}

/// The part of a window of `plane` that the bars at its bottom leave free.
fn clear((w, h): (f32, f32)) -> (f32, f32) {
    (w, (h - 56.0).max(h / 2.0))
}

/// A video that plays on the board.
pub(crate) struct Play {
    pub(crate) id: u64,
    /// Tells it from an earlier one of the same picture.
    number: u64,
    source: Source,
    pub(crate) video: Option<crate::video::Video>,
    pub(crate) frame: Option<Arc<RenderImage>>,
    pub(crate) paused: bool,
    pub(crate) muted: bool,
    /// The size its frames are made for.
    size: (u32, u32),
}

/// How many videos play on the board at once.
const PLAYS: usize = 4;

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
    match (file.kind == Kind::Book, source.page) {
        (true, None) => source.page = Some(0),
        (false, Some(_)) => return None,
        _ => {}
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

/// The file at `path` as it is now, or None when there is none.
fn stamp_now(path: &Path) -> Option<Stamp> {
    let md = std::fs::metadata(path).ok()?;
    media::entry(path.to_path_buf(), || Some(md)).map(|e| stamp_of(&e))
}

fn same_stamp(a: Stamp, b: Stamp) -> bool {
    let version = |(size, mtime, mtime_ns): Stamp| media::Version { size, mtime, mtime_ns };
    version(a).same_as(version(b))
}

/// What a read of a picture came to.
struct Read {
    image: Option<Arc<RenderImage>>,
    shows: Shows,
    seen: Option<Stamp>,
    pages: usize,
}

fn read(source: &Source, stamp: Option<Stamp>, long: u32) -> Read {
    let Ok(md) = std::fs::metadata(&source.path) else {
        return Read { image: None, shows: Shows::Missing, seen: None, pages: 0 };
    };
    let file = media::entry(source.path.clone(), || Some(md));
    let seen = file.as_ref().map(stamp_of);
    let nothing = |shows| Read { image: None, shows, seen, pages: 0 };
    let Some(file) = file else { return nothing(Shows::Broken) };
    if !stamp.is_none_or(|was| same_stamp(was, stamp_of(&file))) {
        return nothing(Shows::Another);
    }
    let Some(e) = entry_of(source) else { return nothing(Shows::Broken) };
    let image = if e.kind == Kind::Video {
        thumb::make_kept(&e, 512 | thumb::WHOLE, false).ok().and_then(crate::render_images::to_render_image)
    } else {
        thumb::decode_first(&e, long).ok().and_then(|d| render_shown(d, long))
    };
    let shows = if image.is_some() { Shows::Picture } else { Shows::Broken };
    let pages = source.page.map_or(0, |_| crate::book::pages(&source.path).map_or(0, |p| p.len()));
    Read { image, shows, seen, pages }
}

/// The largest of `items`, with where each lies in a square of 1 that holds the board.
fn tiny(items: Vec<crate::board::Item>, hidden: impl Fn(&Source) -> bool) -> Option<Vec<Tiny>> {
    let all = Board::with(items, crate::board::View::default(), false);
    let (x, y, w, h) = all.bounds(None)?;
    let side = w.max(h).max(1.0);
    let (left, top) = (x - (side - w) / 2.0, y - (side - h) / 2.0);
    let mut largest: Vec<_> = all.items().iter().enumerate().filter(|(_, i)| i.source.is_some()).collect();
    largest.sort_by(|(_, a), (_, b)| (b.w * b.h).total_cmp(&(a.w * a.h)));
    largest.truncate(TINY);
    // One over another as they lie.
    largest.sort_by_key(|(z, _)| *z);
    let one = |(_, i): (usize, &crate::board::Item)| {
        let source = i.source.clone()?;
        let at = ((i.x - left) / side, (i.y - top) / side, i.w / side, i.h / side);
        let image = (!hidden(&source)).then(|| read(&source, i.stamp, 64).image).flatten();
        Some(Tiny { source, at, image })
    };
    Some(largest.into_iter().filter_map(one).collect())
}

impl Rosier {
    /// Opens the board's window, or brings it to the front (G).
    pub(crate) fn open_board(&mut self, cx: &mut Context<Self>) {
        if self.locked.is_some() || self.boards.opening {
            return;
        }
        if let Some(window) = self.boards.window {
            cx.defer(move |app| {
                let _ = window.update(app, |_, window, _| window.activate_window());
            });
            return;
        }
        // On the first screen there is nothing to put on one, unless it was open
        // before.
        let no_library = self.lib.sources.is_empty() && self.screen == Screen::Onboarding;
        if no_library && self.boards.place.is_none() {
            return;
        }
        self.have_board();
        if self.boards.unread == Some(ELSEWHERE) {
            return self.board_note(ELSEWHERE, cx);
        }
        (self.boards.opened, self.boards.waits) = (self.boards.opened + 1, None);
        if !self.boards.apart {
            if self.boards.dock.is_none() {
                let (me, number) = (cx.entity(), self.boards.opened);
                self.boards.dock = Some(cx.new(|cx| BoardView::new(me, number, true, cx)));
                cx.notify();
            }
            return;
        }
        self.boards.opening = true;
        let (me, at, above) = (cx.entity(), self.boards.place, !self.boards.unpinned);
        let main = self.main_window;
        cx.defer(move |app| {
            let beside = main.and_then(|main| main.update(app, |_, window, _| window.bounds()).ok());
            let opening = ui_board::open(me.clone(), at, beside, above, app);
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

    /// Shows the board as someone asks for it. It begins beside the library, also when it
    /// was last closed in a window of its own. That window comes back with a start of
    /// rosier and the end of the lock alone.
    pub(crate) fn bring_board(&mut self, cx: &mut Context<Self>) {
        if self.boards.window.is_none() && !self.boards.opening && self.locked.is_none() {
            self.boards.apart = false;
        }
        self.open_board(cx);
    }

    /// Whether the board is beside the library, also behind the lock.
    pub(crate) fn board_docked(&self) -> bool {
        !self.boards.apart
            && (self.boards.dock.is_some() || self.boards.ends_open || self.locked.as_ref().is_some_and(|l| l.board))
    }

    /// Shows the board, or puts it away where it is beside the library (G and the button
    /// in the title bar). From the viewer it goes to the library, which has it.
    pub(crate) fn toggle_board(&mut self, cx: &mut Context<Self>) {
        if self.boards.apart || self.boards.dock.is_none() {
            self.bring_board(cx);
        } else if self.screen == Screen::Browse {
            return self.close_dock(cx);
        }
        if self.boards.dock.is_some() && self.screen == Screen::Split {
            self.go_browse(None, cx);
        }
    }

    /// Takes the board from beside the library. What is on it stays.
    pub(crate) fn close_dock(&mut self, cx: &mut Context<Self>) {
        if self.boards.dock.take().is_none() {
            return;
        }
        self.boards.board.drag_dropped();
        self.keep_draft(cx);
        self.save_board_view();
        self.drop_board_pictures(cx);
        self.drop_tiny_boards(cx);
        // The library has the keys again.
        self.keys_back = true;
        cx.notify();
    }

    /// Makes the board a window of its own, or has it beside the library again.
    pub(crate) fn set_board_apart(&mut self, apart: bool, cx: &mut Context<Self>) {
        self.close_dock(cx);
        if let Some(window) = self.boards.window.take() {
            self.boards.board.drag_dropped();
            self.keep_draft(cx);
            self.save_board_view();
            self.drop_board_pictures(cx);
            cx.defer(move |app| {
                let _ = window.update(app, |_, window, _| window.remove_window());
            });
        }
        (self.boards.apart, self.boards.homing) = (apart, false);
        self.open_board(cx);
        if !apart {
            if self.screen == Screen::Split {
                self.go_browse(None, cx);
            }
            self.show_main(cx);
        }
    }

    /// The board's window is held at `at` of the screen, by its bar. Close to the right
    /// edge of the main window, where the board was, it is about to go back.
    pub(crate) fn board_held_at(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let Some(main) = self.main_window else { return };
        let me = cx.entity();
        cx.defer(move |app| {
            let Ok(main) = main.update(app, |_, window, _| window.bounds()) else { return };
            me.update(app, |this, cx| this.board_held_over(at, main, cx));
        });
    }

    pub(crate) fn board_held_over(&mut self, at: gpui::Point<Pixels>, main: Bounds<Pixels>, cx: &mut Context<Self>) {
        let edge = gpui::px(HOME);
        let near = at.x > main.right() - edge && at.x < main.right() + edge / 2.0;
        let homing = near && at.y > main.top() && at.y < main.bottom();
        if self.boards.homing != homing {
            self.boards.homing = homing;
            cx.notify();
        }
    }

    /// The board's window was let go of.
    pub(crate) fn board_let_go_of(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.boards.homing) {
            self.set_board_apart(false, cx);
        }
    }

    /// Pulled out of the main window by its bar to `at` of the screen, the board is a
    /// window of its own there.
    pub(crate) fn pull_board_out(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let size = self.boards.place.map_or(gpui::size(gpui::px(900.0), gpui::px(680.0)), |b| b.size);
        let origin = at - gpui::point(size.width / 2.0, gpui::px(ui_board::BAR / 2.0));
        self.boards.place = Some(Bounds { origin, size });
        self.set_board_apart(true, cx);
    }

    pub(crate) fn restore_docked_board(&mut self, cx: &mut Context<Self>) {
        if let Some(locked) = &mut self.locked {
            locked.board = true;
        } else {
            self.open_board(cx);
        }
    }

    /// Whether the window is open, or comes back with the end of the lock.
    pub(crate) fn board_shown(&self) -> bool {
        self.boards.apart
            && (self.boards.window.is_some() || self.boards.ends_open || self.locked.as_ref().is_some_and(|l| l.board))
    }

    /// The board's window, to close as rosier ends. It is open again at the next
    /// start.
    pub(crate) fn board_ends(&mut self, cx: &mut Context<Self>) -> Option<WindowHandle<BoardView>> {
        self.keep_draft(cx);
        self.save_board_view();
        // It holds on to rosier, which would never end with it there.
        if self.boards.dock.take().is_some() {
            self.boards.ends_open = true;
        }
        let window = self.boards.window.take()?;
        self.boards.ends_open = true;
        Some(window)
    }

    /// Opens the board's window where the last session had it.
    pub(crate) fn restore_board(&mut self, [x, y, w, h]: [i32; 4], cx: &mut Context<Self>) {
        self.boards.apart = true;
        let at = |n: i32| gpui::px(n as f32);
        self.boards.place =
            Some(Bounds { origin: gpui::point(at(x), at(y)), size: gpui::size(at(w.max(420)), at(h.max(260))) });
        if let Some(locked) = &mut self.locked {
            locked.board = true;
        } else {
            self.open_board(cx);
        }
    }

    /// Why `source` leaves its place on the board blank, if it does. It is hidden, or no
    /// folder of the library has it any more.
    pub(crate) fn kept_off_board(&self, source: &Source) -> Option<&'static str> {
        // What is hidden is not known before the library is.
        let hidden = !self.loaded
            || self.lib.excluded.iter().any(|x| source.path.starts_with(x))
            || self.lib.find(&source.path).is_some_and(|i| self.lib.is_hidden(i));
        if hidden {
            return Some("board.hidden");
        }
        // Those that the scan leaves out are not in the library either.
        (!self.may_go_on_board(&source.path)).then_some("board.outside")
    }

    pub(crate) fn hidden_on_board(&self, source: &Source) -> bool {
        self.kept_off_board(source).is_some()
    }

    /// Whether the file at `path` may go on a board, which has pictures of the library
    /// alone. One that is only looked at would be forgotten by all but the board.
    fn may_go_on_board(&self, path: &Path) -> bool {
        crate::library::held_by(&self.lib.sources, &self.lib.excluded, path)
    }

    /// Whether item `id` of the board is a picture that may be shown.
    pub(crate) fn can_look_at(&self, id: u64) -> bool {
        self.boards.board.item(id).and_then(|i| i.source.as_ref()).is_some_and(|s| !self.hidden_on_board(s))
    }

    /// Whether the board is on screen, for the button on the tiles.
    pub(crate) fn board_open(&self) -> bool {
        self.boards.window.is_some() || self.boards.dock.is_some()
    }

    /// Reads the board shown last, or makes the first one.
    pub(crate) fn have_board(&mut self) {
        if self.boards.loaded {
            return;
        }
        if self.private {
            self.boards.loaded = true;
            self.boards.name = i18n::t("board.private").to_string();
            return;
        }
        let Some(mut held) = self.boards.held.take().or_else(|| crate::cli::boards_lock(&self.db_path)) else {
            self.boards.unread = Some(ELSEWHERE);
            return;
        };
        // Another rosier may have changed any of them.
        if !held.same {
            (self.boards.kept, self.boards.gone) = Default::default();
        }
        held.same = true;
        self.boards.held = Some(held);
        if let Err(e) = self.read_first_board() {
            log::warn!("reading the boards: {e:#}");
            self.boards.unread = Some("board.unread");
        }
    }

    /// Leaves the boards to another rosier once this one shows none and all is saved.
    /// Nothing is lost here by it, should no other want them.
    pub(super) fn let_boards_go(&mut self) {
        let b = &mut self.boards;
        let busy = b.window.is_some()
            || b.dock.is_some()
            || b.opening
            || b.measuring > 0
            || b.aside.is_some()
            || b.saving.owes();
        let locked = self.locked.as_ref().is_some_and(|l| l.board);
        if b.held.is_none() || busy || locked || b.view_unsaved || b.deleted.is_some() || b.private() {
            return;
        }
        b.put_by();
        b.loaded = false;
        b.turn += 1;
        b.held = None;
    }

    fn read_first_board(&mut self) -> anyhow::Result<()> {
        let conn = db::open(&self.db_path)?;
        // One that was just deleted may still be there.
        self.boards.list = boards::list(&conn)?.into_iter().filter(|b| !self.boards.gone.contains(&b.id)).collect();
        let Some(first) = self.boards.list.first().map(|b| b.id) else {
            return self.start_board(&conn, None, Board::default());
        };
        let put = self.find_board(&conn, first)?;
        self.boards.show(first, put);
        Ok(())
    }

    /// Board `id`, as it was left here or from the database.
    fn find_board(&mut self, conn: &rusqlite::Connection, id: i64) -> anyhow::Result<Put> {
        if let Err(e) = boards::used(conn, id, now_ms()) {
            log::warn!("noting the board shown: {e:#}");
        }
        if let Some(put) = self.boards.kept.remove(&id) {
            return Ok(put);
        }
        let board = boards::load(conn, id)?.ok_or_else(|| anyhow::anyhow!("board {id} is gone"))?;
        let name = self.boards.list.iter().find(|b| b.id == id).map_or_default(|b| b.name.clone());
        Ok(Put { name, board })
    }

    /// Makes a board called `name` with `board` on it, and shows it.
    fn start_board(&mut self, conn: &rusqlite::Connection, name: Option<String>, board: Board) -> anyhow::Result<()> {
        let name = name.unwrap_or_else(|| new_name(&self.boards.list));
        let id = boards::create(conn, &name, now_ms(), &board)?;
        self.boards.put_by();
        self.boards.list.insert(0, Listed { id, name: name.clone() });
        self.boards.show(id, Put { name, board });
        Ok(())
    }

    /// Lets go of everything drawn for the board that was shown, and of what was begun
    /// on it.
    fn board_changed(&mut self, cx: &mut Context<Self>) {
        let b = &mut self.boards;
        b.turn += 1;
        b.picked.clear();
        b.looking = None;
        b.show = None;
        b.view_unsaved = false;
        self.drop_board_pictures(cx);
        self.drop_tiny_boards(cx);
        cx.notify();
    }

    /// Lets go of the pictures read. They are read again when the board shows.
    pub(crate) fn drop_board_pictures(&mut self, cx: &mut Context<Self>) {
        self.end_board_plays(|_| true, cx);
        let images = self.boards.pictures.drain().filter_map(|(_, p)| p.image).collect();
        drop_images(images, cx);
    }

    /// Reads what the list of boards shows of each. What was read for it before is let
    /// go of.
    pub(crate) fn read_tiny_boards(&mut self, cx: &mut Context<Self>) {
        self.drop_tiny_boards(cx);
        if self.boards.private() {
            return;
        }
        let of = |id: i64| {
            let board = if self.boards.id == Some(id) { Some(&self.boards.board) } else { None };
            board.or(self.boards.kept.get(&id).map(|put| &put.board)).map(|b| b.items().to_vec())
        };
        let boards: Vec<_> = self.boards.list.iter().map(|b| (b.id, of(b.id))).collect();
        self.boards.tinies += 1;
        let (db_path, this_time) = (self.db_path.clone(), self.boards.tinies);
        let hidden = self.lib.excluded.clone();
        cx.spawn(async move |this, cx| {
            for (id, items) in boards {
                let (db_path, hidden) = (db_path.clone(), hidden.clone());
                let read = cx.background_executor().spawn(async move {
                    let kept = || Some(boards::load(&db::open(&db_path).ok()?, id).ok()??.items().to_vec());
                    tiny(items.or_else(kept)?, |s| hidden.iter().any(|x| s.path.starts_with(x)))
                });
                let Some(read) = read.await else { continue };
                let goes_on = this.update(cx, |this, cx| {
                    let wanted = this.boards.tinies == this_time && this.board_open();
                    if wanted {
                        this.boards.tiny.insert(id, read);
                        cx.notify();
                    } else {
                        drop_images(read.into_iter().filter_map(|t| t.image).collect(), cx);
                    }
                    wanted
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn drop_tiny_boards(&mut self, cx: &mut Context<Self>) {
        self.boards.tinies += 1;
        let images = self.boards.tiny.drain().flat_map(|(_, all)| all).filter_map(|t| t.image).collect();
        drop_images(images, cx);
    }

    pub(crate) fn board_play(&self, id: u64) -> Option<&Play> {
        self.boards.plays.iter().find(|p| p.id == id)
    }

    /// Whether item `id` is a video that can play there now.
    pub(crate) fn plays_on_board(&self, id: u64) -> bool {
        let shows = self.boards.pictures.get(&id).is_some_and(|p| p.shows == Shows::Picture);
        let video = |s: &Source| s.page.is_none() && media::kind_of(&s.path) == Some(Kind::Video);
        let source = self.boards.board.item(id).and_then(|i| i.source.as_ref());
        shows && source.is_some_and(video) && self.can_look_at(id)
    }

    /// The page that item `id` shows of its book, how many it has, and whether it is read
    /// to the left. None when it is no book, or not read yet.
    pub(crate) fn board_book(&self, id: u64) -> Option<(usize, usize, bool)> {
        let source = self.boards.board.item(id)?.source.as_ref()?;
        let (page, pages) = (source.page?, self.boards.pictures.get(&id)?.pages);
        let layout = self.lib.layouts.get(&source.path);
        let rtl = layout.map_or(self.settings.first_book.rtl, |l| l.rtl);
        (pages > 1).then_some((page, pages, rtl))
    }

    /// Turns the book that is item `id` to the next page or the one before, past those that
    /// lie on the board already.
    pub(crate) fn turn_on_board(&mut self, id: u64, on: bool, cx: &mut Context<Self>) {
        let Some((page, pages, _)) = self.board_book(id) else { return };
        let after: Vec<usize> = if on { (page + 1..pages).collect() } else { (0..page).rev().collect() };
        self.on_board(|b| after.into_iter().any(|page| b.board.turn_to(id, page)), cx);
    }

    /// Plays the video that is item `id`, muted at first, or pauses it. With too many
    /// playing the one started first stops.
    pub(crate) fn play_on_board(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(p) = self.boards.plays.iter_mut().find(|p| p.id == id) {
            p.paused = !p.paused;
            if let Some(v) = &p.video {
                v.set_paused(p.paused);
            }
            return cx.notify();
        }
        let Some(source) = self.boards.board.item(id).and_then(|i| i.source.clone()) else { return };
        if !self.plays_on_board(id) {
            return;
        }
        self.boards.reads += 1;
        let (number, path) = (self.boards.reads, source.path.clone());
        let new = Play { id, number, source, video: None, frame: None, paused: false, muted: true, size: (0, 0) };
        self.boards.plays.push(new);
        let many = self.boards.plays.len().saturating_sub(PLAYS);
        let old: Vec<u64> = self.boards.plays[..many].iter().map(|p| p.number).collect();
        self.end_board_plays(|p| old.contains(&p.number), cx);
        cx.spawn(async move |this, cx| {
            // libmpv takes a while to start, which would hold up the window.
            let start = move || crate::video::Video::start(&path, true, true, 100.0, 1.0, 0.0);
            let started = cx.background_executor().spawn(async move { start() }).await;
            let of = |this: &mut Self| this.boards.plays.iter().position(|p| p.number == number);
            let Ok((video, rx)) = started else {
                let _ = this.update(cx, |this, cx| this.end_board_plays(|p| p.number == number, cx));
                return;
            };
            video.want_glass(false);
            let kept = this.update(cx, |this, cx| {
                let Some(at) = of(this) else { return false };
                let p = &mut this.boards.plays[at];
                video.set_paused(p.paused || this.boards.resting);
                video.set_muted(p.muted);
                p.video = Some(video);
                cx.notify();
                true
            });
            if !kept.unwrap_or(false) {
                return;
            }
            while let Ok(msg) = rx.recv().await {
                let goes_on = this.update(cx, |this, cx| {
                    let Some(at) = of(this) else { return false };
                    match msg {
                        crate::video::Msg::Frame { image, .. } => {
                            if let Some(image) = crate::render_images::to_render_image(image) {
                                crate::render_images::swap_image(&mut this.boards.plays[at].frame, image, cx);
                            }
                            cx.notify();
                            true
                        }
                        crate::video::Msg::Ended | crate::video::Msg::Failed => {
                            this.end_board_plays(|p| p.number == number, cx);
                            false
                        }
                    }
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Turns the sound of the video that is item `id` on or off. One is heard at a time.
    pub(crate) fn sound_on_board(&mut self, id: u64, cx: &mut Context<Self>) {
        for p in &mut self.boards.plays {
            p.muted = p.id != id || !p.muted;
            if let Some(v) = &p.video {
                v.set_muted(p.muted);
            }
        }
        cx.notify();
    }

    /// Has the videos of the board rest while the viewer covers it, and go on after.
    pub(crate) fn rest_board_plays(&mut self) {
        let rests = self.screen == Screen::Split && self.boards.dock.is_some();
        if std::mem::replace(&mut self.boards.resting, rests) != rests {
            for p in &self.boards.plays {
                if let Some(v) = &p.video {
                    v.set_paused(p.paused || rests);
                }
            }
        }
    }

    fn end_board_plays(&mut self, ends: impl Fn(&Play) -> bool, cx: &mut Context<Self>) {
        let mut images = Vec::new();
        self.boards.plays.retain_mut(|p| {
            let ends = ends(p);
            if ends {
                images.extend(p.frame.take());
            }
            !ends
        });
        if !images.is_empty() {
            cx.notify();
        }
        drop_images(images, cx);
    }

    fn board_error(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        self.flash_note(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]), cx);
    }

    /// Shows board `id`.
    pub(crate) fn show_board(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.boards.id == Some(id) || self.boards.private() {
            return;
        }
        // Nor one that was shown here before another rosier took them.
        if let Some(why) = self.boards.unread.filter(|_| self.boards.held.is_none()) {
            return self.board_note(why, cx);
        }
        self.keep_draft(cx);
        self.save_board_view();
        match db::open(&self.db_path).and_then(|conn| self.find_board(&conn, id)) {
            Ok(put) => {
                self.boards.put_by();
                self.boards.show(id, put);
                self.board_changed(cx);
            }
            Err(e) => self.board_error(&e, cx),
        }
    }

    pub(crate) fn new_board(&mut self, cx: &mut Context<Self>) {
        self.make_board(None, Board::default(), cx);
    }

    /// Whether the board could be made.
    fn make_board(&mut self, name: Option<String>, board: Board, cx: &mut Context<Self>) -> bool {
        if self.boards.private() || self.boards.unread.is_some() {
            return false;
        }
        self.keep_draft(cx);
        self.save_board_view();
        let made = db::open(&self.db_path).and_then(|conn| self.start_board(&conn, name, board));
        match &made {
            Ok(()) => self.board_changed(cx),
            Err(e) => self.board_error(e, cx),
        }
        made.is_ok()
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
    /// back for a while. The padlock keeps it.
    pub(crate) fn delete_board(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.boards.id.filter(|_| !self.boards.board.locked) else { return };
        self.keep_draft(cx);
        self.boards.put_by();
        let Some(Put { name, board, .. }) = self.boards.kept.remove(&id) else { return };
        self.save(super::Mark::BoardGone(id));
        self.boards.gone.insert(id);
        self.boards.list.retain(|b| b.id != id);
        self.keep_deleted((id, name, board), cx);
        // The next one that can be read. A new one when there is none.
        let next: Vec<i64> = self.boards.list.iter().map(|b| b.id).collect();
        let shown = db::open(&self.db_path).and_then(|conn| {
            match next.into_iter().find_map(|id| Some((id, self.find_board(&conn, id).ok()?))) {
                Some((id, put)) => {
                    self.boards.show(id, put);
                    Ok(())
                }
                None => self.start_board(&conn, None, Board::default()),
            }
        });
        if let Err(e) = shown {
            (self.boards.loaded, self.boards.unread) = (false, Some("board.unread"));
            self.board_error(&e, cx);
        }
        self.board_changed(cx);
    }

    fn keep_deleted(&mut self, gone: (i64, String, Board), cx: &mut Context<Self>) {
        self.boards.deleted = Some(gone);
        self.boards.deletions += 1;
        let this_one = self.boards.deletions;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REGRET).await;
            let _ = this.update(cx, |this, cx| {
                // Unless another was deleted since.
                if this.boards.deletions == this_one {
                    this.boards.deleted = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn bring_board_back(&mut self, cx: &mut Context<Self>) {
        let Some((was, name, board)) = self.boards.deleted.take() else { return };
        if self.make_board(Some(name.clone()), board.clone(), cx) {
            // What is still being read for it goes there.
            self.boards.became.extend(self.boards.id.map(|now| (was, now)));
        } else {
            // It can be tried again for a while.
            self.keep_deleted((was, name, board), cx);
        }
    }

    /// Does `change` to the board, and saves it when it says that something changed.
    pub(crate) fn on_board(&mut self, change: impl FnOnce(&mut Boards) -> bool, cx: &mut Context<Self>) {
        if let Some(why) = self.boards.unread {
            return self.board_note(why, cx);
        }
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

    /// Puts the note that is being written on the board. All that takes the board or its
    /// window away does it first, so that no text is lost.
    pub(crate) fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let Some(Draft { id, at: (x, y, w, h), color, text, tall }) = self.boards.draft.take() else { return };
        self.on_board(
            |b| match id {
                Some(id) => b.board.set_note(id, &text, tall),
                None => {
                    let h = if color == crate::board::CLEAR { tall } else { h.max(tall) };
                    let new = b.board.add_note(&text, (x, y, w, h), color);
                    b.picked = new.into_iter().collect();
                    new.is_some()
                }
            },
            cx,
        );
    }

    /// Hides the sticky notes or shows them. Hidden ones are not picked, as nothing may
    /// be done to what is not seen.
    pub(crate) fn toggle_notes(&mut self, cx: &mut Context<Self>) {
        let b = &mut self.boards;
        b.notes_hidden = !b.notes_hidden;
        if b.notes_hidden {
            b.picked.retain(|id| b.board.item(*id).is_some_and(|i| i.source.is_some()));
        }
        cx.notify();
    }

    /// Has the boards follow files that were renamed.
    pub(super) fn board_follows(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        let mut shows = false;
        for (from, to) in renamed {
            shows |= self.boards.board.renamed(from, to);
            let others = self.boards.kept.values_mut().chain(self.boards.aside.as_mut().map(|(_, put)| put));
            others.for_each(|put| _ = put.board.renamed(from, to));
        }
        if shows {
            self.save_board();
        }
    }

    fn save_board(&mut self) {
        self.boards.view_unsaved = false;
        if let Some(id) = self.boards.id {
            self.save_put(id, &self.boards.board);
        }
    }

    fn save_put(&self, id: i64, board: &Board) {
        let kept = Board::with(board.settled().to_vec(), board.view, board.locked);
        self.boards.saving.gave();
        self.save(super::Mark::Board(id, Arc::new(kept), self.boards.saving.clone()));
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

    /// Puts `sources` on the board, where it is seen, as one step to undo.
    ///
    /// Only pictures of the library go there. Outside private mode a file that only
    /// that mode knows is left out, as the board is kept.
    pub(crate) fn put_on_board(&mut self, sources: Vec<Source>, cx: &mut Context<Self>) {
        self.put_there(sources, None, cx);
        // The viewer does not show the board that is beside the library.
        if self.screen == Screen::Split && !self.boards.apart && self.boards.unread.is_none() {
            self.board_note("board.put", cx);
        }
    }

    fn put_there(&mut self, sources: Vec<Source>, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.have_board();
        if let Some(why) = self.boards.unread {
            return self.board_note(why, cx);
        }
        let (mut of_library, outside): (Vec<_>, Vec<_>) =
            sources.into_iter().partition(|s| self.may_go_on_board(&s.path));
        if !outside.is_empty() {
            self.board_note("board.only-library", cx);
        }
        let all = of_library.len();
        of_library.retain(|s| self.boards.private() || !self.in_private_source(&s.path));
        if of_library.len() < all {
            self.board_note("board.only-private", cx);
        }
        // Those there already are shown where they are.
        let (there, new): (Vec<_>, Vec<_>) = of_library.into_iter().partition(|s| self.boards.board.find(s).is_some());
        let there: HashSet<u64> = there.iter().filter_map(|s| self.boards.board.find(s)).collect();
        if new.is_empty() {
            if !there.is_empty() {
                self.boards.picked.clone_from(&there);
                self.boards.show = Some(there);
                cx.notify();
            }
            return;
        }
        self.boards.measuring += 1;
        let on = (self.boards.id, self.boards.turn);
        cx.spawn(async move |this, cx| {
            let all = new.len();
            let measured = cx.background_executor().spawn(async move {
                use rayon::prelude::*;
                new.into_par_iter().filter_map(measured).collect::<Vec<_>>()
            });
            let new = measured.await;
            let _ = this.update(cx, |this, cx| {
                this.boards.measuring -= 1;
                if new.len() < all {
                    this.board_note("board.unreadable", cx);
                }
                this.came_to_board(on, new, at, there, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts what was read on the board it was for, also when another shows now.
    fn came_to_board(
        &mut self,
        (id, turn): (Option<i64>, u64),
        new: Vec<New>,
        at: Option<(f32, f32)>,
        mut added: HashSet<u64>,
        cx: &mut Context<Self>,
    ) {
        if new.is_empty() {
            return;
        }
        let id = id.map(|id| self.boards.became.get(&id).copied().unwrap_or(id));
        if self.boards.id == id && (id.is_some() || self.boards.turn == turn) {
            return self.on_board(
                |b| {
                    let before = b.board.items().len();
                    let seen = b.plane.map(|plane| b.board.view.seen(clear(plane)));
                    added.extend(b.board.add(new, seen, at));
                    // One is picked, to be moved or sized next. Several are not, as
                    // a drag of one would take the others along. What is looked at or
                    // dragged now stays what is picked.
                    if b.looking.is_none() && !b.board.dragging() {
                        b.picked = if added.len() == 1 { added.clone() } else { HashSet::new() };
                    }
                    // Let go of somewhere, it is where the user looks.
                    b.show = at.is_none().then_some(added);
                    b.board.items().len() > before
                },
                cx,
            );
        }
        let Some(id) = id else { return };
        let aside = self.boards.aside.as_mut().filter(|(k, _)| *k == id).map(|(_, put)| put);
        let Some(put) = aside.or(self.boards.kept.get_mut(&id)) else { return };
        put.board.add(new, None, at);
        let board = put.board.clone();
        self.save_put(id, &board);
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
        // A book is there at any of its pages.
        let there = |s: &Source| match s.page {
            Some(_) => self.boards.board.items().iter().any(|i| i.source.as_ref().is_some_and(|i| i.path == s.path)),
            None => self.boards.board.find(s).is_some(),
        };
        !sources.is_empty() && sources.iter().all(there)
    }

    /// Puts the pictures of the tiles that were dragged on the board, the first at `at` of
    /// its plane and the others around it, or all where there is room.
    pub(crate) fn drop_tiles(&mut self, paths: &[PathBuf], at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let tiles: Vec<usize> = paths.iter().filter_map(|p| self.lib.find(p)).collect();
        if tiles.len() < paths.len() {
            // Renamed or deleted while they were dragged.
            self.board_note("board.unreadable", cx);
        }
        let sources = tiles.into_iter().flat_map(|i| self.sources_of_tile(i)).collect();
        self.tiles_picked.clear();
        self.put_there(sources, at, cx);
    }

    /// Where `at` of the main window, which lies at `main`, is in the board's own window,
    /// from its top left. None when it is not over that.
    ///
    /// Where the main window lies over the board's, `at` is on the main one.
    fn over_board(&self, at: gpui::Point<Pixels>, main: Bounds<Pixels>, cx: &gpui::App) -> Option<(f32, f32)> {
        let board = self.boards.window.and(self.boards.place)?;
        let on_main = Bounds { origin: Default::default(), size: main.size }.contains(&at);
        if on_main && !self.board_in_front(cx) {
            return None;
        }
        let there = main.origin + at;
        let on = there - board.origin;
        board.contains(&there).then(|| (f32::from(on.x), f32::from(on.y)))
    }

    /// Whether the board's window is in front of the main one. It is when it is kept above
    /// the others, and else as the system says.
    fn board_in_front(&self, cx: &gpui::App) -> bool {
        if !self.boards.unpinned && crate::pip::can_be_above(cx) {
            return true;
        }
        let (Some(board), Some(main)) = (self.boards.window, self.main_window) else { return false };
        let stack = cx.window_stack().unwrap_or_default();
        let place = |id| stack.iter().position(|w| w.window_id() == id);
        place(board.window_id()).zip(place(main.window_id())).is_some_and(|(board, main)| board < main)
    }

    /// A tile is dragged at `at` of the main window, which goes on hearing of it over the
    /// board's window too.
    pub(crate) fn tile_dragged(&mut self, at: gpui::Point<Pixels>, main: Bounds<Pixels>, cx: &mut Context<Self>) {
        let blind = cx.compositor_name() == "Wayland";
        let over = self.over_board(at, main, cx).filter(|_| !blind);
        let outside = !Bounds { origin: Default::default(), size: main.size }.contains(&at);
        let above = blind && outside && self.boards.window.is_some();
        if (self.boards.over, self.boards.above) != (over, above) {
            (self.boards.over, self.boards.above) = (over, above);
            cx.notify();
        }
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
        (self.boards.over, self.boards.above) = (None, false);
        let Some((paths, _)) = self.boards.dragged.clone() else { return false };
        let outside = !Bounds { origin: Default::default(), size: main.size }.contains(&at);
        let place = if cx.compositor_name() == "Wayland" {
            (outside && self.boards.window.is_some()).then_some(None)
        } else {
            let on = self.over_board(at, main, cx);
            on.map(|(x, y)| Some(self.boards.board.view.on_board((x, y - ui_board::BAR))))
        };
        let Some(place) = place else { return false };
        self.boards.dragged = None;
        self.drop_tiles(&paths, place, cx);
        true
    }

    /// Puts tile `i` on the board (Shift+G), and opens the window.
    pub(crate) fn tile_to_board(&mut self, i: usize, cx: &mut Context<Self>) {
        self.put_on_board(self.sources_of_tile(i), cx);
        if !self.board_open() {
            self.bring_board(cx);
        }
    }

    /// Puts what pane `ix` shows on the board (Shift+G), a spread as both its pages.
    pub(crate) fn pane_to_board(&mut self, ix: usize, cx: &mut Context<Self>) {
        let sources = self.sources_of_pane(ix);
        if sources.is_empty() {
            return;
        }
        self.put_on_board(sources, cx);
        if !self.board_open() {
            self.bring_board(cx);
        }
    }

    /// What pane `ix` has on screen. While the next file loads, that is still the one
    /// before.
    pub(crate) fn sources_of_pane(&self, ix: usize) -> Vec<Source> {
        let Some(p) = self.panes.get(ix) else { return Vec::new() };
        let Some(now) = p.current() else { return Vec::new() };
        let path = |i: usize| self.lib.path(i).map(Path::to_path_buf);
        let picture = self.lib.entries[now].kind == Kind::Image;
        let single = p.book.is_none() && p.layout.is_none();
        if single && p.frame.is_some() && p.shown != Some(now) && (picture || p.shown.is_some()) {
            let before = p.shown.filter(|&i| self.lib.entries[i].kind != Kind::Book).and_then(path);
            return before.map(|path| Source { path, page: None }).into_iter().collect();
        }
        let Some(path) = path(now) else { return Vec::new() };
        if let (Some(book), Some(l)) = (&p.book, p.layout) {
            let shown = l.shown_pages(p.page, book.len(), &self.alone(ix));
            let mut pages: Vec<usize> = shown.into_iter().map(|k| p.orig_page(k)).collect();
            pages.dedup();
            return pages.into_iter().map(|page| Source { path: path.clone(), page: Some(page) }).collect();
        }
        // Its pages are not read yet, so there is none to put there.
        if self.lib.entries[now].kind == Kind::Book {
            return Vec::new();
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
            self.put_on_board(all, cx);
        }
        if !self.board_open() {
            self.bring_board(cx);
        }
    }

    /// Opens the picked pictures in the panes of the main window. False when there
    /// are none that can be shown, or more than four.
    ///
    /// The panes are lent for it. What they had before comes back with Back.
    pub(crate) fn board_to_panes(&mut self, cx: &mut Context<Self>) -> bool {
        let shows = |id: &u64| {
            let item = self.boards.board.item(*id)?;
            let source = item.source.clone()?;
            let shows = self.boards.pictures.get(id).map_or(Shows::Nothing, |p| p.shows);
            // Written over since it was read, it is another picture.
            let now = stamp_now(&source.path);
            let same = item.stamp.is_none_or(|was| now.is_some_and(|now| same_stamp(was, now)));
            let there = matches!(shows, Shows::Nothing | Shows::Picture) && source.path.is_file() && same;
            (there && !self.hidden_on_board(&source)).then_some(source)
        };
        let sources: Vec<Source> = self.boards.picked_pictures().iter().filter_map(shows).collect();
        if sources.is_empty() || sources.len() > 4 || self.locked.is_some() {
            return false;
        }
        // Taken out while the panes change, which would end it otherwise.
        let before = if let Some(before) = self.boards.before.take() {
            self.empty_lent_panes(cx);
            Before { private: before.private || self.private, shown: sources.len(), ..before }
        } else {
            self.save_session();
            let (in_player, picking) = (self.screen == Screen::Split, (self.picking_for, self.pick_asked));
            let lent = self.lend_panes(cx);
            Before { lent, in_player, picking, private: self.private, shown: sources.len() }
        };
        self.split_side = sources.len() == 2 || self.split_side;
        self.set_split(if sources.len() > 2 { 4 } else { sources.len() }, cx);
        for (ix, p) in self.panes.iter_mut().enumerate() {
            before.lent.sound(ix, p);
        }
        for (ix, Source { path, page }) in sources.into_iter().enumerate() {
            self.comparing = Some(Compared { path: path.clone(), page, alone: true });
            self.dropped(&[path], Some(ix), cx);
            self.comparing = None;
        }
        self.boards.before = Some(before);
        self.set_focus(0);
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

    /// Puts the panes back as they were before pictures of the board took them.
    pub(crate) fn back_from_board(&mut self, cx: &mut Context<Self>) {
        let Some(before) = self.boards.before.take() else { return };
        self.panes_back(before.lent, cx);
        if !before.in_player {
            self.go_browse(None, cx);
            (self.picking_for, self.pick_asked) = before.picking;
        }
        // Picture in picture shows them over the library too.
        if before.in_player || self.pip.is_some() {
            self.load_waiting_panes(cx);
            self.resume_videos();
        }
        // To the board as well, which the main window may cover.
        if self.board_open() {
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
            // The box is emptied after. What it says of that is no news then, which
            // would select nothing.
            self.query = crate::query::Query::new("");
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

    /// Has picture `id` of the board that had `turn` show the file at `path` in place
    /// of its own.
    pub(crate) fn board_file_found(&mut self, (id, turn): (u64, u64), path: &Path, cx: &mut Context<Self>) {
        let Some(was) = self.boards.board.item(id).and_then(|i| i.source.clone()) else { return };
        let source = Source { path: media::canonical_or_original(path), page: was.page };
        if !self.may_go_on_board(&source.path) {
            return self.board_note("board.only-library", cx);
        }
        if !self.boards.private() && self.in_private_source(&source.path) {
            return self.board_note("board.only-private", cx);
        }
        // The board waits for it, also with its window closed.
        self.boards.measuring += 1;
        cx.spawn(async move |this, cx| {
            let is_book = media::kind_of(&source.path) == Some(Kind::Book);
            let fits = is_book == source.page.is_some();
            let found = cx.background_executor().spawn(async move { fits.then(|| measured(source)).flatten() }).await;
            let _ = this.update(cx, |this, cx| {
                this.boards.measuring -= 1;
                // Another file was found for it meanwhile.
                let now = this.boards.board.item(id).and_then(|i| i.source.as_ref());
                if this.boards.turn != turn || now != Some(&was) {
                    return;
                }
                let Some(found) = found else { return this.board_note("board.unreadable", cx) };
                if this.boards.board.find(&found.source).is_some_and(|k| k != id) {
                    return this.board_note("board.there", cx);
                }
                this.on_board(|b| b.board.relink(id, found), cx);
                // Read anew also when it is what was there before.
                if let Some(p) = this.boards.pictures.get_mut(&id) {
                    (p.long, p.shows) = (0, Shows::Nothing);
                }
            });
        })
        .detach();
    }

    /// Reads the pictures of the board that are in `view` of a window of `size`, as
    /// large as they are drawn at `scale`, the nearest to its middle first. Those out
    /// of view are kept small, and so are those that were looked at closer.
    pub(crate) fn read_board_pictures(&mut self, size: (f32, f32), scale: f32, cx: &mut Context<Self>) {
        let mut let_go = Vec::new();
        // A video whose picture went, was hidden or is another file now plays no more.
        let of = |p: &Play| self.boards.board.item(p.id).and_then(|i| i.source.as_ref()) == Some(&p.source);
        let gone: Vec<u64> =
            self.boards.plays.iter().filter(|p| !of(p) || !self.can_look_at(p.id)).map(|p| p.number).collect();
        if !gone.is_empty() {
            self.end_board_plays(|p| gone.contains(&p.number), cx);
        }
        let hidden: HashSet<u64> = {
            let of = |i: &crate::board::Item| i.source.as_ref().is_some_and(|s| self.hidden_on_board(s));
            self.boards.board.items().iter().filter(|i| of(i)).map(|i| i.id).collect()
        };
        let b = &mut self.boards;
        let view = b.board.view;
        let mut wanted: Vec<(f32, u64, u32)> = Vec::new();
        for i in b.board.items() {
            let Some(source) = &i.source else { continue };
            if hidden.contains(&i.id) {
                let_go.extend(b.pictures.remove(&i.id).and_then(|p| p.image));
                continue;
            }
            let (x, y, w, h) = view.on_screen((i.x, i.y, i.w, i.h));
            let looked_at = b.looking == Some(i.id);
            if let Some(p) = b.plays.iter_mut().find(|p| p.id == i.id) {
                let by = if looked_at { (size.0 / w).min(size.1 / h) } else { 1.0 } * scale;
                let of = |n: f32| (n * by).clamp(64.0, 3840.0) as u32;
                let now = (of(w), of(h));
                // Not at every step of a zoom.
                let far = |a: u32, b: u32| a.abs_diff(b) * 5 > b;
                if let Some(v) = p.video.as_ref().filter(|_| far(now.0, p.size.0)) {
                    v.set_target(now.0, now.1);
                    p.size = now;
                }
            }
            let near = |at: f32, long: f32, room: f32| at < room * 1.5 && at + long > -room * 0.5;
            let in_view = looked_at || near(x, w, size.0) && near(y, h, size.1);
            let p = b.pictures.entry(i.id).or_insert_with(|| Picture::new((source.clone(), i.stamp)));
            if p.of.0 != *source || p.of.1 != i.stamp {
                // The page before stays until the one turned to is read.
                let page = p.of.0.path == source.path && p.of.1 == i.stamp;
                let (last, pages) = (p.image.take(), p.pages);
                *p = Picture::new((source.clone(), i.stamp));
                if page {
                    (p.image, p.pages) = (last, pages);
                } else {
                    let_go.extend(last);
                }
            }
            let drawn = if looked_at { size.0.max(size.1) } else { w.max(h) } * scale;
            let long = if in_view { (drawn.max(1.0) as u32).next_power_of_two().clamp(SMALL, 8192) } else { SMALL };
            if p.reading.is_some() {
                continue;
            }
            if !in_view && p.long > 2 * SMALL {
                let_go.extend(p.image.take());
                (p.long, p.shows) = (0, Shows::Nothing);
            }
            let settled = matches!(p.shows, Shows::Missing | Shows::Another | Shows::Broken);
            let much_larger = in_view && p.long >= 4 * long;
            if !settled && (p.long < long || much_larger) {
                let (dx, dy) = (x + w / 2.0 - size.0 / 2.0, y + h / 2.0 - size.1 / 2.0);
                let first = if looked_at { -1.0 } else { dx * dx + dy * dy };
                // One with nothing to show yet comes before one to sharpen, and that
                // before one to make smaller.
                let after = if much_larger { 1e15 } else { 1e12 };
                wanted.push((first + if p.image.is_some() { after } else { 0.0 }, i.id, long));
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let free = READS.saturating_sub(b.reading);
        for (_, id, long) in wanted.into_iter().take(free) {
            let Some(p) = b.pictures.get_mut(&id) else { continue };
            b.reads += 1;
            b.reading += 1;
            let (this_one, (source, stamp)) = (b.reads, p.of.clone());
            p.reading = Some(this_one);
            cx.spawn(async move |this, cx| {
                let done = cx.background_executor().spawn(async move { read(&source, stamp, long) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.boards.reading -= 1;
                    // For the next to be read.
                    cx.notify();
                    let for_it = |p: &&mut Picture| p.reading == Some(this_one);
                    let Some(p) = this.boards.pictures.get_mut(&id).filter(for_it) else { return };
                    let old = std::mem::replace(&mut p.image, done.image);
                    (p.long, p.shows, p.seen, p.reading, p.read) = (long, done.shows, done.seen, None, this_one);
                    p.pages = done.pages;
                    // A page turned to has a shape of its own.
                    let shape = p.image.as_ref().filter(|_| p.of.0.page.is_some()).map(|i| i.size(0));
                    drop_images(old.into_iter().collect(), cx);
                    if let Some(s) = shape {
                        let pixels = (i32::from(s.width).max(1) as u32, i32::from(s.height).max(1) as u32);
                        this.on_board(|b| b.board.shape_as(id, pixels), cx);
                    }
                });
            })
            .detach();
        }
        drop_images(let_go, cx);
    }

    /// Notes whether what was done to the boards is saved. Returns whether the board
    /// has something else to say of it than before.
    pub(crate) fn look_if_boards_are_saved(&mut self) -> bool {
        let b = &mut self.boards;
        let said = b.unsaved();
        let owes = b.saving.owes();
        b.owing = owes.then(|| b.owing.unwrap_or_else(Instant::now));
        said != b.unsaved()
    }

    /// Looks for what changed outside while the board shows. Files go, come back and
    /// are written over.
    pub(crate) fn look_after_board(&mut self, cx: &mut Context<Self>) {
        if self.boards.unread.is_some() {
            self.have_board();
            if self.boards.unread.is_none() {
                self.board_changed(cx);
            }
        }
        // A drive that does not answer holds up the board on it alone.
        let turn = self.boards.turn;
        if !self.board_open() || self.boards.looking_after == Some(turn) {
            return;
        }
        self.boards.looking_after = Some(turn);
        let settled = self.boards.pictures.iter().filter(|(_, p)| p.reading.is_none() && p.shows != Shows::Nothing);
        let files: Vec<(u64, u64, Source)> = settled.map(|(id, p)| (*id, p.read, p.of.0.clone())).collect();
        cx.spawn(async move |this, cx| {
            let look =
                move || files.into_iter().map(|(id, read, s)| (id, read, stamp_now(&s.path))).collect::<Vec<_>>();
            let files = cx.background_executor().spawn(async move { look() }).await;
            let _ = this.update(cx, |this, cx| {
                this.boards.looking_after.take_if(|t| *t == turn);
                if this.boards.turn != turn {
                    return;
                }
                let (mut gone, mut others) = (Vec::new(), Vec::new());
                for (id, read, now) in files {
                    let Some(p) = this.boards.pictures.get_mut(&id) else { continue };
                    // Read again since, that knows better.
                    if p.read != read || p.reading.is_some() || p.seen == now {
                        continue;
                    }
                    others.push(id);
                    if now.is_none() {
                        gone.extend(p.image.take());
                        (p.shows, p.seen) = (Shows::Missing, None);
                    } else {
                        // What it showed stays until the file is read.
                        (p.long, p.shows) = (0, Shows::Nothing);
                    }
                    cx.notify();
                }
                drop_images(gone, cx);
                // A video plays on from a file that is not there under its name any more.
                if !others.is_empty() {
                    this.end_board_plays(|p| others.contains(&p.id), cx);
                }
            });
        })
        .detach();
    }

    /// Closes the window as rosier locks. It opens again where it was with the
    /// unlocking.
    pub(crate) fn hide_board(&mut self, cx: &mut Context<Self>) {
        if self.boards.dock.is_some() {
            self.close_dock(cx);
            if let Some(locked) = &mut self.locked {
                locked.board = true;
            }
        }
        let Some(window) = self.boards.window.take() else { return };
        self.boards.board.drag_dropped();
        self.keep_draft(cx);
        self.save_board_view();
        if let Some(locked) = &mut self.locked {
            locked.board = true;
        }
        self.drop_board_pictures(cx);
        // It is black from the next frame on. Closed right away, it would hold up the
        // lock's own picture in the main window for as long as closing takes.
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(CLOSED_AFTER).await;
            let _ = window.update(cx, |_, window, _| window.remove_window());
        })
        .detach();
    }

    /// Private mode has an empty board of its own. The usual one is put aside, and
    /// comes back with the end of the mode.
    pub(crate) fn board_goes_private(&mut self, cx: &mut Context<Self>) {
        if self.private {
            self.keep_draft(cx);
            self.save_board_view();
            if let Some(id) = self.boards.id {
                self.boards.put_by();
                self.boards.aside = self.boards.kept.remove(&id).map(|put| (id, put));
            }
            (self.boards.board, self.boards.loaded, self.boards.unread) = (Board::default(), true, None);
            self.boards.name = i18n::t("board.private").to_string();
        } else {
            self.boards.draft = None;
            (self.boards.board, self.boards.unread) = (Board::default(), None);
            match self.boards.aside.take() {
                Some((id, put)) => self.boards.show(id, put),
                // None was read before the mode.
                None => {
                    self.boards.loaded = false;
                    if self.board_open() {
                        self.have_board();
                    }
                }
            }
            // The search box has what was typed there too.
            let search = self.search.clone();
            cx.defer(move |app| search.update(app, |s, _| s.forget_steps()));
            // Nothing opened from the private board stays in the panes.
            if self.boards.before.as_ref().is_some_and(|b| b.private) {
                self.back_from_board(cx);
            }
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

//! What rosier does with the boards (#456). They are kept here, and `ui` is what shows one
//! of them.
//!
//! Nothing outside sees the fields, so what a board is changed by is all in here.

mod collect;
mod list;
mod panes;
mod pictures;
mod plays;
mod preview;
#[cfg(test)]
mod probe;
mod put;
mod ui;
mod window;

pub(crate) use list::{At, Face};
pub(crate) use panes::Before;
use pictures::{SMALL, same_stamp, stamp_now};
pub(crate) use plays::Play;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{AppContext as _, Bounds, Context, Entity, Pixels, RenderImage, WindowHandle};

use crate::app::{Base, Rosier, Screen, now_ms};
use crate::board::{Board, New, Source, Stamp};
use crate::db::boards::{self, Listed};
use crate::jobs;
use crate::library::{Mark, Marked, Scope};
use crate::pane::Compared;
use crate::render_images::{drop_images, render_shown};
use crate::saver::Order;
use crate::{db, i18n, thumb};
use rosier_media::media::{self, Entry, Kind};
pub(crate) use ui::{BoardView, TileDrag, TileGhost};

/// How long a deleted board can be brought back.
pub(crate) const REGRET: Duration = Duration::from_secs(8);
/// How long a change may take to be saved before the board says that it is not.
const SAVED_IN: Duration = Duration::from_secs(3);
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
    /// Whether the book says that it is read right to left.
    rtl: Option<bool>,
    /// The turn of the image. The item may be turned on since, and the image follows.
    pub(crate) turn: u8,
}

impl Picture {
    fn new(of: (Source, Option<Stamp>)) -> Picture {
        Picture {
            image: None,
            long: 0,
            shows: Shows::Nothing,
            reading: None,
            of,
            seen: None,
            read: 0,
            pages: 0,
            rtl: None,
            turn: 0,
        }
    }
}

/// A picture in the small one of a board, where it lies in a square of 1.
pub(crate) struct Tiny {
    /// Asked every time whether it may be shown.
    pub(crate) source: Source,
    pub(crate) at: crate::board::Rect,
    pub(crate) image: Option<Arc<RenderImage>>,
    pub(crate) gray: bool,
}

/// How many pictures the small one of a board has at most.
const TINY: usize = 12;

/// A note as it is written.
pub(crate) struct Draft {
    /// None is a new one.
    pub id: Option<u64>,
    /// The picture a new one was begun on, if one was picked.
    pub on: Option<u64>,
    pub at: crate::board::Rect,
    pub color: u8,
    pub text: String,
    /// How tall the text is, with the room around it.
    pub tall: f32,
}

/// Files that are being read to be put on a board.
struct Coming {
    /// The board, and the `Boards::turn` it had.
    on: (Option<i64>, u64),
    at: Option<(f32, f32)>,
    /// Those of them that were there already, and what was picked as they were asked for.
    there: (HashSet<u64>, HashSet<u64>),
    /// Those that were read, each with its place among all.
    read: Mutex<Vec<(usize, New)>>,
    /// Something could not be kept, as on a full disk.
    lost: std::sync::atomic::AtomicBool,
}

/// A board that is not on screen.
struct Put {
    name: String,
    board: Board,
}

#[derive(Default)]
pub(crate) struct Boards {
    /// A window of its own has the board, when it is open and `apart`.
    window: Option<WindowHandle<BoardView>>,
    /// The board beside the library, when it is open and not `apart`.
    dock: Option<Entity<BoardView>>,
    apart: bool,
    /// The window was asked for just now, and takes the keys as it opens. After a start or
    /// the lock it leaves them where they are.
    to_front: bool,
    /// The window is held where it goes back beside the library when it is let go of.
    homing: bool,
    /// How wide it is there. 0 is as wide as it is at first.
    dock_w: f32,
    /// How wide it is drawn now, and where a drag of its edge began, with the width.
    dock_shown: f32,
    dock_drag: Option<(f32, f32)>,
    /// The tiles that are dragged and the picture of the one held, to be put on the board
    /// where they are let go of. `over` is where it is in the board's own window.
    dragged: Option<(Vec<PathBuf>, Option<Arc<RenderImage>>)>,
    over: Option<(f32, f32)>,
    /// It is past the edge of the main window, where the system does not tell what it is
    /// over. It may be the board.
    above: bool,
    /// What the next sticky note is colored.
    color: u8,
    /// The note that is being written, to be kept however the writing ends.
    draft: Option<Draft>,
    /// The videos rest while the viewer is where the board beside the library was.
    resting: bool,
    /// Where the window was when rosier ended. It was not opened again, as rosier was
    /// started to show a file, and is noted for the start after.
    waits: Option<[i32; 4]>,
    /// The board is to be shown beside the library once that is read.
    dock_waits: bool,
    opening: bool,
    /// None is private mode's, which is kept nowhere, or none was read yet (see `loaded`).
    id: Option<i64>,
    /// Where each board has a folder for what was put on it from elsewhere (see `collect`).
    home: Option<PathBuf>,
    /// While this rosier has the boards, which no other works on then.
    held: Option<boards::Held>,
    saving: Arc<crate::saver::Saving>,
    /// The others shown since rosier started, with what can be undone on each.
    kept: HashMap<i64, Put>,
    name: String,
    board: Board,
    /// Read from the database.
    loaded: bool,
    /// Why no board could be read, which is the database or another rosier that has
    /// them. Nothing is put on this one, as it would be lost. It is tried again every
    /// now and then.
    unread: Option<&'static str>,
    list: Vec<Listed>,
    picked: HashSet<u64>,
    pictures: HashMap<u64, Picture>,
    /// The one that fills the window.
    looking: Option<u64>,
    notes_hidden: bool,
    /// Not above other windows. Said this way round for it to be so at first.
    unpinned: bool,
    /// The board that was deleted last, while it can be brought back.
    deleted: Option<(i64, String, Board)>,
    /// Those deleted since rosier started. The database may still have them.
    gone: HashSet<i64>,
    /// Counts the boards deleted, for each to be let go of at its own time.
    deletions: u64,
    /// The board of the usual mode while private mode has one of its own.
    aside: Option<(i64, Put)>,
    before: Option<Before>,
    view_unsaved: bool,
    /// Goes up when another board comes, so that what was begun on the last one is not
    /// done to this one.
    turn: u64,
    /// How many files are being read, for any board.
    reading: usize,
    /// Numbers the reads.
    reads: u64,
    /// The images that are being turned.
    turning: HashSet<gpui::ImageId>,
    /// How many times files are being looked at, to be put on a board.
    measuring: usize,
    /// The files last chosen in place of another, by the picture, counted.
    relinks: HashMap<u64, u64>,
    /// What is being read for a board, to be put there as far as it came when rosier ends.
    coming: Vec<Arc<Coming>>,
    /// The board whose files are being looked at, for what changed (see `turn`).
    looking_after: Option<u64>,
    /// Counts the times the small pictures of the boards were asked for.
    tinies: u64,
    /// The list of boards is open, and has them.
    lists: bool,
    /// The pictures that may not be shown, as of the last drawing.
    blank: HashSet<u64>,
    /// It was said that something is not saved.
    said_unsaved: bool,
    /// The small pictures of the boards in the list, while that is open.
    tiny: HashMap<i64, Vec<Tiny>>,
    /// The boards in the list that has the library's place, while that is shown.
    faces: HashMap<i64, Face>,
    face_reading: bool,
    /// Counts the times a file of the library may have been hidden or shown again.
    library: u64,
    /// It was read which boards there are.
    counted: bool,
    /// Counts the times the list was left.
    face_time: u64,
    /// The tile there that the keys are on, and whether they just moved.
    at: Option<At>,
    at_moved: bool,
    /// How many are side by side.
    cols: usize,
    scroll: gpui::ScrollHandle,
    /// Since when something is not saved.
    owing: Option<Instant>,
    /// Counts the windows opened. The lock closes one a moment after it is let go of.
    opened: u64,
    /// The size of the plane in the window, once it was drawn.
    plane: Option<(f32, f32)>,
    /// The videos that play.
    plays: Vec<Play>,
    /// Where the window is, for the next start.
    place: Option<Bounds<Pixels>>,
    /// Its `ui::desk_scale`, once it was drawn.
    desk_scale: Option<f32>,
    /// rosier ends with the window open, which then comes back at the next start.
    ends_open: bool,
    /// What was just put on the board, to bring into view.
    show: Option<HashSet<u64>>,
}

impl Boards {
    /// Has the pictures of the boards in the list looked at again if `marked` hides one or shows
    /// it.
    pub(crate) fn marked(&mut self, marked: &Marked) {
        if matches!(marked.mark(), Mark::Hidden(..)) {
            self.library_changed();
        }
    }

    /// Has them looked at again, as files of the library may have been hidden or shown.
    pub(crate) fn library_changed(&mut self) {
        self.library += 1;
    }

    /// How many boards there are.
    pub(crate) fn count(&self) -> usize {
        self.list.len()
    }

    pub(crate) fn private(&self) -> bool {
        self.loaded && self.id.is_none() && self.unread.is_none()
    }

    /// Whether something is still to be saved, for the tests.
    #[cfg(test)]
    pub(crate) fn owes(&self) -> bool {
        self.saving.owes()
    }

    /// Whether pictures or the window are still to come, for the E2E tests.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn busy(&self) -> bool {
        self.opening || self.reading > 0 || self.measuring > 0 || !self.turning.is_empty() || self.face_reading
    }

    /// How many files are read that are not on a board yet, for the tests.
    #[cfg(test)]
    pub(crate) fn came_so_far(&self) -> usize {
        self.coming.iter().map(|c| c.read.lock().unwrap().len()).sum()
    }

    /// The texts of the notes on all boards known here, for the tests.
    #[cfg(test)]
    pub(crate) fn all_notes(&self) -> Vec<String> {
        let put = self.kept.values().chain(self.aside.as_ref().map(|(_, put)| put)).map(|put| &put.board);
        let boards = put.chain(self.deleted.as_ref().map(|(_, _, board)| board)).chain([&self.board]);
        boards.flat_map(Board::notes_known).collect()
    }

    #[cfg(test)]
    pub(crate) fn board_loaded(&self) -> bool {
        self.loaded
    }

    pub(crate) fn current(&self) -> Option<i64> {
        self.id
    }

    /// What is saved of `board`, which is all but the steps to undo.
    fn to_keep(board: &Board) -> Board {
        Board::with(board.settled().to_vec(), board.view, board.locked)
    }

    /// Whether another rosier has the boards, as far as this one knows.
    pub(crate) fn elsewhere(&self) -> bool {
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

    /// How many pictures are picked, with no note among them.
    pub(crate) fn picked_count(&self) -> usize {
        self.board.items().iter().filter(|i| i.source.is_some() && self.picked.contains(&i.id)).count()
    }

    /// The picked pictures in the order they were added.
    pub(crate) fn picked_pictures(&self) -> Vec<u64> {
        self.board.as_added().into_iter().filter(|id| self.picked.contains(id)).collect()
    }
}

fn stamp_of(e: &Entry) -> Stamp {
    (e.size, e.mtime, e.mtime_ns)
}

/// The picture that `source` is in its `file`, and how many pages that has.
fn entry_of(source: &Source, file: Entry) -> Option<(Entry, usize)> {
    match source.page {
        Some(page) if file.kind == Kind::Book => {
            let pages = rosier_media::book::pages(&source.path).ok()?;
            Some((rosier_media::book::page_entry(&file, pages.get(page)?), pages.len()))
        }
        _ => Some((file, 0)),
    }
}

/// The turn that what is read of `e` has already.
fn viewer_turn(e: &Entry) -> u8 {
    if e.kind == Kind::Video { 0 } else { rosier_media::turn::of(&e.path) }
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
    let stamp = stamp_of(&file);
    let (e, _) = entry_of(&source, file)?;
    let pixels = if e.kind == Kind::Video {
        let still = thumb::make_kept(&e, SMALL | thumb::WHOLE, false).ok()?;
        (still.width, still.height)
    } else {
        rosier_media::picture::header_shape(&e).or_else(|| thumb::decoded_shape(&e).ok())?
    };
    Some(New { source, pixels, turn: viewer_turn(&e), stamp: Some(stamp) })
}

impl Boards {
    /// Board `id`, as it was left here or from the database.
    fn find_board(&mut self, conn: &rusqlite::Connection, id: i64) -> anyhow::Result<Put> {
        if let Err(e) = boards::used(conn, id, now_ms()) {
            log::warn!("noting the board shown: {e:#}");
        }
        if let Some(put) = self.kept.remove(&id) {
            return Ok(put);
        }
        let board = boards::load(conn, id)?.ok_or_else(|| anyhow::anyhow!("board {id} is gone"))?;
        let name = self.list.iter().find(|b| b.id == id).map_or_default(|b| b.name.clone());
        Ok(Put { name, board })
    }

    /// Makes an empty board and shows it.
    fn start_board(&mut self, conn: &rusqlite::Connection) -> anyhow::Result<()> {
        let (name, board) = (new_name(&self.list), Board::default());
        let id = boards::create(conn, &name, now_ms(), &board)?;
        self.put_by();
        self.list.insert(0, Listed { id, name: name.clone() });
        self.show(id, Put { name, board });
        Ok(())
    }

    /// Lets go of everything drawn for the board that was shown, and of what was begun
    /// on it.
    fn board_changed(&mut self, cx: &mut Context<Rosier>) {
        self.turn += 1;
        self.picked.clear();
        self.looking = None;
        self.show = None;
        self.view_unsaved = false;
        self.drop_board_pictures(cx);
        self.drop_tiny_boards(cx);
        cx.notify();
    }

    /// Hides the sticky notes or shows them. Hidden ones are not picked, as nothing may
    /// be done to what is not seen.
    pub(crate) fn toggle_notes(&mut self, cx: &mut Context<Rosier>) {
        self.notes_hidden = !self.notes_hidden;
        if self.notes_hidden {
            self.picked.retain(|id| self.board.item(*id).is_some_and(|i| i.source.is_some()));
        }
        cx.notify();
    }

    /// Notes that the board is looked at from another place, which is saved after a
    /// while.
    pub(crate) fn board_view_moved(&mut self, cx: &mut Context<Rosier>) {
        self.view_unsaved = true;
        cx.notify();
    }

    /// Notes whether what was done to the boards is saved. Returns whether the board
    /// has something else to say of it than before.
    pub(crate) fn look_if_boards_are_saved(&mut self) -> bool {
        let owes = self.saving.owes();
        self.owing = owes.then(|| self.owing.unwrap_or_else(Instant::now));
        let now = self.unsaved();
        std::mem::replace(&mut self.said_unsaved, now) != now
    }
}

impl crate::boards::Boards {
    fn keep_deleted(&mut self, gone: (i64, String, Board), cx: &mut Context<Rosier>) {
        self.deleted = Some(gone);
        self.deletions += 1;
        let this_one = self.deletions;
        jobs::later(cx, REGRET, move |this, cx| {
            // Unless another was deleted since.
            if this.boards.deletions == this_one {
                this.boards.deleted = None;
                cx.notify();
            }
        });
    }
}

impl crate::boards::Boards {
    /// Why `source` leaves its place on the board blank, if it does. It is hidden, or no
    /// folder of the library has it any more.
    pub(crate) fn kept_off_board(&self, base: &Base, source: &Source) -> Option<&'static str> {
        // What is hidden is not known before the library is.
        let hidden = !base.ingest.is_loaded()
            || base.lib.excluded().iter().any(|x| source.path.starts_with(x))
            || base.lib.find(&source.path).is_some_and(|i| base.lib.is_hidden(i));
        if hidden {
            return Some("board.hidden");
        }
        // Private mode's board has nothing that is kept, and takes any file.
        if self.private() || self.owns(&source.path) {
            return None;
        }
        // Those that the scan leaves out are not in the library either.
        (!self.may_go_on_board(&base.lib, &source.path)).then_some("board.outside")
    }

    pub(crate) fn hidden_on_board(&self, base: &Base, source: &Source) -> bool {
        self.kept_off_board(base, source).is_some()
    }

    /// Whether item `id` of the board is a picture that may be shown.
    pub(crate) fn can_look_at(&self, base: &Base, id: u64) -> bool {
        self.board.item(id).and_then(|i| i.source.as_ref()).is_some_and(|s| !self.hidden_on_board(base, s))
    }

    /// Reads the board shown last, or makes the first one.
    pub(crate) fn have_board(&mut self, base: &mut crate::app::Base) {
        if self.loaded {
            return;
        }
        if base.saver.private() {
            self.loaded = true;
            self.name = i18n::t("board.private").to_string();
            return;
        }
        let Some(mut held) = self.held.take().or_else(|| boards::hold(base.saver.db_path())) else {
            self.unread = Some(ELSEWHERE);
            return;
        };
        // Another rosier may have changed any of them.
        if !held.same {
            (self.kept, self.gone) = Default::default();
        }
        held.same = true;
        self.held = Some(held);
        self.find_home(base);
        if let Err(e) = self.read_first_board(base) {
            log::warn!("reading the boards: {e:#}");
            self.unread = Some("board.unread");
        }
    }

    /// Finds where the boards have their folders.
    fn find_home(&mut self, base: &mut crate::app::Base) {
        // `ROSIER_DB` may be a name in the current folder.
        let db = std::path::absolute(base.saver.db_path()).unwrap_or_else(|_| base.saver.db_path().clone());
        self.home = db.parent().map(|dir| media::canonical_or_original(dir).join("boards"));
    }

    fn read_first_board(&mut self, base: &mut crate::app::Base) -> anyhow::Result<()> {
        let conn = db::open(base.saver.db_path())?;
        // One that was just deleted may still be there.
        self.list = boards::list(&conn)?.into_iter().filter(|b| !self.gone.contains(&b.id)).collect();
        let Some(first) = self.list.first().map(|b| b.id) else {
            return self.start_board(&conn);
        };
        let put = self.find_board(&conn, first)?;
        self.show(first, put);
        Ok(())
    }

    pub(crate) fn rename_board(&mut self, base: &mut crate::app::Base, name: &str, cx: &mut Context<Rosier>) {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(id) = self.id.filter(|_| !name.is_empty()) else { return };
        if let Some(b) = self.list.iter_mut().find(|b| b.id == id) {
            b.name.clone_from(&name);
        }
        self.name.clone_from(&name);
        base.saver.order(Order::BoardName(id, name));
        cx.notify();
    }

    /// Has the boards follow files that were renamed. Only private mode's own board takes a
    /// name given in that mode.
    pub(crate) fn board_follows(&mut self, base: &mut crate::app::Base, renamed: &[(PathBuf, PathBuf)]) {
        if renamed.is_empty() {
            return;
        }
        let all: HashMap<&Path, &Path> = renamed.iter().map(|(from, to)| (from.as_path(), to.as_path())).collect();
        let renamed: HashMap<&Path, &Path> = all
            .iter()
            .filter(|(_, to)| !base.ingest.in_private_source(&base.lib, to))
            .map(|(from, to)| (*from, *to))
            .collect();
        let shown = if self.private() { &all } else { &renamed };
        let b = &mut *self;
        let shows = b.board.renamed(shown);
        let others = b.kept.values_mut().chain(b.aside.as_mut().map(|(_, put)| put)).map(|put| &mut put.board);
        others.chain(b.deleted.as_mut().map(|(_, _, board)| board)).for_each(|b| _ = b.renamed(&renamed));
        if shows {
            self.save_board(base);
        }
    }

    fn save_board(&mut self, base: &mut crate::app::Base) {
        self.view_unsaved = false;
        if let Some(id) = self.id {
            self.save_kept(base, id, Boards::to_keep(&self.board));
        }
    }

    fn save_kept(&self, base: &Base, id: i64, kept: Board) {
        self.saving.gave();
        base.saver.order(Order::Board(id, Arc::new(kept), self.saving.clone()));
    }

    pub(crate) fn save_board_view(&mut self, base: &mut crate::app::Base) {
        if !std::mem::take(&mut self.view_unsaved) {
            return;
        }
        let Some(id) = self.id else { return };
        if self.saving.failed() {
            return self.save_board(base);
        }
        // What lies there is saved already, and a large board is much to save every second.
        self.saving.gave();
        base.saver.order(Order::BoardView(id, self.board.view, self.saving.clone()));
    }
}

impl Rosier {
    /// Leaves the boards to another rosier once this one shows none and all is saved.
    /// Nothing is lost here by it, should no other want them.
    pub(crate) fn let_boards_go(&mut self) {
        let b = &mut self.boards;
        let busy = b.window.is_some()
            || b.dock.is_some()
            || b.opening
            || b.measuring > 0
            || b.aside.is_some()
            || b.saving.owes();
        let locked = self.shell.board_is_behind_lock();
        if b.held.is_none() || busy || locked || b.view_unsaved || b.deleted.is_some() || b.private() {
            return;
        }
        b.put_by();
        b.loaded = false;
        b.turn += 1;
        b.held = None;
    }

    fn board_error(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        self.flash_note(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]), cx);
    }

    /// Keeps the note that is written and where the board is looked at, before another board
    /// comes or this one goes.
    fn flush_board(&mut self, cx: &mut Context<Self>) {
        self.keep_draft(cx);
        self.boards.save_board_view(&mut self.base);
    }

    /// The same as rosier ends, with what was read for the boards so far.
    pub(crate) fn flush_boards_at_quit(&mut self, cx: &mut Context<Self>) {
        self.keep_what_came(cx);
        self.flush_board(cx);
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
        self.flush_board(cx);
        match db::open(self.base.saver.db_path()).and_then(|conn| self.boards.find_board(&conn, id)) {
            Ok(put) => {
                self.boards.put_by();
                self.boards.show(id, put);
                self.boards.board_changed(cx);
            }
            Err(e) => self.board_error(&e, cx),
        }
    }

    pub(crate) fn new_board(&mut self, cx: &mut Context<Self>) {
        if self.boards.private() || self.boards.unread.is_some() {
            return;
        }
        self.flush_board(cx);
        match db::open(self.base.saver.db_path()).and_then(|conn| self.boards.start_board(&conn)) {
            Ok(()) => self.boards.board_changed(cx),
            Err(e) => self.board_error(&e, cx),
        }
    }

    /// Deletes the board on screen, and shows the one before it. It can be brought
    /// back for a while. The padlock keeps it.
    pub(crate) fn delete_board(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.boards.id.filter(|_| !self.boards.board.locked) else { return };
        self.keep_draft(cx);
        self.boards.put_by();
        let Some(Put { name, board, .. }) = self.boards.kept.remove(&id) else { return };
        self.base.saver.order(Order::BoardGone(id));
        self.boards.gone.insert(id);
        self.boards.list.retain(|b| b.id != id);
        self.boards.keep_deleted((id, name, board), cx);
        // The next one that can be read. A new one when there is none.
        let next: Vec<i64> = self.boards.list.iter().map(|b| b.id).collect();
        let shown = db::open(self.base.saver.db_path()).and_then(|conn| {
            match next.into_iter().find_map(|id| Some((id, self.boards.find_board(&conn, id).ok()?))) {
                Some((id, put)) => {
                    self.boards.show(id, put);
                    Ok(())
                }
                None => self.boards.start_board(&conn),
            }
        });
        if let Err(e) = shown {
            (self.boards.loaded, self.boards.unread) = (false, Some("board.unread"));
            self.board_error(&e, cx);
        }
        self.boards.board_changed(cx);
    }

    pub(crate) fn bring_board_back(&mut self, cx: &mut Context<Self>) {
        if self.boards.private() || self.boards.unread.is_some() {
            return;
        }
        let Some((id, name, board)) = self.boards.deleted.take() else { return };
        self.flush_board(cx);
        self.boards.put_by();
        // It has its number again, which its folder is called after. The database takes it
        // out first, if it has not yet.
        self.boards.gone.remove(&id);
        self.boards.list.insert(0, Listed { id, name: name.clone() });
        self.boards.saving.gave();
        let (kept, saving) = (Arc::new(Boards::to_keep(&board)), self.boards.saving.clone());
        self.base.saver.order(Order::BoardBack(id, name.clone(), kept, saving));
        self.boards.show(id, Put { name, board });
        self.boards.board_changed(cx);
    }

    /// Does `change` to the board, and saves it when it says that something changed.
    pub(crate) fn on_board(&mut self, change: impl FnOnce(&mut Boards) -> bool, cx: &mut Context<Self>) {
        if let Some(why) = self.boards.unread {
            return self.board_note(why, cx);
        }
        if change(&mut self.boards) {
            self.boards.save_board(&mut self.base);
        }
        let Boards { board, picked, pictures, looking, .. } = &mut self.boards;
        let there: HashSet<u64> = board.items().iter().map(|i| i.id).collect();
        picked.retain(|id| there.contains(id));
        looking.take_if(|id| !there.contains(id));
        let images = pictures.extract_if(|id, _| !there.contains(id)).filter_map(|(_, p)| p.image).collect();
        drop_images(images, cx);
        cx.notify();
    }

    /// Puts the note that is being written on the board. All that takes the board or its
    /// window away does it first, so that no text is lost.
    pub(crate) fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let Some(Draft { id, on, at: (x, y, w, h), color, text, tall }) = self.boards.draft.take() else { return };
        self.on_board(
            |b| match id {
                Some(id) => b.board.set_note(id, &text, tall),
                None => {
                    let tall = if color == crate::board::CLEAR { tall } else { h.max(tall) };
                    let new = b.board.add_grown_note(&text, (x, y, w, h), tall, color, on);
                    b.picked = new.into_iter().collect();
                    new.is_some()
                }
            },
            cx,
        );
    }

    /// A note in both windows.
    /// Says why something was not done, also on the board's own window, as the main one may be
    /// behind it or another app.
    fn board_note(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if let Some(window) = self.boards.window {
            cx.defer(move |app| _ = window.update(app, |board, _, cx| board.say(key, cx)));
        }
        self.flash_note(i18n::t(key).to_string(), cx);
    }

    /// Private mode has an empty board of its own. The usual one is put aside, and
    /// comes back with the end of the mode.
    pub(crate) fn board_goes_private(&mut self, cx: &mut Context<Self>) {
        self.boards.drop_dragged_tiles();
        if self.base.saver.private() {
            if *self.browser.scope() == Scope::Boards {
                self.set_scope(Scope::All, cx);
            }
            self.flush_board(cx);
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
                    if self.boards.board_open() {
                        self.boards.have_board(&mut self.base);
                    }
                }
            }
            // Nothing opened from the private board stays in the panes.
            if self.boards.before.as_ref().is_some_and(|b| b.private()) {
                self.back_from_board(cx);
            }
        }
        self.boards.deleted = None;
        self.boards.board_changed(cx);
    }
}

/// "Board 2" and so on, the first that no board in `list` has.
fn new_name(list: &[Listed]) -> String {
    let name = |n: usize| i18n::tf("board.name", &[("n", n.to_string())]);
    (list.len() + 1..).map(name).find(|n| list.iter().all(|b| b.name != *n)).unwrap_or_default()
}

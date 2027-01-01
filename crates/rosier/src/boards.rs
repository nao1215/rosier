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

impl Boards {
    fn say_error(&mut self, ingest: &mut Ingest, e: &anyhow::Error, cx: &mut Context<Rosier>) {
        crate::app::flash_note(ingest, i18n::tf("status.index_error", &[("error", format!("{e:#}"))]), cx);
    }

    /// Keeps the note that is written and where the board is looked at, before another board
    /// comes or this one goes.
    fn flush(&mut self, ingest: &mut Ingest, record: &Record, cx: &mut Context<Rosier>) {
        self.keep_draft(ingest, record, cx);
        self.save_board_view(record);
    }

    /// The same as rosier ends, with what was read for the boards so far.
    pub(crate) fn flush_at_quit(
        &mut self,
        ingest: &mut Ingest,
        record: &Record,
        undo: &mut Undo,
        cx: &mut Context<Rosier>,
    ) {
        self.keep_what_came(ingest, record, undo, cx);
        self.flush(ingest, record, cx);
    }

    /// Shows board `id`.
    pub(crate) fn open_board(
        &mut self,
        _: On<features::Boards>,
        ingest: &mut Ingest,
        record: &Record,
        home: &Home,
        id: i64,
        cx: &mut Context<Rosier>,
    ) {
        if self.desk.id == Some(id) || self.private() {
            return;
        }
        // Nor one that was shown here before another rosier took them.
        if let Some(why) = self.shelf.unread.filter(|_| self.shelf.held.is_none()) {
            return self.say(ingest, why, cx);
        }
        self.flush(ingest, record, cx);
        match self.shelf.find(record, home, id) {
            Ok(put) => {
                self.put_by();
                self.show(id, put);
                self.board_changed(cx);
            }
            Err(e) => self.say_error(ingest, &e, cx),
        }
    }

    pub(crate) fn new_board(&mut self, ingest: &mut Ingest, record: &Record, home: &Home, cx: &mut Context<Rosier>) {
        if self.private() || self.shelf.unread.is_some() {
            return;
        }
        self.flush(ingest, record, cx);
        match db::open(home.db()).and_then(|conn| self.start_board(record, &conn)) {
            Ok(()) => self.board_changed(cx),
            Err(e) => self.say_error(ingest, &e, cx),
        }
    }

    /// Deletes the board on screen, and shows the one before it. It can be brought
    /// back for a while. The padlock keeps it.
    pub(crate) fn delete_board(
        &mut self,
        ingest: &mut Ingest,
        record: &Record,
        home: &Home,
        undo: &mut Undo,
        cx: &mut Context<Rosier>,
    ) {
        let Some(id) = self.desk.id.filter(|_| !self.desk.board.locked) else { return };
        self.keep_draft(ingest, record, cx);
        self.put_by();
        let Some(Put { name, board, .. }) = self.shelf.kept.remove(&id) else { return };
        self.shelf.order(record, |saving| Order::BoardGone(id, saving));
        self.shelf.gone.insert(id);
        self.shelf.list.retain(|b| b.id != id);
        crate::app::keep_undo(undo, Undoable::BoardDeleted(DeletedBoard { id, name, board }), cx);
        // The next one that can be read. A new one when there is none.
        let next: Vec<i64> = self.shelf.list.iter().map(|b| b.id).collect();
        let shown = match next.into_iter().find_map(|id| Some((id, self.shelf.find(record, home, id).ok()?))) {
            Some((id, put)) => {
                self.show(id, put);
                Ok(())
            }
            None => db::open(home.db()).and_then(|conn| self.start_board(record, &conn)),
        };
        if let Err(e) = shown {
            (self.shelf.loaded, self.shelf.unread) = (false, Some("board.unread"));
            self.say_error(ingest, &e, cx);
        }
        self.board_changed(cx);
    }

    pub(crate) fn bring_board_back(
        &mut self,
        ingest: &mut Ingest,
        record: &Record,
        undo: &mut Undo,
        cx: &mut Context<Rosier>,
    ) {
        if self.private() || self.shelf.unread.is_some() {
            return;
        }
        let Some(Undoable::BoardDeleted(DeletedBoard { id, name, board })) = undo.take(undo::Kind::BoardDeleted) else {
            return;
        };
        self.flush(ingest, record, cx);
        self.put_by();
        // It has its number again, which its folder is called after. The database takes it
        // out first, if it has not yet.
        self.shelf.gone.remove(&id);
        self.shelf.list.insert(0, Listed { id, name: name.clone() });
        let kept = Arc::new(Boards::to_keep(&board));
        self.shelf.order(record, |saving| Order::BoardBack(id, name.clone(), kept, saving));
        self.show(id, Put { name, board });
        self.board_changed(cx);
    }

    /// Does `change` to the board, and saves it when it says that something changed.
    pub(crate) fn change(
        &mut self,
        ingest: &mut Ingest,
        record: &Record,
        change: impl FnOnce(&mut Boards) -> bool,
        cx: &mut Context<Rosier>,
    ) {
        if let Some(why) = self.shelf.unread {
            return self.say(ingest, why, cx);
        }
        if change(self) {
            self.save_board(record);
        }
        let Desk { board, picked, pictures, looking, .. } = &mut self.desk;
        let there: HashSet<u64> = board.items().iter().map(|i| i.id).collect();
        picked.retain(|id| there.contains(id));
        looking.take_if(|id| !there.contains(id));
        pictures.retain(|id, _| there.contains(id));
        cx.notify();
    }

    /// Puts the note that is being written on the board. All that takes the board or its
    /// window away does it first, so that no text is lost.
    pub(crate) fn keep_draft(&mut self, ingest: &mut Ingest, record: &Record, cx: &mut Context<Rosier>) {
        let Some(Draft { of, text, tall }) = self.desk.draft.take() else { return };
        self.change(
            ingest,
            record,
            |b| match of {
                Note::There(id) => b.desk.board.set_note(id, &text, tall),
                Note::New { at: (x, y, w, h), color, on } => {
                    let tall = if color == crate::board::CLEAR { tall } else { h.max(tall) };
                    let new = b.desk.board.add_grown_note(&text, (x, y, w, h), tall, color, on);
                    b.desk.picked = new.into_iter().collect();
                    new.is_some()
                }
            },
            cx,
        );
    }

    /// A note in both windows.
    /// Says why something was not done, also on the board's own window, as the main one may be
    /// behind it or another app.
    fn say(&mut self, ingest: &mut Ingest, key: &'static str, cx: &mut Context<Rosier>) {
        if let Some(window) = self.stand.window {
            cx.defer(move |app| _ = window.update(app, |board, _, cx| board.say(key, cx)));
        }
        crate::app::flash_note(ingest, i18n::t(key).to_string(), cx);
    }
}

#[cfg(test)]
mod probe;
mod put;
mod ui;
mod window;

pub(crate) use list::{At, Face, Gallery, Shelf};
pub(crate) use panes::Before;
pub(crate) use pictures::Work;
use pictures::{SMALL, same_stamp, stamp_now};
pub(crate) use plays::{BoardPlays, Play};
pub(crate) use put::Carried;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use gpui::{AppContext as _, Bounds, Context, Entity, Pixels, WindowHandle};

use crate::app::{Rosier, now_ms};
use crate::board::{Board, New, Source, Stamp};
use crate::db::boards::{self, Listed};
use crate::features::{self, On};
use crate::home::Home;
use crate::ingest::Ingest;
use crate::jobs;
use crate::library::Library;
use crate::library::Scope;
use crate::pane::Compared;
use crate::record::Record;
use crate::render_images::Drawable;
use crate::saver::{Order, Saving};
use crate::undo::Undo;
use crate::undo::{self, DeletedBoard, Undoable};
use crate::{db, i18n, thumb};
use rosier_media::media::{self, Entry, Kind};
pub(crate) use ui::{BoardView, TileDrag, TileGhost, dock, tile_let_go};
pub(crate) use window::Stand;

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
    pub(crate) image: Option<Drawable>,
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
    pub(crate) image: Option<Drawable>,
    pub(crate) gray: bool,
}

/// How many pictures the small one of a board has at most.
const TINY: usize = 12;

/// Which note is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Note {
    There(u64),
    /// One that is not there yet, at this place of the board, and on this picture if one was picked.
    New {
        at: crate::board::Rect,
        color: u8,
        on: Option<u64>,
    },
}

/// A note as it is written.
pub(crate) struct Draft {
    pub of: Note,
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
    /// The files renamed since, by the names they had, for each time some were. Each has the name
    /// it got, and the size and time it kept, by which a file made since under the old name is
    /// told from it.
    renamed: Mutex<Vec<Renamed>>,
    /// Something could not be kept, as on a full disk.
    lost: std::sync::atomic::AtomicBool,
}

/// Files renamed, by the names they had: the name each got, and the size and time it kept.
type Renamed = HashMap<PathBuf, (PathBuf, Option<Stamp>)>;

/// A board that is not on screen.
struct Put {
    name: String,
    board: Board,
}

/// The board that is open, and what is picked and shown of it.
#[derive(Default)]
pub(crate) struct Desk {
    /// None is private mode's, which is kept nowhere, or none was read yet (see `loaded`).
    pub(in crate::boards) id: Option<i64>,
    pub(in crate::boards) name: String,
    pub(in crate::boards) board: Board,
    pub(in crate::boards) picked: HashSet<u64>,
    pub(in crate::boards) pictures: HashMap<u64, Picture>,
    /// The one that fills the window.
    pub(in crate::boards) looking: Option<u64>,
    pub(in crate::boards) notes_hidden: bool,
    pub(in crate::boards) view_unsaved: bool,
    /// Goes up when another board comes, so that what was begun on the last one is not
    /// done to this one.
    pub(in crate::boards) turn: u64,
    /// What was just put on the board, to bring into view.
    pub(in crate::boards) show: Option<HashSet<u64>>,
    /// The pictures that may not be shown, as of the last drawing.
    pub(in crate::boards) blank: HashSet<u64>,
    /// The files last chosen in place of another, by the picture, counted.
    pub(in crate::boards) relinks: HashMap<u64, u64>,
    /// The note that is being written, to be kept however the writing ends.
    pub(in crate::boards) draft: Option<Draft>,
    /// What the next sticky note is colored.
    pub(in crate::boards) color: u8,
    /// The board whose files are being looked at, for what changed (see `turn`).
    pub(in crate::boards) looking_after: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Boards {
    pub(crate) stand: Stand,
    pub(crate) desk: Desk,
    pub(crate) shelf: Shelf,
    pub(crate) gallery: Gallery,
    pub(crate) plays: BoardPlays,
    pub(crate) carried: Carried,
    pub(crate) work: Work,
    before: Option<Before>,
}

impl Boards {
    pub(crate) fn private(&self) -> bool {
        self.shelf.loaded && self.desk.id.is_none() && self.shelf.unread.is_none()
    }

    /// Whether pictures or the window are still to come, for the E2E tests.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn busy(&self) -> bool {
        self.stand.opening
            || self.work.reading > 0
            || self.work.measuring > 0
            || !self.work.turning.is_empty()
            || self.gallery.face_reading
    }

    /// The texts of the notes on all boards known here, for the tests.
    #[cfg(test)]
    pub(crate) fn all_notes(&self, undo: &undo::Undo) -> Vec<String> {
        let put = self.shelf.kept.values().chain(self.shelf.aside.as_ref().map(|(_, put)| put)).map(|put| &put.board);
        let boards = put.chain(undo.board().map(|deleted| &deleted.board)).chain([&self.desk.board]);
        boards.flat_map(Board::notes_known).collect()
    }

    /// What is saved of `board`, which is all but the steps to undo.
    fn to_keep(board: &Board) -> Board {
        Board::with(board.settled().to_vec(), board.view, board.locked)
    }

    /// Takes the board off the screen, to be shown again with all that can be undone.
    fn put_by(&mut self) {
        self.desk.board.drag_dropped();
        if let Some(id) = self.desk.id.take() {
            let (name, board) = (std::mem::take(&mut self.desk.name), std::mem::take(&mut self.desk.board));
            self.shelf.kept.insert(id, Put { name, board });
        }
    }

    fn show(&mut self, id: i64, Put { name, board }: Put) {
        (self.desk.id, self.desk.name, self.desk.board) = (Some(id), name, board);
        (self.shelf.loaded, self.shelf.unread) = (true, None);
        // The one shown last is the first in the list.
        self.shelf.list.sort_by_key(|b| b.id != id);
    }
}

impl crate::boards::pictures::Work {
    /// Lets go of what is being read for the boards, turned off: it goes on none of them, also
    /// when they are turned on again before it is read.
    pub(crate) fn forget_coming(&mut self) {
        self.coming.clear();
    }

    /// How many files are read that are not on a board yet, for the tests.
    #[cfg(test)]
    pub(crate) fn came_so_far(&self) -> usize {
        self.coming.iter().map(|c| c.read.lock().unwrap().len()).sum()
    }
}

impl Boards {
    /// How many boards the list of them has. Private mode has a board of its own, which is in no
    /// list.
    pub(crate) fn listed(&self, private: &crate::private_mode::PrivateMode) -> usize {
        if private.on() { 0 } else { self.shelf.count() }
    }
}

impl crate::boards::list::Shelf {
    /// How many boards there are.
    pub(crate) fn count(&self) -> usize {
        self.list.len()
    }

    /// Whether something is still to be saved, for the tests.
    #[cfg(test)]
    pub(crate) fn owes(&self) -> bool {
        self.saving.owes()
    }

    #[cfg(test)]
    pub(crate) fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Whether another rosier has the boards, as far as this one knows.
    pub(crate) fn elsewhere(&self) -> bool {
        self.unread == Some(ELSEWHERE)
    }

    /// Whether something done to a board is still not saved after a while.
    pub(crate) fn unsaved(&self) -> bool {
        self.owing.is_some_and(|since| since.elapsed() >= SAVED_IN)
    }
}

impl crate::boards::Desk {
    pub(crate) fn id(&self) -> Option<i64> {
        self.id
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
    /// Makes an empty board and shows it.
    fn start_board(&mut self, record: &Record, conn: &crate::db::Store) -> anyhow::Result<()> {
        let (name, board) = (new_name(&self.shelf.list), Board::default());
        let id = boards::create(conn, &name, now_ms(), &board)?;
        // That a board was shown just before may still wait to be saved. It would count as the last.
        self.shelf.order(record, |saving| Order::BoardShown(id, now_ms(), saving));
        self.put_by();
        self.shelf.list.insert(0, Listed { id, name: name.clone() });
        self.show(id, Put { name, board });
        Ok(())
    }

    /// Lets go of everything drawn for the board that was shown, and of what was begun
    /// on it.
    fn board_changed(&mut self, cx: &mut Context<Rosier>) {
        self.desk.turn += 1;
        self.desk.picked.clear();
        self.desk.looking = None;
        self.desk.show = None;
        self.desk.view_unsaved = false;
        self.drop_board_pictures(cx);
        self.gallery.drop_tiny();
        cx.notify();
    }
}

impl crate::boards::list::Shelf {
    /// Board `id` to be shown, as it was left here or from the database.
    fn find(&mut self, record: &Record, home: &Home, id: i64) -> anyhow::Result<Put> {
        if let Some(put) = self.kept.remove(&id) {
            self.order(record, |saving| Order::BoardShown(id, now_ms(), saving));
            return Ok(put);
        }
        let board = boards::load(&db::open(home.db())?, id)?.ok_or_else(|| anyhow::anyhow!("board {id} is gone"))?;
        self.order(record, |saving| Order::BoardShown(id, now_ms(), saving));
        let name = self.list.iter().find(|b| b.id == id).map_or_default(|b| b.name.clone());
        Ok(Put { name, board })
    }

    /// Notes whether what was done to the boards is saved. Returns whether the board
    /// has something else to say of it than before.
    pub(crate) fn look_if_saved(&mut self) -> bool {
        let owes = self.saving.owes();
        self.owing = owes.then(|| self.owing.unwrap_or_else(Instant::now));
        let now = self.unsaved();
        std::mem::replace(&mut self.said_unsaved, now) != now
    }
}

impl crate::boards::Desk {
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
    pub(crate) fn view_moved(&mut self, cx: &mut Context<Rosier>) {
        self.view_unsaved = true;
        cx.notify();
    }
}

impl Boards {
    /// Why `source` leaves its place on the board blank, if it does. It is hidden, or no
    /// folder of the library has it any more.
    pub(crate) fn kept_off_board(&self, lib: &Library, ingest: &Ingest, source: &Source) -> Option<&'static str> {
        // What is hidden is not known before the library is.
        let hidden = !ingest.is_loaded()
            || lib.excluded().iter().any(|x| source.path.starts_with(x))
            || lib.find(&source.path).is_some_and(|i| lib.is_hidden(i));
        if hidden {
            return Some("board.hidden");
        }
        // Private mode's board has nothing that is kept, and takes any file.
        if self.private() || self.shelf.owns(&source.path) {
            return None;
        }
        // Those that the scan leaves out are not in the library either.
        (!self.may_go_on_board(lib, &source.path)).then_some("board.outside")
    }

    pub(crate) fn hidden_on_board(&self, lib: &Library, ingest: &Ingest, source: &Source) -> bool {
        self.kept_off_board(lib, ingest, source).is_some()
    }

    /// Whether item `id` of the board is a picture that may be shown.
    pub(crate) fn can_look_at(&self, lib: &Library, ingest: &Ingest, id: u64) -> bool {
        self.desk.board.item(id).and_then(|i| i.source.as_ref()).is_some_and(|s| !self.hidden_on_board(lib, ingest, s))
    }

    /// Reads the board shown last, or makes the first one. Returns whether it made one.
    pub(crate) fn have_board(&mut self, record: &Record, home: &Home) -> bool {
        if self.shelf.loaded {
            return false;
        }
        if record.private().on() {
            self.shelf.loaded = true;
            self.desk.name = i18n::t("board.private").to_string();
            return false;
        }
        let Some(mut held) = self.shelf.held.take().or_else(|| boards::hold(home.db())) else {
            self.shelf.unread = Some(ELSEWHERE);
            return false;
        };
        // Another rosier may have changed any of them.
        if !held.same {
            (self.shelf.kept, self.shelf.gone) = Default::default();
        }
        held.same = true;
        self.shelf.held = Some(held);
        self.shelf.find_home(home);
        self.read_first_board(record, home).unwrap_or_else(|e| {
            log::warn!("reading the boards: {e:#}");
            self.shelf.unread = Some("board.unread");
            false
        })
    }

    fn read_first_board(&mut self, record: &Record, home: &Home) -> anyhow::Result<bool> {
        let conn = db::open(home.db())?;
        // One that was just deleted may still be there.
        self.shelf.list = boards::list(&conn)?.into_iter().filter(|b| !self.shelf.gone.contains(&b.id)).collect();
        let Some(first) = self.shelf.list.first().map(|b| b.id) else {
            return self.start_board(record, &conn).map(|()| true);
        };
        let put = self.shelf.find(record, home, first)?;
        self.show(first, put);
        Ok(false)
    }

    pub(crate) fn rename_board(&mut self, record: &Record, name: &str, cx: &mut Context<Rosier>) {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(id) = self.desk.id.filter(|_| !name.is_empty()) else { return };
        if let Some(b) = self.shelf.list.iter_mut().find(|b| b.id == id) {
            b.name.clone_from(&name);
        }
        self.desk.name.clone_from(&name);
        self.shelf.order(record, |saving| Order::BoardName(id, name, saving));
        cx.notify();
    }

    /// Has the boards follow files that were renamed. Only private mode's own board takes a
    /// name given in that mode.
    pub(crate) fn board_follows(
        &mut self,
        lib: &Library,
        record: &Record,
        undo: &mut Undo,
        renamed: &[(PathBuf, PathBuf)],
    ) {
        if renamed.is_empty() {
            return;
        }
        let all: HashMap<&Path, &Path> = renamed.iter().map(|(from, to)| (from.as_path(), to.as_path())).collect();
        let renamed: HashMap<&Path, &Path> = all
            .iter()
            .filter(|(_, to)| !record.private().in_private_source(lib, to))
            .map(|(from, to)| (*from, *to))
            .collect();
        let shown = if self.private() { &all } else { &renamed };
        // What is read for a board goes by the board it was put on, which need not be the one
        // shown now. Only private mode's has no number.
        // The library is read again after this. It may have the file by either name, until then.
        let of = |p: &Path| lib.find(p).and_then(|i| lib.entries().get(i)).map(stamp_of);
        let kept = |from: &Path, to: &Path| of(to).or_else(|| of(from));
        for coming in &self.work.coming {
            let of = if coming.on.0.is_none() { &all } else { &renamed };
            let mut since = coming.renamed.lock().unwrap_or_else(PoisonError::into_inner);
            since.push(of.iter().map(|(from, to)| (from.to_path_buf(), (to.to_path_buf(), kept(from, to)))).collect());
        }
        let b = &mut *self;
        let shows = b.desk.board.renamed(shown);
        // A board saved after the scan changed the names in the database has put the old ones back
        // there. Only the rosier that has the boards saves them.
        let ours = b.shelf.held.is_some();
        let kept = b.shelf.kept.iter_mut().map(|(id, put)| (Some(*id), &mut put.board));
        let aside = b.shelf.aside.as_mut().map(|(id, put)| (Some(*id), &mut put.board));
        let deleted = undo.board_mut().map(|deleted| (None, &mut deleted.board));
        let others = kept.chain(aside).chain(deleted).filter_map(|(id, board)| {
            let again = board.renamed(&renamed) && ours;
            Some((id.filter(|_| again)?, Boards::to_keep(board)))
        });
        let again: Vec<_> = others.collect();
        again.into_iter().for_each(|(id, board)| b.shelf.save_kept(record, id, board));
        if shows {
            self.save_board(record);
        }
    }

    fn save_board(&mut self, record: &Record) {
        self.desk.view_unsaved = false;
        if let Some(id) = self.desk.id {
            self.shelf.save_kept(record, id, Boards::to_keep(&self.desk.board));
        }
    }

    pub(crate) fn save_board_view(&mut self, record: &Record) {
        if !std::mem::take(&mut self.desk.view_unsaved) {
            return;
        }
        let Some(id) = self.desk.id else { return };
        if self.shelf.saving.failed(id) {
            return self.save_board(record);
        }
        // What lies there is saved already, and a large board is much to save every second.
        self.shelf.order(record, |saving| Order::BoardView(id, self.desk.board.view, saving));
    }
}

impl crate::boards::list::Shelf {
    /// Finds where the boards have their folders.
    fn find_home(&mut self, home: &Home) {
        self.home = home.boards();
    }

    fn save_kept(&self, record: &Record, id: i64, kept: Board) {
        self.order(record, |saving| Order::Board(id, Arc::new(kept), saving));
    }

    /// Has the writer save something of a board. The boards stay this rosier's until it is.
    fn order(&self, record: &Record, order: impl FnOnce(Arc<Saving>) -> Order) {
        self.saving.gave();
        record.board(order(self.saving.clone()));
    }
}

impl Rosier {
    /// Private mode has an empty board of its own. The usual one is put aside, and
    /// comes back with the end of the mode.
    pub(crate) fn board_goes_private(&mut self, cx: &mut Context<Self>) {
        self.boards.carried.drop_all();
        if self.record.private().on() {
            if self.browser.listing().scope == Scope::Boards {
                self.set_scope(Scope::All, cx);
            }
            self.boards.flush(&mut self.ingest, &self.record, cx);
            if let Some(id) = self.boards.desk.id {
                self.boards.put_by();
                self.boards.shelf.aside = self.boards.shelf.kept.remove(&id).map(|put| (id, put));
            }
            (self.boards.desk.board, self.boards.shelf.loaded, self.boards.shelf.unread) =
                (Board::default(), true, None);
            self.boards.desk.name = i18n::t("board.private").to_string();
        } else {
            self.boards.desk.draft = None;
            (self.boards.desk.board, self.boards.shelf.unread) = (Board::default(), None);
            match self.boards.shelf.aside.take() {
                Some((id, put)) => self.boards.show(id, put),
                // None was read before the mode.
                None => {
                    self.boards.shelf.loaded = false;
                    if self.boards.stand.is_open() {
                        self.boards.have_board(&self.record, &self.home);
                    }
                    // A list that was read during the mode was thrown away.
                    if let Some(on) = self.settings.features().boards() {
                        self.boards.list_boards(on, &self.record, &self.home, cx);
                    }
                }
            }
            // Nothing opened from the private board stays in the panes.
            if self.boards.before.as_ref().is_some_and(|b| b.private()) {
                self.back_from_board(cx);
            }
        }
        self.boards.board_changed(cx);
    }
}

/// "Board 2" and so on, the first that no board in `list` has.
fn new_name(list: &[Listed]) -> String {
    let name = |n: usize| i18n::tf("board.name", &[("n", n.to_string())]);
    (list.len() + 1..).map(name).find(|n| list.iter().all(|b| b.name != *n)).unwrap_or_default()
}

//! The boards in the library's place, each as it is laid out.

use super::preview::{kept, largest, small};
use super::*;
use crate::app::Rosier;
use crate::board::{Item, Rect, around};
use crate::jobs;

/// The small pictures of the boards, in the list that has the library's place and in the menu.
#[derive(Default)]
pub(crate) struct Gallery {
    /// Counts the times the small pictures of the boards were asked for.
    pub(in crate::boards) tinies: u64,
    /// The list of boards is open, and has them.
    pub(in crate::boards) lists: bool,
    /// The small pictures of the boards in the list, while that is open.
    pub(in crate::boards) tiny: HashMap<i64, Vec<Tiny>>,
    /// The boards in the list that has the library's place, while that is shown.
    pub(in crate::boards) faces: HashMap<i64, Face>,
    pub(in crate::boards) face_reading: bool,
    /// Counts the times a file of the library may have been hidden or shown again.
    pub(in crate::boards) library: u64,
    /// Counts the times the list was left.
    pub(in crate::boards) face_time: u64,
    /// The tile there that the keys are on, and whether they just moved.
    pub(in crate::boards) at: Option<At>,
    pub(in crate::boards) at_moved: bool,
    /// How many are side by side.
    pub(in crate::boards) cols: usize,
    pub(in crate::boards) scroll: gpui::ScrollHandle,
}

/// All the boards, and how they are kept in the database.
#[derive(Default)]
pub(crate) struct Shelf {
    pub(in crate::boards) list: Vec<Listed>,
    /// The others shown since rosier started, with what can be undone on each.
    pub(in crate::boards) kept: HashMap<i64, Put>,
    /// The board that was deleted last, while it can be brought back.
    pub(in crate::boards) deleted: Option<(i64, String, Board)>,
    /// Those deleted since rosier started. The database may still have them.
    pub(in crate::boards) gone: HashSet<i64>,
    /// Counts the boards deleted, for each to be let go of at its own time.
    pub(in crate::boards) deletions: u64,
    /// The board of the usual mode while private mode has one of its own.
    pub(in crate::boards) aside: Option<(i64, Put)>,
    /// While this rosier has the boards, which no other works on then.
    pub(in crate::boards) held: Option<boards::Held>,
    /// Where each board has a folder for what was put on it from elsewhere (see `collect`).
    pub(in crate::boards) home: Option<PathBuf>,
    /// Why no board could be read, which is the database or another rosier that has
    /// them. Nothing is put on this one, as it would be lost. It is tried again every
    /// now and then.
    pub(in crate::boards) unread: Option<&'static str>,
    pub(in crate::boards) saving: Arc<crate::saver::Saving>,
    /// Since when something is not saved.
    pub(in crate::boards) owing: Option<Instant>,
    /// It was said that something is not saved.
    pub(in crate::boards) said_unsaved: bool,
    /// It was read which boards there are.
    pub(in crate::boards) counted: bool,
    /// Read from the database.
    pub(in crate::boards) loaded: bool,
}

/// The longest side a picture of a board in the list is read at, which is that of one that
/// fills its tile.
const LONG: u32 = 512;
/// How many pictures of a board are drawn there, the largest of them.
const DRAWN: usize = 150;

/// A board in the list, as it was when its pictures were read.
#[derive(Default)]
pub(crate) struct Face {
    pub(crate) items: Vec<Arc<Item>>,
    pub(crate) images: HashMap<u64, Arc<RenderImage>>,
    /// Which list of the library it was read with, if a picture was hidden from that.
    blank_in: Option<u64>,
}

/// A tile of the list, for the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum At {
    Board(i64),
    /// The one that makes a new board.
    New,
}

impl Face {
    fn is_of(&self, items: &[Arc<Item>]) -> bool {
        self.items.len() == items.len() && self.items.iter().zip(items).all(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// The picture of `item`, when it was read for one that looks the same, at `long` or
    /// not much more.
    fn image_for(&self, item: &Item, long: u32) -> Option<Arc<RenderImage>> {
        let was = self.items.iter().find(|i| i.id == item.id)?;
        let same = was.source == item.source && was.turn == item.turn && was.stamp == item.stamp;
        let fits = around(&self.items).is_some_and(|all| (long..=2 * long).contains(&long_of(was, all)));
        self.images.get(&item.id).filter(|_| same && fits).cloned()
    }
}

/// The longest side to read the picture of `item` at, on a board that takes `all`.
fn long_of(item: &Item, (_, _, w, h): Rect) -> u32 {
    let part = item.w.max(item.h) / w.max(h).max(1.0);
    ((LONG as f32 * part) as u32).next_power_of_two().clamp(32, LONG)
}

impl Boards {
    /// The items of board `id` as they are here, unless it was not shown yet.
    pub(crate) fn items_of(&self, id: i64) -> Option<&[Arc<Item>]> {
        let board = if self.desk.id == Some(id) { Some(&self.desk.board) } else { None };
        // One that is dragged lands first.
        board.or(self.shelf.kept.get(&id).map(|put| &put.board)).map(Board::settled)
    }

    pub(crate) fn current_listed(&self) -> Option<i64> {
        self.desk.id.filter(|_| self.stand.window.is_some() || self.stand.dock.is_some())
    }
}

impl crate::boards::list::Shelf {
    /// The boards as they are listed. The order does not change as one is opened.
    pub(crate) fn listed(&self) -> Vec<Listed> {
        let mut all = self.list.clone();
        all.sort_by_key(|b| b.id);
        all
    }
}

impl crate::boards::list::Gallery {
    /// Lets go of the pictures of the boards in the list, which is not on screen any more.
    pub(crate) fn drop_faces(&mut self, cx: &mut Context<Rosier>) {
        if self.faces.is_empty() {
            return;
        }
        self.face_time += 1;
        let images = self.faces.drain().flat_map(|(_, f)| f.images.into_values()).collect();
        drop_images(images, cx);
    }

    /// Leaves the list of boards for another of the library.
    pub(crate) fn leave(&mut self, cx: &mut Context<Rosier>) {
        self.drop_faces(cx);
        self.at = None;
    }
}

impl crate::boards::Boards {
    /// Reads which boards there are, for the number beside them in the sidebar. The board
    /// itself is read once it is opened.
    pub(crate) fn list_boards(&mut self, base: &mut crate::app::Base) {
        if self.shelf.loaded || self.shelf.counted || base.saver.private() {
            return;
        }
        self.shelf.find_home(base);
        match db::open(base.saver.db_path()).and_then(|conn| boards::list(&conn)) {
            Ok(list) => (self.shelf.list, self.shelf.counted) = (list, true),
            Err(e) => log::warn!("listing the boards: {e:#}"),
        }
    }

    /// Reads the pictures of the next board in the list that has none, or that changed.
    pub(crate) fn look_after_faces(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        let b = &mut *self;
        let known: HashSet<i64> = b.shelf.list.iter().map(|b| b.id).collect();
        let gone: Vec<_> =
            b.gallery.faces.extract_if(|id, _| !known.contains(id)).flat_map(|(_, f)| f.images).collect();
        if b.gallery.face_reading {
            return drop_images(gone.into_iter().map(|(_, i)| i).collect(), cx);
        }
        let stale = |id: &i64| match (b.gallery.faces.get(id), b.items_of(*id)) {
            // What was hidden may be shown again.
            (Some(face), _) if face.blank_in.is_some_and(|list| list != b.gallery.library) => true,
            (None, _) => true,
            (Some(face), Some(items)) => !face.is_of(items),
            (Some(_), None) => false,
        };
        let next = b.shelf.listed().into_iter().map(|b| b.id).find(stale);
        drop_images(gone.into_iter().map(|(_, i)| i).collect(), cx);
        let Some(id) = next else { return };
        let b = &mut *self;
        b.gallery.face_reading = true;
        let (items, was) = (b.items_of(id).map(<[_]>::to_vec), b.gallery.faces.remove(&id).unwrap_or_default());
        let had: Vec<Arc<RenderImage>> = was.images.values().cloned().collect();
        // It goes on showing what it did.
        b.gallery.faces.insert(id, Face { items: was.items.clone(), images: was.images.clone(), blank_in: None });
        let (db_path, known, this_time) = (base.saver.db_path().clone(), self.known(base), self.gallery.face_time);
        let (library, blur) = (self.gallery.library, base.settings.blur());
        jobs::run(
            cx,
            async move {
                let items = items.or_else(|| kept(&db_path, id)).unwrap_or_default();
                let (mut images, mut blank) = (HashMap::new(), false);
                let all = around(&items).unwrap_or_default();
                for (_, i) in largest(&items, DRAWN) {
                    let Some(source) = &i.source else { continue };
                    if known.is_hidden(&source.path) {
                        blank = true;
                        continue;
                    }
                    let image = was.image_for(i, long_of(i, all)).or_else(|| small(i, source, long_of(i, all), blur));
                    images.extend(image.map(|image| (i.id, image)));
                }
                Face { items, images, blank_in: blank.then_some(library) }
            },
            move |this, face, cx| {
                this.boards.gallery.face_reading = false;
                let wanted = this.boards.gallery.face_time == this_time;
                let mut unused = had;
                if wanted {
                    unused.retain(|image| !face.images.values().any(|i| Arc::ptr_eq(i, image)));
                    this.boards.gallery.faces.insert(id, face);
                } else {
                    unused = face.images.into_values().filter(|i| !unused.iter().any(|h| Arc::ptr_eq(h, i))).collect();
                }
                drop_images(unused, cx);
                cx.notify();
            },
        );
    }
}

impl Rosier {
    /// Opens board `id` of the list, where the board is.
    pub(crate) fn open_listed(&mut self, id: i64, cx: &mut Context<Self>) {
        // One clicked takes the keys from the sidebar.
        self.browser.sidebar.give_keys_back();
        self.boards.have_board(&mut self.base);
        if let Some(why) = self.boards.shelf.unread {
            return self.boards.say(&mut self.base, why, cx);
        }
        self.boards.gallery.at = Some(At::Board(id));
        self.boards.open_board(&mut self.base, id, cx);
        self.bring_board(cx);
        cx.notify();
    }

    /// Makes a board from the list, and opens it.
    pub(crate) fn new_listed(&mut self, cx: &mut Context<Self>) {
        self.browser.sidebar.give_keys_back();
        // The first one is made as a board is looked for.
        let first = self.boards.shelf.list.is_empty();
        self.boards.have_board(&mut self.base);
        if let Some(why) = self.boards.shelf.unread {
            return self.boards.say(&mut self.base, why, cx);
        }
        if !first {
            self.boards.new_board(&mut self.base, cx);
        }
        self.boards.gallery.at = self.boards.desk.id.map(At::Board);
        self.bring_board(cx);
        cx.notify();
    }

    /// The keys of the list of boards, which has `cols` columns. Whether `key` is one.
    pub(crate) fn board_list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let mut all: Vec<At> = self.boards.shelf.listed().iter().map(|b| At::Board(b.id)).collect();
        all.push(At::New);
        let at = self.boards.gallery.at.and_then(|at| all.iter().position(|a| *a == at));
        if let ("enter", Some(at)) = (key, at) {
            match all[at] {
                At::Board(id) => self.open_listed(id, cx),
                At::New => self.new_listed(cx),
            }
            return true;
        }
        let Some(to) = crate::grid::step_in_tiles(key, at, self.boards.gallery.cols, all.len() - 1) else {
            return false;
        };
        self.boards.gallery.at = Some(all[to]);
        self.boards.gallery.at_moved = true;
        true
    }
}

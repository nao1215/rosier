//! The boards in the library's place, each as it is laid out.

use super::preview::{kept, largest, small};
use super::*;
use crate::board::{Item, Rect, around};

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
    pub(super) fn items_of(&self, id: i64) -> Option<&[Arc<Item>]> {
        let board = if self.id == Some(id) { Some(&self.board) } else { None };
        // One that is dragged lands first.
        board.or(self.kept.get(&id).map(|put| &put.board)).map(Board::settled)
    }

    /// The boards as they are listed. The order does not change as one is opened.
    pub(crate) fn listed(&self) -> Vec<Listed> {
        let mut all = self.list.clone();
        all.sort_by_key(|b| b.id);
        all
    }

    pub(crate) fn current_listed(&self) -> Option<i64> {
        self.id.filter(|_| self.window.is_some() || self.dock.is_some())
    }
}

impl Rosier {
    /// Reads which boards there are, for the number beside them in the sidebar. The board
    /// itself is read once it is opened.
    pub(crate) fn list_boards(&mut self) {
        if self.boards.loaded || self.boards.counted || self.private {
            return;
        }
        self.find_home();
        match db::open(&self.db_path).and_then(|conn| boards::list(&conn)) {
            Ok(list) => (self.boards.list, self.boards.counted) = (list, true),
            Err(e) => log::warn!("listing the boards: {e:#}"),
        }
    }

    /// Reads the pictures of the next board in the list that has none, or that changed.
    pub(crate) fn look_after_faces(&mut self, cx: &mut Context<Self>) {
        let b = &mut self.boards;
        let known: HashSet<i64> = b.list.iter().map(|b| b.id).collect();
        let gone: Vec<_> = b.faces.extract_if(|id, _| !known.contains(id)).flat_map(|(_, f)| f.images).collect();
        if b.face_reading {
            return drop_images(gone.into_iter().map(|(_, i)| i).collect(), cx);
        }
        let stale = |id: &i64| match (b.faces.get(id), b.items_of(*id)) {
            // What was hidden may be shown again.
            (Some(face), _) if face.blank_in.is_some_and(|list| list != b.library) => true,
            (None, _) => true,
            (Some(face), Some(items)) => !face.is_of(items),
            (Some(_), None) => false,
        };
        let next = b.listed().into_iter().map(|b| b.id).find(stale);
        drop_images(gone.into_iter().map(|(_, i)| i).collect(), cx);
        let Some(id) = next else { return };
        let b = &mut self.boards;
        b.face_reading = true;
        let (items, was) = (b.items_of(id).map(<[_]>::to_vec), b.faces.remove(&id).unwrap_or_default());
        let had: Vec<Arc<RenderImage>> = was.images.values().cloned().collect();
        // It goes on showing what it did.
        b.faces.insert(id, Face { items: was.items.clone(), images: was.images.clone(), blank_in: None });
        let (db_path, known, this_time) = (self.db_path.clone(), self.known(), self.boards.face_time);
        let (library, blur) = (self.boards.library, self.settings.blur());
        cx.spawn(async move |this, cx| {
            let face = cx.background_executor().spawn(async move {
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
            });
            let face = face.await;
            let _ = this.update(cx, |this, cx| {
                this.boards.face_reading = false;
                let wanted = this.boards.face_time == this_time;
                let mut unused = had;
                if wanted {
                    unused.retain(|image| !face.images.values().any(|i| Arc::ptr_eq(i, image)));
                    this.boards.faces.insert(id, face);
                } else {
                    unused = face.images.into_values().filter(|i| !unused.iter().any(|h| Arc::ptr_eq(h, i))).collect();
                }
                drop_images(unused, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets go of the pictures of the boards in the list, which is not on screen any more.
    pub(crate) fn drop_faces(&mut self, cx: &mut Context<Self>) {
        if self.boards.faces.is_empty() {
            return;
        }
        self.boards.face_time += 1;
        let images = self.boards.faces.drain().flat_map(|(_, f)| f.images.into_values()).collect();
        drop_images(images, cx);
    }

    /// Opens board `id` of the list, where the board is.
    pub(crate) fn open_listed(&mut self, id: i64, cx: &mut Context<Self>) {
        // One clicked takes the keys from the sidebar.
        self.side_cursor = None;
        self.have_board();
        if let Some(why) = self.boards.unread {
            return self.board_note(why, cx);
        }
        self.boards.at = Some(At::Board(id));
        self.show_board(id, cx);
        self.bring_board(cx);
        cx.notify();
    }

    /// Makes a board from the list, and opens it.
    pub(crate) fn new_listed(&mut self, cx: &mut Context<Self>) {
        self.side_cursor = None;
        // The first one is made as a board is looked for.
        let first = self.boards.list.is_empty();
        self.have_board();
        if let Some(why) = self.boards.unread {
            return self.board_note(why, cx);
        }
        if !first {
            self.new_board(cx);
        }
        self.boards.at = self.boards.id.map(At::Board);
        self.bring_board(cx);
        cx.notify();
    }

    /// The keys of the list of boards, which has `cols` columns. Whether `key` is one.
    pub(crate) fn board_list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let mut all: Vec<At> = self.boards.listed().iter().map(|b| At::Board(b.id)).collect();
        all.push(At::New);
        let at = self.boards.at.and_then(|at| all.iter().position(|a| *a == at));
        let last = all.len() - 1;
        let cols = self.boards.cols.max(1);
        let to = match (key, at) {
            ("enter", Some(at)) => {
                match all[at] {
                    At::Board(id) => self.open_listed(id, cx),
                    At::New => self.new_listed(cx),
                }
                return true;
            }
            ("right" | "l" | "left" | "h" | "down" | "j" | "up" | "k", None) => 0,
            ("right" | "l", Some(at)) => at + 1,
            ("left" | "h", Some(at)) => at.saturating_sub(1),
            ("down" | "j", Some(at)) => at + cols,
            ("up" | "k", Some(at)) => at.checked_sub(cols).unwrap_or(at),
            ("home", _) => 0,
            ("end", _) => last,
            _ => return false,
        };
        self.boards.at = Some(all[to.min(last)]);
        self.boards.at_moved = true;
        true
    }
}

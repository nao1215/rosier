//! The small pictures of the boards, in the menu of the board and in the list that has the
//! library's place (see `list`).

use super::pictures::read;
use super::{Arc, Context, Path, RenderImage, Rosier, Source, TINY, Tiny, boards, db, drop_images};
use crate::board::{Item, around};
use crate::jobs;

/// The items of board `id` as they are in the database.
pub(crate) fn kept(db_path: &Path, id: i64) -> Option<Vec<Arc<Item>>> {
    Some(boards::load(&db::open(db_path).ok()?, id).ok()??.items().to_vec())
}

/// The `n` largest pictures of `items`, each with its place among them.
pub(crate) fn largest(items: &[Arc<Item>], n: usize) -> Vec<(usize, &Arc<Item>)> {
    let mut all: Vec<_> = items.iter().enumerate().filter(|(_, i)| i.source.is_some()).collect();
    all.sort_by(|(_, a), (_, b)| (b.w * b.h).total_cmp(&(a.w * a.h)));
    all.truncate(n);
    all
}

/// The picture of `item` at `long`, blurred as the thumbnails are.
pub(crate) fn small(item: &Item, source: &Source, long: u32, blur: Option<u32>) -> Option<Arc<RenderImage>> {
    let image = read(source, item.stamp, long, item.turn).image?;
    match blur {
        Some(side) => crate::render_images::blurred(&image, side),
        None => Some(image),
    }
}

/// The largest of `items`, with where each lies in a square of 1 that holds the board.
fn tiny(items: &[Arc<Item>], blur: Option<u32>, hidden: impl Fn(&Source) -> bool) -> Option<Vec<Tiny>> {
    let (x, y, w, h) = around(items)?;
    let side = w.max(h).max(1.0);
    let (left, top) = (x - (side - w) / 2.0, y - (side - h) / 2.0);
    let mut largest = largest(items, TINY);
    // One over another as they lie.
    largest.sort_by_key(|(z, _)| *z);
    let one = |(_, i): (usize, &Arc<Item>)| {
        let source = i.source.clone()?;
        let at = ((i.x - left) / side, (i.y - top) / side, i.w / side, i.h / side);
        let image = (!hidden(&source)).then(|| small(i, &source, 64, blur)).flatten();
        Some(Tiny { source, at, image, gray: i.gray })
    };
    Some(largest.into_iter().filter_map(one).collect())
}

impl crate::boards::list::Gallery {
    /// Lets go of what the list of boards showed, and reads no more for it.
    pub(crate) fn drop_tiny(&mut self, cx: &mut Context<Rosier>) {
        if !std::mem::take(&mut self.lists) {
            return;
        }
        self.tinies += 1;
        let images = self.tiny.drain().flat_map(|(_, all)| all).filter_map(|t| t.image).collect();
        drop_images(images, cx);
    }
}

impl crate::boards::Boards {
    /// Has none of the small pictures as sharp, or as blurred, as they were.
    pub(crate) fn blur_boards(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        self.gallery.drop_faces(cx);
        if self.gallery.lists {
            self.read_tiny_boards(base, cx);
        }
    }

    /// Reads what the list of boards shows of each. What was read for it before is let
    /// go of.
    pub(crate) fn read_tiny_boards(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        self.gallery.drop_tiny(cx);
        if self.private() {
            return;
        }
        let of = |id: i64| self.items_of(id).map(<[_]>::to_vec);
        let boards: Vec<_> = self.shelf.list.iter().map(|b| (b.id, of(b.id))).collect();
        (self.gallery.tinies, self.gallery.lists) = (self.gallery.tinies + 1, true);
        let (db_path, this_time) = (base.saver.db_path().clone(), self.gallery.tinies);
        let (hidden, blur) = (base.lib.excluded().to_vec(), base.settings.blur());
        jobs::steps(cx, async move |this, cx| {
            for (id, items) in boards {
                let (db_path, hidden) = (db_path.clone(), hidden.clone());
                let read = cx.background_executor().spawn(async move {
                    tiny(&items.or_else(|| kept(&db_path, id))?, blur, |s| hidden.iter().any(|x| s.path.starts_with(x)))
                });
                let Some(read) = read.await else { continue };
                let goes_on = this.update(cx, |this, cx| {
                    let wanted = this.boards.gallery.tinies == this_time && this.boards.stand.is_open();
                    if wanted {
                        this.boards.gallery.tiny.insert(id, read);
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
        });
    }
}

//! Reads the pictures on the board, and looks after their files.

use super::collect::Incoming;
use super::*;

/// How many pictures of a board are read at once.
const READS: usize = 4;
/// How many pictures out of view are kept, which is up to 64 MiB of them.
const OUT_OF_VIEW: usize = 256;

/// The longest side a picture out of view is kept at.
pub(super) const SMALL: u32 = 256;

/// The file at `path` as it is now, or None when there is none.
pub(super) fn stamp_now(path: &Path) -> Option<Stamp> {
    let md = std::fs::metadata(path).ok()?;
    media::entry(path.to_path_buf(), || Some(md)).map(|e| stamp_of(&e))
}

pub(super) fn same_stamp(a: Stamp, b: Stamp) -> bool {
    let version = |(size, mtime, mtime_ns): Stamp| media::Version { size, mtime, mtime_ns };
    version(a).same_as(version(b))
}

/// What a read of a picture came to.
pub(super) struct Read {
    pub(super) image: Option<Arc<RenderImage>>,
    shows: Shows,
    seen: Option<Stamp>,
    pages: usize,
}

pub(super) fn read(source: &Source, stamp: Option<Stamp>, long: u32, turn: u8) -> Read {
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
    let Some((e, pages)) = entry_of(source, file) else { return nothing(Shows::Broken) };
    let (image, has) = loop {
        let has = super::viewer_turn(&e);
        let image = if e.kind == Kind::Video {
            thumb::make_kept(&e, 512 | thumb::WHOLE, false).ok().and_then(crate::render_images::to_render_image)
        } else {
            thumb::decode_first(&e, long).ok().and_then(|d| render_shown(d, long))
        };
        // Turned in the viewer meanwhile, it may have either turn.
        if super::viewer_turn(&e) == has {
            break (image, has);
        }
    };
    let by = crate::turn::between(has, turn);
    let image = image.and_then(|i| if by == 0 { Some(i) } else { crate::render_images::turned(&i, by) });
    let shows = if image.is_some() { Shows::Picture } else { Shows::Broken };
    Read { image, shows, seen, pages }
}

/// The largest of `items`, with where each lies in a square of 1 that holds the board.
pub(super) fn tiny(items: Vec<Arc<crate::board::Item>>, hidden: impl Fn(&Source) -> bool) -> Option<Vec<Tiny>> {
    let all = Board::with(items, crate::board::View::default(), false);
    let (x, y, w, h) = all.bounds(None)?;
    let side = w.max(h).max(1.0);
    let (left, top) = (x - (side - w) / 2.0, y - (side - h) / 2.0);
    let mut largest: Vec<_> = all.items().iter().enumerate().filter(|(_, i)| i.source.is_some()).collect();
    largest.sort_by(|(_, a), (_, b)| (b.w * b.h).total_cmp(&(a.w * a.h)));
    largest.truncate(TINY);
    // One over another as they lie.
    largest.sort_by_key(|(z, _)| *z);
    let one = |(_, i): (usize, &Arc<crate::board::Item>)| {
        let source = i.source.clone()?;
        let at = ((i.x - left) / side, (i.y - top) / side, i.w / side, i.h / side);
        let image = (!hidden(&source)).then(|| read(&source, i.stamp, 64, i.turn).image).flatten();
        Some(Tiny { source, at, image, gray: i.gray })
    };
    Some(largest.into_iter().filter_map(one).collect())
}

impl Rosier {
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
        (self.boards.tinies, self.boards.lists) = (self.boards.tinies + 1, true);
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

    /// Lets go of what the list of boards showed, and reads no more for it.
    pub(crate) fn drop_tiny_boards(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.boards.lists) {
            return;
        }
        self.boards.tinies += 1;
        let images = self.boards.tiny.drain().flat_map(|(_, all)| all).filter_map(|t| t.image).collect();
        drop_images(images, cx);
    }

    /// Has picture `id` of the board that had `turn` show the file at `path` in place
    /// of its own.
    pub(crate) fn board_file_found(&mut self, (id, turn): (u64, u64), path: &Path, cx: &mut Context<Self>) {
        let Some(was) = self.boards.board.item(id).and_then(|i| i.source.clone()) else { return };
        let source = Source { path: media::canonical_or_original(path), page: was.page };
        // One from elsewhere is kept as a new one is.
        let own = self.boards.folder().filter(|_| !self.may_go_on_board(&source.path));
        if !self.boards.private() && self.in_private_source(&source.path) {
            return self.board_note("board.only-private", cx);
        }
        // The board waits for it, also with its window closed.
        self.boards.measuring += 1;
        cx.spawn(async move |this, cx| {
            let is_book = media::kind_of(&source.path) == Some(Kind::Book);
            let fits = is_book == source.page.is_some();
            let found = cx.background_executor().spawn(async move {
                let of = if own.is_some() { Incoming::File(source) } else { Incoming::There(source) };
                fits.then(|| of.measured(own.as_deref(), &Default::default())).flatten()
            });
            let found = found.await;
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
        self.boards.blank = {
            let of = |i: &crate::board::Item| i.source.as_ref().is_some_and(|s| self.hidden_on_board(s));
            self.boards.board.items().iter().filter(|i| of(i)).map(|i| i.id).collect()
        };
        let b = &mut self.boards;
        let mut far = Vec::new();
        let view = b.board.view;
        let mut wanted: Vec<(f32, u64, u32, u8)> = Vec::new();
        for i in b.board.items() {
            let Some(source) = &i.source else { continue };
            if b.blank.contains(&i.id) {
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
                let differs = |a: u32, b: u32| a.abs_diff(b) * 5 > b;
                if let Some(v) = p.video.as_ref().filter(|_| differs(now.0, p.width)) {
                    let (w, h) = crate::turn::size(now, i.turn);
                    v.set_target(w, h);
                    p.width = now.0;
                }
            }
            let near = |at: f32, long: f32, room: f32| at < room * 1.5 && at + long > -room * 0.5;
            let in_view = looked_at || near(x, w, size.0) && near(y, h, size.1);
            let p = b.pictures.entry(i.id).or_insert_with(|| Picture::new((source.clone(), i.stamp)));
            if p.of.0 != *source || p.of.1 != i.stamp {
                // The page before stays until the one turned to is read.
                let page = p.of.0.path == source.path && p.of.1 == i.stamp;
                let (last, pages, turn) = (p.image.take(), p.pages, p.turn);
                *p = Picture::new((source.clone(), i.stamp));
                if page {
                    (p.image, p.pages, p.turn) = (last, pages, turn);
                } else {
                    let_go.extend(last);
                }
            }
            // A video has one still, whatever the size.
            let still = source.is_video();
            let drawn = if looked_at { size.0.max(size.1) } else { w.max(h) } * scale;
            let long =
                if in_view && !still { (drawn.max(1.0) as u32).next_power_of_two().clamp(SMALL, 8192) } else { SMALL };
            if p.reading.is_some() {
                continue;
            }
            let (dx, dy) = (x + w / 2.0 - size.0 / 2.0, y + h / 2.0 - size.1 / 2.0);
            // One that plays has its still for when it ends.
            if !in_view && !b.plays.iter().any(|p| p.id == i.id) {
                far.push((dx * dx + dy * dy, i.id));
            }
            if !in_view && p.long > 2 * SMALL {
                let_go.extend(p.image.take());
                (p.long, p.shows) = (0, Shows::Nothing);
            }
            let settled = matches!(p.shows, Shows::Missing | Shows::Another | Shows::Broken);
            let much_larger = in_view && p.long >= 4 * long;
            if !settled && (p.long < long || much_larger) {
                let first = if looked_at { -1.0 } else { dx * dx + dy * dy };
                // One with nothing to show yet comes before one to sharpen, and that
                // before one to make smaller.
                let after = if much_larger { 1e15 } else { 1e12 };
                wanted.push((first + if p.image.is_some() { after } else { 0.0 }, i.id, long, i.turn));
            }
        }
        // Of those out of view only the nearest are kept, as a board can have thousands.
        if far.len() > OUT_OF_VIEW {
            far.select_nth_unstable_by(OUT_OF_VIEW, |a, b| a.0.total_cmp(&b.0));
            let too_far: HashSet<u64> = far.drain(OUT_OF_VIEW..).map(|(_, id)| id).collect();
            wanted.retain(|w| !too_far.contains(&w.1));
            let shown = |(id, p): &(&u64, &mut Picture)| p.image.is_some() && too_far.contains(id);
            for (_, p) in b.pictures.iter_mut().filter(shown) {
                let_go.extend(p.image.take());
                (p.long, p.shows) = (0, Shows::Nothing);
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let free = READS.saturating_sub(b.reading);
        for (_, id, long, turn) in wanted.into_iter().take(free) {
            let Some(p) = b.pictures.get_mut(&id) else { continue };
            b.reads += 1;
            b.reading += 1;
            let (this_one, (source, stamp)) = (b.reads, p.of.clone());
            p.reading = Some(this_one);
            cx.spawn(async move |this, cx| {
                let done = cx.background_executor().spawn(async move { read(&source, stamp, long, turn) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.boards.reading -= 1;
                    // For the next to be read.
                    cx.notify();
                    let for_it = |p: &&mut Picture| p.reading == Some(this_one);
                    let Some(p) = this.boards.pictures.get_mut(&id).filter(for_it) else { return };
                    let old = std::mem::replace(&mut p.image, done.image);
                    (p.long, p.shows, p.seen, p.reading, p.read) = (long, done.shows, done.seen, None, this_one);
                    (p.pages, p.turn) = (done.pages, turn);
                    let plays = done.shows == Shows::Picture;
                    // A page turned to has a shape of its own.
                    let shape = p.image.as_ref().filter(|_| p.of.0.page.is_some()).map(|i| i.size(0));
                    drop_images(old.into_iter().collect(), cx);
                    if let Some(s) = shape {
                        let pixels = (i32::from(s.width).max(1) as u32, i32::from(s.height).max(1) as u32);
                        // As they are in the file.
                        let pixels = crate::turn::size(pixels, turn);
                        this.on_board(|b| b.board.shape_as(id, pixels), cx);
                    }
                    if !plays {
                        this.end_board_plays(|p| p.id == id, cx);
                    }
                });
            })
            .detach();
        }
        drop_images(let_go, cx);
        self.turn_images(cx);
    }

    /// Turns the images of items that were turned since, those of videos too. A large one
    /// takes a moment, in which the old one shows, and reading the file again would take
    /// longer.
    fn turn_images(&mut self, cx: &mut Context<Self>) {
        let b = &self.boards;
        let mut old = Vec::new();
        for i in b.board.items() {
            let picture = b.pictures.get(&i.id).map(|p| (p.image.as_ref(), p.turn));
            let play = b.plays.iter().find(|p| p.id == i.id).map(|p| (p.frame.as_ref(), p.turn));
            for (image, has) in [picture, play].into_iter().flatten() {
                if let Some(image) = image.filter(|image| has != i.turn && !b.turning.contains(&image.id)) {
                    old.push((i.id, image.clone(), has, i.turn));
                }
            }
        }
        for (id, image, has, to) in old {
            let of = image.id;
            self.boards.turning.insert(of);
            cx.spawn(async move |this, cx| {
                let by = crate::turn::between(has, to);
                let work = async move { crate::render_images::turned(&image, by) };
                let new = cx.background_executor().spawn(work).await;
                let _ = this.update(cx, |this, cx| {
                    let b = &mut this.boards;
                    b.turning.remove(&of);
                    cx.notify();
                    let is_it = |i: &Option<Arc<RenderImage>>| i.as_ref().is_some_and(|i| i.id == of);
                    let Some(new) = new else { return };
                    // Another came in its place meanwhile, as when it was read larger.
                    let slot = if let Some(p) = b.pictures.get_mut(&id).filter(|p| is_it(&p.image)) {
                        p.turn = to;
                        &mut p.image
                    } else if let Some(p) = b.plays.iter_mut().find(|p| p.id == id && is_it(&p.frame)) {
                        p.turn = to;
                        &mut p.frame
                    } else {
                        return drop_images(vec![new], cx);
                    };
                    crate::render_images::swap_image(slot, new, cx);
                });
            })
            .detach();
        }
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
}

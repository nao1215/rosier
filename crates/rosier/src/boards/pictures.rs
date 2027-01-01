//! Reads the pictures on the board, and looks after their files.

use super::collect::Incoming;
use super::*;
use crate::app::Rosier;
use crate::home::Home;
use crate::ingest::Ingest;
use crate::library::Library;
use crate::record::Record;
use crate::render_images::Drawable;

/// What is being read for the boards.
#[derive(Default)]
pub(crate) struct Work {
    /// How many files are being read, for any board.
    pub(in crate::boards) reading: usize,
    /// Numbers the reads.
    pub(in crate::boards) reads: u64,
    /// The images that are being turned.
    pub(in crate::boards) turning: HashSet<gpui::ImageId>,
    /// How many times files are being looked at, to be put on a board.
    pub(in crate::boards) measuring: usize,
    /// What is being read for a board, to be put there as far as it came when rosier ends.
    pub(in crate::boards) coming: Vec<Arc<Coming>>,
}

/// How many pictures of a board are read at once.
const READS: usize = 4;
/// How many pictures out of view are kept, which is up to 64 MiB of them.
const OUT_OF_VIEW: usize = 256;

/// The longest side a picture out of view is kept at.
pub(crate) const SMALL: u32 = 256;

/// The file at `path` as it is now, or None when there is none.
pub(crate) fn stamp_now(path: &Path) -> Option<Stamp> {
    let md = std::fs::metadata(path).ok()?;
    media::entry(path.to_path_buf(), || Some(md)).map(|e| stamp_of(&e))
}

pub(crate) fn same_stamp(a: Stamp, b: Stamp) -> bool {
    let version = |(size, mtime, mtime_ns): Stamp| media::Version { size, mtime, mtime_ns };
    version(a).same_as(version(b))
}

/// What a read of a picture came to.
pub(crate) struct Read {
    pub(crate) image: Option<Drawable>,
    shows: Shows,
    seen: Option<Stamp>,
    pages: usize,
    rtl: Option<bool>,
}

pub(crate) fn read(source: &Source, stamp: Option<Stamp>, long: u32, turn: u8) -> Read {
    let Ok(md) = std::fs::metadata(&source.path) else {
        return Read { image: None, shows: Shows::Missing, seen: None, pages: 0, rtl: None };
    };
    let file = media::entry(source.path.clone(), || Some(md));
    let seen = file.as_ref().map(stamp_of);
    let nothing = |shows| Read { image: None, shows, seen, pages: 0, rtl: None };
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
            rosier_media::picture::decode_first(&e, long).ok().and_then(|d| crate::render_images::render_shown(d, long))
        };
        // Turned in the viewer meanwhile, it may have either turn.
        if super::viewer_turn(&e) == has {
            break (image, has);
        }
    };
    let by = rosier_media::turn::between(has, turn);
    let image = image.and_then(|i| if by == 0 { Some(i) } else { crate::render_images::turned(&i, by) });
    let shows = if image.is_some() { Shows::Picture } else { Shows::Broken };
    let says = || rosier_media::book::says(&source.path, rosier_media::book::comic_info(&source.path, None).as_ref());
    let rtl = (pages > 1).then(says).and_then(|says| says.rtl);
    Read { image, shows, seen, pages, rtl }
}

impl Boards {
    /// Lets go of the pictures read. They are read again when the board shows.
    pub(crate) fn drop_board_pictures(&mut self, cx: &mut Context<Rosier>) {
        self.plays.end(|_| true, cx);
        self.desk.pictures.clear();
    }
}

impl Boards {
    /// Turns the images of items that were turned since, those of videos too. A large one
    /// takes a moment, in which the old one shows, and reading the file again would take
    /// longer.
    fn turn_images(&mut self, cx: &mut Context<Rosier>) {
        let b = &*self;
        let mut old = Vec::new();
        for i in b.desk.board.items() {
            let picture = b.desk.pictures.get(&i.id).map(|p| (p.image.as_ref(), p.turn));
            let play = b.plays.all.iter().find(|p| p.id == i.id).map(|p| (p.frame.as_ref(), p.turn));
            for (image, has) in [picture, play].into_iter().flatten() {
                if let Some(image) = image.filter(|image| has != i.turn && !b.work.turning.contains(&image.id)) {
                    old.push((i.id, image.clone(), has, i.turn));
                }
            }
        }
        for (id, image, has, to) in old {
            let of = image.id;
            self.work.turning.insert(of);
            let by = rosier_media::turn::between(has, to);
            let work = async move { crate::render_images::turned(&image, by) };
            jobs::run(cx, work, move |this, new, cx| {
                let b = &mut this.boards;
                b.work.turning.remove(&of);
                cx.notify();
                let is_it = |i: &Option<Drawable>| i.as_ref().is_some_and(|i| i.id == of);
                let Some(new) = new else { return };
                // Another came in its place meanwhile, as when it was read larger.
                let slot = if let Some(p) = b.desk.pictures.get_mut(&id).filter(|p| is_it(&p.image)) {
                    p.turn = to;
                    &mut p.image
                } else if let Some(p) = b.plays.all.iter_mut().find(|p| p.id == id && is_it(&p.frame)) {
                    p.turn = to;
                    &mut p.frame
                } else {
                    return;
                };
                *slot = Some(new);
            });
        }
    }
}

impl crate::boards::Boards {
    /// Reads the pictures of the board that are in `view` of a window of `size`, as
    /// large as they are drawn at `scale`, the nearest to its middle first. Those out
    /// of view are kept small, and so are those that were looked at closer.
    pub(crate) fn read_board_pictures(
        &mut self,
        lib: &Library,
        ingest: &Ingest,
        size: (f32, f32),
        scale: f32,
        cx: &mut Context<Rosier>,
    ) {
        // A video whose picture went, was hidden or is another file now plays no more.
        let of = |p: &Play| self.desk.board.item(p.id).and_then(|i| i.source.as_ref()) == Some(&p.source);
        let gone: Vec<u64> = self
            .plays
            .all
            .iter()
            .filter(|p| !of(p) || !self.can_look_at(lib, ingest, p.id))
            .map(|p| p.number)
            .collect();
        if !gone.is_empty() {
            self.plays.end(|p| gone.contains(&p.number), cx);
        }
        self.desk.blank = {
            let of = |i: &crate::board::Item| i.source.as_ref().is_some_and(|s| self.hidden_on_board(lib, ingest, s));
            self.desk.board.items().iter().filter(|i| of(i)).map(|i| i.id).collect()
        };
        let b = &mut *self;
        let mut far = Vec::new();
        let view = b.desk.board.view;
        let mut wanted: Vec<(f32, u64, u32, u8)> = Vec::new();
        for i in b.desk.board.items() {
            let Some(source) = &i.source else { continue };
            if b.desk.blank.contains(&i.id) {
                b.desk.pictures.remove(&i.id);
                continue;
            }
            let (x, y, w, h) = view.on_screen((i.x, i.y, i.w, i.h));
            let looked_at = b.desk.looking == Some(i.id);
            if let Some(p) = b.plays.all.iter_mut().find(|p| p.id == i.id) {
                let by = if looked_at { (size.0 / w).min(size.1 / h) } else { 1.0 } * scale;
                let of = |n: f32| (n * by).clamp(64.0, 3840.0) as u32;
                let now = (of(w), of(h));
                // Not at every step of a zoom.
                let differs = |a: u32, b: u32| a.abs_diff(b) * 5 > b;
                if let Some(v) = p.video.as_ref().filter(|_| differs(now.0, p.width)) {
                    let (w, h) = rosier_media::turn::size(now, i.turn);
                    v.set_target(w, h);
                    p.width = now.0;
                }
            }
            let near = |at: f32, long: f32, room: f32| at < room * 1.5 && at + long > -room * 0.5;
            let in_view = looked_at || near(x, w, size.0) && near(y, h, size.1);
            let p = b.desk.pictures.entry(i.id).or_insert_with(|| Picture::new((source.clone(), i.stamp)));
            if p.of.0 != *source || p.of.1 != i.stamp {
                // The page before stays until the one turned to is read.
                let page = p.of.0.path == source.path && p.of.1 == i.stamp;
                let (last, pages, turn, rtl) = (p.image.take(), p.pages, p.turn, p.rtl);
                *p = Picture::new((source.clone(), i.stamp));
                if page {
                    (p.image, p.pages, p.turn, p.rtl) = (last, pages, turn, rtl);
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
            if !in_view && !b.plays.all.iter().any(|p| p.id == i.id) {
                far.push((dx * dx + dy * dy, i.id));
            }
            if !in_view && p.long > 2 * SMALL {
                p.image = None;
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
            for (_, p) in b.desk.pictures.iter_mut().filter(shown) {
                p.image = None;
                (p.long, p.shows) = (0, Shows::Nothing);
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let free = READS.saturating_sub(b.work.reading);
        for (_, id, long, turn) in wanted.into_iter().take(free) {
            let Some(p) = b.desk.pictures.get_mut(&id) else { continue };
            b.work.reads += 1;
            b.work.reading += 1;
            let (this_one, (source, stamp)) = (b.work.reads, p.of.clone());
            p.reading = Some(this_one);
            jobs::run(cx, async move { read(&source, stamp, long, turn) }, move |this, done, cx| {
                this.boards.work.reading -= 1;
                // For the next to be read.
                cx.notify();
                let for_it = |p: &&mut Picture| p.reading == Some(this_one);
                let Some(p) = this.boards.desk.pictures.get_mut(&id).filter(for_it) else { return };
                // The page it was, which the user may have turned since.
                let of = p.of.clone();
                p.image = done.image;
                (p.long, p.shows, p.seen, p.reading, p.read) = (long, done.shows, done.seen, None, this_one);
                (p.pages, p.rtl, p.turn) = (done.pages, done.rtl, turn);
                let plays = done.shows == Shows::Picture;
                // A page turned to has a shape of its own.
                let shape = p.image.as_ref().filter(|_| p.of.0.page.is_some()).map(|i| i.size(0));
                if let Some(s) = shape {
                    let pixels = (i32::from(s.width).max(1) as u32, i32::from(s.height).max(1) as u32);
                    // As they are in the file.
                    let pixels = rosier_media::turn::size(pixels, turn);
                    this.boards.change(
                        &mut this.base.ingest,
                        &this.base.record,
                        |b| b.desk.board.shape_as(id, &of, pixels),
                        cx,
                    );
                }
                if !plays {
                    this.boards.plays.end(|p| p.id == id, cx);
                }
            });
        }
        self.turn_images(cx);
    }

    /// Looks for what changed outside while the board shows. Files go, come back and
    /// are written over.
    pub(crate) fn look_after_board(&mut self, record: &Record, home: &Home, cx: &mut Context<Rosier>) {
        if self.shelf.unread.is_some() {
            self.have_board(record, home);
            if self.shelf.unread.is_none() {
                self.board_changed(cx);
            }
        }
        // A drive that does not answer holds up the board on it alone.
        let turn = self.desk.turn;
        if !self.stand.is_open() || self.desk.looking_after == Some(turn) {
            return;
        }
        self.desk.looking_after = Some(turn);
        let settled = self.desk.pictures.iter().filter(|(_, p)| p.reading.is_none() && p.shows != Shows::Nothing);
        let files: Vec<(u64, u64, Source)> = settled.map(|(id, p)| (*id, p.read, p.of.0.clone())).collect();
        let look = move || files.into_iter().map(|(id, read, s)| (id, read, stamp_now(&s.path))).collect::<Vec<_>>();
        jobs::run(cx, async move { look() }, move |this, files, cx| {
            this.boards.desk.looking_after.take_if(|t| *t == turn);
            if this.boards.desk.turn != turn {
                return;
            }
            let mut others = Vec::new();
            for (id, read, now) in files {
                let Some(p) = this.boards.desk.pictures.get_mut(&id) else { continue };
                // Read again since, that knows better.
                if p.read != read || p.reading.is_some() || p.seen == now {
                    continue;
                }
                others.push(id);
                if now.is_none() {
                    p.image = None;
                    (p.shows, p.seen) = (Shows::Missing, None);
                } else {
                    // What it showed stays until the file is read.
                    (p.long, p.shows) = (0, Shows::Nothing);
                }
                cx.notify();
            }
            // A video plays on from a file that is not there under its name any more.
            if !others.is_empty() {
                this.boards.plays.end(|p| others.contains(&p.id), cx);
            }
        });
    }
}

impl crate::boards::Boards {
    /// Has picture `id` of the board that had `turn` show the file at `path` in place
    /// of its own.
    pub(crate) fn file_found(
        &mut self,
        lib: &Library,
        ingest: &mut Ingest,
        record: &Record,
        (id, turn): (u64, u64),
        path: &Path,
        cx: &mut Context<Rosier>,
    ) {
        // Another board is up since the file was asked for, whose picture may have the number.
        if self.desk.turn != turn {
            return;
        }
        let Some(was) = self.desk.board.item(id).and_then(|i| i.source.clone()) else { return };
        let source = Source { path: media::canonical_or_original(path), page: was.page };
        // One from elsewhere is kept as a new one is.
        let own = self.folder().filter(|_| !self.may_go_on_board(lib, &source.path));
        if !self.private() && record.private().in_private_source(lib, &source.path) {
            return self.say(ingest, "board.only-private", cx);
        }
        // The board waits for it, also with its window closed.
        self.work.measuring += 1;
        let latest = self.desk.relinks.entry(id).or_default();
        *latest += 1;
        let this_one = *latest;
        let gate = crate::probe::gate("board file");
        let is_book = media::kind_of(&source.path) == Some(Kind::Book);
        let fits = is_book == source.page.is_some();
        jobs::run(
            cx,
            gate.hold(async move {
                let of = if own.is_some() { Incoming::File(source) } else { Incoming::There(source) };
                fits.then(|| of.measured(own.as_deref(), &Default::default())).flatten()
            }),
            move |this, found, cx| {
                this.boards.work.measuring -= 1;
                // Another file was found for it meanwhile, or chosen and is still read.
                let now = this.boards.desk.board.item(id).and_then(|i| i.source.as_ref());
                let latest = this.boards.desk.relinks.get(&id) == Some(&this_one);
                if this.boards.desk.turn != turn || now != Some(&was) || !latest {
                    return;
                }
                let Some(found) = found else { return this.boards.say(&mut this.base.ingest, "board.unreadable", cx) };
                if this.boards.desk.board.find(&found.source).is_some_and(|k| k != id) {
                    return this.boards.say(&mut this.base.ingest, "board.there", cx);
                }
                this.boards.change(&mut this.base.ingest, &this.base.record, |b| b.desk.board.relink(id, found), cx);
                // Read anew also when it is what was there before.
                if let Some(p) = this.boards.desk.pictures.get_mut(&id) {
                    (p.long, p.shows) = (0, Shows::Nothing);
                }
            },
        );
    }
}

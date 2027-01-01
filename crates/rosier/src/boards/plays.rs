//! Videos and books on the board, which play and are turned where they lie.

use super::{Boards, Context, Shows, Source, jobs};
use crate::app::Rosier;
use crate::ingest::Ingest;
use crate::library::Library;
use crate::navigation::Navigation;
use crate::prefs::Settings;
use crate::record::Record;
use crate::render_images::Drawable;

/// The videos that play on the board.
#[derive(Default)]
pub(crate) struct BoardPlays {
    /// The videos that play.
    pub(in crate::boards) all: Vec<Play>,
    /// The videos rest while the viewer is where the board beside the library was.
    pub(in crate::boards) resting: bool,
}

/// A video that plays on the board.
pub(crate) struct Play {
    pub(crate) id: u64,
    /// Tells it from an earlier one of the same picture.
    pub(crate) number: u64,
    pub(crate) source: Source,
    pub(crate) video: Option<rosier_media::video::Video>,
    pub(crate) frame: Option<Drawable>,
    pub(crate) paused: bool,
    pub(crate) muted: bool,
    /// The turn of the frame (see `Picture`).
    pub(crate) turn: u8,
    /// How wide its frames are made.
    pub(crate) width: u32,
}

/// How many videos play on the board at once.
const PLAYS: usize = 4;

impl crate::boards::plays::BoardPlays {
    /// Whether a video plays on the board now.
    pub(crate) fn any(&self) -> bool {
        !self.resting && self.all.iter().any(|play| !play.paused && play.frame.is_some())
    }
}

impl Boards {
    /// Whether item `i` is a video that could be read.
    pub(crate) fn is_video_on_board(&self, i: &crate::board::Item) -> bool {
        let shows = self.desk.pictures.get(&i.id).is_some_and(|p| p.shows == Shows::Picture);
        shows && i.source.as_ref().is_some_and(Source::is_video)
    }
}

impl crate::boards::plays::BoardPlays {
    pub(crate) fn of(&self, id: u64) -> Option<&Play> {
        self.all.iter().find(|play| play.id == id)
    }

    /// Turns the sound of the video that is item `id` on or off. One is heard at a time.
    pub(crate) fn toggle_sound(&mut self, id: u64, cx: &mut Context<Rosier>) {
        for play in &mut self.all {
            play.muted = play.id != id || !play.muted;
            if let Some(v) = &play.video {
                v.set_muted(play.muted);
            }
        }
        cx.notify();
    }

    pub(crate) fn end(&mut self, ends: impl Fn(&Play) -> bool, cx: &mut Context<Rosier>) {
        let shown = |all: &[Play]| all.iter().filter(|p| p.frame.is_some()).count();
        let had = shown(&self.all);
        self.all.retain(|p| !ends(p));
        if shown(&self.all) != had {
            cx.notify();
        }
    }
}

impl crate::boards::Boards {
    /// The page that item `id` shows of its book, how many it has, and whether it is read
    /// to the left. None when it is no book, or not read yet.
    pub(crate) fn board_book(&self, lib: &Library, settings: &Settings, id: u64) -> Option<(usize, usize, bool)> {
        let source = self.desk.board.item(id)?.source.as_ref()?;
        let read = self.desk.pictures.get(&id)?;
        let (page, pages) = (source.page?, read.pages);
        let layout = lib.kept.layout_of(&source.path);
        let rtl = layout.map_or(read.rtl.unwrap_or(settings.first_book.rtl), |l| l.rtl);
        (pages > 1).then_some((page, pages, rtl))
    }
}

impl crate::boards::Boards {
    /// Whether item `id` is a video that can play there now.
    pub(crate) fn plays_on_board(&self, lib: &Library, ingest: &Ingest, id: u64) -> bool {
        self.desk.board.item(id).is_some_and(|i| self.is_video_on_board(i)) && self.can_look_at(lib, ingest, id)
    }

    /// Plays the video that is item `id`, muted at first, or pauses it. With too many
    /// playing the one started first stops.
    pub(crate) fn play_on_board(&mut self, lib: &Library, ingest: &Ingest, id: u64, cx: &mut Context<Rosier>) {
        if let Some(play) = self.plays.all.iter_mut().find(|play| play.id == id) {
            play.paused = !play.paused;
            if let Some(v) = &play.video {
                v.set_paused(play.paused);
            }
            return cx.notify();
        }
        let Some(source) = self.desk.board.item(id).and_then(|i| i.source.clone()) else { return };
        if !self.plays_on_board(lib, ingest, id) {
            return;
        }
        self.work.reads += 1;
        let (number, path) = (self.work.reads, source.path.clone());
        let new = Play { id, number, source, video: None, frame: None, paused: false, muted: true, turn: 0, width: 0 };
        self.plays.all.push(new);
        let many = self.plays.all.len().saturating_sub(PLAYS);
        let old: Vec<u64> = self.plays.all[..many].iter().map(|p| p.number).collect();
        self.plays.end(|p| old.contains(&p.number), cx);
        jobs::steps(cx, async move |this, cx| {
            // libmpv takes a while to start, which would hold up the window.
            let start = move || rosier_media::video::Video::start(&path, true, true, 100.0, 1.0, 0.0);
            let started = cx.background_executor().spawn(async move { start() }).await;
            let of = |this: &mut Rosier| this.boards.plays.all.iter().position(|p| p.number == number);
            let Ok((video, rx)) = started else {
                let _ = this.update(cx, |this, cx| this.boards.plays.end(|p| p.number == number, cx));
                return;
            };
            video.want_glass(false);
            let kept = this.update(cx, |this, cx| {
                let Some(at) = of(this) else { return false };
                let play = &mut this.boards.plays.all[at];
                video.set_paused(play.paused || this.boards.plays.resting);
                video.set_muted(play.muted);
                play.video = Some(video);
                cx.notify();
                true
            });
            if !kept.unwrap_or(false) {
                return;
            }
            while let Ok(msg) = rx.recv().await {
                // A large frame takes a moment to turn, which would hold up the window.
                let turn =
                    this.read_with(cx, |this, _| this.boards.desk.board.item(id).map_or(0, |i| i.turn)).unwrap_or(0);
                let msg = match msg {
                    rosier_media::video::Msg::Frame { image, .. } => {
                        let work = async move {
                            crate::render_images::to_render_image(rosier_media::turn::apply(image, turn))
                        };
                        Some(if turn == 0 { work.await } else { cx.background_executor().spawn(work).await })
                    }
                    rosier_media::video::Msg::Ended | rosier_media::video::Msg::Failed => None,
                };
                let goes_on = this.update(cx, |this, cx| {
                    let Some(at) = of(this) else { return false };
                    match msg {
                        Some(image) => {
                            if let Some(image) = image {
                                this.boards.plays.all[at].turn = turn;
                                this.boards.plays.all[at].frame = Some(image);
                            }
                            cx.notify();
                            true
                        }
                        None => {
                            this.boards.plays.end(|p| p.number == number, cx);
                            false
                        }
                    }
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        });
        cx.notify();
    }

    /// Has the videos of the board rest while the viewer covers it, and go on after.
    pub(crate) fn rest_board_plays(&mut self, nav: &Navigation) {
        let rests = nav.in_player() && self.stand.dock.is_some();
        if std::mem::replace(&mut self.plays.resting, rests) != rests {
            for play in &self.plays.all {
                if let Some(v) = &play.video {
                    v.set_paused(play.paused || rests);
                }
            }
        }
    }
}

impl crate::boards::Boards {
    /// Turns the book that is item `id` to the next page or the one before, past those that
    /// lie on the board already.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn turn_page(
        &mut self,
        lib: &Library,
        settings: &Settings,
        ingest: &mut Ingest,
        record: &Record,
        id: u64,
        on: bool,
        cx: &mut Context<Rosier>,
    ) {
        let Some((page, pages, _)) = self.board_book(lib, settings, id) else { return };
        let after: Vec<usize> = if on { (page + 1..pages).collect() } else { (0..page).rev().collect() };
        self.change(ingest, record, |b| after.into_iter().any(|page| b.desk.board.turn_to(id, page)), cx);
    }
}

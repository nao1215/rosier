//! The controls over the panes. This says when they show, what is held or
//! rested on in them, and what they set.

use std::time::{Duration, Instant};

use gpui::Context;

use super::Viewer;
use super::work::run_for;
use crate::app::{Rosier, controls_idle};
use crate::entries::EntryIx;
use crate::features::{On, SeekFrames};
use crate::i18n;
use crate::jobs;
use crate::render_images::to_render_image;
use crate::viewer::jobs_on_a_pane::Film;

/// How long after a slider is let go a move still counts as part of its
/// drag. Windows can hand over the last moves after the button came up.
const DRAG_TAIL: Duration = Duration::from_millis(150);

/// A slider, or a mark dragged like one. Those of a pane carry its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slider {
    Seek(usize),
    /// An end of the A-B loop, B when the second is true.
    Mark(usize, bool),
    Volume(usize),
    /// The frames of an animation.
    Frames(usize),
    TileSize,
    FilmstripSize,
    MagnifierSize,
    Blur,
}

impl Slider {
    /// The id of its element.
    pub(crate) fn name(self) -> gpui::SharedString {
        match self {
            Self::Seek(ix) => format!("seek-{ix}").into(),
            Self::Mark(ix, end) => format!("ab-{}-{ix}", if end { "b" } else { "a" }).into(),
            Self::Volume(ix) => format!("vol-{ix}").into(),
            Self::Frames(ix) => format!("frames-{ix}").into(),
            Self::TileSize => "tile-size".into(),
            Self::FilmstripSize => "filmstrip-size".into(),
            Self::MagnifierSize => "magnifier-size".into(),
            Self::Blur => "blur-strength".into(),
        }
    }
}

/// A menu that belongs to one pane. Only one is open at a time, and a press
/// outside it closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneMenu {
    /// How the picture fills the pane.
    Fit,
    /// Book view and bookmarks.
    Book,
    /// A book's table of contents.
    Contents,
    /// A page of the filmstrip.
    Page,
    /// A video's speed.
    Speed,
    /// A video's audio and subtitles.
    Tracks,
    /// The "…" of a narrow player bar.
    More,
}

impl PaneMenu {
    pub(crate) fn id(self) -> &'static str {
        match self {
            PaneMenu::Fit => "fit-menu",
            PaneMenu::Book => "book-menu",
            PaneMenu::Contents => "contents-menu",
            PaneMenu::Page => "page-menu",
            PaneMenu::Speed => "speed-menu",
            PaneMenu::Tracks => "track-menu",
            PaneMenu::More => "more-menu",
        }
    }

    /// Whether it hangs from the top bar, not over the player bar.
    pub(crate) fn below_top_bar(self) -> bool {
        matches!(self, PaneMenu::Fit | PaneMenu::Book)
    }
}

/// What the pointer holds or rests on in the controls over the panes, and the menu open there.
/// Panes are given by index.
pub(crate) struct Controls {
    /// The menu of a pane.
    menu: Option<(usize, PaneMenu)>,
    /// Whether the layouts are open under the top bar's layout button.
    pub(crate) layouts: bool,
    /// Whether the "…" of a narrow top bar is.
    pub(crate) more: bool,
    /// The pane under the pointer. The controls and the cursor hide when
    /// `moved_at` is `CONTROLS_IDLE` ago.
    pub(super) pane: Option<usize>,
    pub(super) moved_at: Instant,
    /// Whether controls were drawn in the last frame (for the idle timer).
    pub(super) shown: bool,
    /// The pane whose bottom bar the pointer rests on. The bar stays up while
    /// it does, as the top bar and the filmstrip do.
    pub(super) on_bar: Option<usize>,
    /// The pane whose star row is open (the pointer is over it).
    pub(super) stars: Option<usize>,
    /// The pane whose volume column is up over its speaker button (the
    /// pointer is over them).
    pub(super) volume: Option<usize>,
    /// The slider the left button went down on and still holds. It follows the
    /// pointer anywhere in the window until let go.
    pub(super) slider: Option<Slider>,
    /// When a slider was last let go (see `DRAG_TAIL`).
    pub(super) let_go_at: Option<Instant>,
    /// The slideshow interval button held down (pane, -1 or 1, since when),
    /// which repeats.
    pub(super) interval: Option<(usize, i32, Instant)>,
    /// Whether the press of the interval's - or + held now (or last) has
    /// repeated. Its click then adds nothing more.
    pub(super) interval_repeated: bool,
}

impl Controls {
    /// Takes hold of `slider`.
    pub(crate) fn hold(&mut self, slider: Slider) {
        self.slider = Some(slider);
    }

    /// Opens the row of stars of pane `ix`, with the pointer on none yet.
    pub(crate) fn open_stars(&mut self, ix: usize) {
        self.stars = Some(ix);
    }

    /// Closes the row of stars, whichever pane has it open.
    pub(crate) fn close_stars(&mut self) {
        self.stars = None;
    }

    /// Takes note that the pointer came on the bar of pane `ix` or left it.
    pub(crate) fn over_bar(&mut self, ix: usize, on: bool) {
        if on {
            // The bar can come up under a resting pointer, which then
            // leaves the pane with no move over the bar to say where
            // it is (gpui 0.3).
            (self.on_bar, self.pane) = (Some(ix), Some(ix));
        } else {
            self.on_bar.take_if(|at| *at == ix);
        }
    }

    /// Forgets the bar the pointer was on, as it is drawn no more.
    pub(crate) fn leave_bar(&mut self) {
        self.on_bar = None;
    }

    /// Lets go of the - or + of the interval. Returns whether one was held.
    pub(crate) fn let_go_of_interval(&mut self) -> bool {
        self.interval.take().is_some()
    }

    /// Closes the stars and the volume, which opened under the pointer.
    fn close_over_pane(&mut self) {
        (self.stars, self.volume) = (None, None);
    }

    /// Forgets where the pointer is over the panes and what it holds there.
    pub(crate) fn forget_pointer(&mut self) {
        (self.pane, self.on_bar, self.interval) = (None, None, None);
    }

    /// Whether the blur is being chosen with its slider.
    pub(crate) fn drags_blur(&self) -> bool {
        self.slider == Some(Slider::Blur)
    }

    pub(crate) fn open_menu(&mut self, ix: usize, menu: PaneMenu) {
        self.menu = Some((ix, menu));
    }

    /// Closes the menu if `goes` says so of it.
    pub(crate) fn close_menu_if(&mut self, goes: impl Fn(usize, PaneMenu) -> bool) {
        self.menu.take_if(|(ix, menu)| goes(*ix, *menu));
    }

    pub(crate) fn close_menu(&mut self) {
        self.menu = None;
    }

    /// Opens `menu` for pane `ix` with a click on its button, or closes it. `closed` says that
    /// the press of the click did that already.
    pub(crate) fn toggle_menu(&mut self, ix: usize, menu: PaneMenu, closed: bool) {
        self.more = false;
        self.menu = Some((ix, menu)).filter(|open| self.menu != Some(*open) && !closed);
    }

    /// The same for the "…" of a narrow top bar.
    pub(crate) fn toggle_more(&mut self, closed: bool) {
        self.close_menu_if(|_, menu| menu.below_top_bar());
        self.more = !self.more && !closed;
    }

    /// Whether the layouts of the panes are open.
    pub(crate) fn lists_layouts(&self) -> bool {
        self.layouts
    }

    /// Which menus are open, of a pane, the layouts and the "…".
    pub(crate) fn open_now(&self) -> [bool; 3] {
        [self.menu.is_some(), self.layouts, self.more]
    }

    /// Closes all of them.
    pub(crate) fn close_menus(&mut self) {
        (self.menu, self.layouts, self.more) = (None, false, false);
    }

    /// The menu that is open, with the number of its pane.
    pub(crate) fn menu(&self) -> Option<(usize, PaneMenu)> {
        self.menu
    }

    /// Whether `menu` is open for pane `ix`.
    pub(crate) fn menu_of(&self, ix: usize, menu: PaneMenu) -> bool {
        self.menu == Some((ix, menu))
    }

    /// Closes the menu, the stars and the volume of the panes `goes` picks.
    pub(crate) fn close_over_panes(&mut self, goes: impl Fn(usize) -> bool) {
        self.close_menu_if(|ix, _| goes(ix));
        self.stars.take_if(|ix| goes(*ix));
        self.volume.take_if(|ix| goes(*ix));
    }

    /// Whether the controls show and have done so for long enough.
    pub(crate) fn are_over(&self) -> bool {
        self.shown && self.moved_at.elapsed() >= controls_idle()
    }
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            menu: None,
            layouts: false,
            more: false,
            pane: None,
            moved_at: Instant::now(),
            shown: false,
            on_bar: None,
            stars: None,
            volume: None,
            slider: None,
            let_go_at: None,
            interval: None,
            interval_repeated: false,
        }
    }
}

impl Controls {
    /// Makes the controls go now, as if the pointer had rested as long as they
    /// wait.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn rest_pointer(&mut self, cx: &mut Context<Rosier>) {
        if let Some(t) = Instant::now().checked_sub(controls_idle()) {
            self.moved_at = t;
        }
        cx.notify();
    }
}

impl Controls {
    /// Keeps stepping the slideshow interval of pane `ix` while its - or + is
    /// held, from a moment after the press until let go.
    pub(crate) fn hold_interval(&mut self, ix: usize, dir: i32, cx: &mut Context<Rosier>) {
        // This press only: one let go and pressed again quickly is another.
        let press = (ix, dir, Instant::now());
        self.interval = Some(press);
        self.interval_repeated = false;
        jobs::repeat(cx, std::time::Duration::from_millis(400), move |this: &mut Rosier, cx| {
            // Its button is gone with the viewer, and hears no button let go.
            this.viewer.controls.interval.take_if(|_| this.base.nav.screen() != crate::navigation::Screen::Split);
            if this.viewer.controls.interval != Some(press) {
                return None;
            }
            if let Some(p) = this.viewer.panes.get_mut(ix) {
                p.play_mut().step_interval(dir);
            }
            this.viewer.controls.interval_repeated = true;
            cx.notify();
            Some(std::time::Duration::from_millis(110))
        });
    }
}

impl Viewer {
    /// Focuses pane `i`, or the last pane when `i` is past them.
    ///
    /// A click or a wheel turn on a pane just removed reaches its old listener,
    /// as gpui sends mouse events to the frame before.
    pub(crate) fn set_focus(
        &mut self,
        tagging: &mut crate::tagging::Tagging,
        window: &mut crate::window::MainWindow,
        i: usize,
    ) {
        self.panes.focus(i);
        let focused = self.panes.focused();
        self.close_over_panes(tagging, window, |ix| ix != focused);
    }

    /// Closes what is open over the panes `goes` picks, which is their menu,
    /// stars, tags and volume. Left open, they still acted on that pane, or were not
    /// drawn and kept the keys.
    pub(crate) fn close_over_panes(
        &mut self,
        tagging: &mut crate::tagging::Tagging,
        window: &mut crate::window::MainWindow,
        goes: impl Fn(usize) -> bool,
    ) {
        self.controls.close_over_panes(&goes);
        if tagging.pane().is_some_and(goes) {
            crate::tagging::drop_tag_list(tagging, window);
        }
    }

    /// Whether a menu that has the keys is open, which the layouts are not.
    pub(crate) fn menu_open(&self, filmstrip: bool) -> bool {
        // The speed and track menus show only over a video. Left set after it ended, they are
        // not open.
        let drawn = |(ix, menu): (usize, PaneMenu)| match (self.panes.get(ix), menu) {
            (Some(p), PaneMenu::Speed) => p.play.video.is_some() || p.is_animation(),
            (Some(p), PaneMenu::Tracks) => p.play.video.is_some(),
            // Nor this one over another book, without a table.
            (Some(p), PaneMenu::Contents) => p.reading.has_contents(),
            (Some(p), PaneMenu::Page) => filmstrip && p.reading.book.is_some(),
            (None, PaneMenu::Speed | PaneMenu::Tracks | PaneMenu::Contents | PaneMenu::Page) => false,
            _ => true,
        };
        self.controls.menu.is_some_and(drawn) || self.controls.more || self.recent.menu_open()
    }

    /// Closes the menus that are not drawn. All of them go when the panes do not show (`split` is
    /// false), and the "…" also when the top bar has room for everything (`narrow` is false).
    pub(crate) fn close_undrawn_menus(&mut self, split: bool, narrow: bool) {
        let panes = &self.panes;
        self.controls.close_menu_if(|ix, menu| {
            let pane = panes.get(ix);
            !split
                // What came after a video or an animation may need no "…".
                || menu == PaneMenu::More && !pane.is_some_and(super::ui::controls::bar_has_more)
                // Nor does one of a speed or a track come back with the next video.
                || pane.filter(|p| p.on_screen()).is_some_and(|p| match menu {
                    PaneMenu::Speed => p.play.video.is_none() && !p.is_animation(),
                    PaneMenu::Tracks => p.play.video.is_none(),
                    _ => false,
                })
        });
        self.controls.layouts &= split;
        self.controls.more &= narrow;
    }

    /// Closes all menus over the panes.
    pub(crate) fn close_menus(&mut self) {
        self.controls.close_menus();
        self.recent.menu = None;
    }
}

impl Controls {
    /// Lets go of the seek bar of pane `ix` and of its A-B marks, as what it plays goes.
    pub(crate) fn let_go_of_seek_bar(&mut self, ix: usize) {
        self.slider.take_if(|held| matches!(held, Slider::Seek(of) | Slider::Mark(of, _) if *of == ix));
    }

    /// Lets go of the slider held, if one is. Returns whether one was.
    pub(crate) fn let_go_of_slider(&mut self) -> bool {
        let held = self.slider.take().is_some();
        if held {
            self.let_go_at = Some(Instant::now());
        }
        held
    }
}

impl Viewer {
    /// Whether pane `ix` shows its controls.
    ///
    /// They show while the pointer is over the pane and has moved recently,
    /// while it rests on a bar or a row, while a menu is open, and while the
    /// user drags. They do not show under the magnifier.
    pub(crate) fn controls_visible(&self, tagging: &crate::tagging::Tagging, ix: usize) -> bool {
        // The page alone under the magnifier.
        if self.magnifier.loupe.is_some() {
            return false;
        }
        // An open menu keeps its controls up.
        self.controls.menu.is_some_and(|(at, _)| at == ix)
            || self.controls.stars == Some(ix)
            || tagging.open_for_pane(ix)
            || self.controls.volume == Some(ix)
            || self.controls.more
            // The pointer resting on the filmstrip (it may be scrolling it).
            || self.strip.x.is_some() && self.controls.pane == Some(ix)
            // Or on the row of an empty pane, where it chooses.
            || self.recent.row.as_ref().is_some_and(|row| row.ix == ix && row.x.is_some())
            // Or on the bar: a button's tooltip must not vanish with it.
            || self.controls.on_bar == Some(ix) && self.controls.pane == Some(ix)
            || self.controls.pane == Some(ix)
                && (self.controls.moved_at.elapsed() < controls_idle()
                    || self.panes.get(ix).is_some_and(|p| p.view.drag.is_some()))
    }

    /// Whether the player bar of pane `ix` shows. With several panes there
    /// is one bar, for the chosen pane, up while any pane shows controls.
    pub(crate) fn bar_visible(&self, tagging: &crate::tagging::Tagging, ix: usize) -> bool {
        // Not under the pointer that just opened an item of an empty pane's
        // row: a second click would land on it.
        if self.recent.clicked.is_some_and(|at| self.controls.moved_at <= at) {
            return false;
        }
        if self.panes.len() > 1 {
            self.controls.shown || self.controls.menu.is_some_and(|(at, _)| at == ix)
        } else {
            self.controls_visible(tagging, ix)
        }
    }

    /// Records pointer movement over pane `ix` (None: over no pane).
    pub(crate) fn pointer_moved(
        &mut self,
        tagging: &crate::tagging::Tagging,
        ix: Option<usize>,
        cx: &mut Context<Rosier>,
    ) {
        let was = ix.is_some_and(|i| self.controls_visible(tagging, i));
        self.controls.moved_at = Instant::now();
        // Over a pane, away from the layout button and its menu.
        // Not while a slider is dragged: the volume stays up when the pointer
        // strays off it.
        // Nor by a move of that drag handed over after the button came up.
        let dragging =
            self.controls.slider.is_some() || self.controls.let_go_at.is_some_and(|at| at.elapsed() < DRAG_TAIL);
        if !dragging && (self.controls.layouts || self.controls.stars.is_some() || self.controls.volume.is_some()) {
            self.controls.layouts = false;
            self.controls.close_over_pane();
            cx.notify();
        }
        if ix.is_some() {
            self.controls.pane = ix;
        }
        // The controls come up: the next frames bring their glass.
        if let Some(v) = ix.and_then(|i| self.panes.get(i)).and_then(|p| p.play.video.as_ref()) {
            v.want_glass(true);
        }
        if !was {
            cx.notify();
        }
    }
}

impl Film<'_> {
    /// Picks an audio or subtitle track (None: subtitles off).
    pub(crate) fn set_track(&mut self, kind: rosier_media::mpv::TrackKind, id: Option<i64>, cx: &mut Context<Rosier>) {
        if let Some(p) = self.viewer.panes.get_mut(self.ix) {
            p.pick_track(kind, id);
        }
        cx.notify();
    }

    /// Goes to the next subtitle (then none) or audio track of the video
    /// (C or A), and says its name over the pane.
    pub(crate) fn cycle_track(&mut self, kind: rosier_media::mpv::TrackKind, cx: &mut Context<Rosier>) {
        use rosier_media::mpv::TrackKind;
        let Some(p) = self.viewer.panes.get(self.ix) else { return };
        let mut ids: Vec<Option<i64>> = p.play.tracks.iter().filter(|t| t.kind == kind).map(|t| Some(t.id)).collect();
        if kind == TrackKind::Sub {
            ids.push(None);
        }
        if ids.len() < 2 {
            return;
        }
        let now = p.play.tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| t.id);
        let at = ids.iter().position(|&id| id == now).unwrap_or(ids.len() - 1);
        let next = ids[(at + 1) % ids.len()];
        let name = match next.and_then(|id| p.play.tracks.iter().find(|t| t.kind == kind && t.id == id)) {
            Some(tr) => crate::viewer::ui::menus::track_label(tr),
            None => i18n::t("tracks.off").to_string(),
        };
        let what = i18n::t(if kind == TrackKind::Audio { "tracks.audio" } else { "tracks.subs" });
        self.set_track(kind, next, cx);
        self.viewer.note_key(self.ix, format!("{what}: {name}"), cx);
    }

    /// Takes note that the pointer is at `f` (0 to 1) over the seek
    /// bar, or left it (None).
    ///
    /// Grabs the frame there in the background, one at a time. The latest spot
    /// is fetched once the one in flight is done.
    pub(crate) fn hover_seek(&mut self, f: Option<f32>, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        p.play_mut().seek_preview_mut().at = f;
        cx.notify();
        let (Some(f), Some(i)) = (f, p.current()) else { return };
        // The bar says the time alone.
        if let Some(on) = self.settings.features().seek_frames() {
            self.grab_frame(on, f, i, cx);
        }
    }

    /// Grabs the frame at `f` of the seek bar over file `i`, unless it is there or one is
    /// grabbed already.
    fn grab_frame(&mut self, _: On<SeekFrames>, f: f32, i: EntryIx, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        // The frame would be of the file written over the video that plays.
        if !crate::pane::plays_listed(self.lib, p, i) {
            return;
        }
        let dur = p.play.bar_time().1;
        if dur <= 0.0 || p.play.seek_preview.making.busy {
            return;
        }
        let (key, secs) = p.play.preview_at(f);
        if p.play.seek_preview.image.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        p.play_mut().seek_preview_mut().making.begin();
        // A scene is of a video of its own.
        let of = self.lib.find_id(key.0).filter(|_| p.play.reel.is_some());
        let path = self.lib.entries()[of.unwrap_or(i)].path.clone();
        crate::probe::count(crate::probe::Count::SeekRequests);
        let gate = crate::probe::gate("seek");
        run_for(
            &self.viewer.panes[self.ix],
            cx,
            gate.hold(async move { rosier_media::mpv::grab_frame(&path, &format!("{secs:.1}"), 240) }),
            move |this, ix, grabbed, cx| {
                let p = &mut this.viewer.panes[ix];
                p.play_mut().seek_preview_mut().making.end();
                // When there is none, that of another moment goes too.
                // Only the frame of where the pointer is now, with the frames on.
                let now = p.play.seek_preview.at.map(|f| p.play.preview_at(f).0);
                let wanted = this.base.settings.features().seek_frames().is_some() && now == Some(key);
                p.play_mut().seek_preview_mut().image =
                    grabbed.ok().filter(|_| wanted).and_then(to_render_image).map(|image| (key, image));
                // A paused video draws nothing new by itself.
                cx.notify();
                // The pointer moved on while this one was grabbed.
                let now = p.play.seek_preview.at;
                if now.is_some_and(|f| p.play.preview_at(f).0 != key) {
                    this.viewer
                        .film_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            &mut this.base.input,
                            ix,
                        )
                        .hover_seek(now, cx);
                }
            },
        );
    }
}

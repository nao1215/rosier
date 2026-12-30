//! The controls over the panes. This says when they show, what is held or
//! rested on in them, and what they set.

use std::time::{Duration, Instant};

use gpui::Context;

use super::work::run_for;
use crate::app::{Rosier, controls_idle};
use crate::i18n;
use crate::jobs;
use crate::render_images::{drop_images, to_render_image};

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
    /// The star under the pointer in the open row. A click gives that rating.
    pub(super) star: Option<u8>,
    /// The pane whose volume column is up over its speaker button (the
    /// pointer is over them).
    pub(super) volume: Option<usize>,
    /// The slider the left button went down on and still holds. It follows the
    /// pointer anywhere in the window until let go.
    pub(super) slider: Option<Slider>,
    /// Where the pointer was last heard of on the slider held.
    pub(super) slider_at: Option<gpui::Point<gpui::Pixels>>,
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
    /// Takes hold of `slider`, with the pointer at `at`.
    pub(crate) fn hold(&mut self, slider: Slider, at: gpui::Point<gpui::Pixels>) {
        (self.slider, self.slider_at) = (Some(slider), Some(at));
    }

    /// Opens the row of stars of pane `ix`, with the pointer on none yet.
    pub(crate) fn open_stars(&mut self, ix: usize) {
        (self.stars, self.star) = (Some(ix), None);
    }

    /// Takes note that the pointer came on star `n` or left it.
    pub(crate) fn over_star(&mut self, n: u8, on: bool) {
        if on {
            self.star = Some(n);
        } else {
            self.star.take_if(|at| *at == n);
        }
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
        (self.stars, self.volume, self.star) = (None, None, None);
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
            pane: None,
            moved_at: Instant::now(),
            shown: false,
            on_bar: None,
            stars: None,
            star: None,
            volume: None,
            slider: None,
            slider_at: None,
            let_go_at: None,
            interval: None,
            interval_repeated: false,
        }
    }
}

impl crate::viewer::Viewer {
    /// Picks an audio or subtitle track in pane `ix` (None: subtitles off).
    pub(crate) fn set_track(
        &mut self,
        ix: usize,
        kind: rosier_media::mpv::TrackKind,
        id: Option<i64>,
        cx: &mut Context<Rosier>,
    ) {
        if let Some(p) = self.panes.get_mut(ix) {
            p.pick_track(kind, id);
        }
        cx.notify();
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

impl crate::viewer::Viewer {
    /// Goes to the next subtitle (then none) or audio track of the video in
    /// pane `ix` (C or A), and says its name over the pane.
    pub(crate) fn cycle_track(&mut self, ix: usize, kind: rosier_media::mpv::TrackKind, cx: &mut Context<Rosier>) {
        use rosier_media::mpv::TrackKind;
        let Some(p) = self.panes.get(ix) else { return };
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
        self.set_track(ix, kind, next, cx);
        self.note_key(ix, format!("{what}: {name}"), cx);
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
        jobs::repeat(cx, std::time::Duration::from_millis(400), move |this: &mut crate::app::Rosier, cx| {
            // Its button is gone with the viewer, and hears no button let go.
            this.viewer.controls.interval.take_if(|_| this.base.screen != crate::app::Screen::Split);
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

impl crate::viewer::Viewer {
    /// Takes note that the pointer is at `f` (0 to 1) over pane `ix`'s seek
    /// bar, or left it (None).
    ///
    /// Grabs the frame there in the background, one at a time. The latest spot
    /// is fetched once the one in flight is done.
    pub(crate) fn hover_seek(
        &mut self,
        base: &mut crate::app::Base,
        ix: usize,
        f: Option<f32>,
        cx: &mut Context<Rosier>,
    ) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        p.play_mut().seek_preview_mut().at = f;
        cx.notify();
        let (Some(f), Some(i)) = (f, p.current()) else { return };
        // The frame would be of the file written over the video that plays.
        if !crate::app::marks::plays_listed(&base.lib, p, i) {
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
        let of = base.lib.find_id(key.0).filter(|_| p.play.reel.is_some());
        let path = base.lib.entries()[of.unwrap_or(i)].path.clone();
        #[cfg(test)]
        {
            base.test_seek_requests += 1;
        }
        let gate = base.gate("seek");
        run_for(
            &self.panes[ix],
            cx,
            gate.hold(async move { rosier_media::mpv::grab_frame(&path, &format!("{secs:.1}"), 240) }),
            move |this, ix, grabbed, cx| {
                let p = &mut this.viewer.panes[ix];
                p.play_mut().seek_preview_mut().making.end();
                if let Some(image) = grabbed.ok().and_then(to_render_image)
                    && let Some((_, old)) = p.play_mut().seek_preview_mut().image.replace((key, image))
                {
                    drop_images(vec![old], cx);
                }
                // A paused video draws nothing new by itself.
                cx.notify();
                // The pointer moved on while this one was grabbed.
                let now = p.play.seek_preview.at;
                if now.is_some_and(|f| p.play.preview_at(f).0 != key) {
                    this.viewer.hover_seek(&mut this.base, ix, now, cx);
                }
            },
        );
    }
}

impl Rosier {
    /// Whether pane `ix` shows its controls.
    ///
    /// They show while the pointer is over the pane and has moved recently,
    /// while it rests on a bar or a row, while a menu is open, and while the
    /// user drags. They do not show under the magnifier.
    pub(crate) fn controls_visible(&self, ix: usize) -> bool {
        // The page alone under the magnifier.
        if self.viewer.magnifier.loupe.is_some() {
            return false;
        }
        // An open menu keeps its controls up.
        self.viewer.controls.menu.is_some_and(|(at, _)| at == ix)
            || self.viewer.controls.stars == Some(ix)
            || self.browser.tagging.open_for_pane(ix)
            || self.viewer.controls.volume == Some(ix)
            || self.shell.menus.more_open()
            // The pointer resting on the filmstrip (it may be scrolling it).
            || self.viewer.strip.x.is_some() && self.viewer.controls.pane == Some(ix)
            // Or on the row of an empty pane, where it chooses.
            || self.viewer.recent.row.as_ref().is_some_and(|row| row.ix == ix && row.x.is_some())
            // Or on the bar: a button's tooltip must not vanish with it.
            || self.viewer.controls.on_bar == Some(ix) && self.viewer.controls.pane == Some(ix)
            || self.viewer.controls.pane == Some(ix)
                && (self.viewer.controls.moved_at.elapsed() < controls_idle()
                    || self.viewer.panes.get(ix).is_some_and(|p| p.view.drag.is_some()))
    }

    /// Whether the player bar of pane `ix` shows. With several panes there
    /// is one bar, for the chosen pane, up while any pane shows controls.
    pub(crate) fn bar_visible(&self, ix: usize) -> bool {
        // Not under the pointer that just opened an item of an empty pane's
        // row: a second click would land on it.
        if self.viewer.recent.clicked.is_some_and(|at| self.viewer.controls.moved_at <= at) {
            return false;
        }
        if self.viewer.panes.len() > 1 {
            self.viewer.controls.shown || self.viewer.controls.menu.is_some_and(|(at, _)| at == ix)
        } else {
            self.controls_visible(ix)
        }
    }

    /// Records pointer movement over pane `ix` (None: over no pane).
    pub(crate) fn pointer_moved(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        let was = ix.is_some_and(|i| self.controls_visible(i));
        self.viewer.controls.moved_at = Instant::now();
        // Over a pane, away from the layout button and its menu.
        // Not while a slider is dragged: the volume stays up when the pointer
        // strays off it.
        // Nor by a move of that drag handed over after the button came up.
        let dragging = self.viewer.controls.slider.is_some()
            || self.viewer.controls.let_go_at.is_some_and(|at| at.elapsed() < DRAG_TAIL);
        if !dragging
            && (self.shell.menus.layouts_open()
                || self.viewer.controls.stars.is_some()
                || self.viewer.controls.volume.is_some())
        {
            self.shell.menus.close_layouts();
            self.viewer.controls.close_over_pane();
            cx.notify();
        }
        if ix.is_some() {
            self.viewer.controls.pane = ix;
        }
        // The controls come up: the next frames bring their glass.
        if let Some(v) = ix.and_then(|i| self.viewer.panes.get(i)).and_then(|p| p.play.video.as_ref()) {
            v.want_glass(true);
        }
        if !was {
            cx.notify();
        }
    }
}

impl Controls {
    /// Lets go of the seek bar of pane `ix` and of its A-B marks, as what it plays goes.
    pub(crate) fn let_go_of_seek_bar(&mut self, ix: usize) {
        self.slider.take_if(|held| matches!(held, Slider::Seek(of) | Slider::Mark(of, _) if *of == ix));
    }

    /// Lets go of the slider held, if one is. Returns whether one was.
    pub(crate) fn let_go_of_slider(&mut self) -> bool {
        self.slider_at = None;
        let held = self.slider.take().is_some();
        if held {
            self.let_go_at = Some(Instant::now());
        }
        held
    }
}

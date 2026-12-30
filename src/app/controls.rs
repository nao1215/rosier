//! The controls over the panes. This says when they show, what is held or
//! rested on in them, and what they set.

use std::time::{Duration, Instant};

use gpui::Context;

use super::{Rosier, controls_idle};
use crate::i18n;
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

/// What the pointer holds or rests on in the controls over the panes. Panes are given by index.
pub(crate) struct Controls {
    /// The pane under the pointer. The controls and the cursor hide when
    /// `moved_at` is `CONTROLS_IDLE` ago.
    pub(crate) pane: Option<usize>,
    pub(crate) moved_at: Instant,
    /// Whether controls were drawn in the last frame (for the idle timer).
    pub(crate) shown: bool,
    /// The pane whose bottom bar the pointer rests on. The bar stays up while
    /// it does, as the top bar and the filmstrip do.
    pub(crate) on_bar: Option<usize>,
    /// The pane whose star row is open (the pointer is over it).
    pub(crate) stars: Option<usize>,
    /// The star under the pointer in the open row. A click gives that rating.
    pub(crate) star: Option<u8>,
    /// The pane whose volume column is up over its speaker button (the
    /// pointer is over them).
    pub(crate) volume: Option<usize>,
    /// The slider the left button went down on and still holds. It follows the
    /// pointer anywhere in the window until let go.
    pub(crate) slider: Option<Slider>,
    /// Where the pointer was last heard of on the slider held.
    pub(crate) slider_at: Option<gpui::Point<gpui::Pixels>>,
    /// When a slider was last let go (see `DRAG_TAIL`).
    pub(crate) let_go_at: Option<Instant>,
    /// The slideshow interval button held down (pane, -1 or 1, since when),
    /// which repeats.
    pub(crate) interval: Option<(usize, i32, Instant)>,
    /// Whether the press of the interval's - or + held now (or last) has
    /// repeated. Its click then adds nothing more.
    pub(crate) interval_repeated: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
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

impl Rosier {
    /// Takes note that the pointer is at `f` (0 to 1) over pane `ix`'s seek
    /// bar, or left it (None).
    ///
    /// Grabs the frame there in the background, one at a time. The latest spot
    /// is fetched once the one in flight is done.
    pub(crate) fn hover_seek(&mut self, ix: usize, f: Option<f32>, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        p.seek_preview.at = f;
        cx.notify();
        let (Some(f), Some(i)) = (f, p.current()) else { return };
        // The frame would be of the file written over the video that plays.
        if !super::marks::plays_listed(&self.lib, p, i) {
            return;
        }
        let dur = p.bar_time().1;
        if dur <= 0.0 || p.seek_preview.busy {
            return;
        }
        let (key, secs) = p.preview_at(f);
        if p.seek_preview.image.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        p.seek_preview.busy = true;
        // A scene is of a video of its own.
        let of = self.lib.find_id(key.0).filter(|_| p.reel.is_some());
        let path = self.lib.entries[of.unwrap_or(i)].path.clone();
        let generation = p.generation;
        #[cfg(test)]
        {
            self.test_seek_requests += 1;
        }
        let gate = self.gate("seek");
        cx.spawn(async move |this, cx| {
            let grabbed = cx
                .background_executor()
                .spawn(async move { crate::mpv::grab_frame(&path, &format!("{secs:.1}"), 240) })
                .await;
            gate.pass().await;
            let _ = this.update(cx, |this, cx| {
                let Some(ix) = this.pane_of(generation) else { return };
                let p = &mut this.viewer.panes[ix];
                p.seek_preview.busy = false;
                if let Some(image) = grabbed.ok().and_then(to_render_image)
                    && let Some((_, old)) = p.seek_preview.image.replace((key, image))
                {
                    drop_images(vec![old], cx);
                }
                // A paused video draws nothing new by itself.
                cx.notify();
                // The pointer moved on while this one was grabbed.
                let now = p.seek_preview.at;
                if now.is_some_and(|f| p.preview_at(f).0 != key) {
                    this.hover_seek(ix, now, cx);
                }
            });
        })
        .detach();
    }

    /// Picks an audio or subtitle track in pane `ix` (None: subtitles off).
    pub(crate) fn set_track(
        &mut self,
        ix: usize,
        kind: crate::mpv::TrackKind,
        id: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = self.viewer.panes.get_mut(ix)
            && let Some(v) = &p.video
        {
            v.set_track(kind, id);
            p.tracks = v.tracks();
            if let Some(playing) = &mut p.reel {
                playing.pick_track(kind, id);
            }
            if let Some([audio, sub]) = p.back_at.as_mut().and_then(|b| b.tracks.as_mut()) {
                *(if kind == crate::mpv::TrackKind::Audio { audio } else { sub }) = id;
            }
        }
        cx.notify();
    }

    /// Mutes pane `ix`, or lets it be heard again (the speaker button or M).
    pub(crate) fn toggle_mute(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        p.toggle_mute();
        cx.notify();
    }

    /// Goes to the next subtitle (then none) or audio track of the video in
    /// pane `ix` (C or A), and says its name over the pane.
    pub(crate) fn cycle_track(&mut self, ix: usize, kind: crate::mpv::TrackKind, cx: &mut Context<Self>) {
        use crate::mpv::TrackKind;
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let mut ids: Vec<Option<i64>> = p.tracks.iter().filter(|t| t.kind == kind).map(|t| Some(t.id)).collect();
        if kind == TrackKind::Sub {
            ids.push(None);
        }
        if ids.len() < 2 {
            return;
        }
        let now = p.tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| t.id);
        let at = ids.iter().position(|&id| id == now).unwrap_or(ids.len() - 1);
        let next = ids[(at + 1) % ids.len()];
        let name = match next.and_then(|id| p.tracks.iter().find(|t| t.kind == kind && t.id == id)) {
            Some(tr) => crate::ui_menus::track_label(tr),
            None => i18n::t("tracks.off").to_string(),
        };
        let what = i18n::t(if kind == TrackKind::Audio { "tracks.audio" } else { "tracks.subs" });
        self.set_track(ix, kind, next, cx);
        self.note_key(ix, format!("{what}: {name}"), cx);
    }

    /// Whether pane `ix` shows its controls.
    ///
    /// They show while the pointer is over the pane and has moved recently,
    /// while it rests on a bar or a row, while a menu is open, and while the
    /// user drags. They do not show under the magnifier.
    pub(crate) fn controls_visible(&self, ix: usize) -> bool {
        // The page alone under the magnifier.
        if self.viewer.loupe.is_some() {
            return false;
        }
        // An open menu keeps its controls up.
        self.shell.pane_menu.is_some_and(|(at, _)| at == ix)
            || self.viewer.controls.stars == Some(ix)
            || self.pane_tags_open(ix)
            || self.viewer.controls.volume == Some(ix)
            || self.shell.top_more
            // The pointer resting on the filmstrip (it may be scrolling it).
            || self.viewer.strip.x.is_some() && self.viewer.controls.pane == Some(ix)
            // Or on the row of an empty pane, where it chooses.
            || self.viewer.recent.as_ref().is_some_and(|row| row.ix == ix && row.x.is_some())
            // Or on the bar: a button's tooltip must not vanish with it.
            || self.viewer.controls.on_bar == Some(ix) && self.viewer.controls.pane == Some(ix)
            || self.viewer.controls.pane == Some(ix)
                && (self.viewer.controls.moved_at.elapsed() < controls_idle()
                    || self.viewer.panes.get(ix).is_some_and(|p| p.drag.is_some()))
    }

    /// Keeps stepping the slideshow interval of pane `ix` while its - or + is
    /// held, from a moment after the press until let go.
    pub(crate) fn hold_interval(&mut self, ix: usize, dir: i32, cx: &mut Context<Self>) {
        // This press only: one let go and pressed again quickly is another.
        let press = (ix, dir, Instant::now());
        self.viewer.controls.interval = Some(press);
        self.viewer.controls.interval_repeated = false;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            loop {
                let go = this
                    .update(cx, |this, cx| {
                        // Its button is gone with the viewer, and hears no button let go.
                        this.viewer.controls.interval.take_if(|_| this.screen != super::Screen::Split);
                        if this.viewer.controls.interval != Some(press) {
                            return false;
                        }
                        if let Some(p) = this.viewer.panes.get_mut(ix) {
                            p.step_interval(dir);
                        }
                        this.viewer.controls.interval_repeated = true;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !go {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(110)).await;
            }
        })
        .detach();
    }

    /// Whether the player bar of pane `ix` shows. With several panes there
    /// is one bar, for the chosen pane, up while any pane shows controls.
    pub(crate) fn bar_visible(&self, ix: usize) -> bool {
        // Not under the pointer that just opened an item of an empty pane's
        // row: a second click would land on it.
        if self.viewer.recent_clicked.is_some_and(|at| self.viewer.controls.moved_at <= at) {
            return false;
        }
        if self.viewer.panes.len() > 1 {
            self.viewer.controls.shown || self.shell.pane_menu.is_some_and(|(at, _)| at == ix)
        } else {
            self.controls_visible(ix)
        }
    }

    /// Makes the controls go now, as if the pointer had rested as long as they
    /// wait.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn rest_pointer(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = Instant::now().checked_sub(controls_idle()) {
            self.viewer.controls.moved_at = t;
        }
        cx.notify();
    }

    /// Lets go of the seek bar of pane `ix` and of its A-B marks, as what it plays goes.
    pub(crate) fn let_go_of_seek_bar(&mut self, ix: usize) {
        self.viewer.controls.slider.take_if(|held| matches!(held, Slider::Seek(of) | Slider::Mark(of, _) if *of == ix));
    }

    /// Lets go of the slider held, if one is. Returns whether one was.
    pub(crate) fn let_go_of_slider(&mut self) -> bool {
        self.viewer.controls.slider_at = None;
        let held = self.viewer.controls.slider.take().is_some();
        if held {
            self.viewer.controls.let_go_at = Some(Instant::now());
        }
        held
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
            && (self.shell.layout_open || self.viewer.controls.stars.is_some() || self.viewer.controls.volume.is_some())
        {
            self.shell.layout_open = false;
            self.viewer.controls.stars = None;
            self.viewer.controls.volume = None;
            self.viewer.controls.star = None;
            cx.notify();
        }
        if ix.is_some() {
            self.viewer.controls.pane = ix;
        }
        // The controls come up: the next frames bring their glass.
        if let Some(v) = ix.and_then(|i| self.viewer.panes.get(i)).and_then(|p| p.video.as_ref()) {
            v.want_glass(true);
        }
        if !was {
            cx.notify();
        }
    }
}

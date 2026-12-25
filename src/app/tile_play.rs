//! A tile under the resting pointer. A video plays muted in it, and a book
//! flips through its pages.

use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, RenderImage};

use super::{Rosier, Screen};
use crate::media::Kind;
use crate::render_images::{drop_images, swap_image, to_render_image};
use crate::thumb;
use crate::video::{Msg, Video};

/// How long the pointer rests on a video or book tile before it starts
/// playing or flipping.
pub(crate) const TILE_PLAY_DELAY: Duration = Duration::from_millis(450);
/// How long each page shows while a book's tile flips through it.
pub(crate) const TILE_FLIP_PAGE: Duration = Duration::from_millis(800);

/// A video playing muted in its library tile, or a book flipping through
/// its pages there (no video).
pub(crate) struct TilePlay {
    pub entry: usize,
    _video: Option<Video>,
    pub frame: Option<Arc<RenderImage>>,
}

/// Pages a book's tile flips through at most, spread over the book.
const TILE_FLIP_PAGES: usize = 12;

/// Which of a book's `n` pages its tile flips through. It is all of a short
/// book, else `TILE_FLIP_PAGES` spread evenly from the cover to the last.
pub(crate) fn flip_pages(n: usize) -> Vec<usize> {
    if n <= TILE_FLIP_PAGES {
        return (0..n).collect();
    }
    (0..TILE_FLIP_PAGES).map(|k| k * (n - 1) / (TILE_FLIP_PAGES - 1)).collect()
}

/// How long each page of a flipping book tile shows. It is `TILE_FLIP_PAGE`, or
/// in a devtools build ROSIER_TILE_FLIP_MS, which the screenshot tests set long
/// so the first page holds still for the shot.
pub fn tile_flip_page() -> Duration {
    #[cfg(feature = "devtools")]
    {
        static PAGE: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
        *PAGE.get_or_init(|| {
            std::env::var("ROSIER_TILE_FLIP_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .map_or(TILE_FLIP_PAGE, Duration::from_millis)
        })
    }
    #[cfg(not(feature = "devtools"))]
    TILE_FLIP_PAGE
}

impl Rosier {
    /// Takes note that the pointer is on tile `i` (None: on none), drawn `px`
    /// (width, height) physical pixels.
    ///
    /// Once it has rested there for `TILE_PLAY_DELAY`, a video starts playing,
    /// muted, and a book starts flipping. What the tile before played stops.
    pub(crate) fn hover_tile(&mut self, i: Option<usize>, px: (u32, u32), cx: &mut Context<Self>) {
        self.tile_hover_seq += 1;
        if let Some(old) = self.tile_play.take()
            && let Some(f) = old.frame
        {
            drop_images(vec![f], cx);
            cx.notify();
        }
        let plays = |kind| match kind {
            Kind::Video => self.settings.hover_videos,
            Kind::Book => self.settings.hover_books,
            Kind::Image => false,
        };
        let i = i.filter(|&i| self.lib.entries.get(i).is_some_and(|e| plays(e.kind)));
        self.tile_hovered = i;
        self.hover_waiting = None;
        let Some(i) = i else { return };
        // A window opened under the pointer starts no video or book under
        // it: it waits until the pointer moves (see `pointer_seen`).
        if !self.pointer_moved {
            self.hover_waiting = Some(px);
            return;
        }
        let seq = self.tile_hover_seq;
        let path = self.lib.entries[i].path.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TILE_PLAY_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.tile_hover_seq == seq
                    && (this.screen == Screen::Browse || this.recent_flips(i))
                    && this.thumbs.visible.contains(&i)
                    && this.lib.path(i) == Some(path.as_path())
                {
                    if this.lib.entries[i].kind == Kind::Book {
                        this.start_tile_flip(i, px, cx);
                    } else {
                        this.start_tile_play(i, px.1, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Lets a tile under the pointer play or flip from now on, as the pointer
    /// moved over the window. The one it rests on is first.
    pub(crate) fn pointer_seen(&mut self, cx: &mut Context<Self>) {
        if self.pointer_moved {
            return;
        }
        self.pointer_moved = true;
        if let (Some(i), Some(px)) = (self.tile_hovered, self.hover_waiting.take()) {
            self.hover_tile(Some(i), px, cx);
        }
    }

    pub(super) fn start_tile_play(&mut self, i: usize, side_px: u32, cx: &mut Context<Self>) {
        let path = self.lib.entries[i].path.clone();
        // From where the tile's still was taken, so the picture moves on.
        let start = self.lib.duration(i).map_or(0.0, |d| d * 0.1);
        let Ok((video, rx)) = Video::start(&path, true, true, 0.0, 1.0, start) else { return };
        video.set_target(side_px.max(2), side_px.max(2));
        let seq = self.tile_hover_seq;
        self.tile_play = Some(TilePlay { entry: i, _video: Some(video), frame: None });
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let keep = this
                    .update(cx, |this, cx| {
                        if this.tile_hover_seq != seq {
                            return false;
                        }
                        let Some(tp) = this.tile_play.as_mut() else { return false };
                        match msg {
                            Msg::Frame { image: b, .. } => {
                                if let Some(image) = to_render_image(b) {
                                    swap_image(&mut tp.frame, image, cx);
                                }
                                cx.notify();
                                true
                            }
                            Msg::Ended | Msg::Failed => false,
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// Flips book `i`'s tile through its pages (see `flip_pages`), each whole
    /// in the tile, until the pointer leaves it. The pages are read once and
    /// kept while it flips.
    pub(super) fn start_tile_flip(&mut self, i: usize, px: (u32, u32), cx: &mut Context<Self>) {
        let book = self.lib.entries[i].clone();
        let seq = self.tile_hover_seq;
        let (w, h) = (px.0.max(2), px.1.max(2));
        self.tile_play = Some(TilePlay { entry: i, _video: None, frame: None });
        cx.spawn(async move |this, cx| {
            // A book none of whose pages can be read stops flipping: its
            // tile keeps its cover, and the pointer no longer counts as on it.
            let give_up = |this: &mut Self, cx: &mut Context<Self>| {
                if this.tile_hover_seq == seq {
                    this.tile_play = None;
                    this.tile_hovered = None;
                    cx.notify();
                }
            };
            let path = book.path.clone();
            // A solid 7z flips through the pages its first read decodes:
            // one past them decoded the whole book, up to 512 MB, for a
            // pointer resting on its tile.
            let names = cx
                .background_executor()
                .spawn(async move {
                    let mut names = crate::book::pages(&path)?;
                    // The cover is read first: the cheap pages are those its
                    // read leaves decoded, by name (the order stored, not the
                    // pages' order), and the cover itself.
                    if let Some(first) = names.first().cloned()
                        && let Some(cheap) = crate::book::cheap_pages(&path, &first)
                    {
                        names.retain(|n| *n == first || cheap.contains(n));
                    }
                    anyhow::Ok(names)
                })
                .await;
            let picks = names.as_ref().map_or_default(|n| flip_pages(n.len()));
            if picks.is_empty() {
                let _ = this.update(cx, give_up);
                return;
            }
            let names = names.unwrap_or_default();
            let mut pages: Vec<Option<crate::pixels::Bgra>> = vec![None; picks.len()];
            let mut unreadable = vec![false; picks.len()];
            for k in (0..picks.len()).cycle() {
                let still = |this: &mut Self| this.tile_hover_seq == seq && this.tile_play.is_some();
                if !this.update(cx, |this, _| still(this)).unwrap_or(false) {
                    return;
                }
                if unreadable.iter().all(|&u| u) {
                    let _ = this.update(cx, give_up);
                    return;
                }
                if unreadable[k] {
                    continue;
                }
                if pages[k].is_none() {
                    let page = crate::book::page_entry(&book, &names[picks[k]]);
                    let made = cx
                        .background_executor()
                        .spawn(async move {
                            let d = thumb::decode_first_for_tile(&page, w.max(h)).ok()?;
                            thumb::on_tile(&d.image, w, h).ok()
                        })
                        .await;
                    let Some(made) = made else {
                        unreadable[k] = true;
                        continue;
                    };
                    pages[k] = Some(made);
                }
                let shown = this
                    .update(cx, |this, cx| {
                        if !still(this) {
                            return false;
                        }
                        let Some(tp) = this.tile_play.as_mut() else { return false };
                        if let Some(image) = pages[k].clone().and_then(to_render_image) {
                            swap_image(&mut tp.frame, image, cx);
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !shown {
                    return;
                }
                cx.background_executor().timer(tile_flip_page()).await;
            }
        })
        .detach();
    }
}

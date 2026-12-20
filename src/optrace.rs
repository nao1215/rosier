//! Devtools-only operation latency. Input → strict readiness → painted frame.
//! This module and all its call sites are compiled out of ordinary builds.
use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::Instant;

use gpui::{Context, DispatchPhase, IntoElement, Styled, Window};

use crate::app::{Rosier, Screen};
use crate::media::Kind;
use crate::pane::{BookKey, Pane, Ready};

thread_local! { static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) }; }
struct Operation {
    input: String,
    start: Instant,
    seq: u64,
}
struct Trace {
    file: File,
    start: Instant,
    pending: Vec<Operation>,
    seq: u64,
    held: usize,
}

pub fn init() -> std::io::Result<()> {
    let now = Instant::now();
    let Some(path) = std::env::var_os("ROSIER_OPTRACE") else { return Ok(()) };
    // The harness supplies CLOCK_MONOTONIC immediately before spawning, so
    // startup includes process creation and the dynamic loader, too.
    let start = launch_start(now);
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    TRACE.with_borrow_mut(|t| {
        *t = Some(Trace {
            file,
            start,
            pending: vec![Operation { input: "startup".into(), start, seq: 0 }],
            seq: 0,
            held: 0,
        });
    });
    Ok(())
}

fn launch_start(now: Instant) -> Instant {
    #[cfg(target_os = "linux")]
    if let Some(ns) = std::env::var("ROSIER_OPTRACE_START_NS").ok().and_then(|s| s.parse::<u64>().ok()) {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: ts points to writable memory of the type clock_gettime expects.
        if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) } == 0 {
            let current = ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64;
            if let Some(age) = current.checked_sub(ns).filter(|n| *n < 60_000_000_000) {
                return now.checked_sub(std::time::Duration::from_nanos(age)).unwrap_or(now);
            }
        }
    }
    now
}

fn enabled() -> bool {
    TRACE.with_borrow(|t| t.is_some())
}
fn input(label: String, window: &mut Window) {
    TRACE.with_borrow_mut(|t| {
        if let Some(t) = t {
            t.seq += 1;
            t.pending.push(Operation { input: label, start: Instant::now(), seq: t.seq });
        }
    });
    window.refresh();
}

pub fn attach(cx: &mut gpui::App) {
    if !enabled() {
        return;
    }
    cx.intercept_keystrokes(|ev, window, cx| {
        input(format!("key:{}", ev.keystroke.display(cx.platform_info().os)), window)
    })
    .detach();
}

/// Painted before the body: capture listeners see even consumed input.
pub fn input_layer() -> gpui::AnyElement {
    gpui::canvas(
        |_, _, _| {},
        |_, _, window, _| {
            if !enabled() {
                return;
            }
            window.on_mouse_event(|ev: &gpui::MouseDownEvent, phase, window, _| {
                if phase == DispatchPhase::Capture {
                    TRACE.with_borrow_mut(|t| {
                        if let Some(t) = t {
                            t.held += 1;
                        }
                    });
                    input(format!("mouse:{:?}", ev.button), window);
                }
            });
            window.on_mouse_event(|_: &gpui::MouseUpEvent, phase, window, _| {
                if phase == DispatchPhase::Capture {
                    TRACE.with_borrow_mut(|t| {
                        if let Some(t) = t {
                            t.held = t.held.saturating_sub(1);
                        }
                    });
                    window.refresh();
                }
            });
            window.on_mouse_event(|ev: &gpui::ScrollEvent, phase, window, _| {
                if phase == DispatchPhase::Capture {
                    input(format!("wheel:{:?}", ev.delta), window);
                }
            });
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

/// Check after layout/paint, when the grid has recorded its visible tiles.
/// A second frame is forced; the callback rechecks both readiness and the
/// input sequence, so a new input or deferred decode cannot end an old op.
pub fn frame(window: &mut Window, cx: &mut Context<Rosier>) {
    if !TRACE.with_borrow(|t| t.as_ref().is_some_and(|t| !t.pending.is_empty())) {
        return;
    }
    let view = cx.entity().downgrade();
    window.on_next_frame(move |window, cx| {
        let candidate = TRACE.with_borrow(|t| t.as_ref().filter(|t| t.held == 0).map(|t| t.seq));
        if let Some(seq) = candidate.filter(|_| view.read_with(cx, |r, _| settled(r)).unwrap_or(false)) {
            window.on_next_frame(move |window, cx| {
                let valid = view.read_with(cx, |r, _| settled(r)).unwrap_or(false);
                let end = Instant::now();
                TRACE.with_borrow_mut(|t| {
                    if let Some(t) = t
                        && valid
                        && t.seq == seq
                        && t.held == 0
                    {
                        for op in t.pending.drain(..) {
                            let line = format!(
                                "{{\"input\":{},\"ms\":{:.6},\"t\":{:.9},\"seq\":{}}}\n",
                                quote(&op.input),
                                end.duration_since(op.start).as_secs_f64() * 1000.0,
                                op.start.duration_since(t.start).as_secs_f64(),
                                op.seq
                            );
                            if let Err(e) = t.file.write_all(line.as_bytes()) {
                                eprintln!("optrace: {e}");
                            }
                        }
                    }
                });
                window.refresh();
            });
        }
        // Also poll when no normal notification is pending (e.g. held input).
        window.refresh();
    });
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[derive(Default)]
pub struct PaneTrace {
    generation: Option<u64>,
    book: Option<BookKey>,
    complete: bool,
    long: u32,
    sharpening: usize,
    video_epoch: Option<u64>,
}
pub fn reset(p: &mut Pane) {
    p.trace = PaneTrace::default();
}
pub fn decoded(r: &mut Rosier, ix: usize, ready: &Ready) {
    let book = r.book_view(ix).map(|(pages, rtl)| crate::viewer::book_key(&pages, rtl, ready.long, r.crop_margins));
    let p = &mut r.panes[ix];
    p.trace.generation = Some(p.generation);
    p.trace.book = book;
    p.trace.complete = ready.complete;
    p.trace.long = ready.long;
}
/// Whether pane `p` is decoding its picture again at a larger size.
pub fn sharpening(p: &Pane) -> bool {
    p.trace.sharpening != 0
}

pub fn sharpen_started(p: &mut Pane) {
    p.trace.sharpening += 1;
}
pub fn sharpen_finished(p: &mut Pane, long: u32, ok: bool) {
    p.trace.sharpening = p.trace.sharpening.saturating_sub(1);
    if ok {
        p.trace.long = long;
    }
}
pub fn video_received(p: &mut Pane, epoch: u64) {
    p.trace.generation = Some(p.generation);
    p.trace.video_epoch = Some(epoch);
}

pub fn no_prefetch() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("ROSIER_OPTRACE_NO_PREFETCH").is_some())
}

fn picture_ready(p: &Pane) -> bool {
    if p.shown != p.current() || p.trace.generation != Some(p.generation) || p.partial || p.frame.is_none() {
        return false;
    }
    let base = p.base(p.full.0 as f32, p.full.1 as f32);
    let need = (base.2.max(base.3) * p.zoom * p.px_size.0 as f32 / p.rect.2.max(1.0)).ceil() as u32;
    let need = need.min(p.full.0.max(p.full.1));
    // Detail is the viewer's full-resolution crop path. Never use
    // decoded_long here: it is advanced when a decode is *requested*.
    p.trace.long.min(crate::render_images::image_long(p.frame.as_ref().unwrap())) >= need || detail_ready(p)
}

fn detail_ready(p: &Pane) -> bool {
    let Some((image, crop)) = &p.detail else {
        return false;
    };
    if !p.wants_detail() || p.full_res.as_ref().is_none_or(|(i, _)| Some(*i) != p.current()) {
        return false;
    }
    let (_, _, w, h) = p.rect;
    let Some((wanted, size)) =
        crate::pane::visible_part(p.full, p.placement(), w, h, p.px_size.0 as f32 / w.max(1.0), p.enlarged())
    else {
        return false;
    };
    let actual = image.size(0);
    crop.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.00001)
        && i32::from(actual.width) as u32 >= size.0
        && i32::from(actual.height) as u32 >= size.1
}

fn spread_ready(p: &Pane, key: &BookKey) -> bool {
    p.frame.is_some()
        && p.trace.complete
        && p.trace.generation == Some(p.generation)
        && p.trace.book.as_ref().is_some_and(|k| k.0 == key.0 && k.1 == key.1 && k.3 == key.3 && p.trace.long >= key.2)
}

pub fn settled(r: &Rosier) -> bool {
    if !r.loaded || r.busy_reason().is_some() || r.strip_edge.0 != 0 {
        return false;
    }
    if r.screen == Screen::Browse
        && (r.rows_dirty
            || (!r.shown.is_empty() && r.thumbs.visible.is_empty())
            || r.thumbs.visible.iter().any(|&i| r.thumbs.needs(i)))
    {
        return false;
    }
    r.panes.iter().enumerate().all(|(ix, p)| {
        if p.trace.sharpening != 0
            || p.detail_busy
            || p.detail_again
            || p.full_res_loading.is_some()
            || p.fade_from.as_ref().is_some_and(|(_, at)| at.elapsed() < crate::app::FADE)
            || r.gliding(ix)
        {
            return false;
        }
        let Some(i) = p.current() else {
            return true;
        };
        if p.error.is_some() {
            return false;
        } // Failed media must not produce fast success samples.
        if let Some((_, pages)) = r.strip_visible(ix) {
            return !pages.is_empty()
                && pages.iter().all(|(_, _, w, h, image)| {
                    let Some(image) = image else {
                        return false;
                    };
                    let Some(source) = p.strip.iter().find(|s| std::sync::Arc::ptr_eq(&s.image, image)) else {
                        return false;
                    };
                    let scale = p.px_size.0 as f32 / p.rect.2.max(1.0);
                    crate::render_images::image_long(image)
                        >= (w.max(*h) * scale).ceil().min(source.full.0.max(source.full.1) as f32) as u32
                });
        }
        if let Some((pages, rtl)) = r.book_view(ix) {
            let key = crate::viewer::book_key(&pages, rtl, crate::viewer::page_long(p, pages.len()), r.crop_margins);
            return spread_ready(p, &key);
        }
        match r.lib.entries[i].kind {
            Kind::Image => picture_ready(p),
            Kind::Book => false,
            Kind::Video => {
                p.frame.is_some()
                    && p.trace.generation == Some(p.generation)
                    && p.video.as_ref().is_some_and(|v| p.trace.video_epoch == Some(v.trace.requested.load(SeqCst)))
            }
        }
    })
}

/// Each seek needs a SEEK → PLAYBACK_RESTART → rendered frame sequence.
/// Epochs travel with frames, so a queued pre-seek frame cannot satisfy it.
#[derive(Default)]
pub struct VideoTrace {
    requested: AtomicU64,
}
impl VideoTrace {
    pub fn request(&self) {
        if enabled() {
            self.requested.fetch_add(1, SeqCst);
        }
    }
}
#[derive(Default)]
pub struct VideoEpochs {
    seeking: Option<u64>,
    pub ready: u64,
}
impl VideoEpochs {
    pub fn event(&mut self, event: &crate::mpv::Event, trace: &VideoTrace) -> bool {
        match event {
            crate::mpv::Event::Seeking => self.seeking = Some(trace.requested.load(SeqCst)),
            crate::mpv::Event::Restarted => {
                if let Some(epoch) = self.seeking.take() {
                    self.ready = epoch;
                    return epoch > 0;
                }
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_strings_escape_controls_and_quotes() {
        assert_eq!(quote("a\n\"\\\t日本"), "\"a\\u000a\\\"\\\\\\u0009日本\"");
    }
    #[test]
    fn old_picture_and_requested_sharpen_are_not_ready() {
        let mut p = Pane::empty();
        p.frame = crate::render_images::to_render_image(crate::pixels::Bgra {
            width: 800,
            height: 600,
            pixels: vec![0; 800 * 600 * 4],
        });
        p.full = (4000, 3000);
        p.rect = (0.0, 0.0, 800.0, 600.0);
        p.px_size = (800, 600);
        p.items = vec![3];
        p.shown = Some(2);
        p.trace.generation = Some(p.generation);
        p.trace.long = 8000;
        assert!(!picture_ready(&p));
        p.shown = Some(3);
        p.decoded_long = 8000;
        p.trace.long = 100;
        assert!(!picture_ready(&p));
        sharpen_started(&mut p);
        sharpen_finished(&mut p, 2000, false);
        assert_eq!(p.trace.long, 100);
        sharpen_started(&mut p);
        sharpen_finished(&mut p, 2000, true);
        assert_eq!(p.trace.long, 2000);
        assert!(picture_ready(&p));
        p.trace.long = 799;
        assert!(!picture_ready(&p), "below the screen's required size");
        p.trace.long = 800;
        assert!(picture_ready(&p), "exactly sufficient");
        p.partial = true;
        assert!(!picture_ready(&p), "animation still decoding");
        p.partial = false;
        p.generation += 1;
        assert!(!picture_ready(&p), "old generation even with same entry");
        reset(&mut p);
        assert_eq!(p.trace.generation, None);
    }
    #[test]
    fn a_spread_must_match_every_page_and_direction() {
        let mut p = Pane::empty();
        p.frame =
            crate::render_images::to_render_image(crate::pixels::Bgra { width: 2, height: 1, pixels: vec![0; 8] });
        let key = (vec!["one.jpg".into(), "two.jpg".into()], true, 800, false);
        p.trace.book = Some(key.clone());
        p.trace.long = 800;
        p.trace.generation = Some(p.generation);
        p.trace.complete = true;
        assert!(spread_ready(&p, &key));
        let mut next = key.clone();
        next.0[1] = "three.jpg".into();
        assert!(!spread_ready(&p, &next));
        next = key.clone();
        next.1 = false;
        assert!(!spread_ready(&p, &next));
        next = key.clone();
        next.2 = 801;
        assert!(!spread_ready(&p, &next));
        next = key.clone();
        next.3 = true;
        assert!(!spread_ready(&p, &next), "cropped is another spread");
        p.trace.complete = false;
        assert!(!spread_ready(&p, &key));
    }
    #[test]
    fn seek_requires_restart_after_seeking() {
        let t = VideoTrace::default();
        t.requested.store(1, SeqCst);
        let mut e = VideoEpochs::default();
        assert!(!e.event(&crate::mpv::Event::Restarted, &t));
        assert_eq!(e.ready, 0);
        e.event(&crate::mpv::Event::Seeking, &t);
        assert_eq!(e.ready, 0);
        assert!(e.event(&crate::mpv::Event::Restarted, &t));
        assert_eq!(e.ready, 1);
        t.requested.store(2, SeqCst);
        assert_ne!(e.ready, t.requested.load(SeqCst));
    }
}

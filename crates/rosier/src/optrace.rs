//! Operation latency, from input over strict readiness to the painted frame.
//!
//! This module and all its call sites are for devtools builds and compiled out
//! of ordinary ones.
use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Instant;

use gpui::{Context, DispatchPhase, IntoElement, Styled, Window};

use crate::app::{Rosier, Screen};
use crate::pane::{BookKey, Pane, Ready};
use crate::viewer::Viewer;
use rosier_media::media::Kind;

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
    rosier_media::vtrace::ON.store(true, SeqCst);
    Ok(())
}

#[cfg_attr(target_os = "linux", expect(unsafe_code, reason = "a call of the C library"))]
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
        input(format!("key:{}", ev.keystroke.display(cx.platform_info().os)), window);
    })
    .detach();
}

/// Listens for input. It is painted before the body, so its capture listeners
/// see even consumed input.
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

/// Ends the operations under way once rosier has settled. Call it after
/// layout/paint, when the grid has recorded its visible tiles.
///
/// A second frame is forced, and the callback rechecks both readiness and the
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
    *p.trace_mut() = PaneTrace::default();
}
pub fn decoded(viewer: &mut Viewer, lib: &crate::library::Library, ix: usize, ready: &Ready) {
    let book = viewer.panes[ix].pages(lib).view().map(|(pages, rtl)| {
        crate::viewer::pages::book_key(&pages, rtl, ready.long, viewer.books.crops(lib, &viewer.panes[ix]))
    });
    let Some(p) = viewer.panes.get_mut(ix) else { return };
    let now = p.generation;
    p.trace_mut().generation = Some(now);
    p.trace_mut().book = book;
    p.trace_mut().complete = ready.complete;
    p.trace_mut().long = ready.long;
}
/// Whether pane `p` is decoding its picture again at a larger size.
pub fn sharpening(p: &Pane) -> bool {
    p.trace.sharpening != 0
}

pub fn sharpen_started(p: &mut Pane) {
    p.trace_mut().sharpening += 1;
}
pub fn sharpen_finished(p: &mut Pane, long: u32, ok: bool) {
    p.trace_mut().sharpening = p.trace.sharpening.saturating_sub(1);
    if ok {
        p.trace_mut().long = long;
    }
}
pub fn video_received(p: &mut Pane, epoch: u64) {
    let now = p.generation;
    p.trace_mut().generation = Some(now);
    p.trace_mut().video_epoch = Some(epoch);
}

pub fn no_prefetch() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("ROSIER_OPTRACE_NO_PREFETCH").is_some())
}

fn picture_ready(p: &Pane) -> bool {
    if p.screen.shown != p.current()
        || p.trace.generation != Some(p.generation)
        || p.screen.partial
        || p.screen.frame.is_none()
    {
        return false;
    }
    let base = p.view.base(p.view.full.0 as f32, p.view.full.1 as f32);
    let need = (base.2.max(base.3) * p.view.zoom * p.view.px_size.0 as f32 / p.view.rect.2.max(1.0)).ceil() as u32;
    let need = need.min(p.view.full.0.max(p.view.full.1));
    // Detail is the viewer's full-resolution crop path. Never use
    // decoded_long here: it is advanced when a decode is *requested*.
    p.screen.frame.as_ref().is_some_and(|f| p.trace.long.min(crate::render_images::image_long(f)) >= need)
        || detail_ready(p)
}

fn detail_ready(p: &Pane) -> bool {
    let Some((image, crop)) = &p.sharp.cut else {
        return false;
    };
    if !p.wants_detail() || p.sharp.whole.as_ref().is_none_or(|(i, _)| Some(*i) != p.current()) {
        return false;
    }
    let (_, _, w, h) = p.view.rect;
    let Some((wanted, size)) = crate::pane::visible_part(
        p.view.full,
        p.view.placement(),
        w,
        h,
        p.view.px_size.0 as f32 / w.max(1.0),
        p.enlarged(),
    ) else {
        return false;
    };
    let actual = image.size(0);
    crop.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.00001)
        && i32::from(actual.width) as u32 >= size.0
        && i32::from(actual.height) as u32 >= size.1
}

fn spread_ready(p: &Pane, key: &BookKey) -> bool {
    p.screen.frame.is_some()
        && p.trace.complete
        && p.trace.generation == Some(p.generation)
        && p.trace.book.as_ref().is_some_and(|k| k.0 == key.0 && k.1 == key.1 && k.3 == key.3 && p.trace.long >= key.2)
}

fn settled(r: &Rosier) -> bool {
    // Those of the tiles on screen are looked at below. The others are made
    // ahead, or are the filmstrip's, and nobody waits for them. Counted in,
    // steps in the player read 65 ms slower than they are, and the wheel over
    // a long list 140 ms.
    if !r.base.ingest.is_loaded()
        || r.busy_reason().is_some_and(|why| why != "thumbnails")
        // Those `busy_reason` names after the thumbnails.
        || r.viewer.magnifier.is_busy()
        || r.viewer.panes.iter().any(|p| p.around.making.busy || p.around.making.again)
        || r.viewer.slides()
    {
        return false;
    }
    if r.base.screen == Screen::Browse
        && (r.browser.grid.is_to_pack()
            || (!r.browser.tiles.shown().is_empty() && r.base.pictures.grid().visible.is_empty())
            || r.base.pictures.grid().visible.iter().any(|&i| r.base.pictures.grid().needs(i)))
    {
        return false;
    }
    r.viewer.panes.iter().enumerate().all(|(ix, p)| {
        if p.trace.sharpening != 0
            || p.sharp.making.busy
            || p.sharp.making.again
            || p.sharp.loading.is_some()
            || p.screen.fade_from.as_ref().is_some_and(|(_, at)| at.elapsed() < crate::app::FADE)
            || r.viewer.gliding(&r.base, ix)
        {
            return false;
        }
        let Some(i) = p.current() else {
            return true;
        };
        if p.notes.error.is_some() {
            return false;
        } // Failed media must not produce fast success samples.
        if let Some((_, pages)) = r.viewer.panes.pages(&r.base.lib, ix).and_then(|p| p.column().visible()) {
            return !pages.is_empty()
                && pages.iter().all(|(_, _, w, h, image)| {
                    let Some(image) = image else {
                        return false;
                    };
                    let Some(source) = p.reading.column.pages.iter().find(|s| std::sync::Arc::ptr_eq(&s.image, image))
                    else {
                        return false;
                    };
                    let scale = p.view.px_size.0 as f32 / p.view.rect.2.max(1.0);
                    crate::render_images::image_long(image)
                        >= (w.max(*h) * scale).ceil().min(source.full.0.max(source.full.1) as f32) as u32
                });
        }
        if let Some((pages, rtl)) = r.viewer.panes[ix].pages(&r.base.lib).view() {
            let key = crate::viewer::pages::book_key(
                &pages,
                rtl,
                crate::viewer::page_long(p, pages.len()),
                r.viewer.books.crops(&r.base.lib, &r.viewer.panes[ix]),
            );
            return spread_ready(p, &key);
        }
        match r.base.lib.entries()[i].kind {
            Kind::Image => picture_ready(p),
            Kind::Book => false,
            Kind::Video => {
                p.screen.frame.is_some()
                    && p.trace.generation == Some(p.generation)
                    && p.play
                        .video
                        .as_ref()
                        .is_some_and(|v| p.trace.video_epoch == Some(v.trace.requested.load(SeqCst)))
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::nr;
    #[test]
    fn json_strings_escape_controls_and_quotes() {
        assert_eq!(quote("a\n\"\\\t日本"), "\"a\\u000a\\\"\\\\\\u0009日本\"");
    }
    #[test]
    fn old_picture_and_requested_sharpen_are_not_ready() {
        let mut p = Pane::empty();
        p.state_mut().screen.frame = crate::render_images::to_render_image(rosier_media::pixels::Bgra {
            width: 800,
            height: 600,
            pixels: vec![0; 800 * 600 * 4],
        });
        p.state_mut().view.full = (4000, 3000);
        p.state_mut().view.rect = (0.0, 0.0, 800.0, 600.0);
        p.state_mut().view.px_size = (800, 600);
        p.state_mut().list.queue.items = vec![nr(3)];
        p.state_mut().screen.shown = Some(nr(2));
        p.state_mut().trace.generation = Some(p.generation);
        p.state_mut().trace.long = 8000;
        assert!(!picture_ready(&p));
        p.state_mut().screen.shown = Some(nr(3));
        p.state_mut().screen.decoded_long = 8000;
        p.state_mut().trace.long = 100;
        assert!(!picture_ready(&p));
        sharpen_started(&mut p);
        sharpen_finished(&mut p, 2000, false);
        assert_eq!(p.trace.long, 100);
        sharpen_started(&mut p);
        sharpen_finished(&mut p, 2000, true);
        assert_eq!(p.trace.long, 2000);
        assert!(picture_ready(&p));
        p.state_mut().trace.long = 799;
        assert!(!picture_ready(&p), "below the screen's required size");
        p.state_mut().trace.long = 800;
        assert!(picture_ready(&p), "exactly sufficient");
        p.state_mut().screen.partial = true;
        assert!(!picture_ready(&p), "animation still decoding");
        p.state_mut().screen.partial = false;
        p.state_mut().generation += 1;
        assert!(!picture_ready(&p), "old generation even with same entry");
        reset(&mut p);
        assert_eq!(p.trace.generation, None);
    }
    #[test]
    fn a_spread_must_match_every_page_and_direction() {
        let mut p = Pane::empty();
        p.state_mut().screen.frame = crate::render_images::to_render_image(rosier_media::pixels::Bgra {
            width: 2,
            height: 1,
            pixels: vec![0; 8],
        });
        let key = (vec!["one.jpg".into(), "two.jpg".into()], true, 800, false);
        p.state_mut().trace.book = Some(key.clone());
        p.state_mut().trace.long = 800;
        p.state_mut().trace.generation = Some(p.generation);
        p.state_mut().trace.complete = true;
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
        p.state_mut().trace.complete = false;
        assert!(!spread_ready(&p, &key));
    }
}

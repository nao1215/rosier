//! Putting a decoded picture on screen in a pane, the same for a file opened and for a view of a
//! book, and the motion of a motion photo that plays over it.

use gpui::Context;

use super::Viewer;
use super::work::{listen_for, run_for};
use crate::app::Rosier;
use crate::home::Home;
use crate::ingest::Ingest;
use crate::library::Library;
use crate::navigation::Navigation;
use crate::pane::{Pane, Ready};
use crate::prefs::Settings;
use crate::private_mode::PrivateMode;
use crate::record::Record;
use crate::render_images::to_render_image;
use crate::tagging::Tagging;
use crate::window::MainWindow;
use rosier_media::media::Kind;
use rosier_media::video::Video;

/// Puts the decoded picture `r` on screen in pane `ix`, for a file opened or a view of a book.
#[expect(clippy::too_many_arguments, reason = "it borrows each owner the pane's sight uses")]
pub(crate) fn show_ready(
    viewer: &mut Viewer,
    lib: &mut Library,
    settings: &Settings,
    record: &mut Record,
    nav: &Navigation,
    ingest: &mut Ingest,
    home: &Home,
    window: &mut MainWindow,
    tagging: &mut Tagging,
    ix: usize,
    r: Ready,
    cx: &mut Context<Rosier>,
) {
    #[cfg(feature = "devtools")]
    crate::optrace::decoded(viewer, lib, ix, &r);
    // For packaging/macos/check-open.sh.
    if let Some(path) = r.entry.and_then(|i| lib.path(i)) {
        log::info!("shows {}", crate::ingest::name_in_log(record.private(), lib, path));
    }
    let pane = &mut viewer.panes[ix];
    // A picture new on screen that says it is a 360° one (a sharper
    // decode of the same picture keeps the mode the user chose).
    let detect = pane.screen.shown != r.entry
        && pane.around.mode.is_none()
        && pane.reading.book.is_none()
        && pane.reading.layout.is_none();
    let (sphere, partial) = (r.sphere, r.partial);
    // Only a slideshow fades; a picture the user steps to shows at once.
    let fades = viewer.fade && pane.view.zoom <= 1.0 && pane.reading.auto_step;
    pane.put_up(r, fades);
    // Turned, an animation stays at its frame.
    if pane.turning.is_none() {
        pane.screen_mut().restart_frames();
    }
    viewer.refresh_glass(settings, ix, cx);
    // Zoom and pan in sync (Y): the new picture takes the view the other
    // panes show, instead of the fitted view a step starts from.
    if let Some(view) = viewer.panes.synced_view(ix) {
        viewer.panes[ix].view_mut().set(view);
    }
    // A view kept from the picture before (Z, or sync) may be panned
    // further than this one reaches past the pane, zoomed in or not:
    // keep it in view.
    viewer.panes[ix].view_mut().clamp_pan();
    // A locked, zoomed-in view, a fit that shows more than the pane, or a pane that grew
    // while it was read: decode the new picture as sharp as it is drawn, and cut its
    // full-size part past 8K.
    let sharpening =
        viewer.sight_of(lib, settings, record, nav, ingest, home, window, tagging, ix).sharpen_for_size(cx);
    if viewer.panes[ix].view.zoom > 1.0 || viewer.panes[ix].wants_detail() {
        viewer.sight_of(lib, settings, record, nav, ingest, home, window, tagging, ix).update_detail(cx);
    }
    // An animation shows its first frame at once; every frame follows.
    if partial && !sharpening {
        let long = viewer.panes[ix].screen.decoded_long;
        viewer.sharpen(lib, ix, long, cx);
    }
    if let Some(mode) = sphere.filter(|_| detect) {
        viewer.panes[ix].around_mut().mode = Some(mode);
        viewer.sight_of(lib, settings, record, nav, ingest, home, window, tagging, ix).apply_sphere(cx);
    } else if viewer.panes[ix].around.mode.is_some() {
        viewer.sight_of(lib, settings, record, nav, ingest, home, window, tagging, ix).update_sphere(cx);
    }
    if !viewer.panes[ix].motion.has && viewer.panes[ix].around.mode.is_none() {
        start_motion(&viewer.panes[ix], lib, record.private(), cx);
    }
    cx.notify();
}

/// Looks for the motion of the picture in pane `p` in the background and, for a motion photo,
/// plays it once over the still (muted).
pub(crate) fn start_motion(p: &Pane, lib: &Library, private: &PrivateMode, cx: &mut Context<Rosier>) {
    let Some(i) = p.current() else { return };
    let entry = &lib.entries()[i];
    if entry.kind != Kind::Image || p.reading.layout.is_some() {
        return;
    }
    let path = entry.path.clone();
    let turn = rosier_media::turn::of(&path);
    let keep = private.leaves(private.origin(), p.opened_private, lib, &path).is_some();
    run_for(
        p,
        cx,
        async move {
            rosier_media::motion::find(&path)
                .and_then(|c| rosier_media::motion::playable(&path, &c, &crate::dirs::motion_clips(), keep))
        },
        move |this, ix, clip, cx| {
            let p = &mut this.viewer.panes[ix];
            let Some(clip) = clip else { return };
            p.motion_mut().has = true;
            // Asked for twice while it was looked for, it plays once.
            if p.motion.video.is_some() {
                return;
            }
            let Ok((video, rx)) = Video::start(&clip, true, false, p.play.volume, 1.0, 0.0) else { return };
            video.set_target(p.view.px_size.0, p.view.px_size.1);
            video.set_turn(turn);
            p.motion_mut().video = Some(video);
            cx.notify();
            listen_for(&this.viewer.panes[ix], cx, rx, |this, ix, msg, cx| {
                let p = &mut this.viewer.panes[ix];
                match msg {
                    rosier_media::video::Msg::Frame { image: b, .. } => {
                        if let Some(image) = to_render_image(b) {
                            p.motion_mut().frame = Some(image);
                        }
                        cx.notify();
                        true
                    }
                    // Played once: back to the still.
                    _ => {
                        p.motion_mut().end();
                        cx.notify();
                        false
                    }
                }
            });
        },
    );
}

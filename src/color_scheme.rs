//! The desktop's light or dark preference on Linux and FreeBSD, read from the
//! XDG desktop portal. gpui reports "no preference" as light; rosier stays
//! dark then.

use std::sync::atomic::{AtomicBool, Ordering};

use ashpd::desktop::settings::{ColorScheme, Settings};
use futures_lite::StreamExt;
use gpui::{App, AsyncApp};

use crate::app::Rosier;

static PREFERS_LIGHT: AtomicBool = AtomicBool::new(false);

pub fn prefers_light() -> bool {
    PREFERS_LIGHT.load(Ordering::Relaxed)
}

/// Reads the preference, and again each time it changes. Without a portal,
/// rosier stays dark.
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        let Ok(settings) = Settings::new().await else {
            return;
        };
        if let Ok(scheme) = settings.color_scheme().await {
            show(scheme, cx);
        }
        let Ok(mut changes) = settings.receive_color_scheme_changed().await else {
            return;
        };
        while let Some(scheme) = changes.next().await {
            show(scheme, cx);
        }
    })
    .detach();
}

fn show(scheme: ColorScheme, cx: &mut AsyncApp) {
    let light = scheme == ColorScheme::PreferLight;
    PREFERS_LIGHT.store(light, Ordering::Relaxed);
    let _ = cx.update(|cx| {
        for window in cx.windows() {
            if let Some(rosier) = window.downcast::<Rosier>() {
                let _ = rosier.update(cx, |r, _, cx| r.system_scheme_changed(light, cx));
            }
        }
    });
}

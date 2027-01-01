#![cfg(target_arch = "wasm32")]

use std::{borrow::Cow, rc::Rc};

use gpui_platform_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen(start)]
pub fn start() {
    gpui_platform::web_init();
    // Headless Chrome can report WebGPU success and still present a blank canvas.
    let backend = match web_sys::window().and_then(|w| w.location().search().ok()).as_deref() {
        Some("?backend=auto") => WebBackendPreference::Auto,
        _ => WebBackendPreference::WebGl,
    };
    let platform = WebPlatform::new_with_backend_and_font_fallback(false, backend, CanvasFontFallback::EmojiAndCjk);
    gpui::Application::with_platform(Rc::new(platform)).run(|cx| {
        let font = include_bytes!("../fonts/IBMPlexSans-Regular.ttf");
        if let Err(error) = cx.text_system().add_fonts(vec![Cow::Borrowed(font)]) {
            web_sys::console::error_1(&error.to_string().into());
            return;
        }
        rosier_ui::open(cx, || {
            if let Some(status) =
                web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("status"))
            {
                status.set_text_content(Some("Rosier started."));
                let _ = status.set_attribute("hidden", "");
            }
        });
    });
}

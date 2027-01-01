//! The app menu in the macOS menu bar. Other systems have no such menu, and
//! nothing here runs there.

use gpui::{App, KeyBinding, Menu, MenuItem, actions};

use crate::app::Rosier;
use crate::i18n;

actions!(rosier, [Quit, OpenSettings]);

/// Adds the menu, Command+Q and Command+comma. macOS gives an app none of them
/// by itself.
pub(crate) fn init(cx: &mut App) {
    if cfg!(target_os = "macos") {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &OpenSettings, cx| {
            // The window that asks is not among the app's until it is done.
            cx.defer(|cx| {
                for window in cx.windows() {
                    if let Some(rosier) = window.downcast::<Rosier>() {
                        let _ = rosier.update(cx, |r, window, cx| {
                            window.activate_window();
                            r.overlays().open_settings(cx);
                        });
                    }
                }
            });
        });
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None), KeyBinding::new("cmd-,", OpenSettings, None)]);
        show(cx);
    }
}

/// Writes the menu in the language in use.
pub(crate) fn show(cx: &App) {
    if cfg!(target_os = "macos") {
        cx.set_menus([Menu::new(i18n::t("app.title")).items([
            MenuItem::action(i18n::t("app.settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(i18n::t("app.quit"), Quit),
        ])]);
    }
}

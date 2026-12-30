//! Design tokens. Every color, size and radius on screen comes from here.
//!
//! The chrome is graphite glass floating over a soft, blurred wash of whatever
//! is selected, so the color on screen comes from the media. One blue accent
//! marks selection and what is on, a red the favorites, nothing else. Spacing sits
//! on a 4px grid.
//!
//! The library, the first screen and the dialogs follow the system's light or
//! dark appearance. The viewer and everything drawn over pictures stay dark.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Rgba, WindowAppearance, rgb, rgba};

static LIGHT: AtomicBool = AtomicBool::new(false);

/// Sets the scheme the colors below return until the next call. Each
/// window sets it as it starts to draw.
pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

/// Whether the colors below are those of the light scheme now.
pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// The scheme `ROSIER_APPEARANCE` (`light` or `dark`) pins over the settings
/// and the system, for the screenshot tests.
pub fn pinned_light() -> Option<bool> {
    static PINNED: OnceLock<Option<bool>> = OnceLock::new();
    *PINNED.get_or_init(|| match std::env::var("ROSIER_APPEARANCE").as_deref() {
        Ok("light") => Some(true),
        Ok("dark") => Some(false),
        _ => None,
    })
}

/// Whether the system asks for light windows. On Linux and FreeBSD this is the
/// desktop's own preference, which leaves rosier dark when it states none.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn system_light(_: WindowAppearance) -> bool {
    crate::color_scheme::prefers_light()
}

/// Whether the system asks for light windows.
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn system_light(appearance: WindowAppearance) -> bool {
    matches!(appearance, WindowAppearance::Light | WindowAppearance::VibrantLight)
}

fn pick(dark: Rgba, light: Rgba) -> Rgba {
    if is_light() { light } else { dark }
}

/// Whether the desktop blurs what is behind the window (KDE Plasma on
/// Wayland, through the KWin blur protocol). Elsewhere the window stays
/// opaque and the glass floats over rosier's own blurred backdrop.
pub fn glass_window() -> bool {
    static G: OnceLock<bool> = OnceLock::new();
    *G.get_or_init(|| {
        std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"))
            && std::env::var_os("WAYLAND_DISPLAY").is_some()
    })
}

// ---- Graphite ramp ------------------------------------------------------

/// The window behind everything.
pub fn stage() -> Rgba {
    if glass_window() { pick(rgba(0x0f0f10a8), rgba(0xf2f2f4a8)) } else { board() }
}
/// The board's ground. Its window has nothing blurred behind it, so it is solid.
pub fn board() -> Rgba {
    pick(rgb(0x0f0f10), rgb(0xf2f2f4))
}
/// Laid over the blurred backdrop, darkening it (or lightening it in the
/// light scheme), so glass and text stay legible.
pub fn backdrop_scrim() -> Rgba {
    pick(rgba(0x0c0c0e78), rgba(0xf8f8fa88))
}
pub fn text() -> Rgba {
    pick(rgb(0xededed), rgb(0x1d1d1f))
}
pub fn text_dim() -> Rgba {
    pick(rgb(0xa1a1a6), rgb(0x48484e))
}
pub fn text_faint() -> Rgba {
    pick(rgb(0x85858b), rgb(0x5f5f66))
}
/// Hairlines, in primary text at ~8%.
pub fn line() -> Rgba {
    pick(rgba(0xededed14), rgba(0x1d1d1f1a))
}

// ---- Glass ---------------------------------------------------------------

/// Fill of a floating glass panel (sidebar, toolbar).
pub fn glass_fill() -> Rgba {
    pick(rgba(0x1c1c216b), rgba(0xffffffa6))
}
/// The pane holding the grid, in denser glass so tiles sit on calm ground.
pub fn glass_deep() -> Rgba {
    pick(rgba(0x111113a6), rgba(0xfbfbfc9e))
}
/// Edge of glass, a bright hairline like light caught on a rim. Light glass
/// catches more of it.
pub fn glass_edge() -> Rgba {
    pick(rgba(0xffffff1f), rgba(0xffffffcc))
}
/// Top-down sheen inside glass.
pub fn glass_sheen() -> Rgba {
    pick(rgba(0xffffff17), rgba(0xffffff8c))
}
/// Controls on glass: buttons, segments, rows.
pub fn raised() -> Rgba {
    pick(rgba(0xffffff0d), rgba(0x0000000a))
}
pub fn raised_hover() -> Rgba {
    pick(rgba(0xffffff1a), rgba(0x00000012))
}
/// The selected segment or row, in brighter glass.
pub fn raised_active() -> Rgba {
    pick(rgba(0xffffff24), rgba(0xffffffd9))
}
/// A part of a dialog set back from the rest, such as its column of pages.
pub fn sunken() -> Rgba {
    pick(rgba(0x00000033), rgba(0x0000000a))
}
/// A switch that is off, and its knob. One that is on has the accent.
pub fn switch_off() -> Rgba {
    pick(rgba(0xffffff24), rgba(0x0000002e))
}
pub fn switch_knob() -> Rgba {
    pick(rgb(0xc9c9ce), rgb(0xffffff))
}
/// The ring around a person's picture.
pub fn photo_rim() -> Rgba {
    pick(rgba(0xffffff30), rgba(0x00000024))
}
/// The title bar over the library's backdrop. It is the stage on dark, frosted
/// glass on light.
pub fn titlebar_glass() -> Rgba {
    pick(stage(), rgba(0xffffff59))
}
/// A slider's knob on chrome, and the rim that sets it off light glass.
pub fn knob() -> Rgba {
    pick(rgba(0xf4f4f8ff), rgba(0xffffffff))
}
pub fn knob_rim() -> Rgba {
    pick(rgba(0x00000000), rgba(0x00000073))
}

// ---- Accent and overlays ---------------------------------------------------

/// Says that what was typed will do.
pub fn good() -> Rgba {
    pick(rgb(0x5fd39a), rgb(0x1c7f4f))
}

/// The one accent, for selection and what is on. It is a blue of one hue, lighter in the
/// dark scheme and over pictures, where the deep one could not be told from what is behind.
pub fn accent() -> Rgba {
    pick(media_accent(), rgb(0x2a5caa))
}
pub fn accent_hover() -> Rgba {
    pick(media_accent_hover(), rgb(0x1f4a8c))
}
/// The accent of marks drawn over pictures, which is the dark scheme's in both.
pub fn media_accent() -> Rgba {
    rgb(0x588fe4)
}
fn media_accent_hover() -> Rgba {
    rgb(0x71a4f4)
}
/// The heart of a favorite, over pictures and on the bars.
pub fn heart() -> Rgba {
    rgb(0xef4444)
}
/// Stars of a rating, in warm gold apart from the red of favorites. They are
/// drawn over pictures, so they are the same in both schemes.
pub fn star() -> Rgba {
    rgb(0xf5c451)
}
pub fn accent_soft() -> Rgba {
    pick(rgba(0x588fe42e), rgba(0x2a5caa24))
}
/// Primary button, off-white on dark glass and the reverse on light glass. Its
/// text is the opposite.
pub fn primary() -> Rgba {
    pick(rgb(0xededed), rgb(0x1d1d1f))
}
pub fn primary_hover() -> Rgba {
    pick(rgb(0xffffff), rgb(0x3a3a3c))
}
pub fn on_primary() -> Rgba {
    pick(rgb(0x141415), rgb(0xffffff))
}
pub fn danger() -> Rgba {
    pick(rgb(0xe5484d), rgb(0xc42b30))
}
/// Scrim under text drawn over media, the same in both schemes.
pub fn scrim() -> Rgba {
    rgba(0x000000b8)
}
pub fn scrim_light() -> Rgba {
    rgba(0x0000007a)
}

// ---- Surfaces that open over the screen --------------------------------------

/// Dialogs and tooltips.
pub fn card() -> Rgba {
    pick(rgba(0x18181cf0), rgba(0xfafafcf0))
}
pub fn menu_fill() -> Rgba {
    pick(rgba(0x1c1c21f2), rgba(0xf7f7f9f2))
}
/// The dim laid over the screen behind a dialog.
pub fn modal_dim() -> Rgba {
    pick(rgba(0x000000a8), rgba(0x00000052))
}
/// Shadow under floating glass.
pub fn panel_shadow() -> Rgba {
    pick(rgba(0x00000059), rgba(0x00000024))
}
pub fn scrollbar() -> Rgba {
    pick(rgba(0xffffff50), rgba(0x00000038))
}
pub fn scrollbar_drag() -> Rgba {
    pick(rgba(0xffffffa0), rgba(0x00000070))
}

// ---- The drawings of the settings --------------------------------------------

/// The colors of a small tile drawn in the settings.
#[derive(Clone, Copy)]
pub struct Sketch {
    pub sky: Rgba,
    pub sun: Rgba,
    pub hills: Rgba,
    /// What a book lies on.
    pub shelf: Rgba,
    pub page: Rgba,
    pub lines: Rgba,
    /// A page being turned.
    pub leaf: Rgba,
    pub leaf_edge: Rgba,
}

/// A tile that moves (`moves`) stands out from those that rest, lighter in the
/// dark scheme and darker in the light one.
pub fn sketch(moves: bool) -> Sketch {
    let ink = |[dark, light]: [u32; 2], [dark_rest, light_rest]: [u32; 2]| {
        if moves { pick(rgb(dark), rgb(light)) } else { pick(rgb(dark_rest), rgb(light_rest)) }
    };
    Sketch {
        sky: ink([0xe3e3e6, 0x74747e], [0x747477, 0xd8d8dd]),
        sun: ink([0x737379, 0xf6f6f8], [0x47474d, 0xf6f6f8]),
        hills: ink([0x4a4a52, 0x35353c], [0x37373c, 0xb9b9c1]),
        shelf: ink([0x57575f, 0x5c5c66], [0x3c3c40, 0xd2d2d8]),
        page: ink([0xeaeaec, 0xffffff], [0x77777a, 0xf4f4f6]),
        lines: ink([0x95959d, 0x95959d], [0x545459, 0xcacad1]),
        leaf: rgb(0xffffff),
        leaf_edge: rgb(0x8a8a92),
    }
}

/// A small drawing of rosier's window, its back, its sidebar and the lines on
/// that.
pub fn window_sketch(light: bool) -> [Rgba; 3] {
    if light { [0xe9e9ed, 0xffffff, 0xb4b4bd] } else { [0x17171a, 0x303036, 0x6d6d76] }.map(rgb)
}

/// The pointer drawn over them, and its edge.
pub fn pointer_sketch() -> (Rgba, Rgba) {
    (rgb(0xffffff), rgb(0x202024))
}

// ---- Folder colors ------------------------------------------------------

/// A folder color, as macOS draws that tag color in the scheme shown.
pub fn folder_color(c: crate::folder_colors::Color) -> Rgba {
    use crate::folder_colors::Color;
    let (dark, light) = match c {
        Color::Gray => (0x98989d, 0x8e8e93),
        Color::Green => (0x30d158, 0x34c759),
        Color::Purple => (0xdb34f2, 0xcb30e0),
        Color::Blue => (0x0091ff, 0x0088ff),
        Color::Yellow => (0xffd600, 0xffcc00),
        Color::Red => (0xff4245, 0xff383c),
        Color::Orange => (0xff9230, 0xff8d28),
    };
    pick(rgb(dark), rgb(light))
}

// ---- Sizes (logical pixels, 4px grid) ---------------------------------------

pub const PILL_H: f32 = 48.0;
/// The most the search box is wide.
pub const SEARCH_W: f32 = 240.0;
/// Side of a filmstrip thumbnail at rest. `STRIP_GAP` is the gap between two.
pub const STRIP_SIDE: f32 = 56.0;
pub const STRIP_GLASS_H: f32 = STRIP_SIDE + 12.0;

/// Gap between floating panels and the window edge.
pub const GUTTER: f32 = 8.0;
pub const SIDEBAR_W: f32 = 240.0;
/// How narrow and how wide the sidebar can be dragged.
pub const SIDEBAR_MIN: f32 = 200.0;

/// The info panel's width in a pane wide enough for it.
pub const INFO_W: f32 = 260.0;
pub const SIDEBAR_MAX: f32 = 520.0;
/// A sidebar dragged narrower than this (past `SIDEBAR_MIN`) closes when let
/// go.
pub const SIDEBAR_CLOSE: f32 = 120.0;
/// The grid width a narrow window keeps by taking dragged width back from
/// the sidebar.
pub const GRID_MIN_W: f32 = 240.0;

/// The sidebar's width in a window `window_w` wide. It is the width set, less
/// what the grid needs in a narrow window, but never under the default width.
pub fn sidebar_fit(set: f32, window_w: f32) -> f32 {
    set.min((window_w - 3.0 * GUTTER - GRID_MIN_W).max(SIDEBAR_W))
}
/// Indent of the sidebar's folder rows right under a source, and the step
/// each level deeper adds (8 px, as in VS Code's Explorer).
pub const TREE_INDENT: f32 = 16.0;
pub const TREE_STEP: f32 = 8.0;

/// Indent of a folder row `depth` levels down (1 right under the source).
///
/// Every level steps, however deep, as in VS Code, so the depth always shows. A
/// deep name gets shorter instead, and a wider sidebar or the name's tooltip
/// shows the rest.
pub fn tree_indent(depth: usize) -> f32 {
    TREE_INDENT + TREE_STEP * depth.saturating_sub(1) as f32
}

/// The deepest indent a sidebar `sidebar_w` wide draws. Past it (19 levels
/// in a 240 px sidebar) a row's arrow, icon and count would leave the panel,
/// so they stay inside with no room left for the name.
pub fn tree_indent_max(sidebar_w: f32) -> f32 {
    // Margins (16), padding (16), icon (16), two gaps (16) and the count
    // (about 20).
    sidebar_w - 84.0
}
pub const TOOLBAR_H: f32 = 52.0;
pub const STATUS_H: f32 = 32.0;
pub const GRID_PAD: f32 = 12.0;
pub const TILE_GAP: f32 = 4.0;
/// Radius of panels. Those of controls and smaller things follow.
pub const R_PANEL: f32 = 16.0;
pub const RADIUS: f32 = 8.0;
pub const R_SMALL: f32 = 6.0;
/// Radius of menus that open over the screen.
pub const R_MENU: f32 = 12.0;
/// Radius of badges, check boxes and the small buttons that show on hover.
pub const R_BADGE: f32 = 4.0;
/// Radius of library tiles, barely rounded so the pictures keep their corners.
pub const R_TILE: f32 = 2.0;
pub const CONTROL_H: f32 = 32.0;
pub const ROW_H: f32 = 32.0;

/// The narrowest and widest tile the status bar slider gives.
pub const TILE_MIN: f32 = 110.0;
pub const TILE_MAX: f32 = 420.0;
pub const TILE_DEFAULT: f32 = 210.0;

#[cfg(test)]
mod tests {
    use super::tree_indent;

    #[test]
    fn every_level_steps_however_deep() {
        let at = (1..=12).map(tree_indent).collect::<Vec<_>>();
        assert_eq!(&at[..3], [16.0, 24.0, 32.0]);
        assert_eq!(at[11], 104.0, "the twelfth level is still a step right of the eleventh");
        assert_eq!(super::tree_indent_max(240.0), 156.0, "the 19th level of a 240 px sidebar is the last inside");
    }
}

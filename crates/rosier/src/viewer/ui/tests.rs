use super::wheel::from_pane_center;
use super::*;

/// Ctrl + wheel zooms around the point under the pointer. The pointer is in
/// window coordinates, the pane below a 36 px title bar, so the center of
/// the second row's pane is 36 px lower in the window.
#[test]
fn the_zoom_point_is_measured_below_the_title_bar() {
    let rect = (0.0, 300.0, 800.0, 300.0);
    let center = gpui::point(px(400.0), px(36.0 + 450.0));
    assert_eq!(from_pane_center(center, rect, 36.0), (0.0, 0.0));
    assert_eq!(from_pane_center(gpui::point(px(500.0), px(450.0)), rect, 0.0), (100.0, 0.0), "full screen");
}

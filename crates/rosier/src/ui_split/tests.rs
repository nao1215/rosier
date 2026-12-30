use super::wheel::from_pane_center;
use super::*;

#[test]
fn a_wheel_notch_is_one_step_and_touchpad_travel_adds_up() {
    let mut rest = 0.0;
    let lines = |y: f32| gpui::ScrollDelta::Lines(gpui::point(0.0, y));
    let pixels = |y: f32| gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(y)));
    assert_eq!(notches(&mut rest, &lines(3.0)), 1, "a notch is one step however many lines");
    assert_eq!(notches(&mut rest, &lines(-1.0)), -1);
    assert_eq!(notches(&mut rest, &lines(0.0)), 0);
    assert_eq!(notches(&mut rest, &pixels(-25.0)), 0);
    assert_eq!(notches(&mut rest, &pixels(-25.0)), 0);
    assert_eq!(notches(&mut rest, &pixels(-25.0)), -1, "75 px make one notch");
    assert_eq!(notches(&mut rest, &pixels(130.0)), 1, "-15 + 130 = 115: one notch, 55 left");
    assert_eq!(notches(&mut rest, &pixels(70.0)), 2, "55 + 70 = 125: two");
}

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

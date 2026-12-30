use super::place_in;
use crate::browser::Packing;
use crate::entries::nr;

/// Both anchors follow the list, or go with their file.
#[test]
fn the_tiles_kept_in_place_follow_the_list() {
    let mut packing = Packing::default();
    packing.anchor = Some((nr(4), 0.5, 10.0));
    packing.flow_anchor = Some((nr(3), 0.0, 2.0));
    packing.follow(|i| (i != 3).then_some(i + 1));
    assert_eq!((packing.anchor, packing.flow_anchor), (Some((nr(5), 0.5, 10.0)), None));
}

#[test]
fn a_place_is_read_once_all_of_it_is_there() {
    for early in ["", "11", "1100 7", "1100 770"] {
        assert_eq!(place_in(early), None, "{early:?}");
    }
    assert_eq!(place_in("1100 770\n"), Some((1100.0, 770.0)));
    assert_eq!(place_in("1100 770 \r\n"), Some((1100.0, 770.0)), "as cmd.exe writes it");
}

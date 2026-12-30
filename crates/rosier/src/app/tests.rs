use crate::entries::nr;
use std::collections::HashSet;

use super::marks::Unsaved;
use super::place_in;
use super::tiles::Packing;

/// A place taken off Continue watching goes with the file it was in.
#[test]
fn nothing_noted_of_a_file_outlives_it() {
    let watch = crate::db::Watch { position: 7.0, ..Default::default() };
    let mut unsaved = Unsaved::default();
    for id in [1, 2] {
        unsaved.note(Some((id, watch)));
        unsaved.heat.insert(id);
        unsaved.dropped.insert(id, 7.0);
    }
    unsaved.forget(&HashSet::from([1]));
    assert!(!unsaved.watch.contains_key(&1) && !unsaved.heat.contains(&1));
    assert_eq!(unsaved.dropped.keys().collect::<Vec<_>>(), [&2]);
    assert!(unsaved.watch.contains_key(&2) && unsaved.heat.contains(&2));
}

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

use super::*;

fn source(n: usize) -> Source {
    Source { path: format!("/p/{n}.jpg").into(), page: None }
}

fn new(source: Source, pixels: (u32, u32)) -> New {
    New { source, pixels, turn: 0, stamp: None }
}

fn with(n: usize) -> Board {
    let mut b = Board::default();
    let sizes = [(4000, 3000), (32, 32), (600, 1800), (8000, 1000), (1920, 1080)];
    b.add((0..n).map(|k| new(source(k), sizes[k % 5])).collect(), None, None);
    b
}

fn one(id: u64) -> HashSet<u64> {
    HashSet::from([id])
}

fn apart(b: &Board) -> bool {
    b.items().iter().enumerate().all(|(k, i)| b.items()[k + 1..].iter().all(|o| !o.meets((i.x, i.y, i.w, i.h))))
}

/// Twenty files dropped at once lie apart, move nothing, and one undo takes
/// off those twenty and nothing else.
#[test]
fn many_added_at_once_lie_apart_and_go_as_one_step() {
    let mut b = with(12);
    let before = b.items().to_vec();
    b.add((100..120).map(|k| new(source(k), (300, 200))).collect(), None, None);
    assert_eq!(b.items().len(), 32);
    assert_eq!(b.items()[..12], before[..]);
    assert!(apart(&b));
    assert!(b.undo());
    assert_eq!(b.items(), before);
    assert!(b.redo() && b.items().len() == 32);
}

/// An icon and a 50 MP photo are about as large as each other, in their own
/// shapes.
#[test]
fn a_new_picture_is_as_large_as_the_others() {
    let mut b = with(5);
    let areas: Vec<f32> = b.items().iter().map(|i| i.w * i.h).collect();
    assert!(areas.iter().all(|a| (a / areas[0] - 1.0).abs() < 0.01), "{areas:?}");
    assert!((b.items()[2].w / b.items()[2].h - 1.0 / 3.0).abs() < 0.01);
    // Once most are larger, so is the next.
    for id in 1..=5 {
        let i = b.item(id).unwrap().clone();
        b.drag_began();
        b.size_to(id, Corner { right: true, bottom: true }, (i.x + i.w * 2.0, i.y + i.h * 2.0));
        b.drag_ended();
    }
    let id = b.add(vec![new(source(9), (100, 100))], None, None)[0];
    let i = b.item(id).unwrap();
    assert!((i.w * i.h / (areas[0] * 4.0) - 1.0).abs() < 0.02);
}

#[test]
fn one_already_there_is_not_added_again() {
    let mut b = with(3);
    let before = b.items().to_vec();
    assert_eq!(b.add(vec![new(source(1), (10, 10))], None, None), vec![2]);
    assert_eq!(b.items(), before);
    // Two pages of a book are two pictures.
    let page = |page| Source { path: "/b.cbz".into(), page: Some(page) };
    assert_eq!(b.add(vec![new(page(12), (10, 20)), new(page(13), (10, 20))], None, None), vec![4, 5]);
}

/// Each corner sizes the picture in its shape while the one across stays.
#[test]
fn a_corner_sizes_a_picture_in_its_shape() {
    for corner in [(true, true), (false, true), (true, false), (false, false)] {
        let corner = Corner { right: corner.0, bottom: corner.1 };
        let mut b = with(1);
        let was = b.items()[0].clone();
        let across =
            |i: &Item| (if corner.right { i.x } else { i.x + i.w }, if corner.bottom { i.y } else { i.y + i.h });
        let to = (
            if corner.right { was.x + was.w * 1.5 } else { was.x - was.w * 0.5 },
            if corner.bottom { was.y + was.h * 1.5 } else { was.y - was.h * 0.5 },
        );
        b.drag_began();
        // Past the corner across it stops at the least size.
        b.size_to(1, corner, across(&was));
        assert!(b.items()[0].w.min(b.items()[0].h) >= LEAST - 0.01);
        b.size_to(1, corner, to);
        let now = &b.items()[0];
        assert!((now.w / was.w - 1.5).abs() < 0.001 && (now.w / now.h - was.w / was.h).abs() < 0.001);
        let (a, c) = (across(now), across(&was));
        assert!((a.0 - c.0).abs() < 0.01 && (a.1 - c.1).abs() < 0.01, "{corner:?}");
        assert!(b.drag_ended() && b.undo());
        assert_eq!(b.items()[0], was, "one step");
    }
}

/// Pictures can lie over one another. A drag moves those picked and is one step,
/// and one let go of where it began is none.
#[test]
fn a_drag_moves_the_picked_ones_anywhere() {
    let mut b = with(3);
    let (first, second) = (b.items()[0].clone(), b.items()[1].clone());
    assert!(b.drag_began());
    for k in 1..=10 {
        let part = k as f32 / 10.0;
        b.drag_to(&one(1), ((second.x - first.x) * part, (second.y - first.y) * part));
    }
    assert!(b.drag_ended() && !apart(&b));
    assert_eq!(b.at((second.x + 5.0, second.y + 5.0), true), Some(1), "the one moved is in front");
    assert!(b.restack(&one(1), false));
    assert_eq!(b.at((second.x + 5.0, second.y + 5.0), true), Some(2));
    assert!(b.undo() && b.undo());
    assert_eq!(b.item(1), Some(&*first));
    b.drag_began();
    b.drag_to(&one(3), (5.0, 0.0));
    b.drag_to(&one(3), (0.0, 0.0));
    assert!(!b.drag_ended());
    b.drag_began();
    b.drag_to(&one(1), (5.0, 0.0));
    b.drag_dropped();
    assert_eq!(b.item(1), Some(&*first));
}

/// With the padlock closed nothing moves, changes or goes away. New pictures
/// come in.
#[test]
fn a_closed_padlock_keeps_everything() {
    let mut b = with(4);
    b.add_note("hands", (0.0, 0.0, 90.0, 60.0), 1);
    b.locked = true;
    let before = b.items().to_vec();
    let all: HashSet<u64> = (1..=5).collect();
    assert!(!b.drag_began());
    b.drag_to(&all, (9.0, 9.0));
    b.size_to(1, Corner { right: true, bottom: true }, (900.0, 900.0));
    assert!(!b.drag_ended());
    assert!(!b.restack(&one(1), true) && !b.take_off(&all) && !b.empty() && !b.tidy(None));
    assert!(!b.set_note(5, "feet", 50.0) && !b.set_color(&one(5), 2, |_| 1.0));
    assert!(b.add_note("A", (0.0, 0.0, 50.0, 20.0), 0).is_none());
    assert!(!b.undo() && !b.redo() && !b.can_undo());
    assert_eq!(b.items(), before);
    assert_eq!(b.add(vec![new(source(50), (10, 10))], None, None), vec![6]);
    assert_eq!(b.items()[..5], before[..]);
}

/// Tidy up lays all in rows of one height, apart and in the order they were
/// added. Emptied by mistake, all of it comes back.
#[test]
fn tidy_and_empty_are_one_step_each() {
    let mut b = with(20);
    b.drag_began();
    b.drag_to(&(1..=20).collect(), (0.0, 0.0));
    b.drag_ended();
    assert!(b.tidy(None) && apart(&b));
    let h = b.items()[0].h;
    assert!(b.items().iter().all(|i| (i.h - h).abs() < 0.01));
    let (_, _, w, all_h) = b.bounds(None).unwrap();
    assert!((0.5..4.0).contains(&(w / all_h)), "{w} x {all_h}");
    let tidied = b.items().to_vec();
    assert!(!b.tidy(None), "nothing left to do");
    assert!(b.empty() && b.items().is_empty() && b.undo());
    assert_eq!(b.items(), tidied);
}

/// What is under the pointer stays there as the view zooms, and the whole board
/// fits the window.
#[test]
fn the_view_zooms_around_the_pointer() {
    let mut v = View { x: 40.0, y: -10.0, zoom: 0.7 };
    let under = v.on_board((300.0, 200.0));
    for by in [1.2, 1.2, 0.5, 90.0, 0.0001] {
        v.zoom_at((300.0, 200.0), by);
        let now = v.on_board((300.0, 200.0));
        assert!((now.0 - under.0).abs() < 0.1 && (now.1 - under.1).abs() < 0.1, "{by}");
    }
    let b = with(20);
    let all = b.bounds(None).unwrap();
    v.show(all, (800.0, 600.0));
    let (x, y, w, h) = v.on_screen(all);
    assert!(x >= 0.0 && y >= 0.0 && x + w <= 800.0 && y + h <= 600.0);
    assert_eq!(b.within(all, true).len(), 20);
}

/// Any run of steps undoes to the beginning and redoes to the end.
#[test]
fn every_step_undoes_and_redoes() {
    for seed in 0..40u64 {
        let mut n = seed * 7919 + 1;
        let mut next = |m: u64| {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (n >> 33) % m
        };
        let mut b = with(6);
        let mut seen = vec![b.items().to_vec()];
        for step in 0..60 {
            let id = next(12) + 1;
            let changed = match next(7) {
                0 => b.add(vec![new(source(step + 200), (next(900) as u32, next(900) as u32))], None, None).is_empty(),
                1 => b.restack(&one(id), next(2) == 0),
                2 => b.take_off(&one(id)),
                3 if next(2) == 0 => b.set_note(id, ["", "a", "b"][next(3) as usize], 50.0),
                3 => b.add_note("n", (next(900) as f32, next(900) as f32, 80.0, 60.0), 2).is_some(),
                4 => b.tidy(None),
                5 => {
                    b.drag_began();
                    b.size_to(id, Corner { right: next(2) == 0, bottom: next(2) == 0 }, (next(999) as f32, 9.0));
                    b.drag_ended()
                }
                _ => {
                    b.drag_began();
                    b.drag_to(&one(id), (next(99) as f32, next(99) as f32));
                    b.drag_ended()
                }
            };
            if changed || b.items() != seen.last().unwrap() {
                seen.push(b.items().to_vec());
            }
            assert!(b.items().iter().all(|i| i.w.is_finite() && i.w > 0.0 && i.h > 0.0));
        }
        let end = b.items().to_vec();
        for was in seen[..seen.len() - 1].iter().rev() {
            assert!(b.undo());
            assert_eq!(b.items(), was);
        }
        while b.redo() {}
        assert_eq!(b.items(), end);
    }
}

/// A picture that comes during a drag is a step of its own, and neither ending the
/// drag nor giving it up takes it away or covers it.
#[test]
fn a_picture_comes_during_a_drag() {
    let mut b = with(2);
    let before = b.items().to_vec();
    b.drag_began();
    b.drag_to(&one(1), (5000.0, 0.0));
    b.add(vec![new(source(11), (300, 200))], None, None);
    b.drag_dropped();
    assert!(apart(&b));
    assert_eq!((b.items().len(), &b.items()[..2]), (3, &before[..]));
    b.drag_began();
    b.drag_to(&one(1), (500.0, 0.0));
    b.add(vec![new(source(13), (300, 200))], None, None);
    assert!(!b.undo() && !b.take_off(&one(2)), "not in the middle of a drag");
    assert!(b.drag_ended() && b.undo());
    assert_eq!((b.item(1), b.items().len()), (Some(&*before[0]), 4));
    assert!(b.undo() && b.items().len() == 3 && b.undo());
    assert_eq!(b.items(), before);
    assert!(b.redo() && b.items().len() == 3);
}

/// A picture that is another file now has that one's shape, around the same
/// middle, and none is there twice.
#[test]
fn a_found_file_takes_its_own_shape() {
    let mut b = with(3);
    let was = b.items()[0].clone();
    assert!(!b.relink(1, new(source(1), (10, 10))), "it is there already");
    assert!(b.relink(1, new(source(70), (500, 1000))));
    let i = b.item(1).unwrap();
    assert_eq!(i.source, Some(source(70)));
    assert!((i.w / i.h - 0.5).abs() < 0.01 && (i.w * i.h / (was.w * was.h) - 1.0).abs() < 0.01);
    assert!((i.x + i.w / 2.0 - was.x - was.w / 2.0).abs() < 0.1);
    assert!(b.undo());
    assert_eq!(b.items()[0], was);
}

/// A note stays on its part of a picture as another file takes its place, also one of another
/// shape.
#[test]
fn a_found_file_keeps_the_note_on_its_part() {
    let mut b = with(1);
    let was = b.items()[0].clone();
    let note = b.add_note("here", (was.x + was.w * 0.1 - 5.0, was.y + was.h * 0.5 - 5.0, 10.0, 10.0), 0).unwrap();
    assert!(b.relink(1, new(source(70), (500, 1000))));
    let (i, n) = (b.item(1).unwrap(), b.item(note).unwrap());
    assert!(
        ((n.x + 5.0 - i.x) / i.w - 0.1).abs() < 0.01 && ((n.y + 5.0 - i.y) / i.h - 0.5).abs() < 0.01,
        "{i:?} {n:?}"
    );
}

/// A few pictures laid in rows do not come to lie over those left out.
#[test]
fn tidying_a_few_covers_no_other() {
    for n in [4, 9, 20] {
        let mut b = with(n);
        let few: HashSet<u64> = (1..=n as u64).filter(|id| id % 2 == 1).collect();
        assert!(b.tidy(Some(&few)));
        assert!(apart(&b), "{n}");
        assert!(!b.tidy(Some(&few)));
    }
}

/// Three hundred files of one shape find their places without looking through
/// what is taken each time.
#[test]
fn three_hundred_at_once_find_their_places() {
    let mut b = Board::default();
    let began = std::time::Instant::now();
    b.add((0..300).map(|k| new(source(k), (400, 300))).collect(), None, None);
    assert!(apart(&b) && b.items().len() == 300);
    assert!(began.elapsed() < std::time::Duration::from_secs(2), "{:?}", began.elapsed());
}

/// A picture added goes where it is seen, and the view and the others stay. Without
/// room it lies on the others, a little apart from the last.
#[test]
fn a_new_picture_is_seen_without_moving_the_view() {
    let mut b = with(1);
    let part = (-500.0, -400.0, 1000.0, 800.0);
    let seen =
        |i: &Item| i.x >= part.0 && i.y >= part.1 && i.x + i.w <= part.0 + part.2 && i.y + i.h <= part.1 + part.3;
    for k in 10..30 {
        b.add(vec![new(source(k), (400, 300))], Some(part), None);
        assert!(seen(b.items().last().unwrap()), "{k}");
    }
    let places: Vec<_> = b.items().iter().map(|i| (i.x as i32, i.y as i32)).collect();
    assert!(places.iter().enumerate().all(|(k, p)| !places[k + 1..].contains(p)), "{places:?}");
    // Many at once lie apart, past the edge too.
    let mut b = with(1);
    b.add((0..30).map(|k| new(source(k + 50), (400, 300))).collect(), Some(part), None);
    assert!(apart(&b));
}

/// One let go of somewhere goes there, over another too.
#[test]
fn a_picture_goes_where_it_is_let_go_of() {
    let mut b = with(2);
    let part = (-500.0, -400.0, 1000.0, 800.0);
    let id = b.add(vec![new(source(99), (400, 300))], Some(part), Some((7.0, 9.0)))[0];
    let i = b.item(id).unwrap();
    assert!((i.x + i.w / 2.0 - 7.0).abs() < 0.1 && (i.y + i.h / 2.0 - 9.0).abs() < 0.1);
    assert_eq!(b.items().last().unwrap().id, id);
}

/// The rest of several let go of near an edge is in sight, and past what there is room
/// for it lies apart all the same.
#[test]
fn several_let_go_of_stay_in_sight() {
    let part = (0.0, 0.0, 540.0, 620.0);
    let seen = |i: &Arc<Item>| i.x >= 0.0 && i.y >= 0.0 && i.x + i.w <= part.2 && i.y + i.h <= part.3;
    let mut b = Board::default();
    b.add((0..4).map(|k| new(source(k), (300, 200))).collect(), Some(part), Some((270.0, 150.0)));
    assert!(b.items().iter().all(seen) && apart(&b), "{:?}", b.items());
    // The one held is where it was let go of, as far as the others leave it there.
    let mut wide = Board::default();
    let large = (0.0, 0.0, 1600.0, 1200.0);
    wide.add((0..3).map(|k| new(source(k), (300, 200))).collect(), Some(large), Some((600.0, 500.0)));
    let i = &wide.items()[0];
    assert!((i.x + i.w / 2.0 - 600.0).abs() < 0.1 && (i.y + i.h / 2.0 - 500.0).abs() < 0.1, "{i:?}");
    b.add((4..40).map(|k| new(source(k), (300, 200))).collect(), Some(part), Some((270.0, 450.0)));
    assert_eq!(b.items().len(), 40);
    // Without room in sight the one held goes where it is let go of, over others too.
    let others: Vec<Arc<Item>> = b.items().iter().filter(|i| i.id != 5).cloned().collect();
    assert!(apart(&Board { items: others, ..Board::default() }));
}

/// The view moves no further than it has to.
#[test]
fn the_view_moves_as_little_as_it_can() {
    let size = (1000.0, 800.0);
    let mut v = View { x: 0.0, y: 0.0, zoom: 1.0 };
    v.reveal((10.0, 10.0, 300.0, 200.0), size);
    assert_eq!(v, View { x: 0.0, y: 0.0, zoom: 1.0 });
    v.reveal((900.0, 10.0, 300.0, 200.0), size);
    assert_eq!((v.y, v.zoom), (-14.0, 1.0));
    assert!((v.x - 224.0).abs() < 0.1, "{v:?}");
    // Too large for the window, it shows with all that was seen.
    let seen = v.seen(size);
    v.reveal((0.0, 0.0, 5000.0, 200.0), size);
    let (x, y, w, h) = v.on_screen(seen);
    assert!(x >= 0.0 && y >= 0.0 && x + w <= size.0 && y + h <= size.1);
}

/// A note stuck on a picture goes where that goes, and one beside it stays. It takes
/// any shape, and goes when it is left empty.
#[test]
fn a_note_goes_with_its_picture() {
    let mut b = with(3);
    let (first, third) = (b.items()[0].clone(), b.items()[2].clone());
    let on = |i: &Item| (i.x + 10.0, i.y + 10.0, 80.0, 40.0);
    let (a, c) = (b.add_note(" eyes\nblue \n", on(&first), 4).unwrap(), b.add_note("x", on(&third), 0).unwrap());
    assert_eq!((b.item(a).unwrap().note.as_str(), b.item(a).unwrap().color), (" eyes\nblue", 4));
    assert_eq!(b.stuck_on(&one(1)), one(a));
    let was = b.item(c).unwrap().clone();
    b.drag_began();
    b.drag_to(&one(1), (40.0, 900.0));
    assert!(b.drag_ended());
    assert_eq!((b.item(a).unwrap().x, b.item(a).unwrap().y), (first.x + 50.0, first.y + 910.0));
    assert_eq!(b.item(c), Some(&was));
    assert_eq!(b.at((first.x + 60.0, first.y + 920.0), true), Some(a), "still over its picture");
    // Moved off, it is on its own.
    b.drag_began();
    b.drag_to(&one(a), (0.0, 5000.0));
    b.drag_ended();
    assert!(b.stuck_on(&one(1)).is_empty());
    b.drag_began();
    b.size_to(a, Corner { right: true, bottom: true }, (b.item(a).unwrap().x + 300.0, b.item(a).unwrap().y + 1.0));
    b.drag_ended();
    assert_eq!((b.item(a).unwrap().w, b.item(a).unwrap().h), (300.0, NOTE_LEAST.1));
    assert!(b.set_note(a, "longer", 77.0) && b.item(a).unwrap().h == 77.0);
    assert!(b.set_color(&one(a), 2, |_| 1.0) && !b.set_color(&one(1), 2, |_| 1.0));
    let h = b.item(a).unwrap().h;
    assert!(b.set_color(&one(a), CLEAR, |i| i.note.len() as f32 + 40.0) && b.item(a).unwrap().h == 46.0);
    assert!(b.undo() && b.item(a).unwrap().h == h);
    assert!(b.set_note(a, " \n", 0.0) && b.item(a).is_none() && b.undo());
    assert_eq!(b.item(a).unwrap().note, "longer");
}

/// Gives picture `id` as it is now that shape.
fn shape(b: &mut Board, id: u64, pixels: (u32, u32)) -> bool {
    let of = b.item(id).map(|i| (i.source.clone().unwrap(), i.stamp)).unwrap();
    b.shape_as(id, &of, pixels)
}

/// A page that is read only after the user went back to the one before does not give that its shape.
#[test]
fn a_page_read_late_shapes_no_other() {
    let page = |page| Source { path: "/b.cbz".into(), page: Some(page) };
    let mut b = Board::default();
    b.add(vec![new(page(0), (10, 20))], None, None);
    let was = b.items().to_vec();
    assert!(b.turn_to(1, 1));
    let wide = (page(1), b.item(1).unwrap().stamp);
    assert!(b.undo() && !b.shape_as(1, &wide, (200, 100)));
    assert_eq!(b.items(), was);
    // There again, it has its own.
    assert!(b.redo() && b.item(1).unwrap().w > b.item(1).unwrap().h);
}

/// Pages of a book are turned where it lies, as one step. None is there twice.
#[test]
fn a_book_is_turned_where_it_lies() {
    let page = |page| Source { path: "/b.cbz".into(), page: Some(page) };
    let mut b = Board::default();
    b.add(vec![new(page(0), (10, 20)), new(page(3), (10, 20)), new(source(1), (10, 20))], None, None);
    let was = b.items().to_vec();
    assert!(b.turn_to(1, 1) && b.turn_to(1, 2) && !b.turn_to(1, 3) && b.turn_to(1, 4));
    assert_eq!(b.item(1).unwrap().source, Some(page(4)));
    assert!(shape(&mut b, 1, (200, 100)) && b.item(1).unwrap().w > b.item(1).unwrap().h);
    assert!(b.undo());
    assert_eq!(b.items(), was);
    assert!(!b.turn_to(3, 1), "no book");
}

/// A page that was read only after the next step has its right shape there too, when
/// that step is undone.
#[test]
fn undo_brings_no_page_in_the_shape_of_another() {
    let page = |page| Source { path: "/b.cbz".into(), page: Some(page) };
    let mut b = Board::default();
    b.add(vec![new(page(0), (10, 20)), new(source(1), (10, 20))], None, None);
    assert!(b.turn_to(1, 1));
    b.drag_began();
    b.drag_to(&one(2), (30.0, 0.0));
    assert!(b.drag_ended() && shape(&mut b, 1, (20, 10)));
    assert!(b.undo());
    let of = |b: &Board| b.item(1).unwrap().w / b.item(1).unwrap().h;
    assert!((of(&b) - 2.0).abs() < 0.01);
    assert!(b.undo());
    assert!((of(&b) - 0.5).abs() < 0.01, "the page before is as it was");
}

/// Pictures with notes on them stay once they are tidied up.
#[test]
fn tidying_twice_is_tidying_once() {
    let mut b = with(3);
    let i = b.item(1).unwrap().clone();
    b.add_note("a", (i.x + i.w * 0.3, i.y + i.h * 0.3, i.w * 0.4, i.h * 0.4), 0).unwrap();
    let two: HashSet<u64> = [1, 2].into();
    b.tidy(Some(&two));
    let was = b.items().to_vec();
    assert!(!b.tidy(Some(&two)), "{was:?} {:?}", b.items());
    // One that gets much smaller keeps its note, which is at its corner.
    let mut b = with(2);
    Arc::make_mut(&mut b.items[0]).w = 1000.0;
    Arc::make_mut(&mut b.items[0]).h = 1000.0;
    Arc::make_mut(&mut b.items[1]).x = 1100.0;
    let i = b.item(1).unwrap().clone();
    b.add_note("a", (i.x + 790.0, i.y + 840.0, 170.0, 110.0), 0).unwrap();
    assert!(b.tidy(Some(&two)) && b.stuck_on(&one(1)) == one(3));
    assert!(!b.tidy(Some(&two)));
}

/// Notes that are not seen are not picked, and a picture says what lies over it. A
/// renamed file is followed on the steps to undo as well.
#[test]
fn what_is_hidden_is_left_alone() {
    let mut b = with(1);
    let i = b.item(1).unwrap().clone();
    let (r, small) = ((i.x, i.y, i.w, i.h), (i.x + 5.0, i.y + 5.0, 60.0, 40.0));
    let note = b.add_note("a", small, 0).unwrap();
    assert_eq!((b.within(r, false).len(), b.within(r, true).len()), (1, 2));
    assert!(b.covered(1, small, true) && !b.covered(1, small, false) && !b.covered(note, small, true));
    let (from, to) = (i.source.unwrap().path, PathBuf::from("/Other.PNG"));
    let renamed = HashMap::from([(from.as_path(), to.as_path())]);
    assert!(b.renamed(&renamed) && !b.renamed(&renamed) && b.undo());
    assert_eq!(b.item(1).unwrap().source.as_ref().unwrap().path, to);
}

/// Turned, a picture keeps its middle and its note the part it is on. Four turns and
/// two mirrors are none, and each is one step.
#[test]
fn pictures_are_turned_where_they_lie() {
    let mut b = with(1);
    let i = b.item(1).unwrap().clone();
    // At the upper left.
    b.add_note("a", (i.x + 4.0, i.y + 4.0, 40.0, 20.0), 0).unwrap();
    let was = b.items().to_vec();
    assert!(b.turn(&one(1), 1));
    let now = b.item(1).unwrap().clone();
    assert!((now.w, now.h, now.turn) == (i.h, i.w, 1) && now.middle() == i.middle());
    let note = b.item(2).unwrap().middle();
    assert!(note.0 > now.middle().0 && note.1 < now.middle().1, "it is at the upper right");
    assert_eq!(b.stuck_on(&one(1)), one(2));
    assert!(b.turn(&one(1), rosier_media::turn::MIRROR) && b.item(2).unwrap().middle().0 < now.middle().0);
    assert!(b.undo() && b.undo());
    assert_eq!(b.items(), was);
    for by in [1, 1, rosier_media::turn::MIRROR, 1, rosier_media::turn::MIRROR, 3] {
        assert!(b.turn(&one(1), by));
    }
    assert_eq!(b.item(1).unwrap().turn, 0);
    assert!(!b.turn(&one(2), 1), "a note is not turned");
    assert!(b.toggle_gray(&[1, 2].into()) && b.is_gray(&one(1)) && !b.item(2).unwrap().gray);
    assert!(b.toggle_gray(&one(1)) && !b.is_gray(&one(1)) && !b.is_gray(&one(2)));
}

/// A page read again is no other shape for the steps in which it was turned otherwise.
#[test]
fn each_step_has_the_shape_of_its_turn() {
    let mut b = Board::default();
    b.add(vec![new(Source { path: "/p/a.cbz".into(), page: Some(0) }, (600, 900))], None, None);
    let was = b.items().to_vec();
    assert!(b.turn(&one(1), 1));
    assert!(!shape(&mut b, 1, (600, 900)), "it has it");
    assert!(b.undo());
    assert_eq!(b.items(), was);
    assert!(b.redo() && shape(&mut b, 1, (600, 600)) && b.undo());
    let i = b.item(1).unwrap();
    assert!((i.w - i.h).abs() < 0.01);
}

/// A note right on the edge of a picture stays on it through a mirror and back, and many
/// notes on many pictures are no wait.
#[test]
fn notes_go_with_a_picture_from_its_edge() {
    let mut b = with(1);
    let i = b.item(1).unwrap().clone();
    b.add_note("a", (i.x - 20.0, i.y + 4.0, 40.0, 20.0), 0).unwrap();
    let was = b.items().to_vec();
    for _ in 0..2 {
        assert!(b.turn(&one(1), rosier_media::turn::MIRROR));
        assert_eq!(b.stuck_on(&one(1)), one(2));
    }
    for (a, b) in b.items().iter().zip(&was) {
        assert!((a.x - b.x).abs() < 0.1 && (a.y - b.y).abs() < 0.1 && a.turn == b.turn);
    }
    let mut b = with(1000);
    for i in b.items().to_vec() {
        b.add_note("a", (i.x + 4.0, i.y + 4.0, 20.0, 10.0), 0).unwrap();
    }
    let all: HashSet<u64> = b.items().iter().map(|i| i.id).collect();
    // It takes 37 ms here and 1.1 s in the unoptimized test build on a busy macOS runner. The
    // cost grows with the square of the notes; a cube would take tens of seconds.
    let began = std::time::Instant::now();
    assert!(b.turn(&all, 1));
    assert!(began.elapsed() < std::time::Duration::from_secs(5), "{:?}", began.elapsed());
}

/// A note stays with the picture it was stuck on, as that is sized or the text grows.
#[test]
fn a_note_keeps_to_its_picture() {
    let mut b = with(2);
    let i = b.item(1).unwrap().clone();
    let note = b.add_note("mine", (i.x + i.w * 0.6, i.y + i.h * 0.6, 60.0, 40.0), 0).unwrap();
    let on = |b: &Board| {
        let (i, n) = (b.item(1).unwrap(), b.item(note).unwrap());
        ((n.middle().0 - i.x) / i.w, (n.middle().1 - i.y) / i.h)
    };
    let was = on(&b);
    b.drag_began();
    b.size_to(1, Corner { right: true, bottom: true }, (i.x + i.w / 3.0, i.y + i.h / 3.0));
    b.drag_ended();
    let now = on(&b);
    assert!((was.0 - now.0).abs() < 0.01 && (was.1 - now.1).abs() < 0.01, "{was:?} {now:?}");
    // Longer than the picture.
    b.set_note(note, "one\ntwo\nthree", 900.0);
    let (x, y) = (b.item(note).unwrap().x, b.item(note).unwrap().y);
    b.drag_began();
    b.drag_to(&one(1), (100.0, 50.0));
    b.drag_ended();
    assert_eq!((b.item(note).unwrap().x, b.item(note).unwrap().y), (x + 100.0, y + 50.0));
    let mut again = Board::with(b.items().to_vec(), b.view, false);
    again.turn(&one(1), 1);
    assert_ne!((again.item(note).unwrap().x, again.item(note).unwrap().y), (x + 100.0, y + 50.0));
    // Taken off and put down elsewhere it stays there.
    b.drag_began();
    b.drag_to(&one(note), (5000.0, 5000.0));
    b.drag_ended();
    let there = b.item(note).unwrap().x;
    b.drag_began();
    b.drag_to(&one(1), (10.0, 0.0));
    b.drag_ended();
    assert_eq!(b.item(note).unwrap().x, there);
    // Without its picture it is no other's, whatever number that gets.
    let mut b = with(1);
    let i = b.item(1).unwrap().clone();
    let note = b.add_note("mine", (i.x, i.y, 60.0, 40.0), 0).unwrap();
    b.take_off(&one(1));
    assert_eq!(b.stuck().count(), 0);
    b.undo();
    assert_eq!(b.stuck().collect::<Vec<_>>(), [(note, 1)]);
}

/// Pages turned one after another take no older step away.
#[test]
fn turning_pages_forgets_no_step() {
    let mut b = Board::default();
    b.add(
        vec![New { source: Source { page: Some(0), ..source(0) }, pixels: (3, 4), turn: 0, stamp: None }],
        None,
        None,
    );
    while b.undo.len() < STEPS - 1 {
        b.restack(&one(1), true);
        b.turn(&one(1), 1);
    }
    for page in 1..6 {
        b.turn_to(1, page);
    }
    assert_eq!(b.undo.len(), STEPS);
    b.turn_to(1, 0);
    assert_eq!(b.undo.len(), STEPS - 1);
}

/// How long a step takes on a large board: `ROSIER_BOARD_TIMES=1 cargo test --release
/// time_of_a_step -- --nocapture`.
#[test]
fn time_of_a_step() {
    if std::env::var_os("ROSIER_BOARD_TIMES").is_none() {
        return;
    }
    let mut b = with(2000);
    b.tidy(None);
    let all: HashSet<u64> = b.items.iter().map(|i| i.id).collect();
    for i in b.items.clone().iter().take(300) {
        b.add_note("a note of a few words", (i.x + 5.0, i.y + 5.0, 60.0, 40.0), 1);
    }
    let timed = |what: &str, n: u32, f: &mut dyn FnMut()| {
        let began = std::time::Instant::now();
        (0..n).for_each(|_| f());
        println!("{what}: {:.3} ms", began.elapsed().as_secs_f64() * 1000.0 / f64::from(n));
    };
    b.drag_began();
    let mut k = 0.0;
    timed("one dragged", 50, &mut || {
        k += 1.0;
        b.drag_to(&one(7), (k, k));
    });
    timed("all dragged", 20, &mut || {
        k += 1.0;
        b.drag_to(&all, (k, k));
    });
    b.drag_ended();
    let around = b.bounds(None).unwrap();
    timed("a band over all", 50, &mut || assert!(b.within(around, true).len() > 2000));
    timed("one turned", 50, &mut || assert!(b.turn(&one(7), 1)));
    timed("all turned", 5, &mut || assert!(b.turn(&all, 1)));
    timed("kept", 50, &mut || _ = b.settled().to_vec());
}

/// The size in pixels of what each source shows, which are not all of one shape.
fn pixels_of(s: &Source) -> (u32, u32) {
    let k = s.path.to_string_lossy().bytes().map(usize::from).sum::<usize>() + s.page.unwrap_or(0) * 3;
    [(400, 300), (300, 400), (1600, 200), (90, 1100), (500, 500)][k % 5]
}

/// `(x, y, w, h)` of all that lies on `b`, by its number.
fn places(items: &[Arc<Item>]) -> HashMap<u64, Rect> {
    items.iter().map(|i| (i.id, (i.x, i.y, i.w, i.h))).collect()
}

fn same_places(a: &[Arc<Item>], b: &[Arc<Item>], slack: f32) -> bool {
    let (a, b) = (places(a), places(b));
    let near = |p: &Rect, q: &Rect| {
        [(p.0, q.0), (p.1, q.1), (p.2, q.2), (p.3, q.3)].iter().all(|(p, q)| (p - q).abs() <= slack)
    };
    a.len() == b.len() && a.iter().all(|(id, r)| b.get(id).is_some_and(|q| near(r, q)))
}

/// The laws of a board, held to over random runs of all that can be done to it.
///
/// Undo is the inverse of every step and Redo that of Undo. Each step undone changes
/// something. With the padlock closed only new pictures come. What is kept knows
/// nothing of a drag. A picture always has the shape of what it shows, and is there once.
#[test]
fn the_laws_of_a_board_hold() {
    let seeds = std::env::var("ROSIER_BOARD_LAWS").ok().and_then(|s| s.parse().ok()).unwrap_or(150u64);
    for seed in 0..seeds {
        let mut rng = crate::queue::Rng::of(seed + 1);
        let mut next = |m: usize| rng.below(m);
        let mut b = Board::default();
        let mut done: Vec<String> = Vec::new();
        for _ in 0..120 {
            let before = b.items.clone();
            let steps = b.undo.len();
            let some: HashSet<u64> = b.items.iter().map(|i| i.id).filter(|_| next(3) == 0).collect();
            let one = if b.items.is_empty() { 0 } else { b.items[next(b.items.len())].id };
            let (x, y) = (next(1600) as f32 - 800.0, next(1200) as f32 - 600.0);
            let locked = b.locked;
            let what = next(17);
            let mut comes = false;
            match what {
                0 | 1 => {
                    let many = 1 + next(4);
                    let new = (0..many).map(|_| {
                        let k = next(14);
                        let page = (k % 3 == 0).then(|| next(4));
                        let source = Source { path: format!("/p/{k}").into(), page };
                        New { pixels: pixels_of(&source), source, turn: next(8) as u8, stamp: None }
                    });
                    let new: Vec<New> = new.collect();
                    let at = (next(2) == 0).then_some((x, y));
                    let seen = (next(4) > 0).then(|| b.view.seen((900.0, 600.0)));
                    let of: Vec<Source> = new.iter().map(|n| n.source.clone()).collect();
                    let ids = b.add(new, seen, at);
                    assert!(ids.iter().zip(&of).all(|(id, s)| b.item(*id).unwrap().source.as_ref() == Some(s)));
                    // Those there stay where they are.
                    assert_eq!(b.items[..before.len()], before[..], "{seed} {done:?}");
                    comes = true;
                }
                2 => _ = b.add_note("a note", (x, y, 170.0, 110.0), next(6) as u8),
                3 | 4 => {
                    if b.drag_began() {
                        for _ in 0..1 + next(3) {
                            b.drag_to(&some, (next(600) as f32 - 300.0, next(600) as f32 - 300.0));
                        }
                        assert_eq!(b.settled(), before, "{seed} {done:?}");
                        if next(4) == 0 {
                            b.drag_dropped();
                            assert_eq!(b.items, before);
                        } else {
                            b.drag_ended();
                        }
                    }
                }
                5 => {
                    if b.drag_began() {
                        let corner = Corner { right: next(2) == 0, bottom: next(2) == 0 };
                        b.size_to(one, corner, (x, y));
                        b.drag_ended();
                    }
                }
                6 => _ = b.restack(&some, next(2) == 0),
                7 if next(3) == 0 => _ = b.take_off(&some),
                8 => _ = b.set_note(one, ["", "more", "longer than before"][next(3)], 60.0),
                9 => _ = b.set_color(&some, next(6) as u8, |_| 50.0),
                10 => {
                    if b.turn_to(one, next(4)) {
                        let pixels = pixels_of(b.item(one).unwrap().source.as_ref().unwrap());
                        shape(&mut b, one, pixels);
                    }
                }
                11 | 12 => {
                    let by = [1, 2, 3, 4, 5, 6, 7][next(7)];
                    let on: Vec<_> = b.stuck().collect();
                    if b.turn(&some, by) {
                        // The way back is as good as Undo,
                        // unless a note came to lie on another picture.
                        if b.stuck().collect::<Vec<_>>() == on {
                            let mut back = b.clone();
                            back.turn(&some, rosier_media::turn::between(by, 0));
                            assert!(same_places(&back.items, &before, 0.05), "{seed} turn {by} {done:?}");
                        }
                    }
                }
                13 => {
                    let grays = b.is_gray(&some);
                    if b.toggle_gray(&some) {
                        assert_eq!(b.is_gray(&some), !grays);
                    }
                }
                14 => {
                    let ids = (next(2) == 0).then_some(&some);
                    if b.tidy(ids) {
                        let mut again = b.clone();
                        let twice = again.tidy(ids);
                        let (one, two) = (places(&b.items), places(&again.items));
                        assert!(!twice, "{seed} tidy twice {ids:?}\n{one:?}\n{two:?}");
                    }
                }
                15 => {
                    if b.undo() {
                        assert_ne!(b.items, before, "{seed} a step of nothing {done:?}");
                        let after = b.items.clone();
                        assert!(b.redo());
                        assert_eq!(b.items, before);
                        assert!(b.undo());
                        assert_eq!(b.items, after);
                    }
                }
                16 if next(3) == 0 || locked => b.locked = !b.locked,
                _ => {}
            }
            done.push(format!("{what} {some:?} {one}"));
            if locked && !comes {
                assert_eq!(b.items, before, "{seed} the padlock is closed {done:?}");
            }
            if b.undo.len() > steps {
                let mut back = b.clone();
                back.locked = false;
                assert!(back.undo());
                assert!(back.redo());
                assert_eq!(back.items, b.items);
            }
            assert!(!b.dragging());
            let ids: HashSet<u64> = b.items.iter().map(|i| i.id).collect();
            assert_eq!(ids.len(), b.items.len(), "{seed} {done:?}");
            let sources: HashSet<&Source> = b.items.iter().filter_map(|i| i.source.as_ref()).collect();
            assert_eq!(sources.len(), b.items.iter().filter(|i| i.source.is_some()).count(), "{seed} {done:?}");
            for i in &b.items {
                assert!([i.x, i.y, i.w, i.h].iter().all(|n| n.is_finite()), "{seed} {i:?} {done:?}");
                let Some(s) = &i.source else { continue };
                let shape = shape_of(rosier_media::turn::size(pixels_of(s), i.turn));
                assert!((i.w / i.h / shape - 1.0).abs() < 0.03, "{seed} {i:?} is not of shape {shape} {done:?}");
                assert!(i.w.max(i.h) >= 4.0 && i.w.max(i.h) <= MOST * 1.01, "{seed} {i:?} {done:?}");
            }
        }
    }
}

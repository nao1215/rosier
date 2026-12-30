//! Finds the volume that follows a book.

use std::path::Path;

/// The next volume after the book `current` among `items` (a pane's position
/// and file), or the previous one when `fwd` is false.
///
/// That is the book in its folder that comes right after it, or right before
/// it, in name order, whatever order the list is in.
fn volume_beside<'a>(current: &Path, items: impl IntoIterator<Item = (usize, &'a Path)>, fwd: bool) -> Option<usize> {
    use std::cmp::Ordering;
    let folder = current.parent()?;
    let mut best: Option<(usize, &Path)> = None;
    for (k, p) in items {
        if p.parent() != Some(folder) || rosier_media::media::kind_of(p) != Some(rosier_media::media::Kind::Book) {
            continue;
        }
        let order = rosier_media::media::natural_cmp(p, current);
        let on_side = if fwd { order == Ordering::Greater } else { order == Ordering::Less };
        let closer = best.is_none_or(|(_, b)| {
            let o = rosier_media::media::natural_cmp(p, b);
            if fwd { o == Ordering::Less } else { o == Ordering::Greater }
        });
        if on_side && closer {
            best = Some((k, p));
        }
    }
    best.map(|(k, _)| k)
}

/// Where a step past either end of the book at `pos` in `items` (each
/// position's file) goes. Returns the position and whether the step went round.
///
/// That is the next volume of its folder by name, or the one before with `fwd`
/// false. Past the last volume, it is the next item of the list that is not one
/// of those volumes, and with none, the first volume again.
pub fn book_step(pos: usize, items: &[&Path], fwd: bool) -> Option<(usize, bool)> {
    let current = *items.get(pos)?;
    let listed = || items.iter().copied().enumerate();
    if let Some(next) = volume_beside(current, listed(), fwd) {
        return Some((next, false));
    }
    let folder = current.parent();
    let in_series =
        |p: &Path| p.parent() == folder && rosier_media::media::kind_of(p) == Some(rosier_media::media::Kind::Book);
    let n = items.len();
    for k in 1..n {
        let at = if fwd { (pos + k) % n } else { (pos + n - k) % n };
        if !in_series(items[at]) {
            let round = if fwd { at < pos } else { at > pos };
            return Some((at, round));
        }
    }
    // Only the series in the list: round to its first volume (its last,
    // going back).
    let ends = listed().filter(|(_, p)| in_series(p));
    let end = if fwd {
        ends.min_by(|a, b| rosier_media::media::natural_cmp(a.1, b.1))
    } else {
        ends.max_by(|a, b| rosier_media::media::natural_cmp(a.1, b.1))
    }?;
    Some((end.0, true))
}

/// Where a list played in order goes on after a step from `from` to `to`. A
/// volume whose series ends before `from` is passed over with the others of it,
/// as after it the list would be back there, over and over. None at the end.
pub fn past_series_behind(from: usize, to: usize, items: &[&Path]) -> Option<usize> {
    let is_book = |p: &Path| rosier_media::media::kind_of(p) == Some(rosier_media::media::Kind::Book);
    let volumes = |a: usize, b: usize| is_book(items[a]) && is_book(items[b]) && items[a].parent() == items[b].parent();
    // On in its own series.
    if volumes(from, to) {
        return Some(to);
    }
    let leads_back = |at: usize| {
        let series = (0..items.len()).filter(|&k| volumes(k, at));
        series.max_by(|&a, &b| rosier_media::media::natural_cmp(items[a], items[b])).is_some_and(|last| last <= from)
    };
    (to..items.len()).find(|&at| !leads_back(at))
}

#[cfg(test)]
mod tests {
    use super::volume_beside;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_next_volume_is_the_next_book_of_its_folder_by_name() {
        // Listed newest first, with a picture, another series' folder and
        // a video between the volumes.
        let list: Vec<PathBuf> = [
            "/m/A/vol10.cbz",
            "/m/A/cover.jpg",
            "/m/B/vol2.cbz",
            "/m/A/vol2.cbz",
            "/m/A/vol1.cbz",
            "/m/A/clip.mp4",
            "/m/A/extra/vol3.cbz",
            "/m/A/vol9.cbr",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        let items = || list.iter().enumerate().map(|(k, p)| (k, p.as_path()));
        let at = |p: &str, fwd| volume_beside(Path::new(p), items(), fwd);
        assert_eq!(at("/m/A/vol1.cbz", true), Some(3), "vol2, not B's");
        assert_eq!(at("/m/A/vol2.cbz", true), Some(7), "vol9: not in the subfolder");
        assert_eq!(at("/m/A/vol9.cbr", true), Some(0), "vol10 after vol9");
        assert_eq!(at("/m/A/vol10.cbz", true), None, "the last volume");
        assert_eq!(at("/m/A/vol10.cbz", false), Some(7));
        assert_eq!(at("/m/A/vol1.cbz", false), None, "the first volume");
        assert_eq!(at("/m/B/vol2.cbz", true), None, "alone in its folder");
    }

    /// Played in order, a list goes on past volumes whose last is behind, as they
    /// would lead back to where it was.
    #[test]
    fn a_list_played_in_order_does_not_go_back_through_a_series() {
        let past = |list: &[&str], from, to| {
            let paths: Vec<&Path> = list.iter().map(Path::new).collect();
            super::past_series_behind(from, to, &paths)
        };
        let desc = ["/m/A/3.cbz", "/m/A/2.mp4", "/m/A/1.cbz", "/m/A/0.jpg"];
        assert_eq!(past(&desc, 1, 2), Some(3), "1.cbz would go on to 3.cbz");
        assert_eq!(past(&desc[..3], 1, 2), None, "nothing is left");
        assert_eq!(past(&desc, 2, 0), Some(0), "on in the series itself");
        let asc = ["/m/A/1.cbz", "/m/A/2.mp4", "/m/A/3.cbz", "/m/A/4.jpg"];
        assert_eq!(past(&asc, 1, 2), Some(2), "its last volume is ahead");
        assert_eq!(past(&["/m/A/1.cbz", "/m/A/2.mp4", "/m/B/1.cbz"], 1, 2), Some(2), "another series");
        let two = ["/m/A/2.cbz", "/m/B/2.cbz", "/m/A/1.cbz", "/m/B/1.cbz", "/m/end.jpg"];
        assert_eq!(past(&two, 1, 2), Some(4), "both series are over");
        assert_eq!(past(&["/m/A/2.cbz", "/m/B/x.cbz", "/m/A/1.cbz"], 1, 2), None, "from a book of another folder");
    }

    #[test]
    fn past_the_last_volume_the_list_goes_on_outside_the_series() {
        use super::book_step;
        let step = |list: &[&str], from: usize, fwd| {
            let paths: Vec<&Path> = list.iter().map(Path::new).collect();
            book_step(from, &paths, fwd)
        };
        // Listed newest first: 3, 2, 1. Forward from 1 reads 2, then 3,
        // then (nothing else) 1 again, gone round; never back to 2.
        let desc = ["/m/A/v3.cbz", "/m/A/v2.cbz", "/m/A/v1.cbz"];
        assert_eq!(step(&desc, 2, true), Some((1, false)));
        assert_eq!(step(&desc, 1, true), Some((0, false)));
        assert_eq!(step(&desc, 0, true), Some((2, true)));
        assert_eq!(step(&desc, 2, false), Some((0, true)), "back from the first: the last");
        // Another folder's book and a picture in the list: after the last
        // volume, the next of them in list order.
        let mixed = ["/m/A/v1.cbz", "/m/A/pic.jpg", "/m/A/v2.cbz", "/m/B/x.cbz"];
        assert_eq!(step(&mixed, 0, true), Some((2, false)));
        assert_eq!(step(&mixed, 2, true), Some((3, false)), "B's book, not the picture before");
        assert_eq!(step(&mixed, 0, false), Some((3, true)), "back past v1: round to the end");
        let wrapped = ["/m/B/x.cbz", "/m/A/v1.cbz", "/m/A/v2.cbz"];
        assert_eq!(step(&wrapped, 2, true), Some((0, true)), "round to the start");
    }
}

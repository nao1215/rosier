//! The library's tiles that stand for several files.
//!
//! These are the RAW and JPEG a camera saved of one photo, and the photos of a
//! burst. Only the library's list is folded. The viewer goes through every
//! photo of a burst, and shows the JPEG of a pair.

use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher};
use std::path::Path;

use crate::entries::EntryIx;
use crate::library::Library;
use crate::prefs::Settings;
use rosier_media::media::Kind;

/// Fewer photos taken in a row are no burst.
const BURST_MIN: usize = 3;
/// How far apart, in seconds, two photos of a burst are at most. Cameras note
/// whole seconds.
const BURST_GAP: i64 = 1;

/// Which tiles of a list stand for more than their own file.
#[derive(Default)]
pub struct Stacks {
    /// The JPEGs whose RAW file is left out.
    with_raw: HashSet<EntryIx>,
    /// The photos of each burst in the list's order, by the first, whose tile
    /// it is.
    bursts: HashMap<EntryIx, Vec<EntryIx>>,
    /// The file whose tile stands for one left out.
    under: HashMap<EntryIx, EntryIx>,
}

impl Stacks {
    /// Whether the tile of `i` is also for its RAW file.
    pub fn has_raw(&self, i: EntryIx) -> bool {
        self.with_raw.contains(&i)
    }

    /// The photos of the burst the tile of `i` stands for.
    pub fn burst(&self, i: EntryIx) -> Option<&[EntryIx]> {
        self.bursts.get(&i).map(Vec::as_slice)
    }

    /// The file whose tile stands for `i`, which is its own unless it was left
    /// out. The RAW file of a photo in a burst is under the burst's.
    pub fn tile_of(&self, i: EntryIx) -> EntryIx {
        let up = |i: EntryIx| self.under.get(&i).copied().unwrap_or(i);
        up(up(i))
    }

    /// What the viewer goes through for the tiles in `shown`, which is every
    /// photo of a burst in the place of its tile.
    pub fn opened(&self, shown: &[EntryIx]) -> Vec<EntryIx> {
        shown.iter().flat_map(|i| self.burst(*i).unwrap_or(std::slice::from_ref(i))).copied().collect()
    }
}

/// The files that a pane opened from `list` goes through, as the library has them now.
pub fn files_of(lib: &Library, settings: &Settings, list: &crate::library::ListOf) -> Vec<EntryIx> {
    let mut shown = lib.list(list);
    fold(lib, &mut shown, settings).opened(&shown)
}

/// Leaves out of `shown` the files that another one's tile stands for, as far
/// as `settings` want that.
pub fn fold(lib: &Library, shown: &mut Vec<EntryIx>, settings: &Settings) -> Stacks {
    let mut stacks = Stacks::default();
    if settings.raw_with_jpeg {
        fold_pairs(lib, shown, &mut stacks);
    }
    if settings.stack_bursts {
        fold_bursts(lib, shown, &mut stacks);
    }
    stacks
}

fn fold_pairs(lib: &Library, shown: &mut Vec<EntryIx>, stacks: &mut Stacks) {
    let pairs: Vec<(EntryIx, EntryIx)> =
        shown.par_iter().filter_map(|&raw| Some((raw, lib.jpeg_beside(raw)?))).collect();
    if pairs.is_empty() {
        return;
    }
    // One left out by a search or a filter leaves the other its own tile.
    let listed: HashSet<EntryIx> = shown.iter().copied().collect();
    for (raw, jpeg) in pairs {
        if listed.contains(&jpeg) {
            stacks.under.insert(raw, jpeg);
            stacks.with_raw.insert(jpeg);
        }
    }
    shown.retain(|i| !stacks.under.contains_key(i));
}

fn fold_bursts(lib: &Library, shown: &mut Vec<EntryIx>, stacks: &mut Stacks) {
    // Folder and camera, time taken and place in the list of each photo.
    // It is done at each letter typed in the search box, which took 25 ms with 100,000 photos
    // on one core.
    let photo = |(at, &i): (usize, &EntryIx)| {
        let e = &lib.entries()[i];
        let taken = lib.learned.taken(e.id).filter(|_| e.kind == Kind::Image)?;
        // One hidden just now keeps its own tile, for the eye on it to say so.
        Some((camera(&e.path) ^ u64::from(lib.is_hidden(i)), taken, at))
    };
    let mut photos: Vec<(u64, i64, usize)> = shown.par_iter().enumerate().filter_map(photo).collect();
    photos.par_sort_unstable();
    let together = |a: &(u64, i64, usize), b: &(u64, i64, usize)| a.0 == b.0 && b.1 - a.1 <= BURST_GAP;
    for burst in photos.chunk_by(together).filter(|b| b.len() >= BURST_MIN) {
        let mut places: Vec<usize> = burst.iter().map(|p| p.2).collect();
        places.sort_unstable();
        let photos: Vec<EntryIx> = places.into_iter().map(|at| shown[at]).collect();
        stacks.under.extend(photos[1..].iter().map(|&i| (i, photos[0])));
        stacks.bursts.insert(photos[0], photos);
    }
    if !stacks.bursts.is_empty() {
        shown.retain(|i| !stacks.under.contains_key(i));
    }
}

/// A number for the folder of `path` with its name but for its numbers, which is
/// one for the photos of one camera in a folder. A second camera names its own
/// differently, and so does an edited copy.
///
/// It goes by the bytes, because `Path` takes a path apart to compare or hash
/// it, which took most of the time in a large library.
fn camera(path: &Path) -> u64 {
    let all = path.as_os_str().as_encoded_bytes();
    let name = all.iter().rposition(|&b| std::path::is_separator(char::from(b))).map_or(0, |at| at + 1);
    // Each number is one 0, so that where it stands counts.
    let mut words: Vec<u8> =
        all[name..].iter().map(|b| if b.is_ascii_digit() { b'0' } else { b.to_ascii_lowercase() }).collect();
    words.dedup_by(|a, b| (*a, *b) == (b'0', b'0'));
    let mut hash = DefaultHasher::new();
    hash.write(&all[..name]);
    hash.write(&words);
    hash.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::nr;
    use crate::library::tests::photos;

    fn folded(files: &[(&str, i64)], settings: Settings) -> (Vec<String>, Library, Stacks) {
        let lib = photos(files);
        let mut shown: Vec<EntryIx> = lib.entries().numbers().collect();
        let stacks = fold(&lib, &mut shown, &settings);
        let names = shown.iter().map(|&i| lib.entries()[i].path.display().to_string()).collect();
        (names, lib, stacks)
    }

    #[test]
    fn a_raw_file_goes_under_the_jpeg_of_its_name() {
        let files =
            [("/p/a.CR2", 0), ("/p/a.JPG", 0), ("/p/b.nef", 0), ("/p/c.jpeg", 0), ("/p/c.png", 0), ("/q/b.jpg", 0)];
        let (names, lib, stacks) = folded(&files, Settings::default());
        assert_eq!(names, ["/p/a.JPG", "/p/b.nef", "/p/c.jpeg", "/p/c.png", "/q/b.jpg"]);
        let at = |p: &str| lib.find(Path::new(p)).unwrap();
        assert!(stacks.has_raw(at("/p/a.JPG")) && !stacks.has_raw(at("/p/c.jpeg")));
        assert_eq!(stacks.tile_of(at("/p/a.CR2")), at("/p/a.JPG"));
        assert_eq!(stacks.tile_of(at("/p/b.nef")), at("/p/b.nef"));
        assert_eq!(lib.raws_beside(at("/p/a.JPG")), [at("/p/a.CR2")]);
        assert!(lib.raws_beside(at("/p/c.jpeg")).is_empty());
        // A search that finds one of the two shows that one.
        let mut raw = vec![at("/p/a.CR2")];
        fold(&lib, &mut raw, &Settings::default());
        assert_eq!(raw, [at("/p/a.CR2")]);
        let off = Settings { raw_with_jpeg: false, ..Settings::default() };
        assert_eq!(folded(&files, off).0.len(), files.len());
    }

    /// A camera and a program may write the extension in another case, and a
    /// converted RAW file lies beside the camera's.
    #[test]
    fn every_raw_file_of_a_photo_is_found_in_any_case() {
        let files = [("/p/1.jpg", 0), ("/p/01.Cr2", 0), ("/p/01.Jpg", 0), ("/p/01.dng", 0), ("/p/01.png", 0)];
        let (names, lib, _) = folded(&files, Settings::default());
        assert_eq!(names.len(), 3, "{names:?}");
        let at = |p: &str| lib.find(Path::new(p)).unwrap();
        let mut raws = lib.raws_beside(at("/p/01.Jpg"));
        let mut want = [at("/p/01.Cr2"), at("/p/01.dng")];
        raws.sort_unstable();
        want.sort_unstable();
        assert_eq!(raws, want);
        assert!(lib.raws_beside(at("/p/1.jpg")).is_empty());
    }

    /// With a .jpeg beside the .jpg, the RAW file belongs to one of them only.
    #[test]
    fn a_raw_file_has_one_jpeg() {
        let (names, lib, _) = folded(&[("/p/a.cr2", 0), ("/p/a.jpeg", 0), ("/p/a.jpg", 0)], Settings::default());
        assert_eq!(names, ["/p/a.jpeg", "/p/a.jpg"]);
        let at = |p: &str| lib.find(Path::new(p)).unwrap();
        assert_eq!(lib.raws_beside(at("/p/a.jpeg")), [at("/p/a.cr2")]);
        assert!(lib.raws_beside(at("/p/a.jpg")).is_empty());
    }

    #[test]
    fn photos_a_second_apart_are_a_burst() {
        let files = [
            ("/p/IMG_1.jpg", 100),
            ("/p/IMG_2.jpg", 101),
            ("/p/IMG_3.jpg", 101),
            // Two are no burst, nor is what comes later or from another camera.
            ("/p/IMG_4.jpg", 103),
            ("/p/IMG_5.jpg", 104),
            ("/p/P1.jpg", 200),
            ("/p/Q1.jpg", 200),
            ("/p/R1.jpg", 200),
            // Nor are names with the number in another place.
            ("/p/Z1B.jpg", 300),
            ("/p/ZB2.jpg", 300),
            ("/p/Z3B.jpg", 300),
            ("/p/S1.jpg", 0),
            ("/p/S2.jpg", 0),
            ("/p/S3.jpg", 0),
            ("/q/IMG_6.jpg", 105),
        ];
        let (names, lib, stacks) = folded(&files, Settings::default());
        assert_eq!(names.len(), files.len() - 2);
        assert_eq!(stacks.burst(nr(0)), Some(&[0, 1, 2].map(nr)[..]));
        assert_eq!((stacks.tile_of(nr(2)), stacks.tile_of(nr(3))), (nr(0), nr(3)));
        // The other way round, the last one taken has the tile.
        let mut shown: Vec<EntryIx> = lib.entries().numbers().rev().collect();
        let stacks = fold(&lib, &mut shown, &Settings::default());
        assert_eq!(stacks.burst(nr(2)), Some(&[2, 1, 0].map(nr)[..]));
        assert_eq!(stacks.opened(&shown), lib.entries().numbers().rev().collect::<Vec<_>>());
        let off = Settings { stack_bursts: false, ..Settings::default() };
        assert_eq!(folded(&files, off).0.len(), files.len());
    }

    #[test]
    fn a_burst_of_raw_and_jpeg_is_one_tile() {
        let files = [
            ("/p/D1.ARW", 100),
            ("/p/D1.JPG", 100),
            ("/p/D2.ARW", 100),
            ("/p/D2.JPG", 100),
            ("/p/D3.ARW", 101),
            ("/p/D3.JPG", 101),
        ];
        let (names, _, stacks) = folded(&files, Settings::default());
        assert_eq!(names, ["/p/D1.JPG"]);
        assert_eq!(stacks.burst(nr(1)), Some(&[1, 3, 5].map(nr)[..]));
        assert_eq!(stacks.tile_of(nr(4)), 1);
        // With the pairs apart, the RAW files and the JPEGs are a burst each.
        let apart = Settings { raw_with_jpeg: false, ..Settings::default() };
        assert_eq!(folded(&files, apart).0, ["/p/D1.ARW", "/p/D1.JPG"]);
    }

    /// What folding a large library costs, each time its list is made.
    #[test]
    #[ignore = "measures"]
    fn measure_fold() {
        let names: Vec<(String, i64)> = (0..100_000)
            .map(|k| (format!("/p/{}/IMG_{k:06}.JPG", k / 500), 1_000 + k / 20 * 100 + (k % 20).max(15)))
            .collect();
        let files: Vec<(&str, i64)> = names.iter().map(|(n, t)| (n.as_str(), *t)).collect();
        let lib = photos(&files);
        for (what, s) in [
            ("both", Settings::default()),
            ("neither", Settings { raw_with_jpeg: false, stack_bursts: false, ..Settings::default() }),
        ] {
            let mut took: Vec<_> = (0..15)
                .map(|_| {
                    let mut shown: Vec<EntryIx> = lib.entries().numbers().collect();
                    let t = std::time::Instant::now();
                    fold(&lib, &mut shown, &s);
                    t.elapsed()
                })
                .collect();
            took.sort_unstable();
            eprintln!("{what}: {:?} for {} files", took[7], lib.entries().len());
        }
    }
}

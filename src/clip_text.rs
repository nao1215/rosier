//! The texts a video keeps about itself, by name, as programs that make videos
//! write them there.
//!
//! MP4 and MOV keep them in the boxes `udta`, `meta`, `keys` and `ilst`, WebM
//! and Matroska in the element Tags. A few KB are read, never the pictures and
//! sound.

use std::ops::Range;
use std::path::Path;

use crate::bytes::{Blocks, Bytes};
use crate::formats::{box_at, find_box};

/// The most of all texts of a file together, and of a name. A made-up file can name longer
/// ones, or one of them many times.
const TEXT_MAX: usize = 4 << 20;
const NAME_MAX: usize = 256;
/// The most texts read of one file, or parts looked at to find them.
const PARTS_MAX: usize = 1024;

/// Whether a file with the name of `path` is of a format read here.
pub fn may_have(path: &Path) -> bool {
    crate::exts::ext_lower(path).is_some_and(|e| matches!(e.as_str(), "mp4" | "m4v" | "mov" | "webm" | "mkv"))
}

/// The texts of the video at `path`, each with its name as it is written there. The
/// comment, which has a sign of its own in an MP4, is "comment".
pub fn read(path: &Path) -> Vec<(String, String)> {
    let Ok(file) = Blocks::open(path) else { return Vec::new() };
    if file.at(0) == Some(EBML) { matroska(&file) } else { mp4(&file) }.unwrap_or_default()
}

/// The text at `at`, of no more than `most` bytes.
fn text(file: &Blocks, at: Range<usize>, most: usize) -> Option<String> {
    (at.len() <= most).then(|| file.range(at))?.map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The texts found, while there is room for more.
#[derive(Default)]
struct Texts {
    all: Vec<(String, String)>,
    read: usize,
}

impl Texts {
    fn add(&mut self, file: &Blocks, name: String, at: Range<usize>) {
        if let Some(value) = text(file, at.clone(), TEXT_MAX - self.read) {
            self.read += at.len();
            self.all.push((name, value));
        }
    }
}

/// The boxes in `within`, each with its name.
fn boxes(file: &Blocks, within: Range<usize>) -> impl Iterator<Item = ([u8; 4], Range<usize>)> {
    let mut at = within.start;
    std::iter::from_fn(move || {
        let found = (at < within.end).then(|| box_at(file, at..within.end))??;
        at = found.1.end;
        Some(found)
    })
    .take(PARTS_MAX)
}

fn mp4(file: &Blocks) -> Option<Vec<(String, String)>> {
    let movie = find_box(file, 0..usize::MAX, b"moov")?;
    let user = find_box(file, movie.clone(), b"udta");
    let mut out = Texts::default();
    for within in user.into_iter().chain([movie]) {
        let Some(mut meta) = find_box(file, within, b"meta") else { continue };
        // An MP4's has a version first, a MOV's has not.
        if file.at(meta.start + 4) != Some(*b"hdlr") {
            meta.start += 4;
        }
        meta_texts(file, meta, &mut out);
    }
    Some(out.all)
}

/// The texts of one `meta` box. The name of each is in the list `keys`, which its
/// box says the place in, or is the box's own.
fn meta_texts(file: &Blocks, meta: Range<usize>, out: &mut Texts) -> Option<()> {
    let list = find_box(file, meta.clone(), b"ilst")?;
    let keys: Vec<Range<usize>> = find_box(file, meta, b"keys")
        .filter(|k| k.len() > 8)
        .map_or_default(|k| boxes(file, k.start + 8..k.end).map(|(_, name)| name).collect());
    for (name, held) in boxes(file, list) {
        let name = match (u32::from_be_bytes(name) as usize).checked_sub(1).and_then(|k| keys.get(k)) {
            Some(key) => match text(file, key.clone(), NAME_MAX) {
                Some(name) => name,
                None => continue,
            },
            None if name == *b"\xa9cmt" => "comment".into(),
            None => continue,
        };
        // Its type and language come first.
        let Some(data) = find_box(file, held, b"data").filter(|d| d.len() >= 8) else { continue };
        out.add(file, name, data.start + 8..data.end);
    }
    Some(())
}

/// What a WebM or Matroska file starts with.
const EBML: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];
const SEGMENT: u32 = 0x1853_8067;
const CLUSTER: u32 = 0x1F43_B675;
const TAGS: u32 = 0x1254_C367;
const TAG: u32 = 0x7373;
const SIMPLE_TAG: u32 = 0x67C8;
const TAG_NAME: u32 = 0x45A3;
const TAG_STRING: u32 = 0x4487;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_AT: u32 = 0x53AC;

/// The name of the element at `at` and what it holds, which ends at `end` at the
/// latest. One of an unknown length, of a file still being written, ends there.
fn element(file: &Blocks, at: usize, end: usize) -> Option<(u32, Range<usize>)> {
    let long = |at: usize, most: usize| {
        let [first] = file.at(at)?;
        Some(first.leading_zeros() as usize + 1).filter(|&n| n <= most)
    };
    let number =
        |at: usize, n: usize| (at..at + n).try_fold(0u64, |sum, k| Some(sum << 8 | u64::from(file.at::<1>(k)?[0])));
    let of_name = long(at, 4)?;
    let name = number(at, of_name)? as u32;
    let at = at + of_name;
    let of_size = long(at, 8)?;
    let most = (1u64 << (7 * of_size)) - 1;
    let size = number(at, of_size)? & most;
    let from = at + of_size;
    let to = if size == most { end } else { from.checked_add(usize::try_from(size).ok()?)? };
    (from <= to && to <= end).then_some((name, from..to))
}

fn elements(file: &Blocks, within: Range<usize>) -> impl Iterator<Item = (u32, Range<usize>)> {
    let mut at = within.start;
    std::iter::from_fn(move || {
        let (name, held) = (at < within.end).then(|| element(file, at, within.end))??;
        at = held.end;
        Some((name, held))
    })
    .take(PARTS_MAX)
}

fn matroska(file: &Blocks) -> Option<Vec<(String, String)>> {
    let (_, head) = element(file, 0, usize::MAX)?;
    let (_, segment) = element(file, head.end, usize::MAX).filter(|(name, _)| *name == SEGMENT)?;
    let number = |at: Range<usize>| file.range(at).map(|b| b.iter().fold(0usize, |n, b| n << 8 | usize::from(*b)));
    let mut tags = None;
    // The tags come before the pictures and sound, or the list at the start says
    // where after them.
    for (name, held) in elements(file, segment.clone()) {
        match name {
            TAGS => {
                tags = Some(held);
                break;
            }
            SEEK_HEAD => {
                let listed = elements(file, held).filter(|(name, _)| *name == SEEK).find_map(|(_, seek)| {
                    let of = |want| elements(file, seek.clone()).find(|(name, _)| *name == want).map(|(_, at)| at);
                    let short = |at: &Range<usize>| at.len() <= 8;
                    (number(of(SEEK_ID).filter(short)?)? == TAGS as usize)
                        .then(|| number(of(SEEK_AT).filter(short)?))
                        .flatten()
                });
                let at = listed.and_then(|at| segment.start.checked_add(at));
                tags = at.and_then(|at| element(file, at, segment.end)).filter(|(name, _)| *name == TAGS).map(|t| t.1);
                if tags.is_some() {
                    break;
                }
            }
            CLUSTER => break,
            _ => {}
        }
    }
    let within = |held, want| elements(file, held).filter(move |(name, _)| *name == want).map(|(_, held)| held);
    let mut out = Texts::default();
    for simple in within(tags?, TAG).flat_map(|tag| within(tag, SIMPLE_TAG)).take(PARTS_MAX) {
        let of = |want| within(simple.clone(), want).next();
        if let (Some(name), Some(value)) = (of(TAG_NAME).and_then(|at| text(file, at, NAME_MAX)), of(TAG_STRING)) {
            out.add(file, name, value);
        }
    }
    Some(out.all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(name: &[u8; 4], held: &[u8]) -> Vec<u8> {
        [&(held.len() as u32 + 8).to_be_bytes(), &name[..], held].concat()
    }

    fn part(name: u32, held: &[u8]) -> Vec<u8> {
        let name = name.to_be_bytes();
        let name = &name[name.iter().position(|b| *b != 0).unwrap()..];
        [name, &[0x01], &(held.len() as u64).to_be_bytes()[1..], held].concat()
    }

    /// An MP4 with the texts by name (as ComfyUI has ffmpeg write them), and one with
    /// a comment.
    fn mp4s() -> [Vec<u8>; 2] {
        let data = |text: &str| boxed(b"data", &[b"\0\0\0\x01\0\0\0\0", text.as_bytes()].concat());
        let keys = [&[0; 4][..], &2u32.to_be_bytes(), &boxed(b"mdta", b"encoder"), &boxed(b"mdta", b"prompt")].concat();
        let list =
            [boxed(&1u32.to_be_bytes(), &data("Lavf")), boxed(&2u32.to_be_bytes(), &data("{\"3\": 1}"))].concat();
        let named = [&[0; 4][..], &boxed(b"hdlr", &[0; 25]), &boxed(b"keys", &keys), &boxed(b"ilst", &list)].concat();
        let comment = boxed(b"ilst", &boxed(b"\xa9cmt", &data("a note")));
        let plain = [&[0; 4][..], &boxed(b"hdlr", &[0; 25]), &comment].concat();
        [named, plain].map(|meta| {
            let movie = [boxed(b"mvhd", &[0; 100]), boxed(b"trak", &[9; 300]), boxed(b"udta", &boxed(b"meta", &meta))];
            [boxed(b"ftyp", b"isom\0\0\x02\0"), boxed(b"mdat", &[1; 999]), boxed(b"moov", &movie.concat())].concat()
        })
    }

    /// Tags before the pictures and sound, and after them where the list at the start
    /// says so.
    fn webms() -> [Vec<u8>; 2] {
        let simple = [part(TAG_NAME, b"PROMPT"), part(TAG_STRING, "{\"夜\": 1}".as_bytes())].concat();
        let tags = part(TAGS, &part(TAG, &[part(0x63C0, &[]), part(SIMPLE_TAG, &simple)].concat()));
        let cluster = part(CLUSTER, &[7; 500]);
        let seek = |at: usize| {
            let seek = [part(SEEK_ID, &TAGS.to_be_bytes()), part(SEEK_AT, &(at as u32).to_be_bytes())].concat();
            part(SEEK_HEAD, &part(SEEK, &seek))
        };
        let after = [seek(seek(0).len() + cluster.len()), cluster.clone(), tags.clone()].concat();
        [[tags, cluster].concat(), after]
            .map(|held| [part(u32::from_be_bytes(EBML), b"\x42\x86\x81\x01"), part(SEGMENT, &held)].concat())
    }

    #[test]
    fn the_texts_of_a_video_are_read_by_their_names() {
        let dir = crate::test_dir::TempDir::new("clip-text");
        let path = dir.join("a");
        let of = |file: &[u8]| {
            std::fs::write(&path, file).unwrap();
            read(&path)
        };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let [named, comment] = mp4s();
        assert_eq!(of(&named), [pair("encoder", "Lavf"), pair("prompt", "{\"3\": 1}")]);
        assert_eq!(of(&comment), [pair("comment", "a note")]);
        for webm in webms() {
            assert_eq!(of(&webm), [pair("PROMPT", "{\"夜\": 1}")]);
        }
        assert_eq!(of(b""), []);
        assert!(may_have(Path::new("a.MP4")) && may_have(Path::new("a.webm")) && !may_have(Path::new("a.avi")));
    }

    /// One long name or text that is named many times is not read each time.
    #[test]
    fn a_text_named_many_times_does_not_fill_the_memory() {
        let dir = crate::test_dir::TempDir::new("clip-text-many");
        let path = dir.join("a");
        let long = vec![b'a'; TEXT_MAX / 4];
        for (name, each) in [(&long[..], &b"b"[..]), (b"prompt", &long)] {
            let keys = [&[0; 4][..], &1u32.to_be_bytes(), &boxed(b"mdta", name)].concat();
            let one = boxed(&1u32.to_be_bytes(), &boxed(b"data", &[&[0; 8], each].concat()));
            let meta =
                [&[0; 4][..], &boxed(b"hdlr", &[0; 25]), &boxed(b"keys", &keys), &boxed(b"ilst", &one.repeat(12))];
            std::fs::write(&path, boxed(b"moov", &boxed(b"udta", &boxed(b"meta", &meta.concat())))).unwrap();
            let bytes: usize = read(&path).iter().map(|(a, b)| a.len() + b.len()).sum();
            assert!(bytes <= TEXT_MAX + 12 * NAME_MAX, "{bytes}");
        }
    }

    /// The last box may say that it goes on to the end, and any may have a long size.
    #[test]
    fn boxes_of_other_sizes_are_read_too() {
        let dir = crate::test_dir::TempDir::new("clip-text-sizes");
        let path = dir.join("a");
        let mut file = mp4s()[0].clone();
        let moov = file.windows(4).position(|w| w == b"moov").unwrap() - 4;
        file[moov..moov + 4].fill(0);
        std::fs::write(&path, &file).unwrap();
        assert_eq!(read(&path).len(), 2);
        let mut file = mp4s()[0].clone();
        let long = (file.len() - moov + 8) as u64;
        file.splice(moov..moov + 8, [&1u32.to_be_bytes()[..], b"moov", &long.to_be_bytes()].concat());
        std::fs::write(&path, &file).unwrap();
        assert_eq!(read(&path).len(), 2);
    }

    /// Cut anywhere, or with any byte changed, nothing panics and nothing takes long.
    #[test]
    fn a_broken_video_has_no_texts() {
        let dir = crate::test_dir::TempDir::new("clip-text-broken");
        let path = dir.join("a");
        for file in mp4s().into_iter().chain(webms()) {
            for n in (0..file.len()).step_by(3) {
                std::fs::write(&path, &file[..n]).unwrap();
                read(&path);
            }
            for n in (0..file.len()).filter(|&n| !matches!(file[n], 1 | 7 | 9)) {
                for with in [0, 0x7F, 0xFF] {
                    let mut file = file.clone();
                    file[n] = with;
                    std::fs::write(&path, &file).unwrap();
                    read(&path);
                }
            }
        }
    }
}

//! Pictures that come to the board from outside of the library, pasted or dropped (#462).
//!
//! They are copied into a folder that the board has for itself, beside the database. Its
//! name is the number of the board, as the board may be renamed. So what is collected stays
//! when a download is cleaned up, and no file is moved or changed where it was.

use crate::board_files::{What, keep_in, keep_set};
use crate::home::Home;
use crate::ingest::Ingest;
use crate::library::Library;
use crate::prefs::Settings;
use crate::record::Record;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{ClipboardEntry, ClipboardItem, ImageFormat};

use super::*;

/// How many files of a folder go on the board at once.
const OF_A_FOLDER: usize = 300;

/// Something to be put on a board.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Incoming {
    /// It stays where it is, as what the library has.
    There(Source),
    /// A file or a folder from elsewhere, or a page of a book there.
    File(Source),
    /// A picture that is in no file yet.
    Picture { bytes: Vec<u8>, ext: &'static str },
}

/// What the clipboard has for a board. A file copied in a file manager comes as such, or as
/// text on Linux.
fn from_clipboard(item: ClipboardItem) -> Vec<Incoming> {
    let mut text = Vec::new();
    let mut picture = Vec::new();
    for entry in item.entries {
        match entry {
            ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => {
                return paths.paths().iter().cloned().map(Incoming::file).collect();
            }
            ClipboardEntry::Image(i) => picture.push(Incoming::Picture { bytes: i.bytes, ext: ext_of(i.format) }),
            ClipboardEntry::String(s) => text.extend(files_in(s.text())),
            ClipboardEntry::ExternalPaths(_) => {}
        }
    }
    if picture.is_empty() { text } else { picture }
}

/// The files that `text` lists, one a line, when it lists nothing else.
fn files_in(text: &str) -> Vec<Incoming> {
    let mut out = Vec::new();
    // What GNOME's file manager writes before them.
    let lines =
        text.lines().map(str::trim).filter(|l| !matches!(*l, "" | "copy" | "cut" | "x-special/nautilus-clipboard"));
    for line in lines {
        let path = match line.strip_prefix("file://") {
            Some(rest) => PathBuf::from(rosier_media::book::percent_decode(rest)),
            None => PathBuf::from(line),
        };
        // Whether it is there is looked at later, as the drive may be slow.
        if !path.is_absolute() {
            return Vec::new();
        }
        out.push(Incoming::file(path));
    }
    out
}

fn ext_of(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
    }
}

/// What decides where something from elsewhere goes, as it was when that came. It is looked at
/// in the background, as a drive may be slow.
pub(crate) struct Known {
    /// The board is private mode's, which keeps nothing.
    private: bool,
    /// The folder of the board.
    pub(crate) own: Option<PathBuf>,
    sources: Vec<crate::db::Source>,
    excluded: Vec<PathBuf>,
    hidden: HashSet<PathBuf>,
    of_private: crate::private_mode::PrivateFiles,
}

/// What came, sorted by what is done with it.
#[derive(Default)]
pub(crate) struct Sorted {
    pub(crate) go: Vec<Incoming>,
    /// Some are of private mode, and stay off the board that is kept.
    pub(crate) private: bool,
    /// A folder had more than are put on the board at once.
    pub(crate) left_out: bool,
    /// A part of a folder could not be read.
    pub(crate) unread: bool,
}

impl Known {
    fn has(&self, path: &Path) -> bool {
        crate::library::held_by(&self.sources, &self.excluded, path)
    }

    pub(crate) fn is_hidden(&self, path: &Path) -> bool {
        self.hidden.contains(path) || self.excluded.iter().any(|x| path.starts_with(x))
    }

    /// `all` with the files in the place of each folder, and each as it is used.
    pub(crate) fn sorted(&self, all: Vec<Incoming>) -> Sorted {
        let mut out = Sorted::default();
        for i in all {
            match i {
                Incoming::File(Source { path, page }) => {
                    let path = media::canonical_or_original(&path);
                    if !path.is_dir() {
                        self.sort(Source { path, page }, &mut out);
                        continue;
                    }
                    let scan = crate::dirs::scan(&path);
                    out.unread |= !scan.unreadable.is_empty();
                    let mut files = scan.entries;
                    // One that is hidden is not brought back by its folder.
                    files.retain(|e| !self.is_hidden(&e.path));
                    out.left_out |= files.len() > OF_A_FOLDER;
                    files.truncate(OF_A_FOLDER);
                    files.into_iter().for_each(|e| self.sort(Source { path: e.path, page: None }, &mut out));
                }
                // Another board's, or one only looked at. This one has it for itself.
                Incoming::There(source) => self.sort(source, &mut out),
                picture @ Incoming::Picture { .. } => out.go.push(picture),
            }
        }
        out
    }

    fn sort(&self, source: Source, out: &mut Sorted) {
        let path = &source.path;
        let of_own = self.own.as_ref().is_some_and(|own| path.starts_with(own));
        let private = || self.of_private.has(path, || self.has(path));
        if !self.private && private() {
            out.private = true;
        } else if self.private || of_own || self.has(path) || self.is_hidden(path) {
            // A file of the library is not kept twice.
            out.go.push(Incoming::There(source));
        } else {
            out.go.push(Incoming::File(source));
        }
    }
}

/// A picture as a file has it, without the size that a bare bitmap has.
fn as_kept(bytes: Vec<u8>, ext: &'static str) -> (Vec<u8>, &'static str) {
    if !matches!(ext, "bmp" | "tiff" | "pnm") {
        return (bytes, ext);
    }
    let mut png = Vec::new();
    let made = image::load_from_memory(&bytes)
        .and_then(|i| i.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png));
    if made.is_ok() { (png, "png") } else { (bytes, ext) }
}

impl Incoming {
    fn file(path: PathBuf) -> Incoming {
        Incoming::File(Source { path, page: None })
    }

    /// Has it be where it stays, copied into the folder `dir` when it is from elsewhere, and
    /// reads its shape. None when it is nothing that can be shown, of which nothing is
    /// copied. `lost` says that it could not be kept.
    pub(crate) fn measured(self, dir: Option<&Path>, lost: &AtomicBool) -> Option<New> {
        let kept = match (self, dir) {
            (Incoming::There(source), _) | (Incoming::File(source), None) => return super::measured(source),
            (Incoming::File(source), Some(dir)) => {
                let new = super::measured(source)?;
                let from = &new.source.path;
                let name = from.file_name().unwrap_or_default().to_string_lossy();
                let later = rosier_media::rarset::later_files(from);
                let kept = if later.is_empty() {
                    std::fs::metadata(from).and_then(|md| keep_in(dir, &name, &What::File(from, md.len())))
                } else {
                    keep_set(dir, from, &later)
                };
                kept.map(|path| {
                    let stamp = pictures::stamp_now(&path);
                    Some(New { source: Source { path, page: new.source.page }, stamp, ..new })
                })
            }
            (Incoming::Picture { .. }, None) => return None,
            (Incoming::Picture { bytes, ext }, Some(dir)) => {
                let (bytes, ext) = as_kept(bytes, ext);
                keep_in(dir, &format!("pasted.{ext}"), &What::Bytes(&bytes))
                    .map(|path| super::measured(Source { path, page: None }))
            }
        };
        kept.unwrap_or_else(|e| {
            log::warn!("keeping a picture for the board: {e}");
            lost.store(true, Ordering::Relaxed);
            None
        })
    }
}

impl Boards {
    /// The folder of the board on screen. Private mode's has none.
    pub(crate) fn folder(&self) -> Option<PathBuf> {
        self.shelf.folder_of(self.desk.id?)
    }
}

impl crate::boards::list::Shelf {
    /// The folder with what was put on board `id` from elsewhere.
    fn folder_of(&self, id: i64) -> Option<PathBuf> {
        Some(self.home.as_ref()?.join(id.to_string()))
    }

    /// Whether the file at `path` is in the folder of a board.
    pub(crate) fn owns(&self, path: &Path) -> bool {
        self.home.as_ref().is_some_and(|home| path.starts_with(home))
    }
}

impl crate::boards::Boards {
    /// What decides where something from elsewhere goes, as it is now.
    pub(crate) fn known(&self, lib: &Library, record: &Record) -> Known {
        let hidden = lib.entries().numbered().filter(|(i, _)| lib.is_hidden(*i));
        Known {
            private: self.private(),
            own: self.folder(),
            sources: lib.sources().to_vec(),
            excluded: lib.excluded().to_vec(),
            hidden: hidden.map(|(_, e)| e.path.clone()).collect(),
            of_private: record.private().files().clone(),
        }
    }
}

impl crate::boards::Boards {
    /// Puts what the clipboard has on the board, around `at` of its plane or where it is
    /// seen (Ctrl+V).
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn paste(
        &mut self,
        lib: &Library,
        settings: &Settings,
        ingest: &mut Ingest,
        record: &Record,
        home: &Home,
        at: Option<(f32, f32)>,
        cx: &mut Context<crate::app::Rosier>,
    ) {
        let all = cx.read_from_clipboard().map_or_default(from_clipboard);
        if all.is_empty() {
            return self.say(ingest, "board.nothing", cx);
        }
        self.bring(lib, settings, ingest, record, home, all, at, cx);
    }

    /// Puts files and folders from elsewhere on the board, where they were let go of.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn drop_files(
        &mut self,
        lib: &Library,
        settings: &Settings,
        ingest: &mut Ingest,
        record: &Record,
        home: &Home,
        paths: &[PathBuf],
        at: (f32, f32),
        cx: &mut Context<crate::app::Rosier>,
    ) {
        self.bring(
            lib,
            settings,
            ingest,
            record,
            home,
            paths.iter().cloned().map(Incoming::file).collect(),
            Some(at),
            cx,
        );
    }

    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    fn bring(
        &mut self,
        lib: &Library,
        settings: &Settings,
        ingest: &mut Ingest,
        record: &Record,
        home: &Home,
        all: Vec<Incoming>,
        at: Option<(f32, f32)>,
        cx: &mut Context<crate::app::Rosier>,
    ) {
        // With the boards turned off, nothing goes on one.
        let Some(on) = settings.features().boards() else { return };
        self.have_board(record, home);
        if self.private() && all.iter().any(|i| matches!(i, Incoming::Picture { .. })) {
            return self.say(ingest, "board.private-files", cx);
        }
        self.put_there(on, lib, ingest, record, home, all, at, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board_files::tidy_folder;
    use rosier_media::test_dir::TempDir;

    fn text(s: &str) -> Vec<Incoming> {
        from_clipboard(ClipboardItem::new_string(s.into()))
    }

    #[test]
    fn text_is_files_when_it_lists_nothing_else() {
        let dir = TempDir::new("pasted");
        let file = dir.0.join("a b & 絵.png");
        std::fs::write(&file, "x").unwrap();
        let path = file.to_string_lossy();
        assert_eq!(text(&path), [Incoming::file(file.clone())]);
        if cfg!(unix) {
            let url = format!(
                "x-special/nautilus-clipboard\ncopy\nfile://{}\n",
                path.replace(' ', "%20").replace('&', "%26")
            );
            assert_eq!(text(&url), [Incoming::file(file.clone())]);
        }
        for no in ["", "hello", "https://example.com/a.png", &format!("{path}\nhello")] {
            assert_eq!(text(no), [], "{no}");
        }
    }

    #[test]
    fn a_picture_comes_before_the_text_beside_it() {
        let image = gpui::Image::from_bytes(ImageFormat::Png, vec![1, 2]);
        let both = ClipboardItem {
            entries: vec![ClipboardItem::new_string("<img>".into()).entries.remove(0), ClipboardEntry::Image(image)],
        };
        assert_eq!(from_clipboard(both), [Incoming::Picture { bytes: vec![1, 2], ext: "png" }]);
    }

    /// Two files of one name are both kept, the same one is kept once, and the file it was
    /// is as before.
    #[test]
    fn files_are_kept_once_under_their_names() {
        let dir = TempDir::new("kept");
        let (a, b) = (dir.0.join("a/x.png"), dir.0.join("b/x.png"));
        for (path, says) in [(&a, "one"), (&b, "two")] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, says).unwrap();
        }
        let own = dir.0.join("own");
        let keep = |p: &Path| keep_in(&own, "x.png", &What::File(p, 3)).unwrap();
        assert_eq!(keep(&a), own.join("x.png"));
        assert_eq!(keep(&b), own.join("x (2).png"));
        assert_eq!((keep(&a), keep(&b)), (own.join("x.png"), own.join("x (2).png")));
        assert_eq!(std::fs::read_to_string(own.join("x (2).png")).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "one");
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 2, "nothing is left half written");
        // One cut short, or longer by now, is not kept as if it were whole.
        for len in [2, 4] {
            assert!(keep_in(&own, "y.png", &What::File(&a, len)).is_err());
        }
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 2, "nothing is left half written");
        // One that came there by another hand is not written over, and what an ended rosier
        // left is.
        std::fs::write(own.join("x (3).png"), "mine").unwrap();
        std::fs::write(own.join(".rosier-1-7.part"), "hal").unwrap();
        // One of somebody else is not rosier's to remove.
        std::fs::write(own.join(".backup.part"), "mine").unwrap();
        std::fs::write(&a, "six").unwrap();
        assert_eq!(keep(&a), own.join("x (4).png"));
        assert_eq!(std::fs::read_to_string(own.join("x (3).png")).unwrap(), "mine");
        tidy_folder(&own);
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 5);
    }

    /// A book in several files is kept with all of them, once, and reads as before.
    #[test]
    fn a_set_of_volumes_is_kept_whole() {
        let dir = TempDir::new("kept-set");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        rosier_media::rarset::tests::write(
            &dir.0,
            &names,
            rosier_media::rarset::tests::rar(rars::ArchiveVersion::Rar50, 4, true),
        );
        let (first, own) = (dir.0.join(names[0]), dir.0.join("own"));
        let was = rosier_media::book::pages(&first).unwrap();
        let later = rosier_media::rarset::later_files(&first);
        assert_eq!(later.len(), 2);
        let kept = keep_set(&own, &first, &later).unwrap();
        assert_eq!(kept, own.join("story part1").join(names[0]));
        assert_eq!(keep_set(&own, &first, &later).unwrap(), kept);
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 1);
        names.iter().for_each(|n| std::fs::remove_file(dir.0.join(n)).unwrap());
        assert_eq!(rosier_media::book::pages(&kept).unwrap(), was);
    }

    /// Copied several times at once, a set of volumes is there once too.
    #[test]
    fn a_set_of_volumes_copied_twice_at_once_is_kept_once() {
        let dir = TempDir::new("kept-set-twice");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        rosier_media::rarset::tests::write(
            &dir.0,
            &names,
            rosier_media::rarset::tests::rar(rars::ArchiveVersion::Rar50, 4, true),
        );
        let first = dir.0.join(names[0]);
        let later = rosier_media::rarset::later_files(&first);
        for k in 0..20 {
            let (own, start) = (dir.0.join(format!("own{k}")), std::sync::Barrier::new(4));
            let copy = || {
                start.wait();
                keep_set(&own, &first, &later).unwrap()
            };
            let kept: Vec<PathBuf> = std::thread::scope(|s| {
                let all: Vec<_> = (0..4).map(|_| s.spawn(copy)).collect();
                all.into_iter().map(|t| t.join().unwrap()).collect()
            });
            assert!(kept.iter().all(|p| *p == kept[0] && p.is_file()), "{kept:?}");
            assert_eq!(std::fs::read_dir(&own).unwrap().count(), 1);
        }
    }

    #[test]
    fn a_bitmap_is_kept_as_a_png() {
        let mut bmp = Vec::new();
        let image = image::RgbImage::from_pixel(40, 30, image::Rgb([9, 99, 200]));
        image.write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp).unwrap();
        let (png, ext) = as_kept(bmp.clone(), "bmp");
        assert_eq!(ext, "png");
        assert_eq!(image::load_from_memory(&png).unwrap().into_rgb8(), image);
        assert_eq!(as_kept(vec![1], "bmp"), (vec![1], "bmp"));
    }
}

//! Pictures that come to the board from outside of the library, pasted or dropped (#462).
//!
//! They are copied into a folder that the board has for itself, beside the database. Its
//! name is the number of the board, as the board may be renamed. So what is collected stays
//! when a download is cleaned up, and no file is moved or changed where it was.

use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{ClipboardEntry, ClipboardItem, ImageFormat};

use super::*;

/// How many files of a folder go on the board at once.
const OF_A_FOLDER: usize = 300;

/// Something to be put on a board.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Incoming {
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
            Some(rest) => PathBuf::from(crate::book::percent_decode(rest)),
            None => PathBuf::from(line),
        };
        if !path.is_absolute() || !path.exists() {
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

/// `all` with the files in the place of each folder.
pub(super) fn spread_out(all: Vec<Incoming>) -> Vec<Incoming> {
    let files = |dir: &Path| {
        let found = media::scan(dir).entries.into_iter().take(OF_A_FOLDER);
        found.map(|e| Incoming::file(e.path)).collect::<Vec<_>>()
    };
    let one = |i: Incoming| match i {
        Incoming::File(dir) if dir.path.is_dir() => files(&dir.path),
        i => vec![i],
    };
    all.into_iter().flat_map(one).collect()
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

/// What is to be written.
enum What<'a> {
    File(&'a Path, u64),
    Bytes(&'a [u8]),
}

impl What<'_> {
    fn len(&self) -> u64 {
        match self {
            What::File(_, len) => *len,
            What::Bytes(b) => b.len() as u64,
        }
    }

    fn open(&self) -> std::io::Result<Box<dyn std::io::Read + '_>> {
        Ok(match self {
            What::File(path, _) => Box::new(std::io::BufReader::new(std::fs::File::open(path)?)),
            What::Bytes(b) => Box::new(*b),
        })
    }

    /// Whether the file at `path` has the same in it.
    fn is_in(&self, path: &Path) -> bool {
        let same_long = std::fs::metadata(path).is_ok_and(|md| md.is_file() && md.len() == self.len());
        same_long && self.open().and_then(|a| Ok(same(a, std::fs::File::open(path)?))).unwrap_or(false)
    }
}

fn same(mut a: impl std::io::Read, mut b: impl std::io::Read) -> bool {
    use std::io::Read as _;
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let Ok(n) = a.by_ref().take(1 << 16).read(&mut x) else { return false };
        if n == 0 {
            return b.read(&mut y).is_ok_and(|n| n == 0);
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// Puts `what` into the folder `dir` as `name`, or under a name like it where another file
/// has that. What is there already is not put there again. It has its name once all of it
/// is written.
fn keep_in(dir: &Path, name: &str, what: &What) -> std::io::Result<PathBuf> {
    // One after another, for two of the same not to miss each other.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    std::fs::create_dir_all(dir)?;
    let there = std::fs::read_dir(dir)?.filter_map(|e| Some(e.ok()?.path()));
    if let Some(path) = there.into_iter().find(|p| media::kind_of(p).is_some() && what.is_in(p)) {
        return Ok(path);
    }
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map_or_default(|e| format!(".{}", e.to_string_lossy()));
    let names = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{stem} ({n}){ext}")));
    let to = names.map(|n| dir.join(n)).find(|p| !p.exists()).unwrap_or_else(|| dir.join(name));
    let part = dir.join(format!(".{}.part", std::process::id()));
    let written = (|| {
        let mut file = std::fs::File::create(&part)?;
        std::io::copy(&mut what.open()?, &mut file)?;
        file.flush()?;
        file.sync_all()?;
        std::fs::rename(&part, &to)
    })();
    if written.is_err() {
        // Ours, and not whole.
        let _ = std::fs::remove_file(&part);
    }
    written.map(|()| to)
}

impl Incoming {
    fn file(path: PathBuf) -> Incoming {
        Incoming::File(Source { path, page: None })
    }

    /// Where it is in the end. Copied into the folder `dir` where it is from elsewhere, or
    /// left where it is without one.
    fn settle(self, dir: Option<&Path>) -> std::io::Result<Source> {
        let page = |path: PathBuf| Source { path, page: None };
        match (self, dir) {
            (Incoming::There(source), _) => Ok(source),
            (Incoming::File(source), None) => Ok(source),
            (Incoming::File(source), Some(dir)) => {
                let Source { path, page } = &source;
                // Nothing that cannot be shown is copied.
                if media::kind_of(path).is_none() || media::canonical_or_original(path).starts_with(dir) {
                    return Ok(source);
                }
                let len = std::fs::metadata(path)?.len();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                Ok(Source { path: keep_in(dir, &name, &What::File(path, len))?, page: *page })
            }
            (Incoming::Picture { .. }, None) => Err(std::io::ErrorKind::Unsupported.into()),
            (Incoming::Picture { bytes, ext }, Some(dir)) => {
                let (bytes, ext) = as_kept(bytes, ext);
                keep_in(dir, &format!("pasted.{ext}"), &What::Bytes(&bytes)).map(page)
            }
        }
    }

    /// Has it be where it stays, and reads its shape. None when it is nothing that can be
    /// shown. `lost` says that it could not be kept.
    pub(super) fn measured(self, dir: Option<&Path>, lost: &AtomicBool) -> Option<New> {
        match self.settle(dir) {
            Ok(source) => super::measured(source),
            Err(e) => {
                log::warn!("keeping a picture for the board: {e}");
                lost.store(true, Ordering::Relaxed);
                None
            }
        }
    }
}

impl Boards {
    /// The folder with what was put on board `id` from elsewhere.
    fn folder_of(&self, id: i64) -> Option<PathBuf> {
        Some(self.home.as_ref()?.join(id.to_string()))
    }

    /// Whether the file at `path` is in the folder of a board.
    pub(super) fn owns(&self, path: &Path) -> bool {
        self.home.as_ref().is_some_and(|home| path.starts_with(home))
    }

    /// The folder of the board on screen. Private mode's has none.
    pub(crate) fn folder(&self) -> Option<PathBuf> {
        self.folder_of(self.id?)
    }
}

impl Rosier {
    /// Puts what the clipboard has on the board, around `at` of its plane or where it is
    /// seen (Ctrl+V).
    pub(crate) fn paste_on_board(&mut self, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let all = cx.read_from_clipboard().map_or_default(from_clipboard);
        if all.is_empty() {
            return self.board_note("board.nothing", cx);
        }
        self.bring_to_board(all, at, cx);
    }

    /// Puts files and folders from elsewhere on the board, where they were let go of.
    pub(crate) fn drop_files_on_board(&mut self, paths: &[PathBuf], at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.bring_to_board(paths.iter().cloned().map(Incoming::file).collect(), at, cx);
    }

    fn bring_to_board(&mut self, all: Vec<Incoming>, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.have_board();
        let private = self.boards.private();
        if private && all.iter().any(|i| matches!(i, Incoming::Picture { .. })) {
            return self.board_note("board.private-files", cx);
        }
        let own = self.boards.folder();
        let settled = all.into_iter().map(|i| match i {
            // A file of the library is not kept twice.
            Incoming::File(Source { path, page }) => {
                let path = media::canonical_or_original(&path);
                let of_own = own.as_ref().is_some_and(|own| path.starts_with(own));
                let of_library = !path.is_dir() && self.of_library(&path) && !self.in_private_source(&path);
                if of_own || of_library || private && !path.is_dir() {
                    Incoming::There(Source { path, page })
                } else {
                    Incoming::File(Source { path, page })
                }
            }
            i => i,
        });
        let settled = settled.collect();
        self.put_there(settled, at, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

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
        for no in ["", "hello", "https://example.com/a.png", &format!("{path}\nhello"), &format!("{path}.gone")] {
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
        let keep = |p: &Path| Incoming::file(p.to_path_buf()).settle(Some(&own)).unwrap().path;
        assert_eq!(keep(&a), own.join("x.png"));
        assert_eq!(keep(&b), own.join("x (2).png"));
        assert_eq!((keep(&a), keep(&b)), (own.join("x.png"), own.join("x (2).png")));
        assert_eq!(std::fs::read_to_string(own.join("x (2).png")).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "one");
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 2, "nothing is left half written");
        // What is no picture stays out.
        std::fs::write(dir.0.join("a/x.txt"), "text").unwrap();
        Incoming::file(dir.0.join("a/x.txt")).settle(Some(&own)).unwrap();
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 2);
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

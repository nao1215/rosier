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
pub(super) struct Known {
    /// The board is private mode's, which keeps nothing.
    private: bool,
    /// The folder of the board.
    pub(super) own: Option<PathBuf>,
    sources: Vec<crate::db::Source>,
    excluded: Vec<PathBuf>,
    hidden: HashSet<PathBuf>,
    of_private: [Vec<PathBuf>; 4],
}

/// What came, sorted by what is done with it.
#[derive(Default)]
pub(super) struct Sorted {
    pub(super) go: Vec<Incoming>,
    /// Some are of private mode, and stay off the board that is kept.
    pub(super) private: bool,
    /// A folder had more than are put on the board at once.
    pub(super) left_out: bool,
    /// A part of a folder could not be read.
    pub(super) unread: bool,
}

impl Known {
    fn has(&self, path: &Path) -> bool {
        crate::library::held_by(&self.sources, &self.excluded, path)
    }

    pub(super) fn is_hidden(&self, path: &Path) -> bool {
        self.hidden.contains(path) || self.excluded.iter().any(|x| path.starts_with(x))
    }

    /// `all` with the files in the place of each folder, and each as it is used.
    pub(super) fn sorted(&self, all: Vec<Incoming>) -> Sorted {
        let mut out = Sorted::default();
        for i in all {
            match i {
                Incoming::File(Source { path, page }) => {
                    let path = media::canonical_or_original(&path);
                    if !path.is_dir() {
                        self.sort(Source { path, page }, &mut out);
                        continue;
                    }
                    let scan = media::scan(&path);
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
        let private =
            || super::super::private_source(self.of_private.each_ref().map(Vec::as_slice), path, || self.has(path));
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

/// The file of the folder `dir` that has the same in it as `what`.
fn there_already(dir: &Path, what: &What) -> std::io::Result<Option<PathBuf>> {
    let mut there = std::fs::read_dir(dir)?.filter_map(|e| Some(e.ok()?.path()));
    Ok(there.find(|p| media::kind_of(p).is_some() && what.is_in(p)))
}

/// A name in `dir` for what is not all there yet. Nobody else has it.
fn part_in(dir: &Path) -> PathBuf {
    static PARTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parts = std::iter::repeat_with(|| PARTS.fetch_add(1, Ordering::Relaxed));
    let mut parts = parts.map(|n| dir.join(format!(".rosier-{}-{n}.part", std::process::id())));
    parts.find(|p| !p.exists()).unwrap_or_default()
}

/// Whether `name` is one that `part_in` gave, and in which process.
fn part_of(name: &str) -> Option<u32> {
    let (process, n) = name.strip_prefix(".rosier-")?.strip_suffix(".part")?.split_once('-')?;
    n.parse::<u64>().ok().and(process.parse().ok())
}

/// `name`, and names like it for when that is taken.
fn names(name: &str) -> impl Iterator<Item = String> + use<> {
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = path.extension().map_or_default(|e| format!(".{}", e.to_string_lossy()));
    std::iter::once(name.to_owned()).chain((2..).map(move |n| format!("{stem} ({n}){ext}")))
}

/// For two of the same not to miss each other. It is not held for as long as a copy takes.
static NAMING: Mutex<()> = Mutex::new(());

/// Writes `what` to the new file `to`.
fn write_new(to: &Path, what: &What) -> std::io::Result<()> {
    let mut file = std::fs::File::create_new(to)?;
    std::io::copy(&mut what.open()?, &mut file)?;
    file.flush()?;
    file.sync_all()
}

/// Puts `what` into the folder `dir` as `name`, or under a name like it where another file
/// has that. What is there already is not put there again. It has its name once all of it
/// is written, and no file that is there is written over.
fn keep_in(dir: &Path, name: &str, what: &What) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    if let Some(path) = there_already(dir, what)? {
        return Ok(path);
    }
    let part = part_in(dir);
    let kept = (|| {
        write_new(&part, what)?;
        let _naming = NAMING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(path) = there_already(dir, what)? {
            std::fs::remove_file(&part)?;
            return Ok(path);
        }
        for to in names(name).map(|n| dir.join(n)) {
            // Taking the name first keeps a file that came there meanwhile.
            match std::fs::File::create_new(&to) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
                Ok(_) => return std::fs::rename(&part, &to).map(|()| to),
            }
        }
        unreachable!("one of the names is free")
    })();
    if kept.is_err() {
        // Ours, and not whole.
        let _ = std::fs::remove_file(&part);
    }
    kept
}

/// Puts the book of several files that `first` begins into a folder of its own in `dir`.
/// They find each other by their names, which stay. Returns its first file there.
fn keep_set(dir: &Path, first: &Path, later: &[PathBuf]) -> std::io::Result<PathBuf> {
    let files: Vec<&Path> = std::iter::once(first).chain(later.iter().map(PathBuf::as_path)).collect();
    let in_folder = |folder: &Path, file: &Path| folder.join(file.file_name().unwrap_or_default());
    let len = |file: &Path| std::fs::metadata(file).map(|md| md.len());
    let has_all =
        |folder: &Path| files.iter().all(|f| len(f).is_ok_and(|len| What::File(f, len).is_in(&in_folder(folder, f))));
    // Not one that is still written.
    let whole = |p: &PathBuf| {
        let half = p.file_name().and_then(|n| part_of(n.to_str()?)).is_some();
        !half && p.is_dir() && has_all(p)
    };
    let there =
        || -> std::io::Result<_> { Ok(std::fs::read_dir(dir)?.filter_map(|e| Some(e.ok()?.path())).find(whole)) };
    std::fs::create_dir_all(dir)?;
    if let Some(folder) = there()? {
        return Ok(in_folder(&folder, first));
    }
    let part = part_in(dir);
    let kept = (|| {
        std::fs::create_dir(&part)?;
        files.iter().try_for_each(|f| write_new(&in_folder(&part, f), &What::File(f, len(f)?)))?;
        let _naming = NAMING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(folder) = there()? {
            std::fs::remove_dir_all(&part)?;
            return Ok(in_folder(&folder, first));
        }
        let stem = first.file_stem().unwrap_or_default().to_string_lossy();
        // Without what looks like an extension, which the numbers would go before.
        let to = names(&stem.replace('.', " ")).map(|n| dir.join(n)).find(|p| !p.exists()).unwrap_or_default();
        std::fs::rename(&part, &to).map(|()| in_folder(&to, first))
    })();
    if kept.is_err() {
        // Ours, and not whole.
        let _ = std::fs::remove_dir_all(&part);
    }
    kept
}

/// Removes what a copy left half written when rosier was ended during it. This rosier alone
/// has the boards, and what another process began for `dir` is over.
pub(super) fn tidy_folder(dir: &Path) {
    for path in std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())) {
        let of = path.file_name().and_then(|n| part_of(n.to_str()?));
        if of.is_some_and(|process| process != std::process::id()) {
            let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        }
    }
}

impl Incoming {
    fn file(path: PathBuf) -> Incoming {
        Incoming::File(Source { path, page: None })
    }

    /// Has it be where it stays, copied into the folder `dir` when it is from elsewhere, and
    /// reads its shape. None when it is nothing that can be shown, of which nothing is
    /// copied. `lost` says that it could not be kept.
    pub(super) fn measured(self, dir: Option<&Path>, lost: &AtomicBool) -> Option<New> {
        let kept = match (self, dir) {
            (Incoming::There(source), _) | (Incoming::File(source), None) => return super::measured(source),
            (Incoming::File(source), Some(dir)) => {
                let new = super::measured(source)?;
                let from = &new.source.path;
                let name = from.file_name().unwrap_or_default().to_string_lossy();
                let later = crate::rarset::later_files(from);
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
        if self.boards.private() && all.iter().any(|i| matches!(i, Incoming::Picture { .. })) {
            return self.board_note("board.private-files", cx);
        }
        self.put_there(all, at, cx);
    }

    /// What decides where something from elsewhere goes, as it is now.
    pub(super) fn known(&self) -> Known {
        let hidden = self.lib.entries.iter().enumerate().filter(|(i, _)| self.lib.is_hidden(*i));
        let of_private = [&self.private_sources, &self.kept_in_private, &self.private_looked, &self.private_given];
        Known {
            private: self.boards.private(),
            own: self.boards.folder(),
            sources: self.lib.sources.clone(),
            excluded: self.lib.excluded.clone(),
            hidden: hidden.map(|(_, e)| e.path.clone()).collect(),
            of_private: of_private.map(Clone::clone),
        }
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
        crate::rarset::tests::write(&dir.0, &names, crate::rarset::tests::rar(rars::ArchiveVersion::Rar50, 4, true));
        let (first, own) = (dir.0.join(names[0]), dir.0.join("own"));
        let was = crate::book::pages(&first).unwrap();
        let later = crate::rarset::later_files(&first);
        assert_eq!(later.len(), 2);
        let kept = keep_set(&own, &first, &later).unwrap();
        assert_eq!(kept, own.join("story part1").join(names[0]));
        assert_eq!(keep_set(&own, &first, &later).unwrap(), kept);
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 1);
        names.iter().for_each(|n| std::fs::remove_file(dir.0.join(n)).unwrap());
        assert_eq!(crate::book::pages(&kept).unwrap(), was);
    }

    /// Copied several times at once, a set of volumes is there once too.
    #[test]
    fn a_set_of_volumes_copied_twice_at_once_is_kept_once() {
        let dir = TempDir::new("kept-set-twice");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        crate::rarset::tests::write(&dir.0, &names, crate::rarset::tests::rar(rars::ArchiveVersion::Rar50, 4, true));
        let first = dir.0.join(names[0]);
        let later = crate::rarset::later_files(&first);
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

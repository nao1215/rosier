//! The files a book is made of: ZIP (CBZ, EPUB), RAR (CBR), 7z (CB7), TAR (CBT)
//! and PDF, read without extracting anything to disk.
//!
//! Which one a file is comes from its first bytes and not its name, as many a
//! .cbr is a ZIP. PDF pages go to the viewer as rendered pixels. Byte-oriented
//! readers get a BMP.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::ops::ControlFlow;
use std::path::Path;

use anyhow::{Context as _, Result, bail};

use crate::solid::Solid;
use crate::solid::window::{self, Window};

/// A source of bytes an archive reads from. It is the file, or the bytes of an
/// archive held inside another.
pub(crate) trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

/// A part of a file, read as a file of its own.
struct Span {
    file: std::fs::File,
    at: u64,
    size: u64,
    /// Where in the part `file` stands.
    pos: u64,
}

impl Read for Span {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.size.saturating_sub(self.pos).min(buf.len() as u64) as usize;
        let n = self.file.read(&mut buf[..left])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Span {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
            SeekFrom::Current(n) => self.pos.checked_add_signed(n),
        };
        let pos = pos.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        let start = self.at.checked_add(pos).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        self.file.seek(SeekFrom::Start(start))?;
        self.pos = pos;
        Ok(pos)
    }
}

/// An open comic, whichever kind of file it is.
pub struct Archive(Inner);

/// A page, as the file has it or drawn from a PDF.
pub enum Picture {
    Encoded(Vec<u8>),
    Rendered(hayro::vello_cpu::Pixmap),
}

impl Picture {
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        match self {
            Self::Encoded(bytes) => bytes,
            Self::Rendered(px) => bmp(px.width().into(), px.height().into(), px.data_as_u8_slice()),
        }
    }
}

type SevenZ = sevenz_rust2::ArchiveReader<Box<dyn Source>>;

enum Inner {
    Zip {
        zip: zip::ZipArchive<Box<dyn Source>>,
        /// Each file's name ("" for a folder), in the archive's order.
        names: Vec<String>,
    },
    Rar {
        /// The archive, or every volume of a set from the first.
        volumes: Vec<rars::Archive>,
        /// Each file's name ("" for a folder) and size, a file split
        /// between volumes listed once.
        names: Vec<String>,
        sizes: Vec<u64>,
        /// The other files of a set as they were read. They are its later
        /// volumes, and the next one when it is not there yet.
        others: Vec<crate::rarset::Stamp>,
    },
    SevenZ {
        /// None once the thread that decodes a solid one has it.
        reader: Option<Box<SevenZ>>,
        /// Each file's name with "/" between folders, and as stored (some
        /// tools store "\\").
        names: Vec<(String, String)>,
        /// The size of each file, by its stored name.
        sizes: std::collections::HashMap<String, u64>,
        /// The size of a solid one's files together.
        solid_size: Option<u64>,
        /// A solid one's files decoded so far (see `SOLID_AHEAD`).
        solid: Option<Solid>,
        /// The files around the one being read, of a solid one past
        /// `SOLID_MAX`.
        window: Option<Window>,
        /// The first file read of such a one, by itself.
        alone: Option<String>,
    },
    Tar {
        src: Box<dyn Source>,
        files: Vec<TarFile>,
    },
    Pdf {
        /// Parsed once, when the book opens.
        pdf: hayro::hayro_syntax::Pdf,
        pages: usize,
    },
}

/// A file in a TAR, with its name, where its bytes start and how many there
/// are. A TAR stores its files whole, one after another.
struct TarFile {
    name: String,
    at: u64,
    size: u64,
}

/// How much of a page `head` reads from a ZIP or a TAR. A picture's size is in
/// its first bytes, past an EXIF block (with its thumbnail) at most.
pub(crate) const HEAD_MAX: u64 = 256 << 10;

/// The size to draw a PDF's page at. Pictures come as they are in the book.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageSize {
    /// For the viewer (`PDF_PAGE_PX`).
    #[default]
    Viewer,
    /// For a tile, with the shorter side this many pixels but never larger
    /// than in the viewer.
    Short(u32),
    /// For a zoomed-in view, with the longer side this many pixels if that is
    /// larger than for the viewer.
    Long(u32),
}

/// The longer side a PDF page is drawn with for the viewer, in pixels, which is
/// a full screen's height with room to zoom a little. A long strip is drawn
/// longer, so that its shorter side is at least half of this.
const PDF_PAGE_PX: f32 = 2400.0;

/// The longest side a PDF page is drawn with, in pixels, as a GPU takes no
/// larger picture.
const PDF_SIDE_MAX: f32 = 16384.0;

/// The most pixels a PDF page is drawn with, which take 200 MB as RGBA.
const PDF_PIXELS_MAX: f32 = 50_000_000.0;

/// The largest solid 7z kept decoded in memory. Of a larger one the files
/// around the page being read are kept (see `solid::window`).
///
/// Read a file at a time, a solid 7z decodes its whole block for each one, 1.8
/// s a page for a 68-page, 41 MB comic. Decoded once and kept, the book costs
/// those 1.8 s once.
#[cfg(not(any(test, feature = "testing")))]
const SOLID_MAX: u64 = 512 << 20;
#[cfg(any(test, feature = "testing"))]
const SOLID_MAX: u64 = 8 << 20;

/// A solid 7z up to this size is decoded whole while the book opens, about
/// half a second. A larger one opens on its first pages.
#[cfg(not(any(test, feature = "testing")))]
const SOLID_SOON: u64 = 64 << 20;
#[cfg(any(test, feature = "testing"))]
const SOLID_SOON: u64 = 1 << 20;

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// How often this thread decoded a solid block from its start.
    pub(crate) static BLOCK_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Holds the next thread this one starts to decode a solid 7z, once it
    /// has its first file, until something is sent.
    pub(crate) static PAUSE: std::cell::Cell<Option<std::sync::mpsc::Receiver<()>>> = const { std::cell::Cell::new(None) };
}

/// How many files past the one asked for the first read of a solid 7z decodes,
/// when that is not all of them.
///
/// The whole book is then not decoded, and held, only to draw its cover's tile,
/// and the first pages a tile flips through come from the same pass. The first
/// file not among them has a thread decode the rest.
const SOLID_AHEAD: usize = 4;

impl Archive {
    pub fn open(path: &Path) -> Result<Self> {
        let f = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
        let mut archive = Self::from_source(Box::new(std::io::BufReader::new(f)))?;
        if let Inner::Rar { volumes, names, sizes, others } = &mut archive.0
            && volumes[0].is_volume()
            && let Some(set) = crate::rarset::open_set(volumes, path)
        {
            if let Some(members) = set.members {
                (*names, *sizes) = rar_names(members.into_iter(), rars::detect_volume_legacy_name_encoding(volumes));
            }
            *others = set.stamps;
        }
        Ok(archive)
    }

    /// An archive held in memory, such as one inside another.
    pub(crate) fn from_bytes(data: Vec<u8>) -> Result<Self> {
        Self::from_source(Box::new(Cursor::new(data)))
    }

    /// The archive that lies in the `size` bytes at `at` of the file at
    /// `path` (see `span`).
    pub(crate) fn open_span(path: &Path, (at, size): (u64, u64)) -> Result<Self> {
        let mut file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
        file.seek(SeekFrom::Start(at))?;
        Self::from_source(Box::new(std::io::BufReader::new(Span { file, at, size, pos: 0 })))
    }

    /// Where file `name` lies in the archive's own file and how long it is, if
    /// it is stored there as it is, in a TAR or without compression in a ZIP.
    pub(crate) fn span(&mut self, name: &str) -> Option<(u64, u64)> {
        match &mut self.0 {
            Inner::Zip { zip, names } => {
                let f = zip.by_index(index_of(names, name).ok()?).ok()?;
                (f.compression() == zip::CompressionMethod::Stored).then_some((f.data_start()?, f.size()))
            }
            Inner::Tar { files, .. } => files.iter().find(|f| f.name == name).map(|f| (f.at, f.size)),
            _ => None,
        }
    }

    fn from_source(mut src: Box<dyn Source>) -> Result<Self> {
        let mut head = [0u8; PDF_HEADER_WITHIN + 3];
        let n = read_head(&mut src, &mut head)?;
        let head = &head[..n];
        src.rewind()?;
        if head.starts_with(b"Rar!\x1a\x07") || head.starts_with(b"RE~^") {
            let archive = rars::ArchiveReader::read_reader(src)?;
            // Names from before RAR stored Unicode are in the packer's code
            // page, Shift JIS for many Japanese scans: guessed for the whole
            // archive, so pages are not all read as the same "??.jpg".
            let legacy = archive.detect_legacy_name_encoding();
            let (names, sizes) = rar_names(archive.members(), legacy);
            return Ok(Self(Inner::Rar { volumes: vec![archive], names, sizes, others: Vec::new() }));
        }
        if head.starts_with(b"7z\xbc\xaf\x27\x1c") {
            let reader = sevenz_rust2::ArchiveReader::new(src, sevenz_rust2::Password::empty())?;
            let stored: Vec<String> = reader
                .archive()
                .files
                .iter()
                .filter(|f| f.has_stream && !f.is_directory)
                .map(|f| f.name.clone())
                .collect();
            let shown = unique(stored.iter().map(|n| tar_name(n.as_bytes()).unwrap_or_default()));
            let names = shown.into_iter().zip(stored).collect();
            let files = &reader.archive().files;
            let sizes = files.iter().map(|f| (f.name.clone(), f.size)).collect();
            let total = || files.iter().map(|f| f.size).fold(0, u64::saturating_add);
            let solid_size = reader.archive().is_solid.then(total);
            return Ok(Self(Inner::SevenZ {
                reader: Some(Box::new(reader)),
                names,
                sizes,
                solid_size,
                solid: None,
                window: None,
                alone: None,
            }));
        }
        // A TAR's mark is in its first header, at byte 257: "ustar\0"
        // (POSIX) or "ustar  \0" (GNU). Checked before the PDF: a TAR whose
        // first file is a PDF has "%PDF" at byte 512. A ZIP's first file,
        // stored as is, can hold the same bytes there.
        let tar_mark = head.get(257..).is_some_and(|h| h.starts_with(b"ustar\0") || h.starts_with(b"ustar  \0"));
        if tar_mark && !head.starts_with(b"PK\x03\x04") {
            let mut tar = tar::Archive::new(src);
            let mut files = Vec::new();
            for e in tar.entries_with_seek()? {
                let e = e?;
                if !matches!(e.header().entry_type(), tar::EntryType::Regular | tar::EntryType::Continuous) {
                    continue;
                }
                let Some(name) = tar_name(&e.path_bytes()) else { continue };
                files.push(TarFile { name, at: e.raw_file_position(), size: e.size() });
            }
            let shown = unique(files.iter().map(|f| f.name.clone()));
            for (f, name) in files.iter_mut().zip(shown) {
                f.name = name;
            }
            return Ok(Self(Inner::Tar { src: tar.into_inner(), files }));
        }
        // Readers take "%PDF" anywhere in the first 1024 bytes, and count
        // the file's offsets from it: some writers put a line first. A ZIP
        // that holds a PDF stored as is has one there too.
        if !head.starts_with(b"PK")
            && let Some(at) = head.windows(4).position(|w| w == b"%PDF")
        {
            // Room for all of it at once: grown as it is read, a 100 MB file
            // is copied over and over.
            let size = src.seek(SeekFrom::End(0))?;
            src.rewind()?;
            let mut data = Vec::new();
            // A damaged book can say more than there is room for: it grows
            // as it is read then.
            let _ = data.try_reserve_exact(usize::try_from(size).unwrap_or(0));
            src.read_to_end(&mut data)?;
            data.drain(..at);
            let pdf = parse_pdf(data)?;
            let pages = pdf.pages().len();
            return Ok(Self(Inner::Pdf { pdf, pages }));
        }
        let zip = zip::ZipArchive::new(src)?;
        let names = zip_names(&zip);
        Ok(Self(Inner::Zip { zip, names }))
    }

    /// The files that read without decoding the whole book once `first` has
    /// been read. None when any file reads on its own.
    ///
    /// A solid 7z's first read decodes the files up to it and `SOLID_AHEAD`
    /// after it, in the order stored (see `picture`). One past the cap of a
    /// kept book (`SOLID_MAX`) keeps none, so only `first` is cheap there.
    pub(crate) fn cheap_names(&self, first: &str) -> Option<Vec<String>> {
        let total = self.solid_size()?;
        let Inner::SevenZ { names, .. } = &self.0 else { return None };
        let Some(at) = names.iter().position(|(shown, _)| shown == first) else { return Some(vec![first.to_owned()]) };
        if total > SOLID_MAX {
            return Some(vec![first.to_owned()]);
        }
        Some(names.iter().take(at + 1 + SOLID_AHEAD).map(|(shown, _)| shown.clone()).collect())
    }

    /// The files to be content with while the book opens, the first page
    /// `first` among them. They are the cheap ones of a solid 7z that takes
    /// long to decode whole. None when all may be read.
    pub(crate) fn opens_with(&self, first: &str) -> Option<Vec<String>> {
        (self.solid_size()? > SOLID_SOON).then(|| self.cheap_names(first)).flatten()
    }

    /// Whether each file of it is decoded from the start of its block again, as
    /// in a solid 7z too large to keep. `each_file` reads such a one.
    pub(crate) fn starts_over(&self) -> bool {
        self.solid_size().is_some_and(|total| total > SOLID_MAX)
    }

    /// The size of a solid 7z's files together. None for any other archive.
    fn solid_size(&self) -> Option<u64> {
        let Inner::SevenZ { solid_size, .. } = &self.0 else { return None };
        *solid_size
    }

    /// Gives `take` the name and bytes of every file of a 7z, in the order
    /// stored, decoding it once. `go_on` is asked before each. Files larger
    /// than `max` are passed over.
    pub(crate) fn each_file(
        &mut self,
        max: u64,
        go_on: &mut dyn FnMut() -> bool,
        take: &mut dyn FnMut(&str, &[u8]),
    ) -> Result<()> {
        let Inner::SevenZ { reader: Some(reader), names, .. } = &mut self.0 else { bail!("not a 7z") };
        #[cfg(any(test, feature = "testing"))]
        BLOCK_PASSES.set(BLOCK_PASSES.get() + 1);
        // Each thread holds up to 256 MB, and the book is being read meanwhile.
        // On 16 threads it took 4 GB, on two 1.5 GB.
        reader.set_thread_count(1);
        let shown: std::collections::HashMap<&str, &str> =
            names.iter().map(|(shown, stored)| (stored.as_str(), shown.as_str())).collect();
        let mut data = Vec::new();
        reader.for_each_entries(|e, r| {
            if !go_on() {
                return Ok(false);
            }
            let Some(name) = shown.get(e.name.as_str()).filter(|_| !e.is_directory && e.size <= max) else {
                std::io::copy(r, &mut std::io::sink())?;
                return Ok(true);
            };
            data.clear();
            r.read_to_end(&mut data)?;
            take(name, &data);
            Ok(true)
        })?;
        Ok(())
    }

    /// Has file `name` of a solid 7z decoded, or on its way. Returns what to wait for before
    /// the file can be read, best without holding the archive. None when it reads at once, as
    /// in any other archive.
    ///
    /// The first read decodes up to it and a few past it. A later one not among
    /// them has a thread decode the rest. With `read_on`, as for a book opened
    /// to be read, the thread starts right away. Its first page is then there
    /// after 0.04 s, without waiting for the few past it.
    ///
    /// One too large to keep gives its first file by itself, for a tile, and has
    /// a thread for the others.
    pub(crate) fn decode_solid(&mut self, name: &str, read_on: bool) -> Result<Option<Wait>> {
        let Inner::SevenZ { reader, names, solid_size, solid, window, alone, .. } = &mut self.0 else {
            return Ok(None);
        };
        let Some(total) = *solid_size else { return Ok(None) };
        let stored = stored_name(names, name)?;
        if total > SOLID_MAX {
            if window.is_none() {
                if !read_on && alone.get_or_insert_with(|| stored.to_owned()) == stored {
                    return Ok(None);
                }
                #[cfg(any(test, feature = "testing"))]
                BLOCK_PASSES.set(BLOCK_PASSES.get() + 1);
                let reader = reader.take().context("the 7z is being decoded")?;
                *window = Some(window_of(*reader));
            }
            let wait = window.as_ref().map(|w| w.wait_for(stored)).transpose()?.flatten();
            return Ok(wait.map(Wait::Near));
        }
        let solid = match solid {
            Some(solid) => solid,
            None if read_on => solid.insert(Solid::new(Default::default(), false)),
            None => {
                let reader = reader.as_mut().context("the 7z is being decoded")?;
                *solid = Some(first_files(reader, stored)?);
                return Ok(None);
            }
        };
        if !solid.started
            && !solid.has(stored)
            && let Some(mut reader) = reader.take()
        {
            #[cfg(any(test, feature = "testing"))]
            BLOCK_PASSES.set(BLOCK_PASSES.get() + 1);
            #[cfg(any(test, feature = "testing"))]
            let mut pause = PAUSE.take();
            // On one thread the pages come at a steady pace. On more, none
            // came before the first chunk was done, 2 s into a 175 MB book,
            // and 7-Zip packs up to 128 MB as one chunk by default, which
            // threads do not make faster.
            reader.set_thread_count(1);
            solid.start(move |sink| {
                reader.for_each_entries_with_decision(|e, r| {
                    // What is passed over is decoded all the same, to reach
                    // the files after it.
                    if e.is_directory {
                        return Ok(sevenz_rust2::EntryDecision::Continue);
                    }
                    match sink.wants(&e.name) {
                        ControlFlow::Break(()) => return Ok(sevenz_rust2::EntryDecision::Stop),
                        ControlFlow::Continue(false) => return Ok(sevenz_rust2::EntryDecision::Continue),
                        ControlFlow::Continue(true) => {}
                    }
                    let mut data = Vec::with_capacity(e.size as usize);
                    r.read_to_end(&mut data)?;
                    sink.put(e.name.clone(), data);
                    #[cfg(any(test, feature = "testing"))]
                    if let Some(pause) = pause.take() {
                        let _ = pause.recv();
                    }
                    Ok(sevenz_rust2::EntryDecision::Continue)
                })?;
                Ok(())
            });
        }
        Ok(solid.wait_for(stored).map(Wait::Kept))
    }

    /// The files besides this one it was read with, or that it waits for. They
    /// are a RAR set's later volumes, and the next one when it is missing.
    pub(crate) fn other_files(&self) -> &[crate::rarset::Stamp] {
        match &self.0 {
            Inner::Rar { others, .. } => others,
            _ => &[],
        }
    }

    /// Gives every file of a RAR the size `size`, as a broken header
    /// would, for the tests.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn forge_sizes(&mut self, size: u64) {
        if let Inner::Rar { sizes, .. } = &mut self.0 {
            sizes.fill(size);
        }
    }

    /// The names of the files in the archive (no folders). A PDF's pages
    /// are named by their number.
    pub fn names(&self) -> Vec<String> {
        match &self.0 {
            Inner::Zip { names, .. } | Inner::Rar { names, .. } => {
                names.iter().filter(|n| !n.is_empty()).cloned().collect()
            }
            Inner::SevenZ { names, .. } => {
                names.iter().filter(|(shown, _)| !shown.is_empty()).map(|(shown, _)| shown.clone()).collect()
            }
            Inner::Tar { files, .. } => files.iter().map(|f| f.name.clone()).collect(),
            Inner::Pdf { pages, .. } => (1..=*pages).map(pdf_page_name).collect(),
        }
    }

    /// The start of file `name`, enough to read a picture's size.
    ///
    /// Of a ZIP or a TAR it is the first bytes. The others decode a file whole,
    /// so of them it is the whole file (if no larger than `max`).
    pub(crate) fn head(&mut self, name: &str, max: u64) -> Result<Vec<u8>> {
        match &mut self.0 {
            Inner::Zip { zip, names } => {
                let mut data = Vec::new();
                zip.by_index(index_of(names, name)?)?.take(HEAD_MAX).read_to_end(&mut data)?;
                Ok(data)
            }
            Inner::Tar { src, files } => tar_file(src, files, name, u64::MAX, HEAD_MAX),
            _ => self.read(name, max),
        }
    }

    /// A PDF's page sizes in points, its pages turned as shown. None for
    /// archives that are not PDFs.
    pub(crate) fn pdf_sizes(&self) -> Option<Vec<(f32, f32)>> {
        let Inner::Pdf { pdf, .. } = &self.0 else { return None };
        Some(pdf.pages().iter().map(|p| p.render_dimensions()).collect())
    }

    /// Whether a PDF says it is read right to left. None when it does not say,
    /// and for archives that are not PDFs.
    pub(crate) fn pdf_rtl(&self) -> Option<bool> {
        use hayro::hayro_syntax::object::{Dict, Name};
        let Inner::Pdf { pdf, .. } = &self.0 else { return None };
        let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id())?;
        let direction = catalog.get::<Dict<'_>>("ViewerPreferences")?.get::<Name<'_>>("Direction")?;
        match direction.as_ref() {
            b"R2L" => Some(true),
            b"L2R" => Some(false),
            _ => None,
        }
    }

    /// A PDF's outline. None for archives that are not PDFs.
    pub(crate) fn pdf_contents(&self) -> Option<Vec<crate::contents::Chapter>> {
        let Inner::Pdf { pdf, .. } = &self.0 else { return None };
        Some(crate::contents::of_pdf(pdf))
    }

    /// The bytes of file `name`, if it is no larger than `max` bytes.
    pub fn read(&mut self, name: &str, max: u64) -> Result<Vec<u8>> {
        Ok(self.picture(name, max)?.into_bytes())
    }

    fn picture(&mut self, name: &str, max: u64) -> Result<Picture> {
        self.picture_at(name, max, PageSize::Viewer)
    }

    /// `picture`, with a PDF page drawn at `size`.
    pub(crate) fn picture_at(&mut self, name: &str, max: u64, size: PageSize) -> Result<Picture> {
        let data = match &mut self.0 {
            Inner::Zip { zip, names } => {
                let mut f = zip.by_index(index_of(names, name)?)?;
                if f.size() > max {
                    bail!("{name} is too large");
                }
                let mut data = Vec::with_capacity(f.size() as usize);
                f.read_to_end(&mut data)?;
                data
            }
            Inner::Rar { volumes, names, sizes, .. } => {
                let i = index_of(names, name)?;
                if sizes[i] > max {
                    bail!("{name} is too large");
                }
                // Held to `max` while it is read too, as a broken header
                // can say a file is smaller than its data is.
                let options = rars::ArchiveReadOptions::with_optional_password(None).with_max_member_output_bytes(max);
                let data = match volumes.as_slice() {
                    [archive] => archive.read_member_at_with_options(i, options)?,
                    set => rars::read_volume_member_at_with_options(set, i, options)?,
                };
                data.with_context(|| format!("{name} holds no data"))?
            }
            Inner::SevenZ { names, sizes, .. } => {
                let stored = stored_name(names, name)?.to_owned();
                if sizes.get(&stored).is_some_and(|&size| size > max) {
                    bail!("{name} is too large");
                }
                self.decode_solid(name, false)?;
                match &mut self.0 {
                    Inner::SevenZ { solid: Some(solid), .. } => solid.take(&stored)?,
                    Inner::SevenZ { window: Some(window), .. } => window.take(&stored)?,
                    Inner::SevenZ { reader: Some(reader), .. } => {
                        #[cfg(any(test, feature = "testing"))]
                        BLOCK_PASSES.set(BLOCK_PASSES.get() + 1);
                        // On all of the cores a book's cover took 4 s and
                        // 4 GB, as they unpack far past it.
                        reader.set_thread_count(1);
                        reader.read_file(&stored)?
                    }
                    _ => bail!("{name} cannot be read"),
                }
            }
            Inner::Tar { src, files } => tar_file(src, files, name, max, u64::MAX)?,
            Inner::Pdf { pdf, pages } => {
                let k = name
                    .strip_suffix(".bmp")
                    .and_then(|n| n.parse::<usize>().ok())
                    .filter(|k| (1..=*pages).contains(k))
                    .with_context(|| format!("no page {name} in the PDF"))?;
                return pdf_page(pdf, k - 1, size).map(Picture::Rendered);
            }
        };
        Ok(Picture::Encoded(data))
    }
}

/// The name in a 7z of the file listed as `name`.
fn stored_name<'a>(names: &'a [(String, String)], name: &str) -> Result<&'a str> {
    let found = names.iter().find(|(shown, _)| shown == name);
    found.map(|(_, stored)| stored.as_str()).with_context(|| format!("no {name} in the archive"))
}

/// Unpacks the files of a 7z around the one being read.
fn window_of(reader: SevenZ) -> Window {
    let archive = reader.archive().clone();
    let unpacker = crate::solid::sevenz::Unpacker::new(archive, reader.into_inner());
    Window::start(unpacker.files(), unpacker)
}

/// Waits for a file of a solid 7z, without holding the book.
pub(crate) enum Wait {
    Kept(crate::solid::Wait),
    Near(window::Wait),
}

impl Wait {
    pub(crate) fn wait(self) {
        match self {
            Self::Kept(wait) => wait.wait(),
            Self::Near(wait) => wait.wait(),
        }
    }
}

/// The files of a solid 7z up to `name` and `SOLID_AHEAD` past it. Those
/// before a damaged one are kept.
fn first_files(reader: &mut SevenZ, name: &str) -> Result<Solid> {
    #[cfg(any(test, feature = "testing"))]
    BLOCK_PASSES.set(BLOCK_PASSES.get() + 1);
    let count = reader.archive().files.iter().filter(|f| !f.is_directory).count();
    // With threads, LZMA2 decodes the block ahead of what is read, so
    // stopping early would save nothing.
    reader.set_thread_count(1);
    let mut got = std::collections::HashMap::new();
    let mut past = None;
    let done = reader.for_each_entries_with_decision(|e, r| {
        if !e.is_directory {
            let mut data = Vec::with_capacity(e.size as usize);
            r.read_to_end(&mut data)?;
            if e.name == name {
                past = Some(0);
            } else if let Some(n) = past.as_mut() {
                *n += 1;
            }
            got.insert(e.name.clone(), data);
        }
        // Stop, not only skip the rest of this block: a 7z of several
        // blocks would go on to the next one.
        Ok(if past.is_none_or(|n| n < SOLID_AHEAD) {
            sevenz_rust2::EntryDecision::Continue
        } else {
            sevenz_rust2::EntryDecision::Stop
        })
    });
    match done {
        Err(e) if !got.contains_key(name) => Err(e.into()),
        _ => {
            let all = got.len() == count;
            Ok(Solid::new(got, all))
        }
    }
}

/// The names of a RAR's files ("" for a folder, so each keeps its place) and
/// their sizes.
///
/// Names from before RAR stored Unicode are in the packer's code page, Shift
/// JIS for many Japanese scans. The code page is guessed over all the volumes,
/// so pages are not all read as the same "??.jpg".
fn rar_names(
    members: impl Iterator<Item = rars::ArchiveMember>,
    legacy: Option<rars::filename::LegacyNameEncoding>,
) -> (Vec<String>, Vec<u64>) {
    let mut sizes = Vec::new();
    let names = unique(members.map(|m| {
        sizes.push(m.meta.unpacked_size);
        // A file that goes on into a volume not read (not there yet), or
        // goes on from one (a later volume opened alone), has no whole
        // data to show.
        if !m.meta.has_payload() || m.meta.is_split_after || m.meta.is_split_before {
            return String::new();
        }
        let name = match m.decoded_name(legacy) {
            Ok(n) => String::from_utf8_lossy(&n).into_owned(),
            Err(_) => m.meta.name_lossy(),
        };
        // As a TAR's: inside the book, or not listed (see `tar_name`).
        tar_name(name.as_bytes()).unwrap_or_default()
    }));
    (names, sizes)
}

/// The names of a ZIP's files as pages' names, "" for a folder or a file that
/// is not listed (see `tar_name`), each once.
///
/// A name that is not UTF-8 is in the code page of the packer's system. The
/// East Asian ones are guessed over the whole archive, as RAR's are. Read as
/// the DOS code page, a character whose second byte is that of `\` (十, 表)
/// became a folder.
fn zip_names(zip: &zip::ZipArchive<Box<dyn Source>>) -> Vec<String> {
    let old = || zip.file_names_raw().filter(|n| std::str::from_utf8(n).is_err());
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    for name in old() {
        detector.feed(name, false);
        // No name holds one, so a character does not run on into the next.
        detector.feed(b"\0", false);
    }
    detector.feed(b"", true);
    use encoding_rs::{BIG5, EUC_JP, EUC_KR, GB18030, GBK, SHIFT_JIS};
    let guess = Some(detector.guess(None, chardetng::Utf8Detection::Deny))
        .filter(|e| [SHIFT_JIS, EUC_JP, GBK, GB18030, BIG5, EUC_KR].contains(e))
        .filter(|e| old().all(|n| e.decode_without_bom_handling_and_without_replacement(n).is_some()));
    let names = zip.file_names_raw().enumerate().map(|(i, raw)| {
        let old = guess.filter(|_| std::str::from_utf8(raw).is_err());
        let name = match old.and_then(|e| e.decode_without_bom_handling_and_without_replacement(raw)) {
            Some(name) => name,
            None => zip.name_for_index(i).and_then(|n| n.ok()).unwrap_or_default(),
        };
        // Some Windows packers separate folders with `\`.
        if name.ends_with(['/', '\\']) { String::new() } else { tar_name(name.as_bytes()).unwrap_or_default() }
    });
    unique(names)
}

/// Where file `name` is among the `names` of an archive's files.
fn index_of(names: &[String], name: &str) -> Result<usize> {
    names.iter().position(|n| n == name).with_context(|| format!("no {name} in the archive"))
}

/// A TAR member's name as a page's name, with "/" between folders. None for a
/// name with "..", which points out of the book.
///
/// The "./", "/" and drives ("C:") a packer may put first are left out, so that
/// the book's path joined with the name stays inside the book.
fn tar_name(raw: &[u8]) -> Option<String> {
    let name = String::from_utf8_lossy(raw).replace('\\', "/");
    let mut parts = Vec::new();
    for part in name.split('/') {
        let part = if parts.is_empty() { without_drives(part) } else { part };
        match part {
            ".." => return None,
            "" | "." => {}
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `part` without the drives ("C:") in front of it.
fn without_drives(mut part: &str) -> &str {
    while let [letter, b':', ..] = part.as_bytes()
        && letter.is_ascii_alphabetic()
    {
        part = &part[2..];
    }
    part
}

/// Up to `limit` bytes of file `name` in a TAR, if the file is no larger than
/// `max` bytes. This takes one seek and one read, as the TAR stores it whole.
fn tar_file(src: &mut dyn Source, files: &[TarFile], name: &str, max: u64, limit: u64) -> Result<Vec<u8>> {
    let f = files.iter().find(|f| f.name == name).with_context(|| format!("no {name} in the archive"))?;
    if f.size > max {
        bail!("{name} is too large");
    }
    let len = f.size.min(limit);
    src.seek(SeekFrom::Start(f.at))?;
    // No room set aside from the header's size: a damaged header can claim
    // far more bytes than the file holds.
    let mut data = Vec::new();
    src.take(len).read_to_end(&mut data)?;
    if data.len() as u64 != len {
        bail!("{name} is cut short");
    }
    Ok(data)
}

/// `names` with each one a name of its own, so every name reads one file.
///
/// One met before gets its place in the archive before its extension
/// ("p~3.jpg"), or a higher number when another file already has that name.
#[expect(clippy::expect_used, reason = "the numbers do not run out before the names do")]
fn unique(names: impl Iterator<Item = String>) -> Vec<String> {
    let names: Vec<String> = names.collect();
    let mut taken: std::collections::HashSet<String> = names.iter().cloned().collect();
    let mut seen = std::collections::HashSet::new();
    // Per name, the next number to try: each number is tried once.
    let mut next: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    names
        .into_iter()
        .enumerate()
        .map(|(k, n)| {
            if n.is_empty() || seen.insert(n.clone()) {
                return n;
            }
            let (stem, ext) = match n.rsplit_once('.') {
                Some((stem, ext)) => (stem, format!(".{ext}")),
                None => (n.as_str(), String::new()),
            };
            let first = next.get(&n).map_or(k, |&j| j.max(k));
            let (j, name) = (first..)
                .map(|j| (j, format!("{stem}~{j}{ext}")))
                .find(|(_, c)| taken.insert(c.clone()))
                .expect("a free number");
            next.insert(n, j + 1);
            name
        })
        .collect()
}

/// How far into a PDF its "%PDF" header may start, in bytes. The head read
/// holds three bytes more, for the rest of the header.
const PDF_HEADER_WITHIN: usize = 1024;

/// Fills `buf` from the start of `src` and returns how many bytes it got, which
/// is fewer when the file is shorter.
fn read_head(src: &mut dyn Source, buf: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match src.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

fn pdf_page_name(k: usize) -> String {
    format!("{k:04}.bmp")
}

/// Page `k` (from 0) of `pdf`, drawn on white.
fn pdf_page(pdf: &hayro::hayro_syntax::Pdf, k: usize, size: PageSize) -> Result<hayro::vello_cpu::Pixmap> {
    use hayro::{PixmapSettings, RenderCache, RenderSettings};
    let pages = pdf.pages();
    let page = pages.get(k).with_context(|| format!("no page {} in the PDF", k + 1))?;
    let (w, h) = page.render_dimensions();
    if w <= 0.0 || h <= 0.0 {
        bail!("page {} has no size", k + 1);
    }
    // The long side PDF_PAGE_PX, the short at least half that: a long strip
    // drawn by its length alone would be too narrow to read zoomed in.
    let scale = (PDF_PAGE_PX / w.max(h)).max(PDF_PAGE_PX / 2.0 / w.min(h));
    // The side and pixel caps come last: a quarter at least gave a page
    // made up 100,000 points square 25,000 pixels a side.
    let most = (PDF_SIDE_MAX / w.max(h)).min((PDF_PIXELS_MAX / (w * h)).sqrt());
    let scale = scale.clamp(0.25, 8.0).min(most);
    let scale = match size {
        PageSize::Viewer => scale,
        PageSize::Short(s) => scale.min(s as f32 / w.min(h)),
        PageSize::Long(l) => scale.max(l as f32 / w.max(h)).min(most),
    };
    #[cfg(any(test, feature = "testing"))]
    PDF_PIXELS.set(PDF_PIXELS.get() + ((w * scale) as u64) * ((h * scale) as u64));
    let px = hayro::render(
        page,
        &RenderCache::new(),
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE },
    );
    Ok(px)
}

#[cfg(any(test, feature = "testing"))]
std::thread_local! { pub static PDF_PIXELS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }

#[cfg(any(test, feature = "testing"))]
std::thread_local! { pub static PDF_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// Parses a PDF. Tests count the calls, as a book's PDF is parsed once.
fn parse_pdf(data: Vec<u8>) -> Result<hayro::hayro_syntax::Pdf> {
    #[cfg(any(test, feature = "testing"))]
    PDF_PARSES.set(PDF_PARSES.get() + 1);
    hayro::hayro_syntax::Pdf::new(data).map_err(|e| anyhow::anyhow!("not a readable PDF: {e:?}"))
}

#[cfg(any(test, feature = "testing"))]
std::thread_local! { pub static BMP_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// A 24-bit BMP of `rgba` (`w` x `h`, opaque).
fn bmp(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    #[cfg(any(test, feature = "testing"))]
    BMP_WRITES.set(BMP_WRITES.get() + 1);
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    // Negative: rows run top to bottom.
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for y in 0..h {
        let start = out.len();
        for p in rgba[y * w * 4..(y + 1) * w * 4].as_chunks::<4>().0 {
            out.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        out.resize(start + row, 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A set of RAR volumes holding `pages`, each `size` bytes, written to
    /// `dir` under `name(k)` for volume k (counting from 0).
    fn rar_set(dir: &Path, format: rars::ArchiveVersion, pages: usize, size: usize, name: impl Fn(usize) -> String) {
        let mut b = rars::Builder::new(format).store(true).volume_size(Some(size * 3 / 2));
        for k in 0..pages {
            let data: Vec<u8> = (0..size).map(|i| (i * 7 + k) as u8).collect();
            b.add_bytes(format!("{k:02}.jpg").into_bytes(), data, None, None).unwrap();
        }
        let volumes = b.build_volumes(None).unwrap();
        assert!(volumes.len() > 1, "the pages fill more than one volume");
        for (k, v) in volumes.iter().enumerate() {
            std::fs::write(dir.join(name(k)), v).unwrap();
        }
    }

    /// A PDF book is parsed once, however many of its pages are drawn and its
    /// page sizes read. Each parse copied and read the whole file.
    #[test]
    fn a_pdf_is_parsed_once_for_all_its_pages() {
        let dir = crate::test_dir::TempDir::new("pdfonce");
        let path = dir.join("pages.pdf");
        crate::book::tests::pdf_of(&path, 3);
        let before = PDF_PARSES.get();
        let mut a = Archive::open(&path).unwrap();
        for name in ["0001.bmp", "0002.bmp", "0003.bmp", "0001.bmp"] {
            a.picture(name, u64::MAX).unwrap();
        }
        assert_eq!(a.pdf_sizes().map(|s| s.len()), Some(3));
        assert_eq!(PDF_PARSES.get() - before, 1, "parsed once");
    }

    /// The first read of a solid 7z decodes the page and the few after it, for
    /// a tile. A page past them decodes the rest. Both give the bytes stored.
    #[test]
    fn a_solid_7z_decodes_a_few_pages_for_a_tile_and_the_rest_when_read_on() {
        let dir = crate::test_dir::TempDir::new("solid7z");
        let path = dir.join("solid.cb7");
        let pages: Vec<(String, Vec<u8>)> =
            (0..10).map(|k| (format!("{k:02}.jpg"), (0..4000).map(|i| (i * 13 + k) as u8).collect())).collect();
        let mut w = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
        let entries = pages.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
        let readers = pages.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
        w.push_archive_entries(entries, readers).unwrap();
        w.finish().unwrap();
        let decoded = |a: &Archive| match &a.0 {
            Inner::SevenZ { solid: Some(solid), .. } => solid.decoded(),
            _ => (0, false),
        };
        let mut a = Archive::open(&path).unwrap();
        assert_eq!(a.read("00.jpg", u64::MAX).unwrap(), pages[0].1);
        assert_eq!(decoded(&a), (1 + SOLID_AHEAD, false), "the cover and the pages a tile shows");
        assert_eq!(a.read("03.jpg", u64::MAX).unwrap(), pages[3].1);
        assert_eq!(decoded(&a), (1 + SOLID_AHEAD, false), "a tile's page comes from the first pass");
        assert_eq!(a.read("09.jpg", u64::MAX).unwrap(), pages[9].1);
        assert_eq!(decoded(&a).0, 10, "a page past them decodes the whole book");
    }

    /// A page whose paper is made up huge (a MediaBox 100,000 points square) is
    /// drawn within the size cap. At a quarter of its points it was 25,000
    /// pixels square, 2.5 GB.
    #[test]
    fn a_page_of_made_up_size_is_drawn_within_the_cap() {
        let dir = crate::test_dir::TempDir::new("hugepdf");
        let path = dir.join("huge.pdf");
        crate::book::tests::pdf_sized(&path, 1, (100_000, 100_000));
        let mut a = Archive::open(&path).unwrap();
        let before = PDF_PIXELS.get();
        let _ = a.picture("0001.bmp", u64::MAX);
        let drawn = PDF_PIXELS.get() - before;
        assert!(drawn <= PDF_PIXELS_MAX as u64, "drew {drawn} pixels");
    }

    /// A ZIP member whose header says it is small, its data a bomb that
    /// inflates far past that.
    ///
    /// Reading fails once past the size its header gives (the zip crate checks
    /// it), instead of inflating all of it into memory.
    #[test]
    fn a_zip_member_larger_than_its_header_says_stops_at_the_limit() {
        use std::io::Write as _;
        let mut zip = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut zip));
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file("p.jpg", opts).unwrap();
            w.write_all(&vec![0u8; 10 << 20]).unwrap();
            w.finish().unwrap();
        }
        // The uncompressed size, 10 MB, written as 100 in both headers.
        let real = (10u32 << 20).to_le_bytes();
        let mut patched = 0;
        for at in 0..zip.len() - 4 {
            if zip[at..at + 4] == real {
                zip[at..at + 4].copy_from_slice(&100u32.to_le_bytes());
                patched += 1;
            }
        }
        assert!(patched >= 2, "both headers patched ({patched})");
        let dir = crate::test_dir::TempDir::new("zipbomb");
        let path = dir.join("bomb.cbz");
        std::fs::write(&path, &zip).unwrap();
        let mut a = Archive::open(&path).unwrap();
        let err = a.read("p.jpg", 1000).unwrap_err().to_string();
        assert!(err.contains("larger than its declared"), "{err}");
    }

    /// The pages of a solid 7z that a tile flips through all come from its
    /// first read. None of them decodes the whole book.
    #[test]
    fn the_cheap_pages_of_a_solid_7z_read_without_decoding_it_all() {
        let dir = crate::test_dir::TempDir::new("cheap7z");
        let path = dir.join("solid.cb7");
        let pages: Vec<(String, Vec<u8>)> =
            (0..20).map(|k| (format!("{k:02}.jpg"), (0..4000).map(|i| (i * 11 + k) as u8).collect())).collect();
        let mut w = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
        let entries = pages.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
        let readers = pages.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
        w.push_archive_entries(entries, readers).unwrap();
        w.finish().unwrap();
        let mut a = Archive::open(&path).unwrap();
        assert_eq!(a.read("00.jpg", u64::MAX).unwrap(), pages[0].1);
        let cheap = a.cheap_names("00.jpg").unwrap();
        assert_eq!(cheap.len(), 1 + SOLID_AHEAD);
        for name in &cheap {
            let data = &pages.iter().find(|(n, _)| n == name).unwrap().1;
            assert_eq!(&a.read(name, u64::MAX).unwrap(), data);
        }
        let Inner::SevenZ { solid: Some(solid), .. } = &a.0 else { panic!("a solid 7z") };
        assert!(!solid.started, "the whole book was not decoded");
        // A ZIP's pages each read on their own.
        let zip = dir.join("plain.cbz");
        crate::book::tests::zip_of(&zip, &[("1.jpg", b"one")]);
        assert_eq!(Archive::open(&zip).unwrap().cheap_names("1.jpg"), None);
    }

    /// The files a solid 7z's first read keeps follow the order stored, not the
    /// pages' order. With a ComicInfo.xml among them, the fifth page is not one
    /// of them, and reading it decoded the whole book.
    #[test]
    fn the_cheap_names_of_a_solid_7z_follow_the_order_stored() {
        let dir = crate::test_dir::TempDir::new("cheaporder");
        let path = dir.join("solid.cb7");
        let mut files: Vec<(String, Vec<u8>)> =
            vec![("00.jpg".into(), vec![1; 500]), ("ComicInfo.xml".into(), b"<x/>".to_vec())];
        files.extend((1..10).map(|k| (format!("{k:02}.jpg"), vec![k as u8; 500])));
        let mut w = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
        let entries = files.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
        let readers = files.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
        w.push_archive_entries(entries, readers).unwrap();
        w.finish().unwrap();
        let mut a = Archive::open(&path).unwrap();
        a.read("00.jpg", u64::MAX).unwrap();
        let cheap = a.cheap_names("00.jpg").unwrap();
        assert!(!cheap.contains(&"04.jpg".to_string()), "{cheap:?}");
        for name in cheap.iter().filter(|n| n.ends_with(".jpg")) {
            a.read(name, u64::MAX).unwrap();
        }
        let Inner::SevenZ { solid: Some(solid), .. } = &a.0 else { panic!("a solid 7z") };
        assert!(!solid.started, "no read past the first one's files decoded the whole book");
    }

    /// Pages of a solid 7z too large to keep, read on and back. It was unpacked
    /// from its start for each of them.
    #[test]
    fn a_large_solid_7z_is_not_unpacked_for_every_page() {
        let dir = crate::test_dir::TempDir::new("large7z");
        for blocks in [1, 3] {
            let path = dir.join(format!("{blocks}.cb7"));
            let pages: Vec<(String, Vec<u8>)> = (0..60u32)
                .map(|k| (format!("in/{k:02}.jpg"), (0..200_000).map(|i| (i * 7 + i / 251 * k + k) as u8).collect()))
                .collect();
            let mut w = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
            let folder = sevenz_rust2::ArchiveEntry::new_directory("in");
            w.push_archive_entry::<&[u8]>(folder, None).unwrap();
            for block in pages.chunks(60 / blocks) {
                let entries = block.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
                let readers = block.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
                w.push_archive_entries(entries, readers).unwrap();
            }
            w.finish().unwrap();
            let mut a = Archive::open(&path).unwrap();
            assert!(a.starts_over());
            let mut read = |k: usize| assert!(a.read(&pages[k].0, u64::MAX).unwrap() == pages[k].1, "page {k}");
            // On, with a look at the page before, then to the end and back.
            for k in 0..30 {
                read(k);
                read(k.saturating_sub(1));
            }
            [59, 58, 3, 4, 2, 40].into_iter().for_each(&mut read);
            let Inner::SevenZ { window: Some(window), .. } = &a.0 else { panic!("a large solid 7z") };
            let passes = window.passes();
            assert!(passes.len() <= 3 + blocks, "{passes:?}");
        }
    }

    /// The first read of a 7z of two solid blocks stops in the first block and
    /// does not go on to decode the second.
    #[test]
    fn a_first_read_of_a_two_block_7z_stops_in_the_first_block() {
        let dir = crate::test_dir::TempDir::new("twoblock7z");
        let path = dir.join("two.cb7");
        let pages: Vec<(String, Vec<u8>)> =
            (0..20).map(|k| (format!("{k:02}.jpg"), (0..4000).map(|i| (i * 7 + k) as u8).collect())).collect();
        let mut w = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
        for block in pages.chunks(10) {
            let entries = block.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
            let readers = block.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
            w.push_archive_entries(entries, readers).unwrap();
        }
        w.finish().unwrap();
        let mut a = Archive::open(&path).unwrap();
        assert_eq!(a.read("00.jpg", u64::MAX).unwrap(), pages[0].1);
        let Inner::SevenZ { solid: Some(solid), .. } = &a.0 else { panic!("a solid 7z") };
        assert!(!solid.started && !solid.has("10.jpg"), "the second block is left: {:?}", solid.decoded());
        assert_eq!(a.read("15.jpg", u64::MAX).unwrap(), pages[15].1);
    }

    /// Every page of a RAR set reads from its first volume, the page split
    /// between two volumes included.
    #[test]
    fn a_rar_set_reads_as_one_book() {
        type Naming = fn(usize) -> String;
        let sets: [(rars::ArchiveVersion, Naming); 3] = [
            (rars::ArchiveVersion::Rar50, |k| format!("story.part{}.rar", k + 1)),
            (rars::ArchiveVersion::Rar40, |k| format!("story.part{}.rar", k + 1)),
            (rars::ArchiveVersion::Rar40, |k| if k == 0 { "story.rar".into() } else { format!("story.r{:02}", k - 1) }),
        ];
        for (format, name) in sets {
            let dir = crate::test_dir::TempDir::new("rar-set");
            rar_set(&dir, format, 6, 40_000, name);
            let mut a = Archive::open(&dir.join(name(0))).unwrap();
            let names = a.names();
            assert_eq!(names, (0..6).map(|k| format!("{k:02}.jpg")).collect::<Vec<_>>(), "{format:?} {}", name(0));
            for (k, n) in names.iter().enumerate() {
                let data = a.read(n, u64::MAX).unwrap();
                assert_eq!(data.len(), 40_000, "{n}");
                assert_eq!(data[1], (7 + k) as u8, "{n}");
            }
        }
    }

    #[test]
    fn a_bmp_pads_its_rows_to_four_bytes() {
        // 1 x 2: red over blue, each row 3 bytes padded to 4.
        let b = bmp(1, 2, &[255, 0, 0, 255, 0, 0, 255, 255]);
        assert_eq!(b.len(), 54 + 8);
        assert_eq!(&b[54..62], &[0, 0, 255, 0, 255, 0, 0, 0]);
        let img = image::load_from_memory(&b).unwrap().to_rgb8();
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0]);
        assert_eq!(img.get_pixel(0, 1).0, [0, 0, 255]);
    }

    /// A TAR stores a page as it is, so its head is only its first bytes,
    /// as of a ZIP.
    #[test]
    fn the_head_of_a_tar_page_is_its_first_bytes() {
        let page: Vec<u8> = (0..HEAD_MAX as usize + 1000).map(|k| (k % 251) as u8).collect();
        let mut b = tar::Builder::new(Vec::new());
        for name in ["p0.jpg", "p1.jpg"] {
            let mut h = tar::Header::new_gnu();
            h.set_size(page.len() as u64);
            b.append_data(&mut h, name, page.as_slice()).unwrap();
        }
        let mut a = Archive::from_bytes(b.into_inner().unwrap()).unwrap();
        assert_eq!(a.head("p1.jpg", u64::MAX).unwrap(), page[..HEAD_MAX as usize]);
        assert_eq!(a.read("p1.jpg", u64::MAX).unwrap(), page);
    }

    /// A page a TAR is cut short in is an error, not a shorter picture.
    #[test]
    fn a_tar_page_cut_short_is_an_error() {
        let mut b = tar::Builder::new(Vec::new());
        for (name, len) in [("p1.jpg", 600), ("p2.jpg", 3000)] {
            let mut h = tar::Header::new_gnu();
            h.set_size(len as u64);
            b.append_data(&mut h, name, vec![1u8; len].as_slice()).unwrap();
        }
        let mut data = b.into_inner().unwrap();
        // p1's header, its 600 bytes padded to 1024, p2's header, then 1000
        // of p2's 3000 bytes.
        data.truncate(512 + 1024 + 512 + 1000);
        let mut a = Archive::from_bytes(data).unwrap();
        assert_eq!(a.read("p1.jpg", u64::MAX).unwrap().len(), 600);
        assert!(a.read("p2.jpg", u64::MAX).is_err());
        assert!(a.head("p2.jpg", u64::MAX).is_err());
    }

    /// A ZIP whose first file, stored as is, has a TAR's mark at byte 257
    /// is still read as a ZIP.
    #[test]
    fn a_zip_with_a_tar_mark_at_byte_257_stays_a_zip() {
        let zip_with = |notes: &[u8]| {
            let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [("notes.txt", notes), ("p.jpg", b"jpg")] {
                w.start_file(name, opts).unwrap();
                std::io::Write::write_all(&mut w, data).unwrap();
            }
            w.finish().unwrap().into_inner()
        };
        let at = zip_with(b"MARK").windows(4).position(|w| w == b"MARK").unwrap();
        let mut notes = vec![b' '; 257 - at];
        notes.extend_from_slice(b"ustar\0");
        let data = zip_with(&notes);
        assert_eq!(&data[257..263], b"ustar\0");
        let a = Archive::from_bytes(data).unwrap();
        assert_eq!(a.names(), ["notes.txt", "p.jpg"]);
    }

    /// Of two files of one name, and a third named as the second is renamed,
    /// each gets a name of its own, and each name reads its own file.
    #[test]
    fn a_renamed_duplicate_takes_a_name_no_file_has() {
        let mut b = tar::Builder::new(Vec::new());
        for (name, data) in [("p.jpg", b"A"), ("p.jpg", b"B"), ("p~1.jpg", b"C")] {
            let mut h = tar::Header::new_gnu();
            h.set_size(1);
            b.append_data(&mut h, name, data.as_slice()).unwrap();
        }
        let mut a = Archive::from_bytes(b.into_inner().unwrap()).unwrap();
        let names = a.names();
        assert_eq!(names, ["p.jpg", "p~2.jpg", "p~1.jpg"]);
        for (name, data) in names.iter().zip([b"A", b"B", b"C"]) {
            assert_eq!(a.read(name, u64::MAX).unwrap(), data, "{name}");
        }
    }
}

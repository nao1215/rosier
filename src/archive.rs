//! The files a book is made of: ZIP (CBZ, EPUB), RAR (CBR), 7z (CB7) and
//! PDF, read without extracting anything to disk. Which one a file is comes
//! from its first bytes, not its name: many a .cbr is a ZIP.
//!
//! PDF pages go to the viewer as rendered pixels. Byte-oriented readers get a BMP.

use std::io::{Cursor, Read, Seek};
use std::path::Path;

use anyhow::{Context as _, Result, bail};

/// A source of bytes an archive reads from: the file, or the bytes of an
/// archive held inside another.
pub(crate) trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

pub(crate) struct Archive(Inner);

pub(crate) enum Picture {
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

enum Inner {
    Zip(zip::ZipArchive<Box<dyn Source>>),
    Rar {
        archive: Box<rars::Archive>,
        names: Vec<String>,
    },
    SevenZ {
        reader: Box<sevenz_rust2::ArchiveReader<Box<dyn Source>>>,
        /// Each file's name with "/" between folders, and as stored (some
        /// tools store "\\").
        names: Vec<(String, String)>,
        /// A solid 7z's files, decoded together on the first read.
        solid: Option<std::collections::HashMap<String, Vec<u8>>>,
    },
    Pdf {
        data: Vec<u8>,
        pages: usize,
    },
}

/// How much of a page `head` reads from a ZIP: a picture's size is in its
/// first bytes, past an EXIF block (with its thumbnail) at most.
pub(crate) const HEAD_MAX: u64 = 256 << 10;

/// The tallest a PDF page is drawn, in pixels: a full screen's height with
/// room to zoom a little.
const PDF_PAGE_PX: f32 = 2400.0;

/// The longest side a PDF page is drawn with, in pixels: what a GPU takes
/// as one picture.
const PDF_SIDE_MAX: f32 = 16384.0;

/// The largest solid 7z kept decoded in memory. Read a file at a time, a
/// solid 7z decodes its whole block for each one: 1.8 s a page for a
/// 68-page, 41 MB comic. Decoded once and kept, the book costs those 1.8 s
/// once. A larger one is read a file at a time.
const SOLID_MAX: u64 = 512 << 20;

impl Archive {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let f = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
        Self::from_source(Box::new(std::io::BufReader::new(f)))
    }

    /// An archive held in memory, such as one inside another.
    pub(crate) fn from_bytes(data: Vec<u8>) -> Result<Self> {
        Self::from_source(Box::new(Cursor::new(data)))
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
            let names = unique(archive.members().map(|m| {
                if !m.meta.has_payload() {
                    return String::new();
                }
                let name = match m.decoded_name(legacy) {
                    Ok(n) => String::from_utf8_lossy(&n).into_owned(),
                    Err(_) => m.meta.name_lossy(),
                };
                name.replace('\\', "/")
            }));
            return Ok(Self(Inner::Rar { archive: Box::new(archive), names }));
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
            let shown = unique(stored.iter().map(|n| n.replace('\\', "/")));
            let names = shown.into_iter().zip(stored).collect();
            return Ok(Self(Inner::SevenZ { reader: Box::new(reader), names, solid: None }));
        }
        // Readers take "%PDF" anywhere in the first 1024 bytes, and count
        // the file's offsets from it: some writers put a line first. A ZIP
        // that holds a PDF stored as is has one there too.
        if !head.starts_with(b"PK")
            && let Some(at) = head.windows(4).position(|w| w == b"%PDF")
        {
            let mut data = Vec::new();
            src.read_to_end(&mut data)?;
            data.drain(..at);
            let pages = hayro::hayro_syntax::Pdf::new(data.clone())
                .map_err(|e| anyhow::anyhow!("not a readable PDF: {e:?}"))?
                .pages()
                .len();
            return Ok(Self(Inner::Pdf { data, pages }));
        }
        Ok(Self(Inner::Zip(zip::ZipArchive::new(src)?)))
    }

    /// The names of the files in the archive (no folders). A PDF's pages
    /// are named by their number.
    pub(crate) fn names(&self) -> Vec<String> {
        match &self.0 {
            // Some Windows packers separate folders with `\`: listed with
            // `/`, as a page's path inside the book is written.
            Inner::Zip(z) => z
                .file_names()
                .filter_map(|n| n.ok().map(|n| n.replace('\\', "/")))
                .filter(|n| !n.ends_with('/'))
                .collect(),
            Inner::Rar { names, .. } => names.iter().filter(|n| !n.is_empty()).cloned().collect(),
            Inner::SevenZ { names, .. } => names.iter().map(|(shown, _)| shown.clone()).collect(),
            Inner::Pdf { pages, .. } => (1..=*pages).map(pdf_page_name).collect(),
        }
    }

    /// The start of file `name`, enough to read a picture's size: of a ZIP
    /// its first bytes, of the others the whole file (if no larger than
    /// `max`), as they decode a file whole.
    pub(crate) fn head(&mut self, name: &str, max: u64) -> Result<Vec<u8>> {
        if let Inner::Zip(z) = &mut self.0 {
            let mut data = Vec::new();
            z.by_index(zip_index(z, name)?)?.take(HEAD_MAX).read_to_end(&mut data)?;
            return Ok(data);
        }
        self.read(name, max)
    }

    /// A PDF's page sizes in points, its pages turned as shown; None for
    /// archives that are not PDFs.
    pub(crate) fn pdf_sizes(&self) -> Option<Vec<(f32, f32)>> {
        let Inner::Pdf { data, .. } = &self.0 else { return None };
        let pdf = hayro::hayro_syntax::Pdf::new(data.clone()).ok()?;
        Some(pdf.pages().iter().map(|p| p.render_dimensions()).collect())
    }

    /// The bytes of file `name`, if it is no larger than `max` bytes.
    pub(crate) fn read(&mut self, name: &str, max: u64) -> Result<Vec<u8>> {
        Ok(self.picture(name, max)?.into_bytes())
    }

    pub(crate) fn picture(&mut self, name: &str, max: u64) -> Result<Picture> {
        let data = match &mut self.0 {
            Inner::Zip(z) => {
                let mut f = z.by_index(zip_index(z, name)?)?;
                if f.size() > max {
                    bail!("{name} is too large");
                }
                let mut data = Vec::with_capacity(f.size() as usize);
                f.read_to_end(&mut data)?;
                data
            }
            Inner::Rar { archive, names } => {
                let i = names.iter().position(|n| n == name).with_context(|| format!("no {name} in the archive"))?;
                let size = archive.members().nth(i).map_or(0, |m| m.meta.unpacked_size);
                if size > max {
                    bail!("{name} is too large");
                }
                archive.read_member_at(i, None)?.with_context(|| format!("{name} holds no data"))?
            }
            Inner::SevenZ { reader, names, solid } => {
                let Some((_, name)) = names.iter().find(|(shown, _)| shown == name) else {
                    bail!("no {name} in the archive");
                };
                let files = &reader.archive().files;
                let size = files.iter().find(|f| &f.name == name).map_or(0, |f| f.size);
                if size > max {
                    bail!("{name} is too large");
                }
                let total: u64 = files.iter().map(|f| f.size).sum();
                if solid.is_none() && reader.archive().is_solid && total <= SOLID_MAX {
                    let mut all = std::collections::HashMap::new();
                    reader.for_each_entries(|e, r| {
                        if !e.is_directory {
                            let mut data = Vec::with_capacity(e.size as usize);
                            r.read_to_end(&mut data)?;
                            all.insert(e.name.clone(), data);
                        }
                        Ok(true)
                    })?;
                    *solid = Some(all);
                }
                match solid.as_ref().and_then(|all| all.get(name.as_str())) {
                    Some(data) => data.clone(),
                    None => reader.read_file(name)?,
                }
            }
            Inner::Pdf { data, pages } => {
                let k = name
                    .strip_suffix(".bmp")
                    .and_then(|n| n.parse::<usize>().ok())
                    .filter(|k| (1..=*pages).contains(k))
                    .with_context(|| format!("no page {name} in the PDF"))?;
                return pdf_page(data, k - 1).map(Picture::Rendered);
            }
        };
        Ok(Picture::Encoded(data))
    }
}

/// Where file `name` (as `names` lists it) is in a ZIP: stored as listed,
/// or with `\` between its folders.
fn zip_index(z: &zip::ZipArchive<Box<dyn Source>>, name: &str) -> Result<usize> {
    z.index_for_name(name)
        .or_else(|| z.index_for_name(&name.replace('/', "\\")))
        .with_context(|| format!("no {name} in the archive"))
}

/// `names` with each one met before given its place in the archive before
/// its extension ("p~3.jpg"), so every name reads one file.
fn unique(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    names
        .enumerate()
        .map(|(k, n)| {
            if n.is_empty() || seen.insert(n.clone()) {
                return n;
            }
            match n.rsplit_once('.') {
                Some((stem, ext)) => format!("{stem}~{k}.{ext}"),
                None => format!("{n}~{k}"),
            }
        })
        .collect()
}

/// Reads up to `buf.len()` bytes from the start; a file shorter than that
/// gives what it has.
/// The last byte at which a PDF's "%PDF" header may start, plus one. The
/// head read holds three bytes more, for the rest of the header.
const PDF_HEADER_WITHIN: usize = 1024;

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

/// Page `k` (from 0) of the PDF in `data`, drawn on white.
fn pdf_page(data: &[u8], k: usize) -> Result<hayro::vello_cpu::Pixmap> {
    use hayro::{PixmapSettings, RenderCache, RenderSettings};
    let pdf = hayro::hayro_syntax::Pdf::new(data.to_vec()).map_err(|e| anyhow::anyhow!("not a readable PDF: {e:?}"))?;
    let pages = pdf.pages();
    let page = pages.get(k).with_context(|| format!("no page {} in the PDF", k + 1))?;
    let (w, h) = page.render_dimensions();
    if w <= 0.0 || h <= 0.0 {
        bail!("page {} has no size", k + 1);
    }
    // The long side PDF_PAGE_PX, the short at least half that: a long strip
    // drawn by its length alone would be too narrow to read zoomed in.
    let scale = (PDF_PAGE_PX / w.max(h)).max(PDF_PAGE_PX / 2.0 / w.min(h));
    let scale = scale.min(PDF_SIDE_MAX / w.max(h)).clamp(0.25, 8.0);
    let px = hayro::render(
        page,
        &RenderCache::new(),
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE },
    );
    Ok(px)
}

#[cfg(test)]
std::thread_local! { pub(crate) static BMP_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// A 24-bit BMP of `rgba` (`w` x `h`, opaque).
fn bmp(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    #[cfg(test)]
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
}

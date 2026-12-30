//! Krita (.kra), OpenRaster (.ora) and CLIP STUDIO PAINT (.clip) files, shown by
//! the flattened picture they carry. rosier does not draw their layers.
//!
//! The first two are ZIP archives that hold the canvas as `mergedimage.png`. A
//! .clip file is a row of chunks, one of them an SQLite database with a PNG of
//! the canvas, which is a smaller one for a large canvas.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

/// The extensions of the files read here.
pub(crate) const LAYERED: [&str; 3] = ["kra", "ora", "clip"];

/// The most the flattened picture may take, still compressed as PNG. The
/// database of a .clip file may take as much.
const MERGED_MAX: u64 = 256 << 20;

/// Whether the file at `path` is one of these, by its name.
pub fn is_layered(path: &Path) -> bool {
    crate::exts::ext_lower(path).is_some_and(|e| LAYERED.contains(&e.as_str()))
}

/// The flattened picture of the file at `path`, as PNG. Only that is read, as
/// the layers may take hundreds of megabytes.
pub(crate) fn merged_in(path: &Path) -> Result<Vec<u8>> {
    let data = merged(path, MERGED_MAX + 1)?;
    ensure!(data.len() as u64 <= MERGED_MAX, "the flattened picture is too large");
    Ok(data)
}

/// The width and height of the canvas of the file at `path`. None when the
/// picture may be turned by its Exif, which its thumbnail then tells.
pub(crate) fn size(path: &Path) -> Option<(u32, u32)> {
    let head = merged(path, 64 << 10).ok()?;
    if head.windows(4).any(|w| w == b"eXIf") {
        return None;
    }
    png_size(&head)
}

/// The width and height a PNG says at its start.
fn png_size(head: &[u8]) -> Option<(u32, u32)> {
    let be32 = |o: usize| head.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    be32(16).zip(be32(20)).filter(|_| head[12..16] == *b"IHDR")
}

/// Up to `most` bytes of the picture in the database of a .clip file.
fn clip_picture(db: &rusqlite::Connection, most: u64) -> Result<Vec<u8>> {
    let sql = "SELECT substr(ImageData, 1, ?1) FROM CanvasPreview WHERE ImageData IS NOT NULL
               ORDER BY ImageWidth DESC LIMIT 1";
    db.query_row(sql, [most as i64], |r| r.get(0)).context(NO_PICTURE)
}

/// Up to `most` bytes of the flattened picture in the file at `path`. It has to
/// be a PNG, or a file could hold itself.
fn merged(path: &Path, most: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    if is_clip(path) {
        let db = clip_database(path)?;
        data = clip_picture(&db, most)?;
    } else {
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path)?))?;
        zip.by_name("mergedimage.png").context(NO_PICTURE)?.take(most).read_to_end(&mut data)?;
    }
    ensure!(data.starts_with(b"\x89PNG\r\n\x1a\n"), "the flattened picture is not a PNG");
    Ok(data)
}

/// How long the queries of a .clip file's database may take.
const CLIP_TIME: std::time::Duration =
    std::time::Duration::from_millis(if cfg!(any(test, feature = "testing")) { 100 } else { 5000 });

const NO_PICTURE: &str = "saved without a flattened picture";

fn is_clip(path: &Path) -> bool {
    crate::exts::ext_lower(path).is_some_and(|e| e == "clip")
}

/// A database larger than this is read one at a time.
const LARGE: u64 = 32 << 20;

/// The database of a .clip file, in memory.
struct ClipDatabase {
    db: rusqlite::Connection,
    /// Held while a large one is, as thumbnails are made many at once.
    _alone: Option<std::sync::MutexGuard<'static, ()>>,
}

impl std::ops::Deref for ClipDatabase {
    type Target = rusqlite::Connection;

    fn deref(&self) -> &rusqlite::Connection {
        &self.db
    }
}

/// The database in the .clip file at `path`. The layers' chunks before it,
/// nearly all of a large file, are stepped over.
fn clip_database(path: &Path) -> Result<ClipDatabase> {
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let started = std::time::Instant::now();
    let mut file = std::fs::File::open(path)?;
    let mut head = [0; 24];
    file.read_exact(&mut head)?;
    ensure!(head.starts_with(b"CSFCHUNK"), "not a CLIP STUDIO PAINT file");
    let size = loop {
        let (mut kind, mut size) = ([0; 8], [0; 8]);
        file.read_exact(&mut kind).and_then(|()| file.read_exact(&mut size)).context("no database in it")?;
        let size = u64::from_be_bytes(size);
        match &kind {
            b"CHNKSQLi" => break size,
            kind => ensure!(kind.starts_with(b"CHNK"), "broken: no chunk where one should be"),
        }
        ensure!(started.elapsed() < CLIP_TIME, "it takes too long to read");
        file.seek(SeekFrom::Current(i64::try_from(size)?))?;
    };
    ensure!(size <= MERGED_MAX, "its database is too large");
    // Asked for only as much as is there.
    ensure!(file.metadata()?.len() >= file.stream_position()?.saturating_add(size), "its database is cut off");
    let alone = (size > LARGE).then(|| ALONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    // Not the wait for the one before.
    let started = std::time::Instant::now();
    let mut db = rusqlite::Connection::open_in_memory()?;
    db.deserialize_read_exact(rusqlite::MAIN_DB, file, usize::try_from(size)?, true)?;
    // It is a stranger's. A view or a column that computes something in the
    // place of what is asked for is refused, and a table made to be slow is
    // given up.
    db.authorizer(Some(|c: AuthContext<'_>| match c.action {
        _ if c.accessor.is_some() => Authorization::Deny,
        AuthAction::Select | AuthAction::Read { .. } => Authorization::Allow,
        AuthAction::Function { function_name: "substr" } => Authorization::Allow,
        _ => Authorization::Deny,
    }))?;
    db.progress_handler(100_000, Some(move || started.elapsed() > CLIP_TIME))?;
    Ok(ClipDatabase { db, _alone: alone })
}

/// The width and height of the canvas of the .clip file at `path`, if the
/// picture in it is a smaller copy.
pub fn larger_canvas(path: &Path) -> Option<(u32, u32)> {
    if !is_clip(path) {
        return None;
    }
    let sql = "SELECT CanvasWidth, CanvasHeight FROM Canvas LIMIT 1";
    let canvas = |r: &rusqlite::Row<'_>| Ok((r.get::<_, f64>(0)?.round() as u32, r.get::<_, f64>(1)?.round() as u32));
    let db = clip_database(path).ok()?;
    let (w, h) = db.query_row(sql, [], canvas).ok()?;
    png_size(&clip_picture(&db, 24).ok()?).filter(|&(pw, ph)| pw < w && ph < h).map(|_| (w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A .clip file of a canvas `canvas` large with `picture` in it.
    fn clip(path: &Path, canvas: (f64, f64), picture: Option<&[u8]>) {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE Canvas (CanvasWidth REAL, CanvasHeight REAL);
             CREATE TABLE CanvasPreview (ImageType INTEGER, ImageWidth INTEGER, ImageHeight INTEGER, ImageData BLOB);",
        )
        .unwrap();
        db.execute("INSERT INTO Canvas VALUES (?1, ?2)", canvas).unwrap();
        db.execute("INSERT INTO CanvasPreview VALUES (1, 96, 64, ?1)", [picture]).unwrap();
        write_clip(path, db);
    }

    fn write_clip(path: &Path, mut db: rusqlite::Connection) {
        let db = db.serialize(rusqlite::MAIN_DB).unwrap();
        let mut file = b"CSFCHUNK".to_vec();
        file.extend([0; 16]);
        for (kind, data) in [(b"CHNKHead", &[0; 40][..]), (b"CHNKExta", &[7; 5000]), (b"CHNKSQLi", &db)] {
            file.extend(kind);
            file.extend((data.len() as u64).to_be_bytes());
            file.extend(data);
        }
        std::fs::write(path, file).unwrap();
    }

    /// A database can have a view in the place of the table, one that never ends
    /// or makes a huge picture up.
    #[test]
    fn a_clip_file_with_views_is_refused() {
        let dir = crate::test_dir::TempDir::new("clip-views");
        for view in [
            "WITH RECURSIVE n(k) AS (SELECT 1 UNION ALL SELECT k + 1 FROM n) SELECT k AS ImageWidth, x'00' AS ImageData FROM n",
            "SELECT 1 AS ImageWidth, randomblob(1 << 24) AS ImageData",
            "SELECT 1 AS ImageWidth, x'89504e470d0a1a0a' AS ImageData",
        ] {
            let db = rusqlite::Connection::open_in_memory().unwrap();
            db.execute_batch(&format!("CREATE VIEW CanvasPreview AS {view};")).unwrap();
            let path = dir.join("a.clip");
            write_clip(&path, db);
            assert!(merged_in(&path).is_err(), "{view}");
        }
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE CanvasPreview (ImageWidth INTEGER, ImageData BLOB AS (zeroblob(ImageWidth)));
             INSERT INTO CanvasPreview (ImageWidth) VALUES (100);",
        )
        .unwrap();
        let path = dir.join("b.clip");
        write_clip(&path, db);
        assert!(merged_in(&path).is_err());
    }

    #[test]
    fn the_picture_in_a_clip_file_is_read() {
        let dir = crate::test_dir::TempDir::new("clip");
        let png = include_bytes!("../../../tests/fixtures/still.png");
        let path = dir.join("a.CLIP");
        clip(&path, (96.0, 64.0), Some(png));
        assert_eq!(merged_in(&path).unwrap(), png);
        assert_eq!((size(&path), larger_canvas(&path)), (Some((96, 64)), None));
        clip(&path, (384.0, 256.0), Some(png));
        assert_eq!((size(&path), larger_canvas(&path)), (Some((96, 64)), Some((384, 256))));
        // None in it, a cut file and a made up length are errors.
        clip(&path, (96.0, 64.0), None);
        assert_eq!(merged_in(&path).unwrap_err().to_string(), NO_PICTURE);
        clip(&path, (96.0, 64.0), Some(png));
        let mut whole = std::fs::read(&path).unwrap();
        for end in [0, 20, 60, 3000, whole.len() / 2, whole.len() - 1500] {
            std::fs::write(&path, &whole[..end]).unwrap();
            assert!(merged_in(&path).is_err(), "cut at {end}");
        }
        whole[32..40].copy_from_slice(&u64::MAX.to_be_bytes());
        std::fs::write(&path, &whole).unwrap();
        assert!(merged_in(&path).is_err());
    }
    use crate::book::tests::zip_of;

    #[test]
    fn the_flattened_picture_is_read() {
        let dir = crate::test_dir::TempDir::new("layered");
        let png = include_bytes!("../../../tests/fixtures/still.png");
        let path = dir.join("a.KRA");
        zip_of(&path, &[("mimetype", b"application/x-krita"), ("mergedimage.png", png)]);
        assert!(is_layered(&path));
        assert_eq!(merged_in(&path).unwrap(), png);
        assert_eq!(size(&path), Some((96, 64)));
    }

    #[test]
    fn a_file_without_one_says_so() {
        let dir = crate::test_dir::TempDir::new("layered-none");
        let path = dir.join("a.ora");
        zip_of(&path, &[("mimetype", b"image/openraster"), ("data/layer0.png", b"x")]);
        assert_eq!(merged_in(&path).unwrap_err().to_string(), "saved without a flattened picture");
        assert_eq!(size(&path), None);
        std::fs::write(&path, b"not a ZIP").unwrap();
        assert!(merged_in(&path).is_err());
        zip_of(&path, &[("mergedimage.png", b"\x89PNG\r\n\x1a\ncut")]);
        assert_eq!(size(&path), None);
        zip_of(&path, &[("mergedimage.png", &std::fs::read(&path).unwrap())]);
        assert_eq!(merged_in(&path).unwrap_err().to_string(), "the flattened picture is not a PNG");
    }
}

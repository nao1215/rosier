//! Unpacks a 7z from any place in it where that can start.
//!
//! LZMA2 has such places inside a block, wherever the packer cleared its
//! dictionary. 7-Zip does so at least every 256 MB when it packs on several
//! threads, which it does by default. The library starts at a block's first
//! file only.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

use anyhow::Result;

use super::window::{Decoder, File, Take};

/// A 7z's signature and first header, before its data.
const DATA: u64 = 32;
const LZMA2: &[u8] = &[0x21];
/// The largest dictionary to start inside a block with, 1 GB, by its LZMA2
/// code.
const DICTIONARY_MAX: u8 = 36;

/// Where to start to get to a file.
struct Place {
    /// In the archive's own file.
    at: u64,
    /// The bytes unpacked before the file's first.
    skip: u64,
}

pub(crate) struct Unpacker<R> {
    archive: sevenz_rust2::Archive,
    source: R,
    /// The files inside a block to start at.
    places: HashMap<usize, Place>,
}

impl<R: Read + Seek> Unpacker<R> {
    pub(crate) fn new(archive: sevenz_rust2::Archive, source: R) -> Self {
        Self { archive, source, places: HashMap::new() }
    }

    pub(crate) fn files(&self) -> Vec<File> {
        let blocks = &self.archive.stream_map.file_block_index;
        let files = self.archive.files.iter().zip(blocks);
        files.map(|(f, &block)| File { name: f.name.clone(), size: f.size, block }).collect()
    }

    /// The dictionary size of `block` if it can be started inside. It is packed
    /// with LZMA2 and nothing else, and each file has a checksum.
    fn dictionary(&self, block: usize) -> Option<u32> {
        let [coder] = self.archive.blocks[block].coders.as_slice() else { return None };
        let [code] = *coder.properties() else { return None };
        let size = (2 | u32::from(code & 1)) << (code.min(DICTIONARY_MAX) / 2 + 11);
        let fits = coder.encoder_method_id() == LZMA2 && code <= DICTIONARY_MAX;
        (fits && self.files_of(block).all(|(_, f)| f.has_crc)).then_some(size)
    }

    /// Where the packed data of `block` starts and ends in the archive's own
    /// file.
    fn packed(&self, block: usize) -> (u64, u64) {
        let map = &self.archive.stream_map;
        let first = map.block_first_pack_stream_index();
        let start = |block: usize| {
            let packed = *map.pack_stream_offsets().get(*first.get(block)?)?;
            Some(DATA.saturating_add(self.archive.pack_pos()).saturating_add(packed))
        };
        (start(block).unwrap_or(u64::MAX), start(block + 1).unwrap_or(u64::MAX))
    }

    /// The files of `block` with their places in the archive, those without
    /// data left out.
    fn files_of(&self, block: usize) -> impl Iterator<Item = (usize, &sevenz_rust2::ArchiveEntry)> {
        let map = &self.archive.stream_map;
        let files = self.archive.files.iter().enumerate().skip(map.block_first_file_index[block]);
        let block_of = |i: usize| map.file_block_index[i];
        files
            .take_while(move |(i, _)| block_of(*i).is_none_or(|b| b == block))
            .filter(move |(i, _)| block_of(*i).is_some())
    }

    /// Finds the places inside `block`, for each file the nearest before it.
    fn look(&mut self, block: usize) -> std::io::Result<Vec<usize>> {
        let mut end = 0u64;
        let files: Vec<_> = self
            .files_of(block)
            .map(|(i, f)| {
                let from = end;
                end = end.saturating_add(f.size);
                (i, from)
            })
            .collect();
        let mut files = files.into_iter().peekable();
        let mut found = Vec::new();
        let packed = self.packed(block);
        resets(&mut self.source, packed, |out, at| {
            while files.next_if(|(_, from)| *from < out).is_some() {}
            let Some(&(i, from)) = files.peek() else { return false };
            if found.last() != Some(&i) {
                found.push(i);
            }
            self.places.insert(i, Place { at, skip: from - out });
            true
        })?;
        Ok(found)
    }
}

/// Tells `found` where the LZMA2 data between two places of `source` can be
/// started inside, by the bytes it gives before that and the place, for as long
/// as it says so. Only the headers of its chunks are read.
fn resets(
    source: &mut (impl Read + Seek),
    (mut at, end): (u64, u64),
    mut found: impl FnMut(u64, u64) -> bool,
) -> std::io::Result<()> {
    let mut out = 0u64;
    while at < end {
        source.seek(SeekFrom::Start(at))?;
        let mut head = [0; 6];
        source.read_exact(&mut head[..1])?;
        let control = head[0];
        if control == 0 {
            break;
        }
        // Some data follows every header, so these bytes are there.
        source.read_exact(&mut head[1..])?;
        let number = |k: usize| u64::from(u16::from_be_bytes([head[k], head[k + 1]])) + 1;
        if (control == 1 || control >= 0xe0) && out > 0 && !found(out, at) {
            break;
        }
        let (gives, takes) = match control {
            1 | 2 => (number(1), 3 + number(1)),
            0x80.. => {
                let props = u64::from(control >= 0xc0);
                (number(1) + (u64::from(control & 0x1f) << 16), 5 + props + number(3))
            }
            _ => return Err(std::io::ErrorKind::InvalidData.into()),
        };
        out += gives;
        at += takes;
    }
    Ok(())
}

/// Reads one file of the unpacked data and checks it.
struct Checked<'a, R> {
    from: &'a mut R,
    left: u64,
    crc: flate2::Crc,
    expected: u64,
}

impl<R: Read> Read for Checked<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 || buf.is_empty() {
            return Ok(0);
        }
        let most = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = self.from.read(&mut buf[..most])?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.crc.update(&buf[..n]);
        self.left -= n as u64;
        if self.left == 0 && self.expected != u64::from(self.crc.sum()) {
            return Err(std::io::Error::other("the checksum is wrong"));
        }
        Ok(n)
    }
}

impl<R: Read + Seek + Send + 'static> Decoder for Unpacker<R> {
    fn divides(&self, block: usize) -> bool {
        self.dictionary(block).is_some()
    }

    fn inside(&mut self, block: usize) -> Vec<usize> {
        self.look(block).unwrap_or_default()
    }

    fn decode(&mut self, from: usize, take: &mut Take<'_>) -> Result<()> {
        let Some(block) = self.archive.stream_map.file_block_index[from] else { return Ok(()) };
        if let (Some(place), Some(dictionary)) = (self.places.get(&from), self.dictionary(block)) {
            self.source.seek(SeekFrom::Start(place.at))?;
            let (skip, packed) = (place.skip, self.packed(block).1 - place.at);
            let files: Vec<_> = self.files_of(block).filter(|(i, _)| *i >= from).collect();
            let files: Vec<_> = files.into_iter().map(|(i, f)| (i, f.size, f.crc)).collect();
            let mut data = lzma_rust2::Lzma2Reader::new((&mut self.source).take(packed), dictionary, None);
            std::io::copy(&mut (&mut data).take(skip), &mut std::io::sink())?;
            for (i, left, expected) in files {
                if !take(i, &mut Checked { from: &mut data, left, crc: flate2::Crc::new(), expected })? {
                    break;
                }
            }
            return Ok(());
        }
        let password = sevenz_rust2::Password::empty();
        let mut at = self.archive.stream_map.block_first_file_index[block];
        let archive = &self.archive;
        sevenz_rust2::BlockDecoder::new(1, block, archive, &password, &mut self.source).for_each_entries(
            &mut |e, data| {
                // The entry is one of `files`, at or past the last one.
                while !std::ptr::eq(e, &archive.files[at]) {
                    at += 1;
                }
                Ok(archive.stream_map.file_block_index[at].is_none() || take(at, data)?)
            },
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid::window::Window;

    /// A 7z of one block whose LZMA2 data starts anew every megabyte.
    fn archive(files: &[(String, Vec<u8>)]) -> Vec<u8> {
        let mut w = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
        let method = sevenz_rust2::encoder_options::Lzma2Options::from_level_mt(1, 2, 1 << 20);
        w.set_content_methods(vec![method.into()]);
        let entries = files.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
        let readers = files.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
        w.push_archive_entries(entries, readers).unwrap();
        w.finish().unwrap().into_inner()
    }

    /// Pages that hardly pack, as JPEGs, between some that do.
    fn pages(n: usize) -> Vec<(String, Vec<u8>)> {
        let mut x = 88172645463325252u64;
        let mut page = |k: usize| {
            let len = 90_000 + k * 1_001;
            let noise = (0..len).map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                if k % 4 == 3 { (i / 300) as u8 } else { x as u8 }
            });
            (format!("{k:02}.jpg"), noise.collect())
        };
        (0..n).map(&mut page).collect()
    }

    fn unpacker(data: Vec<u8>) -> Unpacker<std::io::Cursor<Vec<u8>>> {
        let reader = sevenz_rust2::ArchiveReader::new(std::io::Cursor::new(data), Default::default()).unwrap();
        let archive = reader.archive().clone();
        Unpacker::new(archive, reader.into_inner())
    }

    /// From every place it can start at, the files come out as they went in.
    #[test]
    fn it_starts_inside_a_block() {
        let pages = pages(40);
        let mut u = unpacker(archive(&pages));
        assert!(u.divides(0));
        let inside = u.inside(0);
        assert!(inside.len() > 3, "{inside:?}");
        for from in inside {
            let mut next = from;
            u.decode(from, &mut |i, data| {
                let mut all = Vec::new();
                data.read_to_end(&mut all)?;
                assert!((i, &all) == (next, &pages[i].1), "file {i} from {from}");
                next += 1;
                Ok(true)
            })
            .unwrap();
            assert_eq!(next, pages.len());
        }
    }

    /// A file after several places is started at from the nearest.
    #[test]
    fn the_nearest_place_is_taken() {
        let mut pages = pages(3);
        pages[1].1 = pages[0].1.iter().cycle().take(3 << 20).copied().collect();
        let mut u = unpacker(archive(&pages));
        assert_eq!(u.inside(0), [2]);
        let before = pages[0].1.len() + pages[1].1.len();
        assert_eq!(u.places[&2].skip, before as u64 % (1 << 20));
    }

    /// A damaged part loses its files only, and none comes out wrong.
    #[test]
    fn damage_inside_a_block_loses_its_part() {
        let pages = pages(60);
        let mut data = archive(&pages);
        let at = data.len() / 5;
        data[at] ^= 0x55;
        let u = unpacker(data);
        let w = Window::start(u.files(), u);
        let mut lost = 0;
        for (name, page) in pages.iter().chain(pages.iter().rev()) {
            match w.take(name) {
                Ok(data) => assert!(&data == page, "{name}"),
                Err(_) => lost += 1,
            }
        }
        assert!((2..=24).contains(&lost), "{lost} lost of twice 60");
    }
}

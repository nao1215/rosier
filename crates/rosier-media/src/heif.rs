//! Bounded HEIF item metadata reader. Image bitstreams stay with libmpv.
//!
//! FFmpeg 8's `mov_read_infe` creates streams for av01/hvc1/jpeg in iinf order,
//! not item-ID, iloc, or dimg order. Grid cells, in contrast, follow dimg.
//! https://github.com/FFmpeg/FFmpeg/blob/n8.0/libavformat/mov.c

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_META: usize = 16 * 1024 * 1024;
const MAX_ITEMS: usize = 4096;
const MAX_TILES: usize = 256;
const MAX_PIXELS: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
enum Property {
    Other,
    Size(u32, u32),
    Rotate(u8),
    Mirror(u8),
    Clap([u32; 8]),
    /// The transfer characteristics of an `nclx` color box (ITU-T H.273).
    Transfer(u16),
    /// What an auxiliary picture is of is transparency, not depth, say.
    Alpha,
    /// The ICC profile of a `prof` or `rICC` color box.
    Profile(std::sync::Arc<[u8]>),
}

#[derive(Debug)]
struct Item {
    id: u32,
    kind: [u8; 4],
    vid: Option<usize>,
    properties: Vec<Property>,
}

impl Item {
    fn size(&self) -> Option<(u32, u32)> {
        self.properties.iter().find_map(|p| match *p {
            Property::Size(w, h) => dimensions(w, h),
            _ => None,
        })
    }

    fn filters(&self, mut size: (u32, u32)) -> Option<Vec<String>> {
        let mut filters = Vec::new();
        for p in &self.properties {
            match *p {
                Property::Rotate(angle) => {
                    match angle {
                        1 => filters.push("transpose=cclock".into()),
                        2 => filters.extend(["hflip".into(), "vflip".into()]),
                        3 => filters.push("transpose=clock".into()),
                        _ => {}
                    }
                    if angle % 2 == 1 {
                        size = (size.1, size.0);
                    }
                }
                // HEIF axis 0 is the horizontal axis (top/bottom swap).
                Property::Mirror(axis) => filters.push(if axis == 0 { "vflip" } else { "hflip" }.into()),
                Property::Clap(v) => {
                    let (w, h, x, y) = crop(v, size)?;
                    filters.push(format!("crop={w}:{h}:{x}:{y}:exact=1"));
                    size = (w, h);
                }
                _ => {}
            }
        }
        Some(filters)
    }
}

/// The clean aperture `v` as (width, height, x, y) in a picture of `iw` x `ih`.
/// None unless it is whole pixels inside the picture.
///
/// The arithmetic is on integer rationals, so zero denominators, negative
/// offsets and overflow cannot become a crop.
fn crop(v: [u32; 8], (iw, ih): (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let axis = |n: u32, d: u32, off: u32, den: u32, input: u32| {
        if d == 0 || den == 0 || !n.is_multiple_of(d) {
            return None;
        }
        let len = n / d;
        if len == 0 || len > input {
            return None;
        }
        let denom = i128::from(den) * 2;
        let pos = i128::from(input - len) * i128::from(den) + i128::from(off as i32) * 2;
        if pos < 0 || pos % denom != 0 {
            return None;
        }
        let pos = u32::try_from(pos / denom).ok()?;
        (pos <= input - len).then_some((len, pos))
    };
    let (w, x) = axis(v[0], v[1], v[4], v[5], iw)?;
    let (h, y) = axis(v[2], v[3], v[6], v[7], ih)?;
    Some((w, h, x, y))
}

#[derive(Debug)]
struct Grid {
    rows: u32,
    cols: u32,
    size: (u32, u32),
    tiles: Vec<u32>,
}

#[derive(Debug)]
pub struct Heif {
    primary: u32,
    items: Vec<Item>,
    grid: Option<Grid>,
    thumbnails: Vec<u32>,
    /// The picture of its transparency.
    alpha: Option<u32>,
}

/// The mpv options that show the picture, installed before loadfile.
///
/// An empty plan leaves stream selection to mpv. The caller must still disable
/// automatic rotation on malformed HEIF.
#[derive(Debug, Default)]
pub struct Plan {
    pub graph: String,
    pub vf: String,
    pub vid: Option<usize>,
}

impl Heif {
    fn item(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The size of the picture as it is shown, cropped and turned upright.
    pub fn upright_size(&self) -> Option<(u32, u32)> {
        let item = self.item(self.primary)?;
        let stored = item.size().or_else(|| self.grid.as_ref().map(|g| g.size))?;
        let shown = item.properties.iter().try_fold(stored, |(w, h), p| match *p {
            Property::Rotate(1 | 3) => Some((h, w)),
            Property::Clap(v) => crop(v, (w, h)).map(|(w, h, _, _)| (w, h)),
            _ => Some((w, h)),
        });
        // One whose crop cannot be made is shown as it is stored, not turned
        // either (see `filters`).
        shown.or(Some(stored))
    }

    /// Whether the picture is HDR, its color box naming PQ (16) or HLG (18) as
    /// the transfer. The box is on the primary item or, for a grid, on its
    /// first tile (where encoders put it).
    pub(crate) fn is_hdr(&self) -> bool {
        let hdr = |id: u32| {
            self.item(id).is_some_and(|i| i.properties.iter().any(|p| matches!(p, Property::Transfer(16 | 18))))
        };
        hdr(self.primary) || self.grid.as_ref().and_then(|g| g.tiles.first()).is_some_and(|&t| hdr(t))
    }

    /// Whether what `plan` shows (see `profile`) has a screen's usual curve,
    /// which is sRGB, that of BT.709 and its kin, or none said. A linear one
    /// does not.
    pub(crate) fn usual_curve(&self, plan: &Plan) -> bool {
        let of = |id: u32| {
            self.item(id)?.properties.iter().find_map(|p| match *p {
                Property::Transfer(t) => Some(t),
                _ => None,
            })
        };
        let picked = plan.vid.and_then(|v| self.items.iter().find(|i| i.vid == Some(v)));
        let said = picked
            .and_then(|i| of(i.id))
            .or_else(|| of(self.primary))
            .or_else(|| of(*self.grid.as_ref()?.tiles.first()?));
        said.is_none_or(|t| matches!(t, 1 | 2 | 6 | 11..=15))
    }

    /// The color profile of what `plan` shows. It is that of the item it picked
    /// (a thumbnail may have its own), of the primary item or, for a grid, of
    /// its first tile.
    pub(crate) fn profile(&self, plan: &Plan) -> Option<&[u8]> {
        let of = |id: u32| {
            self.item(id)?.properties.iter().find_map(|p| match p {
                Property::Profile(icc) => Some(&icc[..]),
                _ => None,
            })
        };
        let picked = plan.vid.and_then(|v| self.items.iter().find(|i| i.vid == Some(v)));
        picked.and_then(|i| of(i.id)).or_else(|| of(self.primary)).or_else(|| of(*self.grid.as_ref()?.tiles.first()?))
    }

    /// The plan for the picture of its transparency, white where it is opaque. None for
    /// one without, or in tiles.
    ///
    /// It is turned and cropped as the picture is. Some files say that of the picture alone.
    pub(crate) fn alpha_plan(&self) -> Option<Plan> {
        let main = single_plan(self.item(self.primary)?)?;
        Some(Plan { vid: Some(self.item(self.alpha?)?.vid?), ..main })
    }

    pub fn plan(&self, viewer: bool, max_long: u32) -> Option<Plan> {
        // A thumbnail in the file has no transparency.
        if !viewer && self.alpha_plan().is_none() {
            // grab_frame gets twice the square's side. A 312px thumbnail is
            // close enough for a 320px tile; a tiny preview must not be enlarged
            // for a much larger tile. Use the thumbnail's own transformations.
            let side = max_long / 2;
            let thumb = self
                .thumbnails
                .iter()
                .filter_map(|id| self.item(*id))
                .filter(|i| {
                    i.size().is_some_and(|(w, h)| u64::from(w.min(h)) * 10 >= u64::from(side) * 9) && i.vid.is_some()
                })
                .min_by_key(|i| i.size().map(|(w, h)| u64::from(w) * u64::from(h)));
            if let Some(item) = thumb {
                return single_plan(item);
            }
        }
        let item = self.item(self.primary)?;
        let Some(grid) = &self.grid else { return single_plan(item) };
        let mut graph = String::new();
        let mut uses: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut tile_size = None;
        for (cell, id) in grid.tiles.iter().enumerate() {
            let tile = self.item(*id)?;
            let size = tile.size()?;
            // Unequal or transformed tiles need a more general compositor.
            if tile_size.is_some_and(|s| s != size) || !tile.filters(size)?.is_empty() {
                return None;
            }
            tile_size = Some(size);
            uses.entry(tile.vid?).or_default().push(cell);
        }
        let (tw, th) = tile_size?;
        let (cw, ch) = (tw.checked_mul(grid.cols)?, th.checked_mul(grid.rows)?);
        dimensions(cw, ch)?;
        if grid.size.0 > cw || grid.size.1 > ch || grid.size.0 <= cw - tw || grid.size.1 <= ch - th {
            return None;
        }
        let mut labels = vec![String::new(); grid.tiles.len()];
        for (vid, cells) in uses {
            if cells.len() == 1 {
                labels[cells[0]] = format!("[vid{vid}]");
            } else {
                graph.push_str(&format!("[vid{vid}]split={}", cells.len()));
                for cell in cells {
                    labels[cell] = format!("[cell{cell}]");
                    graph.push_str(&labels[cell]);
                }
                graph.push(';');
            }
        }
        graph.push_str(&labels.concat());
        if grid.tiles.len() > 1 {
            graph.push_str(&format!("xstack=inputs={}:grid={}x{},", grid.tiles.len(), grid.cols, grid.rows));
        }
        graph.push_str(&format!("crop={}:{}:0:0:exact=1", grid.size.0, grid.size.1));
        for filter in item.filters(grid.size)? {
            graph.push(',');
            graph.push_str(&filter);
        }
        graph.push_str("[vo]");
        Some(Plan { graph, ..Plan::default() })
    }

    /// The plan for a grid that FFmpeg puts together itself. It holds only the
    /// grid's own transforms, which FFmpeg reports but leaves to the player.
    ///
    /// FFmpeg 9 and later give the grid a track of its own, picked by default,
    /// and leave the tiles' tracks without frames, so the graph of `plan` never
    /// starts.
    pub(crate) fn composed_grid_plan(&self) -> Option<Plan> {
        let grid = self.grid.as_ref()?;
        let filters = self.item(self.primary)?.filters(grid.size)?;
        Some(Plan {
            vf: if filters.is_empty() { String::new() } else { format!("lavfi=[{}]", filters.join(",")) },
            ..Plan::default()
        })
    }
}

fn single_plan(item: &Item) -> Option<Plan> {
    let filters = item.filters(item.size()?)?;
    Some(Plan {
        vid: Some(item.vid?),
        vf: if filters.is_empty() { String::new() } else { format!("lavfi=[{}]", filters.join(",")) },
        ..Plan::default()
    })
}

fn dimensions(w: u32, h: u32) -> Option<(u32, u32)> {
    (w > 0 && h > 0 && w <= 32768 && h <= 32768 && u64::from(w) * u64::from(h) <= MAX_PIXELS).then_some((w, h))
}

struct Bytes<'a>(&'a [u8]);
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (v, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(v)
    }
    fn num(&mut self, n: usize) -> Option<u64> {
        if n > 8 {
            return None;
        }
        Some(self.take(n)?.iter().fold(0, |v, b| (v << 8) | u64::from(*b)))
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.num(1)? as u8)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(self.num(2)? as u16)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(self.num(4)? as u32)
    }
    fn full(&mut self) -> Option<(u8, u32)> {
        Some((self.u8()?, self.num(3)? as u32))
    }
    fn id(&mut self, wide: bool) -> Option<u32> {
        Some(self.num(if wide { 4 } else { 2 })? as u32)
    }
    fn atom(&mut self) -> Option<([u8; 4], &'a [u8])> {
        let n = self.u32()?;
        let kind = self.take(4)?.try_into().ok()?;
        let len = match n {
            0 => self.0.len(),
            1 => usize::try_from(self.num(8)?.checked_sub(16)?).ok()?,
            _ => usize::try_from(n.checked_sub(8)?).ok()?,
        };
        Some((kind, self.take(len)?))
    }
}

fn boxes(data: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    let mut r = Bytes(data);
    let mut out = Vec::new();
    while !r.0.is_empty() {
        if out.len() >= MAX_ITEMS {
            return None;
        }
        out.push(r.atom()?);
    }
    Some(out)
}

#[derive(Debug)]
struct Location {
    idat: bool,
    offset: u64,
    len: u64,
}

fn locations(data: &[u8]) -> Option<BTreeMap<u32, Location>> {
    let mut r = Bytes(data);
    let (version, _) = r.full()?;
    if version > 2 {
        return None;
    }
    let a = r.u8()?;
    let b = r.u8()?;
    let (offset, length, base, index) = ((a >> 4) as usize, (a & 15) as usize, (b >> 4) as usize, (b & 15) as usize);
    if [offset, length, base, index].iter().any(|n| !matches!(n, 0 | 4 | 8)) {
        return None;
    }
    let count = r.id(version == 2)? as usize;
    if count > MAX_ITEMS {
        return None;
    }
    let mut out = BTreeMap::new();
    for _ in 0..count {
        let id = r.id(version == 2)?;
        let method = if version > 0 { r.u16()? & 15 } else { 0 };
        let reference = r.u16()?;
        let base = r.num(base)?;
        let extents = r.u16()?;
        // FFmpeg 8 itself only accepts a single extent and methods 0/1.
        if extents != 1 || method > 1 || reference != 0 {
            return None;
        }
        if version > 0 {
            r.num(index)?;
        }
        let offset = base.checked_add(r.num(offset)?)?;
        let len = r.num(length)?;
        if out.insert(id, Location { idat: method == 1, offset, len }).is_some() {
            return None;
        }
    }
    r.0.is_empty().then_some(out)
}

fn property(kind: [u8; 4], data: &[u8]) -> Option<Property> {
    let mut r = Bytes(data);
    Some(match &kind {
        b"ispe" => {
            if r.full()? != (0, 0) {
                return None;
            }
            let (w, h) = dimensions(r.u32()?, r.u32()?)?;
            Property::Size(w, h)
        }
        b"irot" => {
            let v = r.u8()?;
            if v > 3 {
                return None;
            }
            Property::Rotate(v)
        }
        b"imir" => {
            let v = r.u8()?;
            if v > 1 {
                return None;
            }
            Property::Mirror(v)
        }
        b"clap" => {
            let mut v = [0; 8];
            for n in &mut v {
                *n = r.u32()?;
            }
            Property::Clap(v)
        }
        b"colr" => match r.take(4)? {
            // Only the transfer is kept.
            b"nclx" => {
                r.u16()?;
                Property::Transfer(r.u16()?)
            }
            b"prof" | b"rICC" => Property::Profile(r.0.into()),
            _ => Property::Other,
        },
        b"auxC" => {
            r.full()?;
            let of = r.0.split(|&b| b == 0).next()?;
            let alpha = [&b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha"[..], b"urn:mpeg:hevc:2015:auxid:1"];
            if alpha.contains(&of) { Property::Alpha } else { Property::Other }
        }
        _ => Property::Other,
    })
}

fn properties(data: &[u8], items: &mut [Item]) -> Option<()> {
    let atoms = boxes(data)?;
    let ipco = atoms.iter().find(|(k, _)| k == b"ipco")?.1;
    let props = boxes(ipco)?.into_iter().map(|(k, d)| property(k, d)).collect::<Option<Vec<_>>>()?;
    let mut seen = std::collections::BTreeSet::new();
    for (_, data) in atoms.iter().filter(|(k, _)| k == b"ipma") {
        let mut r = Bytes(data);
        let (version, flags) = r.full()?;
        if version > 1 || flags > 1 {
            return None;
        }
        let count = r.u32()? as usize;
        if count > MAX_ITEMS {
            return None;
        }
        for _ in 0..count {
            let id = r.id(version == 1)?;
            if !seen.insert(id) {
                return None;
            }
            let item = items.iter_mut().find(|i| i.id == id)?;
            let n = r.u8()?;
            for _ in 0..n {
                let index = if flags & 1 != 0 { r.u16()? & 0x7fff } else { u16::from(r.u8()? & 0x7f) };
                if index != 0 {
                    item.properties.push(props.get(usize::from(index) - 1)?.clone());
                }
            }
        }
        if !r.0.is_empty() {
            return None;
        }
    }
    Some(())
}

fn parse_meta(data: &[u8], mut extent: impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<Heif> {
    let mut r = Bytes(data);
    if r.full()? != (0, 0) {
        return None;
    }
    let atoms = boxes(r.0)?;
    let get = |key: &[u8; 4]| -> Option<&[u8]> {
        let mut matching = atoms.iter().filter(|(k, _)| k == key);
        let data = matching.next()?.1;
        if matching.next().is_some() {
            return None;
        }
        Some(data)
    };
    let mut pitm = Bytes(get(b"pitm")?);
    let (v, _) = pitm.full()?;
    if v > 1 {
        return None;
    }
    let primary = pitm.id(v == 1)?;
    let mut iinf = Bytes(get(b"iinf")?);
    let (v, _) = iinf.full()?;
    if v > 1 {
        return None;
    }
    let count = iinf.id(v == 1)? as usize;
    if count > MAX_ITEMS {
        return None;
    }
    let mut items = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut vid = 0;
    for _ in 0..count {
        let (kind, data) = iinf.atom()?;
        if &kind != b"infe" {
            return None;
        }
        let mut r = Bytes(data);
        let (v, _) = r.full()?;
        if !matches!(v, 2 | 3) {
            return None;
        }
        let id = r.id(v == 3)?;
        if !ids.insert(id) || r.u16()? != 0 {
            return None;
        }
        let kind: [u8; 4] = r.take(4)?.try_into().ok()?;
        if !r.0.contains(&0) {
            return None;
        }
        let stream = matches!(&kind, b"av01" | b"hvc1" | b"jpeg");
        if stream {
            vid += 1;
        }
        items.push(Item { id, kind, vid: stream.then_some(vid), properties: Vec::new() });
    }
    if !iinf.0.is_empty() {
        return None;
    }
    properties(get(b"iprp")?, &mut items)?;
    let (mut thumbnails, mut alpha) = (Vec::new(), None);
    let mut tiles = None;
    if let Some(data) = get(b"iref") {
        let mut r = Bytes(data);
        let (v, _) = r.full()?;
        if v > 1 {
            return None;
        }
        for (kind, data) in boxes(r.0)? {
            let mut r = Bytes(data);
            let from = r.id(v == 1)?;
            let count = usize::from(r.u16()?);
            if count > MAX_ITEMS {
                return None;
            }
            let to = (0..count).map(|_| r.id(v == 1)).collect::<Option<Vec<_>>>()?;
            if !r.0.is_empty() {
                return None;
            }
            if &kind == b"dimg" && from == primary {
                if tiles.is_some() || count == 0 || count > MAX_TILES {
                    return None;
                }
                tiles = Some(to);
            } else if &kind == b"thmb" && to == [primary] {
                thumbnails.push(from);
            } else if &kind == b"auxl"
                && to.contains(&primary)
                && items.iter().any(|i| i.id == from && i.properties.contains(&Property::Alpha))
            {
                alpha = Some(from);
            }
        }
    }
    let main = items.iter().find(|i| i.id == primary)?;
    let grid = if &main.kind == b"grid" {
        let locations = locations(get(b"iloc")?)?;
        let loc = locations.get(&primary)?;
        if !matches!(loc.len, 8 | 12) {
            return None;
        }
        let payload = if loc.idat {
            let data = get(b"idat")?;
            let start = usize::try_from(loc.offset).ok()?;
            data.get(start..start.checked_add(loc.len as usize)?)?.to_vec()
        } else {
            extent(loc.offset, loc.len as usize)?
        };
        let mut r = Bytes(&payload);
        if r.u8()? != 0 {
            return None;
        }
        let flags = r.u8()?;
        if flags > 1 {
            return None;
        }
        let (rows, cols) = (u32::from(r.u8()?) + 1, u32::from(r.u8()?) + 1);
        let size = dimensions(r.id(flags == 1)?, r.id(flags == 1)?)?;
        let tiles = tiles?;
        if !r.0.is_empty() || rows * cols != tiles.len() as u32 || main.size()? != size {
            return None;
        }
        Some(Grid { rows, cols, size, tiles })
    } else {
        None
    };
    Some(Heif { primary, items, grid, thumbnails, alpha })
}

/// Reads the metadata of the HEIF file at `path`. None when it is not one or
/// cannot be read.
///
/// It seeks past mdat and reads at most 16 MiB of meta and 12 bytes of grid
/// payload. There is no decoder subprocess, recursive box walk, or image-sized
/// allocation.
pub(crate) fn read(path: &Path) -> Option<Heif> {
    read_from(&mut std::fs::File::open(path).ok()?)
}

/// Reads from a seekable source, also used by the byte-parser fuzz target.
pub fn read_from<R: Read + Seek>(file: &mut R) -> Option<Heif> {
    let len = file.seek(SeekFrom::End(0)).ok()?;
    let mut pos = 0u64;
    let mut heif = false;
    for _ in 0..MAX_ITEMS {
        if pos >= len {
            return None;
        }
        file.seek(SeekFrom::Start(pos)).ok()?;
        let mut header = [0; 8];
        file.read_exact(&mut header).ok()?;
        let n = u32::from_be_bytes(header[..4].try_into().ok()?);
        let (size, head) = match n {
            0 => (len.checked_sub(pos)?, 8),
            1 => {
                let mut large = [0; 8];
                file.read_exact(&mut large).ok()?;
                (u64::from_be_bytes(large), 16)
            }
            _ => (u64::from(n), 8),
        };
        let body = size.checked_sub(head)?;
        let end = pos.checked_add(size)?;
        if end > len {
            return None;
        }
        match &header[4..] {
            b"ftyp" => {
                if !(8..=4096).contains(&body) || body % 4 != 0 {
                    return None;
                }
                let mut data = vec![0; body as usize];
                file.read_exact(&mut data).ok()?;
                let brands: Vec<_> = data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != 1)
                    .map(|(_, b)| b.as_slice())
                    .collect();
                // Track-based sequences have a different stream namespace.
                if brands.contains(&b"avis".as_slice()) || brands.contains(&b"msf1".as_slice()) {
                    return None;
                }
                heif = brands.iter().any(|b| matches!(*b, b"avif" | b"heic" | b"heix" | b"mif1"));
                if !heif {
                    return None;
                }
            }
            b"moov" => return None,
            b"meta" if heif => {
                let body = usize::try_from(body).ok()?;
                if body > MAX_META {
                    return None;
                }
                let mut data = vec![0; body];
                file.read_exact(&mut data).ok()?;
                return parse_meta(&data, |offset, size| {
                    if offset.checked_add(size as u64)? > len {
                        return None;
                    }
                    file.seek(SeekFrom::Start(offset)).ok()?;
                    let mut data = vec![0; size];
                    file.read_exact(&mut data).ok()?;
                    Some(data)
                });
            }
            _ => {}
        }
        pos = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [((data.len() + 8) as u32).to_be_bytes().as_slice(), kind, data].concat()
    }
    fn full(version: u8, data: &[u8]) -> Vec<u8> {
        [&[version, 0, 0, 0], data].concat()
    }
    fn size(w: u32, h: u32) -> Vec<u8> {
        atom(b"ispe", &full(0, &[w.to_be_bytes(), h.to_be_bytes()].concat()))
    }
    #[test]
    fn a_pq_or_hlg_color_box_marks_the_picture_hdr() {
        let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
        assert!(read(&dir.join("hdr_ramp.avif")).unwrap().is_hdr());
        assert!(!read(&dir.join("still.avif")).unwrap().is_hdr());
        assert!(!read(&dir.join("still.heic")).unwrap().is_hdr());
        let colr = |transfer: u16| {
            let data =
                [b"nclx".as_slice(), &9u16.to_be_bytes(), &transfer.to_be_bytes(), &9u16.to_be_bytes(), &[0]].concat();
            property(*b"colr", &data)
        };
        assert!(matches!(colr(16), Some(Property::Transfer(16))));
        let curve = |transfer: Option<u16>| {
            let properties = transfer.into_iter().map(Property::Transfer).collect();
            let item = Item { id: 1, kind: *b"av01", vid: Some(1), properties };
            Heif { primary: 1, items: vec![item], grid: None, thumbnails: vec![], alpha: None }
                .usual_curve(&Plan::default())
        };
        assert!(curve(None) && curve(Some(13)) && curve(Some(1)));
        assert!(!curve(Some(8)) && !curve(Some(5)), "linear and gamma 2.8 are converted");
        assert!(matches!(colr(18), Some(Property::Transfer(18))));
        assert!(matches!(property(*b"colr", b"prof\x01\x02"), Some(Property::Profile(p)) if p[..] == [1, 2]));
    }

    fn fixture() -> Vec<u8> {
        let mut iinf = 4u16.to_be_bytes().to_vec();
        for (id, kind) in [(99u16, b"grid"), (8, b"av01"), (3, b"av01"), (7, b"av01")] {
            iinf.extend(atom(b"infe", &full(2, &[id.to_be_bytes().as_slice(), &[0, 0], kind, &[0]].concat())));
        }
        let ipco =
            atom(b"ipco", &[size(6, 4), size(3, 2), size(300, 200), atom(b"irot", &[1]), atom(b"imir", &[1])].concat());
        let ipma = atom(b"ipma", &full(0, &[0, 0, 0, 4, 0, 99, 3, 1, 4, 5, 0, 8, 1, 2, 0, 3, 1, 2, 0, 7, 1, 3]));
        let iref = atom(
            b"iref",
            &full(
                0,
                &[atom(b"dimg", &[0, 99, 0, 4, 0, 3, 0, 8, 0, 3, 0, 8]), atom(b"thmb", &[0, 7, 0, 1, 0, 99])].concat(),
            ),
        );
        let iloc = atom(
            b"iloc",
            &full(
                1,
                &[
                    0x44, 0, 0, 1, // sizes, count
                    0, 99, 0, 1, 0, 0, 0, 1, // id, method=idat, reference, extents
                    0, 0, 0, 0, 0, 0, 0, 8, // offset, length
                ],
            ),
        );
        let meta = atom(
            b"meta",
            &full(
                0,
                &[
                    atom(b"pitm", &full(0, &[0, 99])),
                    atom(b"iinf", &full(0, &iinf)),
                    atom(b"iprp", &[ipco, ipma].concat()),
                    iref,
                    iloc,
                    atom(b"idat", &[0, 0, 1, 1, 0, 6, 0, 4]),
                ]
                .concat(),
            ),
        );
        [atom(b"ftyp", b"avif\0\0\0\0mif1"), meta].concat()
    }

    #[test]
    fn stream_order_cell_order_reuse_and_thumbnail_selection() {
        let h = read_from(&mut Cursor::new(fixture())).unwrap();
        assert_eq!(h.primary, 99);
        let grid = h.grid.as_ref().unwrap();
        assert_eq!((grid.rows, grid.cols, grid.size), (2, 2, (6, 4)));
        assert_eq!(grid.tiles, [3, 8, 3, 8]);
        assert_eq!(
            h.plan(true, 1920).unwrap().graph,
            "[vid1]split=2[cell1][cell3];[vid2]split=2[cell0][cell2];[cell0][cell1][cell2][cell3]xstack=inputs=4:grid=2x2,crop=6:4:0:0:exact=1,transpose=cclock,hflip[vo]"
        );
        assert_eq!(h.plan(false, 400).unwrap().vid, Some(3));
        assert!(!h.plan(false, 640).unwrap().graph.is_empty(), "undersized thumbnail");
        assert_eq!(h.plan(false, 444).unwrap().vid, Some(3), "90% boundary");
    }

    #[test]
    fn clean_aperture_and_transform_order() {
        let clap = [8, 1, 10, 1, 2, 1, (-6i32) as u32, 1];
        assert_eq!(crop(clap, (12, 34)), Some((8, 10, 4, 6)));
        let mut item = Item {
            id: 1,
            kind: *b"av01",
            vid: Some(1),
            properties: vec![Property::Clap(clap), Property::Rotate(1), Property::Mirror(1)],
        };
        assert_eq!(item.filters((12, 34)).unwrap(), ["crop=8:10:4:6:exact=1", "transpose=cclock", "hflip"]);
        item.properties.swap(1, 2);
        assert_eq!(item.filters((12, 34)).unwrap(), ["crop=8:10:4:6:exact=1", "hflip", "transpose=cclock"]);
        item.properties.push(Property::Size(12, 34));
        let mut h = Heif { primary: 1, items: vec![item], grid: None, thumbnails: vec![], alpha: None };
        assert_eq!(h.upright_size(), Some((10, 8)), "cut, then turned");
        h.items[0].properties[0] = Property::Clap([0; 8]);
        assert_eq!(h.upright_size(), Some((12, 34)), "as stored, when the crop cannot be made");
        for index in [1, 3, 5, 7] {
            let mut bad = clap;
            bad[index] = 0;
            assert!(crop(bad, (12, 34)).is_none());
        }
        assert!(crop([u32::MAX; 8], (12, 34)).is_none());
        assert!(crop([7, 2, 10, 1, 0, 1, 0, 1], (12, 34)).is_none());
        assert!(crop([8, 1, 10, 1, (-50i32) as u32, 1, 0, 1], (12, 34)).is_none());
    }

    #[test]
    fn truncation_bad_lengths_counts_and_indices() {
        let data = fixture();
        for n in 0..data.len() {
            assert!(read_from(&mut Cursor::new(&data[..n])).is_none(), "prefix {n}");
        }
        for kind in [b"meta", b"iinf", b"ipco", b"ipma", b"infe", b"iref", b"iloc", b"ispe"] {
            let at = data.windows(4).position(|w| w == kind).unwrap();
            for len in [1u32, 7, u32::MAX] {
                let mut bad = data.clone();
                bad[at - 4..at].copy_from_slice(&len.to_be_bytes());
                assert!(read_from(&mut Cursor::new(bad)).is_none(), "{kind:?} {len}");
            }
        }
        for (kind, offset, width) in [(b"iinf", 8, 2), (b"ipma", 8, 4), (b"iloc", 10, 2), (b"dimg", 6, 2)] {
            let at = data.windows(4).position(|w| w == kind).unwrap();
            let mut bad = data.clone();
            bad[at + offset..at + offset + width].fill(255);
            assert!(read_from(&mut Cursor::new(bad)).is_none(), "{kind:?}");
        }
        let at = data.windows(4).position(|w| w == b"ipma").unwrap();
        let mut bad = data.clone();
        bad[at + 15] = 127;
        assert!(read_from(&mut Cursor::new(bad)).is_none());
        // Mutating every byte exercises lengths, versions, IDs and denominators.
        for i in 0..data.len() {
            let mut bad = data.clone();
            bad[i] ^= 255;
            if let Some(h) = read_from(&mut Cursor::new(bad)) {
                let _ = h.plan(true, 1920);
            }
        }
    }

    #[test]
    fn extended_boxes_and_zero_size() {
        let data = fixture();
        let mut extended = Vec::new();
        for (kind, body) in boxes(&data).unwrap() {
            extended.extend(1u32.to_be_bytes());
            extended.extend(kind);
            extended.extend((body.len() as u64 + 16).to_be_bytes());
            extended.extend(body);
        }
        assert!(read_from(&mut Cursor::new(extended)).is_some());
        let mut zero = data;
        let at = zero.windows(4).position(|w| w == b"meta").unwrap();
        zero[at - 4..at].fill(0);
        assert!(read_from(&mut Cursor::new(zero)).is_some());
    }

    #[test]
    fn wide_ids_and_property_indices() {
        let data = fixture();
        let atoms = boxes(&data).unwrap();
        let mut body = Vec::new();
        for (kind, d) in boxes(&atoms[1].1[4..]).unwrap() {
            let replacement = match &kind {
                b"pitm" => full(1, &99u32.to_be_bytes()),
                b"iinf" => {
                    let mut out = 4u32.to_be_bytes().to_vec();
                    for (_, infe) in boxes(&d[6..]).unwrap() {
                        let mut f = Bytes(&infe[4..]);
                        let id = u32::from(f.u16().unwrap());
                        out.extend(atom(b"infe", &full(3, &[id.to_be_bytes().as_slice(), f.0].concat())));
                    }
                    full(1, &out)
                }
                b"iprp" => {
                    let p = boxes(d).unwrap();
                    let mut r = Bytes(&p[1].1[4..]);
                    let count = r.u32().unwrap();
                    let mut out = vec![1, 0, 0, 1];
                    out.extend(count.to_be_bytes());
                    for _ in 0..count {
                        out.extend(u32::from(r.u16().unwrap()).to_be_bytes());
                        let n = r.u8().unwrap();
                        out.push(n);
                        for _ in 0..n {
                            out.extend(u16::from(r.u8().unwrap()).to_be_bytes());
                        }
                    }
                    [atom(b"ipco", p[0].1), atom(b"ipma", &out)].concat()
                }
                _ => d.to_vec(),
            };
            body.extend(atom(&kind, &replacement));
        }
        let data = [atom(b"ftyp", atoms[0].1), atom(b"meta", &full(0, &body))].concat();
        assert!(read_from(&mut Cursor::new(data)).unwrap().plan(true, 1920).is_some());
    }

    #[test]
    fn reads_only_metadata_and_grid_descriptor() {
        struct Count {
            inner: Cursor<Vec<u8>>,
            bytes: usize,
        }
        impl Read for Count {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let n = self.inner.read(out)?;
                self.bytes += n;
                Ok(n)
            }
        }
        impl Seek for Count {
            fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
                self.inner.seek(pos)
            }
        }
        let data = fixture();
        let atoms = boxes(&data).unwrap();
        let ftyp = atom(b"ftyp", atoms[0].1);
        let mdat = atom(b"mdat", &vec![0; 1024 * 1024]);
        let mut file = Count { inner: Cursor::new([ftyp, mdat, atom(b"meta", atoms[1].1)].concat()), bytes: 0 };
        assert!(read_from(&mut file).is_some());
        assert!(file.bytes <= data.len() + 8, "{} bytes read", file.bytes);
        let path =
            Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/heif/sofa_grid1x5_420.avif");
        let mut file = Count { inner: Cursor::new(std::fs::read(path).unwrap()), bytes: 0 };
        let h = read_from(&mut file).unwrap();
        assert_eq!(h.grid.as_ref().unwrap().size, (1024, 770));
        assert!(file.bytes < 1024, "{} bytes read", file.bytes);
    }

    #[test]
    fn real_grid_shared_across_color_and_alpha() {
        let path = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("tests/fixtures/heif/color_grid_alpha_grid_tile_shared_in_dimg.avif");
        let h = read(&path).unwrap();
        assert_eq!(h.grid.as_ref().unwrap().tiles, [2, 3, 4, 10]);
        assert_eq!(
            h.plan(true, 1920).unwrap().graph,
            "[vid1][vid2][vid3][vid8]xstack=inputs=4:grid=2x2,crop=80:80:0:0:exact=1[vo]"
        );
        // Put together by FFmpeg: no graph, and the default track.
        let composed = h.composed_grid_plan().unwrap();
        assert!(composed.graph.is_empty() && composed.vid.is_none() && composed.vf.is_empty());
    }
    /// Optional audit against the locally installed FFmpeg and an external
    /// corpus. ROSIER_HEIF_PROBE_ROOTS is a platform path list (files or
    /// directories).
    #[test]
    #[ignore = "requires ffprobe 8 and ROSIER_HEIF_PROBE_ROOTS"]
    fn local_ffprobe_mapping() {
        fn files(path: &Path, out: &mut Vec<std::path::PathBuf>) {
            if path.is_file() {
                if path.extension().is_some_and(|e| matches!(e.to_str(), Some("avif" | "heic" | "heif"))) {
                    out.push(path.to_path_buf());
                }
            } else if path.is_dir() {
                for entry in std::fs::read_dir(path).unwrap().flatten() {
                    files(&entry.path(), out);
                }
            }
        }
        let roots = std::env::var_os("ROSIER_HEIF_PROBE_ROOTS").expect("set ROSIER_HEIF_PROBE_ROOTS");
        let mut paths = Vec::new();
        for root in std::env::split_paths(&roots) {
            files(&root, &mut paths);
        }
        let (mut checked, mut grids) = (0, 0);
        for path in paths {
            let Some(h) = read(&path) else { continue };
            let result = std::process::Command::new("ffprobe")
                .args(["-v", "error", "-show_streams", "-show_stream_groups", "-of", "flat"])
                .arg(&path)
                .output()
                .unwrap();
            if !result.status.success() {
                continue;
            }
            let output = String::from_utf8(result.stdout).unwrap();
            let ids: Vec<_> = output
                .lines()
                .filter(|l| l.starts_with("streams.stream.") && l.contains(".id="))
                .map(|l| u32::from_str_radix(l.split_once("=\"0x").unwrap().1.trim_end_matches('"'), 16).unwrap())
                .collect();
            let expected: Vec<_> = h.items.iter().filter(|i| i.vid.is_some()).map(|i| i.id).collect();
            assert_eq!(ids, expected, "{}", path.display());
            checked += 1;
            if let Some(g) = &h.grid {
                grids += 1;
                let fields: BTreeMap<_, _> = output.lines().filter_map(|l| l.split_once('=')).collect();
                let primary_id = format!("\"0x{:x}\"", h.primary);
                let prefix = fields
                    .iter()
                    .find_map(|(key, value)| {
                        (key.starts_with("stream_groups.")
                            && !key.contains(".streams.")
                            && key.ends_with(".id")
                            && *value == primary_id)
                            .then(|| key.trim_end_matches(".id"))
                    })
                    .expect("primary stream group");
                let component = format!("{prefix}.components.component.0");
                assert_eq!(fields[format!("{component}.width").as_str()], g.size.0.to_string());
                assert_eq!(fields[format!("{component}.height").as_str()], g.size.1.to_string());
                for (cell, id) in g.tiles.iter().enumerate() {
                    // subcomponent stream_index is local to the group; its
                    // streams array gives the global stream index and item ID.
                    let sub = format!("{component}.subcomponents.subcomponent.{cell}");
                    let local = fields[format!("{sub}.stream_index").as_str()];
                    let stream = format!("{prefix}.streams.stream.{local}");
                    assert_eq!(fields[format!("{stream}.id").as_str()], format!("\"0x{id:x}\""));
                    let global = fields[format!("{stream}.index").as_str()].parse::<usize>().unwrap();
                    assert_eq!(h.item(*id).unwrap().vid, Some(global + 1));
                }
                eprintln!(
                    "{}: {}x{}, cells {:?}, vids {:?}",
                    path.display(),
                    g.cols,
                    g.rows,
                    g.tiles,
                    g.tiles.iter().map(|id| h.item(*id).and_then(|i| i.vid)).collect::<Vec<_>>()
                );
            }
        }
        assert!(checked > 0 && grids > 0);
        eprintln!("Verified {checked} files, including {grids} primary grids");
    }
}

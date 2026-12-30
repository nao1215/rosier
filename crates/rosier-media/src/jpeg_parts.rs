//! Cuts a JPEG into bands that are JPEGs of their own, to decode on many threads.
//!
//! Most of the time a large photo takes goes into its Huffman codes, which have
//! to be read from the first to the last: nothing says where a row begins. Read
//! from the middle, though, they fall in step with the right ones after a while.
//! So each thread reads a piece from an arbitrary place, and the one before goes
//! on into that piece until both stand at the start of the same block. From there
//! on the piece was read right.
//!
//! Then the place of every row is known, and what its colors build on. A band is
//! written out as a JPEG with two rows more at its top, which are thrown away
//! once it is decoded, and one more at its end. The first is made up and leads the
//! colors to where the band goes on from. The others are the neighbors the
//! smoothing of the colors looks at. So the pixels are the same as decoded in one
//! piece, to the last bit.
//!
//! Some JPEGs start anew every so many MCUs, most often at every row, and mark it.
//! Those are cut at the marks, without reading the codes.
//!
//! Whatever is not a plain baseline JPEG, or does not add up, is None here and is
//! decoded in one piece.

use rayon::prelude::*;

/// A code to be written, and its length in bits. None when the table has none.
type Code = Option<(u32, u32)>;

/// The bits of a stream that are looked at first. Longer codes are rare.
const FIRST: u32 = 12;

/// What the next bits of a stream say in one Huffman table.
///
/// An entry has the bits that a code and the number after it take in its low 5.
/// Above them are, for DC, the bits of the number, and for AC, how far it goes on
/// among the 64 coefficients. It is 0 where no code starts so.
struct Table {
    /// By the next 12 bits. Where two codes for AC fit, an entry has both together.
    /// This is small enough to stay in the first cache.
    first: Box<[u16; 1 << FIRST]>,
    /// By the next 16 bits, one code each.
    all: Box<[u16; 1 << 16]>,
    codes: Vec<Code>,
}

/// How far an end of block goes on, to tell it from a run past the last
/// coefficient.
const END: u16 = 1000;

impl Table {
    /// The table of `counts` codes of each length and their `symbols`.
    fn new(counts: &[u8], symbols: &[u8], ac: bool) -> Option<Self> {
        let mut all: Box<[u16; 1 << 16]> = vec![0; 1 << 16].try_into().ok()?;
        let mut lens = vec![0u8; 1 << 16];
        let mut codes = vec![None; 256];
        let (mut code, mut at) = (0u32, 0);
        for (len, &n) in (1u32..).zip(counts) {
            for _ in 0..n {
                let &s = symbols.get(at)?;
                at += 1;
                if code >= 1 << len {
                    return None;
                }
                codes[usize::from(s)] = Some((code, len));
                let bits = u16::from(s & 15);
                let what = match s {
                    _ if !ac && s > 15 => None,
                    _ if !ac => Some(bits),
                    0 => Some(END),
                    0xF0 => Some(16),
                    _ if bits == 0 => None,
                    _ => Some(u16::from(s >> 4) + 1),
                };
                let own = (code << (16 - len)) as usize..((code + 1) << (16 - len)) as usize;
                all[own.clone()].fill(what.map_or(0, |what| what << 5 | (len as u16 + bits)));
                lens[own].fill(len as u8);
                code += 1;
            }
            code <<= 1;
        }
        let short = |bits: usize, room: u32| {
            let at = (bits << (16 - FIRST)) & 0xFFFF;
            (u32::from(lens[at]) <= room).then_some(all[at]).filter(|&entry| entry != 0)
        };
        let first = |bits: usize| {
            let Some(one) = short(bits, FIRST) else { return 0 };
            let taken = u32::from(one & 31);
            if !ac || one >> 5 >= END || taken >= FIRST {
                return one;
            }
            match short(bits << taken & ((1 << FIRST) - 1), FIRST - taken) {
                Some(two) if (one & 31) + (two & 31) < 32 => one + two,
                _ => one,
            }
        };
        let first: Vec<u16> = (0..1 << FIRST).map(first).collect();
        Some(Self { first: first.try_into().ok()?, all, codes })
    }
}

/// One block of an MCU: its component, and its DC and AC tables.
#[derive(Clone, Copy)]
struct Block {
    part: usize,
    dc: usize,
    ac: usize,
}

/// What the markers before the pixels say.
struct Header {
    /// The segments a band starts with, up to its first code.
    bytes: Vec<u8>,
    /// Where in `bytes` the height is.
    height_at: usize,
    height: usize,
    /// How many lines a row of MCUs has, how many MCUs, and how many rows there
    /// are.
    mcu_h: usize,
    across: usize,
    rows: usize,
    blocks: Vec<Block>,
    dc: [Option<Table>; 4],
    ac: [Option<Table>; 4],
    /// It starts anew after so many MCUs. 0 when it never does.
    restart: usize,
    /// Where the codes start in the file.
    codes_at: usize,
}

impl Header {
    fn read(data: &[u8]) -> Option<Self> {
        let be = |at: usize| Some(usize::from(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?])));
        let mut bytes = data.get(..2)?.to_vec();
        let (mut dc, mut ac) = ([const { None }; 4], [const { None }; 4]);
        // Its height, width and components, and where `bytes` has the height.
        let mut frame: Option<(usize, usize, Vec<[u8; 3]>, usize)> = None;
        let (mut at, mut restart) = (2, 0);
        loop {
            if *data.get(at)? != 0xFF {
                return None;
            }
            let (marker, len) = (*data.get(at + 1)?, be(at + 2)?);
            let body = data.get(at + 4..at + 2 + len)?;
            let whole = &data[at..at + 2 + len];
            at += 2 + len;
            match marker {
                0xC4 => {
                    let mut left = body;
                    while let [class, rest @ ..] = left {
                        let (counts, rest) = rest.split_at_checked(16)?;
                        let n = counts.iter().map(|&n| usize::from(n)).sum();
                        let (symbols, rest) = rest.split_at_checked(n)?;
                        let to = if class >> 4 == 0 { &mut dc } else { &mut ac };
                        *to.get_mut(usize::from(class & 15))? = Some(Table::new(counts, symbols, class >> 4 != 0)?);
                        left = rest;
                    }
                    bytes.extend(whole);
                }
                // Baseline, of 8 bits.
                0xC0 | 0xC1 => {
                    let ([8, h1, h0, w1, w0, n], parts) = body.split_first_chunk()? else { return None };
                    let (h, w) = (u16::from_be_bytes([*h1, *h0]), u16::from_be_bytes([*w1, *w0]));
                    let (parts, []) = parts.as_chunks::<3>() else { return None };
                    if frame.is_some() || h == 0 || w == 0 || parts.len() != usize::from(*n) {
                        return None;
                    }
                    frame = Some((h.into(), w.into(), parts.to_vec(), bytes.len() + 5));
                    bytes.extend(whole);
                }
                // The scales, and what tells the colors apart.
                0xDB => bytes.extend(whole),
                0xE0 if body.starts_with(b"JFIF\0") => bytes.extend(whole),
                0xEE if body.starts_with(b"Adobe") => bytes.extend(whole),
                0xE0..=0xEF | 0xFE => {}
                0xDD => {
                    let [high, low] = *body else { return None };
                    restart = usize::from(u16::from_be_bytes([high, low]));
                    bytes.extend(whole);
                }
                0xDA => {
                    bytes.extend(whole);
                    let (height, width, parts, height_at) = frame?;
                    let (&n, scan) = body.split_first()?;
                    let (scan, [0, 63, 0]) = scan.split_last_chunk::<3>().map(|(a, b)| (a.as_chunks::<2>(), b))? else {
                        return None;
                    };
                    let (scan, []) = scan else { return None };
                    // All the components at once, and none of CMYK.
                    if scan.len() != usize::from(n) || scan.len() != parts.len() || ![1, 3].contains(&scan.len()) {
                        return None;
                    }
                    if bytes.len() > MOST_HEADER {
                        return None;
                    }
                    let factor = |p: &[u8; 3]| (usize::from(p[1] >> 4), usize::from(p[1] & 15));
                    let (across, down) = parts.iter().map(factor).fold((1, 1), |a, b| (a.0.max(b.0), a.1.max(b.1)));
                    let mut blocks = Vec::new();
                    for (part, (p, [id, tables])) in parts.iter().zip(scan).enumerate() {
                        let (h, v) = factor(p);
                        if p[0] != *id || h * v == 0 || parts.len() == 1 && h * v != 1 {
                            return None;
                        }
                        let block = Block { part, dc: usize::from(tables >> 4), ac: usize::from(tables & 15) };
                        dc.get(block.dc)?.as_ref()?;
                        ac.get(block.ac)?.as_ref()?;
                        blocks.extend(std::iter::repeat_n(block, h * v));
                    }
                    if blocks.len() > 10 {
                        return None;
                    }
                    return Some(Self {
                        bytes,
                        height_at,
                        height,
                        mcu_h: 8 * down,
                        across: width.div_ceil(8 * across),
                        rows: height.div_ceil(8 * down),
                        blocks,
                        dc,
                        ac,
                        restart,
                        codes_at: at,
                    });
                }
                _ => return None,
            }
        }
    }

    /// The bits of the MCU at bit `at` of `codes`, added to `dc`. Returns where the
    /// next one starts, or None when it is no MCU.
    #[inline]
    fn pass(&self, codes: &[u8], mut at: usize, dc: &mut [i32; 3]) -> Option<usize> {
        // Its bits from the top, of which `used` are done with.
        let (mut word, mut used) = (peek(codes, at), 0);
        // At least 32 of them are there after this.
        macro_rules! fill {
            () => {
                if used > 57 - 32 {
                    at += used as usize;
                    (word, used) = (peek(codes, at), 0);
                }
            };
        }
        for b in &self.blocks {
            let (first, rest) = (self.dc[b.dc].as_ref()?, self.ac[b.ac].as_ref()?);
            fill!();
            let mut entry = first.first[(word >> (64 - FIRST)) as usize];
            if entry == 0 {
                entry = first.all[(word >> 48) as usize];
                if entry == 0 {
                    return None;
                }
            }
            let (all, bits) = (u32::from(entry & 31), u32::from(entry >> 5));
            if bits > 0 {
                let n = (word << (all - bits) >> (64 - bits)) as i32;
                // One with a 0 before it is negative.
                let n = if n < 1 << (bits - 1) { n + 1 - (1 << bits) } else { n };
                // Read from the wrong place, they can add up to anything.
                dc[b.part] = dc[b.part].wrapping_add(n);
            }
            word <<= all;
            used += all;
            let mut k = 1;
            while k < 64 {
                fill!();
                let mut entry = rest.first[(word >> (64 - FIRST)) as usize];
                // The second of two codes may belong to the next block.
                let after = k + (entry >> 5);
                if entry == 0 || after > 64 && !(END..END + 64).contains(&after) {
                    entry = rest.all[(word >> 48) as usize];
                    if entry == 0 {
                        return None;
                    }
                }
                word <<= entry & 31;
                used += u32::from(entry & 31);
                k += entry >> 5;
            }
            // Past the last coefficient, without an end of block.
            if k > 64 && k < END {
                return None;
            }
        }
        Some(at + used as usize)
    }
}

/// The 57 bits and more of `codes` from bit `at` on, at the top. There are eight
/// bytes more after the last code.
#[inline]
fn peek(codes: &[u8], at: usize) -> u64 {
    let byte = at >> 3;
    let word = codes.get(byte..byte + 8).and_then(|w| w.try_into().ok()).map_or(u64::MAX, u64::from_be_bytes);
    word << (at & 7)
}

/// The most MCUs a picture may have to be cut, where 4:4:4 has one for 64 pixels.
const MOST_MCUS: usize = 4_000_000;
/// The most bytes its tables and other segments may take, as each band has them.
const MOST_HEADER: usize = 32 << 10;

/// Where an MCU starts, and what the components' DC add up to until there from
/// where the thread that read it began.
#[derive(Clone, Copy)]
struct Start {
    at: usize,
    dc: [i32; 3],
}

/// What one thread read of the codes.
struct Piece {
    /// From the last place on where nothing could be read, if there was one
    /// (`broken`).
    starts: Vec<Start>,
    broken: bool,
    end: Start,
}

/// A run of MCUs that were read right.
struct Run {
    /// The number of its first MCU.
    first: usize,
    /// What its DC lack to be the picture's.
    base: [i32; 3],
    starts: Vec<Start>,
}

fn plus(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|k| a[k].wrapping_add(b[k]))
}

fn minus(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|k| a[k].wrapping_sub(b[k]))
}

/// A JPEG whose rows are known.
pub struct Cut<'a> {
    header: Header,
    rows: Rows<'a>,
}

/// Where the rows are.
enum Rows<'a> {
    Read(Runs),
    /// Each piece between two marks, without them.
    Marked(Vec<&'a [u8]>),
}

/// Codes that were read from the first to the last.
struct Runs {
    codes: Vec<u8>,
    /// Where the last MCU ends.
    end: usize,
    runs: Vec<Run>,
}

/// A band of a JPEG.
pub struct Band {
    pub jpeg: Vec<u8>,
    /// The lines of the whole picture at its top that are not the band's.
    pub before: usize,
}

impl Runs {
    /// Reads the codes `data` starts with, in `pieces` at once.
    fn read(header: &Header, data: &[u8], pieces: usize) -> Option<Self> {
        // Each start takes 24 bytes, so there is an end to them.
        let most = MOST_MCUS * 2 / pieces;
        let codes = plain_codes(data, pieces)?;
        let bits = (codes.len() - PAD) * 8;
        let from = |k: usize| if k == pieces { bits } else { bits / 8 * k / pieces * 8 };
        let read = |k: usize| {
            let (mut at, until, mut dc) = (from(k), from(k + 1), [0; 3]);
            let (mut starts, mut broken) = (Vec::new(), false);
            while at < until {
                if starts.len() >= most {
                    return None;
                }
                starts.push(Start { at, dc });
                match header.pass(&codes, at, &mut dc) {
                    Some(next) => at = next,
                    // The bits that fill the last byte.
                    None if bits - at < 8 => {
                        starts.pop();
                        break;
                    }
                    None => {
                        starts.clear();
                        (at, broken) = (at + 1, true);
                    }
                }
            }
            Some(Piece { starts, broken, end: Start { at, dc } })
        };
        let read: Vec<Piece> = (0..pieces).into_par_iter().map(read).collect::<Option<_>>()?;
        // Each goes on into the next until they meet. Gives the MCUs on the way,
        // where they met, and which of the next's that is.
        let meet = |k: usize| {
            let (next, mut here) = (&read[k + 1], read[k].end);
            let (mut way, mut j) = (Vec::new(), 0);
            loop {
                if way.len() >= most {
                    return None;
                }
                while next.starts.get(j)?.at < here.at {
                    j += 1;
                }
                if next.starts[j].at == here.at {
                    return Some((way, here, j));
                }
                way.push(here);
                here.at = header.pass(&codes, here.at, &mut here.dc)?;
            }
        };
        let met: Vec<_> = (1..pieces).into_par_iter().map(|k| meet(k - 1)).collect::<Option<_>>()?;
        if read[0].broken {
            return None;
        }
        let end = read.last()?.end.at;
        let (mut runs, mut first, mut base, mut from) = (Vec::new(), 0, [0; 3], 0);
        let mut met = met.into_iter();
        for mut piece in read {
            piece.starts.drain(..from);
            // What was read from the middle builds on what came before it.
            if let Some(s) = piece.starts.first().filter(|_| first > 0) {
                base = minus(base, s.dc);
            }
            let mut run = |starts: Vec<Start>, base| {
                first += starts.len();
                runs.push(Run { first: first - starts.len(), base, starts });
            };
            run(piece.starts, base);
            if let Some((way, here, j)) = met.next() {
                run(way, base);
                base = plus(base, here.dc);
                from = j;
            }
        }
        // As many as the picture has. What follows is less than a byte.
        let total = header.across * header.rows;
        let mut all = Self { codes, end, runs };
        if first > total {
            all.end = all.start(total)?.at;
        }
        // The last code may go on into the bytes that are not the file's.
        (first >= total && all.end <= bits && bits - all.end < 8).then_some(all)
    }

    /// Where MCU `n` starts, and what its DC build on.
    fn start(&self, n: usize) -> Option<Start> {
        let run = &self.runs[self.runs.partition_point(|r| r.first <= n).checked_sub(1)?];
        let s = run.starts.get(n - run.first)?;
        Some(Start { at: s.at, dc: plus(run.base, s.dc) })
    }
}

/// The pieces between the marks of `data`, up to the end of the picture. Looked for
/// in `pieces` at once. None when they are not `count`, or not in order.
fn between_marks(data: &[u8], count: usize, pieces: usize) -> Option<Vec<&[u8]>> {
    let size = data.len().div_ceil(pieces).max(1);
    // Each mark, or whatever else is no code, by where it is.
    let look = |k: usize| {
        let (mut at, until) = (k * size, ((k + 1) * size).min(data.len()));
        let mut found = Vec::new();
        while let Some(n) = data.get(at..until).and_then(first_ones) {
            at += n + 1;
            match data.get(at) {
                Some(0) => {}
                Some(&marker) => {
                    found.push((at - 1, marker));
                    // What follows the picture is not looked at, and may be anything.
                    if !(0xD0..0xD8).contains(&marker) || found.len() > count {
                        break;
                    }
                }
                None => break,
            }
        }
        found
    };
    let found: Vec<Vec<(usize, u8)>> = (0..pieces).into_par_iter().map(look).collect();
    let mut parts = Vec::with_capacity(count);
    let mut from = 0;
    for (at, marker) in found.into_iter().flatten() {
        parts.push(data.get(from..at)?);
        if marker == 0xD9 {
            return (parts.len() == count).then_some(parts);
        }
        if marker != 0xD0 + ((parts.len() - 1) % 8) as u8 {
            return None;
        }
        from = at + 2;
    }
    None
}

/// Where the first byte of ones in `data` is.
fn first_ones(data: &[u8]) -> Option<usize> {
    let (words, _) = data.as_chunks::<8>();
    let without = |w: &[u8; 8]| {
        let w = !u64::from_ne_bytes(*w);
        w.wrapping_sub(0x0101_0101_0101_0101) & !w & 0x8080_8080_8080_8080 == 0
    };
    let skip = words.iter().take_while(|w| without(w)).count() * 8;
    data[skip..].iter().position(|&b| b == 0xFF).map(|n| skip + n)
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl<'a> Cut<'a> {
    /// Finds the rows of `data`, with `pieces` of it looked at at once.
    pub fn new(data: &'a [u8], pieces: usize) -> Option<Self> {
        let header = Header::read(data)?;
        if header.across * header.rows > MOST_MCUS {
            return None;
        }
        let codes = data.get(header.codes_at..)?;
        let rows = if header.restart == 0 {
            Rows::Read(Runs::read(&header, codes, pieces)?)
        } else {
            let count = (header.across * header.rows).div_ceil(header.restart);
            Rows::Marked(between_marks(codes, count, pieces)?)
        };
        let cut = Self { header, rows };
        // Marks that fall together with a row too seldom are of no help.
        (cut.step() * pieces <= cut.header.rows).then_some(cut)
    }

    /// A band can start at every so manieth row.
    fn step(&self) -> usize {
        match self.rows {
            Rows::Read(_) => 1,
            Rows::Marked(_) => self.header.restart / gcd(self.header.restart, self.header.across),
        }
    }

    /// The lines in a row of MCUs, and how many rows there are.
    pub fn rows(&self) -> (usize, usize) {
        (self.header.mcu_h, self.header.rows)
    }

    /// The rows `from` to `to` as a JPEG.
    pub fn band(&self, from: usize, to: usize) -> Option<Band> {
        let (h, step) = (&self.header, self.step());
        let (above, below) = (from.saturating_sub(1) / step * step, (to + 1).next_multiple_of(step).min(h.rows));
        // The row made up, unless the band has the first or starts anew.
        let made = usize::from(above > 0 && h.restart == 0);
        let lines = (made + below - above) * h.mcu_h;
        let height = if below == h.rows { lines - (h.rows * h.mcu_h - h.height) } else { lines };
        let mut jpeg = h.bytes.clone();
        jpeg[h.height_at..h.height_at + 2].copy_from_slice(&u16::try_from(height).ok()?.to_be_bytes());
        let before = (made + from - above) * h.mcu_h;
        let all = match &self.rows {
            Rows::Read(all) => all,
            Rows::Marked(parts) => {
                let of = |row: usize| (row * h.across).div_ceil(h.restart);
                let parts = parts.get(of(above)..of(below))?;
                jpeg.reserve(parts.iter().map(|p| p.len() + 2).sum());
                for (k, part) in parts.iter().enumerate() {
                    if k > 0 {
                        jpeg.extend([0xFF, 0xD0 + ((k - 1) % 8) as u8]);
                    }
                    jpeg.extend(*part);
                }
                jpeg.extend([0xFF, 0xD9]);
                return Some(Band { jpeg, before });
            }
        };
        let start = all.start(above * h.across)?;
        let end = if below == h.rows { all.end } else { all.start(below * h.across)?.at };
        jpeg.reserve((end - start.at) / 8 * 65 / 64 + 16 * h.across + 64);
        let mut out = Bits { bytes: jpeg, held: 0, n: 0 };
        if made > 0 {
            self.lead_to(start.dc, &mut out)?;
        }
        let mut at = start.at;
        while at < end {
            let n = (end - at).min(32);
            out.put((peek(&all.codes, at) >> (64 - n)) as u32, n as u32);
            at += n;
        }
        Some(Band { jpeg: out.finish(), before })
    }

    /// Writes a row of MCUs of plain color that ends at `dc`.
    fn lead_to(&self, mut dc: [i32; 3], out: &mut Bits) -> Option<()> {
        let h = &self.header;
        for _ in 0..h.across {
            let mut last = usize::MAX;
            for b in &h.blocks {
                let (codes, rest) = (&h.dc[b.dc].as_ref()?.codes, &h.ac[b.ac].as_ref()?.codes);
                // The first block of each component takes the step.
                let left = if b.part == last { 0 } else { dc[b.part] };
                last = b.part;
                let size = 32 - left.unsigned_abs().leading_zeros();
                let (code, size, step) = match (codes[size as usize], size) {
                    (Some(code), _) => (code, size, left),
                    // No code for so large a step: the largest there is.
                    (None, 0) => return None,
                    (None, _) => {
                        let size = (1..size).rev().find(|&n| codes[n as usize].is_some())?;
                        (codes[size as usize]?, size, left.signum() * ((1 << size) - 1))
                    }
                };
                dc[b.part] -= step;
                out.put(code.0, code.1);
                if size > 0 {
                    // A negative one is written less one.
                    let n = if step < 0 { step - 1 } else { step };
                    out.put(n as u32 & ((1 << size) - 1), size);
                }
                let end = rest[0]?;
                out.put(end.0, end.1);
            }
        }
        (dc == [0; 3]).then_some(())
    }
}

/// Writes codes, with a 0 after each byte of ones as a JPEG has it.
struct Bits {
    bytes: Vec<u8>,
    held: u64,
    n: u32,
}

impl Bits {
    /// Writes the low `n` bits of `bits`, 32 at most.
    #[inline]
    fn put(&mut self, bits: u32, n: u32) {
        self.held = self.held << n | u64::from(bits);
        self.n += n;
        if self.n >= 32 {
            self.n -= 32;
            let word = ((self.held >> self.n) as u32).to_be_bytes();
            if word.contains(&0xFF) {
                for b in word {
                    self.byte(b);
                }
            } else {
                self.bytes.extend(word);
            }
        }
    }

    fn byte(&mut self, b: u8) {
        self.bytes.push(b);
        if b == 0xFF {
            self.bytes.push(0);
        }
    }

    /// Fills the last byte with ones and ends the picture.
    fn finish(mut self) -> Vec<u8> {
        let fill = (8 - self.n % 8) % 8;
        let (held, n) = (self.held << fill | ((1 << fill) - 1), self.n + fill);
        for k in (0..n / 8).rev() {
            self.byte((held >> (8 * k)) as u8);
        }
        self.bytes.extend([0xFF, 0xD9]);
        self.bytes
    }
}

/// How many bytes follow the codes, to be looked at past the last of them.
const PAD: usize = 8;

/// The codes `data` starts with, up to the end of the picture, without the 0 after
/// each byte of ones. None when another marker comes first.
fn plain_codes(data: &[u8], pieces: usize) -> Option<Vec<u8>> {
    let size = data.len().div_ceil(pieces).max(1);
    // Each piece says what marker stopped it.
    let plain = |(k, piece): (usize, &[u8])| {
        let mut out = Vec::with_capacity(piece.len());
        let mut left = piece;
        // The 0 of a byte of ones at the end of the piece before.
        if k > 0 && data[k * size - 1] == 0xFF {
            match left[0] {
                0 => left = &left[1..],
                marker => return (out, Some(marker)),
            }
        }
        loop {
            let n = first_ones(left).unwrap_or(left.len());
            out.extend(&left[..n]);
            match left[n..] {
                [] => return (out, None),
                // The next piece looks at what follows.
                [_] => {
                    out.push(0xFF);
                    return (out, None);
                }
                [_, 0, ref rest @ ..] => {
                    out.push(0xFF);
                    left = rest;
                }
                [_, marker, ..] => return (out, Some(marker)),
            }
        }
    };
    let read: Vec<(Vec<u8>, Option<u8>)> = data.par_chunks(size).enumerate().map(plain).collect();
    let last = read.iter().position(|(_, marker)| marker.is_some())?;
    if read[last].1 != Some(0xD9) {
        return None;
    }
    let mut all = Vec::with_capacity(read[..=last].iter().map(|(b, _)| b.len()).sum::<usize>() + PAD);
    read[..=last].iter().for_each(|(b, _)| all.extend(b));
    // A marker cut in two: its first byte is no code.
    if last > 0 && read[last].0.is_empty() && data[last * size - 1] == 0xFF && data[last * size] != 0 {
        all.pop();
    }
    all.extend([0xFF; PAD]);
    Some(all)
}

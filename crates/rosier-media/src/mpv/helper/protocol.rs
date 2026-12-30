//! Private, same-version protocol over the helper's stdin/stdout.
//!
//! All integers are little endian. A u64 byte length precedes each request or
//! reply. Image replies write pixels directly, without another full-sized
//! framing buffer.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use anyhow::{Result, bail, ensure};

use crate::decoder::DecoderPanic;
use crate::pixels::Bgra;

const MAX_TEXT: u64 = 1024 * 1024;

/// What rosier asks the helper for.
#[derive(Debug, PartialEq)]
pub(super) enum Request {
    Grab { path: PathBuf, start: String, max_long: u32, viewer: bool },
    Probe(PathBuf),
    Size(PathBuf),
    // These exercise transport failure without needing libmpv. The normal
    // executable serves unit tests too; only tests send these private kinds.
    Sleep(u32),
    Exit,
}

/// What the helper answers.
pub(super) enum Reply {
    Image(Bgra, (u32, u32)),
    Duration(f64),
    Size(u32, u32),
    Error { message: String, panic: bool },
}

impl Reply {
    pub(super) fn error(error: anyhow::Error) -> Self {
        if let Some(panic) = error.downcast_ref::<DecoderPanic>() {
            Self::Error { message: panic.0.clone(), panic: true }
        } else {
            Self::Error { message: error.to_string(), panic: false }
        }
    }

    pub(super) fn result(self) -> Result<Self> {
        match self {
            Self::Error { message, panic: true } => Err(DecoderPanic(message).into()),
            Self::Error { message, panic: false } => bail!("{message}"),
            reply => Ok(reply),
        }
    }
}

fn u32_from(r: &mut impl Read) -> Result<u32> {
    let mut bytes = [0; 4];
    r.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn byte(r: &mut impl Read) -> Result<u8> {
    let mut bytes = [0];
    r.read_exact(&mut bytes)?;
    Ok(bytes[0])
}

fn length(r: &mut impl Read) -> Result<Option<u64>> {
    let mut bytes = [0; 8];
    // EOF between messages is normal, but a partial length is not.
    loop {
        match r.read(&mut bytes[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    r.read_exact(&mut bytes[1..])?;
    Ok(Some(u64::from_le_bytes(bytes)))
}

fn bytes(r: &mut impl Read, n: u64) -> Result<Vec<u8>> {
    let n = usize::try_from(n)?;
    let mut out = Vec::new();
    out.try_reserve_exact(n)?;
    out.resize(n, 0);
    r.read_exact(&mut out)?;
    Ok(out)
}

fn field(w: &mut Vec<u8>, value: &[u8]) -> Result<()> {
    w.extend_from_slice(&u32::try_from(value.len())?.to_le_bytes());
    w.extend_from_slice(value);
    Ok(())
}

fn read_field(r: &mut &[u8]) -> Result<Vec<u8>> {
    let n = u32_from(r)? as usize;
    ensure!(n <= r.len(), "truncated decoder request field");
    bytes(r, n as u64)
}

#[cfg(unix)]
fn path_bytes(path: &std::path::Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn path_from(bytes: Vec<u8>) -> Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Ok(OsString::from_vec(bytes).into())
}

#[cfg(windows)]
fn path_bytes(path: &std::path::Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
fn path_from(bytes: Vec<u8>) -> Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    ensure!(bytes.len().is_multiple_of(2), "invalid decoder path");
    let wide: Vec<_> = bytes.as_chunks().0.iter().map(|&b| u16::from_le_bytes(b)).collect();
    Ok(OsString::from_wide(&wide).into())
}

pub(super) fn write_request(w: &mut impl Write, request: &Request) -> Result<()> {
    let mut data = Vec::new();
    match request {
        Request::Grab { path, start, max_long, viewer } => {
            data.push(0);
            field(&mut data, &path_bytes(path))?;
            field(&mut data, start.as_bytes())?;
            data.extend_from_slice(&max_long.to_le_bytes());
            data.push(u8::from(*viewer));
        }
        Request::Probe(path) => {
            data.push(1);
            field(&mut data, &path_bytes(path))?;
        }
        Request::Sleep(ms) => {
            data.push(2);
            data.extend_from_slice(&ms.to_le_bytes());
        }
        Request::Exit => data.push(3),
        Request::Size(path) => {
            data.push(4);
            field(&mut data, &path_bytes(path))?;
        }
    }
    ensure!(data.len() as u64 <= MAX_TEXT, "decoder request too large");
    w.write_all(&(data.len() as u64).to_le_bytes())?;
    w.write_all(&data)?;
    w.flush()?;
    Ok(())
}

pub(super) fn read_request(r: &mut impl Read) -> Result<Option<Request>> {
    let Some(n) = length(r)? else { return Ok(None) };
    ensure!(n <= MAX_TEXT, "decoder request too large");
    let data = bytes(r, n)?;
    let mut r = data.as_slice();
    let request = match byte(&mut r)? {
        0 => Request::Grab {
            path: path_from(read_field(&mut r)?)?,
            start: String::from_utf8(read_field(&mut r)?)?,
            max_long: u32_from(&mut r)?,
            viewer: match byte(&mut r)? {
                0 => false,
                1 => true,
                _ => bail!("invalid decoder viewer flag"),
            },
        },
        1 => Request::Probe(path_from(read_field(&mut r)?)?),
        2 => Request::Sleep(u32_from(&mut r)?),
        3 => Request::Exit,
        4 => Request::Size(path_from(read_field(&mut r)?)?),
        _ => bail!("unknown decoder request"),
    };
    ensure!(r.is_empty(), "trailing decoder request bytes");
    Ok(Some(request))
}

pub(super) fn write_reply(w: &mut impl Write, reply: &Reply) -> Result<()> {
    // Buffer only the small header. Pixels go straight into the pipe.
    let mut header = Vec::with_capacity(25);
    let payload: &[u8] = match reply {
        Reply::Image(image, (full_w, full_h)) => {
            header.push(0);
            for n in [image.width, image.height, *full_w, *full_h] {
                header.extend_from_slice(&n.to_le_bytes());
            }
            &image.pixels
        }
        Reply::Duration(seconds) => {
            header.push(1);
            header.extend_from_slice(&seconds.to_le_bytes());
            &[]
        }
        Reply::Size(width, height) => {
            header.push(4);
            header.extend_from_slice(&width.to_le_bytes());
            header.extend_from_slice(&height.to_le_bytes());
            &[]
        }
        Reply::Error { message, panic } => {
            header.push(if *panic { 3 } else { 2 });
            message.as_bytes()
        }
    };
    w.write_all(&((header.len() + payload.len()) as u64).to_le_bytes())?;
    w.write_all(&header)?;
    w.write_all(payload)?;
    w.flush()?;
    Ok(())
}

pub(super) fn read_reply(r: &mut impl Read) -> Result<Reply> {
    let n = length(r)?.ok_or_else(|| anyhow::anyhow!("decoder reply missing"))?;
    ensure!(n > 0, "empty decoder reply");
    match byte(r)? {
        0 => {
            ensure!(n >= 17, "truncated decoder image header");
            let (width, height, full_w, full_h) = (u32_from(r)?, u32_from(r)?, u32_from(r)?, u32_from(r)?);
            let size = u64::from(width).checked_mul(u64::from(height)).and_then(|n| n.checked_mul(4));
            ensure!(width > 0 && height > 0 && size == Some(n - 17), "invalid decoder image size");
            Ok(Reply::Image(Bgra { width, height, pixels: bytes(r, n - 17)? }, (full_w, full_h)))
        }
        1 => {
            ensure!(n == 9, "invalid decoder duration");
            let mut value = [0; 8];
            r.read_exact(&mut value)?;
            Ok(Reply::Duration(f64::from_le_bytes(value)))
        }
        4 => {
            ensure!(n == 9, "invalid decoder size");
            Ok(Reply::Size(u32_from(r)?, u32_from(r)?))
        }
        tag @ (2 | 3) => {
            ensure!(n <= MAX_TEXT, "decoder error too large");
            Ok(Reply::Error { message: String::from_utf8(bytes(r, n - 1)?)?, panic: tag == 3 })
        }
        _ => bail!("unknown decoder reply"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip_in_a_stream() {
        let mut path = PathBuf::from("photos/雪 🐈.heic");
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            path.push(OsString::from_vec(vec![b'a', 0xff]));
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            path.push(OsString::from_wide(&[0xd800, 0x61]));
        }
        let requests = [
            Request::Grab { path: path.clone(), start: "10%".into(), max_long: 1920, viewer: true },
            Request::Grab { path: path.clone(), start: "00:01:02.5".into(), max_long: 64, viewer: false },
            Request::Probe(path.clone()),
            Request::Size(path),
            Request::Sleep(10),
            Request::Exit,
        ];
        let mut wire = Vec::new();
        for request in &requests {
            write_request(&mut wire, request).unwrap();
        }
        let mut input = wire.as_slice();
        for request in requests {
            assert_eq!(read_request(&mut input).unwrap(), Some(request));
        }
        assert_eq!(read_request(&mut input).unwrap(), None);
    }

    #[test]
    fn replies_preserve_large_pixels_dimensions_duration_and_errors() {
        let pixels: Vec<u8> = (0..2048 * 1024 * 4).map(|i| (i * 37) as u8).collect();
        let replies = [
            Reply::Image(Bgra { width: 2048, height: 1024, pixels: pixels.clone() }, (8192, 4096)),
            Reply::Duration(123.456),
            Reply::Size(1080, 1920),
            Reply::error(anyhow::anyhow!("could not decode 雪\nfile")),
            Reply::error(DecoderPanic("caught panic".into()).into()),
        ];
        let mut wire = Vec::new();
        for reply in replies {
            write_reply(&mut wire, &reply).unwrap();
        }
        let mut input = wire.as_slice();
        let Reply::Image(image, full) = read_reply(&mut input).unwrap() else { panic!("image reply") };
        assert_eq!((image.width, image.height), (2048, 1024));
        assert_eq!(full, (8192, 4096));
        assert_eq!(image.pixels, pixels);
        let Reply::Duration(seconds) = read_reply(&mut input).unwrap() else { panic!("duration reply") };
        assert_eq!(seconds, 123.456);
        assert!(matches!(read_reply(&mut input).unwrap(), Reply::Size(1080, 1920)));
        let error = read_reply(&mut input).unwrap().result().err().unwrap();
        assert_eq!(error.to_string(), "could not decode 雪\nfile");
        assert!(error.downcast_ref::<DecoderPanic>().is_none());
        let error = read_reply(&mut input).unwrap().result().err().unwrap();
        assert_eq!(error.downcast_ref::<DecoderPanic>().unwrap().0, "caught panic");
        assert!(input.is_empty());
    }

    #[test]
    fn malformed_or_partial_messages_are_errors() {
        let mut wire = Vec::new();
        write_request(&mut wire, &Request::Probe("a.heic".into())).unwrap();
        for end in 1..wire.len() {
            assert!(read_request(&mut &wire[..end]).is_err(), "request cut at {end}");
        }
        wire[8] = 255;
        assert!(read_request(&mut wire.as_slice()).is_err());
        assert!(read_request(&mut (MAX_TEXT + 1).to_le_bytes().as_slice()).is_err());
        let reply = Reply::Image(Bgra { width: 2, height: 3, pixels: vec![42; 24] }, (4, 6));
        wire.clear();
        write_reply(&mut wire, &reply).unwrap();
        for end in 0..wire.len() {
            assert!(read_reply(&mut &wire[..end]).is_err(), "reply cut at {end}");
        }
        wire[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_reply(&mut wire.as_slice()).is_err());
    }
}

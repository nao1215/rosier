//! How wide and tall a picture is, from its header or its thumbnail.

use anyhow::Result;

use super::{SQUARE_PX, WHOLE, cached, generate};
use rosier_media::media::{Entry, Kind};

/// The upright width and height of the file `e` as its picture, a video's first
/// frames or a book's cover have it, for a file whose header does not say.
pub fn decoded_shape(e: &Entry) -> Result<(u32, u32)> {
    if e.kind == Kind::Video
        && let Ok(size) = rosier_media::mpv::probe_size(&e.path)
    {
        return Ok(size);
    }
    let side = SQUARE_PX | WHOLE;
    loop {
        let q = rosier_media::turn::of(&e.path);
        let b = match cached(e, side) {
            Some(b) => b,
            None => generate(e, side)?,
        };
        // The thumbnail is turned as the user turned the file. Turned again
        // while it was made, it is made anew.
        if rosier_media::turn::of(&e.path) == q {
            return Ok(rosier_media::turn::size((b.width, b.height), q));
        }
    }
}

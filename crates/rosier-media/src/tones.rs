//! The tones of the picture on screen, which are its histogram for the info
//! panel, and the clipping overlay that marks where highlights and shadows lost
//! their detail.
//!
//! Both are worked out from the picture as it is shown (fitted to the screen),
//! which is the picture the user judges.

/// Bins of the histogram, each 4 levels of 256 wide.
pub const BINS: usize = 64;

/// The count of pixels at each level for red, green and blue, and how much
/// of the picture is clipped.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    /// `[red, green, blue]`, each `BINS` counts from dark to bright.
    pub channels: [[u32; BINS]; 3],
    /// The share of pixels with a channel at 255, from 0 to 1.
    pub highlights: f32,
    /// The share of black pixels (every channel at 0), from 0 to 1.
    pub shadows: f32,
}

/// The overlay's colors, as BGRA: red over highlights, blue over shadows,
/// as photo editors mark them.
const HIGHLIGHT: [u8; 4] = [0x30, 0x30, 0xff, 0xff];
const SHADOW: [u8; 4] = [0xff, 0x60, 0x20, 0xff];

/// Whether a BGRA pixel is a clipped highlight, and whether it is a clipped
/// shadow.
///
/// A highlight is clipped with a channel at 255 (a blown sky, or a red flower
/// gone flat), a shadow when it is black in every channel. A strong color with
/// one channel at 0 keeps its detail in the others, so it is not marked.
fn clipped(px: &[u8; 4]) -> (bool, bool) {
    let c = &px[..3];
    (c.contains(&255), c == [0, 0, 0])
}

/// The histogram of `bgra` (4 bytes a pixel, alpha ignored).
pub fn histogram(bgra: &[u8]) -> Histogram {
    let mut channels = [[0u32; BINS]; 3];
    let (mut highs, mut lows) = (0u64, 0u64);
    let mut n = 0u64;
    for px in bgra.as_chunks::<4>().0 {
        let shift = 8 - BINS.trailing_zeros();
        channels[0][usize::from(px[2] >> shift)] += 1;
        channels[1][usize::from(px[1] >> shift)] += 1;
        channels[2][usize::from(px[0] >> shift)] += 1;
        match clipped(px) {
            (true, _) => highs += 1,
            (false, true) => lows += 1,
            _ => {}
        }
        n += 1;
    }
    let share = |k: u64| if n == 0 { 0.0 } else { k as f32 / n as f32 };
    Histogram { channels, highlights: share(highs), shadows: share(lows) }
}

/// The clipping overlay for `bgra`, red over clipped highlights, blue over
/// clipped shadows and see-through elsewhere. `None` when nothing is clipped.
pub fn clip_mask(bgra: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0u8; bgra.len()];
    let mut any = false;
    for (px, o) in bgra.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0) {
        match clipped(px) {
            (true, _) => *o = HIGHLIGHT,
            (false, true) => *o = SHADOW,
            _ => continue,
        }
        any = true;
    }
    any.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bgra(pixels: &[[u8; 3]]) -> Vec<u8> {
        pixels.iter().flat_map(|&[r, g, b]| [b, g, r, 255]).collect()
    }

    #[test]
    fn the_histogram_counts_each_channel_and_the_clipped_share() {
        let h = histogram(&bgra(&[[255, 255, 255], [0, 0, 0], [128, 64, 3], [200, 100, 50], [10, 0, 10]]));
        assert_eq!(h.channels[0][BINS - 1], 1, "one white red");
        assert_eq!(h.channels[0][0], 1, "one black red");
        assert_eq!(h.channels[0][128 / 4], 1);
        assert_eq!(h.channels[1][64 / 4], 1);
        assert_eq!(h.channels[2][0], 2, "black and 3 share the darkest bin");
        assert_eq!(h.channels.iter().map(|c| c.iter().sum::<u32>()).collect::<Vec<_>>(), [5, 5, 5]);
        assert_eq!(h.highlights, 0.2);
        assert_eq!(h.shadows, 0.2, "only the black pixel");
        assert_eq!(histogram(&[]).highlights, 0.0, "an empty picture is not clipped");
    }

    #[test]
    fn the_mask_marks_highlights_red_and_shadows_blue() {
        let mask = clip_mask(&bgra(&[[255, 10, 10], [0, 0, 0], [10, 20, 30], [255, 0, 0], [10, 0, 10]])).unwrap();
        assert_eq!(&mask[0..4], &HIGHLIGHT, "a channel at 255");
        assert_eq!(&mask[4..8], &SHADOW, "black");
        assert_eq!(&mask[8..12], &[0, 0, 0, 0], "see-through elsewhere");
        assert_eq!(&mask[12..16], &HIGHLIGHT, "pure red: a highlight");
        assert_eq!(&mask[16..20], &[0, 0, 0, 0], "a channel at 0 only");
        assert!(clip_mask(&bgra(&[[10, 20, 30], [254, 1, 128]])).is_none(), "nothing clipped");
    }
}

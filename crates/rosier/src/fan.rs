//! A folder's first pictures as a fan of cards, drawn into one image because
//! gpui draws no picture turned.

use anyhow::Result;

use rosier_media::pixels::Bgra;
use rosier_media::resize;

/// A card's width and height, and the fan's, for a card 1 high.
pub const CARD_W: f32 = 0.76;
const WIDTH: f32 = 1.5;
const HEIGHT: f32 = 1.2;
/// The angle from one card to the next, and how far below the top of a card
/// they are held.
const STEP: f32 = 12.0;
const PIVOT: f32 = 1.5;
/// How round the corners are, and how wide the white edge and the shadow.
pub const ROUND: f32 = 0.09;
const EDGE: f32 = 0.03;
const SHADOW: f32 = 0.06;
/// The card's color behind a picture with clear parts.
const PAPER: [f32; 3] = [36.0, 32.0, 32.0];

/// The size of a fan whose cards are `card` high.
pub fn size(card: f32) -> (f32, f32) {
    (card * WIDTH, card * HEIGHT)
}

/// The fan of `pictures` (the first in front, at the left), its cards `card`
/// pixels high, with a white edge round each if `edged`.
pub fn draw(pictures: &[(&[u8], (u32, u32))], card: u32, edged: bool) -> Result<Bgra> {
    let h = card.max(8) as f32;
    let (cw, ch) = ((h * CARD_W).round(), h);
    let cards = pictures
        .iter()
        .map(|&(pixels, of)| {
            // Cut to the card's shape around the middle.
            let (w, h) = (of.0.max(1) as f32, of.1.max(1) as f32);
            let k = (w / cw).min(h / ch);
            let (nw, nh) = (cw * k / w, ch * k / h);
            let n = [(1.0 - nw) / 2.0, (1.0 - nh) / 2.0, f32::midpoint(1.0, nw), f32::midpoint(1.0, nh)];
            resize::cut_from(of, pixels, n.map(|v| v.clamp(0.0, 1.0)), (cw as u32, ch as u32), false)
        })
        .collect::<Result<Vec<_>>>()?;
    let (width, height) = ((h * WIDTH).round() as u32, (h * HEIGHT).round() as u32);
    let top = (HEIGHT - 1.0) * h * 0.45;
    let hold = (width as f32 / 2.0, top + PIVOT * h);
    let turns: Vec<(f32, f32)> = (0..cards.len())
        .map(|k| ((k as f32 - (cards.len() as f32 - 1.0) / 2.0) * STEP).to_radians().sin_cos())
        .collect();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (x as f32 + 0.5 - hold.0, y as f32 + 0.5 - hold.1);
            // Premultiplied while the cards are laid over each other.
            let mut out = [0.0f32; 4];
            for (picture, &(sin, cos)) in cards.iter().zip(&turns).rev() {
                // Where this point is on the card, from its top left.
                let (cx, cy) = (dx * cos + dy * sin + cw / 2.0, dy * cos - dx * sin + PIVOT * h);
                let d = outside(cx - cw / 2.0, cy - ch / 2.0, cw / 2.0, ch / 2.0, h * ROUND);
                let shadow = 0.4 * (1.0 - d.max(0.0) / (h * SHADOW)).clamp(0.0, 1.0);
                over(&mut out, [0.0; 3], shadow);
                let covered = (0.5 - d).clamp(0.0, 1.0);
                if covered > 0.0 {
                    let mut color = at(picture, cx - 0.5, cy - 0.5);
                    let white = if edged { (d + h * EDGE + 0.5).clamp(0.0, 1.0) } else { 0.0 };
                    for c in &mut color {
                        *c += (255.0 - *c) * white;
                    }
                    over(&mut out, color, covered);
                }
            }
            let a = out[3];
            pixels.extend(out[..3].iter().map(|c| if a > 0.0 { (c / a).round() as u8 } else { 0 }));
            pixels.push((a * 255.0).round() as u8);
        }
    }
    Ok(Bgra { width, height, pixels })
}

/// How far (x, y) is outside a rounded rectangle around 0 (negative inside).
fn outside(x: f32, y: f32, half_w: f32, half_h: f32, round: f32) -> f32 {
    let (qx, qy) = (x.abs() - half_w + round, y.abs() - half_h + round);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round
}

fn over(under: &mut [f32; 4], color: [f32; 3], alpha: f32) {
    for (u, c) in under.iter_mut().zip(color) {
        *u = *u * (1.0 - alpha) + c * alpha;
    }
    under[3] = under[3] * (1.0 - alpha) + alpha;
}

/// The color of `b` at (x, y), between its pixels.
fn at(b: &Bgra, x: f32, y: f32) -> [f32; 3] {
    let (x, y) = (x.clamp(0.0, b.width as f32 - 1.0), y.clamp(0.0, b.height as f32 - 1.0));
    let (x0, y0) = (x as u32, y as u32);
    let (x1, y1) = ((x0 + 1).min(b.width - 1), (y0 + 1).min(b.height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let mut out = [0.0; 3];
    for (px, py, part) in
        [(x0, y0, (1.0 - fx) * (1.0 - fy)), (x1, y0, fx * (1.0 - fy)), (x0, y1, (1.0 - fx) * fy), (x1, y1, fx * fy)]
    {
        let i = ((py * b.width + px) * 4) as usize;
        let alpha = f32::from(b.pixels[i + 3]) / 255.0;
        for c in 0..3 {
            out[c] += part * (f32::from(b.pixels[i + c]) * alpha + PAPER[c] * (1.0 - alpha));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(color: [u8; 4], w: u32, h: u32) -> Vec<u8> {
        color.repeat((w * h) as usize)
    }

    fn pixel(b: &Bgra, x: f32, y: f32) -> [u8; 4] {
        let i = (((y * b.height as f32) as u32 * b.width + (x * b.width as f32) as u32) * 4) as usize;
        b.pixels[i..i + 4].try_into().unwrap()
    }

    /// The first picture lies in front at the left, the last at the right,
    /// and the corners of the image are clear.
    #[test]
    fn the_first_picture_is_in_front_at_the_left() {
        let (a, b, c) =
            (plain([250, 0, 0, 255], 40, 40), plain([0, 250, 0, 255], 40, 60), plain([0, 0, 250, 255], 9, 9));
        let fan = draw(&[(&a, (40, 40)), (&b, (40, 60)), (&c, (9, 9))], 80, false).unwrap();
        assert_eq!((fan.width as f32, fan.height as f32), size(80.0));
        assert_eq!(pixel(&fan, 0.3, 0.5), [250, 0, 0, 255]);
        assert_eq!(pixel(&fan, 0.6, 0.15), [0, 250, 0, 255]);
        assert_eq!(pixel(&fan, 0.85, 0.4), [0, 0, 250, 255]);
        assert_eq!([pixel(&fan, 0.0, 0.0)[3], pixel(&fan, 0.99, 0.0)[3], pixel(&fan, 0.0, 0.99)[3]], [0; 3]);
    }

    /// One picture stands upright, and an edge turns only the rim white.
    #[test]
    fn an_edge_leaves_the_picture_as_it_is() {
        let a = plain([10, 20, 30, 255], 20, 20);
        let [off, on] = [false, true].map(|edged| draw(&[(&a, (20, 20))], 100, edged).unwrap());
        assert_eq!(pixel(&off, 0.5, 0.5), pixel(&on, 0.5, 0.5));
        let changed: Vec<_> = off.pixels.chunks(4).zip(on.pixels.chunks(4)).filter(|(a, b)| a != b).collect();
        assert!(changed.len() > 300 && changed.iter().all(|(a, b)| b[0] >= a[0]), "{}", changed.len());
        let mirrored = |b: &Bgra, x: f32| pixel(b, x, 0.5)[3];
        assert_eq!(mirrored(&off, 0.26), mirrored(&off, 0.735));
    }

    /// Clear parts of a picture show the card, not what lies behind it.
    #[test]
    fn a_clear_picture_is_still_a_card() {
        let (clear, red) = (plain([0; 4], 10, 10), plain([0, 0, 250, 255], 10, 10));
        let fan = draw(&[(&clear, (10, 10)), (&red, (10, 10))], 60, false).unwrap();
        assert_eq!(pixel(&fan, 0.4, 0.5), [36, 32, 32, 255]);
        assert!(draw(&[], 60, false).unwrap().pixels.iter().all(|&p| p == 0));
    }
}

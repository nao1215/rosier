//! Original, generated TIFF fixtures; no third-party test images.

/// A 17 × 17 RGB image in separate planes, with four 16 × 16 tiles per
/// plane. The partial bottom/right tiles trigger tiff 0.11.3's assertion.
pub fn tiled_planar(bits: u16) -> Vec<u8> {
    let sample_bytes = u32::from(bits / 8);
    let tile_bytes = 256 * sample_bytes;
    let bits_at = 8 + 2 + 11 * 12 + 4;
    let offsets_at = bits_at + 6;
    let counts_at = offsets_at + 12 * 4;
    let pixels_at = counts_at + 12 * 4;
    let entries: [(u16, u16, u32, u32); 11] = [
        (256, 4, 1, 17),          // ImageWidth
        (257, 4, 1, 17),          // ImageLength
        (258, 3, 3, bits_at),     // BitsPerSample
        (259, 3, 1, 1),           // Compression: none
        (262, 3, 1, 2),           // PhotometricInterpretation: RGB
        (277, 3, 1, 3),           // SamplesPerPixel
        (284, 3, 1, 2),           // PlanarConfiguration: separate
        (322, 4, 1, 16),          // TileWidth
        (323, 4, 1, 16),          // TileLength
        (324, 4, 12, offsets_at), // TileOffsets
        (325, 4, 12, counts_at),  // TileByteCounts
    ];
    let mut out = b"II*\0".to_vec();
    out.extend(8u32.to_le_bytes());
    out.extend(11u16.to_le_bytes());
    for (tag, kind, count, value) in entries {
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(value.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes());
    for _ in 0..3 {
        out.extend(bits.to_le_bytes());
    }
    for tile in 0..12 {
        out.extend((pixels_at + tile * tile_bytes).to_le_bytes());
    }
    for _ in 0..12 {
        out.extend(tile_bytes.to_le_bytes());
    }
    // Constant R/G/B planes: the decoder still reaches its tile assertion.
    for value in [200, 100, 50] {
        out.extend(std::iter::repeat_n(value, 4 * tile_bytes as usize));
    }
    out
}

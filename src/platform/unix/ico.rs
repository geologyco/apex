//! The `.ico` files that websites have. Ubuntu's picture library does not know
//! them, and that of macOS only some.

use crate::plugin::Icon;

/// What a PNG begins with.
pub const PNG: &[u8] = b"\x89PNG";

/// One of the pictures in an `.ico`.
pub enum Picture<'a> {
    /// A file of its own.
    Png(&'a [u8]),
    Pixels(Icon),
}

/// Of the pictures in an `.ico`, the smallest with at least `side` pixels to
/// a side, or the largest there is.
pub fn best(bytes: &[u8], side: u32) -> Option<Picture<'_>> {
    let entries = bytes.strip_prefix(b"\0\0\x01\0")?.get(2..)?.as_chunks().0;
    let best = entries
        .iter()
        .take(bytes[4] as usize)
        .min_by_key(|entry: &&[u8; 16]| {
            // A 0 stands for 256. Of two as large, the one of more colours.
            let has = entry[0].wrapping_sub(1) as u32 + 1;
            (side.saturating_sub(has), has, u8::MAX - entry[6])
        })?;
    let picture = bytes.get(number(best, 12)?..)?;
    if picture.starts_with(PNG) {
        Some(Picture::Png(picture))
    } else {
        bitmap(picture).map(Picture::Pixels)
    }
}

/// The four bytes at `at`, as a number.
fn number(bytes: &[u8], at: usize) -> Option<usize> {
    let four = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*four) as usize)
}

/// A bitmap as an `.ico` has them: from the bottom up, and then a bit for each
/// pixel that says whether it is clear.
fn bitmap(bytes: &[u8]) -> Option<Icon> {
    let (width, height) = (number(bytes, 4)?, number(bytes, 8)? / 2);
    let bits = *bytes.get(14)? as usize;
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let colours = match number(bytes, 32)? {
        _ if bits > 8 => 0,
        0 => 1 << bits,
        some => some.min(256),
    };
    let (palette, pixels) = bytes
        .get(number(bytes, 0)?..)?
        .split_at_checked(colours * 4)?;
    // Each row fills up to a multiple of four bytes.
    let row = |bits: usize| (width * bits).div_ceil(32) * 4;
    let (pixels, clear) = pixels.split_at_checked(row(bits) * height)?;
    // One with an alpha of its own need not have those bits.
    let alpha = bits == 32 && pixels.iter().skip(3).step_by(4).any(|a| *a > 0);
    let mut bgra = Vec::with_capacity(width * height * 4);
    for y in (0..height).rev() {
        for x in 0..width {
            let from = &pixels[y * row(bits)..];
            let bit = |of: &[u8], bits: usize| {
                let past = 8 - bits - x * bits % 8;
                of[x * bits / 8] as usize >> past & ((1 << bits) - 1)
            };
            let colour = match bits {
                32 => &from[x * 4..],
                24 => &from[x * 3..],
                1 | 4 | 8 => palette.get(bit(from, bits) * 4..)?,
                _ => return None,
            };
            let solid = match clear.get(y * row(1)..).filter(|c| c.len() >= row(1)) {
                _ if alpha => colour[3],
                Some(clear) if bit(clear, 1) == 1 => 0,
                _ => 255,
            };
            let part = |c: &u8| (*c as u32 * solid as u32 / 255) as u8;
            bgra.extend(colour.get(..3)?.iter().map(part));
            bgra.push(solid);
        }
    }
    Some(Icon::new(width as u32, height as u32, bgra))
}

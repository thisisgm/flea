use super::{checked_pixel_len, dims_allowed, DecodedImage};

pub(super) const MAX_INPUT: usize = 32 * 1024 * 1024;
const END: &[u8] = b"\0\0\0\0\0\0\0\x01";

pub(super) fn decode(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.len() > MAX_INPUT {
        return None;
    }
    let bytes = bytes.strip_suffix(END)?;
    let (header, mut stream) = bytes.split_at_checked(14)?;
    if &header[..4] != b"qoif" || !matches!(header[12], 3 | 4) || header[13] > 1 {
        return None;
    }
    let width = u32::from_be_bytes(header[4..8].try_into().ok()?);
    let height = u32::from_be_bytes(header[8..12].try_into().ok()?);
    if !dims_allowed(width, height) {
        return None;
    }

    let len = checked_pixel_len(width, height, 4)?;
    // One opcode can describe at most 62 pixels.
    if stream.len().saturating_mul(62) < len / 4 {
        return None;
    }
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    let mut pixel = [0u8, 0, 0, 255];
    let mut index = [[0; 4]; 64];
    while pixels.len() < len {
        let (&tag, rest) = stream.split_first()?;
        stream = rest;
        let mut run = 1;
        match tag {
            0xfe => {
                let (rgb, rest) = stream.split_at_checked(3)?;
                pixel[..3].copy_from_slice(rgb);
                stream = rest;
            }
            0xff => {
                let (rgba, rest) = stream.split_at_checked(4)?;
                pixel.copy_from_slice(rgba);
                stream = rest;
            }
            _ => match tag >> 6 {
                0 => pixel = index[usize::from(tag)],
                1 => {
                    let delta = [tag >> 4, tag >> 2, tag].map(|v| (v & 3).wrapping_sub(2));
                    for (channel, delta) in pixel.iter_mut().zip(delta) {
                        *channel = channel.wrapping_add(delta);
                    }
                }
                2 => {
                    let (&aux, rest) = stream.split_first()?;
                    stream = rest;
                    let green = (tag & 63).wrapping_sub(32);
                    let red = green.wrapping_add(aux >> 4).wrapping_sub(8);
                    let blue = green.wrapping_add(aux & 15).wrapping_sub(8);
                    for (channel, delta) in pixel.iter_mut().zip([red, green, blue]) {
                        *channel = channel.wrapping_add(delta);
                    }
                }
                _ => run = usize::from(tag & 63) + 1,
            },
        }
        if run > (len - pixels.len()) / 4 {
            return None;
        }
        let [r, g, b, a] = pixel.map(usize::from);
        index[(r * 3 + g * 5 + b * 7 + a * 11) % 64] = pixel;
        for _ in 0..run {
            pixels.extend_from_slice(&pixel);
        }
    }
    stream.is_empty().then_some(DecodedImage {
        pixels,
        width,
        height,
        source_width: width,
        source_height: height,
        channels: 4,
    })
}

#[cfg(test)]
#[path = "qoi_tests.rs"]
mod tests;

use super::{checked_pixel_len, dims_allowed, DecodeError, DecodedImage};

pub(super) const MAX_INPUT: usize = 32 * 1024 * 1024;
const END: &[u8] = b"\0\0\0\0\0\0\0\x01";

pub(super) fn decode(bytes: &[u8], max_pixels: u64) -> Result<DecodedImage, DecodeError> {
    if bytes.len() > MAX_INPUT {
        return Err(DecodeError::Refused);
    }
    let bytes = bytes.strip_suffix(END).ok_or(DecodeError::Refused)?;
    let (header, mut stream) = bytes.split_at_checked(14).ok_or(DecodeError::Refused)?;
    if &header[..4] != b"qoif" || !matches!(header[12], 3 | 4) || header[13] > 1 {
        return Err(DecodeError::Refused);
    }
    let width = u32::from_be_bytes(header[4..8].try_into().map_err(|_| DecodeError::Refused)?);
    let height = u32::from_be_bytes(header[8..12].try_into().map_err(|_| DecodeError::Refused)?);
    if !dims_allowed(width, height) || u64::from(width) * u64::from(height) > max_pixels {
        return Err(DecodeError::Refused);
    }

    let len = checked_pixel_len(width, height, 4).ok_or(DecodeError::Refused)?;
    // One opcode can describe at most 62 pixels.
    if stream.len().saturating_mul(62) < len / 4 {
        return Err(DecodeError::Refused);
    }
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(len)
        .map_err(|_| DecodeError::Machine)?;
    let mut pixel = [0u8, 0, 0, 255];
    let mut index = [[0; 4]; 64];
    while pixels.len() < len {
        let (&tag, rest) = stream.split_first().ok_or(DecodeError::Refused)?;
        stream = rest;
        let mut run = 1;
        match tag {
            0xfe => {
                let (rgb, rest) = stream.split_at_checked(3).ok_or(DecodeError::Refused)?;
                pixel[..3].copy_from_slice(rgb);
                stream = rest;
            }
            0xff => {
                let (rgba, rest) = stream.split_at_checked(4).ok_or(DecodeError::Refused)?;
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
                    let (&aux, rest) = stream.split_first().ok_or(DecodeError::Refused)?;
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
            return Err(DecodeError::Refused);
        }
        let [r, g, b, a] = pixel.map(usize::from);
        index[(r * 3 + g * 5 + b * 7 + a * 11) % 64] = pixel;
        for _ in 0..run {
            pixels.extend_from_slice(&pixel);
        }
    }
    stream
        .is_empty()
        .then_some(DecodedImage {
            pixels,
            width,
            height,
            source_width: width,
            source_height: height,
            channels: 4,
        })
        .ok_or(DecodeError::Refused)
}

#[cfg(test)]
#[path = "qoi_tests.rs"]
mod tests;

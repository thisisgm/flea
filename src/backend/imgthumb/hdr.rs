use super::{checked_pixel_len, dims_allowed, DecodedImage, TIER2_INPUT_BYTES};

const MAX_HEADER: usize = 64 * 1024;

pub(super) fn decode(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.len() > TIER2_INPUT_BYTES {
        return None;
    }
    let (width, height, x_flip, y_flip, mut data) = header(bytes)?;
    if !dims_allowed(width, height) {
        return None;
    }
    let len = checked_pixel_len(width, height, 4)?;
    let stride = width as usize * 4;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    pixels.resize(len, 0);
    for row in 0..height as usize {
        let y = if y_flip { height as usize - 1 - row } else { row };
        let target = &mut pixels[y * stride..][..stride];
        let (scanline, _) = target.as_chunks_mut::<4>();
        data = scan(data, scanline)?;
        if x_flip {
            scanline.reverse();
        }
        for pixel in scanline {
            let factor = if pixel[3] == 0 { 0. } else { 2f32.powi(i32::from(pixel[3]) - 136) };
            for sample in &mut pixel[..3] {
                let linear = f32::from(*sample) * factor;
                let mapped = linear / (1. + linear);
                let srgb = if mapped <= 0.003_130_8 {
                    mapped * 12.92
                } else {
                    1.055 * mapped.powf(1. / 2.4) - 0.055
                };
                *sample = (srgb * 255.).round() as u8;
            }
            pixel[3] = 255;
        }
    }
    Some(DecodedImage { pixels, width, height, source_width: width, source_height: height, channels: 4 })
}

fn header(bytes: &[u8]) -> Option<(u32, u32, bool, bool, &[u8])> {
    let mut at = 0;
    let head = bytes.get(..bytes.len().min(MAX_HEADER))?;
    let mut next_line = || {
        let rest = head.get(at..)?;
        let end = rest.iter().position(|&b| b == b'\n')?;
        at += end + 1;
        let line = std::str::from_utf8(&rest[..end]).ok()?;
        Some(line.trim())
    };
    if !matches!(next_line()?, "#?RADIANCE" | "#?RGBE") {
        return None;
    }
    let mut rgbe = false;
    loop {
        let line = next_line()?;
        if line.is_empty() {
            break;
        }
        if let Some(format) = line.strip_prefix("FORMAT=") {
            if format != "32-bit_rle_rgbe" {
                return None;
            }
            rgbe = true;
        }
    }
    if !rgbe {
        return None;
    }
    let mut fields = next_line()?.split_ascii_whitespace();
    let y = fields.next()?;
    let height = fields.next()?.parse().ok()?;
    let x = fields.next()?;
    let width = fields.next()?.parse().ok()?;
    if !matches!(y, "-Y" | "+Y") || !matches!(x, "+X" | "-X") || fields.next().is_some() {
        return None;
    }
    Some((width, height, x == "-X", y == "+Y", bytes.get(at..)?))
}

fn scan<'a>(data: &'a [u8], row: &mut [[u8; 4]]) -> Option<&'a [u8]> {
    let (marker, mut rest) = data.split_first_chunk::<4>()?;
    if !(8..=32_767).contains(&row.len()) || marker[..2] != [2, 2] || marker[2] & 128 != 0 {
        return flat_scan(data, row);
    }
    if usize::from(u16::from_be_bytes([marker[2], marker[3]])) != row.len() {
        return None;
    }
    for channel in 0..4 {
        let mut remaining = &mut *row;
        while !remaining.is_empty() {
            let (&token, data) = rest.split_first()?;
            let repeat = token > 128;
            let count = usize::from(if repeat { token - 128 } else { token });
            if count == 0 {
                return None;
            }
            let (run, tail) = remaining.split_at_mut_checked(count)?;
            if repeat {
                let (&value, data) = data.split_first()?;
                for pixel in run {
                    pixel[channel] = value;
                }
                rest = data;
            } else {
                let (values, data) = data.split_at_checked(count)?;
                for (pixel, &value) in run.iter_mut().zip(values) {
                    pixel[channel] = value;
                }
                rest = data;
            }
            remaining = tail;
        }
    }
    Some(rest)
}

fn flat_scan<'a>(mut data: &'a [u8], mut row: &mut [[u8; 4]]) -> Option<&'a [u8]> {
    let mut previous = None;
    let mut shift = 0;
    while !row.is_empty() {
        let (pixel, rest) = data.split_first_chunk()?;
        data = rest;
        if let [1, 1, 1, count] = *pixel {
            if shift >= 24 {
                return None;
            }
            let len = usize::from(count) << shift;
            let (run, tail) = row.split_at_mut_checked(len)?;
            run.fill(previous?);
            row = tail;
            shift += 8;
        } else {
            let (first, tail) = row.split_first_mut()?;
            *first = *pixel;
            row = tail;
            previous = Some(*pixel);
            shift = 0;
        }
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_scanline_and_flat_rgbe() {
        let head = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 8\n";
        let payload = [2, 2, 0, 8, 136, 128, 136, 0, 136, 0, 136, 129];
        let bytes = [head.as_slice(), &payload].concat();
        let result = decode(&bytes).unwrap();
        assert_eq!((result.width, result.height), (8, 1));
        assert_eq!(result.pixels, [188, 0, 0, 255].repeat(8));
        assert!(decode(&bytes[..bytes.len() - 1]).is_none());

        let bytes = b"#?RGBE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n\0\x80\0\x81";
        assert_eq!(decode(bytes).unwrap().pixels, [0, 188, 0, 255]);
    }
}

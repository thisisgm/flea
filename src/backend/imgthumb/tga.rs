use super::{checked_pixel_len, dims_allowed, DecodedImage, TIER2_INPUT_BYTES};

pub(super) fn decode(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.len() > TIER2_INPUT_BYTES {
        return None;
    }
    let header = bytes.first_chunk::<18>()?;
    let (gray, rle) = match header[2] {
        2 => (false, false),
        3 => (true, false),
        10 => (false, true),
        11 => (true, true),
        _ => return None,
    };
    let depth = header[16];
    let flags = header[17];
    if header[1] != 0 || flags & 0xc0 != 0
        || !matches!((gray, depth), (true, 8 | 16) | (false, 16 | 24 | 32))
    {
        return None;
    }
    let width = u32::from(u16::from_le_bytes([header[12], header[13]]));
    let height = u32::from(u16::from_le_bytes([header[14], header[15]]));
    if !dims_allowed(width, height) {
        return None;
    }
    let size = checked_pixel_len(width, height, 4)?;
    let mut data = bytes.get(18 + usize::from(header[0])..)?;
    let step = usize::from(depth / 8);
    let alpha = flags & 15 != 0;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(size).ok()?;
    while pixels.len() < size {
        let (repeat, count) = if rle {
            let (&packet, rest) = data.split_first()?;
            data = rest;
            (packet & 128 != 0, usize::from(packet & 127) + 1)
        } else {
            (false, size / 4)
        };
        if count > (size - pixels.len()) / 4 {
            return None;
        }
        if repeat {
            let (sample, rest) = data.split_at_checked(step)?;
            let pixel = rgba(sample, gray, alpha)?;
            for _ in 0..count {
                pixels.extend_from_slice(&pixel);
            }
            data = rest;
        } else {
            let (samples, rest) = data.split_at_checked(count * step)?;
            for sample in samples.chunks_exact(step) {
                pixels.extend_from_slice(&rgba(sample, gray, alpha)?);
            }
            data = rest;
        }
    }
    let stride = width as usize * 4;
    if flags & 32 == 0 {
        let (top, bottom) = pixels.split_at_mut(height as usize / 2 * stride);
        for (top, bottom) in top.chunks_exact_mut(stride).zip(bottom.rchunks_exact_mut(stride)) {
            top.swap_with_slice(bottom);
        }
    }
    if flags & 16 != 0 {
        for row in pixels.chunks_exact_mut(stride) {
            row.as_chunks_mut::<4>().0.reverse();
        }
    }
    Some(DecodedImage { pixels, width, height, source_width: width, source_height: height, channels: 4 })
}

fn rgba(sample: &[u8], gray: bool, alpha: bool) -> Option<[u8; 4]> {
    Some(match (gray, sample) {
        (true, &[luma]) => [luma, luma, luma, 255],
        (true, &[luma, a]) => [luma, luma, luma, if alpha { a } else { 255 }],
        (false, &[lo, hi]) => {
            let value = u16::from_le_bytes([lo, hi]);
            let channel = |shift: u32| {
                let n = ((value >> shift) & 31) as u8;
                (n << 3) | (n >> 2)
            };
            [channel(10), channel(5), channel(0), if alpha && hi < 128 { 0 } else { 255 }]
        }
        (false, &[b, g, r]) => [r, g, b, 255],
        (false, &[b, g, r, a]) => [r, g, b, if alpha { a } else { 255 }],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_origin_true_color_and_rle_gray_with_alpha() {
        let mut head = [0; 18];
        head[2] = 2;
        head[12] = 1;
        head[14] = 2;
        head[16] = 24;
        let bytes = [&head[..], &[255, 0, 0, 0, 0, 255]].concat();
        assert_eq!(decode(&bytes).unwrap().pixels, [255, 0, 0, 255, 0, 0, 255, 255]);

        head[2] = 11;
        head[16] = 16;
        head[17] = 32 | 8;
        let bytes = [&head[..], &[129, 100, 50]].concat();
        assert_eq!(decode(&bytes).unwrap().pixels, [100, 100, 100, 50].repeat(2));
        let bad = [&head[..], &[130, 100, 50]].concat();
        assert!(decode(&bad).is_none());
    }
}

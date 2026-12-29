use super::*;

fn kernels() -> Vec<Kernel> {
    let mut kernels = vec![Kernel::Scalar];
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("sse2") {
            kernels.push(Kernel::Sse2);
        }
        if is_x86_feature_detected!("ssse3") {
            kernels.push(Kernel::Ssse3);
        }
        if is_x86_feature_detected!("avx2") {
            kernels.push(Kernel::Avx2);
        }
    }
    #[cfg(target_arch = "aarch64")]
    kernels.push(Kernel::Neon);
    kernels
}

const WIDTHS: [usize; 17] = [
    0, 1, 3, 7, 15, 16, 17, 31, 32, 33, 63, 64, 65, 255, 256, 257, 1920,
];

#[test]
fn channel_conversions_match_scalar_with_unaligned_buffers_and_tails() {
    for pixels in WIDTHS.into_iter().flat_map(|w| [w, w * 3, w * 17]) {
        for n in 0..4 {
            let source: Vec<_> = (0..pixels * 4 + n + 1)
                .map(|i| ((i * 29) ^ (i >> 4)) as u8)
                .collect();
            let rgb = &source[1..1 + pixels * 3 + n.min(2)];
            let mut expected_rgb = source[..1 + rgb.len()].to_vec();
            let mut expected_rgba = source.clone();
            swizzle_scalar::<3>(&mut expected_rgb[1..]);
            swizzle_scalar::<4>(&mut expected_rgba[1..]);
            let expected: Vec<u8> = rgb
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|px| [px[2], px[1], px[0], 255])
                .collect();
            for kernel in kernels() {
                let mut got_rgb = source[..1 + rgb.len()].to_vec();
                kernel.swizzle_rgb(&mut got_rgb[1..]);
                assert_eq!(got_rgb, expected_rgb);
                let mut got_rgba = source.clone();
                kernel.swizzle_rgba(&mut got_rgba[1..]);
                assert_eq!(got_rgba, expected_rgba);
                let mut expanded = vec![[MaybeUninit::new(0); 4]; pixels + 2];
                kernel.expand(rgb, &mut expanded[1..pixels + 1]);
                // SAFETY: Every byte was initialized, and kernels write the same initialized type.
                let expanded = unsafe {
                    std::slice::from_raw_parts(expanded.as_ptr().cast::<u8>(), (pixels + 2) * 4)
                };
                assert_eq!(&expanded[4..4 + expected.len()], expected);
                assert_eq!(&expanded[..4], [0; 4]);
                assert_eq!(&expanded[expanded.len() - 4..], [0; 4]);
            }
            let mut appended = vec![7; 13];
            append_rgb_as_bgra(rgb, &mut appended);
            assert_eq!(&appended[..13], [7; 13]);
            assert_eq!(&appended[13..], expected);
            assert_eq!(rgb_to_bgra(rgb), expected);
        }
    }
}

#[test]
fn alpha_scan_checks_each_lane_and_ignores_trailing_bytes() {
    for width in WIDTHS {
        let mut source = [0, 17, 238, 255].repeat(width);
        source.extend_from_slice(&[0, 1, 2]);
        for kernel in kernels() {
            assert!(!kernel.has_transparency(&source));
            for pixel in 0..width {
                source[pixel * 4 + 3] = if pixel % 2 == 0 { 0 } else { 254 };
                assert!(
                    kernel.has_transparency(&source),
                    "width={width}, pixel={pixel}"
                );
                source[pixel * 4 + 3] = 255;
            }
        }
    }
}

#[test]
fn fade_matches_scalar_at_all_byte_values_and_rounding_boundaries() {
    let mut factors = vec![
        f32::NEG_INFINITY,
        -1.,
        0.,
        0.18,
        0.33,
        0.5,
        1.,
        42.,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
    ];
    factors.extend((1..=255).flat_map(|a| {
        [0.5, 15.5, 254.5].into_iter().flat_map(move |mid| {
            let factor = mid / f32::from(a as u8);
            [factor.next_down(), factor, factor.next_up()]
        })
    }));
    let source: Vec<_> = (0..=255)
        .flat_map(|a| [254, 1, 2, a])
        .chain([4, 5, 6])
        .collect();
    for kernel in kernels() {
        for &factor in &factors {
            let mut expected = source.clone();
            fade_scalar(&mut expected, factor);
            let mut actual = source.clone();
            kernel.fade(&mut actual, factor);
            assert_eq!(actual, expected, "factor={factor}");
        }
    }
}

use super::*;

// For 5 -> 3, each axis has rational weights [3/5, 2/5], [1/5, 3/5, 1/5], [2/5, 3/5].
// Denominator 25 is odd, so exact RGB and alpha averages never land on a .5 rounding tie.
#[test]
fn downscale_rgb_fractional_5x5_to_3x3_matches_exact_area_average() {
    let spans = build_spans(5, 3);
    assert_eq!(
        spans.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>(),
        [(0, 2), (1, 4), (3, 5)]
    );

    let mut src = Vec::with_capacity(5 * 5 * 3);
    for y in 0..5u8 {
        for x in 0..5u8 {
            let r = 10 + x * 47 + y * 13;
            let g = 240 - x * 11 - y * 43;
            let b = 19 + ((x * 3 + y * 5) % 13) * 17 + y * 7;
            src.extend_from_slice(&[r, g, b]);
        }
    }

    let out = downscale(src, 5, 5, 3, 3, 3).expect("5x5 -> 3x3 rgb downscale");
    let expected: [[u8; 3]; 9] = [
        [34, 218, 76],
        [109, 201, 140],
        [184, 183, 151],
        [55, 150, 126],
        [130, 132, 119],
        [205, 114, 139],
        [76, 81, 150],
        [151, 63, 125],
        [226, 46, 127],
    ];
    assert_eq!(out.as_chunks::<3>().0, &expected);
}

#[test]
fn downscale_rgba_fractional_5x5_to_3x3_matches_exact_premultiplied_area_average() {
    let alphas: [[u8; 5]; 5] = [
        [0, 37, 89, 149, 211],
        [23, 71, 131, 193, 241],
        [53, 107, 167, 227, 17],
        [79, 139, 199, 251, 43],
        [113, 173, 233, 61, 181],
    ];

    let mut src = Vec::with_capacity(5 * 5 * 4);
    for (y, row_alphas) in alphas.iter().enumerate() {
        for (x, &a) in row_alphas.iter().enumerate() {
            let (r, g, b) = if (x, y) == (0, 0) {
                // Transparent pixel with bright RGB must not bleed into neighbor color channels.
                (250, 12, 240)
            } else {
                let (xu, yu) = (x as u8, y as u8);
                (
                    15 + xu * 41 + yu * 19,
                    235 - xu * 17 - yu * 37,
                    25 + ((xu * 7 + yu * 2) % 11) * 19 + xu * 5,
                )
            };
            src.extend_from_slice(&[r, g, b, a]);
        }
    }

    let out = downscale(src, 5, 5, 3, 3, 4).expect("5x5 -> 3x3 rgba downscale");
    let expected: [[u8; 4]; 9] = [
        [60, 197, 158, 26],
        [115, 179, 130, 107],
        [174, 156, 167, 200],
        [80, 145, 82, 74],
        [142, 122, 138, 166],
        [186, 110, 126, 130],
        [106, 91, 128, 123],
        [164, 69, 103, 191],
        [230, 40, 117, 130],
    ];
    assert_eq!(out.as_chunks::<4>().0, &expected);

    // Fully transparent source pixels with non-zero RGB must zero-fill output without NaN.
    let transparent = [240u8, 180, 90, 0].repeat(5 * 5);
    let cleared = downscale(transparent, 5, 5, 3, 3, 4).expect("transparent rgba downscale");
    assert_eq!(cleared, vec![0u8; 3 * 3 * 4]);
}

#[test]
fn downscale_kernels_preserve_area_weights_and_alpha_exactly() {
    let widths = [
        1, 3, 7, 15, 16, 17, 31, 32, 33, 63, 64, 65, 255, 256, 257, 1920,
    ];
    for sw in widths {
        for sh in [1, 3, 7, 16, 17] {
            for tw in [1, (sw / 3).max(1), (sw / 17).max(1), sw] {
                for th in [1, (sh / 3).max(1), sh] {
                    let cases = [(3, 0), (4, 0), (4, 1), (4, 2)];
                    for (channels, alpha) in cases {
                        let mut state = 17u32;
                        let src: Vec<_> = (0..sw * sh * channels)
                            .map(|i| {
                                state ^= state << 13;
                                state ^= state >> 17;
                                state ^= state << 5;
                                if channels == 4 && i % 4 == 3 && alpha != 0 {
                                    if alpha == 1 {
                                        255
                                    } else {
                                        0
                                    }
                                } else {
                                    (state >> 24) as u8
                                }
                            })
                            .collect();
                        let resize = if channels == 3 {
                            downscale_rgb
                        } else {
                            downscale_rgba
                        };
                        let expected = resize(&src, sw, sh, tw, th, Kernel::Scalar).unwrap();
                        for kernel in Kernel::available() {
                            let actual = resize(&src, sw, sh, tw, th, kernel).unwrap();
                            let difference = actual.iter().zip(&expected).position(|(a, b)| a != b);
                            assert_eq!(
                                difference, None,
                                "{kernel:?} {channels} {alpha}: {sw}x{sh} -> {tw}x{th}"
                            );
                            assert_eq!(actual.len(), expected.len());
                        }
                    }
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn rgb_area_span_widths_match_scalar_on_avx2() {
    if !is_x86_feature_detected!("avx2") {
        return;
    }

    // Cover short spans, mixed five- and six-pixel spans, and spans at least six pixels wide.
    for (sw, sh) in [
        (500, 375),
        (1050, 700),
        (1080, 1080),
        (1250, 703),
        (1366, 768),
    ] {
        let (tw, th) = fit_box(sw, sh, 256);
        let src: Vec<_> = (0..sw * sh * 3)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        let expected = downscale_rgb(&src, sw, sh, tw, th, Kernel::Scalar).unwrap();
        let actual = downscale_rgb(&src, sw, sh, tw, th, Kernel::Avx2).unwrap();
        assert_eq!(actual, expected, "{sw}x{sh} -> {tw}x{th}");
    }
}

#[test]
fn rgba_area_sums_cross_the_32_bit_lane_limit() {
    for width in [
        MAX_FULL_RGBA_SUM - 1,
        MAX_FULL_RGBA_SUM,
        MAX_FULL_RGBA_SUM + 1,
        MAX_FULL_RGBA_SUM + 9,
    ] {
        let source = [255, 253, 251, 255].repeat(width as usize);
        let expected = downscale_rgba(&source, width, 1, 1, 1, Kernel::Scalar).unwrap();
        for kernel in Kernel::available() {
            assert_eq!(
                downscale_rgba(&source, width, 1, 1, 1, kernel).unwrap(),
                expected
            );
        }
    }
}

const MAX_FULL_RGBA_SUM: u32 = u32::MAX / (255 * 255) + 2;

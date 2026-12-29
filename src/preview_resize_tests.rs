//! The streamed reduction is image's Catmull-Rom byte for byte; only fused math may round one code value away.
use super::{reduce, reduce_with, reduce_with_alpha, Kernel};
use image::{imageops, Rgba, RgbaImage};

fn noise(w: u32, h: u32, seed: u32) -> RgbaImage {
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    RgbaImage::from_fn(w, h, |_, _| {
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        };
        Rgba([next(), next(), next(), next()])
    })
}

const SIZES: [((u32, u32), (u32, u32)); 7] = [
    ((97, 61), (13, 9)),
    ((640, 427), (256, 171)),
    ((600, 400), (410, 273)),
    ((300, 200), (300, 37)),
    ((300, 200), (41, 200)),
    ((1201, 799), (902, 601)),
    ((50, 50), (49, 1)),
];

#[test]
fn preview_quality_reduce_matches_image_catmull_rom() {
    for (index, (source, target)) in SIZES.into_iter().enumerate() {
        let image = noise(source.0, source.1, index as u32 + 1);
        let want = imageops::resize(&image, target.0, target.1, imageops::FilterType::CatmullRom);
        let got = reduce::<4>(image.as_raw(), source, target, [0, 1, 2, 3]);
        assert_matches(detected(), &got, want.as_raw(), (source, target));
    }
}

#[test]
fn preview_quality_reduce_reads_opaque_rgb_and_grey_as_their_rgba_copy() {
    for (index, (source, target)) in SIZES.into_iter().enumerate() {
        let rgba = noise(source.0, source.1, index as u32 + 11);
        let rgb = image::DynamicImage::ImageRgba8(rgba).into_rgb8();
        let want = imageops::resize(
            &image::DynamicImage::ImageRgb8(rgb.clone()).into_rgba8(),
            target.0,
            target.1,
            imageops::FilterType::CatmullRom,
        );
        let got = reduce::<3>(rgb.as_raw(), source, target, [2, 1, 0, 3]);
        let bgra: Vec<u8> = want
            .pixels()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        assert_matches(detected(), &got, &bgra, (source, target));
        let grey = image::DynamicImage::ImageRgb8(rgb).into_luma8();
        let want = imageops::resize(
            &image::DynamicImage::ImageLuma8(grey.clone()).into_rgba8(),
            target.0,
            target.1,
            imageops::FilterType::CatmullRom,
        );
        let got = reduce::<1>(grey.as_raw(), source, target, [0, 1, 2, 3]);
        assert_matches(detected(), &got, want.as_raw(), (source, target));
        assert!(got.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
    }
}

#[test]
fn preview_quality_reduce_bands_sum_every_row_as_one_pass() {
    for (index, (source, target)) in SIZES.into_iter().enumerate() {
        let image = noise(source.0, source.1, index as u32 + 21);
        let rgb = image::DynamicImage::ImageRgba8(image.clone()).into_rgb8();
        let want = imageops::resize(&image, target.0, target.1, imageops::FilterType::CatmullRom);
        let order = [0, 1, 2, 3];
        for (name, kernel) in Kernel::available() {
            let four =
                |bands| reduce_with::<4>(image.as_raw(), source, target, order, bands, kernel);
            let three =
                |bands| reduce_with::<3>(rgb.as_raw(), source, target, order, bands, kernel);
            let (whole, opaque) = (four(1), three(1));
            assert_matches(name, &whole, want.as_raw(), (source, target));
            // A band split changes no arithmetic, so even the fused kernel repeats its own bytes.
            for bands in 2..=5 {
                assert!(
                    four(bands) == whole && three(bands) == opaque,
                    "{name} {bands} bands: {source:?} to {target:?}"
                );
            }
        }
    }
}

fn tolerance(kernel: &str) -> u8 {
    u8::from(kernel == "avx2-fma")
}

// The kernel `reduce` picks on this machine, the last one it can run.
fn detected() -> &'static str {
    Kernel::available().pop().unwrap().0
}

fn assert_matches(kernel: &str, got: &[u8], expected: &[u8], sizes: ((u32, u32), (u32, u32))) {
    assert_eq!(got.len(), expected.len());
    let error = got.iter().zip(expected).map(|(a, b)| a.abs_diff(*b)).max();
    assert!(
        error.unwrap_or(0) <= tolerance(kernel),
        "{kernel} {sizes:?}: {error:?}"
    );
}

fn assert_kernels<const N: usize>(
    source: &[u8],
    size: (u32, u32),
    target: (u32, u32),
    order: [usize; 4],
) {
    let expanded = RgbaImage::from_fn(size.0, size.1, |x, y| {
        let start = (y as usize * size.0 as usize + x as usize) * N;
        let pixel = &source[start..start + N];
        Rgba(match N {
            1 => [pixel[0], pixel[0], pixel[0], 255],
            3 => [pixel[0], pixel[1], pixel[2], 255],
            _ => [pixel[0], pixel[1], pixel[2], pixel[3]],
        })
    });
    let mut expected = imageops::resize(
        &expanded,
        target.0,
        target.1,
        imageops::FilterType::CatmullRom,
    );
    for pixel in expected.pixels_mut() {
        let mut placed = [0; 4];
        for (index, value) in order.into_iter().zip(pixel.0) {
            placed[index] = value;
        }
        pixel.0 = placed;
    }
    for (name, kernel) in super::Kernel::available() {
        let actual = super::reduce_with::<N>(source, size, target, order, 3, kernel);
        let max_error = actual
            .iter()
            .zip(expected.as_raw())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert_eq!(actual.len(), expected.as_raw().len());
        assert!(
            max_error <= tolerance(name),
            "{name} N={N} {size:?} to {target:?}: {max_error}"
        );
    }
}

#[test]
fn resize_kernels_match_catmull_rom_for_seeded_strides_and_edges() {
    let fixed = [
        ((1, 1), (1, 1)),
        ((2, 2), (1, 1)),
        ((3, 7), (2, 5)),
        ((5, 17), (1, 11)),
        ((11, 9), (7, 4)),
        ((1025, 5), (3, 2)),
        ((7, 1011), (5, 2)),
        ((801, 33), (171, 7)),
    ];
    let seeded = (1..=200).map(|seed| {
        let size = (1 + (seed * 17) % 123, 1 + (seed * 47) % 89);
        let target = (1 + (seed * 79) % size.0, 1 + (seed * 53) % size.1);
        (size, target)
    });
    for (seed, (size, target)) in fixed.into_iter().chain(seeded).enumerate() {
        let rgba = noise(size.0, size.1, seed as u32);
        let rgb: Vec<_> = rgba.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
        let gray: Vec<_> = rgba.pixels().map(|p| p[0]).collect();
        assert_kernels::<1>(&gray, size, target, [0, 1, 2, 3]);
        assert_kernels::<3>(&rgb, size, target, [2, 1, 0, 3]);
        assert_kernels::<4>(rgba.as_raw(), size, target, [0, 1, 2, 3]);
        assert_kernels::<4>(rgba.as_raw(), size, target, [2, 1, 0, 3]);
    }
}

#[test]
fn resize_kernels_handle_empty_targets_and_half_ties() {
    for (_, kernel) in super::Kernel::available() {
        assert!(super::reduce_with::<3>(&[], (0, 7), (0, 4), [2, 1, 0, 3], 0, kernel).is_empty());
        assert!(
            super::reduce_with::<4>(&[0; 12], (3, 1), (3, 0), [0, 1, 2, 3], 4, kernel).is_empty()
        );
    }
    assert_kernels::<4>(
        &[0, 1, 253, 255, 1, 2, 254, 254],
        (2, 1),
        (1, 1),
        [0, 1, 2, 3],
    );

    // A single unit-weight tap feeds each rounding boundary directly to the kernel.
    let columns = super::taps(1, 1);
    let cases = [
        (
            [
                0.5_f32.next_down(),
                1.5_f32.next_down(),
                254.5_f32.next_down(),
                -1.5,
            ],
            [0, 1, 254, 0],
        ),
        ([0.5, 1.5, 254.5, 256.5], [1, 2, 255, 255]),
    ];
    for (sums, expected) in cases {
        let scalar = sums.map(super::byte);
        assert_eq!(scalar, expected, "byte({sums:?})");
        for (name, kernel) in super::Kernel::available() {
            let mut actual = [0; 4];
            kernel.horizontal::<4, false>(&sums, &columns, &mut actual, [0, 1, 2, 3], None);
            assert_eq!(actual, scalar, "{name} {sums:?}");
        }
    }
}

#[test]
fn alpha_reduction_keeps_straight_colour_in_every_kernel() {
    let source = [255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0];
    for (name, kernel) in Kernel::available() {
        let actual = reduce_with_alpha::<4, true>(&source, (4, 1), (3, 1), [2, 1, 0, 3], 1, kernel);
        assert_eq!(&actual[..4], &[0, 0, 255, 177], "{name}");
    }
}

#[test]
fn straight_grid_marks_match_the_previous_catmull_rom_bytes() {
    let widths = [
        1, 3, 7, 15, 16, 17, 31, 32, 33, 63, 64, 65, 255, 256, 257, 1920,
    ];
    for sw in widths {
        for sh in [1, 3, 17, 33] {
            for seed in 0..3 {
                let mut src = noise(sw, sh, seed);
                if seed != 0 {
                    for p in src.pixels_mut() {
                        p.0[3] = if seed == 1 { 255 } else { 0 };
                    }
                }
                for tw in [1, (sw / 3).max(1), sw.saturating_sub(1).max(1)] {
                    let th = (sh / 2).max(1);
                    let expected = imageops::resize(&src, tw, th, imageops::FilterType::CatmullRom);
                    let actual = super::reduce_exact(src.as_raw(), (sw, sh), (tw, th));
                    assert_eq!(
                        actual,
                        *expected.as_raw(),
                        "{sw}x{sh} to {tw}x{th}, seed={seed}"
                    );
                    for (name, kernel) in Kernel::available() {
                        let got = reduce_with::<4>(
                            src.as_raw(),
                            (sw, sh),
                            (tw, th),
                            [0, 1, 2, 3],
                            1,
                            kernel,
                        );
                        assert_matches(name, &got, expected.as_raw(), ((sw, sh), (tw, th)));
                    }
                }
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[test]
fn straight_alpha_resize_matches_scalar_across_tails_and_fractional_taps() {
    let widths = [
        1, 3, 7, 15, 16, 17, 31, 32, 33, 63, 64, 65, 255, 256, 257, 1920,
    ];
    for sw in widths {
        for sh in [3, 7, 17] {
            let src = noise(sw, sh, sw * 31 + sh);
            let size = (sw, sh);
            let targets = [(1, 1), ((sw / 3).max(1), sh - 1), (sw, sh - 2)];
            let order = [2, 1, 0, 3];
            let kernels = Kernel::available();
            for target in targets {
                let expected = reduce_with_alpha::<4, true>(
                    src.as_raw(),
                    size,
                    target,
                    order,
                    1,
                    kernels[0].1,
                );
                for &(name, kernel) in &kernels[1..] {
                    let actual =
                        reduce_with_alpha::<4, true>(src.as_raw(), size, target, order, 1, kernel);
                    assert_matches(name, &actual, &expected, (size, target));
                }
            }
        }
    }
}

//! Catmull-Rom reduction with image's own weights and summation order, streamed so no source-sized float copy exists.
use std::sync::Mutex;

#[path = "preview_resize_simd.rs"]
mod simd;

use simd::Kernel;

struct Tap {
    first: usize,
    start: usize,
    end: usize,
}

struct Axis {
    taps: Vec<Tap>,
    weights: Vec<f32>,
    bounded_weights: bool,
}

const OPAQUE_ALPHA_MAX_TAPS: usize = 256;
const OPAQUE_ALPHA_MAX_WEIGHT_SUM: f32 = 2.;

impl Axis {
    fn weights(&self, tap: &Tap) -> &[f32] {
        &self.weights[tap.start..tap.end]
    }
}

fn catmull_rom(x: f32) -> f32 {
    let a = x.abs();
    let k = if a < 1.0 {
        9.0 * a.powi(3) - 15.0 * a.powi(2) + 6.0
    } else if a < 2.0 {
        -3.0 * a.powi(3) + 15.0 * a.powi(2) - 24.0 * a + 12.0
    } else {
        0.0
    };
    k / 6.0
}

fn taps(source: u32, target: u32) -> Axis {
    let ratio = source as f32 / target as f32;
    let sratio = if ratio < 1.0 { 1.0 } else { ratio };
    let support = 2.0 * sratio;
    let mut axis = Axis {
        taps: Vec::with_capacity(target as usize),
        weights: Vec::new(),
        bounded_weights: true,
    };
    for out in 0..target {
        let centre = (out as f32 + 0.5) * ratio;
        let left = ((centre - support).floor() as i64).clamp(0, i64::from(source) - 1);
        let right = ((centre + support).ceil() as i64).clamp(left + 1, i64::from(source));
        let centre = centre - 0.5;
        let start = axis.weights.len();
        axis.weights
            .extend((left..right).map(|i| catmull_rom((i as f32 - centre) / sratio)));
        let weights = &mut axis.weights[start..];
        let sum: f32 = weights.iter().sum();
        for w in &mut *weights {
            *w /= sum;
        }
        axis.bounded_weights &= weights.len() <= OPAQUE_ALPHA_MAX_TAPS
            && weights.iter().map(|w| w.abs()).sum::<f32>() <= OPAQUE_ALPHA_MAX_WEIGHT_SUM;
        axis.taps.push(Tap {
            first: left as usize,
            start,
            end: axis.weights.len(),
        });
    }
    axis
}

/// Reduces `N`-channel rows to four-channel `target` rows, lane `c` written to byte `order[c]` of each pixel. One and three channel sources read as opaque grey or RGB; four channels pass through unchanged.
pub fn reduce<const N: usize>(
    source: &[u8],
    size: (u32, u32),
    target: (u32, u32),
    order: [usize; 4],
) -> Vec<u8> {
    reduce_opaque(N, source, size, target, order)
}

/// Reduces four independent channels in their existing order with image's Catmull-Rom rounding.
#[inline(never)]
pub fn reduce_exact(source: &[u8], size: (u32, u32), target: (u32, u32)) -> Vec<u8> {
    reduce_with::<4>(
        source,
        size,
        target,
        [0, 1, 2, 3],
        bands(size),
        Kernel::detect_exact(),
    )
}

/// Filters straight RGBA in premultiplied space and restores straight color before quantizing.
#[inline(never)]
pub fn reduce_alpha(
    source: &[u8],
    size: (u32, u32),
    target: (u32, u32),
    order: [usize; 4],
) -> Vec<u8> {
    reduce_with_alpha::<4, true>(source, size, target, order, bands(size), Kernel::detect())
}

// Keep the monomorphic kernels in this crate's speed-optimized code generation unit.
#[inline(never)]
fn reduce_opaque(
    channels: usize,
    source: &[u8],
    size: (u32, u32),
    target: (u32, u32),
    order: [usize; 4],
) -> Vec<u8> {
    let bands = bands(size);
    match channels {
        1 => reduce_in::<1>(source, size, target, order, bands),
        3 => reduce_in::<3>(source, size, target, order, bands),
        4 => reduce_in::<4>(source, size, target, order, bands),
        _ => panic!("unsupported channel count: {channels}"),
    }
}

fn bands(size: (u32, u32)) -> usize {
    let large = u64::from(size.0) * u64::from(size.1) >= BAND_SOURCE_PIXELS;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    if large {
        threads.min(BANDS)
    } else {
        1
    }
}

const BANDS: usize = 4;
// Bands only pay for their threads on a source of at least this many pixels.
const BAND_SOURCE_PIXELS: u64 = 1_000_000;
// Default 2 MiB stacks raised a photo's decode peak by about 1 MiB under always-on huge pages; this size matched one band's peak.
const BAND_STACK: usize = 256 * 1024;

pub(crate) fn reduce_in<const N: usize>(
    source: &[u8],
    size: (u32, u32),
    target: (u32, u32),
    order: [usize; 4],
    bands: usize,
) -> Vec<u8> {
    reduce_with::<N>(source, size, target, order, bands, Kernel::detect())
}

fn reduce_with<const N: usize>(
    source: &[u8],
    size: (u32, u32),
    target: (u32, u32),
    order: [usize; 4],
    bands: usize,
    kernel: Kernel,
) -> Vec<u8> {
    reduce_with_alpha::<N, false>(source, size, target, order, bands, kernel)
}

fn reduce_with_alpha<const N: usize, const ALPHA: bool>(
    source: &[u8],
    (sw, sh): (u32, u32),
    (tw, th): (u32, u32),
    order: [usize; 4],
    bands: usize,
    kernel: Kernel,
) -> Vec<u8> {
    assert!(N == 1 || N == 3 || N == 4);
    assert!(source.len() >= sw as usize * N * sh as usize && tw <= sw && th <= sh);
    if tw == 0 || th == 0 {
        return Vec::new();
    }
    let resize = Resize {
        source,
        stride: sw as usize * N,
        rows: taps(sh, th),
        columns: taps(sw, tw),
        order,
        kernel,
    };
    let mut out = vec![0u8; tw as usize * th as usize * 4];
    let line = tw as usize * 4;
    let per = (th as usize).div_ceil(bands.max(1));
    let slots: Vec<Mutex<&mut [u8]>> = out.chunks_mut(per * line).map(Mutex::new).collect();
    let (resize, slots) = (&resize, &slots);
    // A band thread panicking poisons nothing that is read again: the scope re-raises its panic.
    let run = move |index: usize| {
        if let Ok(mut chunk) = slots[index].lock() {
            resize.band::<N, ALPHA>(index * per, &mut chunk);
        }
    };
    std::thread::scope(|scope| {
        for index in 1..slots.len() {
            let started = std::thread::Builder::new()
                .stack_size(BAND_STACK)
                .spawn_scoped(scope, move || run(index));
            // A band whose thread cannot start is summed here instead.
            if started.is_err() {
                run(index);
            }
        }
        if !slots.is_empty() {
            run(0);
        }
    });
    out
}

struct Resize<'a> {
    source: &'a [u8],
    stride: usize,
    rows: Axis,
    columns: Axis,
    order: [usize; 4],
    kernel: Kernel,
}

impl Resize<'_> {
    fn band<const N: usize, const ALPHA: bool>(&self, top: usize, out: &mut [u8]) {
        // RGB's last SIMD load may read a fourth lane, which is overwritten before storing.
        let mut sums = vec![0.; self.stride + usize::from(N == 3)];
        let columns = &self.columns;
        for (line, tap) in out
            .chunks_exact_mut(columns.taps.len() * 4)
            .zip(&self.rows.taps[top..])
        {
            let weights = self.rows.weights(tap);
            let start = tap.first * self.stride;
            let source = &self.source[start..start + weights.len() * self.stride];
            self.kernel
                .vertical::<ALPHA>(source, weights, &mut sums[..self.stride]);

            // Bounded taps keep the accumulated opaque alpha within 0.5 of 255.
            let alpha = (N != 4 && !(self.rows.bounded_weights && columns.bounded_weights))
                .then(|| weights.iter().fold(0., |sum, w| sum + 255. * w));
            self.kernel
                .horizontal::<N, ALPHA>(&sums, columns, line, self.order, alpha);
        }
    }
}

fn byte(value: f32) -> u8 {
    value.clamp(0., 255.).round() as u8
}

fn opaque_byte(alpha: Option<f32>, weights: &[f32]) -> u8 {
    alpha.map_or(255, |alpha| {
        byte(weights.iter().fold(0., |sum, w| sum + alpha * w))
    })
}

#[cfg(test)]
#[path = "preview_resize_tests.rs"]
mod tests;

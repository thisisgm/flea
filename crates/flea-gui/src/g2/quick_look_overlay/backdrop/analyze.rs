//! Theme-independent profiling of decoded straight BGRA pixels.
use gpui::RenderImage;
use std::sync::LazyLock;

pub(super) const HIST_BINS: usize = 64;
const MAX_SAMPLE_PIXELS: usize = 1_048_576;
const ALPHA_FG_MIN: u8 = 32;
const ALPHA_WATERMARK_MIN: u8 = 8;
const ALPHA_OPAQUE_MIN: u8 = 245;
const OPAQUE_DEFICIT_MAX: f32 = 0.015;
const FRAMED_DEFICIT_MAX: f32 = 0.25;
const FRAMED_SOLIDITY_MIN: f32 = 0.93;
const FRAMED_INTERIOR_OPAQUE_MIN: f32 = 0.97;

static GAMMA: LazyLock<[f32; 256]> =
    LazyLock::new(|| std::array::from_fn(|c| (c as f32 / 255.).powf(2.4)));

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct ContentProfile {
    pub(super) opaque: bool,
    pub(super) framed_rect: bool,
    pub(super) empty_fg: bool,
    pub(super) hist: [f32; HIST_BINS],
}

impl ContentProfile {
    fn opaque() -> Self {
        Self {
            opaque: true,
            framed_rect: false,
            empty_fg: false,
            hist: [0.; HIST_BINS],
        }
    }
}

pub(in super::super) fn analyze(image: &RenderImage) -> ContentProfile {
    let frame = |index| {
        image
            .as_bytes(index)
            .map_or_else(ContentProfile::opaque, |bytes| {
                let size = image.size(index);
                analyze_bgra(bytes, (size.width.0 as u32, size.height.0 as u32))
            })
    };
    let first = frame(0);
    let count = image.frame_count();
    if !first.empty_fg || count <= 1 {
        return first;
    }
    let middle = frame(count / 2);
    if !middle.empty_fg || count / 2 == count - 1 {
        return middle;
    }
    frame(count - 1)
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn stride(pixels: usize, width: usize) -> usize {
    let mut step = pixels.div_ceil(MAX_SAMPLE_PIXELS) | 1;
    // Coprime with the row width, so a column moves through different block positions.
    while gcd(step, width) != 1 {
        step += 2;
    }
    step
}

fn samples(pixels: &[[u8; 4]], step: usize) -> impl Iterator<Item = (usize, &[u8; 4])> {
    let (dense, sparse) = pixels.split_at(if step == 1 { pixels.len() } else { 0 });
    // SplitMix64 breaks the short repeating phase while keeping one sample per block.
    dense
        .iter()
        .enumerate()
        .chain(sparse.chunks(step).enumerate().map(move |(block, pixels)| {
            let hash = (block as u64).wrapping_add(0x9e3779b97f4a7c15);
            let hash = (hash ^ (hash >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            let hash = (hash ^ (hash >> 27)).wrapping_mul(0x94d049bb133111eb);
            let hash = hash ^ (hash >> 31);
            let offset = ((hash % step as u64) as usize).min(pixels.len() - 1);
            (block * step + offset, &pixels[offset])
        }))
}

pub(super) fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126729 * r + 0.7151522 * g + 0.072175 * b
}

pub(super) fn analyze_bgra(bytes: &[u8], (width, height): (u32, u32)) -> ContentProfile {
    let (w, h) = (width as usize, height as usize);
    let (pixels, remainder) = bytes.as_chunks::<4>();
    let n = pixels.len();
    if n == 0 || !remainder.is_empty() || w.checked_mul(h) != Some(n) {
        return ContentProfile::opaque();
    }
    let deficit: u64 = pixels.iter().map(|p| u64::from(255 - p[3])).sum();
    let mean_deficit = deficit as f32 / (255. * n as f32);
    if mean_deficit < OPAQUE_DEFICIT_MAX {
        return ContentProfile::opaque();
    }

    let step = stride(n, w);
    let mut hist = [0.; HIST_BINS];
    let mut fallback = [0.; HIST_BINS];
    let mut geometry = Geometry::new(w, h);
    let gamma = &*GAMMA;
    for (i, &[b, g, r, a]) in samples(pixels, step) {
        if mean_deficit < FRAMED_DEFICIT_MAX {
            geometry.sample(i, a);
        }
        if a < ALPHA_WATERMARK_MIN {
            continue;
        }
        let y = luminance([gamma[r as usize], gamma[g as usize], gamma[b as usize]]);
        let bin = ((y.sqrt() * HIST_BINS as f32) as usize).min(HIST_BINS - 1);
        let alpha = f32::from(a) / 255.;
        let bins = if a >= ALPHA_FG_MIN {
            &mut hist
        } else {
            &mut fallback
        };
        bins[bin] += alpha * alpha;
    }

    let mut weight = hist.iter().sum::<f32>();
    if weight == 0. {
        hist = fallback;
        weight = hist.iter().sum();
    }
    if weight > 0. {
        hist.iter_mut().for_each(|bin| *bin /= weight);
    }
    ContentProfile {
        opaque: false,
        framed_rect: geometry.is_framed(step),
        empty_fg: weight == 0.,
        hist,
    }
}

struct Geometry {
    w: usize,
    h: usize,
    min: (usize, usize),
    max: (usize, usize),
    opaque: usize,
    interior: usize,
    interior_opaque: usize,
}

impl Geometry {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            min: (w, h),
            max: (0, 0),
            opaque: 0,
            interior: 0,
            interior_opaque: 0,
        }
    }

    fn sample(&mut self, index: usize, alpha: u8) {
        let (x, y) = (index % self.w, index / self.w);
        let opaque = alpha >= ALPHA_OPAQUE_MIN;
        if (self.w * 2..self.w * 8).contains(&(x * 10))
            && (self.h * 2..self.h * 8).contains(&(y * 10))
        {
            self.interior += 1;
            self.interior_opaque += usize::from(opaque);
        }
        if opaque {
            self.opaque += 1;
            self.min = (self.min.0.min(x), self.min.1.min(y));
            self.max = (self.max.0.max(x), self.max.1.max(y));
        }
    }

    fn is_framed(&self, step: usize) -> bool {
        if self.opaque == 0 || self.interior == 0 {
            return false;
        }
        let area = (self.max.0 - self.min.0 + 1) as f64 * (self.max.1 - self.min.1 + 1) as f64;
        let sampled_area = (area / step as f64).max(1.);
        self.opaque as f64 / sampled_area >= f64::from(FRAMED_SOLIDITY_MIN)
            && self.interior_opaque as f32 / self.interior as f32 >= FRAMED_INTERIOR_OPAQUE_MIN
    }
}

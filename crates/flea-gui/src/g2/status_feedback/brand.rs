//! The nine-band brand spiral of packaging/com.thisisgm.flea-logo.svg, independent of the Omi loading animation.
const SPIRAL: [(f32, f32); 10] = [
    (20., 20.),
    (4., 20.),
    (4., 4.),
    (20., 4.),
    (20., 16.),
    (8., 16.),
    (8., 8.),
    (16., 8.),
    (16., 12.),
    (12., 12.),
];
/// Distance along the centreline to each vertex.
const AT: [f32; 10] = [0., 16., 32., 48., 60., 72., 80., 88., 92., 96.];
pub(crate) const GRID: f32 = 24.;
/// The spiral's centreline length in grid units.
pub(super) const LENGTH: f32 = 96.;
/// The dash is 52% of the length, the share the crawl has always lit.
const DASH: f32 = 50.;
const HALF: f32 = 1.;
/// Blank grid units before the ink on every side, a band and a half.
const INSET: f32 = 3.;
const QUANTUM: f32 = 256.;

/// The spiral from its ink's own corner, so whole-pixel bands stay whole wherever the grid's margin falls.
pub(super) fn drawn(length: f32, unit: f32, mut emit: impl FnMut([f32; 4], f32)) {
    run(0., length.clamp(0., LENGTH), INSET, unit, &mut emit);
}

/// The crawl: a 25 on, 23 off dash in stroke units, so one 50 unit dash per 96 unit period, `phase` stroke units along.
pub(crate) fn dashed(phase: f32, unit: f32, mut emit: impl FnMut([f32; 4], f32)) {
    let start = (2. * phase).rem_euclid(LENGTH);
    let end = start + DASH;
    run(start, end.min(LENGTH), 0., unit, &mut emit);
    if end > LENGTH {
        run(0., end - LENGTH, 0., unit, &mut emit);
    }
}

// Square caps and miter corners are one more half stroke at each end; a run carried over a corner starts past the square its predecessor drew.
fn run(from: f32, to: f32, inset: f32, unit: f32, emit: &mut impl FnMut([f32; 4], f32)) {
    for at in 0..SPIRAL.len() - 1 {
        let (near, far) = (from.max(AT[at]), to.min(AT[at + 1]));
        if near >= far {
            continue;
        }
        let low = near - AT[at] + if from < AT[at] { HALF } else { -HALF };
        let high = far - AT[at] + HALF;
        let ((ax, ay), (bx, by)) = (SPIRAL[at], SPIRAL[at + 1]);
        let length = AT[at + 1] - AT[at];
        let (dx, dy) = ((bx - ax) / length, (by - ay) / length);
        let (px0, py0, px1, py1) = (ax + dx * low, ay + dy * low, ax + dx * high, ay + dy * high);
        let (wide, tall) = (HALF * dy.abs(), HALF * dx.abs());
        let rect = [
            (px0.min(px1) - wide - inset) * unit,
            (py0.min(py1) - tall - inset) * unit,
            (px0.max(px1) + wide - inset) * unit,
            (py0.max(py1) + tall - inset) * unit,
        ];
        cover(rect, emit);
    }
}

fn cover([x0, y0, x1, y1]: [f32; 4], emit: &mut impl FnMut([f32; 4], f32)) {
    for (top, bottom, down) in spans(y0, y1).into_iter().flatten() {
        for (left, right, across) in spans(x0, x1).into_iter().flatten() {
            emit([left, top, right, bottom], down * across);
        }
    }
}

// Whole device pixels in one span, plus a partly covered pixel at either end with its coverage.
fn spans(low: f32, high: f32) -> [Option<(f32, f32, f32)>; 3] {
    let (low, high) = (
        (low * QUANTUM).round() / QUANTUM,
        (high * QUANTUM).round() / QUANTUM,
    );
    let (first, last) = (low.ceil(), high.floor());
    if first > last {
        return [Some((last, last + 1., high - low)), None, None];
    }
    [
        (first > low).then_some((first - 1., first, first - low)),
        (last > first).then_some((first, last, 1.)),
        (high > last).then_some((last, last + 1., high - last)),
    ]
}

//! Bounded deterministic fallback search when fixed tag collision seeds exhaust.
use super::*;

const HUE_STEPS: usize = 12;
const DEPTHS: [f64; 4] = [0.0, 0.25, 0.50, 0.75];

fn hue_rgb(step: usize) -> [f64; 3] {
    let half = if step.is_multiple_of(2) { 0.0 } else { 0.5 };
    match step / 2 {
        0 => [1.0, half, 0.0],
        1 => [1.0 - half, 1.0, 0.0],
        2 => [0.0, 1.0, half],
        3 => [0.0, 1.0 - half, 1.0],
        4 => [half, 0.0, 1.0],
        _ => [1.0, 0.0, 1.0 - half],
    }
}

fn min_peer_distance(
    hex: &str,
    at: usize,
    inks: &[String; 7],
    resting: Option<&[String; 7]>,
) -> f64 {
    let list_min = |list: &[String; 7]| {
        list.iter()
            .enumerate()
            .filter(|&(other, _)| other != at)
            .map(|(_, peer)| oklab_distance(hex, peer))
            .fold(f64::INFINITY, f64::min)
    };
    let lifted = list_min(inks);
    resting.map_or(lifted, |base| lifted.min(list_min(base)))
}

fn in_hue_window(at: usize, rgb: [f64; 3]) -> bool {
    HUE_WINDOWS
        .get(at)
        .is_some_and(|&window| !is_grey(rgb) && outside(hue(rgb), window) == 0.0)
}

fn pick_best(
    candidates: impl Iterator<Item = String>,
    at: usize,
    inks: &[String; 7],
    resting: Option<&[String; 7]>,
    under: [f64; 3],
    need: f64,
) -> Option<String> {
    let mut best: Option<(bool, f64, String)> = None;
    for hex in candidates {
        let Some(rgb) = parse(&hex).filter(|&rgb| ratio_of(rgb, under) >= need) else {
            continue;
        };
        let dist = min_peer_distance(&hex, at, inks, resting);
        if dist < DISTINCT_OKLAB {
            continue;
        }
        let fits_name = in_hue_window(at, rgb);
        let better = best.as_ref().is_none_or(|&(prev_fit, prev_dist, _)| {
            (fits_name && !prev_fit) || (fits_name == prev_fit && dist > prev_dist)
        });
        if better {
            best = Some((fits_name, dist, hex));
        }
    }
    best.map(|(_, _, hex)| hex)
}

fn neutral_candidates() -> impl Iterator<Item = String> {
    (0u8..=255)
        .step_by(8)
        .chain(std::iter::once(255))
        .map(|v| format!("#{v:02x}{v:02x}{v:02x}"))
}

fn chromatic_candidates(under: [f64; 3], need: f64) -> impl Iterator<Item = String> {
    let pole = contrast_pole(under);
    let opposite = pole.map(|c| 1.0 - c);
    let opposite_ok = ratio_of(opposite, under) >= need;
    (0..HUE_STEPS).flat_map(move |step| {
        let base = hue_rgb(step);
        let toward_pole = parse(&lift_toward(base, under, need, pole)).unwrap_or(pole);
        let toward_opp = opposite_ok
            .then(|| parse(&lift_toward(base, under, need, opposite)).unwrap_or(opposite));
        let primary = DEPTHS
            .into_iter()
            .map(move |t| hex_of(mix(toward_pole, pole, t)));
        let secondary = toward_opp.into_iter().flat_map(move |start| {
            DEPTHS
                .into_iter()
                .map(move |t| hex_of(mix(start, opposite, t)))
        });
        primary.chain(secondary)
    })
}

/// Resolve any slot still colliding after fixed seed and canonical passes using a bounded search.
pub(super) fn resolve_exhausted(
    inks: &mut [String; 7],
    resting: Option<&[String; 7]>,
    ground: &str,
    need: f64,
) {
    let Some(under) = parse(ground) else {
        return;
    };
    let start = usize::from(resting.is_none());
    for at in start..NAMES.len() {
        if inks[at].is_empty() {
            continue;
        }
        let ratio_ok = parse(&inks[at]).is_some_and(|rgb| ratio_of(rgb, under) >= need);
        let lifted_ok = inks[..at]
            .iter()
            .all(|other| oklab_distance(&inks[at], other) >= DISTINCT_OKLAB);
        let resting_ok = resting.is_none_or(|base| {
            base.iter().enumerate().all(|(other, peer)| {
                other == at || oklab_distance(&inks[at], peer) >= DISTINCT_OKLAB
            })
        });
        if ratio_ok && lifted_ok && resting_ok {
            continue;
        }
        let is_gray = at == NAMES.len() - 1;
        let found = if is_gray {
            pick_best(neutral_candidates(), at, inks, resting, under, need).or_else(|| {
                pick_best(
                    chromatic_candidates(under, need),
                    at,
                    inks,
                    resting,
                    under,
                    need,
                )
            })
        } else {
            pick_best(
                chromatic_candidates(under, need),
                at,
                inks,
                resting,
                under,
                need,
            )
            .or_else(|| pick_best(neutral_candidates(), at, inks, resting, under, need))
        };
        if let Some(hex) = found {
            inks[at] = hex;
        }
    }
}
